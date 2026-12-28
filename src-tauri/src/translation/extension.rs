//! The extension folder. Every profile loads the same one and only reads it.

use super::Settings;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const MANIFEST: &str = "manifest.json";

macro_rules! files {
  ($($name:literal),* $(,)?) => {
    [$(($name, include_bytes!(concat!("../../translate-extension/", $name)) as &[u8])),*]
  };
}

const FILES: [(&str, &[u8]); 11] = files![
  "background.js",
  "bergamot-translator.js",
  "engine-worker.js",
  "engine.html",
  "engine.js",
  "icon-128.png",
  "icon-32.png",
  "page.js",
  "popup.css",
  "popup.html",
  "popup.js",
];

pub fn dir() -> PathBuf {
  super::dir().join("extension")
}

/// The browser keeps an extension's background script until the version
/// changes, so the version comes from the content.
fn version() -> String {
  let mut hash = Sha256::new();
  for (name, bytes) in FILES {
    hash.update(name.as_bytes());
    hash.update(bytes);
  }
  let hash = hash.finalize();
  let part = |i: usize| u16::from_be_bytes([hash[i], hash[i + 1]]);
  format!("1.{}.{}.{}", part(0), part(2), part(4))
}

fn manifest() -> std::io::Result<Vec<u8>> {
  let mut manifest: serde_json::Value =
    serde_json::from_slice(include_bytes!("../../translate-extension/manifest.json"))?;
  manifest["version"] = version().into();
  Ok(serde_json::to_vec_pretty(&manifest)?)
}

/// Write the files that are not current.
pub fn write(settings: &Settings) -> std::io::Result<()> {
  let dir = dir();
  std::fs::create_dir_all(&dir)?;
  let config = serde_json::to_vec(&serde_json::json!({
    "target": settings.target_language(),
    "ui": settings.ui,
    "channel": settings.channel,
    "strings": settings.strings,
  }))?;
  let manifest = manifest()?;
  // The manifest is last: its version names files that are there.
  let files = FILES
    .into_iter()
    .chain([("config.json", &config[..]), (MANIFEST, &manifest[..])]);
  for (name, bytes) in files {
    let path = dir.join(name);
    if std::fs::read(&path).ok().as_deref() != Some(bytes) {
      super::write_file(&path, bytes)?;
    }
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn no_web_page_can_reach_the_extension() {
    let manifest: serde_json::Value = serde_json::from_slice(&manifest().unwrap()).unwrap();
    // Each of these keys would show the extension to a page.
    for key in [
      "web_accessible_resources",
      "externally_connectable",
      "content_scripts",
    ] {
      assert!(manifest.get(key).is_none(), "{key}");
    }
    assert_ne!(manifest["version"], "1.0.0.0");
  }

  #[test]
  fn every_shipped_file_is_in_the_folder() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("translate-extension");
    let mut names: Vec<_> = std::fs::read_dir(source)
      .unwrap()
      .map(|entry| entry.unwrap().file_name().into_string().unwrap())
      .filter(|name| name != MANIFEST && !name.starts_with('.'))
      .collect();
    names.sort();
    assert_eq!(names, FILES.map(|(name, _)| name));
  }

  #[test]
  fn only_the_files_that_changed_are_written() {
    let root = tempfile::tempdir().unwrap();
    let _dir = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
    let mut settings = Settings {
      ui: "de".into(),
      ..Settings::default()
    };
    write(&settings).unwrap();
    let modified = |name: &str| dir().join(name).metadata().unwrap().modified().unwrap();
    let (page, config) = (modified("page.js"), modified("config.json"));
    std::thread::sleep(std::time::Duration::from_millis(20));
    settings.target = Some("fr".into());
    write(&settings).unwrap();
    assert_eq!(modified("page.js"), page);
    assert_ne!(modified("config.json"), config);
    let left: Vec<_> = std::fs::read_dir(dir())
      .unwrap()
      .filter(|entry| {
        let name = entry.as_ref().unwrap().file_name();
        name.to_string_lossy().contains("tmp")
      })
      .collect();
    assert!(left.is_empty());
  }
}
