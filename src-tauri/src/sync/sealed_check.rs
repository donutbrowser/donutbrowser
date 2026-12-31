//! Whether what should be end-to-end encrypted is encrypted in the cloud, and
//! the repair when it is not.
//!
//! A profile in the encrypted mode is looked at once, and again after each
//! switch of its mode or when its manifest comes down in plain. Encrypted
//! bytes are 28 longer than what the manifest says, and an encrypted file's
//! object is named with the profile's key, so a list of the stored files is
//! enough and none is downloaded. The settings objects are small: they are
//! read.
//!
//! What was seen is kept in `encryption_checks.json`. An entry turns clean
//! only after the cloud was listed again without an open file, so a repair
//! that stops goes on with the next sync.

use super::client::{BatchFile, BatchItem};
use super::encryption;
use super::engine::{SyncEngine, UploadOnlyGuard};
use super::entity::EntityKind;
use super::manifest::{ManifestFileEntry, SyncManifest};
use super::profile_files::{content_name, forget_upload_record, ProfileFiles, Target, OBJECTS};
use super::profile_sync::{local_manifest, on_disk, Change, Stored};
use super::types::*;
use crate::profile::{BrowserProfile, ProfileManager};
use crate::proxy_manager::now_secs;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

/// The nonce before, and the tag after, the bytes of an encrypted file.
const SEAL_BYTES: u64 = 28;
/// A file no manifest names may be one that another device sends right now.
const UPLOAD_IN_PROGRESS_SECS: i64 = 3600;
/// When a check that could not finish is tried again.
pub(super) const AGAIN_SECS: u64 = 600;
/// A new password seals everything in one go; the check comes after it.
const AFTER_PASSWORD_SECS: u64 = 20;
const KEYS_AT_ONCE: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct ProfileState {
  files_clean: bool,
  points_clean: bool,
  /// The person switched this profile to encrypted, and read that its open
  /// restore points go.
  delete_points: bool,
  /// Open files were in the cloud, so the restore points made from it can
  /// hold some that no manifest names.
  doubt_points: bool,
  /// Open restore points nobody was asked about.
  open_points: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Checks {
  profiles: HashMap<String, ProfileState>,
  settings_clean: bool,
  #[serde(skip)]
  settings_due: u64,
}

struct Loaded {
  path: PathBuf,
  checks: Checks,
}

fn with_checks<R>(f: impl FnOnce(&mut Checks) -> (R, bool)) -> R {
  static CHECKS: Mutex<Option<Loaded>> = Mutex::new(None);
  let path = crate::app_dirs::data_dir().join("encryption_checks.json");
  let mut guard = CHECKS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  if guard.as_ref().is_none_or(|loaded| loaded.path != path) {
    let checks = std::fs::read(&path)
      .ok()
      .and_then(|json| serde_json::from_slice(&json).ok())
      .unwrap_or_default();
    *guard = Some(Loaded { path, checks });
  }
  let loaded = guard.as_mut().expect("loaded above");
  let (result, changed) = f(&mut loaded.checks);
  if changed {
    let saved = serde_json::to_vec(&loaded.checks)
      .map_err(std::io::Error::other)
      .and_then(|json| {
        if let Some(parent) = loaded.path.parent() {
          std::fs::create_dir_all(parent)?;
        }
        let part = loaded.path.with_extension("json.tmp");
        std::fs::write(&part, json)?;
        std::fs::rename(part, &loaded.path)
      });
    if let Err(e) = saved {
      log::warn!("Encryption checks not saved err=\"{e}\"");
    }
  }
  result
}

fn change(profile_id: &str, f: impl FnOnce(&mut ProfileState)) {
  with_checks(|checks| {
    let state = checks.profiles.entry(profile_id.to_string()).or_default();
    let before = state.clone();
    f(state);
    let changed = *state != before;
    ((), changed)
  });
}

fn state_of(profile_id: &str) -> ProfileState {
  with_checks(|checks| {
    let state = checks.profiles.get(profile_id).cloned();
    (state.unwrap_or_default(), false)
  })
}

/// The cloud may hold open files of this profile: its next sync looks.
pub(super) fn look_again(profile_id: &str) {
  change(profile_id, |state| {
    state.files_clean = false;
    state.points_clean = false;
  });
}

/// The person switches the profile to encrypted.
pub(super) fn switched_to_encrypted(profile_id: &str) {
  look_again(profile_id);
  change(profile_id, |state| state.delete_points = true);
}

/// The profile is no longer encrypted, or no longer in the cloud.
pub(super) fn forget(profile_id: &str) {
  with_checks(|checks| ((), checks.profiles.remove(profile_id).is_some()));
}

pub(super) fn is_open_point(profile_id: &str, point: &str) -> bool {
  state_of(profile_id)
    .open_points
    .iter()
    .any(|id| id == point)
}

/// What is in the cloud was stored without this password.
pub(super) fn password_changed() {
  with_checks(|checks| {
    checks.settings_due = now_secs() + AFTER_PASSWORD_SECS;
    ((), std::mem::take(&mut checks.settings_clean))
  });
}

/// Settings came down in plain although this device has a password.
pub(super) fn settings_came_open() {
  with_checks(|checks| {
    let was_clean = std::mem::take(&mut checks.settings_clean);
    if was_clean {
      checks.settings_due = now_secs() + AFTER_PASSWORD_SECS;
    }
    ((), was_clean)
  });
}

/// Whether the settings check runs now. A yes counts as a try.
pub(super) fn take_settings_check() -> bool {
  let now = now_secs();
  let due = |checks: &Checks| !checks.settings_clean && checks.settings_due <= now;
  if !with_checks(|checks| (due(checks), false)) || !encryption::has_e2e_password() {
    return false;
  }
  with_checks(|checks| {
    let due = due(checks);
    checks.settings_due = now + AGAIN_SECS;
    (due, false)
  })
}

/// What a list of a profile's stored files shows.
#[derive(Debug, Default, PartialEq)]
struct Audit {
  /// Files, by path, of which a copy is not encrypted with the profile's key.
  open: HashSet<String>,
  /// Objects no file of the manifest is: nobody can say what they hold.
  unnamed: Vec<String>,
  /// Files the manifest does not name, by key below the profile.
  strays: Vec<String>,
  /// The same, too new to delete.
  new_strays: usize,
}

impl Audit {
  fn is_clean(&self) -> bool {
    *self == Self::default()
  }
}

/// `listed`: key below the profile, size, and seconds since it was written.
fn audit(manifest: &SyncManifest, listed: &[(&str, u64, i64)], key: &[u8; 32]) -> Audit {
  let mut found = Audit::default();
  let by_path: HashMap<&str, &ManifestFileEntry> = manifest
    .files
    .iter()
    .map(|f| (f.path.as_str(), f))
    .collect();
  let mut sealed_objects = HashSet::new();
  for file in &manifest.files {
    let name = format!("{OBJECTS}{}", content_name(Some(key), &file.hash));
    if file.object.as_ref().is_some_and(|object| *object != name) {
      found.open.insert(file.path.clone());
    }
    sealed_objects.insert(name);
  }
  for (stored, size, age) in listed {
    if stored.starts_with(OBJECTS) {
      if !sealed_objects.contains(*stored) {
        found.unnamed.push(stored.to_string());
      }
    } else if let Some(path) = stored.strip_prefix("files/") {
      match by_path.get(path) {
        Some(file) if *size == file.size + SEAL_BYTES => {}
        Some(_) => {
          found.open.insert(path.to_string());
        }
        None if *age >= UPLOAD_IN_PROGRESS_SECS => found.strays.push(stored.to_string()),
        None => found.new_strays += 1,
      }
    }
  }
  found
}

fn age_secs(last_modified: &str) -> i64 {
  chrono::DateTime::parse_from_rfc3339(last_modified).map_or(0, |at| {
    (chrono::Utc::now() - at.with_timezone(&chrono::Utc)).num_seconds()
  })
}

/// How long `len` bytes are as a sealed settings object.
fn envelope_len(len: u64) -> u64 {
  let around = r#"{"v":1,"salt":"","ct":""}"#.len() as u64;
  let salt = 24;
  around + salt + (len + SEAL_BYTES).div_ceil(3) * 4
}

impl SyncEngine {
  async fn audit_under(
    &self,
    root: &str,
    manifest: &SyncManifest,
    key: &[u8; 32],
  ) -> SyncResult<Audit> {
    let listed = self.client.list_all(&format!("{root}files/")).await?;
    let listed: Vec<(&str, u64, i64)> = listed
      .iter()
      .filter_map(|object| {
        let stored = object.key.strip_prefix(root)?;
        Some((stored, object.size, age_secs(&object.last_modified)))
      })
      .collect();
    Ok(audit(manifest, &listed, key))
  }

  /// Makes sure that no file of an encrypted profile is open in the cloud,
  /// after a sync left `stored` there. Returns the copy that is there now, or
  /// `None` while something open is left. The caller holds the sync lock.
  pub(super) async fn seal_stored_copy(
    &self,
    profile: &BrowserProfile,
    files: &ProfileFiles<'_>,
    root: &str,
    stored: Stored,
  ) -> SyncResult<Option<Stored>> {
    let Some(key) = files.key else {
      forget(files.profile_id);
      return Ok(Some(stored));
    };
    let profile_id = files.profile_id;
    if !stored.manifest.encrypted {
      look_again(profile_id);
    }
    let state = state_of(profile_id);
    if state.files_clean && state.points_clean {
      return Ok(Some(stored));
    }
    let stored = if state.files_clean {
      stored
    } else {
      let found = self.audit_under(root, &stored.manifest, &key).await?;
      let stored = if stored.manifest.encrypted && found.is_clean() {
        stored
      } else {
        let Some(repaired) = self
          .seal_again(profile, files, root, &stored, &found)
          .await?
        else {
          return Ok(None);
        };
        let left = self.audit_under(root, &repaired.manifest, &key).await?;
        if !left.is_clean() {
          log::warn!(
            "Open files left in the cloud profile={profile_id} files={} objects={} unnamed={}",
            left.open.len(),
            left.unnamed.len(),
            left.strays.len() + left.new_strays
          );
          return Ok(None);
        }
        repaired
      };
      change(profile_id, |state| state.files_clean = true);
      stored
    };
    if let Err(e) = self.check_restore_points(profile, root, &key).await {
      log::warn!("Restore points not checked for encryption profile={profile_id} err=\"{e}\"");
    }
    Ok(Some(stored))
  }

  /// Sends the open files again, encrypted, and deletes what is open. `None`
  /// when it has to wait for another device or for a team member who may.
  async fn seal_again(
    &self,
    profile: &BrowserProfile,
    files: &ProfileFiles<'_>,
    root: &str,
    stored: &Stored,
    found: &Audit,
  ) -> SyncResult<Option<Stored>> {
    let profile_id = files.profile_id;
    log::warn!(
      "Encrypted profile has files to replace in the cloud profile={profile_id} files={} objects={} unnamed={} manifest_open={}",
      found.open.len(),
      found.unnamed.len(),
      found.strays.len() + found.new_strays,
      !stored.manifest.encrypted
    );
    // Unnamed files alone are the rest of an earlier copy, as a rule encrypted.
    if !found.open.is_empty() || !stored.manifest.encrypted {
      change(profile_id, |state| state.doubt_points = true);
    }
    if self.read_only {
      return Ok(None);
    }
    let Some(_lease) = super::lease::hold_for_repair(profile).await else {
      return Ok(None);
    };
    // A launch stops this. The sync after the session goes on with it.
    let _stoppable = UploadOnlyGuard::mark(profile_id);

    let local = {
      let (dir, id) = (files.profile_dir.to_path_buf(), profile_id.to_string());
      on_disk(move || local_manifest(&id, &dir)).await?
    };
    let open: Vec<ManifestFileEntry> = local
      .files
      .iter()
      .filter(|file| found.open.contains(&file.path))
      .cloned()
      .collect();
    let beside = match self.client.can_publish().await {
      true => Some(self.stored_objects(root).await?),
      false => None,
    };
    let target = beside.as_ref().map_or(Target::Live, Target::Objects);
    let uploaded = files.upload(&open, &target).await?;
    let repaired = self
      .publish(
        files,
        Change {
          root,
          local: &local,
          remote: Some(stored),
          uploaded: &uploaded,
          deleted: &[],
          open: Some(&found.strays),
          checked: true,
        },
        beside.as_ref(),
      )
      .await?;
    if beside.is_none() {
      let gone: Vec<&String> = found.unnamed.iter().chain(&found.strays).collect();
      for stored in gone {
        self.client.delete(&format!("{root}{stored}"), None).await?;
      }
    }
    forget_upload_record(files.profile_dir);
    log::info!(
      "Encrypted profile repaired in the cloud profile={profile_id} files={} deleted={}",
      uploaded.stored.len(),
      found.unnamed.len() + found.strays.len()
    );
    Ok(Some(repaired))
  }

  /// Finds the restore points with open files. After a switch they go: the
  /// person read that before. Others are shown as open.
  async fn check_restore_points(
    &self,
    profile: &BrowserProfile,
    root: &str,
    key: &[u8; 32],
  ) -> SyncResult<()> {
    if self.read_only {
      return Ok(());
    }
    let profile_id = profile.id.to_string();
    let points = match self.list_restore_points(profile).await {
      Ok(points) => points,
      // A server without restore points.
      Err(e) if e.http_status() == Some(404) => Vec::new(),
      Err(e) => return Err(e),
    };
    let state = state_of(&profile_id);
    let mut open = Vec::new();
    for point in points {
      let point_root = format!("snapshots/{root}{}/", point.id);
      let kept = self
        .download_manifest(&format!("{point_root}manifest.json"), Some(key))
        .await?;
      let sealed = match kept {
        Some(kept) if kept.manifest.encrypted => {
          let found = self.audit_under(&point_root, &kept.manifest, key).await?;
          // It also has the objects of the copy before the one it keeps.
          let unnamed = found.unnamed.len() + found.strays.len() + found.new_strays;
          found.open.is_empty() && (unnamed == 0 || !state.doubt_points)
        }
        _ => false,
      };
      if sealed {
        continue;
      }
      if state.delete_points {
        self.delete_restore_point(profile, &point.id).await?;
        log::info!(
          "Open restore point deleted profile={profile_id} point={}",
          point.id
        );
      } else {
        open.push(point.id);
      }
    }
    if !open.is_empty() {
      log::warn!(
        "Open restore points of an encrypted profile profile={profile_id} points={}",
        open.len()
      );
      let _ = crate::events::emit(
        "restore-points-open",
        serde_json::json!({
          "profile_id": profile_id,
          "profile_name": profile.name,
          "count": open.len(),
        }),
      );
    }
    change(&profile_id, |state| {
      state.points_clean = true;
      state.doubt_points = false;
      state.open_points = open;
    });
    Ok(())
  }

  /// Encrypts the settings objects that are open in the cloud although this
  /// account has a sync password: proxies, VPNs, groups, extensions with
  /// their files, statuses, templates and the settings of each profile.
  pub(super) async fn seal_settings(&self) -> SyncResult<()> {
    if self.read_only {
      return Ok(());
    }
    let mut small = Vec::new();
    let mut open = Vec::new();
    for kind in EntityKind::ALL {
      let folder = format!("{}/", kind.folder());
      for object in self.client.list_all(&folder).await? {
        if EntityKind::of_key(&object.key).is_some() {
          small.push(object.key);
        } else if kind == EntityKind::Extension && !is_sealed_file(&object) {
          open.push(object.key);
        }
      }
    }
    let profiles = ProfileManager::instance()
      .list_profiles()
      .map_err(|e| SyncError::IoError(format!("Failed to list profiles: {e}")))?;
    for profile in profiles.iter().filter(|p| p.is_sync_enabled()) {
      let prefix = Self::get_team_key_prefix(profile).await;
      small.push(format!("{prefix}profiles/{}/metadata.json", profile.id));
    }
    let mut sealed = None;
    for keys in small.chunks(KEYS_AT_ONCE) {
      open.extend(self.open_among(keys, &mut sealed).await?);
    }
    // Sealed with another password, nobody else could read them.
    if let Some(sealed) = sealed.filter(|_| !open.is_empty()) {
      let opened = on_disk(move || Ok(encryption::maybe_unseal_after_download(&sealed)));
      if opened.await?.is_err() {
        return Err(SyncError::InvalidData(
          "The sync password of this device does not open the settings in the cloud".to_string(),
        ));
      }
    }
    let (mut left, mut refused) = (0, 0);
    for key in &open {
      match self.seal_object(key).await {
        Ok(()) => {}
        // Another device wrote it first.
        Err(SyncError::ConflictError(_)) => left += 1,
        // Only a member who may change it can.
        Err(SyncError::AuthError(_)) => refused += 1,
        Err(e) => return Err(e),
      }
    }
    if !open.is_empty() {
      log::warn!(
        "Open settings found in the cloud objects={} encrypted={} left={left} refused={refused}",
        open.len(),
        open.len() - left - refused
      );
    }
    if left == 0 {
      with_checks(|checks| {
        checks.settings_clean = true;
        ((), true)
      });
    }
    Ok(())
  }

  /// The keys among `keys` whose objects are open. `sealed` gets one that is
  /// not.
  async fn open_among(
    &self,
    keys: &[String],
    sealed: &mut Option<Vec<u8>>,
  ) -> SyncResult<Vec<String>> {
    let mut open = Vec::new();
    let mut alone: Vec<&String> = Vec::new();
    match self.client.download_batch(keys).await? {
      Some(mut stored) => {
        for key in keys {
          match stored.remove(key) {
            Some(BatchFile::Data(data)) => match encryption::is_envelope(&data) {
              true => *sealed = Some(data),
              false => open.push(key.clone()),
            },
            Some(BatchFile::TooLarge) => alone.push(key),
            _ => {}
          }
        }
      }
      None => alone.extend(keys),
    }
    for key in alone {
      match self.client.get_small(key).await? {
        Some(data) if encryption::is_envelope(&data) => *sealed = Some(data),
        Some(_) => open.push(key.clone()),
        None => {}
      }
    }
    Ok(open)
  }

  /// Puts an object back encrypted, unless it changed meanwhile. Its content
  /// and its time stay, so no device takes it for an edit.
  async fn seal_object(&self, key: &str) -> SyncResult<()> {
    let stat = self.client.stat_now(key).await?;
    if !stat.exists {
      return Ok(());
    }
    let Some(plain) = self.client.get_small(key).await? else {
      return Ok(());
    };
    if encryption::is_envelope(&plain) {
      return Ok(());
    }
    let (data, content_type) = encryption::maybe_seal_for_upload(&plain)
      .map_err(|e| SyncError::InvalidData(format!("Failed to seal settings: {e}")))?;
    self
      .client
      .put_small(BatchItem {
        key: key.to_string(),
        data,
        content_type: Some(content_type.to_string()),
        expected: stat.as_expected(),
        metadata: stat.metadata,
      })
      .await
  }
}

/// Whether an extension's stored file is as long as this device's copy is
/// once sealed. A file this device lacks counts as open, and is read.
fn is_sealed_file(object: &ListObject) -> bool {
  let mut parts = object.key.split('/');
  let (Some(_), Some(id), Some("file"), Some(name), None) = (
    parts.next(),
    parts.next(),
    parts.next(),
    parts.next(),
    parts.next(),
  ) else {
    return true;
  };
  if !crate::app_dirs::is_plain_path_part(id) || !crate::app_dirs::is_plain_path_part(name) {
    return false;
  }
  let dir = crate::extension_manager::EXTENSION_MANAGER
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .get_file_dir_public(id);
  std::fs::metadata(dir.join(name)).is_ok_and(|file| object.size == envelope_len(file.len()))
}

#[cfg(test)]
#[path = "sealed_check_tests.rs"]
mod tests;
