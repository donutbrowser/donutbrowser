//! Page translation on this device.
//!
//! A small extension that Donut loads into a profile's browser translates the
//! page the person looks at. The engine and the models are files in that
//! extension's folder and run inside the profile's own browser, so page text
//! never leaves it. The extension asks for one thing from outside: models that
//! are not on the disk yet. The profile's worker answers that (`channel`) and
//! downloads them on Donut's own connection, never through the profile's
//! route.

pub mod catalog;
pub mod channel;
pub mod extension;
pub mod models;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// Used until the app has said which language its interface is in.
const DEFAULT_LANGUAGE: &str = "en";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
  pub enabled: bool,
  /// The language pages are translated to. `None` follows the app's language.
  pub target: Option<String>,
  /// The interface language of the app, and the extension's texts in it.
  pub ui: String,
  pub strings: BTreeMap<String, String>,
  /// The name the extension asks the worker under. A web page or another
  /// program that does not know it gets the answer of any unknown host.
  pub channel: String,
}

impl Settings {
  pub fn load() -> Self {
    std::fs::read(settings_path())
      .ok()
      .and_then(|bytes| serde_json::from_slice(&bytes).ok())
      .unwrap_or_default()
  }

  fn save(&self) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir())
      .and_then(|()| write_file(&settings_path(), &bytes))
      .map_err(|e| format!("Translation settings not saved: {e}"))
  }

  pub fn target_language(&self) -> String {
    let language = match (&self.target, self.ui.as_str()) {
      (Some(target), _) => target.as_str(),
      (None, "") => DEFAULT_LANGUAGE,
      (None, ui) => ui,
    };
    // The app names Chinese by language, the models by script.
    if language == "zh" {
      "zh-Hans".to_string()
    } else {
      language.to_string()
    }
  }
}

static SETTINGS_WRITE: Mutex<()> = Mutex::new(());

/// Change the stored settings, and the copy the extension reads.
fn change(edit: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
  let _guard = SETTINGS_WRITE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let old = Settings::load();
  let mut settings = old.clone();
  edit(&mut settings);
  if settings.channel.is_empty() {
    settings.channel = channel::new_name();
  }
  if settings != old {
    settings.save()?;
  }
  if settings.enabled {
    extension::write(&settings).map_err(|e| format!("Translation files not written: {e}"))?;
  }
  Ok(settings)
}

fn dir() -> PathBuf {
  crate::app_dirs::data_dir().join("translation")
}

fn settings_path() -> PathBuf {
  dir().join("settings.json")
}

/// Replace a file in one step: a running browser can read it at any time.
fn write_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
  let temporary = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
  std::fs::write(&temporary, bytes)
    .and_then(|()| std::fs::rename(&temporary, path))
    .inspect_err(|_| {
      let _ = std::fs::remove_file(&temporary);
    })
}

/// The extension folder for a launch, or `None` when translation is off. A
/// failure costs the launch translation, never the launch.
pub fn launch_extension(profile_id: &uuid::Uuid) -> Option<String> {
  if !Settings::load().enabled {
    return None;
  }
  let path = extension::dir();
  if !crate::extension_manager::path_is_load_extension_safe(&path) {
    log::warn!("Translation skipped: data folder path has a comma profile={profile_id}");
    return None;
  }
  match change(|_| {}) {
    Ok(_) => Some(path.to_string_lossy().into_owned()),
    Err(e) => {
      log::warn!("Translation skipped profile={profile_id} err=\"{e}\"");
      None
    }
  }
}

#[derive(Debug, Serialize)]
pub struct TranslationState {
  enabled: bool,
  target: Option<String>,
  /// Languages with models on this device.
  languages: Vec<models::InstalledLanguage>,
  /// Languages pages can be translated to. Empty until the list is known.
  available: Vec<String>,
  downloads: Vec<models::Download>,
}

fn state_of(settings: &Settings) -> TranslationState {
  TranslationState {
    enabled: settings.enabled,
    target: settings.target.clone(),
    languages: models::installed_languages(),
    available: catalog::cached()
      .map(|catalog| catalog.languages())
      .unwrap_or_default(),
    downloads: models::downloads(),
  }
}

fn internal(error: String) -> String {
  log::error!("{error}");
  crate::backend_error_with_detail("INTERNAL_ERROR", error)
}

#[tauri::command]
pub async fn get_translation_state() -> Result<TranslationState, String> {
  let settings = Settings::load();
  if settings.enabled && catalog::cached().is_none() {
    // The page shows what it has. The list comes with the next poll.
    catalog::refresh_in_background();
  }
  Ok(state_of(&settings))
}

#[tauri::command]
pub async fn set_translation_settings(
  enabled: bool,
  target: Option<String>,
) -> Result<TranslationState, String> {
  let target = target.filter(|code| catalog::is_language_code(code));
  let settings = change(|settings| {
    settings.enabled = enabled;
    settings.target = target;
  })
  .map_err(internal)?;
  if enabled {
    catalog::refresh_in_background();
  }
  Ok(state_of(&settings))
}

/// The extension has no translations of its own: the app gives it its texts.
#[tauri::command]
pub async fn set_translation_texts(
  language: String,
  strings: BTreeMap<String, String>,
) -> Result<(), String> {
  change(|settings| {
    settings.ui = language;
    settings.strings = strings;
  })
  .map(|_| ())
  .map_err(internal)
}

#[tauri::command]
pub async fn download_translation_language(language: String) -> Result<TranslationState, String> {
  let settings = Settings::load();
  if settings.enabled && catalog::is_language_code(&language) {
    models::start(&language, &settings.target_language());
  }
  Ok(state_of(&settings))
}

#[tauri::command]
pub async fn remove_translation_language(language: String) -> Result<TranslationState, String> {
  models::remove_language(&language)
    .map_err(|e| internal(format!("Translation language not removed: {e}")))?;
  Ok(state_of(&Settings::load()))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_target_follows_the_app_until_a_person_picks_one() {
    let mut settings = Settings::default();
    assert_eq!(settings.target_language(), "en");
    settings.ui = "zh".into();
    assert_eq!(settings.target_language(), "zh-Hans");
    settings.target = Some("ru".into());
    assert_eq!(settings.target_language(), "ru");
  }

  #[test]
  fn a_launch_gets_the_extension_only_while_translation_is_on() {
    let root = tempfile::tempdir().unwrap();
    let _dir = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
    let profile = uuid::Uuid::new_v4();
    assert_eq!(launch_extension(&profile), None);
    assert!(
      !dir().exists(),
      "an unused feature leaves nothing on the disk"
    );

    let first = change(|settings| settings.enabled = true).unwrap();
    let path = PathBuf::from(launch_extension(&profile).unwrap());
    assert!(path.join("manifest.json").exists());

    // The name survives, so a browser that is open keeps its channel.
    let second = change(|settings| settings.target = Some("de".into())).unwrap();
    assert_eq!(first.channel, second.channel);
    change(|settings| settings.enabled = false).unwrap();
    assert_eq!(launch_extension(&profile), None);
  }
}
