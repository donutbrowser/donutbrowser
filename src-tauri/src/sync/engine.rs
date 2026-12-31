use super::client::{BatchItem, SyncClient, SyncCredential};
use super::encryption;
use super::entity::EntityKind;
use super::manifest::DiffBias;
use super::profile_metadata::Agreed;
use super::profile_sync::RemoteVersion;
use super::types::*;
use crate::events;
use crate::log_redaction::Plain;
use crate::log_streak::KeyedStreak;
use crate::profile::types::{BrowserProfile, SyncMode};
use crate::profile::ProfileManager;
use crate::settings_manager::SettingsManager;
use crate::team_rights::Right;
use chrono::DateTime;
use futures_util::StreamExt;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Instant;
use tokio::sync::Mutex as TokioMutex;

/// Whole profiles coming down at a time.
const PROFILE_DOWNLOADS_AT_ONCE: usize = 3;
/// Small checks at a time.
const CHECKS_AT_ONCE: usize = 32;

/// S3 object-metadata key (stored as `x-amz-meta-updated-at`) holding an
/// entity's user-edit timestamp in unix seconds. Used to resolve sync conflicts
/// (last-write-wins) from a HEAD request without downloading the object body.
const UPDATED_AT_META_KEY: &str = "updated-at";
/// The profile's group, in plain text on its metadata object, so the sync
/// server can hold a team member to the groups the owner gave them.
pub(super) const GROUP_ID_META_KEY: &str = "group-id";

/// Set when the server signed an upload without `group-id`: an older server
/// that keeps no group, so asking it again on every sync changes nothing.
pub(super) static GROUP_META_UNSUPPORTED: std::sync::atomic::AtomicBool =
  std::sync::atomic::AtomicBool::new(false);

/// The `group-id` a profile's metadata object carries.
pub(super) fn group_meta(profile: &BrowserProfile) -> String {
  profile
    .group_id
    .clone()
    .filter(|id| !id.is_empty())
    .unwrap_or_else(|| crate::team_rights::NO_GROUP.to_string())
}

static TOMBSTONE_CHECK: KeyedStreak = KeyedStreak::new(module_path!(), "Sync tombstone check");

/// What one profile reconcile actually did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileSyncOutcome {
  /// The local directory and the remote copy now agree.
  Completed,
  /// Nothing was transferred, and the reason is not an error. A caller waiting
  /// on the remote copy has NOT got it and must try again.
  Skipped(&'static str),
}

impl ProfileSyncOutcome {
  pub fn is_completed(&self) -> bool {
    matches!(self, Self::Completed)
  }

  /// The `profile-sync-status` a finished reconcile leaves on the row. A skip
  /// because the profile is busy waits for it; any other skip leaves the
  /// copy as it was.
  pub fn row_status(&self) -> &'static str {
    match self {
      Self::Skipped(
        "profile is running remotely"
        | "profile is running locally"
        | "profile is locked elsewhere"
        | "remote manifest is not available yet"
        | LOCAL_CHANGES_WAIT
        | OPEN_FILES_LEFT,
      ) => "waiting",
      Self::Completed | Self::Skipped(_) => "synced",
    }
  }
}

/// What a sync of a profile's files does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SyncPass {
  /// Both ways, as the changes go.
  Both,
  /// Rewrites every file under a new password.
  Reencrypt,
  /// Brings remote changes down before a launch. Changes of this device only
  /// go up after the session, so the browser never waits for them.
  PullForLaunch,
}

/// The skip of a sync that left open files of an encrypted profile in the
/// cloud: another device holds the profile, or one of them is too new.
pub(super) const OPEN_FILES_LEFT: &str = "open files are left in the cloud";

/// The skip of a launch pull that found only local changes.
pub(super) const LOCAL_CHANGES_WAIT: &str = "local changes go up after the session";

/// The lock one profile's or entity's sync, delete and restore share.
pub(super) fn sync_lock(key: &str) -> Arc<TokioMutex<()>> {
  static LOCKS: std::sync::OnceLock<StdMutex<HashMap<String, Weak<TokioMutex<()>>>>> =
    std::sync::OnceLock::new();
  let mut locks = LOCKS
    .get_or_init(StdMutex::default)
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  locks.retain(|_, lock| lock.strong_count() > 0);
  if let Some(lock) = locks.get(key).and_then(Weak::upgrade) {
    return lock;
  }
  let lock = Arc::new(TokioMutex::new(()));
  locks.insert(key.to_string(), Arc::downgrade(&lock));
  lock
}

static SYNC_CANCEL_FLAGS: std::sync::LazyLock<StdMutex<HashMap<String, Arc<AtomicBool>>>> =
  std::sync::LazyLock::new(|| StdMutex::new(HashMap::new()));

pub(super) fn register_sync_cancel(profile_id: &str) -> Arc<AtomicBool> {
  let mut map = SYNC_CANCEL_FLAGS.lock().unwrap();
  let flag = Arc::new(AtomicBool::new(false));
  map.insert(profile_id.to_string(), flag.clone());
  flag
}

fn clear_sync_cancel(profile_id: &str) {
  SYNC_CANCEL_FLAGS.lock().unwrap().remove(profile_id);
}

pub fn request_sync_cancel(profile_id: &str) -> bool {
  if let Some(flag) = SYNC_CANCEL_FLAGS.lock().unwrap().get(profile_id) {
    flag.store(true, Ordering::SeqCst);
    true
  } else {
    false
  }
}

/// Profiles whose cloud copy is about to go.
static ENDING: std::sync::LazyLock<StdMutex<HashSet<String>>> =
  std::sync::LazyLock::new(Default::default);

pub(super) fn ending() -> std::sync::MutexGuard<'static, HashSet<String>> {
  ENDING
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn is_ending(profile_id: &str) -> bool {
  ending().contains(profile_id)
}

struct EndingGuard<'a>(&'a str);
impl Drop for EndingGuard<'_> {
  fn drop(&mut self) {
    ending().remove(self.0);
  }
}

/// How long a delete waits for the requests of a stopped sync. The server
/// removes what a later one still writes.
const LAST_REQUESTS_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Stops the profile's running sync and waits until its open requests ended.
/// No other sync of it starts while the guard lives.
async fn end_sync(
  profile_id: &str,
  limit: std::time::Duration,
) -> Option<tokio::sync::OwnedMutexGuard<()>> {
  ending().insert(profile_id.to_string());
  let _ending = EndingGuard(profile_id);
  let mut lock = std::pin::pin!(sync_lock(profile_id).lock_owned());
  let started = std::time::Instant::now();
  while started.elapsed() < limit {
    // Again and again: a sync that has the lock already may not listen yet.
    request_sync_cancel(profile_id);
    let wait = std::time::Duration::from_millis(100);
    if let Ok(guard) = tokio::time::timeout(wait, lock.as_mut()).await {
      return Some(guard);
    }
  }
  log::warn!("Profile sync did not stop for its cloud delete profile={profile_id}");
  None
}

pub(super) struct SyncCancelGuard(pub(super) String);
impl Drop for SyncCancelGuard {
  fn drop(&mut self) {
    clear_sync_cancel(&self.0);
  }
}

/// Profiles whose running sync only sends this device's changes up. A launch
/// stops such a sync instead of waiting for it: the upload after the session
/// sends the same files.
static UPLOAD_ONLY: std::sync::LazyLock<StdMutex<HashSet<String>>> =
  std::sync::LazyLock::new(Default::default);

pub(super) struct UploadOnlyGuard(String);
impl UploadOnlyGuard {
  pub(super) fn mark(profile_id: &str) -> Self {
    UPLOAD_ONLY
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .insert(profile_id.to_string());
    Self(profile_id.to_string())
  }
}
impl Drop for UploadOnlyGuard {
  fn drop(&mut self) {
    UPLOAD_ONLY
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .remove(&self.0);
  }
}

/// Stops the profile's running sync when it only uploads. Whether it did.
fn stop_upload_for_launch(profile_id: &str) -> bool {
  let upload_only = UPLOAD_ONLY
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .contains(profile_id);
  upload_only && request_sync_cancel(profile_id)
}

#[tauri::command]
pub async fn cancel_profile_sync(profile_id: String) -> Result<bool, String> {
  Ok(request_sync_cancel(&profile_id))
}

/// The profile whose sync manifest `key` is (`profiles/<id>/manifest.json`).
/// A browser file can be named manifest.json too, such as an extension's
/// under `profiles/<id>/files/`; that key names no profile.
fn profile_manifest_id(key: &str) -> Option<&str> {
  key
    .strip_prefix("profiles/")?
    .strip_suffix("/manifest.json")
    .filter(|id| !id.is_empty() && !id.contains('/'))
}

/// Whether this machine syncs the profile's browser files, or only its
/// metadata. Every Wayfern profile syncs its files, whichever OS created it;
/// only a profile of a browser bound to another OS keeps to its metadata.
pub(super) fn syncs_browser_files(profile: &BrowserProfile) -> bool {
  !profile.is_cross_os()
}

/// True when `dir` holds no file at any depth, or does not exist.
fn holds_no_files(dir: &Path) -> bool {
  let Ok(entries) = fs::read_dir(dir) else {
    return true;
  };
  entries.flatten().all(|entry| {
    entry
      .file_type()
      .is_ok_and(|kind| kind.is_dir() && holds_no_files(&entry.path()))
  })
}

/// Whether a synced profile created on another OS is on this machine as
/// metadata alone, with no browser files yet. Earlier versions synced a
/// profile from another OS that way.
pub fn awaits_first_download(profile: &BrowserProfile, profiles_dir: &Path) -> bool {
  profile.is_sync_enabled()
    && syncs_browser_files(profile)
    && profile
      .resolved_os()
      .is_some_and(|os| os != crate::profile::types::get_host_os())
    && holds_no_files(&profile.get_profile_data_path(profiles_dir))
}

/// Download the browser files of a profile that `awaits_first_download`
/// before it launches. Launched empty, the browser would write a fresh
/// profile, and the sync after it closes would publish that as the newer copy
/// and delete the real files everywhere, so a download that does not complete
/// refuses the launch.
pub async fn download_before_first_launch(
  app_handle: &tauri::AppHandle,
  profile: &BrowserProfile,
) -> Result<(), String> {
  let profiles_dir = ProfileManager::instance().get_profiles_dir();
  // An install of downloaded files that a crash cut short: the browser must
  // not open a profile that is half new.
  let unfinished = super::incoming::Incoming::of(&profiles_dir.join(profile.id.to_string()));
  if let Err(e) = unfinished.finish() {
    log::warn!(
      "Launch refused, downloaded files not installed profile={} err=\"{e}\"",
      profile.id
    );
    return Err(crate::backend_error("PROFILE_STILL_SYNCING"));
  }
  if !awaits_first_download(profile, &profiles_dir) {
    return Ok(());
  }
  let refused = |detail: String| {
    log::warn!(
      "Launch refused, profile data not downloaded profile={} err=\"{detail}\"",
      profile.id
    );
    crate::backend_error_with_detail("PROFILE_DATA_NOT_DOWNLOADED", detail)
  };
  let engine = SyncEngine::create_from_settings(app_handle)
    .await
    .map_err(|e| refused(e.to_string()))?;
  match engine
    .sync_profile_with_bias(app_handle, profile, DiffBias::Auto)
    .await
  {
    Ok(ProfileSyncOutcome::Completed) => {
      log::info!(
        "Profile data downloaded before launch profile={}",
        profile.id
      );
      Ok(())
    }
    Ok(ProfileSyncOutcome::Skipped(reason)) => Err(refused(reason.to_string())),
    Err(e) => Err(refused(e.to_string())),
  }
}

/// Parse an S3 `lastModified` (RFC3339) into unix seconds.
fn rfc3339_secs(value: &str) -> Option<u64> {
  DateTime::parse_from_rfc3339(value)
    .ok()
    .and_then(|dt| u64::try_from(dt.timestamp()).ok())
}

/// Whether a config entity's tombstone must stop this reconcile, given when the
/// tombstone was written and the local entity's own last edit (0 once the local
/// copy is gone).
///
/// A tombstone at least as new as the local edit wins. That keeps last-write-wins
/// intact: an edit made strictly after the delete still uploads. A tombstone
/// with no readable write time is treated as newer, because a skipped sync is
/// retried and a resurrection is not self-correcting.
fn tombstone_outranks_local(exists: bool, written_at: Option<u64>, local_updated_at: u64) -> bool {
  if !exists {
    return false;
  }
  match written_at {
    Some(secs) => secs >= local_updated_at,
    None => true,
  }
}

/// Checkpoint all SQLite WAL files in a profile directory.
///
/// When a browser crashes or is killed, SQLite WAL files may contain
/// uncommitted data (e.g. cookies, login data). Since WAL files are
/// excluded from sync, we must checkpoint them into the main database
/// files before generating the manifest to avoid data loss.
pub(super) fn checkpoint_sqlite_wal_files(profile_dir: &Path) {
  fn find_wal_files(dir: &Path, wal_files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
      return;
    };
    for entry in entries.flatten() {
      let path = entry.path();
      if path.is_dir() {
        find_wal_files(&path, wal_files);
      } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        if name.ends_with("-wal") {
          wal_files.push(path);
        }
      }
    }
  }

  let mut wal_files = Vec::new();
  find_wal_files(profile_dir, &mut wal_files);

  for wal_path in &wal_files {
    // Only checkpoint non-empty WAL files
    let is_non_empty = fs::metadata(wal_path).map(|m| m.len() > 0).unwrap_or(false);
    if !is_non_empty {
      continue;
    }

    // Derive the main database path by stripping the "-wal" suffix
    let db_path_str = wal_path.to_string_lossy();
    let db_path = PathBuf::from(db_path_str.strip_suffix("-wal").unwrap());

    if !db_path.exists() {
      continue;
    }

    match rusqlite::Connection::open(&db_path) {
      Ok(conn) => match conn.pragma_update(None, "wal_checkpoint", "TRUNCATE") {
        Ok(_) => {
          log::debug!(
            "WAL checkpointed db={}",
            db_path.file_name().unwrap_or_default().to_string_lossy()
          );
        }
        Err(e) => {
          log::warn!(
            "WAL checkpoint failed db={} err=\"{e}\"",
            db_path.file_name().unwrap_or_default().to_string_lossy()
          );
        }
      },
      Err(e) => {
        log::warn!(
          "WAL checkpoint failed: DB not opened db={} err=\"{e}\"",
          db_path.file_name().unwrap_or_default().to_string_lossy()
        );
      }
    }
  }
}

/// How long a launch waits for the profile's newest copy before it starts
/// with what this device has.
pub(super) const LAUNCH_PULL_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);
/// How long a timed-out pull gets to stop, so no download runs under the
/// browser.
const LAUNCH_PULL_STOP: std::time::Duration = std::time::Duration::from_secs(30);
/// How often a launch looks for an upload of the profile to stop: one can
/// start while the launch waits.
const LAUNCH_UPLOAD_CHECK: std::time::Duration = std::time::Duration::from_millis(250);

/// Ends a sync of the profile that is still running before its browser starts,
/// so none reads or writes the profile under it: an upload is stopped, and a
/// download gets to finish. For a launch that pulls nothing itself.
pub(super) async fn settle_sync_for_launch(
  profile_id: &str,
  limit: std::time::Duration,
) -> Result<(), String> {
  let lock = sync_lock(profile_id);
  let settled = async {
    loop {
      if stop_upload_for_launch(profile_id) {
        log::debug!("Profile upload stopped for a launch profile={profile_id}");
      }
      if tokio::time::timeout(LAUNCH_UPLOAD_CHECK, lock.lock())
        .await
        .is_ok()
      {
        return;
      }
    }
  };
  tokio::time::timeout(limit, settled)
    .await
    .map_err(|_| crate::backend_error("PROFILE_STILL_SYNCING"))
}

/// Brings the profile up to date before its browser starts, so a device that
/// starts after another one never opens an older cookie jar: the site would
/// revoke the session on both. Only remote changes come down: a sync that only
/// uploads this device's changes is stopped, and they go up after the session.
/// A failure or a timeout launches with what this device has, unless the
/// timed-out download is still writing into the profile: then the launch is
/// refused (`launch_after_pull`).
pub(super) async fn pull_before_launch(
  app_handle: &tauri::AppHandle,
  profile: &BrowserProfile,
  stored: Option<&RemoteVersion>,
) -> Result<(), String> {
  let started = Instant::now();
  let profile_id = profile.id.to_string();
  let profile_dir = ProfileManager::instance()
    .get_profiles_dir()
    .join(&profile_id);
  if stored.is_some_and(|stored| stored.is_here(profile, &profile_dir)) {
    log::info!("Profile not pulled before launch, nothing new profile={profile_id}");
    return settle_sync_for_launch(&profile_id, LAUNCH_PULL_LIMIT).await;
  }
  let engine = match SyncEngine::create_from_settings(app_handle).await {
    Ok(engine) => engine,
    Err(e) => {
      log::warn!("Profile not pulled before launch profile={profile_id} err=\"{e}\"");
      return settle_sync_for_launch(&profile_id, LAUNCH_PULL_LIMIT).await;
    }
  };
  let app = app_handle.clone();
  let target = profile.clone();
  let mut task = tauri::async_runtime::spawn(async move {
    engine
      .sync_profile_inner(&app, &target, DiffBias::Auto, SyncPass::PullForLaunch)
      .await
  });
  let pulled = async {
    let mut stopped_upload = false;
    loop {
      if stop_upload_for_launch(&profile_id) && !stopped_upload {
        stopped_upload = true;
        log::info!("Profile upload stopped for a launch profile={profile_id}");
      }
      tokio::select! {
        result = &mut task => return result,
        () = tokio::time::sleep(LAUNCH_UPLOAD_CHECK) => {}
      }
    }
  };
  let pulled = tokio::time::timeout(LAUNCH_PULL_LIMIT, pulled).await;
  match pulled {
    Ok(Ok(Ok(outcome))) => log::info!(
      "Profile pulled before launch profile={profile_id} result={} elapsed_ms={}",
      outcome.row_status(),
      started.elapsed().as_millis()
    ),
    Ok(Ok(Err(e))) => log::warn!(
      "Profile pull before launch failed, launching profile={profile_id} err=\"{e}\" elapsed_ms={}",
      started.elapsed().as_millis()
    ),
    Ok(Err(e)) => log::warn!("Profile pull before launch failed profile={profile_id} err=\"{e}\""),
    Err(_) => {
      request_sync_cancel(&profile_id);
      let stopped = tokio::time::timeout(LAUNCH_PULL_STOP, task).await.is_ok();
      let decision = launch_after_pull(stopped);
      log::warn!(
        "Profile pull before launch timed out profile={profile_id} stopped={stopped} launch={} elapsed_ms={}",
        decision.is_ok(),
        started.elapsed().as_millis()
      );
      return decision;
    }
  }
  Ok(())
}

/// Whether a launch may go on after its pull timed out: never while the
/// download can still write into the profile under the browser.
fn launch_after_pull(stopped: bool) -> Result<(), String> {
  if stopped {
    Ok(())
  } else {
    Err(crate::backend_error("PROFILE_STILL_SYNCING"))
  }
}

/// Check if sync is configured (cloud or self-hosted)
pub fn is_sync_configured() -> bool {
  // Cloud backup is a plan capability. Gating on the capability — not just
  // "is paid" — keeps this correct if a plan without cloud backup is ever
  // added.
  if crate::cloud_auth::CLOUD_AUTH.can_use_cloud_backup_sync() {
    return true;
  }
  let manager = SettingsManager::instance();
  if let Ok(settings) = manager.load_settings() {
    return settings.sync_server_url.is_some();
  }
  false
}

/// Whether turning sync on would go to Donut cloud on a plan without cloud
/// backup: signed in, and neither the plan nor a self-hosted server gives
/// this device a place to sync.
pub async fn sync_needs_cloud_backup_plan() -> bool {
  crate::cloud_auth::CLOUD_AUTH.is_logged_in().await && !is_sync_configured()
}

#[derive(Clone)]
pub struct SyncEngine {
  pub(super) client: SyncClient,
  /// A team launcher's engine: the team's copy of every setting wins, and
  /// only what a session changed goes up (`team_roles.rs`).
  pub(super) read_only: bool,
  /// It signs in with a Donut account, so the member's rules hold for it.
  pub(super) team_seat: bool,
  /// Another device's write got in first: its copy also wins a tie.
  pub(super) yields_ties: bool,
}

impl SyncEngine {
  pub fn new(server_url: String, token: String) -> Self {
    Self {
      client: SyncClient::new(server_url, token),
      read_only: false,
      team_seat: false,
      yields_ties: false,
    }
  }

  /// Whether the remote copy replaces the local one when both exist. On a
  /// read-only engine any difference does, so a local change never sticks.
  pub(super) fn remote_wins(&self, local_updated_at: u64, remote_updated_at: u64) -> bool {
    remote_updated_at > local_updated_at
      || (self.yields_ties && remote_updated_at == local_updated_at)
      || (self.read_only && local_updated_at != remote_updated_at)
  }

  /// This engine for a second try, after a checked write was refused.
  pub(super) fn after_conflict(&self) -> Self {
    Self {
      yields_ties: true,
      ..self.clone()
    }
  }

  /// This engine for the object at `key`, by the member's rules. `may` says
  /// whether a right is theirs there. Without the right to change it, the
  /// team's copy wins as on a launcher seat.
  pub(super) async fn held_to_rules(
    &self,
    key: &str,
    may: impl Fn(Right) -> bool,
  ) -> SyncResult<Self> {
    let mut held = self.clone();
    if self.team_seat && crate::team_rules::are_set() {
      let needed = if self.client.stat(key).await?.exists {
        Right::Edit
      } else {
        Right::Create
      };
      held.read_only = crate::team_roles::is_read_only() || !may(needed);
    }
    Ok(held)
  }

  /// Whether this engine must leave the remote copy of `what` alone.
  pub(super) fn skips_remote_write(&self, what: &str) -> bool {
    if self.read_only {
      log::debug!("Sync write skipped, the team role or rules do not allow it {what}");
    }
    self.read_only
  }

  pub async fn create_from_settings(app_handle: &tauri::AppHandle) -> Result<Self, String> {
    // Cloud auth takes priority
    if crate::cloud_auth::CLOUD_AUTH.is_logged_in().await
      && !super::account_server::self_hosted_picked().await
    {
      // The token is fetched now so a setup failure shows here; the client
      // takes a current one for each request.
      let (url, credential) = match super::account_server::configured().await {
        Some(server) => {
          crate::cloud_auth::CLOUD_AUTH
            .server_sync_token(&server)
            .await
            .map_err(|e| format!("Failed to get own server sync token: {e}"))?;
          (server.clone(), SyncCredential::Server(server))
        }
        None => {
          crate::cloud_auth::CLOUD_AUTH
            .get_or_refresh_sync_token()
            .await
            .map_err(|e| format!("Failed to get cloud sync token: {e}"))?
            .ok_or_else(|| "Cloud sync token not available".to_string())?;
          (
            crate::cloud_auth::CLOUD_SYNC_URL.to_string(),
            SyncCredential::Cloud,
          )
        }
      };
      let mut engine = Self {
        client: SyncClient::shared(url, credential),
        read_only: false,
        team_seat: true,
        yields_ties: false,
      };
      engine.read_only = crate::team_roles::is_read_only();
      return Ok(engine);
    }

    // Fall back to self-hosted settings
    let manager = SettingsManager::instance();
    let settings = manager
      .load_settings()
      .map_err(|e| format!("Failed to load settings: {e}"))?;

    let server_url = settings
      .sync_server_url
      .ok_or_else(|| "Sync server URL not configured".to_string())?;

    let token = manager
      .get_sync_token(app_handle)
      .await
      .map_err(|e| format!("Failed to get sync token: {e}"))?
      .ok_or_else(|| "Sync token not configured".to_string())?;

    Ok(Self {
      client: SyncClient::shared(server_url, SyncCredential::Fixed(token)),
      read_only: false,
      team_seat: false,
      yields_ties: false,
    })
  }

  /// Get the key prefix for team profiles. Returns empty string for personal profiles.
  pub(super) async fn get_team_key_prefix(profile: &BrowserProfile) -> String {
    if profile.created_by_id.is_some() {
      if let Some(auth) = crate::cloud_auth::CLOUD_AUTH.get_user().await {
        if let Some(team_id) = &auth.user.team_id {
          return format!("teams/{}/", team_id);
        }
      }
    }
    String::new()
  }

  /// Whether the signed-in account holds a team seat, where access by group
  /// applies.
  pub(super) async fn is_team_seat() -> bool {
    crate::cloud_auth::CLOUD_AUTH
      .get_user()
      .await
      .is_some_and(|auth| auth.user.team_id.is_some())
  }

  /// The key that seals an end-to-end encrypted profile's files, or `None`.
  pub(super) fn profile_encryption_key(profile: &BrowserProfile) -> SyncResult<Option<[u8; 32]>> {
    if !profile.is_encrypted_sync() {
      return Ok(None);
    }
    let password = encryption::load_e2e_password()
      .map_err(|e| SyncError::InvalidData(format!("Failed to load E2E password: {e}")))?
      .ok_or_else(|| {
        let _ = events::emit("profile-sync-e2e-password-required", ());
        SyncError::InvalidData("E2E password not set".to_string())
      })?;
    let salt = profile.encryption_salt.as_deref().ok_or_else(|| {
      SyncError::InvalidData("Encryption salt missing on encrypted profile".to_string())
    })?;
    let key = encryption::derive_profile_key(&password, salt)
      .map_err(|e| SyncError::InvalidData(format!("Key derivation failed: {e}")))?;
    Ok(Some(key))
  }

  /// Check if this is a self-hosted sync (no cloud login).
  pub(super) async fn is_self_hosted_sync() -> bool {
    !crate::cloud_auth::CLOUD_AUTH.is_logged_in().await
  }

  /// Resolve a remote config object's user-edit timestamp (`updated_at`) for
  /// conflict resolution. Prefers the value from S3 object metadata returned by
  /// the HEAD (`stat`) — no body transfer. Falls back to downloading and
  /// decrypting the small JSON body and reading its embedded `updated_at` (for
  /// older self-hosted servers that don't surface metadata). Legacy objects with
  /// neither resolve to 0, so any real local edit (`updated_at` > 0) wins.
  pub(super) async fn remote_updated_at(&self, stat: &StatResponse, remote_key: &str) -> u64 {
    if let Some(meta) = &stat.metadata {
      if let Some(v) = meta
        .get(UPDATED_AT_META_KEY)
        .and_then(|s| s.parse::<u64>().ok())
      {
        return v;
      }
    }
    // Fallback: read updated_at from the (small) JSON body.
    if let Ok(presign) = self.client.presign_download(remote_key).await {
      if let Ok(raw) = self.client.download_bytes(&presign.url).await {
        if let Ok(data) = encryption::maybe_unseal_after_download(&raw) {
          if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&data) {
            if let Some(u) = val.get("updated_at").and_then(|x| x.as_u64()) {
              return u;
            }
          }
        }
      }
    }
    0
  }

  /// Upload a small config JSON blob (proxy/vpn/group/extension/extension-group/
  /// profile metadata), signing its `updated_at` into S3 object metadata so
  /// future reconciles can compare via HEAD without downloading the body. The
  /// body is sealed (E2E) exactly as before; only a plaintext unix timestamp
  /// lives in the object metadata.
  pub(super) async fn upload_config_json(
    &self,
    remote_key: &str,
    json: &str,
    updated_at: u64,
    expected: Expected,
  ) -> SyncResult<()> {
    self
      .upload_config_json_with(remote_key, json, updated_at, HashMap::new(), expected)
      .await
  }

  /// `upload_config_json`, with more plain-text object metadata.
  pub(super) async fn upload_config_json_with(
    &self,
    remote_key: &str,
    json: &str,
    updated_at: u64,
    mut meta: HashMap<String, String>,
    expected: Expected,
  ) -> SyncResult<()> {
    if self.skips_remote_write(&format!("key={remote_key}")) {
      return Ok(());
    }
    let (payload, content_type) = encryption::maybe_seal_for_upload(json.as_bytes())
      .map_err(|e| SyncError::InvalidData(format!("Failed to seal config: {e}")))?;
    meta.insert(UPDATED_AT_META_KEY.to_string(), updated_at.to_string());
    if self.client.can_publish().await {
      return self
        .client
        .put_small(BatchItem {
          key: remote_key.to_string(),
          data: payload,
          content_type: Some(content_type.to_string()),
          metadata: Some(meta),
          expected,
        })
        .await;
    }
    let wants_group = meta.contains_key(GROUP_ID_META_KEY);
    let presign = self
      .client
      .presign_upload_with_metadata(remote_key, Some(content_type), Some(meta))
      .await?;
    if wants_group {
      let kept = presign
        .metadata
        .as_ref()
        .is_some_and(|signed| signed.contains_key(GROUP_ID_META_KEY));
      GROUP_META_UNSUPPORTED.store(!kept, std::sync::atomic::Ordering::Relaxed);
    }
    self
      .client
      .upload_bytes_with_metadata(
        &presign.url,
        presign.transfer.as_ref(),
        &payload,
        Some(content_type),
        presign.metadata.as_ref(),
      )
      .await?;
    Ok(())
  }

  /// Whether a remote tombstone forbids syncing this config entity right now.
  ///
  /// Every `sync_X` reconciles local against remote by presence alone, so
  /// without this a device that has not yet drained its tombstone queue
  /// re-uploads an entity another device just deleted, then downloads its own
  /// resurrection back once the drain removes the local copy. The delete never
  /// sticks on either side.
  ///
  /// A failed stat is propagated, not swallowed, so the pass is reported as
  /// failed rather than as a silent success. A caller that cannot propagate
  /// treats the error as blocking: a skipped pass is retried, a resurrection is
  /// not self-correcting.
  pub(super) async fn tombstone_blocks(
    &self,
    kind: &str,
    id: &str,
    local_updated_at: u64,
  ) -> SyncResult<bool> {
    let tombstone_key = format!("tombstones/{}/{}.json", kind, id);
    let stat = match self.client.stat(&tombstone_key).await {
      Ok(stat) => {
        TOMBSTONE_CHECK.succeeded(&format!("key={tombstone_key}"));
        stat
      }
      Err(e) => {
        TOMBSTONE_CHECK.failed(&format!("key={tombstone_key}"), &e);
        return Err(e);
      }
    };
    let written_at = stat.last_modified.as_deref().and_then(rfc3339_secs);
    let blocked = tombstone_outranks_local(stat.exists, written_at, local_updated_at);
    if blocked {
      log::debug!("Sync skipped, deleted remotely kind={kind} id={id}");
    }
    Ok(blocked)
  }

  pub(super) async fn sync_proxy(
    &self,
    proxy_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let proxy_manager = &crate::proxy_manager::PROXY_MANAGER;
    let proxies = proxy_manager.get_stored_proxies();
    let local_proxy = proxies.iter().find(|p| p.id == proxy_id).cloned();

    let local_updated_at = local_proxy.as_ref().and_then(|p| p.updated_at).unwrap_or(0);
    if self
      .tombstone_blocks("proxies", proxy_id, local_updated_at)
      .await?
    {
      return Ok(());
    }

    let remote_key = format!("proxies/{}.json", proxy_id);
    let stat = self.client.stat(&remote_key).await?;

    match (local_proxy, stat.exists) {
      (Some(proxy), true) => {
        // Both exist - resolve by user-edit timestamp (last-write-wins).
        let remote_updated = self.remote_updated_at(&stat, &remote_key).await;

        if self.remote_wins(local_updated_at, remote_updated) {
          super::conflicts::note_download(
            self.read_only,
            "proxy",
            proxy_id,
            Some(&proxy.name),
            local_updated_at,
            proxy.last_sync,
            remote_updated,
          );
          self.download_proxy(proxy_id, app_handle).await?;
        } else if local_updated_at > remote_updated {
          self.upload_proxy(&proxy, stat.as_expected()).await?;
        }
      }
      (Some(proxy), false) => {
        // Only local exists - upload
        self.upload_proxy(&proxy, stat.as_expected()).await?;
      }
      (None, true) => {
        // Only remote exists - download
        self.download_proxy(proxy_id, app_handle).await?;
      }
      (None, false) => {
        // Neither exists - nothing to do
        log::debug!("Sync no-op, missing on both sides proxy={proxy_id}");
      }
    }

    Ok(())
  }

  async fn upload_proxy(
    &self,
    proxy: &crate::proxy_manager::StoredProxy,
    expected: Expected,
  ) -> SyncResult<()> {
    let mut updated_proxy = proxy.clone();
    updated_proxy.last_sync = Some(
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs(),
    );

    let json = serde_json::to_string_pretty(&updated_proxy)
      .map_err(|e| SyncError::SerializationError(format!("Failed to serialize proxy: {e}")))?;

    let remote_key = format!("proxies/{}.json", proxy.id);
    self
      .upload_config_json(
        &remote_key,
        &json,
        updated_proxy.updated_at.unwrap_or(0),
        expected,
      )
      .await?;

    // Update local proxy with new last_sync (always write plaintext locally)
    let proxy_manager = &crate::proxy_manager::PROXY_MANAGER;
    let proxy_file = proxy_manager.get_proxy_file_path(&proxy.id);
    fs::write(&proxy_file, &json).map_err(|e| {
      SyncError::IoError(format!(
        "Failed to update proxy file {}: {e}",
        proxy_file.display()
      ))
    })?;

    log::info!("Proxy uploaded proxy={}", proxy.id);
    crate::cookie_bot::report_profiles_using_proxy(&proxy.id);
    Ok(())
  }

  async fn download_proxy(
    &self,
    proxy_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let remote_key = format!("proxies/{}.json", proxy_id);
    let presign = self.client.presign_download(&remote_key).await?;
    let raw = self.client.download_bytes(&presign.url).await?;

    let data = encryption::maybe_unseal_after_download(&raw)
      .map_err(|e| SyncError::InvalidData(format!("Failed to unseal proxy: {e}")))?;

    let mut proxy: crate::proxy_manager::StoredProxy = serde_json::from_slice(&data)
      .map_err(|e| SyncError::SerializationError(format!("Failed to parse proxy JSON: {e}")))?;

    proxy.last_sync = Some(super::conflicts::synced_at(proxy.updated_at));

    // The id names the file below, and the JSON came from the server.
    if !crate::app_dirs::is_plain_path_part(&proxy.id) {
      return Err(SyncError::InvalidData(
        "Remote proxy has an unsafe id".to_string(),
      ));
    }

    let proxy_manager = &crate::proxy_manager::PROXY_MANAGER;
    let proxy_file = proxy_manager.get_proxy_file_path(&proxy.id);
    if let Some(parent) = proxy_file.parent() {
      fs::create_dir_all(parent).map_err(|e| {
        SyncError::IoError(format!(
          "Failed to create proxy directory {}: {e}",
          parent.display()
        ))
      })?;
    }

    let json = serde_json::to_string_pretty(&proxy)
      .map_err(|e| SyncError::SerializationError(format!("Failed to serialize proxy: {e}")))?;
    fs::write(&proxy_file, &json).map_err(|e| {
      SyncError::IoError(format!(
        "Failed to write proxy file {}: {e}",
        proxy_file.display()
      ))
    })?;

    // Keep the in-memory cache in sync with disk. Without this, get_stored_proxies
    // (which reads only the in-memory map) never sees the downloaded proxy until
    // restart, so check_for_missing_synced_entities/sync_proxy treat it as
    // missing every pass and re-download it forever. Mirrors download_group/
    // download_vpn/download_extension.
    proxy_manager.upsert_stored_proxy(proxy.clone());

    // Emit event for UI update
    if let Some(_handle) = app_handle {
      let _ = events::emit("stored-proxies-changed", ());
      let _ = events::emit(
        "proxy-sync-status",
        serde_json::json!({
          "id": proxy_id,
          "status": "synced"
        }),
      );
    }

    log::info!("Proxy downloaded proxy={proxy_id}");
    Ok(())
  }

  pub(super) async fn sync_group(
    &self,
    group_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let local_group = {
      let group_manager = crate::group_manager::GROUP_MANAGER.lock().unwrap();
      let groups = group_manager.get_all_groups().unwrap_or_default();
      groups.into_iter().find(|g| g.id == group_id)
    };

    let local_updated_at = local_group.as_ref().and_then(|g| g.updated_at).unwrap_or(0);
    if self
      .tombstone_blocks("groups", group_id, local_updated_at)
      .await?
    {
      return Ok(());
    }

    let remote_key = format!("groups/{}.json", group_id);
    let stat = self.client.stat(&remote_key).await?;

    match (local_group, stat.exists) {
      (Some(group), true) => {
        // Both exist - resolve by user-edit timestamp (last-write-wins).
        let remote_updated = self.remote_updated_at(&stat, &remote_key).await;

        if self.remote_wins(local_updated_at, remote_updated) {
          super::conflicts::note_download(
            self.read_only,
            "group",
            group_id,
            Some(&group.name),
            local_updated_at,
            group.last_sync,
            remote_updated,
          );
          self.download_group(group_id, app_handle).await?;
        } else if local_updated_at > remote_updated {
          self.upload_group(&group, stat.as_expected()).await?;
        }
      }
      (Some(group), false) => {
        // Only local exists - upload
        self.upload_group(&group, stat.as_expected()).await?;
      }
      (None, true) => {
        // Only remote exists - download
        self.download_group(group_id, app_handle).await?;
      }
      (None, false) => {
        // Neither exists - nothing to do
        log::debug!("Sync no-op, missing on both sides group={group_id}");
      }
    }

    Ok(())
  }

  async fn upload_group(
    &self,
    group: &crate::group_manager::ProfileGroup,
    expected: Expected,
  ) -> SyncResult<()> {
    let mut updated_group = group.clone();
    updated_group.last_sync = Some(
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs(),
    );

    let json = serde_json::to_string_pretty(&updated_group)
      .map_err(|e| SyncError::SerializationError(format!("Failed to serialize group: {e}")))?;

    let remote_key = format!("groups/{}.json", group.id);
    self
      .upload_config_json(
        &remote_key,
        &json,
        updated_group.updated_at.unwrap_or(0),
        expected,
      )
      .await?;

    // Update local group with new last_sync
    {
      let group_manager = crate::group_manager::GROUP_MANAGER.lock().unwrap();
      if let Err(e) = group_manager.update_group_internal(&updated_group) {
        log::warn!("Group last_sync not saved group={} err=\"{e}\"", group.id);
      }
    }

    log::info!("Group uploaded group={}", group.id);
    Ok(())
  }

  async fn download_group(
    &self,
    group_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let remote_key = format!("groups/{}.json", group_id);
    let presign = self.client.presign_download(&remote_key).await?;
    let raw = self.client.download_bytes(&presign.url).await?;

    let data = encryption::maybe_unseal_after_download(&raw)
      .map_err(|e| SyncError::InvalidData(format!("Failed to unseal group: {e}")))?;

    let mut group: crate::group_manager::ProfileGroup = serde_json::from_slice(&data)
      .map_err(|e| SyncError::SerializationError(format!("Failed to parse group JSON: {e}")))?;

    group.last_sync = Some(super::conflicts::synced_at(group.updated_at));

    // Save or update local group
    {
      let group_manager = crate::group_manager::GROUP_MANAGER.lock().unwrap();
      if let Err(e) = group_manager.upsert_group_internal(&group) {
        log::warn!("Downloaded group not saved group={group_id} err=\"{e}\"");
      }
    }

    // Emit event for UI update
    if let Some(_handle) = app_handle {
      let _ = events::emit("groups-changed", ());
      let _ = events::emit(
        "group-sync-status",
        serde_json::json!({
          "id": group_id,
          "status": "synced"
        }),
      );
    }

    log::info!("Group downloaded group={group_id}");
    Ok(())
  }

  pub async fn delete_profile(&self, profile_id: &str) -> SyncResult<()> {
    if self.skips_remote_write(&format!("profile={profile_id}")) {
      return Ok(());
    }
    let _ended = end_sync(profile_id, LAST_REQUESTS_LIMIT).await;
    let prefix = format!("profiles/{}/", profile_id);
    let tombstone_key = format!("tombstones/profiles/{}.json", profile_id);

    let result = self
      .client
      .delete_prefix(&prefix, Some(&tombstone_key))
      .await?;

    log::info!(
      "Profile deleted from cloud profile={profile_id} objects={}",
      result.deleted_count
    );

    // Also delete from team path if user is on a team
    if let Some(auth) = crate::cloud_auth::CLOUD_AUTH.get_user().await {
      if let Some(team_id) = &auth.user.team_id {
        let team_prefix = format!("teams/{}/profiles/{}/", team_id, profile_id);
        let team_tombstone = format!("teams/{}/tombstones/profiles/{}.json", team_id, profile_id);
        let team_result = self
          .client
          .delete_prefix(&team_prefix, Some(&team_tombstone))
          .await?;
        if team_result.deleted_count > 0 {
          log::info!(
            "Profile deleted from team cloud profile={profile_id} objects={}",
            team_result.deleted_count
          );
        }
      }
    }

    Ok(())
  }

  /// Whether the cloud still holds a tombstone for `profile`, personal or team.
  /// A failed check counts as no: a skipped erase is retried by the next
  /// reconcile, and an erase cannot be undone.
  pub async fn profile_tombstone_exists(&self, profile: &BrowserProfile) -> bool {
    for key in Self::profile_tombstone_keys(profile).await {
      match self.client.stat_now(&key).await {
        Ok(stat) if stat.exists => {
          TOMBSTONE_CHECK.succeeded(&format!("key={key}"));
          return true;
        }
        Ok(_) => TOMBSTONE_CHECK.succeeded(&format!("key={key}")),
        Err(e) => {
          TOMBSTONE_CHECK.failed(&format!("key={key}"), e);
          return false;
        }
      }
    }
    false
  }

  async fn delete_profile_tombstones(&self, profile: &BrowserProfile) -> SyncResult<()> {
    if self.skips_remote_write(&format!("tombstone profile={}", profile.id)) {
      return Ok(());
    }
    for key in Self::profile_tombstone_keys(profile).await {
      self.client.delete(&key, None).await?;
    }
    Ok(())
  }

  async fn profile_tombstone_keys(profile: &BrowserProfile) -> Vec<String> {
    let profile_id = profile.id.to_string();
    let mut keys = vec![format!("tombstones/profiles/{profile_id}.json")];
    let key_prefix = Self::get_team_key_prefix(profile).await;
    if !key_prefix.is_empty() {
      keys.push(format!("{key_prefix}tombstones/profiles/{profile_id}.json"));
    }
    keys
  }

  pub(super) async fn sync_vpn(
    &self,
    vpn_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let local_vpn = {
      let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
      storage.load_config(vpn_id).ok()
    };

    let local_updated_at = local_vpn.as_ref().and_then(|v| v.updated_at).unwrap_or(0);
    if self
      .tombstone_blocks("vpns", vpn_id, local_updated_at)
      .await?
    {
      return Ok(());
    }

    let remote_key = format!("vpns/{}.json", vpn_id);
    let stat = self.client.stat(&remote_key).await?;

    match (local_vpn, stat.exists) {
      (Some(vpn), true) => {
        // Both exist - resolve by user-edit timestamp (last-write-wins).
        let remote_updated = self.remote_updated_at(&stat, &remote_key).await;

        if self.remote_wins(local_updated_at, remote_updated) {
          super::conflicts::note_download(
            self.read_only,
            "vpn",
            vpn_id,
            Some(&vpn.name),
            local_updated_at,
            vpn.last_sync,
            remote_updated,
          );
          self.download_vpn(vpn_id, app_handle).await?;
        } else if local_updated_at > remote_updated {
          self.upload_vpn(&vpn, stat.as_expected()).await?;
        }
      }
      (Some(vpn), false) => {
        self.upload_vpn(&vpn, stat.as_expected()).await?;
      }
      (None, true) => {
        self.download_vpn(vpn_id, app_handle).await?;
      }
      (None, false) => {
        log::debug!("Sync no-op, missing on both sides vpn={vpn_id}");
      }
    }

    Ok(())
  }

  async fn upload_vpn(&self, vpn: &crate::vpn::VpnConfig, expected: Expected) -> SyncResult<()> {
    let now = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap()
      .as_secs();

    let mut updated_vpn = vpn.clone();
    updated_vpn.last_sync = Some(now);

    let json = serde_json::to_string_pretty(&updated_vpn)
      .map_err(|e| SyncError::SerializationError(format!("Failed to serialize VPN: {e}")))?;

    let remote_key = format!("vpns/{}.json", vpn.id);
    self
      .upload_config_json(
        &remote_key,
        &json,
        updated_vpn.updated_at.unwrap_or(0),
        expected,
      )
      .await?;

    // Update local VPN with new last_sync
    {
      let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
      if let Err(e) = storage.update_sync_fields(&vpn.id, vpn.sync_enabled, Some(now)) {
        log::warn!("VPN last_sync not saved vpn={} err=\"{e}\"", vpn.id);
      }
    }

    log::info!("VPN uploaded vpn={}", vpn.id);
    crate::cookie_bot::report_profiles_using_vpn(&vpn.id);
    Ok(())
  }

  async fn download_vpn(
    &self,
    vpn_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let remote_key = format!("vpns/{}.json", vpn_id);
    let presign = self.client.presign_download(&remote_key).await?;
    let raw = self.client.download_bytes(&presign.url).await?;

    let data = encryption::maybe_unseal_after_download(&raw)
      .map_err(|e| SyncError::InvalidData(format!("Failed to unseal VPN: {e}")))?;

    let mut vpn: crate::vpn::VpnConfig = serde_json::from_slice(&data)
      .map_err(|e| SyncError::SerializationError(format!("Failed to parse VPN JSON: {e}")))?;

    // Sync is not a second way in for a config the import path refuses: a
    // multi-peer file resolves to whichever peer is listed last at connect
    // time, which is not the tunnel its author described.
    crate::vpn::VpnStorage::ensure_single_peer(vpn.vpn_type, &vpn.config_data)
      .map_err(|e| SyncError::InvalidData(format!("Rejected synced VPN {vpn_id}: {e}")))?;

    vpn.last_sync = Some(super::conflicts::synced_at(vpn.updated_at));
    vpn.sync_enabled = true;

    // Save via VPN storage (handles encryption)
    {
      let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
      if let Err(e) = storage.save_config(&vpn) {
        log::warn!("Downloaded VPN not saved vpn={vpn_id} err=\"{e}\"");
      }
    }

    // Emit event for UI update
    if let Some(_handle) = app_handle {
      let _ = events::emit("vpn-configs-changed", ());
      let _ = events::emit(
        "vpn-sync-status",
        serde_json::json!({
          "id": vpn_id,
          "status": "synced"
        }),
      );
    }

    log::info!("VPN downloaded vpn={vpn_id}");
    Ok(())
  }

  // Extension sync

  pub(super) async fn sync_extension(
    &self,
    ext_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let local_ext = {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      manager.get_extension(ext_id).ok()
    };

    // A linked extension is an absolute path on this machine with no payload in
    // the store. Uploading it would publish metadata another device could never
    // resolve, so it stays local whatever queued this run.
    if local_ext.as_ref().is_some_and(|e| e.is_linked()) {
      return Ok(());
    }

    let local_updated_at = local_ext.as_ref().map_or(0, |e| e.updated_at);
    if self
      .tombstone_blocks("extensions", ext_id, local_updated_at)
      .await?
    {
      return Ok(());
    }

    let remote_key = format!("extensions/{}.json", ext_id);
    let stat = self.client.stat(&remote_key).await?;

    match (local_ext, stat.exists) {
      (Some(ext), true) => {
        // Both exist - resolve by user-edit timestamp (last-write-wins).
        let remote_updated = self.remote_updated_at(&stat, &remote_key).await;

        if self.remote_wins(local_updated_at, remote_updated) {
          super::conflicts::note_download(
            self.read_only,
            "extension",
            ext_id,
            Some(&ext.name),
            local_updated_at,
            ext.last_sync,
            remote_updated,
          );
          self.download_extension(ext_id, app_handle).await?;
        } else if local_updated_at > remote_updated {
          self.upload_extension(&ext, stat.as_expected()).await?;
        } else if !self.read_only {
          // Same edit on both sides. An earlier upload could still have
          // written the metadata without the file it describes, so restore
          // the file when the store does not have it.
          self.repair_extension_file(&ext).await?;
        }
      }
      (Some(ext), false) => {
        self.upload_extension(&ext, stat.as_expected()).await?;
      }
      (None, true) => {
        self.download_extension(ext_id, app_handle).await?;
      }
      (None, false) => {
        log::debug!("Sync no-op, missing on both sides extension={ext_id}");
      }
    }

    Ok(())
  }

  async fn upload_extension(
    &self,
    ext: &crate::extension_manager::Extension,
    expected: Expected,
  ) -> SyncResult<()> {
    let now = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap()
      .as_secs();

    let mut updated_ext = ext.clone();
    updated_ext.last_sync = Some(now);

    let json = serde_json::to_string_pretty(&updated_ext)
      .map_err(|e| SyncError::SerializationError(format!("Failed to serialize extension: {e}")))?;

    // The file goes up before the metadata that names it. Metadata in the store
    // is how every later pass decides there is nothing left to upload, so it
    // must never exist without its file: a failed file upload leaves no
    // metadata, and the next pass uploads both again.
    self.upload_extension_file(ext).await?;

    let remote_key = format!("extensions/{}.json", ext.id);
    self
      .upload_config_json(&remote_key, &json, updated_ext.updated_at, expected)
      .await?;

    // Update local extension with new last_sync
    {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      if let Err(e) = manager.update_extension_internal(&updated_ext) {
        log::warn!(
          "Extension last_sync not saved extension={} err=\"{e}\"",
          ext.id
        );
      }
    }

    log::info!("Extension uploaded extension={}", ext.id);
    Ok(())
  }

  /// Upload the extension's file when this machine has it, encrypted as a
  /// sealed envelope when E2E is on (the binary is the secret here, not just
  /// the metadata). A read-only engine uploads nothing. Returns whether a file
  /// went up.
  async fn upload_extension_file(
    &self,
    ext: &crate::extension_manager::Extension,
  ) -> SyncResult<bool> {
    if self.read_only {
      return Ok(false);
    }
    let file_path = {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      let file_dir = manager.get_file_dir_public(&ext.id);
      file_dir.join(&ext.file_name)
    };
    if !file_path.exists() {
      return Ok(false);
    }

    let file_data = fs::read(&file_path).map_err(|e| {
      SyncError::IoError(format!(
        "Failed to read extension file {}: {e}",
        file_path.display()
      ))
    })?;

    let (file_payload, file_content_type) = encryption::maybe_seal_for_upload(&file_data)
      .map_err(|e| SyncError::InvalidData(format!("Failed to seal extension file: {e}")))?;

    let file_remote_key = extension_file_key(ext);
    let file_presign = self
      .client
      .presign_upload(&file_remote_key, Some(file_content_type))
      .await?;
    self
      .client
      .upload_bytes(
        &file_presign.url,
        file_presign.transfer.as_ref(),
        &file_payload,
        Some(file_content_type),
      )
      .await?;
    Ok(true)
  }

  /// Restore the file of an extension whose metadata the store already has,
  /// when the store is missing that file.
  async fn repair_extension_file(
    &self,
    ext: &crate::extension_manager::Extension,
  ) -> SyncResult<()> {
    if self.client.stat(&extension_file_key(ext)).await?.exists {
      return Ok(());
    }
    if self.upload_extension_file(ext).await? {
      log::info!("Extension file restored extension={}", ext.id);
    }
    Ok(())
  }

  async fn download_extension(
    &self,
    ext_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let remote_key = format!("extensions/{}.json", ext_id);
    let presign = self.client.presign_download(&remote_key).await?;
    let raw = self.client.download_bytes(&presign.url).await?;
    let data = encryption::maybe_unseal_after_download(&raw)
      .map_err(|e| SyncError::InvalidData(format!("Failed to unseal extension: {e}")))?;

    let mut ext: crate::extension_manager::Extension = serde_json::from_slice(&data)
      .map_err(|e| SyncError::SerializationError(format!("Failed to parse extension JSON: {e}")))?;

    ext.last_sync = Some(super::conflicts::synced_at(Some(ext.updated_at)));
    ext.sync_enabled = true;

    // Both become path parts below, and the JSON came from the server.
    if !crate::app_dirs::is_plain_path_part(&ext.id)
      || !crate::app_dirs::is_plain_path_part(&ext.file_name)
    {
      return Err(SyncError::InvalidData(
        "Remote extension has an unsafe id or file name".to_string(),
      ));
    }

    // Download the extension file
    let file_remote_key = extension_file_key(&ext);
    let file_stat = self.client.stat(&file_remote_key).await?;
    if file_stat.exists {
      let file_presign = self.client.presign_download(&file_remote_key).await?;
      let file_raw = self.client.download_bytes(&file_presign.url).await?;
      let file_data = encryption::maybe_unseal_after_download(&file_raw)
        .map_err(|e| SyncError::InvalidData(format!("Failed to unseal extension file: {e}")))?;

      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      let file_dir = manager.get_file_dir_public(&ext.id);
      drop(manager);

      fs::create_dir_all(&file_dir).map_err(|e| {
        SyncError::IoError(format!(
          "Failed to create extension file dir {}: {e}",
          file_dir.display()
        ))
      })?;
      let file_path = file_dir.join(&ext.file_name);
      fs::write(&file_path, &file_data).map_err(|e| {
        SyncError::IoError(format!(
          "Failed to write extension file {}: {e}",
          file_path.display()
        ))
      })?;
    }

    // Save or update local extension
    {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      if let Err(e) = manager.upsert_extension_internal(&ext) {
        log::warn!("Downloaded extension not saved extension={ext_id} err=\"{e}\"");
      }
    }

    if let Some(_handle) = app_handle {
      let _ = events::emit("extensions-changed", ());
    }

    log::info!("Extension downloaded extension={ext_id}");
    Ok(())
  }

  // Extension group sync

  pub(super) async fn sync_extension_group(
    &self,
    group_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let local_group = {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      manager.get_group(group_id).ok()
    };

    let local_updated_at = local_group.as_ref().map_or(0, |g| g.updated_at);
    if self
      .tombstone_blocks("extension_groups", group_id, local_updated_at)
      .await?
    {
      return Ok(());
    }

    let remote_key = format!("extension_groups/{}.json", group_id);
    let stat = self.client.stat(&remote_key).await?;

    match (local_group, stat.exists) {
      (Some(group), true) => {
        // Both exist - resolve by user-edit timestamp (last-write-wins).
        let remote_updated = self.remote_updated_at(&stat, &remote_key).await;

        if self.remote_wins(local_updated_at, remote_updated) {
          super::conflicts::note_download(
            self.read_only,
            "extension_group",
            group_id,
            Some(&group.name),
            local_updated_at,
            group.last_sync,
            remote_updated,
          );
          self.download_extension_group(group_id, app_handle).await?;
        } else if local_updated_at > remote_updated {
          self
            .upload_extension_group(&group, stat.as_expected())
            .await?;
        }
      }
      (Some(group), false) => {
        self
          .upload_extension_group(&group, stat.as_expected())
          .await?;
      }
      (None, true) => {
        self.download_extension_group(group_id, app_handle).await?;
      }
      (None, false) => {
        log::debug!("Sync no-op, missing on both sides extension_group={group_id}");
      }
    }

    Ok(())
  }

  async fn upload_extension_group(
    &self,
    group: &crate::extension_manager::ExtensionGroup,
    expected: Expected,
  ) -> SyncResult<()> {
    let now = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap()
      .as_secs();

    let mut updated_group = group.clone();
    updated_group.last_sync = Some(now);

    let json = serde_json::to_string_pretty(&updated_group).map_err(|e| {
      SyncError::SerializationError(format!("Failed to serialize extension group: {e}"))
    })?;

    let remote_key = format!("extension_groups/{}.json", group.id);
    self
      .upload_config_json(&remote_key, &json, updated_group.updated_at, expected)
      .await?;

    // Update local group with new last_sync
    {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      if let Err(e) = manager.update_group_internal(&updated_group) {
        log::warn!(
          "Extension group last_sync not saved extension_group={} err=\"{e}\"",
          group.id
        );
      }
    }

    log::info!("Extension group uploaded extension_group={}", group.id);
    Ok(())
  }

  async fn download_extension_group(
    &self,
    group_id: &str,
    app_handle: Option<&tauri::AppHandle>,
  ) -> SyncResult<()> {
    let remote_key = format!("extension_groups/{}.json", group_id);
    let presign = self.client.presign_download(&remote_key).await?;
    let raw = self.client.download_bytes(&presign.url).await?;

    let data = encryption::maybe_unseal_after_download(&raw)
      .map_err(|e| SyncError::InvalidData(format!("Failed to unseal extension group: {e}")))?;

    let mut group: crate::extension_manager::ExtensionGroup = serde_json::from_slice(&data)
      .map_err(|e| {
        SyncError::SerializationError(format!("Failed to parse extension group JSON: {e}"))
      })?;

    group.last_sync = Some(super::conflicts::synced_at(Some(group.updated_at)));
    group.sync_enabled = true;

    // Save or update local group
    {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      if let Err(e) = manager.upsert_group_internal(&group) {
        log::warn!("Downloaded extension group not saved extension_group={group_id} err=\"{e}\"");
      }
    }

    if let Some(_handle) = app_handle {
      let _ = events::emit("extensions-changed", ());
    }

    log::info!("Extension group downloaded extension_group={group_id}");
    Ok(())
  }

  /// Remove the tombstone a delete wrote under `tombstones/<folder>/<id>.json`.
  /// An entity restored from the trash keeps its id, and the tombstone would
  /// keep it off every other device. Unlike `clear_config_tombstone`, a
  /// failure is returned, so the restore can keep sync off.
  pub async fn delete_config_tombstone(&self, folder: &str, id: &str) -> SyncResult<()> {
    if self.skips_remote_write(&format!("tombstone {folder}={id}")) {
      return Ok(());
    }
    self
      .client
      .delete(&format!("tombstones/{folder}/{id}.json"), None)
      .await?;
    Ok(())
  }

  /// Whether `tombstones/<folder>/<id>.json` is still in the cloud. A
  /// tombstone event can be stale: a restore from the trash removes it and
  /// the entity is live again. A check that fails counts as gone, so a doubt
  /// keeps the local copy, as for profiles.
  /// `None` when the cloud could not be asked.
  pub async fn config_tombstone_exists(&self, folder: &str, id: &str) -> Option<bool> {
    let key = format!("tombstones/{folder}/{id}.json");
    match self.client.stat_now(&key).await {
      Ok(stat) => {
        TOMBSTONE_CHECK.succeeded(&format!("key={key}"));
        Some(stat.exists)
      }
      Err(e) => {
        TOMBSTONE_CHECK.failed(&format!("key={key}"), e);
        None
      }
    }
  }

  /// Download a profile from S3 if it exists remotely but not locally
  pub async fn download_profile_if_missing(
    &self,
    profile_id: &str,
    key_prefix: &str,
  ) -> SyncResult<bool> {
    let started = Instant::now();
    let profile_manager = ProfileManager::instance();
    let profiles_dir = profile_manager.get_profiles_dir();
    let profile_dir = profiles_dir.join(profile_id);

    // Check if profile exists locally
    let profile_uuid = uuid::Uuid::parse_str(profile_id)
      .map_err(|_| SyncError::InvalidData(format!("Invalid profile ID format: {}", profile_id)))?;

    let profiles = profile_manager
      .list_profiles()
      .map_err(|e| SyncError::IoError(format!("Failed to list profiles: {e}")))?;

    let exists_locally = profiles.iter().any(|p| p.id == profile_uuid);

    if exists_locally {
      log::debug!("Missing-profile download skipped: exists locally profile={profile_id}");
      return Ok(false);
    }

    // Check if profile exists remotely
    let manifest_key = format!("{}profiles/{}/manifest.json", key_prefix, profile_id);
    let stat = self.client.stat(&manifest_key).await?;

    if !stat.exists {
      log::debug!("Missing-profile download skipped: not in cloud profile={profile_id}");
      return Ok(false);
    }

    // Download metadata.json first to get profile info
    let metadata_key = format!("{}profiles/{}/metadata.json", key_prefix, profile_id);
    let metadata_stat = self.client.stat(&metadata_key).await?;

    if !metadata_stat.exists {
      log::warn!("Cloud profile has a manifest but no metadata, skipped profile={profile_id}");
      return Ok(false);
    }

    let metadata_presign = self.client.presign_download(&metadata_key).await?;
    let metadata_raw = self.client.download_bytes(&metadata_presign.url).await?;
    // Unseal E2E-encrypted metadata before parsing — otherwise an encrypted
    // envelope fails to deserialize and the missing profile never downloads to
    // this device. Plaintext (legacy) metadata passes through.
    let metadata_data = encryption::maybe_unseal_after_download(&metadata_raw).map_err(|e| {
      if e.contains("ENCRYPTION_PASSWORD_REQUIRED") {
        let _ = events::emit("profile-sync-e2e-password-required", ());
      }
      SyncError::InvalidData(format!("Failed to unseal profile metadata: {e}"))
    })?;
    let mut profile: BrowserProfile = serde_json::from_slice(&metadata_data)
      .map_err(|e| SyncError::SerializationError(format!("Failed to parse metadata: {e}")))?;
    let from_cloud = profile.clone();

    // A profile bound to another OS, or one the member may not run: save
    // metadata only, skip manifest + file downloads. A Wayfern profile from
    // any OS downloads in full below.
    let group = metadata_stat
      .metadata
      .as_ref()
      .and_then(|meta| meta.get(GROUP_ID_META_KEY));
    let may_start = !self.team_seat
      || crate::team_rules::may_in_cloud(Right::Start, profile_id, group.map(String::as_str));
    if !syncs_browser_files(&profile) || !may_start {
      fs::create_dir_all(&profile_dir).map_err(|e| {
        SyncError::IoError(format!(
          "Failed to create profile directory {}: {e}",
          profile_dir.display()
        ))
      })?;

      if profile.sync_mode == SyncMode::Disabled {
        profile.sync_mode = SyncMode::Regular;
      }
      profile.last_sync = Some(
        std::time::SystemTime::now()
          .duration_since(std::time::UNIX_EPOCH)
          .unwrap()
          .as_secs(),
      );

      profile_manager
        .save_profile(&profile)
        .map_err(|e| SyncError::IoError(format!("Failed to save cross-OS profile: {e}")))?;
      Agreed::note(&from_cloud);
      crate::profile::origin::record_in(&profile_dir, crate::profile::origin::Origin::SyncedDown);

      let _ = events::emit("profiles-changed", ());
      let _ = events::emit(
        "profile-sync-status",
        serde_json::json!({
          "profile_id": profile_id,
          "profile_name": profile.name,
          "status": "synced"
        }),
      );

      log::info!(
        "Profile metadata downloaded without its files profile={profile_id} may_start={may_start} host_os={:?}",
        profile.host_os
      );
      return Ok(true);
    }

    // Derive encryption key before downloading manifest if profile uses encrypted sync.
    // The manifest itself may be encrypted (new behavior) or plaintext (backwards compat).
    let encryption_key = if profile.is_encrypted_sync() {
      let password = encryption::load_e2e_password()
        .map_err(|e| SyncError::InvalidData(format!("Failed to load E2E password: {e}")))?
        .ok_or_else(|| {
          let _ = events::emit("profile-sync-e2e-password-required", ());
          SyncError::InvalidData(
            "Remote profile is encrypted but no E2E password is set".to_string(),
          )
        })?;
      let salt = profile.encryption_salt.as_deref().ok_or_else(|| {
        SyncError::InvalidData("Encryption salt missing on encrypted profile".to_string())
      })?;
      let key = encryption::derive_profile_key(&password, salt)
        .map_err(|e| SyncError::InvalidData(format!("Key derivation failed: {e}")))?;
      Some(key)
    } else {
      None
    };

    // Download manifest (may be encrypted for e2e profiles)
    let manifest = self
      .download_manifest(&manifest_key, encryption_key.as_ref())
      .await?;
    let Some(stored) = manifest else {
      return Err(SyncError::InvalidData(
        "Remote manifest not found".to_string(),
      ));
    };

    // Ensure profile directory exists
    fs::create_dir_all(&profile_dir).map_err(|e| {
      SyncError::IoError(format!(
        "Failed to create profile directory {}: {e}",
        profile_dir.display()
      ))
    })?;

    let manifest = &stored.manifest;
    let total_size: u64 = manifest.files.iter().map(|f| f.size).sum();
    self
      .download_all_files(&profile, &profile_dir, &stored, encryption_key, key_prefix)
      .await?;

    // Verify critical files after download
    let os_crypt_key_path = profile_dir.join("profile").join("os_crypt_key");
    let cookies_path =
      crate::cookie_manager::CookieManager::wayfern_cookie_path(&profile_dir.join("profile"));
    let has_os_crypt_key = os_crypt_key_path.exists();
    let cookies_bytes = fs::metadata(&cookies_path).ok().map(|meta| meta.len());
    if !has_os_crypt_key || cookies_bytes.is_none() {
      log::warn!(
        "Downloaded profile lacks critical files profile={profile_id} os_crypt_key={has_os_crypt_key} cookies={}",
        cookies_bytes.is_some()
      );
    }

    // Set sync mode and save profile
    if profile.sync_mode == SyncMode::Disabled {
      profile.sync_mode = if manifest.encrypted {
        SyncMode::Encrypted
      } else {
        SyncMode::Regular
      };
    }
    profile.last_sync = Some(
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs(),
    );

    profile_manager
      .save_profile(&profile)
      .map_err(|e| SyncError::IoError(format!("Failed to save downloaded profile: {e}")))?;
    Agreed::note(&from_cloud);
    crate::profile::origin::record_in(&profile_dir, crate::profile::origin::Origin::SyncedDown);

    let _ = events::emit("profiles-changed", ());
    let _ = events::emit(
      "profile-sync-status",
      serde_json::json!({
        "profile_id": profile_id,
        "profile_name": profile.name,
        "status": "synced"
      }),
    );

    log::info!(
      "Missing profile downloaded profile={profile_id} files={} bytes={total_size} cookies_bytes={} elapsed_ms={}",
      manifest.files.len(),
      cookies_bytes.unwrap_or(0),
      started.elapsed().as_millis()
    );
    Ok(true)
  }

  /// Downloads a profile another device made while this one runs. Whether it
  /// is here now.
  pub async fn download_new_profile(&self, profile_id: &str) -> SyncResult<bool> {
    if self.bring_down_profile(profile_id, "").await? {
      return Ok(true);
    }
    let team_id = crate::cloud_auth::CLOUD_AUTH
      .get_user()
      .await
      .and_then(|auth| auth.user.team_id);
    match team_id {
      Some(team_id) => {
        self
          .bring_down_profile(profile_id, &format!("teams/{team_id}/"))
          .await
      }
      None => Ok(false),
    }
  }

  /// `download_profile_if_missing`, unless the profile was deleted. A
  /// manifest left under a tombstone is what a cut-off delete leaves behind:
  /// downloading it would bring the profile back, so it is cleared instead.
  async fn bring_down_profile(&self, profile_id: &str, key_prefix: &str) -> SyncResult<bool> {
    if super::pending_deletes::list()
      .iter()
      .any(|pending| pending.profile_id == profile_id)
    {
      return Ok(false);
    }
    let mut tombstones = vec![format!("tombstones/profiles/{profile_id}.json")];
    if !key_prefix.is_empty() {
      tombstones.push(format!("{key_prefix}{}", tombstones[0]));
    }
    for tombstone in tombstones {
      if !self.client.stat(&tombstone).await?.exists {
        continue;
      }
      if !self.skips_remote_write(&format!("leftovers profile={profile_id}")) {
        let prefix = format!("{key_prefix}profiles/{profile_id}/");
        let cleared = self.client.delete_prefix(&prefix, None).await?;
        if cleared.deleted_count > 0 {
          log::info!("Leftover cloud files of a deleted profile cleared profile={profile_id}");
        }
      }
      return Ok(false);
    }
    self
      .download_profile_if_missing(profile_id, key_prefix)
      .await
  }

  /// Check for profiles that exist remotely but not locally and download them
  pub async fn check_for_missing_synced_profiles(
    &self,
    _app_handle: &tauri::AppHandle,
  ) -> SyncResult<()> {
    // List all personal profiles from S3 (paginated)
    let all_keys = self.client.keys_under("profiles/").await?;

    // Extract unique profile IDs with their key prefix
    let mut profiles_to_check: HashMap<String, String> = HashMap::new();
    for key in all_keys {
      if let Some(profile_id) = profile_manifest_id(&key) {
        profiles_to_check.insert(profile_id.to_string(), String::new());
      }
    }

    // Also list team profiles if user is on a team
    if let Some(auth) = crate::cloud_auth::CLOUD_AUTH.get_user().await {
      if let Some(team_id) = &auth.user.team_id {
        let team_prefix = format!("teams/{}/", team_id);
        let team_list_key = format!("{}profiles/", team_prefix);
        if let Ok(team_keys) = self.client.keys_under(&team_list_key).await {
          for key in team_keys {
            if let Some(profile_id) = profile_manifest_id(&key) {
              profiles_to_check.insert(profile_id.to_string(), team_prefix.clone());
            }
          }
        }
      }
    }

    let remote_count = profiles_to_check.len();

    // Deletes this device made while the cloud was out of reach. They are
    // settled before anything downloads, or the download below would bring the
    // deleted profile back. A cloud copy changed after the delete was used on
    // another device since, and wins, as a newer edit does everywhere else.
    for pending in super::pending_deletes::list() {
      let profile_id = pending.profile_id;
      let Some(key_prefix) = profiles_to_check.remove(&profile_id) else {
        log::info!("Owed cloud delete dropped: already gone profile={profile_id}");
        super::pending_deletes::forget(&profile_id);
        continue;
      };
      let manifest_key = format!("{key_prefix}profiles/{profile_id}/manifest.json");
      let changed_at = match self.client.stat(&manifest_key).await {
        Ok(stat) => stat.last_modified.as_deref().and_then(rfc3339_secs),
        Err(e) => {
          log::warn!("Owed cloud delete postponed: check failed profile={profile_id} err=\"{e}\"");
          continue;
        }
      };
      if changed_at.is_some_and(|changed| changed > pending.deleted_at) {
        log::info!("Owed cloud delete dropped: cloud copy is newer profile={profile_id}");
        super::pending_deletes::forget(&profile_id);
        profiles_to_check.insert(profile_id, key_prefix);
        continue;
      }
      match self.delete_profile(&profile_id).await {
        Ok(()) => super::pending_deletes::forget(&profile_id),
        Err(e) => log::warn!("Owed cloud delete failed again profile={profile_id} err=\"{e}\""),
      }
    }

    let local: HashSet<String> = ProfileManager::instance()
      .list_profiles()
      .map_err(|e| SyncError::IoError(format!("Failed to list profiles: {e}")))?
      .iter()
      .map(|p| p.id.to_string())
      .collect();
    let missing: Vec<(String, String)> = profiles_to_check
      .into_iter()
      .filter(|(id, _)| !local.contains(id))
      .collect();
    let bring = |(profile_id, key_prefix): (String, String)| async move {
      match self.bring_down_profile(&profile_id, &key_prefix).await {
        Ok(true) => Some(profile_id),
        Ok(false) => None,
        Err(e) => {
          log::warn!("Missing profile download failed profile={profile_id} err=\"{e}\"");
          let work = super::owed::Work::SyncProfile { id: profile_id };
          super::owed::failed(&work, &e, crate::proxy_manager::now_secs());
          None
        }
      }
    };
    let downloaded: Vec<String> = futures_util::stream::iter(missing)
      .map(bring)
      .buffer_unordered(PROFILE_DOWNLOADS_AT_ONCE)
      .filter_map(std::future::ready)
      .collect()
      .await;

    if !downloaded.is_empty() {
      log::info!(
        "Missing profile check done remote={remote_count} downloaded={} profiles={downloaded:?}",
        downloaded.len()
      );
    } else {
      log::debug!("Missing profile check done remote={remote_count} downloaded=0");
    }

    // Delete local synced profiles that have a remote tombstone (deleted on another device)
    {
      let profile_manager = ProfileManager::instance();
      let local_synced: Vec<BrowserProfile> = profile_manager
        .list_profiles()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.is_sync_enabled())
        .collect();

      let deleted_elsewhere: Vec<BrowserProfile> = futures_util::stream::iter(local_synced)
        .map(|profile| async move {
          self
            .profile_tombstone_exists(&profile)
            .await
            .then_some(profile)
        })
        .buffer_unordered(CHECKS_AT_ONCE)
        .filter_map(std::future::ready)
        .collect()
        .await;
      for profile in deleted_elsewhere {
        let pid = profile.id.to_string();
        // Read again right before deleting. A sync turned off since the check
        // means this device wrote the tombstone: it deletes the copies of
        // others, never the sender's own data.
        let still_synced = profile_manager
          .list_profiles()
          .unwrap_or_default()
          .iter()
          .any(|p| p.id == profile.id && p.is_sync_enabled());
        if !still_synced {
          log::info!("Tombstone ignored, sync turned off here profile={pid}");
          continue;
        }
        match profile_manager.delete_profile_local_only(&pid) {
          Ok(_) => log::info!("Profile deleted remotely, removed locally profile={pid}"),
          Err(e) => {
            log::warn!("Remotely deleted profile not removed locally profile={pid} err=\"{e}\"")
          }
        }
      }
    }

    // Refresh metadata for local cross-OS profiles (propagate renames, tags, notes from originating device)
    let profile_manager = ProfileManager::instance();
    // Collect cross-OS profiles before async operations to avoid holding non-Send Result across await
    let cross_os_profiles: Vec<(String, SyncMode, Option<String>)> = profile_manager
      .list_profiles()
      .unwrap_or_default()
      .iter()
      .filter(|p| !syncs_browser_files(p) && p.is_sync_enabled())
      .map(|p| (p.id.to_string(), p.sync_mode, p.created_by_id.clone()))
      .collect();

    if !cross_os_profiles.is_empty() {
      let team_prefix = if let Some(auth) = crate::cloud_auth::CLOUD_AUTH.get_user().await {
        auth.user.team_id.map(|tid| format!("teams/{}/", tid))
      } else {
        None
      };

      for (pid, sync_mode, created_by_id) in &cross_os_profiles {
        let kp = if created_by_id.is_some() {
          team_prefix.as_deref().unwrap_or("")
        } else {
          ""
        };
        let metadata_key = format!("{}profiles/{}/metadata.json", kp, pid);
        match self.client.stat(&metadata_key).await {
          Ok(stat) if stat.exists => match self.client.presign_download(&metadata_key).await {
            Ok(presign) => match self.client.download_bytes(&presign.url).await {
              Ok(data) => {
                // Unseal E2E metadata before parsing; keep the tolerant skip so a
                // profile without a loaded password (or bad data) is left as-is.
                if let Ok(mut remote_profile) = encryption::maybe_unseal_after_download(&data)
                  .and_then(|d| {
                    serde_json::from_slice::<BrowserProfile>(&d).map_err(|e| e.to_string())
                  })
                {
                  remote_profile.sync_mode = *sync_mode;
                  remote_profile.last_sync = Some(
                    std::time::SystemTime::now()
                      .duration_since(std::time::UNIX_EPOCH)
                      .unwrap()
                      .as_secs(),
                  );
                  if let Err(e) = profile_manager.save_profile(&remote_profile) {
                    log::warn!("Cross-OS profile metadata not saved profile={pid} err=\"{e}\"");
                  } else {
                    log::debug!("Cross-OS profile metadata refreshed profile={pid}");
                  }
                }
              }
              Err(e) => {
                log::warn!("Cross-OS profile metadata download failed profile={pid} err=\"{e}\"");
              }
            },
            Err(e) => {
              log::warn!("Cross-OS profile metadata presign failed profile={pid} err=\"{e}\"");
            }
          },
          _ => {}
        }
      }
      let _ = events::emit("profiles-changed", ());
    }

    Ok(())
  }

  /// The entities the cloud has and this device lacks.
  pub(super) async fn missing_entities(&self) -> SyncResult<Vec<(EntityKind, String)>> {
    let mut missing = Vec::new();
    for kind in EntityKind::ALL {
      let keys = self
        .client
        .keys_under(&format!("{}/", kind.folder()))
        .await?;
      missing.extend(
        keys
          .iter()
          .filter_map(|key| EntityKind::of_key(key))
          .filter(|(kind, id)| !kind.is_here(id))
          .map(|(kind, id)| (kind, id.to_string())),
      );
    }
    Ok(missing)
  }
}

/// Check if proxy is used by any synced profile, or by a synced proxy that
/// connects through it
pub fn is_proxy_used_by_synced_profile(proxy_id: &str) -> bool {
  if crate::proxy_manager::PROXY_MANAGER
    .get_stored_proxies()
    .iter()
    .any(|proxy| proxy.sync_enabled && proxy.via_proxy_id.as_deref() == Some(proxy_id))
  {
    return true;
  }
  let profile_manager = ProfileManager::instance();
  if let Ok(profiles) = profile_manager.list_profiles() {
    profiles
      .iter()
      .any(|p| p.is_sync_enabled() && p.proxy_id.as_deref() == Some(proxy_id))
  } else {
    false
  }
}

/// Check if group is used by any synced profile
pub fn is_group_used_by_synced_profile(group_id: &str) -> bool {
  let profile_manager = ProfileManager::instance();
  if let Ok(profiles) = profile_manager.list_profiles() {
    profiles
      .iter()
      .any(|p| p.is_sync_enabled() && p.group_id.as_deref() == Some(group_id))
  } else {
    false
  }
}

/// Enable sync for proxy if not already enabled
pub async fn enable_proxy_sync_if_needed(proxy_id: &str) -> Result<(), String> {
  let proxy_manager = &crate::proxy_manager::PROXY_MANAGER;
  let proxies = proxy_manager.get_stored_proxies();
  let proxy = proxies
    .iter()
    .find(|p| p.id == proxy_id)
    .ok_or_else(|| format!("Proxy with ID '{proxy_id}' not found"))?;

  if !proxy.sync_enabled {
    proxy_manager.set_stored_proxy_sync_state(proxy_id, true, proxy.last_sync)?;
    let _ = events::emit("stored-proxies-changed", ());
    log::info!("Sync auto-enabled proxy={proxy_id}");
  }
  sync_proxies_before(proxy_id);

  Ok(())
}

/// Turns sync on for the proxies that a synced proxy connects through. Another
/// device cannot use it without them.
pub fn sync_proxies_before(proxy_id: &str) {
  let manager = &crate::proxy_manager::PROXY_MANAGER;
  let before = manager.proxies_before(proxy_id);
  for proxy in manager
    .get_stored_proxies()
    .iter()
    .filter(|proxy| before.contains(&proxy.id) && !proxy.sync_enabled && !proxy.is_cloud_managed)
  {
    match manager.set_stored_proxy_sync_state(&proxy.id, true, proxy.last_sync) {
      Ok(_) => {
        log::info!("Sync auto-enabled proxy={} for={proxy_id}", proxy.id);
        let _ = events::emit("stored-proxies-changed", ());
        super::queue_sync(EntityKind::Proxy, &proxy.id);
      }
      Err(e) => log::warn!("Sync enable failed proxy={} err=\"{e}\"", proxy.id),
    }
  }
}

/// Check if VPN is used by any synced profile
pub fn is_vpn_used_by_synced_profile(vpn_id: &str) -> bool {
  let profile_manager = ProfileManager::instance();
  if let Ok(profiles) = profile_manager.list_profiles() {
    profiles
      .iter()
      .any(|p| p.is_sync_enabled() && p.vpn_id.as_deref() == Some(vpn_id))
  } else {
    false
  }
}

/// Enable sync for VPN if not already enabled
pub async fn enable_vpn_sync_if_needed(vpn_id: &str) -> Result<(), String> {
  let vpn = {
    let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
    storage
      .load_config(vpn_id)
      .map_err(|e| format!("VPN with ID '{vpn_id}' not found: {e}"))?
  };

  if !vpn.sync_enabled {
    let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
    storage
      .update_sync_fields(vpn_id, true, None)
      .map_err(|e| format!("Failed to enable VPN sync: {e}"))?;

    let _ = events::emit("vpn-configs-changed", ());
    log::info!("Sync auto-enabled vpn={vpn_id}");
  }

  Ok(())
}

/// Enable sync for group if not already enabled
pub async fn enable_group_sync_if_needed(group_id: &str) -> Result<(), String> {
  let group = {
    let group_manager = crate::group_manager::GROUP_MANAGER.lock().unwrap();
    let groups = group_manager.get_all_groups().unwrap_or_default();
    groups
      .iter()
      .find(|g| g.id == group_id)
      .ok_or_else(|| format!("Group with ID '{group_id}' not found"))?
      .clone()
  };

  if !group.sync_enabled {
    let mut updated_group = group.clone();
    updated_group.sync_enabled = true;

    {
      let group_manager = crate::group_manager::GROUP_MANAGER.lock().unwrap();
      if let Err(e) = group_manager.update_group_internal(&updated_group) {
        return Err(format!("Failed to update group: {e}"));
      }
    }

    let _ = events::emit("groups-changed", ());
    log::info!("Sync auto-enabled group={group_id}");
  }

  Ok(())
}

/// Enable sync for extension group (and its member extensions) if not
/// already enabled. Mirrors the proxy/vpn/group helpers — call from any
/// site where a synced profile gains an `extension_group_id`.
pub async fn enable_extension_group_sync_if_needed(extension_group_id: &str) -> Result<(), String> {
  let (group_already_synced, extension_ids) = {
    let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    let group = manager
      .get_group(extension_group_id)
      .map_err(|e| format!("Extension group with ID '{extension_group_id}' not found: {e}"))?;
    (group.sync_enabled, group.extension_ids.clone())
  };

  if !group_already_synced {
    let mut updated_group = {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      manager
        .get_group(extension_group_id)
        .map_err(|e| format!("Failed to load extension group: {e}"))?
    };
    updated_group.sync_enabled = true;
    {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      manager
        .update_group_internal(&updated_group)
        .map_err(|e| format!("Failed to update extension group sync: {e}"))?;
    }
    let _ = events::emit("extensions-changed", ());
    log::info!("Sync auto-enabled extension_group={extension_group_id}");
  }

  // Cascade to every extension referenced by the group so the other device
  // has the actual extension binaries when it pulls the group.
  for ext_id in &extension_ids {
    let already_synced = {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      manager
        .get_extension(ext_id)
        .ok()
        // A linked extension has no binary to hand the other device, only a
        // path that means nothing there, so the cascade must not pick it up.
        .map(|e| e.sync_enabled || e.is_linked())
        .unwrap_or(true)
    };
    if !already_synced {
      let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      if let Ok(mut ext) = manager.get_extension(ext_id) {
        ext.sync_enabled = true;
        if let Err(e) = manager.update_extension_internal(&ext) {
          log::warn!("Sync auto-enable failed extension={ext_id} err=\"{e}\"");
        } else {
          log::info!("Sync auto-enabled extension={ext_id}");
        }
      }
    }
  }

  // Enabling sync only flips a local flag; without queueing a sync run the
  // group and its extensions are never uploaded, so the other device never
  // receives them. Queue them now.
  super::queue_sync(EntityKind::ExtensionGroup, extension_group_id);
  for ext_id in &extension_ids {
    super::queue_sync(EntityKind::Extension, ext_id);
  }

  Ok(())
}

#[tauri::command]
pub async fn set_profile_sync_mode(
  app_handle: tauri::AppHandle,
  profile_id: String,
  sync_mode: String,
) -> Result<(), String> {
  let new_mode = match sync_mode.as_str() {
    "Disabled" => SyncMode::Disabled,
    "Regular" => SyncMode::Regular,
    "Encrypted" => SyncMode::Encrypted,
    _ => {
      return Err(crate::backend_error_with_detail(
        "INTERNAL_ERROR",
        format!("invalid sync mode {sync_mode}"),
      ))
    }
  };
  apply_profile_sync_mode(app_handle, profile_id, new_mode, false).await
}

/// Turn sync back on for a profile restored from the trash.
///
/// Unlike the command, it fails when the tombstone the delete wrote cannot be
/// cleared, and leaves the profile as it was. Enabled with that tombstone in
/// place, the profile would be erased by the next reconcile.
pub async fn resume_profile_sync(
  app_handle: tauri::AppHandle,
  profile_id: String,
  mode: SyncMode,
) -> Result<(), String> {
  apply_profile_sync_mode(app_handle, profile_id, mode, true).await
}

/// Another device reads the mode and the salt from the synced metadata, which
/// uploads only when its `updated_at` is newer than the cloud copy's. Without
/// the bump, the files go up encrypted under metadata that says Regular.
fn switch_sync_mode(profile: &mut BrowserProfile, mode: SyncMode) {
  let mut changed = profile.sync_mode != mode;
  if mode == SyncMode::Encrypted && profile.encryption_salt.is_none() {
    profile.encryption_salt = Some(encryption::generate_salt());
    changed = true;
  }
  if changed {
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));
  }
  profile.sync_mode = mode;
}

async fn apply_profile_sync_mode(
  app_handle: tauri::AppHandle,
  profile_id: String,
  new_mode: SyncMode,
  require_tombstone_cleared: bool,
) -> Result<(), String> {
  let profile_manager = ProfileManager::instance();
  let profiles = profile_manager
    .list_profiles()
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;

  let profile_uuid =
    uuid::Uuid::parse_str(&profile_id).map_err(|_| crate::backend_error("INVALID_PROFILE_ID"))?;
  let mut profile = profiles
    .into_iter()
    .find(|p| p.id == profile_uuid)
    .ok_or_else(|| crate::backend_error("PROFILE_NOT_FOUND"))?;

  if !syncs_browser_files(&profile) {
    return Err(crate::backend_error("SYNC_CROSS_OS_PROFILE"));
  }

  let enabling_now = new_mode != SyncMode::Disabled;
  if enabling_now && profile.process_id.is_some() {
    return Err(serde_json::json!({ "code": "PROFILE_RUNNING" }).to_string());
  }

  if profile.ephemeral {
    return Err(crate::backend_error("SYNC_EPHEMERAL_PROFILE"));
  }

  let old_mode = profile.sync_mode;
  let enabling = new_mode != SyncMode::Disabled;

  if enabling {
    let cloud_logged_in = crate::cloud_auth::CLOUD_AUTH.is_logged_in().await;

    if !cloud_logged_in {
      let manager = SettingsManager::instance();
      let settings = manager
        .load_settings()
        .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;

      let configured = settings.sync_server_url.is_some()
        && manager
          .get_sync_token(&app_handle)
          .await
          .ok()
          .flatten()
          .is_some();
      if !configured {
        let not_configured = crate::backend_error("SYNC_NOT_CONFIGURED");
        let _ = events::emit(
          "profile-sync-status",
          serde_json::json!({
            "profile_id": profile_id,
            "profile_name": profile.name,
            "status": "error",
            "error": not_configured
          }),
        );
        return Err(not_configured);
      }
    }
  }

  if new_mode == SyncMode::Encrypted && !encryption::has_e2e_password() {
    return Err(crate::backend_error("NO_E2E_PASSWORD_SET"));
  }

  if enabling && old_mode == SyncMode::Disabled {
    let ids = [profile_id.clone()];
    // Nobody saw a price for a profile that comes back from the trash.
    if require_tombstone_cleared {
      let quote = crate::cloud_profiles::quote(&ids).await?;
      if quote.is_some_and(|quote| quote.credits > 0.0) {
        return Err(crate::backend_error("CLOUD_SYNC_HAS_PRICE"));
      }
    }
    crate::cloud_profiles::start(&ids).await?;
  }

  let mode_switched = old_mode != SyncMode::Disabled && enabling && old_mode != new_mode;
  // A sync that runs now would store the files the old way. It ends first,
  // and none starts before the new mode is saved.
  let between_syncs = match mode_switched {
    true => end_sync(&profile_id, LAST_REQUESTS_LIMIT).await,
    false => None,
  };
  if new_mode != SyncMode::Encrypted {
    super::sealed_check::forget(&profile_id);
  } else if old_mode != SyncMode::Encrypted {
    // The open copy stays until the encrypted one replaces it. Without a
    // manifest another device would store its own open copy again.
    super::sealed_check::switched_to_encrypted(&profile_id);
  }
  // Without the manifest every file goes up again, now open.
  if mode_switched && new_mode == SyncMode::Regular {
    if let Ok(engine) = SyncEngine::create_from_settings(&app_handle).await {
      let key_prefix = SyncEngine::get_team_key_prefix(&profile).await;
      let manifest_key = format!("{}profiles/{}/manifest.json", key_prefix, profile_id);
      let _ = engine.client.delete(&manifest_key, None).await;
      log::info!(
        "Cloud manifest deleted for sync mode change profile={} from={old_mode:?} to={new_mode:?}",
        Plain(&profile_id)
      );
    }
  }

  // When (re-)enabling sync, clear any stale tombstone from a previous
  // disable or delete first, while the profile is still local-only. Otherwise
  // the next reconcile on any device would see the tombstone and delete the
  // freshly re-uploaded data, and a tombstone event handled between the save
  // and a later clear would erase the profile that was just switched on.
  if enabling {
    let cleared = match SyncEngine::create_from_settings(&app_handle).await {
      Ok(engine) => engine
        .delete_profile_tombstones(&profile)
        .await
        .map_err(|e| e.to_string()),
      Err(e) => Err(e),
    };
    // With the mark still there the profile counts as deleted, and the next
    // sync would erase it on this device too.
    if let Err(e) = cleared {
      return Err(crate::backend_error_with_detail(
        "SYNC_TOMBSTONE_NOT_CLEARED",
        e,
      ));
    }
  }

  switch_sync_mode(&mut profile, new_mode);

  profile_manager
    .save_profile(&profile)
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  drop(between_syncs);

  // A remote run obtains the profile through sync, so a local-only profile has
  // nothing there — and switching to Encrypted leaves a copy that cannot be
  // decrypted remotely. Either is a refusal reason. The server holds only the
  // copy this machine declared; without this, an enrolment keeps claiming a
  // syncable profile every night after the user turned sync off.
  crate::cookie_bot::report_profile_state(&profile);
  if (old_mode == SyncMode::Disabled) == enabling {
    // Turning sync on puts a profile in the team's hands; turning it off takes
    // it out. Either is worth a line in the team's log.
    crate::team_activity::record(
      if enabling {
        "profile.sync_on"
      } else {
        "profile.sync_off"
      },
      &profile_id,
      Some(&profile.name),
      None,
    );
  }

  let _ = events::emit("profiles-changed", ());

  if enabling {
    let is_running = profile.process_id.is_some();

    let _ = events::emit(
      "profile-sync-status",
      serde_json::json!({
        "profile_id": profile_id,
        "profile_name": profile.name,
        "status": if is_running { "waiting" } else { "syncing" }
      }),
    );

    if let Some(scheduler) = super::get_global_scheduler() {
      scheduler.queue_profile_sync(profile_id.clone()).await;

      if let Some(ref proxy_id) = profile.proxy_id {
        if let Err(e) = enable_proxy_sync_if_needed(proxy_id).await {
          log::warn!("Sync enable failed proxy={proxy_id} err=\"{e}\"");
        } else {
          super::queue_sync(EntityKind::Proxy, proxy_id);
        }
      }
      if let Some(ref group_id) = profile.group_id {
        if let Err(e) = enable_group_sync_if_needed(group_id).await {
          log::warn!("Sync enable failed group={group_id} err=\"{e}\"");
        } else {
          super::queue_sync(EntityKind::Group, group_id);
        }
      }
      if let Some(ref vpn_id) = profile.vpn_id {
        if let Err(e) = enable_vpn_sync_if_needed(vpn_id).await {
          log::warn!("Sync enable failed vpn={vpn_id} err=\"{e}\"");
        } else {
          super::queue_sync(EntityKind::Vpn, vpn_id);
        }
      }
      if let Some(ref ext_group_id) = profile.extension_group_id {
        if let Err(e) = enable_extension_group_sync_if_needed(ext_group_id).await {
          log::warn!("Sync enable failed extension_group={ext_group_id} err=\"{e}\"");
        } else {
          super::queue_sync(EntityKind::ExtensionGroup, ext_group_id);
        }
      }
    } else {
      log::warn!(
        "Profile sync not queued: no scheduler profile={}",
        Plain(&profile_id)
      );
    }
  } else {
    // Delete remote data when disabling sync. Awaited (not spawned) so the
    // tombstone write completes before this command returns. A previous
    // tokio::spawn here allowed the tombstone-write to land *after* a fast
    // user-triggered re-enable's tombstone-clear, re-introducing the
    // tombstone and tripping the reconcile-pass deletion of a profile the
    // user had just re-enabled.
    if old_mode != SyncMode::Disabled {
      match SyncEngine::create_from_settings(&app_handle).await {
        Ok(engine) => {
          if let Err(e) = engine.delete_profile(&profile_id).await {
            log::warn!(
              "Cloud profile delete failed profile={} err=\"{e}\"",
              Plain(&profile_id)
            );
          }
        }
        Err(e) => {
          log::debug!("Cloud profile delete skipped: sync not configured err=\"{e}\"");
        }
      }
    }

    let _ = events::emit(
      "profile-sync-status",
      serde_json::json!({
        "profile_id": profile_id,
        "profile_name": profile.name,
        "status": "disabled"
      }),
    );
  }

  // The cloud counts what it stores; another server counts for itself.
  if super::account_server::current().await == Some(super::account_server::SyncSource::Cloud) {
    let sync_count = profile_manager
      .list_profiles()
      .map(|profiles| profiles.iter().filter(|p| p.is_sync_enabled()).count())
      .unwrap_or(0);

    tokio::spawn(async move {
      if let Err(e) = crate::cloud_auth::CLOUD_AUTH
        .report_sync_profile_count(sync_count as i64)
        .await
      {
        log::warn!("Sync profile count not reported err=\"{e}\"");
      }
    });
  }

  Ok(())
}

#[tauri::command]
pub async fn request_profile_sync(
  _app_handle: tauri::AppHandle,
  profile_id: String,
) -> Result<(), String> {
  // Validate profile exists and sync is enabled
  let profile_manager = ProfileManager::instance();
  let profiles = profile_manager
    .list_profiles()
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;

  let profile_uuid =
    uuid::Uuid::parse_str(&profile_id).map_err(|_| crate::backend_error("INVALID_PROFILE_ID"))?;
  let profile = profiles
    .into_iter()
    .find(|p| p.id == profile_uuid)
    .ok_or_else(|| crate::backend_error("PROFILE_NOT_FOUND"))?;

  if !profile.is_sync_enabled() {
    return Err(crate::backend_error("SYNC_NOT_ENABLED"));
  }

  // Queue sync via scheduler
  if let Some(scheduler) = super::get_global_scheduler() {
    let is_running = profile.process_id.is_some();
    let _ = events::emit(
      "profile-sync-status",
      serde_json::json!({
        "profile_id": profile_id,
        "profile_name": profile.name,
        "status": if is_running { "waiting" } else { "syncing" }
      }),
    );

    scheduler.queue_profile_sync(profile_id).await;
    Ok(())
  } else {
    Err(crate::backend_error("SYNC_NOT_CONFIGURED"))
  }
}

#[tauri::command]
pub async fn sync_profile(app_handle: tauri::AppHandle, profile_id: String) -> Result<(), String> {
  trigger_sync_for_profile(app_handle, profile_id).await
}

/// Ensure the device has either a cloud login or a self-hosted server URL + token.
/// Returns a JSON error code string consumable by the frontend translator.
async fn ensure_sync_configured(app_handle: &tauri::AppHandle) -> Result<(), String> {
  let cloud_logged_in = crate::cloud_auth::CLOUD_AUTH.is_logged_in().await;
  if cloud_logged_in {
    return Ok(());
  }
  let manager = SettingsManager::instance();
  let settings = manager.load_settings().map_err(|e| {
    serde_json::json!({ "code": "INTERNAL_ERROR", "params": { "detail": e.to_string() } })
      .to_string()
  })?;
  if settings.sync_server_url.is_none() {
    return Err(serde_json::json!({ "code": "SYNC_NOT_CONFIGURED" }).to_string());
  }
  let token = manager.get_sync_token(app_handle).await.ok().flatten();
  if token.is_none() {
    return Err(serde_json::json!({ "code": "SYNC_NOT_CONFIGURED" }).to_string());
  }
  Ok(())
}

pub async fn trigger_sync_for_profile(
  app_handle: tauri::AppHandle,
  profile_id: String,
) -> Result<(), String> {
  let engine = SyncEngine::create_from_settings(&app_handle)
    .await
    .map_err(|e| super::types::engine_setup_code(&e))?;

  let profile_manager = ProfileManager::instance();
  let profiles = profile_manager
    .list_profiles()
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;

  let profile_uuid =
    uuid::Uuid::parse_str(&profile_id).map_err(|_| crate::backend_error("INVALID_PROFILE_ID"))?;
  let profile = profiles
    .into_iter()
    .find(|p| p.id == profile_uuid)
    .ok_or_else(|| crate::backend_error("PROFILE_NOT_FOUND"))?;

  engine
    .sync_profile(&app_handle, &profile)
    .await
    .map_err(|e| {
      log::warn!("Profile sync failed profile={profile_id} err=\"{e}\"");
      e.to_code_json()
    })?;

  Ok(())
}

/// Pull a profile back down after a remote session wrote to it.
///
/// Not `trigger_sync_for_profile` with a different name. Two things differ, and
/// both of them are the reason the session's work used to be destroyed:
///
/// - The diff is biased to the remote copy. The host has just written the
///   authoritative profile; local mtimes may nonetheless be newer, and under the
///   ordinary rule that uploads the stale copy and deletes the host's files.
/// - The outcome is reported. Every skip inside `sync_profile` returns success,
///   so the caller could otherwise mark the profile current without a byte
///   having moved.
pub async fn pull_profile_after_remote_session(
  app_handle: &tauri::AppHandle,
  profile_id: &str,
) -> Result<ProfileSyncOutcome, String> {
  let engine = SyncEngine::create_from_settings(app_handle)
    .await
    .map_err(|e| format!("Failed to create sync engine: {e}"))?;

  let profile_uuid =
    uuid::Uuid::parse_str(profile_id).map_err(|_| format!("Invalid profile ID: {profile_id}"))?;
  let profile = ProfileManager::instance()
    .list_profiles()
    .map_err(|e| format!("Failed to list profiles: {e}"))?
    .into_iter()
    .find(|p| p.id == profile_uuid)
    .ok_or_else(|| format!("Profile with ID '{profile_id}' not found"))?;

  engine
    .sync_profile_with_bias(app_handle, &profile, DiffBias::PreferRemote)
    .await
    .map_err(|e| format!("Sync failed: {e}"))
}

/// Drop a stale tombstone for a config entity that is being (re-)enabled for
/// sync.
///
/// `sync_X` refuses to touch an entity whose tombstone is newer than its last
/// edit, so an id that was ever deleted could otherwise never be uploaded
/// again, which matters when an import restores a previously-deleted id. The
/// profile path clears its own tombstone on re-enable for the same reason.
async fn clear_config_tombstone(app_handle: &tauri::AppHandle, kind: &str, id: &str) {
  if let Ok(engine) = SyncEngine::create_from_settings(app_handle).await {
    let tombstone_key = format!("tombstones/{}/{}.json", kind, id);
    if let Err(e) = engine.client.delete(&tombstone_key, None).await {
      log::warn!("Tombstone not cleared key={tombstone_key} err=\"{e}\"");
    }
  }
}

#[tauri::command]
pub async fn set_proxy_sync_enabled(
  app_handle: tauri::AppHandle,
  proxy_id: String,
  enabled: bool,
) -> Result<(), String> {
  let proxy_manager = &crate::proxy_manager::PROXY_MANAGER;
  let proxies = proxy_manager.get_stored_proxies();
  let proxy = proxies
    .iter()
    .find(|p| p.id == proxy_id)
    .ok_or_else(|| serde_json::json!({ "code": "PROXY_NOT_FOUND" }).to_string())?;

  // Block modifying sync for cloud-managed proxies
  if proxy.is_cloud_managed {
    return Err(serde_json::json!({ "code": "CANNOT_MODIFY_CLOUD_MANAGED_PROXY" }).to_string());
  }

  // If disabling, check if proxy is used by any synced profile
  if !enabled && is_proxy_used_by_synced_profile(&proxy_id) {
    return Err(serde_json::json!({ "code": "SYNC_LOCKED_BY_PROFILE" }).to_string());
  }

  // If enabling, check that sync settings are configured
  if enabled {
    ensure_sync_configured(&app_handle).await?;
  }

  let new_last_sync = if enabled { proxy.last_sync } else { None };
  proxy_manager
    .set_stored_proxy_sync_state(&proxy_id, enabled, new_last_sync)
    .map_err(|e| {
      serde_json::json!({ "code": "INTERNAL_ERROR", "params": { "detail": e } }).to_string()
    })?;

  let _ = events::emit("stored-proxies-changed", ());

  if enabled {
    clear_config_tombstone(&app_handle, "proxies", &proxy_id).await;

    let _ = events::emit(
      "proxy-sync-status",
      serde_json::json!({
        "id": proxy_id,
        "status": "syncing"
      }),
    );

    super::queue_sync(EntityKind::Proxy, &proxy_id);
    sync_proxies_before(&proxy_id);
  } else {
    let _ = events::emit(
      "proxy-sync-status",
      serde_json::json!({
        "id": proxy_id,
        "status": "disabled"
      }),
    );
  }

  Ok(())
}

#[tauri::command]
pub async fn set_group_sync_enabled(
  app_handle: tauri::AppHandle,
  group_id: String,
  enabled: bool,
) -> Result<(), String> {
  let group = {
    let group_manager = crate::group_manager::GROUP_MANAGER.lock().unwrap();
    let groups = group_manager.get_all_groups().unwrap_or_default();
    groups
      .iter()
      .find(|g| g.id == group_id)
      .ok_or_else(|| serde_json::json!({ "code": "GROUP_NOT_FOUND" }).to_string())?
      .clone()
  };

  // If disabling, check if group is used by any synced profile
  if !enabled && is_group_used_by_synced_profile(&group_id) {
    return Err(serde_json::json!({ "code": "SYNC_LOCKED_BY_PROFILE" }).to_string());
  }

  // If enabling, check that sync settings are configured
  if enabled {
    ensure_sync_configured(&app_handle).await?;
  }

  let mut updated_group = group.clone();
  updated_group.sync_enabled = enabled;

  if !enabled {
    updated_group.last_sync = None;
  }

  {
    let group_manager = crate::group_manager::GROUP_MANAGER.lock().unwrap();
    if let Err(e) = group_manager.update_group_internal(&updated_group) {
      return Err(
        serde_json::json!({ "code": "INTERNAL_ERROR", "params": { "detail": e.to_string() } })
          .to_string(),
      );
    }
  }

  let _ = events::emit("groups-changed", ());

  if enabled {
    clear_config_tombstone(&app_handle, "groups", &group_id).await;

    let _ = events::emit(
      "group-sync-status",
      serde_json::json!({
        "id": group_id,
        "status": "syncing"
      }),
    );

    super::queue_sync(EntityKind::Group, &group_id);
  } else {
    let _ = events::emit(
      "group-sync-status",
      serde_json::json!({
        "id": group_id,
        "status": "disabled"
      }),
    );
  }

  Ok(())
}

#[tauri::command]
pub fn is_proxy_in_use_by_synced_profile(proxy_id: String) -> bool {
  is_proxy_used_by_synced_profile(&proxy_id)
}

#[tauri::command]
pub fn is_group_in_use_by_synced_profile(group_id: String) -> bool {
  is_group_used_by_synced_profile(&group_id)
}

#[tauri::command]
pub async fn set_vpn_sync_enabled(
  app_handle: tauri::AppHandle,
  vpn_id: String,
  enabled: bool,
) -> Result<(), String> {
  let vpn = {
    let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
    storage
      .load_config(&vpn_id)
      .map_err(|_| serde_json::json!({ "code": "VPN_NOT_FOUND" }).to_string())?
  };

  // If disabling, check if VPN is used by any synced profile
  if !enabled && is_vpn_used_by_synced_profile(&vpn_id) {
    return Err(serde_json::json!({ "code": "SYNC_LOCKED_BY_PROFILE" }).to_string());
  }

  // If enabling, check that sync settings are configured
  if enabled {
    ensure_sync_configured(&app_handle).await?;
  }

  let last_sync = if enabled { vpn.last_sync } else { None };

  {
    let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
    storage
      .update_sync_fields(&vpn_id, enabled, last_sync)
      .map_err(|e| {
        serde_json::json!({ "code": "INTERNAL_ERROR", "params": { "detail": e.to_string() } })
          .to_string()
      })?;
  }

  let _ = events::emit("vpn-configs-changed", ());

  if enabled {
    clear_config_tombstone(&app_handle, "vpns", &vpn_id).await;

    let _ = events::emit(
      "vpn-sync-status",
      serde_json::json!({
        "id": vpn_id,
        "status": "syncing"
      }),
    );

    super::queue_sync(EntityKind::Vpn, &vpn_id);
  } else {
    let _ = events::emit(
      "vpn-sync-status",
      serde_json::json!({
        "id": vpn_id,
        "status": "disabled"
      }),
    );
  }

  Ok(())
}

#[tauri::command]
pub fn is_vpn_in_use_by_synced_profile(vpn_id: String) -> bool {
  is_vpn_used_by_synced_profile(&vpn_id)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UnsyncedEntityCounts {
  pub proxies: usize,
  pub groups: usize,
  pub vpns: usize,
  pub extensions: usize,
  pub extension_groups: usize,
}

#[tauri::command]
pub fn get_unsynced_entity_counts() -> Result<UnsyncedEntityCounts, String> {
  let proxy_count = {
    let proxies = crate::proxy_manager::PROXY_MANAGER.get_stored_proxies();
    proxies
      .iter()
      .filter(|p| !p.sync_enabled && !p.is_cloud_managed)
      .count()
  };

  let group_count = {
    let gm = crate::group_manager::GROUP_MANAGER.lock().unwrap();
    let groups = gm
      .get_all_groups()
      .map_err(|e| format!("Failed to get groups: {e}"))?;
    groups.iter().filter(|g| !g.sync_enabled).count()
  };

  let vpn_count = {
    let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
    let configs = storage
      .list_configs()
      .map_err(|e| format!("Failed to list VPN configs: {e}"))?;
    configs.iter().filter(|c| !c.sync_enabled).count()
  };

  let extension_count = {
    let em = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    let exts = em
      .list_extensions()
      .map_err(|e| format!("Failed to list extensions: {e}"))?;
    exts.iter().filter(|e| !e.sync_enabled).count()
  };

  let extension_group_count = {
    let em = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    let groups = em
      .list_groups()
      .map_err(|e| format!("Failed to list extension groups: {e}"))?;
    groups.iter().filter(|g| !g.sync_enabled).count()
  };

  Ok(UnsyncedEntityCounts {
    proxies: proxy_count,
    groups: group_count,
    vpns: vpn_count,
    extensions: extension_count,
    extension_groups: extension_group_count,
  })
}

#[tauri::command]
pub async fn enable_sync_for_all_entities(app_handle: tauri::AppHandle) -> Result<(), String> {
  // Intentionally excludes profiles: enabling profile sync uploads the entire
  // browser data dir per profile, which is destructive if the user expected
  // an opt-in. Profile sync stays under explicit per-profile control via
  // set_profile_sync_mode. This command only touches metadata-sized entities.

  // Enable sync for all unsynced proxies
  {
    let proxies = crate::proxy_manager::PROXY_MANAGER.get_stored_proxies();
    for proxy in &proxies {
      if !proxy.sync_enabled && !proxy.is_cloud_managed {
        if let Err(e) = set_proxy_sync_enabled(app_handle.clone(), proxy.id.clone(), true).await {
          log::warn!("Sync enable failed proxy={} err=\"{e}\"", proxy.id);
        }
      }
    }
  }

  // Enable sync for all unsynced groups
  {
    let groups = {
      let gm = crate::group_manager::GROUP_MANAGER.lock().unwrap();
      gm.get_all_groups()
        .map_err(|e| format!("Failed to get groups: {e}"))?
    };
    for group in &groups {
      if !group.sync_enabled {
        if let Err(e) = set_group_sync_enabled(app_handle.clone(), group.id.clone(), true).await {
          log::warn!("Sync enable failed group={} err=\"{e}\"", group.id);
        }
      }
    }
  }

  // Enable sync for all unsynced VPNs
  {
    let configs = {
      let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
      storage
        .list_configs()
        .map_err(|e| format!("Failed to list VPN configs: {e}"))?
    };
    for config in &configs {
      if !config.sync_enabled {
        if let Err(e) = set_vpn_sync_enabled(app_handle.clone(), config.id.clone(), true).await {
          log::warn!("Sync enable failed vpn={} err=\"{e}\"", config.id);
        }
      }
    }
  }

  // Enable sync for all unsynced extensions
  {
    let exts = {
      let em = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      em.list_extensions()
        .map_err(|e| format!("Failed to list extensions: {e}"))?
    };
    for ext in &exts {
      // Linked extensions are machine-local by definition and are skipped
      // rather than reported as a failure on every sync setup.
      if !ext.sync_enabled && !ext.is_linked() {
        if let Err(e) = set_extension_sync_enabled(app_handle.clone(), ext.id.clone(), true).await {
          log::warn!("Sync enable failed extension={} err=\"{e}\"", ext.id);
        }
      }
    }
  }

  // Enable sync for all unsynced extension groups
  {
    let groups = {
      let em = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
      em.list_groups()
        .map_err(|e| format!("Failed to list extension groups: {e}"))?
    };
    for group in &groups {
      if !group.sync_enabled {
        if let Err(e) =
          set_extension_group_sync_enabled(app_handle.clone(), group.id.clone(), true).await
        {
          log::warn!(
            "Sync enable failed extension_group={} err=\"{e}\"",
            group.id
          );
        }
      }
    }
  }

  Ok(())
}

#[tauri::command]
pub async fn set_extension_sync_enabled(
  app_handle: tauri::AppHandle,
  extension_id: String,
  enabled: bool,
) -> Result<(), String> {
  let ext = {
    let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    manager
      .get_extension(&extension_id)
      .map_err(|_| serde_json::json!({ "code": "EXTENSION_NOT_FOUND" }).to_string())?
  };

  if enabled {
    // A linked extension is a path on this machine and nothing else; there is
    // no payload to upload and the path would be meaningless on another device.
    if ext.is_linked() {
      return Err(serde_json::json!({ "code": "EXTENSION_LINKED_CANNOT_SYNC" }).to_string());
    }
    ensure_sync_configured(&app_handle).await?;
  }

  let mut updated_ext = ext;
  updated_ext.sync_enabled = enabled;
  if !enabled {
    updated_ext.last_sync = None;
  }

  {
    let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    manager
      .update_extension_internal(&updated_ext)
      .map_err(|e| {
        serde_json::json!({ "code": "INTERNAL_ERROR", "params": { "detail": e.to_string() } })
          .to_string()
      })?;
  }

  let _ = events::emit("extensions-changed", ());

  if enabled {
    clear_config_tombstone(&app_handle, "extensions", &extension_id).await;

    super::queue_sync(EntityKind::Extension, &extension_id);
  }

  Ok(())
}

#[tauri::command]
pub async fn set_extension_group_sync_enabled(
  app_handle: tauri::AppHandle,
  extension_group_id: String,
  enabled: bool,
) -> Result<(), String> {
  let group = {
    let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    manager
      .get_group(&extension_group_id)
      .map_err(|_| serde_json::json!({ "code": "EXTENSION_GROUP_NOT_FOUND" }).to_string())?
  };

  if enabled {
    ensure_sync_configured(&app_handle).await?;
  }

  let mut updated_group = group;
  updated_group.sync_enabled = enabled;
  if !enabled {
    updated_group.last_sync = None;
  }

  {
    let manager = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    manager.update_group_internal(&updated_group).map_err(|e| {
      serde_json::json!({ "code": "INTERNAL_ERROR", "params": { "detail": e.to_string() } })
        .to_string()
    })?;
  }

  let _ = events::emit("extensions-changed", ());

  if enabled {
    clear_config_tombstone(&app_handle, "extension_groups", &extension_group_id).await;

    super::queue_sync(EntityKind::ExtensionGroup, &extension_group_id);
  }

  Ok(())
}

/// Re-upload every sync-enabled entity under the current encryption state.
/// Called after the user sets, changes, or clears their E2E password —
/// existing remote bytes are still in the prior state, so without this they'd
/// remain plaintext (or worse, undecryptable) until the next per-entity edit.
///
/// Order: profiles first (so the user can resume work as soon as profile sync
/// completes), then proxies, groups, VPNs, extensions, extension groups.
/// Running profiles' associated entities are deferred by 5s so the active
/// browser session isn't disrupted mid-keystroke.
///
/// Progress is emitted via `e2e-rollover-progress` events with `{ stage, done, total }`.
#[tauri::command]
pub async fn rollover_encryption_for_all_entities(
  app_handle: tauri::AppHandle,
) -> Result<(), String> {
  let _ = events::emit("e2e-rollover-started", ());

  let internal_error = |detail: String| {
    serde_json::json!({ "code": "INTERNAL_ERROR", "params": { "detail": detail } }).to_string()
  };
  let engine = SyncEngine::create_from_settings(&app_handle)
    .await
    .map_err(internal_error)?;
  let profile_manager = ProfileManager::instance();
  let profiles = profile_manager
    .list_profiles()
    .map_err(|e| internal_error(format!("Failed to list profiles: {e}")))?;

  let synced_profiles: Vec<_> = profiles
    .iter()
    .filter(|p| p.sync_mode != SyncMode::Disabled)
    .collect();

  if synced_profiles
    .iter()
    .any(|profile| profile.process_id.is_some())
  {
    return Err(serde_json::json!({ "code": "PROFILE_RUNNING" }).to_string());
  }

  let total_profiles = synced_profiles.len();
  for (i, profile) in synced_profiles.iter().enumerate() {
    let id_str = profile.id.to_string();
    // Keep the old manifest present until the re-encrypted files are uploaded.
    // Other devices must never interpret a missing manifest as an empty remote
    // profile and repopulate it with files encrypted by the previous password.
    let key_prefix = SyncEngine::get_team_key_prefix(profile).await;
    engine
      .upload_profile_metadata(&id_str, profile, &key_prefix, None)
      .await
      .map_err(|e| {
        internal_error(format!(
          "Failed to roll over profile metadata {id_str}: {e}"
        ))
      })?;
    engine
      .sync_profile_inner(&app_handle, profile, DiffBias::Auto, SyncPass::Reencrypt)
      .await
      .map_err(|e| internal_error(format!("Failed to roll over profile {id_str}: {e}")))?;
    let _ = events::emit(
      "e2e-rollover-progress",
      serde_json::json!({
        "stage": "profiles",
        "done": i + 1,
        "total": total_profiles,
      }),
    );
  }

  let proxies = crate::proxy_manager::PROXY_MANAGER.get_stored_proxies();
  let synced_proxies: Vec<_> = proxies.iter().filter(|p| p.sync_enabled).collect();
  let total_proxies = synced_proxies.len();
  for (i, proxy) in synced_proxies.iter().enumerate() {
    engine
      .upload_proxy(proxy, None)
      .await
      .map_err(|e| internal_error(format!("Failed to roll over proxy {}: {e}", proxy.id)))?;
    let _ = events::emit(
      "e2e-rollover-progress",
      serde_json::json!({"stage": "proxies", "done": i + 1, "total": total_proxies}),
    );
  }

  let groups = {
    let gm = crate::group_manager::GROUP_MANAGER.lock().unwrap();
    gm.get_all_groups()
      .map_err(|e| internal_error(format!("Failed to get groups: {e}")))?
  };
  let synced_groups: Vec<_> = groups.iter().filter(|g| g.sync_enabled).collect();
  let total_groups = synced_groups.len();
  for (i, group) in synced_groups.iter().enumerate() {
    engine
      .upload_group(group, None)
      .await
      .map_err(|e| internal_error(format!("Failed to roll over group {}: {e}", group.id)))?;
    let _ = events::emit(
      "e2e-rollover-progress",
      serde_json::json!({"stage": "groups", "done": i + 1, "total": total_groups}),
    );
  }

  let vpns = {
    let storage = crate::vpn::VPN_STORAGE.lock().unwrap();
    storage
      .list_configs()
      .map_err(|e| internal_error(format!("Failed to list VPN configs: {e}")))?
  };
  let synced_vpns: Vec<_> = vpns.iter().filter(|v| v.sync_enabled).collect();
  let total_vpns = synced_vpns.len();
  for (i, config) in synced_vpns.iter().enumerate() {
    engine
      .upload_vpn(config, None)
      .await
      .map_err(|e| internal_error(format!("Failed to roll over VPN {}: {e}", config.id)))?;
    let _ = events::emit(
      "e2e-rollover-progress",
      serde_json::json!({"stage": "vpns", "done": i + 1, "total": total_vpns}),
    );
  }

  let extensions = {
    let em = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    em.list_extensions()
      .map_err(|e| internal_error(format!("Failed to list extensions: {e}")))?
  };
  let synced_exts: Vec<_> = extensions.iter().filter(|e| e.sync_enabled).collect();
  let total_exts = synced_exts.len();
  for (i, ext) in synced_exts.iter().enumerate() {
    engine
      .upload_extension(ext, None)
      .await
      .map_err(|e| internal_error(format!("Failed to roll over extension {}: {e}", ext.id)))?;
    let _ = events::emit(
      "e2e-rollover-progress",
      serde_json::json!({"stage": "extensions", "done": i + 1, "total": total_exts}),
    );
  }

  let ext_groups = {
    let em = crate::extension_manager::EXTENSION_MANAGER.lock().unwrap();
    em.list_groups()
      .map_err(|e| internal_error(format!("Failed to list extension groups: {e}")))?
  };
  let synced_ext_groups: Vec<_> = ext_groups.iter().filter(|g| g.sync_enabled).collect();
  let total_eg = synced_ext_groups.len();
  for (i, group) in synced_ext_groups.iter().enumerate() {
    engine
      .upload_extension_group(group, None)
      .await
      .map_err(|e| {
        internal_error(format!(
          "Failed to roll over extension group {}: {e}",
          group.id
        ))
      })?;
    let _ = events::emit(
      "e2e-rollover-progress",
      serde_json::json!({"stage": "extension_groups", "done": i + 1, "total": total_eg}),
    );
  }

  let _ = events::emit("e2e-rollover-completed", ());
  Ok(())
}

/// The store key of an extension's file.
fn extension_file_key(ext: &crate::extension_manager::Extension) -> String {
  format!("extensions/{}/file/{}", ext.id, ext.file_name)
}

#[cfg(test)]
mod tests {
  use crate::sync::profile_sync::mark_profile_synced;
  use crate::sync::{compute_diff_with_bias, generate_manifest, HashCache};
  #[test]
  fn only_a_profile_manifest_names_a_remote_profile() {
    let id = "d2410fc7-18e9-4312-b225-d24bf8bafea6";
    assert_eq!(
      super::profile_manifest_id(&format!("profiles/{id}/manifest.json")),
      Some(id)
    );
    for key in [
      format!("profiles/{id}/files/profile/Default/Extensions/abc/1.0_0/manifest.json"),
      format!("profiles/{id}/metadata.json"),
      "profiles//manifest.json".to_string(),
      format!("teams/t/profiles/{id}/manifest.json"),
    ] {
      assert_eq!(super::profile_manifest_id(&key), None, "{key}");
    }
  }

  #[test]
  fn a_launch_stops_a_sync_that_only_uploads() {
    let profile_id = uuid::Uuid::new_v4().to_string();
    assert!(!super::stop_upload_for_launch(&profile_id), "nothing runs");

    let cancel = super::register_sync_cancel(&profile_id);
    let _cancel_guard = super::SyncCancelGuard(profile_id.clone());
    assert!(!super::stop_upload_for_launch(&profile_id));
    assert!(!cancel.load(Ordering::SeqCst), "a download is waited for");

    let upload_only = super::UploadOnlyGuard::mark(&profile_id);
    assert!(super::stop_upload_for_launch(&profile_id));
    assert!(cancel.load(Ordering::SeqCst));

    drop(upload_only);
    cancel.store(false, Ordering::SeqCst);
    assert!(!super::stop_upload_for_launch(&profile_id));
    assert!(!cancel.load(Ordering::SeqCst));
  }

  #[tokio::test]
  async fn a_cloud_delete_waits_until_the_sync_has_ended() {
    let id = "end-sync-for-delete";
    let limit = std::time::Duration::from_secs(5);
    let running = super::sync_lock(id).try_lock_owned().unwrap();
    let ended = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sync = tokio::spawn({
      let ended = ended.clone();
      async move {
        // It registers late, so the first request to stop finds nobody.
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let cancel = super::register_sync_cancel(id);
        while !cancel.load(Ordering::SeqCst) {
          tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(super::is_ending(id), "its open requests are waited for");
        ended.store(true, Ordering::SeqCst);
        drop(running);
      }
    });
    let guard = super::end_sync(id, limit).await;
    assert!(ended.load(Ordering::SeqCst));
    assert!(
      super::sync_lock(id).try_lock_owned().is_err(),
      "none starts"
    );
    assert!(!super::is_ending(id));
    drop(guard);
    sync.await.unwrap();
    super::clear_sync_cancel(id);

    // One that never ends does not hold the delete for ever.
    let _stuck = super::sync_lock(id).try_lock_owned().unwrap();
    assert!(super::end_sync(id, std::time::Duration::from_millis(20))
      .await
      .is_none());
  }

  #[test]
  fn a_launch_pull_that_found_local_changes_waits_for_the_session() {
    assert_eq!(
      ProfileSyncOutcome::Skipped(super::LOCAL_CHANGES_WAIT).row_status(),
      "waiting"
    );
  }

  #[tokio::test]
  async fn a_launch_ends_a_running_sync_first() {
    let id = "settle-sync-for-launch";
    let limit = std::time::Duration::from_secs(5);
    super::settle_sync_for_launch(id, limit).await.unwrap();

    // An upload is told to stop, and the launch goes on once it has.
    let running = super::sync_lock(id).try_lock_owned().unwrap();
    let cancel = super::register_sync_cancel(id);
    let upload_only = super::UploadOnlyGuard::mark(id);
    let sync = tokio::spawn(async move {
      while !cancel.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
      }
      drop(upload_only);
      drop(running);
    });
    super::settle_sync_for_launch(id, limit).await.unwrap();
    sync.await.unwrap();
    super::clear_sync_cancel(id);

    // A download that does not end in time refuses the launch.
    let _running = super::sync_lock(id).try_lock_owned().unwrap();
    assert_eq!(
      super::settle_sync_for_launch(id, std::time::Duration::from_millis(20))
        .await
        .unwrap_err(),
      r#"{"code":"PROFILE_STILL_SYNCING"}"#
    );
  }

  #[test]
  fn a_launch_waits_for_a_pull_that_is_still_writing() {
    assert!(super::launch_after_pull(true).is_ok());
    assert_eq!(
      super::launch_after_pull(false).unwrap_err(),
      r#"{"code":"PROFILE_STILL_SYNCING"}"#
    );
  }

  use super::*;

  #[test]
  fn every_skip_leaves_a_final_row_status() {
    assert_eq!(ProfileSyncOutcome::Completed.row_status(), "synced");
    for busy in [
      "profile is running remotely",
      "profile is running locally",
      "profile is locked elsewhere",
      "remote manifest is not available yet",
    ] {
      assert_eq!(ProfileSyncOutcome::Skipped(busy).row_status(), "waiting");
    }
    for settled in [
      "cross-OS profile",
      "remote work was already pulled",
      "team profile, self-hosted sync",
      "the team role cannot add profiles",
    ] {
      assert_eq!(ProfileSyncOutcome::Skipped(settled).row_status(), "synced");
    }
  }

  #[tokio::test]
  async fn a_read_only_engine_takes_the_team_copy_of_any_change() {
    let mut engine = SyncEngine::new("http://127.0.0.1:9".into(), "token".into());
    assert!(engine.remote_wins(1, 2));
    assert!(!engine.remote_wins(2, 1));
    assert!(!engine.remote_wins(2, 2));
    assert!(engine.after_conflict().remote_wins(2, 2));
    assert!(!engine.after_conflict().remote_wins(3, 2));

    engine.read_only = true;
    assert!(engine.remote_wins(2, 1));
    assert!(!engine.remote_wins(2, 2));
    // Nothing reaches the server: these would fail against the closed port.
    let json = r#"{"id":"p1"}"#;
    assert!(engine
      .upload_config_json("proxies/p1.json", json, 2, None)
      .await
      .is_ok());
    assert!(engine.delete_entity(EntityKind::Proxy, "p1").await.is_ok());
    assert!(engine.delete_profile("p1").await.is_ok());
  }

  #[test]
  fn sync_calls_share_a_lock_only_for_the_same_profile() {
    let first = sync_lock("sync-lock-profile-1").try_lock_owned().unwrap();
    assert!(sync_lock("sync-lock-profile-1").try_lock_owned().is_err());
    assert!(sync_lock("sync-lock-profile-2").try_lock_owned().is_ok());
    drop(first);
    assert!(sync_lock("sync-lock-profile-1").try_lock_owned().is_ok());
  }

  #[test]
  fn test_tombstone_outranks_local() {
    // No tombstone: the reconcile runs as before.
    assert!(!tombstone_outranks_local(false, Some(500), 100));

    // The delete happened after the local edit, so it wins and the entity is
    // never re-uploaded. This is the resurrection loop's entry point.
    assert!(tombstone_outranks_local(true, Some(500), 100));

    // Local copy already gone (updated_at 0): nothing may be downloaded back.
    assert!(tombstone_outranks_local(true, Some(500), 0));

    // Same second resolves in favour of the delete.
    assert!(tombstone_outranks_local(true, Some(500), 500));

    // A local edit made strictly after the delete still wins (last-write-wins).
    assert!(!tombstone_outranks_local(true, Some(500), 501));

    // An unreadable write time fails closed.
    assert!(tombstone_outranks_local(true, None, 501));
  }

  fn other_host_os() -> &'static str {
    if crate::profile::types::get_host_os() == "windows" {
      "macos"
    } else {
      "windows"
    }
  }

  fn synced_profile(browser: &str, host_os: &str) -> BrowserProfile {
    BrowserProfile {
      id: uuid::Uuid::new_v4(),
      browser: browser.to_string(),
      host_os: Some(host_os.to_string()),
      sync_mode: SyncMode::Regular,
      ..BrowserProfile::default()
    }
  }

  #[test]
  fn a_wayfern_profile_from_another_os_syncs_its_browser_files() {
    for os in ["macos", "windows", "linux"] {
      assert!(
        syncs_browser_files(&synced_profile("wayfern", os)),
        "a Wayfern profile created on {os} must sync its data here"
      );
    }
  }

  #[test]
  fn a_profile_bound_to_another_os_syncs_metadata_only() {
    assert!(!syncs_browser_files(&synced_profile(
      "camoufox",
      other_host_os()
    )));
    assert!(syncs_browser_files(&synced_profile(
      "camoufox",
      &crate::profile::types::get_host_os()
    )));
  }

  #[test]
  fn a_profile_from_another_os_transfers_its_whole_directory() {
    // A profile directory as Chromium on Windows leaves it: a raw key file,
    // migrated network data, and the per-machine files sync never carries.
    let source = tempfile::TempDir::new().unwrap();
    let uuid_dir = source.path();
    let data_dir = uuid_dir.join("profile");
    let network_dir = data_dir.join("Default").join("Network");
    fs::create_dir_all(&network_dir).unwrap();
    fs::create_dir_all(data_dir.join("Default").join("Cache")).unwrap();
    fs::write(data_dir.join("os_crypt_key"), [0x42u8; 32]).unwrap();
    fs::write(data_dir.join("Local State"), b"{}").unwrap();
    fs::write(data_dir.join("Default").join("Preferences"), b"{}").unwrap();
    fs::write(network_dir.join("Cookies"), b"cookies").unwrap();
    fs::write(network_dir.join("NetworkDataMigrated"), b"").unwrap();
    fs::write(data_dir.join("SingletonLock"), b"host-1234").unwrap();
    fs::write(data_dir.join("Default").join("LOCK"), b"").unwrap();
    fs::write(data_dir.join("Default").join("Cache").join("data_0"), b"").unwrap();
    fs::write(uuid_dir.join("metadata.json"), b"{}").unwrap();

    let mut cache = HashCache::default();
    let remote = generate_manifest("p", uuid_dir, &mut cache).unwrap();
    let mut uploaded: Vec<&str> = remote.files.iter().map(|f| f.path.as_str()).collect();
    uploaded.sort_unstable();
    assert_eq!(
      uploaded,
      vec![
        "profile/Default/Network/Cookies",
        "profile/Default/Network/NetworkDataMigrated",
        "profile/Default/Preferences",
        "profile/Local State",
        "profile/os_crypt_key",
      ],
      "every data file syncs and only the per-machine files stay behind"
    );

    // The machine on the other OS holds metadata alone; it pulls everything.
    let target = tempfile::TempDir::new().unwrap();
    fs::write(target.path().join("metadata.json"), b"{}").unwrap();
    let mut target_cache = HashCache::default();
    let local = generate_manifest("p", target.path(), &mut target_cache).unwrap();
    let diff = compute_diff_with_bias(&local, Some(&remote), DiffBias::Auto);
    assert_eq!(diff.files_to_download.len(), remote.files.len());
    assert!(diff.files_to_upload.is_empty());
    assert!(diff.files_to_delete_remote.is_empty());
  }

  #[test]
  fn a_metadata_only_copy_from_another_os_awaits_its_first_download() {
    let profiles_dir = tempfile::TempDir::new().unwrap();
    let profile = synced_profile("wayfern", other_host_os());
    let uuid_dir = profiles_dir.path().join(profile.id.to_string());
    fs::create_dir_all(&uuid_dir).unwrap();
    fs::write(uuid_dir.join("metadata.json"), b"{}").unwrap();
    assert!(awaits_first_download(&profile, profiles_dir.path()));

    // An empty directory tree is still nothing to launch on.
    let data_dir = profile.get_profile_data_path(profiles_dir.path());
    fs::create_dir_all(data_dir.join("Default")).unwrap();
    assert!(awaits_first_download(&profile, profiles_dir.path()));

    // Once any file is there, the launch goes ahead as for any profile.
    fs::write(data_dir.join("Local State"), b"{}").unwrap();
    assert!(!awaits_first_download(&profile, profiles_dir.path()));
  }

  #[test]
  fn only_a_synced_profile_from_another_os_waits_for_a_download() {
    let profiles_dir = tempfile::TempDir::new().unwrap();
    // A new profile created here launches on an empty directory.
    let local = synced_profile("wayfern", &crate::profile::types::get_host_os());
    assert!(!awaits_first_download(&local, profiles_dir.path()));
    // Without sync there is nothing to download.
    let mut unsynced = synced_profile("wayfern", other_host_os());
    unsynced.sync_mode = SyncMode::Disabled;
    assert!(!awaits_first_download(&unsynced, profiles_dir.path()));
    // A profile bound to another OS never launches here at all.
    let bound = synced_profile("camoufox", other_host_os());
    assert!(!awaits_first_download(&bound, profiles_dir.path()));
  }

  #[test]
  fn test_rfc3339_secs() {
    assert_eq!(rfc3339_secs("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(rfc3339_secs("2024-01-01T00:00:00Z"), Some(1_704_067_200));
    // S3 returns sub-second precision and offsets other than Z.
    assert_eq!(
      rfc3339_secs("2024-01-01T01:00:00.500+01:00"),
      Some(1_704_067_200)
    );
    assert_eq!(rfc3339_secs("not a date"), None);
    // Pre-epoch cannot be a tombstone write time; treat it as unreadable.
    assert_eq!(rfc3339_secs("1969-12-31T23:59:59Z"), None);
  }

  #[test]
  fn test_checkpoint_sqlite_wal_files() {
    let temp_dir = tempfile::TempDir::new().unwrap();
    let db_path = temp_dir.path().join("test.db");

    // Create a SQLite database in WAL mode and insert data.
    // Use std::mem::forget to prevent the connection destructor from running,
    // which simulates a browser crash where WAL is not checkpointed.
    {
      let conn = rusqlite::Connection::open(&db_path).unwrap();
      conn.pragma_update(None, "journal_mode", "WAL").unwrap();
      conn.pragma_update(None, "wal_autocheckpoint", "0").unwrap();
      conn
        .execute(
          "CREATE TABLE cookies (id INTEGER PRIMARY KEY, value TEXT)",
          [],
        )
        .unwrap();
      conn
        .execute(
          "INSERT INTO cookies (value) VALUES ('session_token_123')",
          [],
        )
        .unwrap();
      // Leak the connection to prevent auto-checkpoint on drop
      std::mem::forget(conn);
    }

    // Verify WAL file exists and has data
    let wal_path = temp_dir.path().join("test.db-wal");
    assert!(wal_path.exists(), "WAL file should exist");
    let wal_size = fs::metadata(&wal_path).unwrap().len();
    assert!(wal_size > 0, "WAL file should be non-empty");

    // Run checkpoint
    checkpoint_sqlite_wal_files(temp_dir.path());

    // After checkpoint, WAL should be truncated (empty)
    let wal_size_after = fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);
    assert_eq!(
      wal_size_after, 0,
      "WAL should be truncated after checkpoint"
    );

    // Verify data is still accessible from the main database
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let value: String = conn
      .query_row("SELECT value FROM cookies WHERE id = 1", [], |row| {
        row.get(0)
      })
      .unwrap();
    assert_eq!(value, "session_token_123");
  }

  #[test]
  fn test_checkpoint_handles_missing_db() {
    let temp_dir = tempfile::TempDir::new().unwrap();

    // Create a WAL file without a corresponding database
    let wal_path = temp_dir.path().join("missing.db-wal");
    fs::write(&wal_path, b"fake wal data").unwrap();

    // Should not panic
    checkpoint_sqlite_wal_files(temp_dir.path());
  }

  #[test]
  fn test_checkpoint_skips_empty_wal() {
    let temp_dir = tempfile::TempDir::new().unwrap();
    let db_path = temp_dir.path().join("test.db");

    // Create a database and checkpoint immediately (WAL is empty)
    {
      let conn = rusqlite::Connection::open(&db_path).unwrap();
      conn.pragma_update(None, "journal_mode", "WAL").unwrap();
      conn
        .execute("CREATE TABLE t (id INTEGER PRIMARY KEY)", [])
        .unwrap();
    }

    // Create an empty WAL file
    let wal_path = temp_dir.path().join("test.db-wal");
    fs::write(&wal_path, b"").unwrap();

    // Should skip empty WAL without error
    checkpoint_sqlite_wal_files(temp_dir.path());
  }

  #[test]
  fn test_checkpoint_nested_directories() {
    let temp_dir = tempfile::TempDir::new().unwrap();
    let nested_dir = temp_dir.path().join("profile").join("Default");
    fs::create_dir_all(&nested_dir).unwrap();

    let db_path = nested_dir.join("Cookies");

    // Create a database with WAL data, leak connection to simulate crash
    {
      let conn = rusqlite::Connection::open(&db_path).unwrap();
      conn.pragma_update(None, "journal_mode", "WAL").unwrap();
      conn.pragma_update(None, "wal_autocheckpoint", "0").unwrap();
      conn
        .execute(
          "CREATE TABLE cookies (host_key TEXT, name TEXT, value TEXT)",
          [],
        )
        .unwrap();
      conn
        .execute(
          "INSERT INTO cookies VALUES ('.example.com', 'session', 'abc')",
          [],
        )
        .unwrap();
      std::mem::forget(conn);
    }

    let wal_path = nested_dir.join("Cookies-wal");
    assert!(wal_path.exists());

    // Checkpoint from the top-level directory
    checkpoint_sqlite_wal_files(temp_dir.path());

    // Verify data is in the main database
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let count: i64 = conn
      .query_row("SELECT COUNT(*) FROM cookies", [], |row| row.get(0))
      .unwrap();
    assert_eq!(count, 1);
  }

  /// A profile sync reads the profile, then waits on the network. These check
  /// what it writes back when the stored copy changed in that time.
  mod stored_copy {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    const PROXY: &str = "proxy-set-on-this-device";

    fn isolated() -> (tempfile::TempDir, crate::app_dirs::TestDirGuard) {
      let dir = tempfile::TempDir::new().unwrap();
      let guard = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
      (dir, guard)
    }

    fn saved(updated_at: u64, proxy_id: Option<&str>) -> BrowserProfile {
      let profile = BrowserProfile {
        id: uuid::Uuid::new_v4(),
        name: "synced".to_string(),
        browser: "wayfern".to_string(),
        sync_mode: SyncMode::Regular,
        proxy_id: proxy_id.map(str::to_string),
        last_launch: Some(77),
        last_sync: Some(updated_at),
        updated_at: Some(updated_at),
        ..BrowserProfile::default()
      };
      ProfileManager::instance().save_profile(&profile).unwrap();
      profile
    }

    fn stored(profile: &BrowserProfile) -> BrowserProfile {
      ProfileManager::instance()
        .find_profile(&profile.id.to_string())
        .unwrap()
    }

    fn metadata_file(profile: &BrowserProfile) -> PathBuf {
      ProfileManager::instance()
        .get_profiles_dir()
        .join(profile.id.to_string())
        .join("metadata.json")
    }

    /// The server holds `profile`'s metadata edited at `updated_at`; `body`
    /// answers its download.
    async fn remote(
      server: &MockServer,
      profile: &BrowserProfile,
      updated_at: u64,
      body: impl Respond + 'static,
    ) -> SyncEngine {
      let key = format!("profiles/{}/metadata.json", profile.id);
      Mock::given(method("POST"))
        .and(path("/v1/objects/stat"))
        .and(body_partial_json(json!({ "key": key })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
          "exists": true,
          "metadata": { "updated-at": updated_at.to_string() },
        })))
        .mount(server)
        .await;
      Mock::given(method("POST"))
        .and(path("/v1/objects/presign-download"))
        .and(body_partial_json(json!({ "key": key })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
          "url": format!("{}/bucket/metadata", server.uri()),
          "expiresAt": "2099-01-01T00:00:00Z",
        })))
        .mount(server)
        .await;
      Mock::given(method("GET"))
        .and(path("/bucket/metadata"))
        .respond_with(body)
        .mount(server)
        .await;
      SyncEngine::new(server.uri(), "token".to_string())
    }

    fn uploaded(profile: &BrowserProfile) -> Vec<u8> {
      let mut copy = profile.clone();
      copy.process_id = None;
      copy.last_launch = None;
      copy.last_sync = None;
      serde_json::to_vec(&copy).unwrap()
    }

    /// Saves an edit to the profile file while it serves the download, as an
    /// edit made on this device during the sync does.
    struct EditDuringDownload {
      file: PathBuf,
      edit: String,
      body: Vec<u8>,
    }

    impl Respond for EditDuringDownload {
      fn respond(&self, _: &Request) -> ResponseTemplate {
        std::fs::write(&self.file, &self.edit).unwrap();
        ResponseTemplate::new(200).set_body_bytes(self.body.clone())
      }
    }

    #[tokio::test]
    async fn a_newer_copy_from_another_device_replaces_the_local_one() {
      let _dirs = isolated();
      let local = saved(200, Some(PROXY));
      let mut elsewhere = local.clone();
      elsewhere.proxy_id = None;
      elsewhere.updated_at = Some(300);
      let server = MockServer::start().await;
      let engine = remote(
        &server,
        &local,
        300,
        ResponseTemplate::new(200).set_body_bytes(uploaded(&elsewhere)),
      )
      .await;

      let reconciled = engine.reconcile_profile_metadata(&local).await.unwrap();

      let kept = stored(&local);
      assert_eq!(kept.proxy_id, None, "the later edit wins");
      assert_eq!(kept.updated_at, Some(300));
      assert_eq!(kept.last_launch, Some(77), "device state stays");
      assert_eq!(reconciled.proxy_id, None);
    }

    #[tokio::test]
    async fn an_older_remote_copy_never_reverts_a_local_edit() {
      let _dirs = isolated();
      let local = saved(200, Some(PROXY));
      let mut older = local.clone();
      older.proxy_id = None;
      older.updated_at = Some(100);
      let server = MockServer::start().await;
      let engine = remote(
        &server,
        &local,
        100,
        ResponseTemplate::new(200).set_body_bytes(uploaded(&older)),
      )
      .await;
      Mock::given(method("POST"))
        .and(path("/v1/objects/presign-upload"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
          "url": format!("{}/bucket/upload", server.uri()),
          "expiresAt": "2099-01-01T00:00:00Z",
          "metadata": { "updated-at": "200", "group-id": "" },
        })))
        .expect(1)
        .mount(&server)
        .await;
      Mock::given(method("PUT"))
        .and(path("/bucket/upload"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

      let reconciled = engine.reconcile_profile_metadata(&local).await.unwrap();

      assert_eq!(stored(&local).proxy_id.as_deref(), Some(PROXY));
      assert_eq!(reconciled.proxy_id.as_deref(), Some(PROXY));
    }

    #[tokio::test]
    async fn a_switch_to_encrypted_publishes_the_mode_and_salt() {
      let _dirs = isolated();
      let synced = saved(200, None);
      let mut local = synced.clone();
      switch_sync_mode(&mut local, SyncMode::Encrypted);
      ProfileManager::instance().save_profile(&local).unwrap();
      let server = MockServer::start().await;
      let engine = remote(
        &server,
        &synced,
        200,
        ResponseTemplate::new(200).set_body_bytes(uploaded(&synced)),
      )
      .await;
      Mock::given(method("POST"))
        .and(path("/v1/objects/presign-upload"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
          "url": format!("{}/bucket/upload", server.uri()),
          "expiresAt": "2099-01-01T00:00:00Z",
        })))
        .expect(1)
        .mount(&server)
        .await;
      Mock::given(method("PUT"))
        .and(path("/bucket/upload"))
        .and(body_partial_json(json!({
          "sync_mode": "Encrypted",
          "encryption_salt": local.encryption_salt,
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

      engine.reconcile_profile_metadata(&local).await.unwrap();

      assert!(local.encryption_salt.is_some());
      assert!(local.updated_at > synced.updated_at);
    }

    #[test]
    fn the_same_mode_again_is_not_an_edit() {
      let mut profile = BrowserProfile {
        sync_mode: SyncMode::Encrypted,
        encryption_salt: Some("salt".to_string()),
        updated_at: Some(200),
        ..BrowserProfile::default()
      };
      switch_sync_mode(&mut profile, SyncMode::Encrypted);
      assert_eq!(profile.updated_at, Some(200));
      assert_eq!(profile.encryption_salt.as_deref(), Some("salt"));
    }

    #[tokio::test]
    async fn an_edit_saved_while_the_remote_copy_downloads_is_kept() {
      let _dirs = isolated();
      let read_by_sync = saved(200, None);
      let mut edit = read_by_sync.clone();
      edit.proxy_id = Some(PROXY.to_string());
      edit.updated_at = Some(400);
      let mut elsewhere = read_by_sync.clone();
      elsewhere.note = Some("from another device".to_string());
      elsewhere.updated_at = Some(300);
      let server = MockServer::start().await;
      let engine = remote(
        &server,
        &read_by_sync,
        300,
        EditDuringDownload {
          file: metadata_file(&read_by_sync),
          edit: serde_json::to_string_pretty(&edit).unwrap(),
          body: uploaded(&elsewhere),
        },
      )
      .await;

      let reconciled = engine
        .reconcile_profile_metadata(&read_by_sync)
        .await
        .unwrap();

      let kept = stored(&read_by_sync);
      assert_eq!(kept.proxy_id.as_deref(), Some(PROXY), "the edit stays");
      assert_eq!(kept.updated_at, Some(400));
      assert_eq!(reconciled.proxy_id.as_deref(), Some(PROXY));
    }

    /// Two people edit one profile at the same time: each keeps the change.
    #[tokio::test]
    async fn an_edit_here_and_an_edit_elsewhere_both_stay() {
      let _dirs = isolated();
      let shared = saved(200, None);
      let server = MockServer::start().await;
      let agree = remote(
        &server,
        &shared,
        200,
        ResponseTemplate::new(200).set_body_bytes(uploaded(&shared)),
      )
      .await;
      agree.reconcile_profile_metadata(&shared).await.unwrap();

      for (here_at, there_at) in [(250, 300), (300, 250), (300, 300)] {
        let mut here = shared.clone();
        here.proxy_id = Some(PROXY.to_string());
        here.tags = vec!["here".to_string()];
        here.updated_at = Some(here_at);
        ProfileManager::instance().save_profile(&here).unwrap();
        let mut there = shared.clone();
        there.note = Some("from a teammate".to_string());
        there.tags = vec!["there".to_string()];
        there.updated_at = Some(there_at);

        server.reset().await;
        let engine = remote(
          &server,
          &shared,
          there_at,
          ResponseTemplate::new(200).set_body_bytes(uploaded(&there)),
        )
        .await;
        Mock::given(method("POST"))
          .and(path("/v1/objects/presign-upload"))
          .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url": format!("{}/bucket/metadata", server.uri()),
            "expiresAt": "2099-01-01T00:00:00Z",
          })))
          .mount(&server)
          .await;
        Mock::given(method("PUT"))
          .and(path("/bucket/metadata"))
          .respond_with(ResponseTemplate::new(200))
          .expect(1)
          .mount(&server)
          .await;

        let joined = engine.reconcile_profile_metadata(&here).await.unwrap();
        assert_eq!(joined.proxy_id.as_deref(), Some(PROXY));
        assert_eq!(joined.note.as_deref(), Some("from a teammate"));
        assert_eq!(joined.tags, ["there", "here"]);
        assert_eq!(joined.updated_at, Some(301), "later than both");
        assert_eq!(stored(&shared).tags, joined.tags);
        let requests = server.received_requests().await.unwrap();
        let sent = requests
          .iter()
          .find(|r| r.method.as_str() == "PUT")
          .unwrap();
        let sent: BrowserProfile = serde_json::from_slice(&sent.body).unwrap();
        assert_eq!(sent.tags, joined.tags);

        // Back to the shared copy for the next round.
        std::fs::remove_file(
          metadata_file(&shared)
            .with_file_name(".donut-sync")
            .join("agreed-settings.json"),
        )
        .unwrap();
        ProfileManager::instance().save_profile(&shared).unwrap();
        server.reset().await;
        let agree = remote(
          &server,
          &shared,
          200,
          ResponseTemplate::new(200).set_body_bytes(uploaded(&shared)),
        )
        .await;
        agree.reconcile_profile_metadata(&shared).await.unwrap();
      }
    }

    /// Another device saves the settings between this device's look and its
    /// upload: the write is refused, and both edits stay.
    #[tokio::test]
    async fn an_edit_that_got_in_first_is_joined_not_replaced() {
      let _dirs = isolated();
      let shared = saved(200, None);
      let key = format!("profiles/{}/metadata.json", shared.id);
      let server = MockServer::start().await;
      let answers = |updated_at: u64, etag: &str| {
        Mock::given(method("POST"))
          .and(path("/v1/objects/stat"))
          .and(body_partial_json(json!({ "key": key })))
          .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "exists": true,
            "metadata": { "updated-at": updated_at.to_string() },
            "etag": etag,
          })))
      };
      answers(200, "one").mount(&server).await;
      let engine = SyncEngine::new(server.uri(), "token".to_string());
      engine.reconcile_profile_metadata(&shared).await.unwrap();

      let mut here = shared.clone();
      here.proxy_id = Some(PROXY.to_string());
      here.updated_at = Some(300);
      ProfileManager::instance().save_profile(&here).unwrap();
      let mut there = shared.clone();
      there.note = Some("from a teammate".to_string());
      there.updated_at = Some(300);

      server.reset().await;
      answers(200, "one").up_to_n_times(1).mount(&server).await;
      let engine = remote(
        &server,
        &shared,
        300,
        ResponseTemplate::new(200).set_body_bytes(uploaded(&there)),
      )
      .await;
      Mock::given(method("POST"))
        .and(path("/v1/objects/state"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
          "cursor": "c", "full": true, "objects": [], "deleted": [],
        })))
        .mount(&server)
        .await;
      let stored_answer =
        |item| ResponseTemplate::new(200).set_body_json(json!({ "items": [item] }));
      Mock::given(method("POST"))
        .and(path("/v1/objects/upload-batch"))
        .respond_with(stored_answer(
          json!({ "ok": false, "status": 412, "message": "changed" }),
        ))
        .up_to_n_times(1)
        .mount(&server)
        .await;
      Mock::given(method("POST"))
        .and(path("/v1/objects/upload-batch"))
        .respond_with(stored_answer(json!({ "ok": true })))
        .expect(1)
        .mount(&server)
        .await;

      let joined = engine.reconcile_profile_metadata(&here).await.unwrap();
      assert_eq!(joined.proxy_id.as_deref(), Some(PROXY));
      assert_eq!(joined.note.as_deref(), Some("from a teammate"));
      assert_eq!(joined.updated_at, Some(301));
    }

    #[test]
    fn a_sync_that_ran_across_an_edit_keeps_the_edit() {
      let _dirs = isolated();
      let read_by_sync = saved(200, None);
      let mut edit = read_by_sync.clone();
      edit.proxy_id = Some(PROXY.to_string());
      edit.updated_at = Some(400);
      ProfileManager::instance().save_profile(&edit).unwrap();

      mark_profile_synced(&read_by_sync).unwrap();

      let kept = stored(&read_by_sync);
      assert_eq!(kept.proxy_id.as_deref(), Some(PROXY));
      assert_eq!(kept.updated_at, Some(400));
      assert_eq!(kept.last_sync, Some(200), "the edit is not uploaded yet");
    }

    #[test]
    fn a_finished_sync_writes_only_its_time() {
      let _dirs = isolated();
      let read_by_sync = saved(200, None);
      ProfileManager::instance()
        .update_stored(&read_by_sync.id, |stored| {
          stored.process_id = Some(4242);
          true
        })
        .unwrap();

      mark_profile_synced(&read_by_sync).unwrap();

      let kept = stored(&read_by_sync);
      assert_eq!(kept.process_id, Some(4242));
      assert!(kept.last_sync.unwrap() >= crate::proxy_manager::now_secs() - 5);
    }
  }
}
