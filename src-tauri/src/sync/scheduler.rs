use super::engine::SyncEngine;
use super::entity::EntityKind;
use super::lease::Ended;
use super::owed::{self, Work};
use super::sealed_check;
use super::subscription::SyncWorkItem;
use super::types::SyncError;
use crate::events;
use crate::log_redaction::Plain;
use crate::log_streak::Streak;
use crate::profile::ProfileManager;
use crate::proxy_manager::now_secs;
use futures_util::StreamExt;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Mutex, Semaphore};

static GLOBAL_SCHEDULER: std::sync::Mutex<Option<Arc<SyncScheduler>>> = std::sync::Mutex::new(None);

static SYNC_ENGINE: Streak = Streak::new(module_path!(), "Sync engine setup");

/// The last error per `kind=id`, and its user-facing code, so an entity that
/// keeps failing the same way logs once, not on every pass, and a caller can
/// say why it has not synced.
static FAILING: LazyLock<std::sync::Mutex<HashMap<String, (String, String)>>> =
  LazyLock::new(Default::default);

/// The code JSON of the last sync failure of `kind` `id`, until a sync of it
/// succeeds.
pub fn last_failure(kind: &str, id: &str) -> Option<String> {
  FAILING
    .lock()
    .ok()?
    .get(&format!("{kind}={id}"))
    .map(|(_, code)| code.clone())
}

/// Tombstones already reported this run. The server replays every tombstone
/// to each new SSE connection.
static NOTED_TOMBSTONES: LazyLock<std::sync::Mutex<HashSet<String>>> =
  LazyLock::new(Default::default);

fn log_sync_failure(kind: &str, id: &str, error: &super::types::SyncError) {
  super::health::record_failure(error);
  let err = error.to_string();
  let repeated = FAILING
    .lock()
    .map(|mut failing| {
      failing
        .insert(format!("{kind}={id}"), (err.clone(), error.to_code_json()))
        .is_some_and(|(previous, _)| previous == err)
    })
    .unwrap_or(false);
  if repeated {
    log::debug!("Sync failed again {kind}={id} err=\"{err}\"");
  } else {
    log::error!("Sync failed {kind}={id} err=\"{err}\"");
  }
}

fn log_sync_success(kind: &str, id: &str) {
  let recovered = FAILING
    .lock()
    .map(|mut failing| failing.remove(&format!("{kind}={id}")).is_some())
    .unwrap_or(false);
  if recovered {
    log::info!("Sync recovered {kind}={id}");
  }
}

fn first_tombstone_notice(entity_id: &str) -> bool {
  NOTED_TOMBSTONES
    .lock()
    .map(|mut noted| noted.insert(entity_id.to_string()))
    .unwrap_or(true)
}

/// Profile reconciles at the same time: each one hashes its whole profile
/// directory, and the start of the app queues every synced profile.
const PROFILE_SYNCS_AT_ONCE: usize = 3;

/// Settings reconciled at the same time. Each is a few small requests.
const ENTITIES_AT_ONCE: usize = 32;

/// How often queued work is looked at when nothing wakes the loop.
const TICK: Duration = Duration::from_secs(2);

/// How long queued work waits for more to come with it.
const GATHER: Duration = Duration::from_millis(150);

/// How long a scheduler with no sync target sleeps before it looks again.
/// Signing in or saving a server also restarts the pipeline.
const UNCONFIGURED_RECHECK: Duration = Duration::from_secs(60);

fn emit_row_status(profile_id: &str, status: &str) {
  let _ = events::emit(
    "profile-sync-status",
    serde_json::json!({ "profile_id": profile_id, "status": status }),
  );
}

/// Whether any sync target exists: a signed-in account or a self-hosted
/// server. The same two paths `SyncEngine::create_from_settings` takes.
async fn sync_target_exists() -> bool {
  crate::cloud_auth::CLOUD_AUTH.is_logged_in().await
    || crate::settings_manager::SettingsManager::instance()
      .load_settings()
      .is_ok_and(|settings| settings.sync_server_url.is_some())
}

pub fn get_global_scheduler() -> Option<Arc<SyncScheduler>> {
  GLOBAL_SCHEDULER.lock().ok().and_then(|g| g.clone())
}

pub fn set_global_scheduler(scheduler: Arc<SyncScheduler>) {
  if let Ok(mut g) = GLOBAL_SCHEDULER.lock() {
    *g = Some(scheduler);
  }
}

/// What `start` should do, given the flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartDecision {
  /// Nothing is running and nothing retired it. Spawn the loop.
  Start,
  /// A loop is already ticking on this scheduler.
  AlreadyRunning,
  /// `stop` was called on it, possibly before it ever ran.
  Retired,
}

pub struct SyncScheduler {
  running: Arc<AtomicBool>,
  /// Set by `stop()` and never cleared. A scheduler is one-shot.
  ///
  /// The pipeline publishes a scheduler before it starts its loop, because work
  /// queued during the network checks in between has to land somewhere. That
  /// left a window where `stop()` cleared a `running` flag that was still
  /// false, so it did nothing, and the scheduler then started anyway and ticked
  /// forever with no way to reach it. `running` cannot express "retired before
  /// it ever ran", so this does.
  cancelled: Arc<AtomicBool>,
  pending_profiles: Mutex<HashSet<String>>,
  pending_entities: Mutex<HashSet<(EntityKind, String)>>,
  pending_deletes: Mutex<HashSet<(EntityKind, String)>>,
  pending_tombstones: Mutex<HashSet<Tombstone>>,
  running_profiles: Mutex<HashSet<String>>,
  in_flight_profiles: Mutex<HashSet<String>>,
  /// Bounds the profile syncs of every pass together: a pass starts them and
  /// goes on, so a large upload keeps nothing else waiting.
  profile_slots: Arc<Semaphore>,
  /// Work going on, for the header indicator: the first piece shows sync as
  /// running, the last one ends that.
  active: AtomicUsize,
  setup_wait: Mutex<SetupWait>,
  /// Wakes the loop: work was queued, or `stop` ends it.
  wake: Arc<tokio::sync::Notify>,
}

impl Default for SyncScheduler {
  fn default() -> Self {
    Self::new()
  }
}

impl SyncScheduler {
  pub fn new() -> Self {
    Self {
      running: Arc::new(AtomicBool::new(false)),
      cancelled: Arc::new(AtomicBool::new(false)),
      pending_profiles: Mutex::default(),
      pending_entities: Mutex::default(),
      pending_deletes: Mutex::default(),
      pending_tombstones: Mutex::default(),
      running_profiles: Mutex::default(),
      in_flight_profiles: Mutex::default(),
      profile_slots: Arc::new(Semaphore::new(PROFILE_SYNCS_AT_ONCE)),
      active: AtomicUsize::new(0),
      setup_wait: Mutex::default(),
      wake: Arc::new(tokio::sync::Notify::new()),
    }
  }

  pub fn is_running(&self) -> bool {
    self.running.load(Ordering::SeqCst)
  }

  /// Retire this scheduler for good.
  ///
  /// Order matters: mark it cancelled before clearing `running`, so a `start()`
  /// racing this call cannot slip between the two and begin ticking.
  pub fn stop(&self) {
    self.cancelled.store(true, Ordering::SeqCst);
    self.running.store(false, Ordering::SeqCst);
    self.wake.notify_one();
  }

  /// Whether this specific profile is mid-sync, queued to sync, or waits for
  /// a failed sync to run again.
  ///
  /// A remote host materialises the profile by pulling the synced manifest, so
  /// launching one while the upload is still running hands it a torn snapshot:
  /// the manifest is written last, but a launch that races a *queued* sync can
  /// still pull files that are about to be replaced. Either way the browser
  /// comes up on a profile that never existed on this machine.
  ///
  /// Deliberately per-profile rather than the global
  /// {@link Self::is_sync_in_progress}: an unrelated profile uploading 80 MB
  /// must not block launching this one.
  pub async fn is_profile_sync_in_progress(&self, profile_id: &str) -> bool {
    self.in_flight_profiles.lock().await.contains(profile_id)
      || self.pending_profiles.lock().await.contains(profile_id)
      || owed::is_retried_soon(profile_id)
  }

  /// Check if any sync operation is currently in progress
  pub async fn is_sync_in_progress(&self) -> bool {
    !self.in_flight_profiles.lock().await.is_empty()
      || !self.pending_profiles.lock().await.is_empty()
      || !self.pending_entities.lock().await.is_empty()
      || !self.pending_deletes.lock().await.is_empty()
      || !self.pending_tombstones.lock().await.is_empty()
  }

  pub async fn mark_profile_running(&self, profile_id: &str) {
    let mut running = self.running_profiles.lock().await;
    running.insert(profile_id.to_string());
    log::debug!("Profile marked running profile={profile_id}");
  }

  pub async fn mark_profile_stopped(&self, profile_id: &str) {
    // Released before `pending_profiles` is taken: the sync pass locks the
    // two in the other order.
    self.running_profiles.lock().await.remove(profile_id);
    log::debug!("Profile marked stopped profile={profile_id}");

    if self.pending_profiles.lock().await.contains(profile_id) {
      log::debug!("Profile pending sync released profile={profile_id}");
      self.wake.notify_one();
    }
  }

  pub async fn is_profile_running(&self, profile_id: &str) -> bool {
    // Check our internal tracking (authoritative — immediately updated by mark_profile_stopped)
    let running = self.running_profiles.lock().await;
    if running.contains(profile_id) {
      return true;
    }
    drop(running);

    // Check if locked by another device (profile in use remotely)
    if crate::team_lock::PROFILE_LOCK
      .is_locked_by_another(profile_id)
      .await
    {
      log::debug!("Profile locked on another device, treated as running profile={profile_id}");
      return true;
    }

    false
  }

  /// Queues a profile. One whose browser runs waits for it to stop.
  pub async fn queue_profile_sync(&self, profile_id: String) {
    log::debug!("Profile sync queued profile={}", Plain(&profile_id));
    self.pending_profiles.lock().await.insert(profile_id);
    self.wake.notify_one();
  }

  /// Queues an entity that may have changed in the cloud.
  pub async fn queue_remote_change(&self, kind: EntityKind, id: String) {
    self.pending_entities.lock().await.insert((kind, id));
    self.wake.notify_one();
  }

  /// Looks at the queue now: this device owes the cloud something new.
  pub fn wake(&self) {
    self.wake.notify_one();
  }

  /// The server answers again: everything that waited for that is due.
  pub async fn connection_restored(&self) {
    self.setup_wait.lock().await.clear();
    owed::retry_now();
    self.wake.notify_one();
  }

  /// Queues what is owed and due.
  async fn queue_owed(&self) {
    for owed in owed::take_due(now_secs()) {
      match owed.work {
        Work::SyncProfile { id } => {
          self.pending_profiles.lock().await.insert(id);
        }
        Work::SyncEntity { kind, id } => {
          self.pending_entities.lock().await.insert((kind, id));
        }
        Work::DeleteEntity { kind, id } => {
          self.pending_deletes.lock().await.insert((kind, id));
        }
      }
    }
  }

  pub async fn queue_tombstone(&self, tombstone: Tombstone) {
    self.pending_tombstones.lock().await.insert(tombstone);
    self.wake.notify_one();
  }

  pub async fn sync_all_enabled_profiles(&self, _app_handle: &tauri::AppHandle) {
    let profiles = {
      let profile_manager = ProfileManager::instance();
      match profile_manager.list_profiles() {
        Ok(p) => p,
        Err(e) => {
          log::error!("Initial sync not queued: profile list failed err=\"{e}\"");
          return;
        }
      }
    };

    let sync_enabled_profiles: Vec<_> = profiles
      .into_iter()
      .filter(|p| p.is_sync_enabled())
      .collect();

    if sync_enabled_profiles.is_empty() {
      log::debug!("Initial sync skipped: no sync-enabled profiles");
      return;
    }

    log::info!(
      "Initial sync queued profiles={}",
      sync_enabled_profiles.len()
    );

    for profile in sync_enabled_profiles {
      let profile_id = profile.id.to_string();
      let is_running = profile.process_id.is_some();
      let is_team_locked = crate::team_lock::TEAM_LOCK
        .is_locked_by_another(&profile_id)
        .await;
      let should_wait = is_running || is_team_locked;

      // Track running state in the scheduler
      if is_running {
        self.mark_profile_running(&profile_id).await;
      }

      if should_wait {
        log::debug!(
          "Initial sync deferred profile={profile_id} reason={}",
          if is_running { "running" } else { "team_locked" }
        );
      }

      // Emit initial status
      let _ = events::emit(
        "profile-sync-status",
        serde_json::json!({
          "profile_id": profile_id,
          "status": if should_wait { "waiting" } else { "syncing" }
        }),
      );

      // Queue for sync — running profiles will be deferred by the scheduler
      self.queue_profile_sync(profile_id).await;
    }
  }

  /// The decision `start` makes before it spawns anything.
  ///
  /// Split out so it can be tested. `start` needs a `tauri::AppHandle`, which a
  /// unit test cannot build, and the retirement rule is the part worth pinning
  /// down. The `running` check stays a `swap` so two concurrent starts cannot
  /// both win.
  fn claim_start_slot(&self) -> StartDecision {
    if self.cancelled.load(Ordering::SeqCst) {
      return StartDecision::Retired;
    }
    if self.running.swap(true, Ordering::SeqCst) {
      return StartDecision::AlreadyRunning;
    }
    StartDecision::Start
  }

  /// Begin ticking. Returns whether a loop was actually started, so the caller
  /// can log the truth instead of assuming.
  pub async fn start(
    self: Arc<Self>,
    app_handle: tauri::AppHandle,
    mut work_rx: mpsc::UnboundedReceiver<SyncWorkItem>,
  ) -> bool {
    match self.claim_start_slot() {
      StartDecision::Retired => {
        // Retired while the pipeline was still assembling it. Starting now
        // would leave a task nothing can stop, because the handle in the global
        // has already been replaced.
        log::info!("Sync scheduler not started: retired before start");
        return false;
      }
      StartDecision::AlreadyRunning => {
        log::warn!("Sync scheduler already running, second start ignored");
        return false;
      }
      StartDecision::Start => {}
    }

    let scheduler = self.clone();
    let app_handle_clone = app_handle.clone();

    tokio::spawn(async move {
      // A fresh `sleep` inside the `select!` restarts from zero on every
      // iteration, so a steady stream of work items kept resetting it and
      // `process_pending` never ran: queued profiles sat there for as long as
      // the stream lasted. An interval keeps its own schedule regardless of how
      // often the other arm fires. `Delay` rather than `Burst` so a slow
      // `process_pending` does not come back to a pile of missed ticks and run
      // itself back to back.
      let mut ticker = tokio::time::interval(TICK);
      ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
      // The first tick of an interval resolves immediately. The old shape
      // always waited 2000 ms before its first pass, so consume it here and
      // keep that behaviour.
      ticker.tick().await;

      // Once the senders are gone `recv()` resolves instantly and forever, so
      // the arm has to be disabled or the loop spins hot on a dead channel.
      let mut work_channel_open = true;
      let mut gathering = false;

      while scheduler.running.load(Ordering::SeqCst) {
        tokio::select! {
          received = work_rx.recv(), if work_channel_open => {
            match received {
              Some(work_item) => match work_item {
                SyncWorkItem::Profile(id) => {
                  if crate::remote_handoff::pending_session_for(&id).is_some() {
                    crate::remote_handoff::schedule_pull(app_handle_clone.clone(), id);
                  } else {
                    scheduler.queue_profile_sync(id).await;
                  }
                }
                SyncWorkItem::Entity(kind, id) => scheduler.queue_remote_change(kind, id).await,
                SyncWorkItem::Tombstone(tombstone) => scheduler.queue_tombstone(tombstone).await,
              },
              None => {
                // The subscription is gone, so no more live updates from other
                // devices. Local changes and the timer still work, so keep
                // ticking rather than ending the scheduler.
                log::warn!("Sync work channel closed, timer only from now");
                work_channel_open = false;
              }
            }
          }
          () = scheduler.wake.notified(), if !gathering => {
            // Queued work seldom comes alone.
            gathering = true;
            ticker.reset_after(GATHER);
          }
          _ = ticker.tick() => {
            gathering = false;
            if sync_target_exists().await {
              scheduler.clone().process_pending(&app_handle_clone).await;
            } else {
              // Nothing could sync: sleep instead of waking every 2 s.
              let _ = tokio::time::timeout(UNCONFIGURED_RECHECK, scheduler.wake.notified()).await;
              ticker.reset();
            }
          }
        }
      }

      log::info!("Sync scheduler stopped");
    });

    true
  }

  async fn process_pending(self: Arc<Self>, app_handle: &tauri::AppHandle) {
    self.queue_owed().await;
    // A pass with nothing to do leaves the health state alone: the last
    // result, good or bad, still describes sync.
    if self.setup_wait.lock().await.holds() {
      return;
    }
    let settings_check = sealed_check::take_settings_check();
    if !settings_check && !self.has_ready_work().await {
      return;
    }
    let _pass = Active::begin(self.clone());
    let engine = match SyncEngine::create_from_settings(app_handle).await {
      Ok(engine) => {
        SYNC_ENGINE.succeeded();
        self.setup_wait.lock().await.clear();
        engine
      }
      Err(e) => {
        // The work stays queued.
        super::health::record_setup_failure(&e);
        SYNC_ENGINE.failed(e);
        self.setup_wait.lock().await.failed();
        return;
      }
    };
    // Deletions first. A queued sync for an entity another device deleted would
    // otherwise re-upload it from the local copy this tick is about to remove.
    self.process_pending_tombstones(&engine).await;
    self.start_pending_profiles(app_handle, &engine).await;
    self.process_pending_deletes(&engine).await;
    self.process_pending_entities(app_handle, &engine).await;
    if settings_check {
      tokio::spawn(async move {
        if let Err(e) = engine.seal_settings().await {
          log::warn!("Settings not checked for encryption err=\"{e}\"");
        }
      });
    }
  }

  /// Whether this pass will transfer anything. A profile queued until its
  /// browser stops is waiting, not syncing.
  async fn has_ready_work(&self) -> bool {
    !self.ready_profiles().await.is_empty()
      || !self.pending_entities.lock().await.is_empty()
      || !self.pending_deletes.lock().await.is_empty()
      || !self.pending_tombstones.lock().await.is_empty()
  }

  /// Queued profiles that neither run nor sync now.
  async fn ready_profiles(&self) -> Vec<String> {
    let pending = self.pending_profiles.lock().await;
    let running = self.running_profiles.lock().await;
    let in_flight = self.in_flight_profiles.lock().await;
    pending
      .iter()
      .filter(|id| !running.contains(*id) && !in_flight.contains(*id))
      .cloned()
      .collect()
  }

  async fn process_pending_deletes(&self, engine: &SyncEngine) {
    let deletes: Vec<(EntityKind, String)> = self.pending_deletes.lock().await.drain().collect();
    let delete = |(kind, id): (EntityKind, String)| async move {
      let work = Work::DeleteEntity {
        kind,
        id: id.clone(),
      };
      let _lock = super::engine::sync_lock(&kind.lock_key(&id))
        .lock_owned()
        .await;
      let Some(deleted_at) = owed::deleted_at(kind, &id) else {
        // Restored meanwhile.
        return;
      };
      match engine
        .delete_entity_unless_newer(kind, &id, deleted_at)
        .await
      {
        Ok(true) => owed::done(&work),
        Ok(false) => {
          owed::done(&work);
          self.queue_remote_change(kind, id).await;
        }
        Err(e) => {
          let wait = owed::failed(&work, &e, now_secs());
          log::warn!(
            "Cloud delete failed {}={id} retry_s={wait} err=\"{e}\"",
            kind.name()
          );
        }
      }
    };
    futures_util::stream::iter(deletes)
      .for_each_concurrent(ENTITIES_AT_ONCE, delete)
      .await;
  }

  async fn process_pending_entities(&self, app_handle: &tauri::AppHandle, engine: &SyncEngine) {
    let entities: Vec<(EntityKind, String)> = self
      .pending_entities
      .lock()
      .await
      .drain()
      .filter(|(kind, id)| owed::deleted_at(*kind, id).is_none())
      .collect();
    let sync = |(kind, id): (EntityKind, String)| async move {
      emit_entity_status(kind, &id, "syncing", None);
      let work = Work::SyncEntity {
        kind,
        id: id.clone(),
      };
      match engine.sync_entity(app_handle, kind, &id).await {
        Ok(()) => {
          owed::done(&work);
          log_sync_success(kind.name(), &id);
          emit_entity_status(kind, &id, "synced", None);
        }
        Err(e) => {
          owed::failed(&work, &e, now_secs());
          log_sync_failure(kind.name(), &id, &e);
          emit_entity_status(kind, &id, "error", Some(&e));
        }
      }
    };
    futures_util::stream::iter(entities)
      .for_each_concurrent(ENTITIES_AT_ONCE, sync)
      .await;
  }

  /// Starts a sync of each ready profile and does not wait for them.
  async fn start_pending_profiles(
    self: &Arc<Self>,
    app_handle: &tauri::AppHandle,
    engine: &SyncEngine,
  ) {
    for profile_id in self.ready_profiles().await {
      self.pending_profiles.lock().await.remove(&profile_id);
      if !self
        .in_flight_profiles
        .lock()
        .await
        .insert(profile_id.clone())
      {
        continue;
      }
      let active = Active::begin(self.clone());
      let (app, engine) = (app_handle.clone(), engine.clone());
      tokio::spawn(async move {
        let scheduler = active.0.clone();
        let _slot = scheduler.profile_slots.clone().acquire_owned().await;
        scheduler.sync_one_profile(&app, &engine, &profile_id).await;
      });
    }
  }

  async fn sync_one_profile(
    &self,
    app_handle: &tauri::AppHandle,
    engine: &SyncEngine,
    profile_id: &str,
  ) {
    let started = Instant::now();
    log::debug!("Profile sync started profile={profile_id}");
    let local = ProfileManager::instance()
      .list_profiles()
      .ok()
      .and_then(|profiles| {
        profiles
          .into_iter()
          .find(|p| p.id.to_string() == profile_id)
      });
    let was_here = local.is_some();
    let result = match local {
      Some(profile) if profile.is_sync_enabled() => {
        emit_row_status(profile_id, "syncing");
        engine
          .sync_profile_with_bias(app_handle, &profile, super::DiffBias::Auto)
          .await
      }
      // Sync turned off while it waited: end the pulse.
      Some(_) => {
        self.in_flight_profiles.lock().await.remove(profile_id);
        emit_row_status(profile_id, "disabled");
        super::lease::sync_finished(profile_id, Ended::Saved).await;
        return;
      }
      // Made on another device while this one runs.
      None => engine
        .download_new_profile(profile_id)
        .await
        .map(|_| super::ProfileSyncOutcome::Completed),
    };

    self.in_flight_profiles.lock().await.remove(profile_id);

    let work = Work::SyncProfile {
      id: profile_id.to_string(),
    };
    let ended = match result {
      Ok(super::ProfileSyncOutcome::Completed) => {
        owed::done(&work);
        log_sync_success("profile", profile_id);
        log::debug!(
          "Profile sync completed profile={profile_id} elapsed_ms={}",
          started.elapsed().as_millis()
        );
        emit_row_status(profile_id, "synced");
        Ended::Saved
      }
      Ok(outcome @ super::ProfileSyncOutcome::Skipped(reason)) => {
        if reason == super::engine::OPEN_FILES_LEFT {
          owed::look_again(&work, sealed_check::AGAIN_SECS, now_secs());
        } else {
          // What it waits for queues it again.
          owed::done(&work);
        }
        log::debug!("Profile sync skipped profile={profile_id} reason=\"{reason}\"");
        // "syncing" went out when the sync started; without a last status
        // the row pulses for ever.
        emit_row_status(profile_id, outcome.row_status());
        Ended::Saved
      }
      // Deleted in the cloud, or on this device while it synced. Neither is a
      // failure, and nothing is left to send.
      Err(e) if matches!(e, SyncError::Deleted) || (was_here && !is_here(profile_id)) => {
        owed::done(&work);
        log::info!("Profile sync ended, the profile was deleted profile={profile_id}");
        emit_row_status(profile_id, "disabled");
        // The mark of another device's delete removes the copy here.
        if is_here(profile_id) {
          self
            .queue_tombstone(Tombstone::Profile(profile_id.to_string()))
            .await;
        }
        Ended::Saved
      }
      Err(e) => {
        let ended = match &e {
          // Stopped by the person or by a launch, whose own sync follows.
          SyncError::Cancelled => {
            owed::done(&work);
            log::debug!("Profile sync cancelled profile={profile_id}");
            Ended::Unsaved
          }
          SyncError::NotConfigured => {
            owed::done(&work);
            Ended::Saved
          }
          _ => {
            let wait = owed::failed(&work, &e, now_secs());
            log_sync_failure("profile", profile_id, &e);
            log::debug!("Profile sync will be tried again profile={profile_id} retry_s={wait}");
            if wait < owed::WAIT_FOR_CHANGE {
              Ended::Again
            } else {
              Ended::Unsaved
            }
          }
        };
        let _ = events::emit(
          "profile-sync-status",
          serde_json::json!({
            "profile_id": profile_id,
            "status": "error",
            "error": e.to_code_json()
          }),
        );
        ended
      }
    };
    super::lease::sync_finished(profile_id, ended).await;
    // Queued again while it ran.
    self.wake.notify_one();
  }

  /// Applies the deletes of other devices.
  async fn process_pending_tombstones(&self, engine: &SyncEngine) {
    let mut tombstones = std::mem::take(&mut *self.pending_tombstones.lock().await);
    // A profile that syncs now is looked at again after it.
    let busy: Vec<Tombstone> = {
      let in_flight = self.in_flight_profiles.lock().await;
      tombstones
        .iter()
        .filter(|t| matches!(t, Tombstone::Profile(id) if in_flight.contains(id)))
        .cloned()
        .collect()
    };
    for tombstone in busy {
      tombstones.remove(&tombstone);
      self.pending_tombstones.lock().await.insert(tombstone);
    }
    // Events whose tombstone could not be checked.
    let mut unchecked = Vec::new();
    for tombstone in tombstones {
      match &tombstone {
        Tombstone::Profile(id) => {
          if apply_profile_tombstone(engine, id).await {
            self.pending_profiles.lock().await.remove(id);
          }
        }
        Tombstone::Entity(kind, id) => {
          if !kind.is_synced_here(id) {
            continue;
          }
          match tombstone_still_there(engine, *kind, id).await {
            Some(true) => {
              log::info!("Deleted remotely, removed locally {}={id}", kind.name());
              kind.delete_here(id);
              let queued = (*kind, id.clone());
              self.pending_entities.lock().await.remove(&queued);
            }
            Some(false) => {}
            None => unchecked.push(tombstone),
          }
        }
      }
    }
    if !unchecked.is_empty() {
      if let Some(scheduler) = get_global_scheduler() {
        tokio::spawn(async move {
          tokio::time::sleep(TOMBSTONE_RECHECK).await;
          scheduler.pending_tombstones.lock().await.extend(unchecked);
        });
      }
    }
  }
}

/// How long the queue waits after no engine could be built, offline or
/// signed out by the server: longer after each time.
#[derive(Default)]
struct SetupWait {
  failures: u32,
  until: Option<Instant>,
}

impl SetupWait {
  const LONGEST: Duration = Duration::from_secs(300);

  fn failed(&mut self) -> Duration {
    let wait = Duration::from_secs(5 << self.failures.min(6)).min(Self::LONGEST);
    self.failures += 1;
    self.until = Some(Instant::now() + wait);
    wait
  }

  fn clear(&mut self) {
    *self = Self::default();
  }

  fn holds(&self) -> bool {
    self.until.is_some_and(|until| Instant::now() < until)
  }
}

/// A delete another device made.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tombstone {
  Profile(String),
  Entity(EntityKind, String),
}

fn is_here(profile_id: &str) -> bool {
  ProfileManager::instance()
    .list_profiles()
    .is_ok_and(|profiles| profiles.iter().any(|p| p.id.to_string() == profile_id))
}

/// Whether the profile was deleted here.
async fn apply_profile_tombstone(engine: &SyncEngine, profile_id: &str) -> bool {
  let profile_manager = ProfileManager::instance();
  let found = profile_manager.list_profiles().ok().and_then(|profiles| {
    profiles
      .into_iter()
      .find(|p| p.id.to_string() == profile_id)
  });
  let local = match found {
    Some(profile) if profile.is_sync_enabled() => profile,
    Some(_) => {
      if first_tombstone_notice(profile_id) {
        log::info!("Tombstone ignored, sync off locally profile={profile_id}");
      }
      return false;
    }
    None => {
      log::debug!("Tombstone ignored, profile not on this device profile={profile_id}");
      return false;
    }
  };
  // The event can be stale. A restore from the trash, or sync switched
  // off and on again, clears the tombstone after it was written, and
  // the profile it named is live again. Only a tombstone that is still
  // in the cloud erases the local copy.
  if !engine.profile_tombstone_exists(&local).await {
    log::info!("Tombstone stale, kept local profile profile={profile_id}");
    return false;
  }
  match profile_manager.delete_profile_local_only(profile_id) {
    Ok(_) => {
      log::info!("Profile deleted remotely, removed locally profile={profile_id}");
      true
    }
    Err(e) => {
      log::warn!("Remotely deleted profile not removed locally profile={profile_id} err=\"{e}\"");
      false
    }
  }
}

/// One piece of sync work going on. The header indicator shows sync as
/// running from the first piece to the end of the last.
struct Active(Arc<SyncScheduler>);

impl Active {
  fn begin(scheduler: Arc<SyncScheduler>) -> Self {
    if scheduler.active.fetch_add(1, Ordering::SeqCst) == 0 {
      super::health::begin_pass();
    }
    Self(scheduler)
  }
}

impl Drop for Active {
  fn drop(&mut self) {
    if self.0.active.fetch_sub(1, Ordering::SeqCst) == 1 {
      super::health::end_pass();
    }
  }
}

fn emit_entity_status(kind: EntityKind, id: &str, status: &str, error: Option<&SyncError>) {
  let Some(event) = kind.status_event() else {
    return;
  };
  let mut payload = serde_json::json!({ "id": id, "status": status });
  if let Some(error) = error {
    payload["error"] = error.to_code_json().into();
  }
  let _ = events::emit(event, payload);
}

/// How long a tombstone event the cloud could not confirm waits before the
/// next check.
const TOMBSTONE_RECHECK: Duration = Duration::from_secs(60);

/// Whether the tombstone an event named is still in the cloud. The event can
/// be stale: a restore from the trash clears the tombstone after it was
/// written, and the entity it named is live again. `None` when the cloud
/// could not be asked.
async fn tombstone_still_there(engine: &SyncEngine, kind: EntityKind, id: &str) -> Option<bool> {
  let there = engine.config_tombstone_exists(kind.folder(), id).await;
  if there == Some(false) {
    log::info!("Tombstone stale, kept local copy {}={id}", kind.name());
  }
  there
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_profile_names_its_last_sync_failure_until_it_syncs() {
    let id = uuid::Uuid::new_v4().to_string();
    assert_eq!(last_failure("profile", &id), None);
    let refused = super::super::types::SyncError::AuthError(
      r#"(403 Forbidden) {"message":"Profile limit reached (50). Upgrade your plan for more profiles."}"#
        .into(),
    );
    log_sync_failure("profile", &id, &refused);
    let failure: serde_json::Value =
      serde_json::from_str(&last_failure("profile", &id).unwrap()).unwrap();
    assert_eq!(failure["code"], "SYNC_PROFILE_LIMIT_REACHED");
    assert_eq!(failure["params"]["limit"], "50");
    assert_eq!(last_failure("proxy", &id), None);
    log_sync_success("profile", &id);
    assert_eq!(last_failure("profile", &id), None);
  }

  #[tokio::test]
  async fn stopping_wakes_a_loop_that_waits_for_a_sync_target() {
    let scheduler = Arc::new(SyncScheduler::new());
    let waiting = {
      let scheduler = scheduler.clone();
      tokio::spawn(async move {
        tokio::time::timeout(UNCONFIGURED_RECHECK, scheduler.wake.notified())
          .await
          .is_ok()
      })
    };
    tokio::task::yield_now().await;
    scheduler.stop();
    assert!(waiting.await.unwrap(), "the idle wait ends at once");
  }

  #[test]
  fn a_fresh_scheduler_starts_once() {
    let scheduler = SyncScheduler::new();
    assert_eq!(scheduler.claim_start_slot(), StartDecision::Start);
    assert!(scheduler.is_running());
    assert_eq!(
      scheduler.claim_start_slot(),
      StartDecision::AlreadyRunning,
      "a second start must not spawn a second loop on the same scheduler"
    );
  }

  #[test]
  fn a_scheduler_retired_before_it_ran_never_starts() {
    // The pipeline publishes a scheduler, then awaits two network checks, then
    // starts the loop. A restart landing in that window calls `stop()` on a
    // scheduler that has not started yet. `running` was already false, so the
    // old `stop()` did nothing at all, the loop started afterwards, and it
    // ticked forever with the global already pointing elsewhere.
    let scheduler = SyncScheduler::new();
    assert!(!scheduler.is_running());

    scheduler.stop();

    assert_eq!(
      scheduler.claim_start_slot(),
      StartDecision::Retired,
      "a scheduler stopped before starting must stay stopped"
    );
    assert!(
      !scheduler.is_running(),
      "refusing to start must not leave the running flag set"
    );
  }

  #[test]
  fn stopping_a_running_scheduler_retires_it_for_good() {
    let scheduler = SyncScheduler::new();
    assert_eq!(scheduler.claim_start_slot(), StartDecision::Start);

    scheduler.stop();
    assert!(!scheduler.is_running());

    // A scheduler is one-shot. Restarting the pipeline builds a new one, so a
    // retired instance coming back to life could only ever be a duplicate.
    assert_eq!(scheduler.claim_start_slot(), StartDecision::Retired);
  }

  #[tokio::test]
  async fn a_profile_waiting_for_its_browser_is_not_sync_work() {
    let scheduler = SyncScheduler::new();
    assert!(!scheduler.has_ready_work().await);
    scheduler.mark_profile_running("p-1").await;
    scheduler.queue_profile_sync("p-1".to_string()).await;
    assert!(
      !scheduler.has_ready_work().await,
      "a queued sync behind a running browser must not show as syncing"
    );
    scheduler.mark_profile_stopped("p-1").await;
    assert!(scheduler.has_ready_work().await);
  }

  #[tokio::test]
  async fn queued_settings_count_as_sync_work() {
    let scheduler = SyncScheduler::new();
    scheduler
      .queue_remote_change(EntityKind::Vpn, "vpn-1".to_string())
      .await;
    assert!(scheduler.has_ready_work().await);
    assert!(scheduler.is_sync_in_progress().await);
  }

  #[tokio::test]
  async fn a_profile_that_syncs_is_not_started_twice_and_runs_again_after() {
    let scheduler = SyncScheduler::new();
    scheduler.queue_profile_sync("p-1".to_string()).await;
    scheduler
      .in_flight_profiles
      .lock()
      .await
      .insert("p-1".to_string());
    assert!(scheduler.ready_profiles().await.is_empty());
    assert!(scheduler.is_profile_sync_in_progress("p-1").await);
    scheduler.in_flight_profiles.lock().await.remove("p-1");
    assert_eq!(scheduler.ready_profiles().await, ["p-1"]);
  }

  #[test]
  fn a_queue_with_no_engine_waits_longer_each_time() {
    let mut wait = SetupWait::default();
    assert!(!wait.holds());
    let waits: Vec<u64> = (0..8).map(|_| wait.failed().as_secs()).collect();
    assert_eq!(waits, [5, 10, 20, 40, 80, 160, 300, 300]);
    assert!(wait.holds());
    wait.clear();
    assert!(!wait.holds());
  }
}
