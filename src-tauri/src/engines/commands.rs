//! The engine manager's Tauri commands: which engines there are, what is
//! installed of each, and installing, checking, verifying and removing
//! Chromium builds. Wayfern is listed read-only; its downloads, updates and
//! terms stay with the app's own Wayfern flow.

use super::install::{self, InstallRecord, InstallSource, SignatureCheck, SignatureStatus};
use super::snapshots::{self, SnapshotClient};
use crate::browser::{Browser, BrowserType, ChromiumBrowser};
use serde::Serialize;
use std::path::PathBuf;

const CHROMIUM_SOURCE: &str =
  "https://storage.googleapis.com/chromium-browser-snapshots/index.html";
const WAYFERN_SOURCE: &str = "https://wayfern.com/tos";

#[derive(Debug, Clone, Serialize)]
pub struct EngineVersion {
  pub version: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub source: Option<InstallSource>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub browser_version: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub revision: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub signature: Option<SignatureStatus>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub installed_at: Option<u64>,
  /// Profiles that use it, the trashed ones included.
  pub profiles: usize,
  pub running: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineSummary {
  pub id: String,
  pub name: String,
  pub open_source: bool,
  /// `bsd-3-clause` or `proprietary`; the frontend names it.
  pub license: String,
  pub source_url: String,
  /// The app installs, updates and removes its builds itself.
  pub managed_by_app: bool,
  pub requires_terms: bool,
  /// Profiles get a generated device identity from the engine.
  pub fingerprint_engine: bool,
  pub platform_supported: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub platform: Option<String>,
  pub can_add_local: bool,
  pub versions: Vec<EngineVersion>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineUpdateCheck {
  pub engine: String,
  pub latest: String,
  pub archive_size: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub newest_installed: Option<String>,
  pub update_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpstreamStatus {
  /// The bucket still holds the same object the install was verified against.
  Match,
  /// The bucket's object differs from the one installed.
  Changed,
  /// The bucket no longer has it.
  Missing,
  /// The bucket could not be asked.
  Unreachable,
  /// A local install has no upstream.
  NotApplicable,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineVerifyReport {
  pub engine: String,
  pub version: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub source: Option<InstallSource>,
  pub executable_present: bool,
  pub files_match: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub recorded_sha256: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub current_sha256: Option<String>,
  pub upstream: UpstreamStatus,
  pub signature: SignatureCheck,
  pub ok: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineVersionDetails {
  pub engine: String,
  pub version: String,
  pub install_dir: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub executable: Option<String>,
  /// What the executable says about itself now.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reported_version: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub record: Option<InstallRecord>,
  pub profiles: usize,
  pub running: usize,
}

fn engine_of(engine: &str) -> Result<BrowserType, String> {
  BrowserType::from_str(engine).map_err(|_| {
    serde_json::json!({ "code": "ENGINE_UNKNOWN", "params": { "engine": engine } }).to_string()
  })
}

fn unsupported(engine: &BrowserType) -> String {
  serde_json::json!({
    "code": "ENGINE_ACTION_UNSUPPORTED",
    "params": { "engine": engine.display_name() }
  })
  .to_string()
}

/// The engine, when it is Chromium: the actions here are Chromium's only.
fn require_chromium(engine: &str) -> Result<(), String> {
  match engine_of(engine)? {
    BrowserType::Chromium => Ok(()),
    other => Err(unsupported(&other)),
  }
}

fn checked_version(version: &str) -> Result<(), String> {
  if install::is_valid_version(version) {
    Ok(())
  } else {
    Err(
      serde_json::json!({ "code": "ENGINE_VERSION_INVALID", "params": { "version": version } })
        .to_string(),
    )
  }
}

fn not_installed(engine: &BrowserType, version: &str) -> String {
  serde_json::json!({
    "code": "ENGINE_VERSION_NOT_INSTALLED",
    "params": { "engine": engine.display_name(), "version": version }
  })
  .to_string()
}

fn chromium_dir(version: &str) -> PathBuf {
  crate::app_dirs::binaries_dir()
    .join("chromium")
    .join(version)
}

/// How many profiles use each version of `engine`, and how many of those run.
fn usage(engine: &str) -> std::collections::HashMap<String, (usize, usize)> {
  let profiles = crate::profile::ProfileManager::instance()
    .list_profiles()
    .unwrap_or_default();
  let registry = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance();
  let mut counts = std::collections::HashMap::<String, (usize, usize)>::new();
  for (browser, version) in registry.get_active_browser_versions(&profiles) {
    if browser == engine {
      counts.entry(version).or_default().0 += 1;
    }
  }
  for profile in profiles
    .iter()
    .filter(|p| p.browser == engine && p.process_id.is_some())
  {
    counts.entry(profile.version.clone()).or_default().1 += 1;
  }
  counts
}

/// Every Chromium version on disk, newest snapshot first, local ones last.
fn installed_chromium() -> Vec<(String, Option<InstallRecord>)> {
  let binaries = crate::app_dirs::binaries_dir();
  let browser = ChromiumBrowser::new();
  let mut versions: Vec<(String, Option<InstallRecord>)> =
    std::fs::read_dir(binaries.join("chromium"))
      .map(|entries| {
        entries
          .flatten()
          .filter_map(|entry| {
            let version = entry.file_name().to_string_lossy().to_string();
            (install::is_valid_version(&version)
              && browser.is_version_downloaded(&version, &binaries))
            .then(|| {
              let record = install::read_record(&entry.path());
              (version, record)
            })
          })
          .collect()
      })
      .unwrap_or_default();
  versions.sort_by(|(a, _), (b, _)| {
    let key = |v: &str| snapshots::parse_revision(v).filter(|_| snapshots::is_revision_version(v));
    key(b).cmp(&key(a)).then_with(|| a.cmp(b))
  });
  versions
}

fn version_entry(
  version: String,
  record: Option<&InstallRecord>,
  counts: &std::collections::HashMap<String, (usize, usize)>,
) -> EngineVersion {
  let (profiles, running) = counts.get(&version).copied().unwrap_or_default();
  EngineVersion {
    source: record.map(|r| r.source),
    browser_version: record.and_then(|r| r.browser_version.clone()),
    revision: record.and_then(|r| r.snapshot.as_ref().map(|s| s.revision)),
    signature: record.map(|r| r.signature.status),
    installed_at: record.map(|r| r.installed_at),
    version,
    profiles,
    running,
  }
}

fn list_engines() -> Vec<EngineSummary> {
  let manager = crate::browser_version_manager::BrowserVersionManager::instance();
  let registry = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance();
  BrowserType::ALL
    .iter()
    .map(|engine| {
      let counts = usage(engine.as_str());
      let platform_supported = manager
        .is_browser_supported(engine.as_str())
        .unwrap_or(false);
      match engine {
        BrowserType::Wayfern => {
          let mut versions = registry.get_downloaded_versions("wayfern");
          crate::api_client::sort_versions(&mut versions);
          EngineSummary {
            id: engine.as_str().to_string(),
            name: engine.display_name().to_string(),
            open_source: false,
            license: "proprietary".to_string(),
            source_url: WAYFERN_SOURCE.to_string(),
            managed_by_app: true,
            requires_terms: true,
            fingerprint_engine: true,
            platform_supported,
            platform: None,
            can_add_local: false,
            versions: versions
              .into_iter()
              .map(|version| version_entry(version, None, &counts))
              .collect(),
          }
        }
        BrowserType::Chromium => EngineSummary {
          id: engine.as_str().to_string(),
          name: engine.display_name().to_string(),
          open_source: true,
          license: "bsd-3-clause".to_string(),
          source_url: CHROMIUM_SOURCE.to_string(),
          managed_by_app: false,
          requires_terms: false,
          fingerprint_engine: false,
          platform_supported,
          platform: snapshots::host_platform().map(|p| p.folder.to_string()),
          can_add_local: true,
          versions: installed_chromium()
            .into_iter()
            .map(|(version, record)| version_entry(version, record.as_ref(), &counts))
            .collect(),
        },
      }
    })
    .collect()
}

/// Every engine, with what is installed of it on this machine.
#[tauri::command]
pub async fn list_browser_engines() -> Result<Vec<EngineSummary>, String> {
  crate::profile::manager::run_blocking(list_engines)
    .await
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))
}

/// Install a Chromium snapshot: the given revision, or the newest one. The
/// download goes through the app's downloader, so its progress shows in the
/// download toasts.
#[tauri::command]
pub async fn install_engine_version(
  app_handle: tauri::AppHandle,
  engine: String,
  version: Option<String>,
) -> Result<String, String> {
  require_chromium(&engine)?;
  let version = match version {
    Some(version) if snapshots::is_revision_version(&version) => version,
    Some(version) => {
      return Err(
        serde_json::json!({ "code": "ENGINE_VERSION_INVALID", "params": { "version": version } })
          .to_string(),
      )
    }
    None => super::latest_snapshot().await?.revision.to_string(),
  };
  crate::downloader::download_browser(app_handle, "chromium".to_string(), version).await
}

/// Remove an installed Chromium. A version a profile uses, the trashed ones
/// included, stays. A local Chromium loses only its registration: the
/// browser itself is the user's and is never touched.
#[tauri::command]
pub async fn remove_engine_version(engine: String, version: String) -> Result<(), String> {
  require_chromium(&engine)?;
  checked_version(&version)?;
  let dir = chromium_dir(&version);
  if !dir.is_dir() {
    return Err(not_installed(&BrowserType::Chromium, &version));
  }
  let lookup = version.clone();
  let (in_use, _) = crate::profile::manager::run_blocking(move || {
    usage("chromium").get(&lookup).copied().unwrap_or_default()
  })
  .await
  .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  if in_use > 0 {
    return Err(
      serde_json::json!({
        "code": "ENGINE_VERSION_IN_USE",
        "params": { "version": version, "profiles": in_use.to_string() }
      })
      .to_string(),
    );
  }
  if crate::downloader::is_downloading("chromium", &version) {
    return Err(
      serde_json::json!({
        "code": "ENGINE_VERSION_IN_USE",
        "params": { "version": version, "profiles": "0" }
      })
      .to_string(),
    );
  }
  let removed = dir.clone();
  crate::profile::manager::run_blocking(move || std::fs::remove_dir_all(&removed))
    .await
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  let registry = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance();
  registry.remove_browser("chromium", &version);
  if let Err(e) = registry.save() {
    log::warn!("Registry update failed browser=chromium version={version} err=\"{e}\"");
  }
  log::info!("Chromium removed version={version}");
  Ok(())
}

/// The newest snapshot for this machine against the newest one installed.
#[tauri::command]
pub async fn check_engine_updates(engine: String) -> Result<EngineUpdateCheck, String> {
  require_chromium(&engine)?;
  let latest = super::latest_snapshot().await?;
  let newest_installed = crate::profile::manager::run_blocking(|| {
    installed_chromium()
      .into_iter()
      .map(|(version, _)| version)
      .find(|version| snapshots::is_revision_version(version))
  })
  .await
  .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  let update_available = newest_installed
    .as_deref()
    .and_then(snapshots::parse_revision)
    .is_none_or(|installed| installed < latest.revision);
  Ok(EngineUpdateCheck {
    engine,
    latest: latest.revision.to_string(),
    archive_size: latest.size,
    newest_installed,
    update_available,
  })
}

fn upstream_matches(
  record: &install::SnapshotProvenance,
  object: &snapshots::SnapshotObject,
) -> bool {
  record.object == object.name
    && record.generation == object.generation
    && record.archive_size == object.size
    && record.archive_md5 == object.md5_base64
    && record.archive_crc32c == object.crc32c_base64
}

/// Check an installed Chromium against what was recorded when it was
/// installed: every unpacked file (a snapshot) or the executable (a local
/// one), the bucket's object (a snapshot), and the code signature.
#[tauri::command]
pub async fn verify_engine_version(
  engine: String,
  version: String,
) -> Result<EngineVerifyReport, String> {
  require_chromium(&engine)?;
  checked_version(&version)?;
  let dir = chromium_dir(&version);
  if !dir.is_dir() {
    return Err(not_installed(&BrowserType::Chromium, &version));
  }
  let local_dir = dir.clone();
  let (record, executable, current_sha256, signature) =
    crate::profile::manager::run_blocking(move || {
      let record = install::read_record(&local_dir);
      let executable = install::chromium_executable_in(&local_dir).ok();
      let current = match record.as_ref().map(|r| r.source) {
        Some(InstallSource::Local) => executable
          .as_deref()
          .and_then(|exe| snapshots::digest_file(exe).ok())
          .map(|d| d.sha256_hex),
        _ => install::tree_digest(&local_dir).ok(),
      };
      let signature = executable
        .as_deref()
        .map(install::check_signature)
        .unwrap_or(SignatureCheck {
          status: SignatureStatus::NotChecked,
          authority: None,
          team_id: None,
          detail: Some("no executable".to_string()),
        });
      (record, executable, current, signature)
    })
    .await
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;

  let upstream = match record.as_ref().and_then(|r| r.snapshot.as_ref()) {
    None => UpstreamStatus::NotApplicable,
    Some(provenance) => match snapshots::platform_by_folder(&provenance.platform) {
      None => UpstreamStatus::Unreachable,
      Some(platform) => match SnapshotClient::new()
        .object(&platform, provenance.revision)
        .await
      {
        Ok(Some(object)) if upstream_matches(provenance, &object) => UpstreamStatus::Match,
        Ok(Some(_)) => UpstreamStatus::Changed,
        Ok(None) => UpstreamStatus::Missing,
        Err(e) => {
          log::debug!("Chromium upstream check failed version={version} err=\"{e}\"");
          UpstreamStatus::Unreachable
        }
      },
    },
  };
  let recorded_sha256 = record.as_ref().map(|r| r.files_sha256.clone());
  let files_match = recorded_sha256.is_some() && recorded_sha256 == current_sha256;
  let executable_present = executable.is_some();
  let ok = executable_present && files_match && upstream != UpstreamStatus::Changed;
  log::info!(
    "Chromium verified version={version} ok={ok} files_match={files_match} upstream={upstream:?} signature={:?}",
    signature.status
  );
  Ok(EngineVerifyReport {
    engine,
    source: record.as_ref().map(|r| r.source),
    version,
    executable_present,
    files_match,
    recorded_sha256,
    current_sha256,
    upstream,
    signature,
    ok,
  })
}

/// Where an installed version lives, its install record, and what its
/// executable reports now.
#[tauri::command]
pub async fn get_engine_version_info(
  engine: String,
  version: String,
) -> Result<EngineVersionDetails, String> {
  let browser_type = engine_of(&engine)?;
  let binaries = crate::app_dirs::binaries_dir();
  let browser = crate::browser::create_browser(browser_type.clone());
  if browser_type == BrowserType::Chromium {
    checked_version(&version)?;
  } else if version.contains(['/', '\\']) || version.contains("..") {
    return Err(not_installed(&browser_type, &version));
  }
  if !browser.is_version_downloaded(&version, &binaries) {
    return Err(not_installed(&browser_type, &version));
  }
  let install_dir = binaries.join(browser_type.as_str()).join(&version);
  let engine_id = browser_type.as_str().to_string();
  let lookup = version.clone();
  let is_chromium = browser_type == BrowserType::Chromium;
  let dir = install_dir.clone();
  let (executable, reported_version, record, (profiles, running)) =
    crate::profile::manager::run_blocking(move || {
      let browser = crate::browser::create_browser(if is_chromium {
        BrowserType::Chromium
      } else {
        BrowserType::Wayfern
      });
      let executable = browser.get_executable_path(&dir).ok();
      // Only an open-source build is asked for its version: running a
      // vendor's binary is left to the vendor's own flow.
      let reported = if is_chromium {
        executable
          .as_deref()
          .and_then(install::detect_browser_version)
          .map(|(product, version)| format!("{product} {version}"))
      } else {
        None
      };
      let record = if is_chromium {
        install::read_record(&dir)
      } else {
        None
      };
      let counts = usage(&engine_id).get(&lookup).copied().unwrap_or_default();
      (
        executable.map(|e| e.to_string_lossy().to_string()),
        reported,
        record,
        counts,
      )
    })
    .await
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  Ok(EngineVersionDetails {
    engine,
    version,
    install_dir: install_dir.to_string_lossy().to_string(),
    executable,
    reported_version,
    record,
    profiles,
    running,
  })
}

/// Register a Chromium already on this machine (an installed Chromium or
/// ungoogled-chromium) so profiles can run on it without a download.
#[tauri::command]
pub async fn add_local_chromium(path: String) -> Result<EngineVersion, String> {
  let path = PathBuf::from(path.trim());
  let binaries = crate::app_dirs::binaries_dir();
  let record =
    crate::profile::manager::run_blocking(move || install::register_local(&binaries, &path))
      .await
      .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
      .map_err(|refusal| match refusal {
        install::LocalRefusal::Invalid(detail) => {
          crate::backend_error_with_detail("CHROMIUM_LOCAL_INVALID", detail)
        }
        install::LocalRefusal::NotChromium(product) => serde_json::json!({
          "code": "CHROMIUM_LOCAL_NOT_CHROMIUM",
          "params": { "product": product }
        })
        .to_string(),
      })?;
  let registry = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance();
  registry.add_browser(crate::downloaded_browsers_registry::DownloadedBrowserInfo {
    browser: "chromium".to_string(),
    version: record.version.clone(),
    file_path: chromium_dir(&record.version),
  });
  if let Err(e) = registry.save() {
    log::warn!(
      "Registry update failed browser=chromium version={} err=\"{e}\"",
      record.version
    );
  }
  log::info!(
    "Local Chromium registered version={} browser_version={} signature={:?}",
    record.version,
    record.browser_version.as_deref().unwrap_or("-"),
    record.signature.status
  );
  let counts = usage("chromium");
  Ok(version_entry(
    record.version.clone(),
    Some(&record),
    &counts,
  ))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn engine_actions_are_refused_for_wayfern_and_unknown_engines() {
    let code = |error: String| {
      serde_json::from_str::<serde_json::Value>(&error).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_string()
    };
    assert!(require_chromium("chromium").is_ok());
    assert_eq!(
      code(require_chromium("wayfern").unwrap_err()),
      "ENGINE_ACTION_UNSUPPORTED"
    );
    assert_eq!(
      code(require_chromium("firefox").unwrap_err()),
      "ENGINE_UNKNOWN"
    );
    assert!(checked_version("1778897").is_ok());
    assert_eq!(
      code(checked_version("../x").unwrap_err()),
      "ENGINE_VERSION_INVALID"
    );
  }

  #[test]
  fn the_upstream_check_compares_every_recorded_field() {
    let object = snapshots::SnapshotObject {
      name: "Mac_Arm/1/chrome-mac.zip".to_string(),
      revision: 1,
      size: 10,
      md5_base64: "md5".to_string(),
      crc32c_base64: "crc".to_string(),
      generation: "7".to_string(),
      media_link: "https://storage.googleapis.com/x".to_string(),
    };
    let record = install::SnapshotProvenance {
      platform: "Mac_Arm".to_string(),
      revision: 1,
      object: object.name.clone(),
      generation: "7".to_string(),
      url: object.media_link.clone(),
      archive_size: 10,
      archive_md5: "md5".to_string(),
      archive_crc32c: "crc".to_string(),
      archive_sha256: "00".to_string(),
    };
    assert!(upstream_matches(&record, &object));
    let mut regenerated = object.clone();
    regenerated.generation = "8".to_string();
    assert!(!upstream_matches(&record, &regenerated));
    let mut rehashed = object;
    rehashed.md5_base64 = "other".to_string();
    assert!(!upstream_matches(&record, &rehashed));
  }
}
