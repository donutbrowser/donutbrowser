//! One profile's reconcile with storage: which way each file goes, and when
//! the copy the others see changes.

use super::encryption;
use super::engine::{
  register_sync_cancel, sync_lock, syncs_browser_files, ProfileSyncOutcome, SyncCancelGuard,
  SyncEngine, SyncPass, UploadOnlyGuard, LOCAL_CHANGES_WAIT,
};
use super::incoming::{Incoming, Plan};
use super::manifest::{
  self, compute_diff_with_bias, generate_manifest, get_cache_path, DiffBias, HashCache,
  ManifestFileEntry, SyncManifest, Unmatched, UnmatchedFile,
};
use super::profile_files::{self, Fetched, ProfileFiles};
use super::types::*;
use crate::events;
use crate::profile::types::BrowserProfile;
use crate::profile::ProfileManager;
use futures_util::StreamExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Remote files deleted at a time: a session can leave a thousand behind.
const REMOTE_DELETES_AT_ONCE: usize = 16;

fn emit_status(profile: &BrowserProfile, status: &str) {
  let _ = events::emit(
    "profile-sync-status",
    serde_json::json!({
      "profile_id": profile.id.to_string(),
      "profile_name": profile.name,
      "status": status,
    }),
  );
}

fn settled(profile: &BrowserProfile, outcome: ProfileSyncOutcome) -> ProfileSyncOutcome {
  emit_status(profile, outcome.row_status());
  outcome
}

/// Runs blocking file work off the async workers.
async fn on_disk<T: Send + 'static>(
  work: impl FnOnce() -> SyncResult<T> + Send + 'static,
) -> SyncResult<T> {
  tokio::task::spawn_blocking(work)
    .await
    .map_err(|e| SyncError::IoError(format!("Sync file task failed: {e}")))?
}

fn io_error(what: &'static str) -> impl Fn(std::io::Error) -> SyncError {
  move |e| SyncError::IoError(format!("{what}: {e}"))
}

/// Finishes an install a crash cut short, then lists and hashes the folder.
fn local_manifest(profile_id: &str, profile_dir: &Path) -> SyncResult<SyncManifest> {
  if Incoming::of(profile_dir)
    .finish()
    .map_err(io_error("Interrupted download not installed"))?
  {
    log::info!("Interrupted profile download installed profile={profile_id}");
  }
  // WAL files never sync, so what they hold goes into the databases first.
  super::engine::checkpoint_sqlite_wal_files(profile_dir);

  #[cfg(target_os = "windows")]
  match crate::profile_import::keyring::write_key_file_from_local_state(
    &profile_dir.join("profile"),
  ) {
    Ok(true) => log::info!("Key file written from Local State profile={profile_id}"),
    Ok(false) => {}
    Err(e) => log::warn!("Key file not written profile={profile_id} err=\"{e}\""),
  }

  let cache_path = get_cache_path(profile_dir);
  let mut hash_cache = HashCache::load(&cache_path);
  let manifest = generate_manifest(profile_id, profile_dir, &mut hash_cache)?;
  hash_cache.save(&cache_path)?;
  Ok(manifest)
}

/// Puts downloaded files into the profile and deletes the ones that went, all
/// or nothing, and notes what storage could not give as the manifest says.
pub(super) fn install(
  profile_dir: &Path,
  fetched: Fetched,
  deletes: Vec<String>,
) -> SyncResult<()> {
  if fetched.staged.is_empty() && fetched.missing.is_empty() && deletes.is_empty() {
    return Ok(());
  }
  // The files that differ are noted before they arrive: noted later, a crash
  // in between would make them look like edits of this device.
  let mut unmatched = Unmatched::load(profile_dir);
  let cache_path = get_cache_path(profile_dir);
  let mut cache = HashCache::load(&cache_path);
  for file in &fetched.staged {
    if file.hash == file.wanted {
      unmatched.0.remove(&file.path);
    } else {
      unmatched.0.insert(
        file.path.clone(),
        UnmatchedFile {
          remote: file.wanted.clone(),
          local: Some(file.hash.clone()),
        },
      );
    }
  }
  for file in &fetched.missing {
    let local = manifest::hash_of(&profile_dir.join(&file.path))?;
    unmatched.0.insert(
      file.path.clone(),
      UnmatchedFile {
        remote: file.hash.clone(),
        local,
      },
    );
  }
  for path in &deletes {
    unmatched.0.remove(path);
  }
  unmatched
    .save(profile_dir)
    .map_err(io_error("Unmatched files not noted"))?;

  let plan = Plan {
    moves: fetched
      .staged
      .iter()
      .map(|f| (f.slot.clone(), f.path.clone()))
      .collect(),
    deletes,
  };
  Incoming::of(profile_dir)
    .install(&plan)
    .map_err(io_error("Downloaded files not installed"))?;
  for file in fetched.staged {
    cache.note(profile_dir, &file.path, file.hash);
  }
  for path in &plan.deletes {
    cache.entries.remove(path);
  }
  cache.save(&cache_path)
}

/// Notes the copy both sides hold now, and ends a taken-over session's hold
/// on the profile: its next sync goes by what changed again.
pub(super) fn note_synced(profile_id: &str, profile_dir: &Path, manifest: &SyncManifest) {
  if let Err(e) = manifest::save_synced(profile_dir, manifest) {
    log::warn!("Synced state not saved profile={profile_id} err=\"{e}\"");
  }
  super::lease::clear_taken_over(profile_id);
}

/// Records the finished sync of `synced` on the stored profile, and returns
/// the stored copy. The files can take minutes, and an edit saved meanwhile is
/// newer than `synced`: it keeps the stored copy as it is, and its own queued
/// sync uploads it.
pub(super) fn mark_profile_synced(synced: &BrowserProfile) -> SyncResult<BrowserProfile> {
  let stored = ProfileManager::instance()
    .update_stored(&synced.id, |stored| {
      if stored.updated_at != synced.updated_at {
        return false;
      }
      stored.last_sync = Some(super::conflicts::synced_at(stored.updated_at));
      true
    })
    .map_err(|e| SyncError::IoError(format!("Failed to save profile sync time: {e}")))?;
  if stored.updated_at != synced.updated_at {
    log::info!(
      "Profile edited during sync, edit kept profile={} synced_updated_at={} updated_at={}",
      synced.id,
      synced.updated_at.unwrap_or(0),
      stored.updated_at.unwrap_or(0)
    );
  }
  Ok(stored)
}

impl SyncEngine {
  pub async fn sync_profile(
    &self,
    app_handle: &tauri::AppHandle,
    profile: &BrowserProfile,
  ) -> SyncResult<()> {
    self
      .sync_profile_with_bias(app_handle, profile, DiffBias::Auto)
      .await
      .map(|_| ())
  }

  /// Reconcile a profile, stating which side wins and whether anything happened.
  ///
  /// Every skip below returns `Ok(())` from `sync_profile`, so a caller
  /// that treated success as "the profile is now current" would clear the local
  /// launch gate without having downloaded a single byte, and the user would
  /// then open a stale profile over the session's work. `Skipped` says so.
  pub async fn sync_profile_with_bias(
    &self,
    app_handle: &tauri::AppHandle,
    profile: &BrowserProfile,
    bias: DiffBias,
  ) -> SyncResult<ProfileSyncOutcome> {
    self
      .sync_profile_inner(app_handle, profile, bias, SyncPass::Both)
      .await
  }

  pub(super) async fn sync_profile_inner(
    &self,
    app_handle: &tauri::AppHandle,
    profile: &BrowserProfile,
    bias: DiffBias,
    pass: SyncPass,
  ) -> SyncResult<ProfileSyncOutcome> {
    let reencrypt = pass == SyncPass::Reencrypt;
    let started = Instant::now();
    let profile_id = profile.id.to_string();
    let _sync_guard = sync_lock(&profile_id).lock_owned().await;
    let pending_session = match crate::remote_handoff::session_for(&profile_id) {
      Some((crate::remote_handoff::HandoffState::Running, _)) => {
        return Ok(ProfileSyncOutcome::Skipped("profile is running remotely"));
      }
      Some((crate::remote_handoff::HandoffState::PendingSync, session_id)) => Some(session_id),
      None => None,
    };
    if bias == DiffBias::PreferRemote && pending_session.is_none() {
      return Ok(ProfileSyncOutcome::Skipped(
        "remote work was already pulled",
      ));
    }
    if reencrypt && pending_session.is_some() {
      return Err(SyncError::InvalidData(
        "Remote profile changes are pending".to_string(),
      ));
    }
    let bias = if pending_session.is_some() {
      DiffBias::PreferRemote
    } else {
      bias
    };
    let current_profile = ProfileManager::instance()
      .list_profiles()
      .map_err(|e| SyncError::IoError(format!("Failed to read profile: {e}")))?
      .into_iter()
      .find(|current| current.id == profile.id)
      .ok_or_else(|| SyncError::InvalidData(format!("Profile {profile_id} not found")))?;
    let profile = &current_profile;

    if !syncs_browser_files(profile) {
      log::debug!("Profile sync: cross-OS, metadata only profile={profile_id}");
      self.sync_cross_os_metadata(app_handle, profile).await?;
      // The browser files are the thing a remote session changes, and a cross-OS
      // profile syncs none of them here, so this is not a completed pull.
      return Ok(ProfileSyncOutcome::Skipped("cross-OS profile"));
    }
    if Self::is_self_hosted_sync().await && profile.created_by_id.is_some() {
      return Ok(ProfileSyncOutcome::Skipped(
        "team profile, self-hosted sync",
      ));
    }
    if profile.process_id.is_some() {
      return Ok(ProfileSyncOutcome::Skipped("profile is running locally"));
    }

    // Another team member, or one of this user's own remote sessions.
    if pending_session.is_some()
      && crate::team_lock::TEAM_LOCK
        .is_locked_by_another(&profile_id)
        .await
    {
      crate::team_lock::TEAM_LOCK
        .fetch_locks()
        .await
        .map_err(SyncError::NetworkError)?;
    }
    if crate::team_lock::TEAM_LOCK
      .is_locked_by_another(&profile_id)
      .await
    {
      return Ok(ProfileSyncOutcome::Skipped("profile is locked elsewhere"));
    }

    let reconciled_profile = self.reconcile_profile_metadata(profile).await?;
    let profile = &reconciled_profile;
    let encryption_key = Self::profile_encryption_key(profile)?;
    let profile_dir = ProfileManager::instance()
      .get_profiles_dir()
      .join(&profile_id);
    let cancel_flag = register_sync_cancel(&profile_id);
    let _cancel_guard = SyncCancelGuard(profile_id.clone());
    let key_prefix = Self::get_team_key_prefix(profile).await;

    log::debug!(
      "Profile sync started profile={profile_id} team={}",
      !key_prefix.is_empty()
    );
    emit_status(profile, "syncing");
    std::fs::create_dir_all(&profile_dir)
      .map_err(io_error("Failed to create the profile directory"))?;

    let mut local = {
      let (dir, id) = (profile_dir.clone(), profile_id.clone());
      on_disk(move || local_manifest(&id, &dir)).await?
    };
    log::debug!(
      "Profile manifest built profile={profile_id} files={} bytes={}",
      local.files.len(),
      local.files.iter().map(|f| f.size).sum::<u64>()
    );

    let remote = if reencrypt {
      // Compared against no copy, so every file is rewritten. The stored
      // manifest stays: without it a device with the previous password could
      // race this upload and publish one nobody can decrypt anymore.
      None
    } else {
      let key = format!("{key_prefix}profiles/{profile_id}/manifest.json");
      self
        .download_manifest(&key, encryption_key.as_ref())
        .await?
    };
    if remote.is_none() {
      if pending_session.is_some() {
        return Ok(settled(
          profile,
          ProfileSyncOutcome::Skipped("remote manifest is not available yet"),
        ));
      }
      if self.read_only {
        return Ok(settled(
          profile,
          ProfileSyncOutcome::Skipped("the team role cannot add profiles"),
        ));
      }
    }

    let unmatched = Unmatched::load(&profile_dir).settle(&mut local);
    let bias = match (&remote, bias, &pending_session) {
      (Some(remote), DiffBias::Auto, None) => {
        self
          .direction_since_sync(profile, &profile_dir, &local, remote)
          .await
      }
      _ => bias,
    };
    let mut diff = compute_diff_with_bias(&local, remote.as_ref(), bias);
    if let Some(remote) = &remote {
      diff.take_settled(&unmatched, remote);
    }

    if let Some(remote) = remote
      .as_ref()
      .filter(|_| diff.is_empty() && profile.last_sync.is_some())
    {
      log::debug!(
        "Profile already in sync profile={profile_id} files={} elapsed_ms={}",
        local.files.len(),
        started.elapsed().as_millis()
      );
      if let Some(session_id) = &pending_session {
        crate::remote_handoff::clear_pending(&profile_id, session_id);
      }
      note_synced(&profile_id, &profile_dir, remote);
      // Nothing to transfer IS a completed reconcile: the local copy already
      // matches what the host pushed, which is exactly what the caller waits for.
      return Ok(settled(profile, ProfileSyncOutcome::Completed));
    }

    let upload_only = diff.files_to_download.is_empty() && diff.files_to_delete_local.is_empty();
    if upload_only && pass == SyncPass::PullForLaunch {
      return Ok(settled(
        profile,
        ProfileSyncOutcome::Skipped(LOCAL_CHANGES_WAIT),
      ));
    }
    // A re-encryption or the return of a remote session must finish.
    let _upload_only = (upload_only && pass == SyncPass::Both && pending_session.is_none())
      .then(|| UploadOnlyGuard::mark(&profile_id));

    let key_files = manifest::key_file_changes(&diff, &local, pending_session.is_none());
    // The remote copy lacks a key file this device has. Deleting it would lose
    // every encrypted cookie, so it stays and goes up with the rest.
    let mut deletes = Vec::new();
    for path in std::mem::take(&mut diff.files_to_delete_local) {
      let kept = (pending_session.is_none() && manifest::is_key_material(&path))
        .then(|| local.files.iter().find(|f| f.path == path))
        .flatten();
      match kept {
        Some(file) => {
          log::warn!(
            "Remote copy lacks a key file, local kept profile={profile_id} file={}",
            file.path
          );
          diff.files_to_upload.push(file.clone());
        }
        None => deletes.push(path),
      }
    }
    // What goes up waits when the browser or a remote session's return does:
    // the sync that follows sends it.
    if pass == SyncPass::PullForLaunch || pending_session.is_some() {
      diff.files_to_upload.clear();
    }
    log::debug!(
      "Profile diff profile={profile_id} upload={} download={} delete_local={} delete_remote={}",
      diff.files_to_upload.len(),
      diff.files_to_download.len(),
      deletes.len(),
      diff.files_to_delete_remote.len()
    );
    let bytes = |files: &[ManifestFileEntry]| files.iter().map(|f| f.size).sum::<u64>();
    let (upload_bytes, download_bytes) =
      (bytes(&diff.files_to_upload), bytes(&diff.files_to_download));
    let _ = events::emit(
      "profile-sync-progress",
      serde_json::json!({
        "profile_id": profile_id,
        "profile_name": profile.name,
        "phase": "started",
        "total_files": diff.files_to_upload.len()
          + diff.files_to_download.len()
          + deletes.len()
          + diff.files_to_delete_remote.len(),
        "total_bytes": upload_bytes + download_bytes
      }),
    );

    let files = ProfileFiles {
      client: &self.client,
      profile_id: &profile_id,
      profile_name: &profile.name,
      profile_dir: &profile_dir,
      key: encryption_key,
      key_prefix: &key_prefix,
      cancel: &cancel_flag,
    };
    let cancelled = |stage: &str| {
      if cancel_flag.load(Ordering::Relaxed) {
        log::info!("Profile sync cancelled profile={profile_id} stage={stage}");
        return Err(SyncError::Cancelled);
      }
      Ok(())
    };
    let uploaded = files.upload(&diff.files_to_upload).await?;
    cancelled("upload")?;
    let fetched = files.fetch(&diff.files_to_download).await?;
    cancelled("download")?;
    if pending_session.is_some() && !fetched.missing.is_empty() {
      return Err(SyncError::NetworkError(
        "Remote profile download is incomplete".to_string(),
      ));
    }
    if !fetched.missing.is_empty() || fetched.staged.iter().any(|f| f.hash != f.wanted) {
      log::warn!(
        "Stored files are not what the remote manifest says profile={profile_id} missing={} differing={}",
        fetched.missing.len(),
        fetched
          .staged
          .iter()
          .filter(|f| f.hash != f.wanted)
          .count()
      );
    }
    let (downloaded, deleted) = (fetched.staged.len(), deletes.len());
    {
      let dir = profile_dir.clone();
      on_disk(move || install(&dir, fetched, deletes)).await?;
    }

    // The copy the others see changes only for what went up or away. After a
    // download alone it is already right.
    let publish = pending_session.is_none()
      && pass != SyncPass::PullForLaunch
      && (remote.is_none()
        || !uploaded.stored.is_empty()
        || !diff.files_to_delete_remote.is_empty());
    let stored = match (publish, remote) {
      (false, Some(remote)) => remote,
      (_, remote) => {
        let mut published = manifest::applied(
          &local,
          remote.as_ref(),
          &uploaded.stored,
          &diff.files_to_delete_remote,
        );
        published.encrypted = encryption_key.is_some();
        self
          .upload_manifest(
            &profile_id,
            &published,
            encryption_key.as_ref(),
            &key_prefix,
          )
          .await?;
        // Only now: a manifest must never name a file that is gone.
        self
          .delete_remote_files(&key_prefix, &profile_id, &diff.files_to_delete_remote)
          .await;
        published
      }
    };
    profile_files::forget_upload_record(&profile_dir);
    note_synced(&profile_id, &profile_dir, &stored);

    if pending_session.is_none() {
      self.sync_used_by(app_handle, profile).await;
    }
    let updated_profile = mark_profile_synced(profile)?;
    let _ = events::emit("profiles-changed", ());
    if let Some(session_id) = &pending_session {
      crate::remote_handoff::clear_pending(&profile_id, session_id);
    }
    emit_status(profile, "synced");
    crate::cookie_bot::report_profile_state(&updated_profile);

    log::info!(
      "Profile synced profile={profile_id} uploaded={} left_out={} downloaded={downloaded} deleted_local={deleted} deleted_remote={} key_files={key_files} bytes_up={upload_bytes} bytes_down={download_bytes} elapsed_ms={}",
      uploaded.stored.len(),
      uploaded.left_out,
      diff.files_to_delete_remote.len(),
      started.elapsed().as_millis()
    );
    if !uploaded.stored.is_empty() {
      self.maybe_auto_restore_point(&updated_profile);
    }
    Ok(ProfileSyncOutcome::Completed)
  }

  /// The proxy, group and VPN a profile uses, so another device can launch it.
  async fn sync_used_by(&self, app_handle: &tauri::AppHandle, profile: &BrowserProfile) {
    if let Some(proxy_id) = &profile.proxy_id {
      let _ = self.sync_proxy(proxy_id, Some(app_handle)).await;
    }
    if let Some(group_id) = &profile.group_id {
      let _ = self.sync_group(group_id, Some(app_handle)).await;
    }
    if let Some(vpn_id) = &profile.vpn_id {
      let _ = self.sync_vpn(vpn_id, Some(app_handle)).await;
    }
  }

  async fn delete_remote_files(&self, key_prefix: &str, profile_id: &str, paths: &[String]) {
    let delete = |path: String| async move {
      let key = format!("{key_prefix}profiles/{profile_id}/files/{path}");
      if let Err(e) = self.client.delete(&key, None).await {
        log::debug!("Unused file stays in storage path={path} err=\"{e}\"");
      }
    };
    futures_util::stream::iter(paths.to_vec())
      .for_each_concurrent(REMOTE_DELETES_AT_ONCE, delete)
      .await;
  }

  /// Which way a sync goes when this device knows the copy both sides held
  /// after the last sync: toward the side that changed since. When both
  /// changed, the local copy is kept and goes up, and the remote copy is kept
  /// in a restore point first. A profile whose lease another device took
  /// over takes the remote copy.
  async fn direction_since_sync(
    &self,
    profile: &BrowserProfile,
    profile_dir: &Path,
    local: &SyncManifest,
    remote: &SyncManifest,
  ) -> DiffBias {
    let profile_id = profile.id.to_string();
    if super::lease::was_taken_over(&profile_id) {
      log::info!("Profile sync takes the remote copy, lease was taken over profile={profile_id}");
      return DiffBias::PreferRemote;
    }
    let changed = manifest::changed_since_sync(profile_dir, local, remote);
    if changed == manifest::Changed::Both {
      log::warn!(
        "Profile changed on both sides since the last sync conflict=kept_local profile={profile_id} key_files={}",
        manifest::differing_key_files(local, remote)
      );
      if !self.read_only {
        if let Err(e) = self.create_restore_point(profile, "auto").await {
          log::warn!("Restore point of the remote copy failed profile={profile_id} err=\"{e}\"");
        }
      }
    }
    changed.bias()
  }

  pub(super) async fn download_manifest(
    &self,
    key: &str,
    encryption_key: Option<&[u8; 32]>,
  ) -> SyncResult<Option<SyncManifest>> {
    let stat = self.client.stat(key).await?;
    if !stat.exists {
      return Ok(None);
    }
    let presign = self.client.presign_download(key).await?;
    let data = self.client.download_bytes(&presign.url).await?;
    parse_manifest(&data, encryption_key).map(Some)
  }

  pub(super) async fn upload_manifest(
    &self,
    profile_id: &str,
    manifest: &SyncManifest,
    encryption_key: Option<&[u8; 32]>,
    key_prefix: &str,
  ) -> SyncResult<()> {
    let json = serde_json::to_vec(manifest)
      .map_err(|e| SyncError::SerializationError(format!("Failed to serialize manifest: {e}")))?;
    let (data, content_type) = match encryption_key {
      Some(key) => (
        encryption::encrypt_bytes(key, &json)
          .map_err(|e| SyncError::InvalidData(format!("Failed to encrypt manifest: {e}")))?,
        "application/octet-stream",
      ),
      None => (json, "application/json"),
    };
    let remote_key = format!("{key_prefix}profiles/{profile_id}/manifest.json");
    let presign = self
      .client
      .presign_upload(&remote_key, Some(content_type))
      .await?;
    self
      .client
      .upload_bytes(
        &presign.url,
        presign.transfer.as_ref(),
        &data,
        Some(content_type),
      )
      .await
  }

  /// Brings down the files of a profile this device has none of yet.
  pub(super) async fn download_all_files(
    &self,
    profile: &BrowserProfile,
    profile_dir: &Path,
    manifest: &SyncManifest,
    encryption_key: Option<[u8; 32]>,
    key_prefix: &str,
  ) -> SyncResult<()> {
    let profile_id = profile.id.to_string();
    let _sync_guard = sync_lock(&profile_id).lock_owned().await;
    let cancel_flag: Arc<AtomicBool> = register_sync_cancel(&profile_id);
    let _cancel_guard = SyncCancelGuard(profile_id.clone());
    let fetched = ProfileFiles {
      client: &self.client,
      profile_id: &profile_id,
      profile_name: &profile.name,
      profile_dir,
      key: encryption_key,
      key_prefix,
      cancel: &cancel_flag,
    }
    .fetch(&manifest.files)
    .await?;
    let dir = profile_dir.to_path_buf();
    on_disk(move || install(&dir, fetched, Vec::new())).await?;
    note_synced(&profile_id, profile_dir, manifest);
    Ok(())
  }
}

/// A manifest as stored: plain JSON, or sealed with the profile's key.
fn parse_manifest(data: &[u8], encryption_key: Option<&[u8; 32]>) -> SyncResult<SyncManifest> {
  if let Ok(manifest) = serde_json::from_slice(data) {
    return Ok(manifest);
  }
  let Some(key) = encryption_key else {
    return Err(SyncError::SerializationError(
      "Failed to parse manifest (not valid JSON and no encryption key available)".to_string(),
    ));
  };
  let decrypted = encryption::decrypt_bytes(key, data)
    .map_err(|e| SyncError::InvalidData(format!("Failed to decrypt manifest: {e}")))?;
  serde_json::from_slice(&decrypted)
    .map_err(|e| SyncError::SerializationError(format!("Failed to parse decrypted manifest: {e}")))
}
