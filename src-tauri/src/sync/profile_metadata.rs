//! A profile's settings: one small object beside its browser files.
//!
//! The newer copy wins, as for every other setting. When both sides changed
//! since they last agreed, their fields are joined instead (`merge`), so a
//! teammate's new tag and this device's new proxy both stay.

use super::encryption;
use super::engine::{group_meta, SyncEngine, GROUP_ID_META_KEY, GROUP_META_UNSUPPORTED};
use super::entity::EntityKind;
use super::merge::{self, Fields, Shape};
use super::types::*;
use crate::events;
use crate::profile::types::BrowserProfile;
use crate::profile::ProfileManager;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

const SHAPE: Shape = Shape {
  together: &[
    &["proxy_id", "vpn_id"],
    &["sync_mode", "encryption_salt"],
    &["browser", "version", "release_type", "wayfern_config"],
  ],
  sets: &["tags", "proxy_bypass_rules"],
  ignored: &[
    "id",
    "process_id",
    "last_launch",
    "last_sync",
    "updated_at",
    "created_at",
    "created_by_id",
    "created_by_email",
    "host_os",
    "ephemeral",
    "temporary",
  ],
};

/// The settings both sides last agreed on.
#[derive(Serialize, Deserialize)]
pub(super) struct Agreed {
  updated_at: u64,
  fields: Fields,
}

impl Agreed {
  fn path(profile_id: &str) -> PathBuf {
    ProfileManager::instance()
      .get_profiles_dir()
      .join(profile_id)
      .join(".donut-sync")
      .join("agreed-settings.json")
  }

  fn load(profile_id: &str) -> Option<Self> {
    serde_json::from_slice(&std::fs::read(Self::path(profile_id)).ok()?).ok()
  }

  pub(super) fn note(profile: &BrowserProfile) {
    let path = Self::path(&profile.id.to_string());
    let saved = fields_of(profile)
      .map_err(std::io::Error::other)
      .and_then(|fields| {
        let agreed = Self {
          updated_at: profile.updated_at.unwrap_or(0),
          fields,
        };
        if let Some(parent) = path.parent() {
          std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, serde_json::to_vec(&agreed)?)
      });
    if let Err(e) = saved {
      log::warn!(
        "Agreed settings not saved profile={} err=\"{e}\"",
        profile.id
      );
    }
  }
}

/// The profile as it is stored in the cloud: nothing of this device's state.
fn for_cloud(profile: &BrowserProfile) -> BrowserProfile {
  BrowserProfile {
    process_id: None,
    last_launch: None,
    last_sync: None,
    ..profile.clone()
  }
}

fn fields_of(profile: &BrowserProfile) -> Result<Fields, String> {
  match serde_json::to_value(for_cloud(profile)) {
    Ok(serde_json::Value::Object(fields)) => Ok(fields),
    Ok(_) => Err("a profile is not an object".to_string()),
    Err(e) => Err(e.to_string()),
  }
}

/// `local` and `remote` joined, later than both, and the fields whose older
/// change is lost.
fn joined(
  agreed: &Agreed,
  local: &BrowserProfile,
  remote: &BrowserProfile,
) -> Result<(BrowserProfile, Vec<String>), String> {
  let (local_at, remote_at) = (
    local.updated_at.unwrap_or(0),
    remote.updated_at.unwrap_or(0),
  );
  let merged = merge::merge(
    &agreed.fields,
    &fields_of(local)?,
    &fields_of(remote)?,
    local_at > remote_at,
    &SHAPE,
  );
  let mut profile: BrowserProfile =
    serde_json::from_value(serde_json::Value::Object(merged.fields)).map_err(|e| e.to_string())?;
  profile.updated_at = Some(local_at.max(remote_at) + 1);
  Ok((profile, merged.conflicts))
}

impl SyncEngine {
  async fn download_profile_metadata(&self, key: &str) -> SyncResult<BrowserProfile> {
    let presign = self.client.presign_download(key).await?;
    let raw = self.client.download_bytes(&presign.url).await?;
    let data = encryption::maybe_unseal_after_download(&raw)
      .map_err(|e| SyncError::InvalidData(format!("Failed to unseal profile metadata: {e}")))?;
    serde_json::from_slice(&data)
      .map_err(|e| SyncError::SerializationError(format!("Failed to parse metadata: {e}")))
  }

  /// Brings a profile's settings in line with the cloud, and returns the
  /// stored profile.
  pub(super) async fn reconcile_profile_metadata(
    &self,
    profile: &BrowserProfile,
  ) -> SyncResult<BrowserProfile> {
    match self.reconcile_metadata_once(profile).await {
      Err(SyncError::ConflictError(_)) => {
        log::info!(
          "Profile settings changed on another device at the same time, compared again profile={}",
          profile.id
        );
        let stored = ProfileManager::instance()
          .update_stored(&profile.id, |_| false)
          .map_err(|e| SyncError::IoError(format!("Failed to read profile settings: {e}")))?;
        self.after_conflict().reconcile_metadata_once(&stored).await
      }
      done => done,
    }
  }

  async fn reconcile_metadata_once(&self, profile: &BrowserProfile) -> SyncResult<BrowserProfile> {
    let profile_id = profile.id.to_string();
    let key_prefix = Self::get_team_key_prefix(profile).await;
    let remote_key = format!("{key_prefix}profiles/{profile_id}/metadata.json");
    let stat = self.client.stat(&remote_key).await?;
    if !stat.exists {
      self
        .upload_profile_metadata(&profile_id, profile, &key_prefix, stat.as_expected())
        .await?;
      return Ok(profile.clone());
    }

    let local_updated = profile.updated_at.unwrap_or(0);
    let remote_updated = self.remote_updated_at(&stat, &remote_key).await;
    // An upload of this device would be what both agree on. So a local edit
    // newer than that never went up, also when the remote one carries the
    // same second.
    let agreed = Agreed::load(&profile_id).filter(|agreed| {
      !self.read_only && local_updated > agreed.updated_at && remote_updated != agreed.updated_at
    });
    if let Some(agreed) = agreed {
      return self
        .join_profile_metadata(profile, &agreed, &key_prefix, stat.as_expected())
        .await;
    }

    if !self.remote_wins(local_updated, remote_updated) {
      // An object an older app wrote has no group, and a member limited to
      // some groups cannot reach it until it has one.
      let group_differs = stat.metadata.as_ref().is_some_and(|meta| {
        meta.get(GROUP_ID_META_KEY).map(String::as_str) != Some(group_meta(profile).as_str())
      }) && !GROUP_META_UNSUPPORTED.load(Ordering::Relaxed)
        && Self::is_team_seat().await;
      if local_updated > remote_updated || group_differs {
        self
          .upload_profile_metadata(&profile_id, profile, &key_prefix, stat.as_expected())
          .await?;
      } else if Agreed::load(&profile_id).is_none_or(|a| a.updated_at != local_updated) {
        Agreed::note(profile);
      }
      return Ok(profile.clone());
    }

    let remote = self.download_profile_metadata(&remote_key).await?;
    let (stored, replaced) = self.replace_stored(profile, remote)?;
    if replaced {
      Agreed::note(&stored);
      super::conflicts::note_download(
        self.read_only,
        "profile",
        &profile_id,
        Some(&profile.name),
        local_updated,
        profile.last_sync,
        remote_updated,
      );
    }
    Ok(stored)
  }

  async fn join_profile_metadata(
    &self,
    profile: &BrowserProfile,
    agreed: &Agreed,
    key_prefix: &str,
    expected: Expected,
  ) -> SyncResult<BrowserProfile> {
    let profile_id = profile.id.to_string();
    let remote_key = format!("{key_prefix}profiles/{profile_id}/metadata.json");
    let remote = self.download_profile_metadata(&remote_key).await?;
    let remote_is_newer = remote.updated_at > profile.updated_at;
    let (merged, conflicts) =
      joined(agreed, profile, &remote).map_err(SyncError::SerializationError)?;
    let (stored, replaced) = self.replace_stored(profile, merged)?;
    if !replaced {
      return Ok(stored);
    }
    log::info!(
      "Profile settings of two devices joined profile={profile_id} conflicts={}",
      if conflicts.is_empty() {
        "-".to_string()
      } else {
        conflicts.join(",")
      }
    );
    if remote_is_newer && !conflicts.is_empty() {
      super::conflicts::note_lost_edit("profile", &profile_id, Some(&profile.name));
    }
    self
      .upload_profile_metadata(&profile_id, &stored, key_prefix, expected)
      .await?;
    let _ = events::emit("profiles-changed", ());
    Ok(stored)
  }

  /// Puts `new` in place of the stored profile, unless that one was edited
  /// since `read` was read: that edit is newer than what was compared, and
  /// its own sync follows. The stored profile, and whether it was replaced.
  fn replace_stored(
    &self,
    read: &BrowserProfile,
    mut new: BrowserProfile,
  ) -> SyncResult<(BrowserProfile, bool)> {
    let mut replaced = false;
    let stored = ProfileManager::instance()
      .update_stored(&read.id, |stored| {
        if stored.updated_at.unwrap_or(0) != read.updated_at.unwrap_or(0) {
          return false;
        }
        // Process state is this device's own and never uploaded.
        new.process_id = stored.process_id;
        new.last_launch = stored.last_launch;
        new.last_sync = stored.last_sync;
        *stored = std::mem::take(&mut new);
        replaced = true;
        true
      })
      .map_err(|e| SyncError::IoError(format!("Failed to save profile settings: {e}")))?;
    if !replaced {
      log::info!(
        "Profile edited during sync, edit kept profile={} updated_at={}",
        read.id,
        stored.updated_at.unwrap_or(0)
      );
    }
    Ok((stored, replaced))
  }

  pub(super) async fn upload_profile_metadata(
    &self,
    profile_id: &str,
    profile: &BrowserProfile,
    key_prefix: &str,
    expected: Expected,
  ) -> SyncResult<()> {
    let sent = for_cloud(profile);
    let json = serde_json::to_string_pretty(&sent)
      .map_err(|e| SyncError::SerializationError(format!("Failed to serialize profile: {e}")))?;
    let remote_key = format!("{key_prefix}profiles/{profile_id}/metadata.json");
    let meta = HashMap::from([(GROUP_ID_META_KEY.to_string(), group_meta(&sent))]);
    self
      .upload_config_json_with(
        &remote_key,
        &json,
        sent.updated_at.unwrap_or(0),
        meta,
        expected,
      )
      .await?;
    if !self.read_only {
      Agreed::note(profile);
    }
    Ok(())
  }

  /// Sync only metadata for profiles bound to another OS (tags, notes,
  /// proxies, groups). No browser files are synced.
  pub(super) async fn sync_cross_os_metadata(
    &self,
    app_handle: &tauri::AppHandle,
    profile: &BrowserProfile,
  ) -> SyncResult<()> {
    let profile = self.reconcile_profile_metadata(profile).await?;
    if let Some(proxy_id) = &profile.proxy_id {
      let before = crate::proxy_manager::PROXY_MANAGER.proxies_before(proxy_id);
      for id in before.iter().chain([proxy_id]) {
        let _ = self.sync_entity(app_handle, EntityKind::Proxy, id).await;
      }
    }
    if let Some(group_id) = &profile.group_id {
      let _ = self
        .sync_entity(app_handle, EntityKind::Group, group_id)
        .await;
    }
    let _ = events::emit("profiles-changed", ());
    let _ = events::emit(
      "profile-sync-status",
      serde_json::json!({
        "profile_id": profile.id.to_string(),
        "profile_name": profile.name,
        "status": "synced"
      }),
    );
    log::debug!("Cross-OS profile metadata synced profile={}", profile.id);
    Ok(())
  }
}
