//! Downloads saved without asking, for a browser running on this computer: a
//! DevTools session on the browser tells it where to save, and stays open as
//! long as the browser runs, since the setting ends with the session.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::json;

static HELD: Mutex<Option<HashMap<String, (PathBuf, tokio::task::AbortHandle)>>> = Mutex::new(None);

fn with_held<T>(
  f: impl FnOnce(&mut HashMap<String, (PathBuf, tokio::task::AbortHandle)>) -> T,
) -> T {
  let mut guard = HELD
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  f(guard.get_or_insert_with(HashMap::new))
}

/// Where Donut saves a profile's downloads when no folder was chosen.
pub fn default_folder(profile_id: &str) -> PathBuf {
  crate::app_dirs::data_dir()
    .join("downloads")
    .join(profile_id)
}

/// The folder `profile`'s downloads are saved in without asking, if any.
pub fn folder_of(profile: &crate::profile::BrowserProfile) -> Option<PathBuf> {
  profile.save_downloads.as_ref().map(|choice| {
    choice
      .folder
      .as_deref()
      .map(str::trim)
      .filter(|folder| !folder.is_empty())
      .map(PathBuf::from)
      .unwrap_or_else(|| default_folder(&profile.id.to_string()))
  })
}

/// Whether downloads of `profile_id`'s running browser save without asking now.
pub fn active_folder(profile_id: &str) -> Option<PathBuf> {
  with_held(|held| held.get(profile_id).map(|(folder, _)| folder.clone()))
}

/// Makes `profile`'s running browser save downloads in `folder` without
/// asking, until it stops.
pub async fn enable(profile: &crate::profile::BrowserProfile, folder: PathBuf) -> bool {
  let profile_id = profile.id.to_string();
  if active_folder(&profile_id).as_ref() == Some(&folder) {
    return true;
  }
  if std::fs::create_dir_all(&folder).is_err() {
    log::warn!("Download folder not created profile={profile_id}");
    return false;
  }
  let Some(mut connection) = crate::cdp_target::connect_local_browser(profile).await else {
    return false;
  };
  let set = connection
    .call(
      1,
      "Browser.setDownloadBehavior",
      json!({
        "behavior": "allow",
        "downloadPath": folder.to_string_lossy(),
        "eventsEnabled": false,
      }),
    )
    .await;
  if let Err(e) = set {
    log::warn!("Downloads without asking not set profile={profile_id} err=\"{e}\"");
    connection.close().await;
    return false;
  }
  let held_profile = profile_id.clone();
  let task = tokio::spawn(async move {
    while let Some(Ok(_)) = connection.next_text().await {}
    with_held(|held| {
      held.remove(&held_profile);
    });
  });
  if let Some((_, previous)) =
    with_held(|held| held.insert(profile_id.clone(), (folder, task.abort_handle())))
  {
    previous.abort();
  }
  log::info!("Downloads save without asking profile={profile_id}");
  true
}

/// Downloads of a profile save without asking, in `folder` (Donut's own when
/// it is empty), or ask again.
#[tauri::command]
pub async fn set_profile_save_downloads(
  profile_id: String,
  save: bool,
  folder: Option<String>,
) -> Result<crate::profile::BrowserProfile, String> {
  if let Some(folder) = folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
    if !std::path::Path::new(folder).is_absolute() {
      return Err(crate::backend_error("DOWNLOAD_FOLDER_INVALID"));
    }
  }
  crate::profile::ProfileManager::instance()
    .update_profile_save_downloads(&profile_id, save, Some(folder))
    .map_err(|e| crate::wrap_backend_error(e, "Failed to update profile"))
}

/// Back to asking where to save, for `profile_id`'s running browser.
pub fn disable(profile_id: &str) {
  if let Some((_, task)) = with_held(|held| held.remove(profile_id)) {
    task.abort();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_profile_without_a_folder_uses_donuts_own() {
    let mut profile = crate::profile::BrowserProfile {
      id: uuid::Uuid::new_v4(),
      ..Default::default()
    };
    assert_eq!(folder_of(&profile), None);
    profile.save_downloads = Some(crate::profile::types::SaveDownloads { folder: None });
    assert_eq!(
      folder_of(&profile),
      Some(default_folder(&profile.id.to_string()))
    );
    profile.save_downloads = Some(crate::profile::types::SaveDownloads {
      folder: Some("/tmp/agent".to_string()),
    });
    assert_eq!(folder_of(&profile), Some(PathBuf::from("/tmp/agent")));
  }
}
