//! Downloads saved without asking, for a browser running on this computer: a
//! DevTools session on the browser tells it where to save, and stays open as
//! long as the browser runs, since the setting ends with the session.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::json;

/// Donut's own downloads folder, with a folder for each profile.
const FOLDER: &str = "downloads";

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
  crate::app_dirs::data_dir().join(FOLDER).join(profile_id)
}

/// Erases Donut's own folder of a profile that was deleted for good. A folder
/// that the person chose stays.
pub fn delete_default_folder(profile_id: &str) {
  // The id becomes a path, so nothing else than an id gets there.
  if uuid::Uuid::parse_str(profile_id).is_ok() {
    erase(&default_folder(profile_id), profile_id);
  }
}

fn erase(folder: &Path, profile_id: &str) {
  match crate::fs_secure::secure_remove_dir_all(folder, true) {
    Ok(0) => {}
    Ok(files) => log::info!("Downloads erased profile={profile_id} files={files}"),
    Err(e) => log::warn!("Downloads not erased profile={profile_id} err=\"{e}\""),
  }
}

/// Erases Donut's own folders of profiles that are neither in `profiles` nor in
/// `trash`. Both hold a folder for each profile, also for one that cannot be read.
pub fn sweep_deleted(profiles: &Path, trash: &Path) {
  // Without the list of profiles, each folder would look left over.
  if !profiles.is_dir() {
    return;
  }
  let Ok(folders) = std::fs::read_dir(crate::app_dirs::data_dir().join(FOLDER)) else {
    return;
  };
  for folder in folders.flatten() {
    let name = folder.file_name().to_string_lossy().into_owned();
    if uuid::Uuid::parse_str(&name).is_ok()
      && !profiles.join(&name).exists()
      && !trash.join(&name).exists()
    {
      erase(&folder.path(), &name);
    }
  }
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

  #[test]
  fn downloads_go_with_a_deleted_profile_and_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let (profiles, trash) = (dir.path().join("profiles"), dir.path().join("trash"));
    let id = || uuid::Uuid::new_v4().to_string();
    let (live, trashed, gone, deleted) = (id(), id(), id(), id());
    for name in [
      live.as_str(),
      trashed.as_str(),
      gone.as_str(),
      deleted.as_str(),
      "mine",
    ] {
      std::fs::create_dir_all(default_folder(name)).unwrap();
      std::fs::write(default_folder(name).join("a.txt"), b"a").unwrap();
    }
    std::fs::create_dir_all(trash.join(&trashed)).unwrap();

    sweep_deleted(&profiles, &trash);
    assert!(
      default_folder(&live).exists(),
      "no list of profiles, no sweep"
    );

    std::fs::create_dir_all(profiles.join(&live)).unwrap();
    std::fs::create_dir_all(profiles.join(&deleted)).unwrap();
    sweep_deleted(&profiles, &trash);
    assert!(!default_folder(&gone).exists());
    delete_default_folder(&deleted);
    assert!(!default_folder(&deleted).exists());
    delete_default_folder("../profiles");
    for kept in [
      profiles.join(&live),
      default_folder(&live),
      default_folder(&trashed),
      default_folder("mine"),
    ] {
      assert!(kept.exists(), "{}", kept.display());
    }
  }
}
