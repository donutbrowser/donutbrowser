//! Profiles that are on disk but cannot be listed: their metadata.json is
//! damaged, or this user may not read it. They are named to the person, so a
//! profile that is still there never looks deleted. Nothing here repairs one:
//! a guess at a lost proxy or fingerprint could launch it with the real IP.

use serde::Serialize;
use std::io::ErrorKind;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnreadableReason {
  /// The file is there and does not hold a profile.
  Damaged,
  /// The file or its folder belongs to another user, often root.
  Denied,
  /// The disk refused the read.
  Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnreadableProfile {
  /// Its folder in the profiles folder.
  pub folder: String,
  /// Its name, when the file still tells it.
  pub name: Option<String>,
  pub reason: UnreadableReason,
}

/// Why the profile in `dir` does not read. `None` when the folder has no
/// metadata.json, which is a profile still being created or downloaded.
pub fn diagnose(dir: &Path) -> Option<UnreadableProfile> {
  let folder = dir.file_name()?.to_string_lossy().into_owned();
  uuid::Uuid::parse_str(&folder).ok()?;
  let (name, reason) = match std::fs::read(dir.join("metadata.json")) {
    Ok(content) => (stored_name(&content), UnreadableReason::Damaged),
    Err(e) => match e.kind() {
      ErrorKind::NotFound | ErrorKind::NotADirectory => return None,
      ErrorKind::PermissionDenied => (None, UnreadableReason::Denied),
      _ => (None, UnreadableReason::Failed),
    },
  };
  Some(UnreadableProfile {
    folder,
    name,
    reason,
  })
}

fn stored_name(content: &[u8]) -> Option<String> {
  serde_json::from_slice::<serde_json::Value>(content)
    .ok()?
    .get("name")?
    .as_str()
    .map(str::trim)
    .filter(|name| !name.is_empty())
    .map(str::to_string)
}

#[tauri::command]
pub async fn list_unreadable_profiles() -> Result<Vec<UnreadableProfile>, String> {
  tauri::async_runtime::spawn_blocking(|| super::ProfileManager::instance().unreadable_profiles())
    .await
    .map_err(|e| format!("Failed to check profiles: {e}"))
}

#[tauri::command]
pub async fn open_profiles_directory() -> Result<(), String> {
  crate::reveal_dir::reveal_dir(&crate::app_dirs::profiles_dir(), "profiles")
}

#[cfg(test)]
mod tests {
  use super::*;

  const ID: &str = "7b0f7c9e-3f55-4c1b-9d7e-0f2f1f0c5a11";

  fn with_metadata(content: Option<&str>) -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join(ID);
    std::fs::create_dir_all(dir.join("profile")).unwrap();
    if let Some(content) = content {
      std::fs::write(dir.join("metadata.json"), content).unwrap();
    }
    (temp, dir)
  }

  #[test]
  fn a_damaged_profile_is_named_when_its_file_still_tells() {
    let (_temp, dir) = with_metadata(Some(r#"{"name":"Work","browser":7}"#));
    assert_eq!(
      diagnose(&dir),
      Some(UnreadableProfile {
        folder: ID.to_string(),
        name: Some("Work".to_string()),
        reason: UnreadableReason::Damaged,
      })
    );
    for lost in ["", "{\"name\": \"Wo", "[]"] {
      let (_temp, dir) = with_metadata(Some(lost));
      let found = diagnose(&dir).unwrap();
      assert_eq!(
        (found.name, found.reason),
        (None, UnreadableReason::Damaged)
      );
    }
  }

  #[test]
  fn a_profile_still_being_made_and_other_folders_are_not_reported() {
    let (temp, dir) = with_metadata(None);
    assert_eq!(diagnose(&dir), None);
    let other = temp.path().join("notes");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("metadata.json"), "{}").unwrap();
    assert_eq!(diagnose(&other), None);
    let file = temp.path().join("8b0f7c9e-3f55-4c1b-9d7e-0f2f1f0c5a11");
    std::fs::write(&file, "").unwrap();
    assert_eq!(diagnose(&file), None);
  }

  #[cfg(unix)]
  #[test]
  fn a_profile_of_another_user_is_reported_as_denied() {
    use std::os::unix::fs::PermissionsExt;
    // Root reads everything, so there is nothing to deny.
    if unsafe { libc::geteuid() } == 0 {
      return;
    }
    let (_temp, dir) = with_metadata(Some("{}"));
    let set = |path: &Path, mode| {
      std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set(&dir.join("metadata.json"), 0o000);
    assert_eq!(diagnose(&dir).unwrap().reason, UnreadableReason::Denied);
    set(&dir, 0o000);
    let closed = diagnose(&dir).map(|found| found.reason);
    set(&dir, 0o700);
    assert_eq!(closed, Some(UnreadableReason::Denied));
  }
}
