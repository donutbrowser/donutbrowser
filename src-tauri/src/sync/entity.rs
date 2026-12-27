//! The settings that sync whole, one small object each: proxies, groups,
//! VPNs, extensions, extension groups, profile statuses and templates.

use super::config_entities::{self, ConfigKind};
use super::engine::SyncEngine;
use super::types::{SyncError, SyncResult};
use crate::team_rights::Right;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
  Proxy,
  Group,
  Vpn,
  Extension,
  ExtensionGroup,
  Status,
  Template,
}

impl EntityKind {
  pub const ALL: [Self; 7] = [
    Self::Proxy,
    Self::Group,
    Self::Vpn,
    Self::Extension,
    Self::ExtensionGroup,
    Self::Status,
    Self::Template,
  ];

  /// The name in log lines and tombstone events.
  pub fn name(self) -> &'static str {
    match self {
      Self::Proxy => "proxy",
      Self::Group => "group",
      Self::Vpn => "vpn",
      Self::Extension => "extension",
      Self::ExtensionGroup => "extension_group",
      Self::Status => ConfigKind::Status.tombstone_type(),
      Self::Template => ConfigKind::Template.tombstone_type(),
    }
  }

  /// The folder of its objects, and of its tombstones under `tombstones/`.
  pub fn folder(self) -> &'static str {
    match self {
      Self::Proxy => "proxies",
      Self::Group => "groups",
      Self::Vpn => "vpns",
      Self::Extension => "extensions",
      Self::ExtensionGroup => "extension_groups",
      Self::Status => ConfigKind::Status.folder(),
      Self::Template => ConfigKind::Template.folder(),
    }
  }

  /// `proxies/<id>.json` -> the proxy. An extension's file, deeper in the
  /// same folder, is no entity.
  pub fn of_key(key: &str) -> Option<(Self, &str)> {
    let (folder, rest) = key.split_once('/')?;
    let kind = Self::ALL.into_iter().find(|kind| kind.folder() == folder)?;
    let id = rest.strip_suffix(".json")?;
    crate::app_dirs::is_plain_path_part(id).then_some((kind, id))
  }

  /// Whether the member's rules allow `right` on the entity. Everybody on the
  /// team sees the shared items: a profile needs its proxy.
  fn may(self, right: Right, id: &str) -> bool {
    match (self, right) {
      (Self::Group, _) => crate::team_rules::may_shared(right, Some(id)),
      (_, Right::See) => true,
      _ => crate::team_rules::may_shared(right, None),
    }
  }

  /// What `sync_lock` knows the entity by.
  pub fn lock_key(self, id: &str) -> String {
    format!("{}/{id}", self.folder())
  }

  /// The event that tells the pages how an entity's sync goes.
  pub fn status_event(self) -> Option<&'static str> {
    match self {
      Self::Proxy => Some("proxy-sync-status"),
      Self::Group => Some("group-sync-status"),
      Self::Vpn => Some("vpn-sync-status"),
      Self::Extension | Self::ExtensionGroup => Some("extension-sync-status"),
      Self::Status | Self::Template => None,
    }
  }
}

impl EntityKind {
  /// Whether this device has the entity and syncs it.
  pub fn is_synced_here(self, id: &str) -> bool {
    match self {
      Self::Proxy => crate::proxy_manager::PROXY_MANAGER
        .get_stored_proxies()
        .iter()
        .any(|p| p.id == id && p.sync_enabled),
      Self::Group => crate::group_manager::GROUP_MANAGER
        .lock()
        .unwrap()
        .get_all_groups()
        .unwrap_or_default()
        .iter()
        .any(|g| g.id == id && g.sync_enabled),
      Self::Vpn => crate::vpn::VPN_STORAGE
        .lock()
        .unwrap()
        .load_config(id)
        .is_ok_and(|vpn| vpn.sync_enabled),
      Self::Extension => crate::extension_manager::EXTENSION_MANAGER
        .lock()
        .unwrap()
        .get_extension(id)
        .is_ok_and(|ext| ext.sync_enabled),
      Self::ExtensionGroup => crate::extension_manager::EXTENSION_MANAGER
        .lock()
        .unwrap()
        .get_group(id)
        .is_ok_and(|group| group.sync_enabled),
      // These have no switch of their own.
      Self::Status | Self::Template => self.is_here(id),
    }
  }

  /// Whether this device has the entity, synced or not.
  pub fn is_here(self, id: &str) -> bool {
    match self {
      Self::Proxy => crate::proxy_manager::PROXY_MANAGER
        .get_stored_proxies()
        .iter()
        .any(|p| p.id == id),
      Self::Group => crate::group_manager::GROUP_MANAGER
        .lock()
        .unwrap()
        .get_all_groups()
        .unwrap_or_default()
        .iter()
        .any(|g| g.id == id),
      Self::Vpn => crate::vpn::VPN_STORAGE
        .lock()
        .unwrap()
        .load_config(id)
        .is_ok(),
      Self::Extension => crate::extension_manager::EXTENSION_MANAGER
        .lock()
        .unwrap()
        .get_extension(id)
        .is_ok(),
      Self::ExtensionGroup => crate::extension_manager::EXTENSION_MANAGER
        .lock()
        .unwrap()
        .get_group(id)
        .is_ok(),
      Self::Status | Self::Template => config_entities::all_local_ids()
        .iter()
        .any(|(kind, local)| Self::from(*kind) == self && local == id),
    }
  }

  /// Removes this device's copy, and nothing in the cloud.
  pub fn delete_here(self, id: &str) {
    let changed = match self {
      Self::Proxy => {
        let manager = &crate::proxy_manager::PROXY_MANAGER;
        let _ = std::fs::remove_file(manager.get_proxy_file_path(id));
        manager.remove_from_memory(id);
        "stored-proxies-changed"
      }
      Self::Group => {
        let _ = crate::group_manager::GROUP_MANAGER
          .lock()
          .unwrap()
          .delete_group_internal(id);
        "groups-changed"
      }
      Self::Vpn => {
        let _ = crate::vpn::VPN_STORAGE.lock().unwrap().delete_config(id);
        "vpn-configs-changed"
      }
      Self::Extension => {
        let _ = crate::extension_manager::EXTENSION_MANAGER
          .lock()
          .unwrap()
          .delete_extension_internal(id);
        "extensions-changed"
      }
      Self::ExtensionGroup => {
        let _ = crate::extension_manager::EXTENSION_MANAGER
          .lock()
          .unwrap()
          .delete_group_internal(id);
        "extensions-changed"
      }
      Self::Status => return config_entities::apply_remote_delete(ConfigKind::Status, id),
      Self::Template => return config_entities::apply_remote_delete(ConfigKind::Template, id),
    };
    let _ = crate::events::emit(changed, ());
  }
}

impl From<ConfigKind> for EntityKind {
  fn from(kind: ConfigKind) -> Self {
    match kind {
      ConfigKind::Status => Self::Status,
      ConfigKind::Template => Self::Template,
    }
  }
}

impl SyncEngine {
  /// Reconciles one entity: the newer copy wins.
  pub async fn sync_entity(
    &self,
    app_handle: &tauri::AppHandle,
    kind: EntityKind,
    id: &str,
  ) -> SyncResult<()> {
    if self.team_seat && !kind.may(Right::See, id) {
      return Ok(());
    }
    let key = format!("{}/{id}.json", kind.folder());
    let engine = self
      .held_to_rules(&key, |right| kind.may(right, id))
      .await?;
    match engine.reconcile_entity(app_handle, kind, id).await {
      Err(SyncError::ConflictError(_)) => {
        engine
          .after_conflict()
          .reconcile_entity(app_handle, kind, id)
          .await
      }
      done => done,
    }
  }

  async fn reconcile_entity(
    &self,
    app_handle: &tauri::AppHandle,
    kind: EntityKind,
    id: &str,
  ) -> SyncResult<()> {
    let app = Some(app_handle);
    match kind {
      EntityKind::Proxy => self.sync_proxy(id, app).await,
      EntityKind::Group => self.sync_group(id, app).await,
      EntityKind::Vpn => self.sync_vpn(id, app).await,
      EntityKind::Extension => self.sync_extension(id, app).await,
      EntityKind::ExtensionGroup => self.sync_extension_group(id, app).await,
      EntityKind::Status => config_entities::sync_one(self, ConfigKind::Status, id).await,
      EntityKind::Template => config_entities::sync_one(self, ConfigKind::Template, id).await,
    }
  }

  /// Deletes an entity from storage and leaves its tombstone.
  pub async fn delete_entity(&self, kind: EntityKind, id: &str) -> SyncResult<()> {
    let folder = kind.folder();
    let refused = self.team_seat && !kind.may(Right::Delete, id);
    if refused || self.skips_remote_write(&format!("key={folder}/{id}.json")) {
      return Ok(());
    }
    self
      .client
      .delete(
        &format!("{folder}/{id}.json"),
        Some(&format!("tombstones/{folder}/{id}.json")),
      )
      .await?;
    if kind == EntityKind::Extension {
      self
        .client
        .delete_prefix(&format!("extensions/{id}/file/"), None)
        .await?;
    }
    log::info!("Deleted from cloud {}={id}", kind.name());
    Ok(())
  }

  /// `delete_entity` for a delete made at `deleted_at`: a copy another device
  /// changed after that wins, as a newer edit does everywhere else. Whether
  /// it was deleted.
  pub async fn delete_entity_unless_newer(
    &self,
    kind: EntityKind,
    id: &str,
    deleted_at: u64,
  ) -> SyncResult<bool> {
    let key = format!("{}/{id}.json", kind.folder());
    let stat = self.client.stat(&key).await?;
    if stat.exists && self.remote_updated_at(&stat, &key).await > deleted_at {
      log::info!(
        "Cloud delete dropped, cloud copy is newer {}={id}",
        kind.name()
      );
      return Ok(false);
    }
    self.delete_entity(kind, id).await.map(|()| true)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_key_names_its_entity_and_nothing_deeper() {
    for kind in EntityKind::ALL {
      let key = format!("{}/a-1.json", kind.folder());
      assert_eq!(EntityKind::of_key(&key), Some((kind, "a-1")));
    }
    for other in [
      "extensions/a/file/x.json",
      "profiles/a/manifest.json",
      "proxies/a",
      "proxies/../x.json",
      "proxies/.json",
    ] {
      assert_eq!(EntityKind::of_key(other), None, "{other}");
    }
  }
}
