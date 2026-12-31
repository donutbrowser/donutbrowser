pub mod account_server;
mod client;
pub mod config_entities;
mod conflicts;
pub mod encryption;
mod engine;
mod entity;
mod frames;
pub mod health;
mod incoming;
pub mod lease;
pub mod manifest;
mod merge;
mod owed;
pub mod pending_deletes;
pub mod preflight;
mod profile_files;
mod profile_metadata;
mod profile_sync;
mod remote_index;
pub mod restore_points;
pub mod scheduler;
mod sealed_check;
pub mod subscription;
pub mod types;

pub use client::SyncClient;
pub use encryption::{
  check_has_e2e_password, delete_e2e_password, set_e2e_password, verify_e2e_password,
};
pub(crate) use engine::sync_proxies_before;
pub use engine::{
  awaits_first_download, cancel_profile_sync, download_before_first_launch,
  enable_extension_group_sync_if_needed, enable_group_sync_if_needed, enable_proxy_sync_if_needed,
  enable_sync_for_all_entities, enable_vpn_sync_if_needed, get_unsynced_entity_counts,
  is_group_in_use_by_synced_profile, is_group_used_by_synced_profile,
  is_proxy_in_use_by_synced_profile, is_proxy_used_by_synced_profile, is_sync_configured,
  is_vpn_in_use_by_synced_profile, is_vpn_used_by_synced_profile,
  pull_profile_after_remote_session, request_profile_sync, request_sync_cancel,
  resume_profile_sync, rollover_encryption_for_all_entities, set_extension_group_sync_enabled,
  set_extension_sync_enabled, set_group_sync_enabled, set_profile_sync_mode,
  set_proxy_sync_enabled, set_vpn_sync_enabled, sync_needs_cloud_backup_plan, sync_profile,
  trigger_sync_for_profile, ProfileSyncOutcome, SyncEngine,
};
pub use entity::EntityKind;
pub use manifest::{
  compute_diff, compute_diff_with_bias, generate_manifest, DiffBias, HashCache, ManifestDiff,
  SyncManifest,
};
pub use preflight::{check_sync_server, check_sync_server_connection, SyncServerCheck};
pub use profile_sync::stored_bytes;
pub use scheduler::{get_global_scheduler, set_global_scheduler, SyncScheduler};
pub use subscription::{SubscriptionManager, SyncWorkItem};
pub use types::{SyncError, SyncResult};

/// The live subscription, held so it can be stopped.
///
/// It used to be a local inside whichever task built the pipeline. Dropping a
/// `SubscriptionManager` does not end its work: `SyncSubscription::start`
/// spawns a task holding clones of the running flag and the work sender, so the
/// task outlived the handle and nothing could reach it. Every restart added one
/// more live SSE connection, each with its own poll loop on the server, and
/// disconnecting left an authenticated stream open to a server the user had
/// just removed.
static GLOBAL_SUBSCRIPTION: std::sync::Mutex<Option<SubscriptionManager>> =
  std::sync::Mutex::new(None);

/// Held for the whole of `start_pipeline`, so only one pipeline is ever being
/// assembled at a time.
static PIPELINE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Retire the running pipeline, both halves of it.
pub fn stop_pipeline() {
  if let Some(scheduler) = get_global_scheduler() {
    scheduler.stop();
  }
  health::reset();
  SyncClient::forget_shared();
  if let Ok(mut guard) = GLOBAL_SUBSCRIPTION.lock() {
    if let Some(subscription) = guard.as_mut() {
      subscription.stop();
    }
    *guard = None;
  }
}

pub fn stop_subscription() {
  if let Ok(mut guard) = GLOBAL_SUBSCRIPTION.lock() {
    if let Some(subscription) = guard.as_mut() {
      subscription.stop();
    }
  }
}

pub async fn resume_subscription(app_handle: tauri::AppHandle) {
  let _building = PIPELINE_LOCK.lock().await;

  let taken = GLOBAL_SUBSCRIPTION
    .lock()
    .ok()
    .and_then(|mut guard| guard.take());
  let Some(mut subscription_manager) = taken else {
    return;
  };

  if !subscription_manager.is_running() {
    if let Err(e) = subscription_manager.start(app_handle).await {
      log::warn!("Sync subscription resume failed err=\"{e}\"");
    }
  }

  if let Ok(mut guard) = GLOBAL_SUBSCRIPTION.lock() {
    if guard.is_none() {
      *guard = Some(subscription_manager);
    }
  }
}

/// Build and start the sync pipeline. Safe to call again to restart it.
///
/// Startup and `restart_sync_service` each held their own copy of this, and the
/// copies had drifted. The restart copy stopped the old scheduler first and then
/// returned early if the subscription failed to start, so it left the
/// application holding a scheduler whose task had already exited. Everything
/// queued afterwards went into `pending_profiles` and was never drained, and
/// sync was silently dead until the app was restarted. One function cannot
/// drift from itself.
pub async fn start_pipeline(app_handle: tauri::AppHandle) {
  // Two restarts arriving together would otherwise interleave: the second
  // retires what the first has not published yet, then both start, and one
  // scheduler is left ticking with nothing able to reach it. Building the
  // pipeline is rare and already awaits the network, so serialising it costs
  // nothing worth measuring.
  let _building = PIPELINE_LOCK.lock().await;

  stop_pipeline();
  crate::remote_handoff::resume_pending_pulls(&app_handle);

  let mut subscription_manager = SubscriptionManager::new();
  let Some(work_rx) = subscription_manager.take_work_receiver() else {
    log::error!("Sync pipeline not started: no work receiver");
    return;
  };

  // A subscription failure costs live updates from other devices. It does not
  // stop this device syncing its own changes on the timer, so carry on. The
  // restart path used to give up here, which turned a token hiccup into sync
  // being dead until the next launch.
  if let Err(e) = subscription_manager.start(app_handle.clone()).await {
    log::warn!("Sync subscription not started, no live updates err=\"{e}\"");
  }
  if let Ok(mut guard) = GLOBAL_SUBSCRIPTION.lock() {
    *guard = Some(subscription_manager);
  }

  let scheduler = std::sync::Arc::new(SyncScheduler::new());
  // Published before the loop starts, because the checks below await the
  // network and anything queued in the meantime has to land in this scheduler.
  // `stop()` marks it cancelled, so a restart arriving during that window still
  // retires it and `start` below becomes a no-op.
  set_global_scheduler(scheduler.clone());

  scheduler.sync_all_enabled_profiles(&app_handle).await;
  for (kind, id) in config_entities::all_local_ids() {
    scheduler.queue_remote_change(kind.into(), id).await;
  }
  // Edits of the last run that never went up.
  owed::retry_now();
  if scheduler.clone().start(app_handle.clone(), work_rx).await {
    log::info!("Sync scheduler started");
  }

  // What the cloud has and this device lacks comes down beside the running
  // scheduler: on a new device that is every profile, and an edit made
  // meanwhile must not wait for the last of them.
  tauri::async_runtime::spawn(async move {
    let engine = match SyncEngine::create_from_settings(&app_handle).await {
      Ok(engine) => engine,
      Err(e) => {
        log::debug!("Missing profile check skipped err=\"{e}\"");
        return;
      }
    };
    match engine.missing_entities().await {
      Ok(missing) => {
        for (kind, id) in missing {
          scheduler.queue_remote_change(kind, id).await;
        }
      }
      Err(e) => log::warn!("Missing entity check failed err=\"{e}\""),
    }
    if let Err(e) = engine.check_for_missing_synced_profiles(&app_handle).await {
      log::warn!("Missing profile check failed err=\"{e}\"");
    }
    log::info!("Sync start check finished");
  });
}

/// Sends an entity changed on this device to the cloud, now or once the cloud
/// can be reached.
pub fn queue_sync(kind: EntityKind, id: &str) {
  let id = id.to_string();
  owe(owed::Work::SyncEntity { kind, id });
}

/// Deletes the cloud copy of an entity deleted on this device, now or once
/// the cloud can be reached. Until then no sync brings it back.
pub fn delete_from_cloud(kind: EntityKind, id: &str) {
  let id = id.to_string();
  owe(owed::Work::DeleteEntity { kind, id });
}

fn owe(work: owed::Work) {
  if !is_sync_configured() {
    return;
  }
  owed::add(work, crate::proxy_manager::now_secs());
  if let Some(scheduler) = get_global_scheduler() {
    scheduler.wake();
  }
}

/// Ends a cloud delete of a restored entity: one that waits is dropped, one
/// that runs is waited for, so its tombstone cannot land after the restore
/// cleared it.
pub async fn stop_cloud_delete(kind: EntityKind, id: &str) {
  owed::done(&owed::Work::DeleteEntity {
    kind,
    id: id.to_string(),
  });
  let _ended = engine::sync_lock(&kind.lock_key(id)).lock_owned().await;
}

/// Queue a profile sync if the profile has sync enabled. No-op otherwise.
///
/// Called from profile metadata update paths so a rename / tag edit / proxy
/// reassignment shows up on other devices without waiting for the next
/// scheduled tick. Spawns the async queue call so this helper is callable
/// from both sync and async contexts.
pub fn queue_profile_sync_if_eligible(profile: &crate::profile::BrowserProfile) {
  if !profile.is_sync_enabled() {
    return;
  }
  let profile_id = profile.id.to_string();
  tauri::async_runtime::spawn(async move {
    if let Some(scheduler) = get_global_scheduler() {
      scheduler.queue_profile_sync(profile_id).await;
    }
  });
}
