use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::geoip_downloader::GeoIPDownloader;
use crate::profile::{BrowserProfile, ProfileManager};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DownloadedBrowserInfo {
  pub browser: String,
  pub version: String,
  pub file_path: PathBuf,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct RegistryData {
  pub browsers: HashMap<String, HashMap<String, DownloadedBrowserInfo>>, // browser -> version -> info
}

pub struct DownloadedBrowsersRegistry {
  data: Mutex<RegistryData>,
  profile_manager: &'static ProfileManager,
  auto_updater: &'static crate::auto_updater::AutoUpdater,
  geoip_downloader: &'static GeoIPDownloader,
}

/// Filename suffixes that identify a *downloaded artifact* — the container we
/// fetched from the network — rather than a file belonging to the extracted
/// install. Cleanup preserves these so a manually placed archive survives.
///
/// `.exe` and `.AppImage` are deliberately absent even though both can be
/// downloaded. On Windows the extracted Wayfern payload is flat at the version
/// root (`extraction::ensure_correct_directory_structure` returns early rather
/// than nesting it), so preserving `.exe` kept `chrome.exe` while deleting every
/// sibling `.dll`, the `.manifest`, `.pak` and `locales/` — a gutted install
/// that then failed to launch with os error 14001. On Linux the `.AppImage`
/// *is* the extracted payload. Cleanup must never leave behind something that
/// still reads as an installed browser; the archive is deleted right after a
/// successful download anyway, so nothing of value is lost.
const DOWNLOAD_ARTIFACT_SUFFIXES: [&str; 7] =
  ["zip", "dmg", "tar.xz", "tar.gz", "tar.bz2", "pkg", "msi"];

fn is_download_artifact(file_name: &str) -> bool {
  let lowered = file_name.to_lowercase();
  DOWNLOAD_ARTIFACT_SUFFIXES
    .iter()
    .any(|suffix| lowered.ends_with(suffix))
}

/// Said once per browser type: every maintenance pass meets the same entries.
fn note_unsupported_browser(browser: &str) {
  static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
  let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
  if seen.iter().any(|known| known == browser) {
    return;
  }
  seen.push(browser.to_string());
  log::warn!(
    "Unsupported browser type, entries ignored browser={}",
    crate::log_redaction::Plain(browser)
  );
}

impl DownloadedBrowsersRegistry {
  fn new() -> Self {
    Self {
      data: Mutex::new(RegistryData::default()),
      profile_manager: ProfileManager::instance(),
      auto_updater: crate::auto_updater::AutoUpdater::instance(),
      geoip_downloader: GeoIPDownloader::instance(),
    }
  }

  pub fn instance() -> &'static DownloadedBrowsersRegistry {
    &DOWNLOADED_BROWSERS_REGISTRY
  }

  pub fn load(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let registry_path = Self::get_registry_path()?;

    if !registry_path.exists() {
      return Ok(());
    }

    let content = fs::read_to_string(&registry_path)?;
    let registry_data: RegistryData = serde_json::from_str(&content)?;

    let mut data = self.data.lock().unwrap();
    *data = registry_data;
    Ok(())
  }

  pub fn save(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let registry_path = Self::get_registry_path()?;

    // Ensure parent directory exists
    if let Some(parent) = registry_path.parent() {
      fs::create_dir_all(parent)?;
    }

    let data = self.data.lock().unwrap();
    let content = serde_json::to_string_pretty(&*data)?;
    fs::write(&registry_path, content)?;
    Ok(())
  }

  fn get_registry_path() -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    Ok(crate::app_dirs::data_subdir().join("downloaded_browsers.json"))
  }

  pub fn add_browser(&self, info: DownloadedBrowserInfo) {
    let mut data = self.data.lock().unwrap();
    data
      .browsers
      .entry(info.browser.clone())
      .or_default()
      .insert(info.version.clone(), info);
  }

  pub fn remove_browser(&self, browser: &str, version: &str) -> Option<DownloadedBrowserInfo> {
    let mut data = self.data.lock().unwrap();
    data.browsers.get_mut(browser)?.remove(version)
  }

  /// Check if browser is registered in the registry (without disk validation)
  /// This method only checks the in-memory registry and does not validate file existence
  pub fn is_browser_registered(&self, browser: &str, version: &str) -> bool {
    let data = self.data.lock().unwrap();
    data
      .browsers
      .get(browser)
      .and_then(|versions| versions.get(version))
      .is_some()
  }

  /// Check if browser is downloaded and files exist on disk
  /// This method validates both registry entry and actual file existence
  pub fn is_browser_downloaded(&self, browser: &str, version: &str) -> bool {
    use crate::browser::{create_browser, BrowserType};

    // First check if browser is registered
    if !self.is_browser_registered(browser, version) {
      return false;
    }

    // Always check if files actually exist on disk
    let browser_type = match BrowserType::from_str(browser) {
      Ok(bt) => bt,
      Err(_) => {
        note_unsupported_browser(browser);
        return false;
      }
    };
    let browser_instance = create_browser(browser_type.clone());

    let binaries_dir = crate::app_dirs::binaries_dir();

    let files_exist = browser_instance.is_version_downloaded(version, &binaries_dir);

    // If files don't exist but registry thinks they do, clean up the registry
    if !files_exist {
      log::info!("Removed stale registry entry browser={browser} version={version}");
      self.remove_browser(browser, version);
      let _ = self.save(); // Don't fail if save fails, just log
    }

    files_exist
  }

  pub fn get_downloaded_versions(&self, browser: &str) -> Vec<String> {
    let data = self.data.lock().unwrap();
    data
      .browsers
      .get(browser)
      .map(|versions| versions.keys().cloned().collect())
      .unwrap_or_default()
  }

  pub fn mark_download_started(&self, browser: &str, version: &str, file_path: PathBuf) {
    // Only mark download started, don't add to registry yet
    // The browser will be added to registry only after verification succeeds
    log::debug!(
      "Download started browser={browser} version={version} path={}",
      file_path.display()
    );
  }

  pub fn mark_download_completed(
    &self,
    browser: &str,
    version: &str,
    file_path: PathBuf,
  ) -> Result<(), String> {
    // Only mark as completed after verification succeeds
    let info = DownloadedBrowserInfo {
      browser: browser.to_string(),
      version: version.to_string(),
      file_path,
    };
    self.add_browser(info);
    log::debug!("Registered browser={browser} version={version}");
    Ok(())
  }

  pub fn cleanup_failed_download(
    &self,
    browser: &str,
    version: &str,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Never delete files out from under a live download or extraction. Both the
    // detached task that runs the moment a download completes and the periodic
    // maintenance task land here, and a freshly downloaded version is referenced
    // by no persisted profile while profile creation is still in flight.
    if crate::downloader::is_downloading(browser, version) {
      log::debug!("Cleanup skipped, download in progress browser={browser} version={version}");
      return Ok(());
    }

    if let Some(info) = self.remove_browser(browser, version) {
      // Clean up extracted binaries but preserve downloaded archives
      if info.file_path.exists() {
        if info.file_path.is_dir() {
          for entry in fs::read_dir(&info.file_path)? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
              fs::remove_dir_all(&path)?;
              continue;
            }

            // For files, preserve only genuine downloaded archives/installers
            let keep = path
              .file_name()
              .and_then(|n| n.to_str())
              .map(is_download_artifact)
              .unwrap_or(false);

            if !keep {
              fs::remove_file(&path)?;
            }
          }
        } else {
          // It's a file. If it's not an archive, remove it; otherwise preserve it.
          let file_name = info
            .file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
          if !is_download_artifact(file_name) {
            fs::remove_file(&info.file_path)?;
          }
        }
      }
    }
    Ok(())
  }

  /// Find and remove unused browser binaries that are not referenced by any active profiles
  /// Removes every downloaded browser nothing needs. `active_profiles`,
  /// `running_profiles` and `pending_updates` are (browser, version) pairs:
  /// the versions profiles use, the versions running browsers run, and the
  /// versions running profiles move to when they close. The newest version
  /// of each browser always stays: new profiles and updates use it.
  fn cleanup_unused_binaries_internal(
    &self,
    active_profiles: &[(String, String)],
    running_profiles: &[(String, String)],
    pending_updates: &[(String, String)],
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    let active_set: std::collections::HashSet<(String, String)> =
      active_profiles.iter().cloned().collect();
    let running_set: std::collections::HashSet<(String, String)> =
      running_profiles.iter().cloned().collect();
    let pending_set: std::collections::HashSet<(String, String)> =
      pending_updates.iter().cloned().collect();
    let mut cleaned_up = Vec::new();

    // Collect all downloaded browsers that are not in active profiles
    let mut to_remove = Vec::new();
    {
      let data = self.data.lock().unwrap();
      for (browser, versions) in &data.browsers {
        // A pinned engine's installs (Chromium) are removed only by the user.
        if !crate::browser::engine_auto_updates(browser) {
          continue;
        }
        for version in versions.keys() {
          let browser_version = (browser.clone(), version.clone());

          // Don't remove if it's used by any active profile
          if active_set.contains(&browser_version) {
            log::debug!("Keeping browser={browser} version={version} reason=in_use");
            continue;
          }

          // Don't remove if it's currently running (even if not in active profiles)
          if running_set.contains(&browser_version) {
            log::debug!("Keeping browser={browser} version={version} reason=running");
            continue;
          }

          if pending_set.contains(&browser_version) {
            log::debug!("Keeping browser={browser} version={version} reason=pending_update");
            continue;
          }

          // Mark for removal
          to_remove.push(browser_version);
          log::debug!("Unused browser={browser} version={version}");
        }
      }
    }

    {
      let data = self.data.lock().unwrap();
      to_remove.retain(|(browser, version)| {
        let newest = data.browsers.get(browser.as_str()).and_then(|versions| {
          versions
            .keys()
            .max_by(|a, b| crate::api_client::compare_versions(a, b))
        });
        if newest == Some(version) {
          log::debug!("Keeping browser={browser} version={version} reason=latest");
          return false;
        }
        true
      });
    }

    // Remove unused binaries and their version folders
    for (browser, version) in to_remove {
      if let Err(e) = self.cleanup_failed_download(&browser, &version) {
        log::warn!("Unused browser removal failed browser={browser} version={version} err=\"{e}\"");
      } else {
        // After removing the binary, also remove the empty version folder
        if let Err(e) = self.remove_empty_version_folder(&browser, &version) {
          log::warn!(
            "Empty version folder removal failed browser={browser} version={version} err=\"{e}\""
          );
        }
        cleaned_up.push(format!("{browser} {version}"));
      }
    }

    if !cleaned_up.is_empty() {
      log::info!(
        "Removed unused browsers count={} versions=\"{}\"",
        cleaned_up.len(),
        cleaned_up.join(", ")
      );
    }

    Ok(cleaned_up)
  }

  /// Get all browsers and versions referenced by active profiles
  /// Every (browser, version) something still needs.
  ///
  /// A TRASHED profile counts. Its browser directory is exactly what a restore
  /// puts back into use, and removing the binary underneath it would turn an
  /// undo into a gigabyte download, quietly, days after the delete.
  pub fn get_active_browser_versions(
    &self,
    profiles: &[crate::profile::BrowserProfile],
  ) -> Vec<(String, String)> {
    let mut versions: Vec<(String, String)> = profiles
      .iter()
      .map(|profile| (profile.browser.clone(), profile.version.clone()))
      .collect();
    versions.extend(
      crate::profile::trash::list_entries(&crate::profile::trash::trash_dir())
        .into_iter()
        .map(|(profile, _)| (profile.browser, profile.version)),
    );
    versions
  }

  /// Verify that all registered browsers actually exist on disk and clean up stale entries
  pub fn verify_and_cleanup_stale_entries(
    &self,
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    use crate::browser::{create_browser, BrowserType};
    let mut cleaned_up = Vec::new();
    let binaries_dir = self.profile_manager.get_binaries_dir();

    let browsers_to_check: Vec<(String, String)> = {
      let data = self.data.lock().unwrap();
      data
        .browsers
        .iter()
        .flat_map(|(browser, versions)| {
          versions
            .keys()
            .map(|version| (browser.clone(), version.clone()))
        })
        .collect()
    };

    for (browser_str, version) in browsers_to_check {
      if let Ok(browser_type) = BrowserType::from_str(&browser_str) {
        let browser = create_browser(browser_type);
        if !browser.is_version_downloaded(&version, &binaries_dir) {
          // Files don't exist, remove from registry
          if let Some(_removed) = self.remove_browser(&browser_str, &version) {
            cleaned_up.push(format!("{browser_str} {version}"));
            log::info!("Removed stale registry entry browser={browser_str} version={version}");
          }
        }
      }
    }

    if !cleaned_up.is_empty() {
      self.save()?;
    }

    Ok(cleaned_up)
  }

  /// Get all browsers and versions that are currently running
  pub fn get_running_browser_versions(
    &self,
    profiles: &[crate::profile::BrowserProfile],
  ) -> Vec<(String, String)> {
    profiles
      .iter()
      .filter(|profile| profile.process_id.is_some())
      .map(|profile| (profile.browser.clone(), profile.version.clone()))
      .collect()
  }

  /// Scan the binaries directory and sync with registry
  /// This ensures the registry reflects what's actually on disk
  pub fn sync_with_binaries_directory(
    &self,
    binaries_dir: &std::path::Path,
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    let mut changes = Vec::new();

    if !binaries_dir.exists() {
      return Ok(changes);
    }

    // Scan for actual browser directories
    for browser_entry in fs::read_dir(binaries_dir)? {
      let browser_entry = browser_entry?;
      let browser_path = browser_entry.path();

      if !browser_path.is_dir() {
        continue;
      }

      let browser_name = browser_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");

      if browser_name.is_empty() || browser_name.starts_with('.') {
        continue;
      }

      // Scan for version directories within this browser
      for version_entry in fs::read_dir(&browser_path)? {
        let version_entry = version_entry?;
        let version_path = version_entry.path();

        if !version_path.is_dir() {
          continue;
        }

        let version_name = version_path
          .file_name()
          .and_then(|n| n.to_str())
          .unwrap_or("");

        if version_name.is_empty() || version_name.starts_with('.') {
          continue;
        }

        // Only add to registry if this looks like a valid installed browser, not just an archive
        if !self.is_browser_downloaded(browser_name, version_name) {
          if let Ok(browser_type) = crate::browser::BrowserType::from_str(browser_name) {
            let browser = crate::browser::create_browser(browser_type);
            if browser.is_version_downloaded(version_name, binaries_dir) {
              let info = DownloadedBrowserInfo {
                browser: browser_name.to_string(),
                version: version_name.to_string(),
                file_path: version_path.clone(),
              };
              self.add_browser(info);
              changes.push(format!("Added {browser_name} {version_name} to registry"));
            }
          }
        }
      }
    }

    if !changes.is_empty() {
      self.save()?;
    }

    Ok(changes)
  }

  /// Comprehensive cleanup that removes unused binaries and syncs registry
  fn comprehensive_cleanup(
    &self,
    binaries_dir: &std::path::Path,
    active_profiles: &[(String, String)],
    running_profiles: &[(String, String)],
    pending_updates: &[(String, String)],
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    let mut cleanup_results = Vec::new();

    // First, sync registry with actual binaries on disk
    let sync_results = self.sync_with_binaries_directory(binaries_dir)?;
    cleanup_results.extend(sync_results);

    // Then perform the regular cleanup
    let regular_cleanup =
      self.cleanup_unused_binaries_internal(active_profiles, running_profiles, pending_updates)?;
    cleanup_results.extend(regular_cleanup);

    // Verify and cleanup stale entries
    let stale_cleanup = self.verify_and_cleanup_stale_entries()?;
    cleanup_results.extend(stale_cleanup);

    // Clean up any remaining empty folders
    let empty_folder_cleanup = self.cleanup_empty_folders(binaries_dir)?;
    cleanup_results.extend(empty_folder_cleanup);

    if !cleanup_results.is_empty() {
      self.save()?;
    }

    Ok(cleanup_results)
  }

  /// Remove empty version folder after cleanup
  fn remove_empty_version_folder(
    &self,
    browser: &str,
    version: &str,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Never remove a directory if a download is in progress for this browser/version
    if crate::downloader::is_downloading(browser, version) {
      return Ok(());
    }

    let binaries_dir = crate::app_dirs::binaries_dir();

    let version_dir = binaries_dir.join(browser).join(version);

    // Only remove if the directory exists and is empty
    if version_dir.exists() && version_dir.is_dir() {
      if let Ok(mut entries) = fs::read_dir(&version_dir) {
        if entries.next().is_none() {
          // Directory is empty, remove it
          fs::remove_dir(&version_dir)?;
          log::debug!("Removed empty version folder browser={browser} version={version}");

          // Also check if the browser folder is now empty and remove it too
          let browser_dir = binaries_dir.join(browser);
          if browser_dir.exists() && browser_dir.is_dir() {
            if let Ok(mut browser_entries) = fs::read_dir(&browser_dir) {
              if browser_entries.next().is_none() {
                fs::remove_dir(&browser_dir)?;
                log::debug!("Removed empty browser folder browser={browser}");
              }
            }
          }
        }
      }
    }

    Ok(())
  }

  /// Clean up existing empty version and browser folders
  pub fn cleanup_empty_folders(
    &self,
    binaries_dir: &std::path::Path,
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    let mut cleaned_up = Vec::new();

    if !binaries_dir.exists() {
      return Ok(cleaned_up);
    }

    // Scan for browser directories
    for browser_entry in fs::read_dir(binaries_dir)? {
      let browser_entry = browser_entry?;
      let browser_path = browser_entry.path();

      if !browser_path.is_dir() {
        continue;
      }

      let browser_name = browser_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");

      if browser_name.is_empty() || browser_name.starts_with('.') {
        continue;
      }

      let mut empty_version_dirs = Vec::new();
      let mut has_non_empty_versions = false;

      // Scan for version directories within this browser
      for version_entry in fs::read_dir(&browser_path)? {
        let version_entry = version_entry?;
        let version_path = version_entry.path();

        if !version_path.is_dir() {
          has_non_empty_versions = true; // Non-directory files count as non-empty
          continue;
        }

        let version_name = version_path
          .file_name()
          .and_then(|n| n.to_str())
          .unwrap_or("");

        if version_name.is_empty() || version_name.starts_with('.') {
          continue;
        }

        // Skip if a download is in progress for this browser/version
        if crate::downloader::is_downloading(browser_name, version_name) {
          has_non_empty_versions = true;
          continue;
        }

        // Check if version directory is empty
        match fs::read_dir(&version_path) {
          Ok(mut entries) => {
            if entries.next().is_none() {
              // Directory is empty
              empty_version_dirs.push((version_path.clone(), version_name.to_string()));
            } else {
              has_non_empty_versions = true;
            }
          }
          Err(_) => {
            has_non_empty_versions = true; // Assume non-empty if we can't read
          }
        }
      }

      // Remove empty version directories
      for (version_path, version_name) in empty_version_dirs {
        if let Err(e) = fs::remove_dir(&version_path) {
          log::warn!(
            "Empty version folder removal failed browser={browser_name} version={version_name} err=\"{e}\""
          );
        } else {
          cleaned_up.push(format!(
            "Removed empty version folder: {browser_name}/{version_name}"
          ));
        }
      }

      // If browser directory is now empty, remove it too
      if !has_non_empty_versions {
        if let Ok(mut entries) = fs::read_dir(&browser_path) {
          if entries.next().is_none() {
            if let Err(e) = fs::remove_dir(&browser_path) {
              log::warn!("Empty browser folder removal failed browser={browser_name} err=\"{e}\"");
            } else {
              cleaned_up.push(format!("Removed empty browser folder: {browser_name}"));
            }
          }
        }
      }
    }

    Ok(cleaned_up)
  }

  /// Update every stale profile of one browser to `latest_version`, then drop
  /// the version binaries that leaves unused.
  ///
  /// The update and cleanup passes deliberately sit outside the classification
  /// loop. Running them inside it replayed every already-processed profile on
  /// each iteration, so N profiles cost N(N+1)/2 metadata rewrites and just as
  /// many `profile-updated` events. Taking both actions as callbacks also keeps
  /// the pass exercisable without a `tauri::AppHandle`.
  fn consolidate_profiles_for_browser(
    browser_name: &str,
    browser_profiles: &[&BrowserProfile],
    latest_version: &str,
    update_profile: &mut dyn FnMut(&BrowserProfile) -> Result<(), String>,
    remove_version: &mut dyn FnMut(&str) -> Result<(), String>,
  ) -> Vec<String> {
    let mut consolidated = Vec::new();
    let mut profiles_to_update = Vec::new();
    let mut older_versions_to_remove = std::collections::HashSet::<String>::new();

    for profile in browser_profiles {
      if profile.version != latest_version {
        // Only update if profile is not currently running
        if profile.process_id.is_none() {
          profiles_to_update.push(*profile);
          older_versions_to_remove.insert(profile.version.clone());
        } else {
          log::debug!(
            "Version update deferred, browser running profile={} version={}",
            profile.id,
            profile.version
          );
        }
      }
    }

    // Update profiles to latest version
    for profile in &profiles_to_update {
      match update_profile(profile) {
        Ok(()) => {
          consolidated.push(format!(
            "profile {} {} -> {}",
            profile.id, profile.version, latest_version
          ));
        }
        Err(e) => {
          log::warn!(
            "Profile browser update failed profile={} to={latest_version} err=\"{e}\"",
            profile.id
          );
        }
      }
    }

    // Remove older version binaries that are no longer needed
    for old_version in &older_versions_to_remove {
      match remove_version(old_version.as_str()) {
        Ok(()) => {
          consolidated.push(format!("Removed old version: {browser_name} {old_version}"));
        }
        Err(e) => {
          log::warn!(
            "Old browser removal failed browser={browser_name} version={old_version} err=\"{e}\""
          );
        }
      }
    }

    consolidated
  }

  /// Consolidate browser versions - keep only the latest version per browser
  pub fn consolidate_browser_versions(
    &self,
    app_handle: &tauri::AppHandle,
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    let profiles = self
      .profile_manager
      .list_profiles()
      .map_err(|e| format!("Failed to list profiles: {e}"))?;

    let binaries_dir = self.profile_manager.get_binaries_dir();
    let mut consolidated = Vec::new();

    // Group profiles by browser
    let mut browser_profiles: std::collections::HashMap<String, Vec<&BrowserProfile>> =
      std::collections::HashMap::new();
    for profile in &profiles {
      browser_profiles
        .entry(profile.browser.clone())
        .or_default()
        .push(profile);
    }

    for (browser_name, browser_profiles) in browser_profiles.iter() {
      // A pinned engine's profiles (Chromium) stay on the install they name.
      if !crate::browser::engine_auto_updates(browser_name) {
        continue;
      }
      // Find the latest version among all profiles for this browser that actually exists on disk
      let mut available_versions: Vec<String> = Vec::new();

      for profile in browser_profiles {
        // Only consider versions that actually exist on disk
        let browser_type = match crate::browser::BrowserType::from_str(browser_name) {
          Ok(bt) => bt,
          Err(_) => continue,
        };
        let browser = crate::browser::create_browser(browser_type.clone());

        if browser.is_version_downloaded(&profile.version, &binaries_dir) {
          available_versions.push(profile.version.clone());
        } else {
          log::debug!(
            "Profile browser not on disk profile={} browser={browser_name} version={}",
            profile.id,
            profile.version
          );
        }
      }

      if available_versions.is_empty() {
        continue;
      }

      // Sort available versions to find the latest
      available_versions.sort_by(|a, b| {
        // Sort versions using semantic versioning logic
        crate::api_client::compare_versions(b, a)
      });

      let latest_version = &available_versions[0];

      let mut consolidated_for_browser = Self::consolidate_profiles_for_browser(
        browser_name,
        browser_profiles,
        latest_version,
        &mut |profile: &BrowserProfile| -> Result<(), String> {
          self
            .profile_manager
            .update_profile_version(app_handle, &profile.id.to_string(), latest_version)
            .map(|_| ())
            .map_err(|e| e.to_string())
        },
        &mut |old_version: &str| -> Result<(), String> {
          self
            .cleanup_failed_download(browser_name, old_version)
            .map_err(|e| e.to_string())
        },
      );
      consolidated.append(&mut consolidated_for_browser);
    }

    // Save registry after consolidation
    self
      .save()
      .map_err(|e| format!("Failed to save registry after consolidation: {e}"))?;

    if !consolidated.is_empty() {
      log::info!(
        "Browser versions consolidated count={} actions=\"{}\"",
        consolidated.len(),
        consolidated.join("; ")
      );
    }
    Ok(consolidated)
  }

  /// Check if browser binaries exist for all profiles and return missing binaries
  pub async fn check_missing_binaries(
    &self,
  ) -> Result<Vec<(String, String, String)>, Box<dyn std::error::Error + Send + Sync>> {
    use crate::browser::{create_browser, BrowserType};
    // Get all profiles
    let profiles = self
      .profile_manager
      .list_profiles()
      .map_err(|e| format!("Failed to list profiles: {e}"))?;
    let mut missing_binaries = Vec::new();

    for profile in profiles {
      let browser_type = match BrowserType::from_str(&profile.browser) {
        Ok(bt) => bt,
        Err(_) => {
          note_unsupported_browser(&profile.browser);
          continue;
        }
      };

      let browser = create_browser(browser_type.clone());

      let binaries_dir = crate::app_dirs::binaries_dir();

      // Check if the version is downloaded
      if !browser.is_version_downloaded(&profile.version, &binaries_dir) {
        missing_binaries.push((profile.name, profile.browser, profile.version));
      }
    }

    Ok(missing_binaries)
  }

  /// Automatically download missing binaries for all profiles
  pub async fn ensure_all_binaries_exist(
    &self,
    app_handle: &tauri::AppHandle,
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    // First, clean up any stale registry entries
    let _ = self.verify_and_cleanup_stale_entries();

    // Consolidate browser versions - keep only latest version per browser
    let _ = self.consolidate_browser_versions(app_handle);

    let missing_binaries = self.check_missing_binaries().await?;
    let mut downloaded = Vec::new();

    for (profile_name, browser, version) in missing_binaries {
      // A failed download logs itself.
      if crate::downloader::download_browser(app_handle.clone(), browser.clone(), version.clone())
        .await
        .is_ok()
      {
        downloaded.push(format!(
          "{browser} {version} (for profile '{profile_name}')"
        ));

        // After successful download, update profiles that use this browser to the new version
        match self
          .update_profiles_to_version(app_handle, &browser, &version)
          .await
        {
          Ok(updated_profiles) => {
            if !updated_profiles.is_empty() {
              log::info!(
                "Profiles moved to downloaded browser count={} browser={browser} version={version}",
                updated_profiles.len()
              );
            }
          }
          Err(e) => {
            log::error!(
              "Moving profiles to downloaded browser failed browser={browser} version={version} err=\"{e}\""
            );
          }
        }
      }
    }

    // Check if GeoIP database is missing for Wayfern profiles
    if self.geoip_downloader.check_missing_geoip_database()? {
      match self
        .geoip_downloader
        .download_geoip_database(app_handle)
        .await
      {
        Ok(_) => {
          downloaded.push("GeoIP database".to_string());
        }
        Err(e) => {
          log::error!(
            "GeoIP database download failed err=\"{}\"",
            crate::log_redaction::text(&e.to_string())
          );
          // Don't fail the entire operation if GeoIP download fails
        }
      }
    }

    Ok(downloaded)
  }

  /// Update all profiles using a specific browser to a new version
  async fn update_profiles_to_version(
    &self,
    app_handle: &tauri::AppHandle,
    browser: &str,
    version: &str,
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    if !crate::browser::engine_auto_updates(browser) {
      return Ok(Vec::new());
    }
    let profiles = self
      .profile_manager
      .list_profiles()
      .map_err(|e| format!("Failed to list profiles: {e}"))?;

    let mut updated_profiles = Vec::new();

    for profile in profiles {
      if profile.browser == browser && profile.version != version {
        // Check if profile is currently running
        if profile.process_id.is_some() {
          log::debug!(
            "Version update deferred, browser running profile={} version={}",
            profile.id,
            profile.version
          );
          continue;
        }

        // Update the profile version
        match self.profile_manager.update_profile_version(
          app_handle,
          &profile.id.to_string(),
          version,
        ) {
          Ok(_) => {
            updated_profiles.push(format!(
              "profile {} {} -> {}",
              profile.id, profile.version, version
            ));

            // Save registry after each profile update to ensure consistency
            if let Err(e) = self.save() {
              log::warn!("Registry save failed err=\"{e}\"");
            }
          }
          Err(e) => {
            log::warn!(
              "Profile browser update failed profile={} to={version} err=\"{e}\"",
              profile.id
            );
          }
        }
      }
    }

    Ok(updated_profiles)
  }

  /// Cleanup unused binaries based on active and running profiles
  pub fn cleanup_unused_binaries(
    &self,
  ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    // Load current profiles using injected ProfileManager
    let profiles = self
      .profile_manager
      .list_profiles()
      .map_err(|e| format!("Failed to list profiles: {e}"))?;

    // Get active browser versions (all profiles)
    let active_versions = self.get_active_browser_versions(&profiles);

    // Get running browser versions (only running profiles)
    let running_versions = self.get_running_browser_versions(&profiles);

    let pending_updates = match self.auto_updater.pending_update_targets(&running_versions) {
      Ok(targets) => targets,
      Err(e) => {
        log::warn!("Pending update lookup failed, cleanup ignores pending updates err=\"{e}\"");
        Vec::new()
      }
    };

    // Get binaries directory from profile manager
    let binaries_dir = self.profile_manager.get_binaries_dir();

    // Use comprehensive cleanup that syncs registry with disk and removes unused binaries
    let cleaned_up = self.comprehensive_cleanup(
      &binaries_dir,
      &active_versions,
      &running_versions,
      &pending_updates,
    )?;

    // Registry is already saved by comprehensive_cleanup
    Ok(cleaned_up)
  }
}

// Global singleton instance
static DOWNLOADED_BROWSERS_REGISTRY: std::sync::LazyLock<DownloadedBrowsersRegistry> =
  std::sync::LazyLock::new(|| {
    let registry = DownloadedBrowsersRegistry::new();
    if let Err(e) = registry.load() {
      log::warn!("Browser registry load failed err=\"{e}\"");
    }
    registry
  });

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_trashed_profile_still_counts_as_a_reason_to_keep_its_browser() {
    let root = tempfile::tempdir().unwrap();
    let _guard = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
    let registry = DownloadedBrowsersRegistry::new();
    assert!(registry.get_active_browser_versions(&[]).is_empty());

    // What `trash_profile` leaves behind: one directory per profile holding
    // the profile it archived.
    let profile = crate::profile::BrowserProfile {
      id: uuid::Uuid::new_v4(),
      browser: "wayfern".to_string(),
      version: "152.0.7977.64".to_string(),
      ..Default::default()
    };
    let entry = crate::profile::trash::trash_dir().join(profile.id.to_string());
    std::fs::create_dir_all(&entry).unwrap();
    std::fs::write(
      entry.join("profile.json"),
      serde_json::to_vec(&profile).unwrap(),
    )
    .unwrap();
    std::fs::write(
      entry.join("manifest.json"),
      serde_json::json!({
        "deleted_at": 1,
        "expires_at": 2,
        "size_bytes": 0,
        "original_name": "Trashed",
      })
      .to_string(),
    )
    .unwrap();

    assert_eq!(
      registry.get_active_browser_versions(&[]),
      vec![("wayfern".to_string(), "152.0.7977.64".to_string())],
      "removing the binary under a trashed profile turns an undo into a download"
    );
  }

  #[test]
  fn test_registry_creation() {
    // Create a mock profile manager for testing
    let registry = DownloadedBrowsersRegistry::new();
    let data = registry.data.lock().unwrap();
    assert!(data.browsers.is_empty());
  }

  #[test]
  fn test_add_and_get_browser() {
    let registry = DownloadedBrowsersRegistry::new();
    let info = DownloadedBrowserInfo {
      browser: "testbrowser".to_string(),
      version: "139.0".to_string(),
      file_path: PathBuf::from("/test/path"),
    };

    registry.add_browser(info.clone());

    assert!(registry.is_browser_registered("testbrowser", "139.0"));
    assert!(!registry.is_browser_registered("testbrowser", "140.0"));
    assert!(!registry.is_browser_registered("chrome", "139.0"));
  }

  #[test]
  fn test_get_downloaded_versions() {
    let registry = DownloadedBrowsersRegistry::new();

    let info1 = DownloadedBrowserInfo {
      browser: "testbrowser".to_string(),
      version: "139.0".to_string(),
      file_path: PathBuf::from("/test/path1"),
    };

    let info2 = DownloadedBrowserInfo {
      browser: "testbrowser".to_string(),
      version: "140.0".to_string(),
      file_path: PathBuf::from("/test/path2"),
    };

    let info3 = DownloadedBrowserInfo {
      browser: "testbrowser".to_string(),
      version: "141.0".to_string(),
      file_path: PathBuf::from("/test/path3"),
    };

    registry.add_browser(info1);
    registry.add_browser(info2);
    registry.add_browser(info3);

    let versions = registry.get_downloaded_versions("testbrowser");
    assert_eq!(versions.len(), 3);
    assert!(versions.contains(&"139.0".to_string()));
    assert!(versions.contains(&"140.0".to_string()));
    assert!(versions.contains(&"141.0".to_string()));
  }

  #[test]
  fn test_mark_download_lifecycle() {
    let registry = DownloadedBrowsersRegistry::new();

    // Mark download started
    registry.mark_download_started("testbrowser", "139.0", PathBuf::from("/test/path"));

    // Should NOT be registered until verification completes
    assert!(
      !registry.is_browser_registered("testbrowser", "139.0"),
      "Browser should NOT be registered after marking as started (only after verification)"
    );

    // Mark as completed (after verification)
    registry
      .mark_download_completed("testbrowser", "139.0", PathBuf::from("/test/path"))
      .expect("Failed to mark download as completed");

    // Should now be registered
    assert!(
      registry.is_browser_registered("testbrowser", "139.0"),
      "Browser should be registered after verification completes"
    );
  }

  #[test]
  fn test_remove_browser() {
    let registry = DownloadedBrowsersRegistry::new();
    let info = DownloadedBrowserInfo {
      browser: "testbrowser".to_string(),
      version: "139.0".to_string(),
      file_path: PathBuf::from("/test/path"),
    };

    registry.add_browser(info);
    assert!(
      registry.is_browser_registered("testbrowser", "139.0"),
      "Browser should be registered after adding"
    );

    let removed = registry.remove_browser("testbrowser", "139.0");
    assert!(
      removed.is_some(),
      "Remove operation should return the removed browser info"
    );
    assert!(
      !registry.is_browser_registered("testbrowser", "139.0"),
      "Browser should not be registered after removal"
    );
  }

  #[test]
  fn test_twilight_download() {
    let registry = DownloadedBrowsersRegistry::new();

    // Mark twilight download started
    registry.mark_download_started("zen", "twilight", PathBuf::from("/test/zen-twilight"));

    // Should NOT be registered until verification completes
    assert!(
      !registry.is_browser_registered("zen", "twilight"),
      "Zen twilight version should NOT be registered until verification completes"
    );

    // Mark as completed (after verification)
    registry
      .mark_download_completed("zen", "twilight", PathBuf::from("/test/zen-twilight"))
      .expect("Failed to mark twilight download as completed");

    // Now it should be registered
    assert!(
      registry.is_browser_registered("zen", "twilight"),
      "Zen twilight version should be registered after verification completes"
    );
  }

  #[test]
  fn a_rebuild_leaves_the_first_build_only_when_no_profile_uses_it() {
    let first = "155.0.8059.79";
    let rebuilt = "155.0.8059.79-2";
    let wayfern = |version: &str| ("wayfern".to_string(), version.to_string());
    let registry_with_both = || {
      let registry = DownloadedBrowsersRegistry::new();
      for version in [first, rebuilt] {
        registry.add_browser(DownloadedBrowserInfo {
          browser: "wayfern".to_string(),
          version: version.to_string(),
          file_path: PathBuf::from(format!("/test/wayfern/{version}")),
        });
      }
      registry
    };
    let first_entry = format!("wayfern {first}");

    // A profile still on the first build keeps it.
    let registry = registry_with_both();
    let cleaned = registry
      .cleanup_unused_binaries_internal(&[wayfern(first), wayfern(rebuilt)], &[], &[])
      .expect("cleanup should succeed");
    assert!(!cleaned.contains(&first_entry), "{cleaned:?}");
    assert!(registry.is_browser_registered("wayfern", first));

    // A running profile on the first build keeps it, also when no profile lists it as active.
    let registry = registry_with_both();
    let cleaned = registry
      .cleanup_unused_binaries_internal(&[wayfern(rebuilt)], &[wayfern(first)], &[])
      .expect("cleanup should succeed");
    assert!(!cleaned.contains(&first_entry), "{cleaned:?}");
    assert!(registry.is_browser_registered("wayfern", first));

    // When every profile is on the rebuild and none runs on the first build, the first build goes
    // and the rebuild stays.
    let registry = registry_with_both();
    let cleaned = registry
      .cleanup_unused_binaries_internal(&[wayfern(rebuilt)], &[], &[])
      .expect("cleanup should succeed");
    assert!(cleaned.contains(&first_entry), "{cleaned:?}");
    assert!(!registry.is_browser_registered("wayfern", first));
    assert!(registry.is_browser_registered("wayfern", rebuilt));
  }

  #[test]
  fn old_builds_go_once_no_profile_runs_or_awaits_them() {
    let wayfern = |version: &str| ("wayfern".to_string(), version.to_string());
    let versions = [
      "156.0.8078.82",
      "156.0.8078.85",
      "156.0.8078.86",
      "158.0.8127.37",
    ];
    let registry_with_all = || {
      let registry = DownloadedBrowsersRegistry::new();
      for version in versions {
        registry.add_browser(DownloadedBrowserInfo {
          browser: "wayfern".to_string(),
          version: version.to_string(),
          file_path: PathBuf::from(format!("/test/wayfern/{version}")),
        });
      }
      registry
    };

    // A running profile on 156.0.8078.86 waits to move to 158: both stay.
    let registry = registry_with_all();
    let cleaned = registry
      .cleanup_unused_binaries_internal(
        &[wayfern("156.0.8078.86")],
        &[wayfern("156.0.8078.86")],
        &[wayfern("158.0.8127.37")],
      )
      .expect("cleanup should succeed");
    assert_eq!(cleaned.len(), 2, "{cleaned:?}");
    assert!(registry.is_browser_registered("wayfern", "156.0.8078.86"));
    assert!(registry.is_browser_registered("wayfern", "158.0.8127.37"));

    // Every profile is on 158, and nothing waits: only 158 stays, even while
    // its browsers run.
    let registry = registry_with_all();
    let cleaned = registry
      .cleanup_unused_binaries_internal(
        &[wayfern("158.0.8127.37")],
        &[wayfern("158.0.8127.37")],
        &[],
      )
      .expect("cleanup should succeed");
    assert_eq!(cleaned.len(), 3, "{cleaned:?}");
    assert_eq!(
      registry.get_downloaded_versions("wayfern"),
      vec!["158.0.8127.37".to_string()]
    );
  }

  #[test]
  fn test_last_version_kept_during_cleanup() {
    let registry = DownloadedBrowsersRegistry::new();

    // Add a single version for "testbrowser"
    registry.add_browser(DownloadedBrowserInfo {
      browser: "testbrowser".to_string(),
      version: "139.0".to_string(),
      file_path: PathBuf::from("/test/testbrowser/139.0"),
    });

    // Two versions of an engine the app keeps current, and two Chromium
    // builds the user installed.
    for (browser, version) in [
      ("wayfern", "120.0"),
      ("wayfern", "121.0"),
      ("chromium", "1778800"),
      ("chromium", "1778905"),
    ] {
      registry.add_browser(DownloadedBrowserInfo {
        browser: browser.to_string(),
        version: version.to_string(),
        file_path: PathBuf::from(format!("/test/{browser}/{version}")),
      });
    }

    // No active or running profiles
    let result = registry
      .cleanup_unused_binaries_internal(&[], &[], &[])
      .expect("cleanup should succeed");

    // The newest version of each browser stays; older ones nothing uses go.
    assert!(
      !result.contains(&"testbrowser 139.0".to_string()),
      "Last version of testbrowser should not be cleaned up"
    );
    assert!(result.contains(&"wayfern 120.0".to_string()), "{result:?}");
    assert!(registry.is_browser_registered("wayfern", "121.0"));
    // Chromium builds are removed by the user only, even unused.
    assert!(registry.is_browser_registered("chromium", "1778800"));
    assert!(registry.is_browser_registered("chromium", "1778905"));

    // Verify testbrowser is still registered
    assert!(
      registry.is_browser_registered("testbrowser", "139.0"),
      "Last testbrowser version should still be registered"
    );
  }

  /// The Windows payload is extracted flat at the version root, so preserving
  /// every `*.exe` used to leave `chrome.exe` behind while deleting the `.dll`
  /// files and the `.manifest` next to it. That gutted directory still passed
  /// the "is it downloaded?" check, was re-registered as healthy, and launching
  /// it failed in the Windows loader with os error 14001.
  #[test]
  fn test_cleanup_removes_the_browser_executable_not_just_its_libraries() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let version_dir = temp.path().join("wayfern").join("140.0");
    std::fs::create_dir_all(&version_dir).unwrap();

    for name in [
      "chrome.exe",
      "wayfern.exe",
      "notification_helper.exe",
      "chrome.dll",
      "chrome_elf.dll",
      "chrome.exe.manifest",
      "resources.pak",
    ] {
      std::fs::File::create(version_dir.join(name)).unwrap();
    }
    std::fs::create_dir_all(version_dir.join("locales")).unwrap();

    let registry = DownloadedBrowsersRegistry::new();
    registry.add_browser(DownloadedBrowserInfo {
      browser: "wayfern".to_string(),
      version: "140.0".to_string(),
      file_path: version_dir.clone(),
    });

    registry
      .cleanup_failed_download("wayfern", "140.0")
      .expect("cleanup should succeed");

    let leftovers: Vec<String> = std::fs::read_dir(&version_dir)
      .unwrap()
      .flatten()
      .map(|e| e.file_name().to_string_lossy().into_owned())
      .collect();
    assert!(
      leftovers.is_empty(),
      "cleanup must not leave a half-deleted install behind, found: {leftovers:?}"
    );
  }

  /// The preserve rule still exists for its actual purpose: a downloaded
  /// archive (including one placed there by hand) survives the cleanup.
  #[test]
  fn test_cleanup_preserves_a_downloaded_archive() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let version_dir = temp.path().join("wayfern").join("141.0");
    std::fs::create_dir_all(&version_dir).unwrap();

    std::fs::File::create(version_dir.join("wayfern-win64.zip")).unwrap();
    std::fs::File::create(version_dir.join("wayfern-mac.tar.xz")).unwrap();
    std::fs::File::create(version_dir.join("chrome.exe")).unwrap();
    std::fs::File::create(version_dir.join("chrome.dll")).unwrap();

    let registry = DownloadedBrowsersRegistry::new();
    registry.add_browser(DownloadedBrowserInfo {
      browser: "wayfern".to_string(),
      version: "141.0".to_string(),
      file_path: version_dir.clone(),
    });

    registry
      .cleanup_failed_download("wayfern", "141.0")
      .expect("cleanup should succeed");

    assert!(
      version_dir.join("wayfern-win64.zip").exists(),
      "a downloaded archive must be preserved"
    );
    assert!(
      version_dir.join("wayfern-mac.tar.xz").exists(),
      "multi-part archive extensions must still be recognised"
    );
    assert!(
      !version_dir.join("chrome.exe").exists(),
      "the extracted executable must be removed"
    );
    assert!(
      !version_dir.join("chrome.dll").exists(),
      "the extracted libraries must be removed"
    );
  }

  /// Cleanup runs on a detached task the moment a download completes and again
  /// on a periodic timer, either of which can land while an install is still
  /// being written. It must stand down instead of deleting live files.
  #[test]
  fn test_cleanup_stands_down_while_a_download_is_in_progress() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let version_dir = temp.path().join("wayfern").join("142.0");
    std::fs::create_dir_all(&version_dir).unwrap();
    std::fs::File::create(version_dir.join("chrome.exe")).unwrap();
    std::fs::File::create(version_dir.join("chrome.dll")).unwrap();

    let registry = DownloadedBrowsersRegistry::new();
    registry.add_browser(DownloadedBrowserInfo {
      browser: "wayfern".to_string(),
      version: "142.0".to_string(),
      file_path: version_dir.clone(),
    });

    crate::downloader::mark_downloading_for_test("wayfern", "142.0");
    let result = registry.cleanup_failed_download("wayfern", "142.0");
    crate::downloader::clear_download_state_for_browser("wayfern");
    result.expect("cleanup should succeed");

    assert!(
      version_dir.join("chrome.exe").exists() && version_dir.join("chrome.dll").exists(),
      "an in-flight download must not be deleted out from under itself"
    );
    assert!(
      registry.is_browser_registered("wayfern", "142.0"),
      "the registry entry must survive too, the version is still being installed"
    );
  }

  #[test]
  fn test_is_browser_registered_vs_downloaded() {
    let registry = DownloadedBrowsersRegistry::new();
    let info = DownloadedBrowserInfo {
      browser: "testbrowser".to_string(),
      version: "139.0".to_string(),
      file_path: PathBuf::from("/test/path"),
    };

    // Add browser to registry
    registry.add_browser(info);

    // Should be registered (in-memory check)
    assert!(
      registry.is_browser_registered("testbrowser", "139.0"),
      "Browser should be registered after adding to registry"
    );

    // is_browser_downloaded should return false in test environment because files don't exist
    // This tests the difference between registered (in registry) vs downloaded (files exist)
    assert!(
      !registry.is_browser_downloaded("testbrowser", "139.0"),
      "Browser should not be considered downloaded when files don't exist on disk"
    );
  }

  #[test]
  fn test_consolidate_profiles_for_browser_acts_once_per_profile() {
    let profile = |name: &str, version: &str, process_id: Option<u32>| BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: name.to_string(),
      browser: "testbrowser".to_string(),
      version: version.to_string(),
      process_id,
      ..Default::default()
    };

    let stale_a = profile("stale-a", "139.0", None);
    let stale_b = profile("stale-b", "139.0", None);
    let older = profile("older", "138.0", None);
    let running = profile("running", "139.0", Some(4242));
    let current = profile("current", "140.0", None);
    let profiles = [&stale_a, &stale_b, &older, &running, &current];

    let mut updated: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();

    let consolidated = DownloadedBrowsersRegistry::consolidate_profiles_for_browser(
      "testbrowser",
      &profiles,
      "140.0",
      &mut |p: &BrowserProfile| -> Result<(), String> {
        updated.push(p.name.clone());
        Ok(())
      },
      &mut |version: &str| -> Result<(), String> {
        removed.push(version.to_string());
        Ok(())
      },
    );

    // Every stale, stopped profile is updated exactly once - the loop used to
    // re-update each of them once per remaining profile.
    assert_eq!(updated, vec!["stale-a", "stale-b", "older"]);

    removed.sort();
    assert_eq!(removed, vec!["138.0", "139.0"]);

    assert_eq!(consolidated.len(), updated.len() + removed.len());
  }
}

#[tauri::command]
pub async fn ensure_active_browsers_downloaded(
  app_handle: tauri::AppHandle,
) -> Result<Vec<String>, String> {
  #[cfg(feature = "e2e")]
  if crate::e2e_automation_enabled()
    && std::env::var_os("DONUT_E2E_DISABLE_STARTUP_NETWORK").is_some()
  {
    log::debug!("E2E: skipping proactive browser download");
    return Ok(Vec::new());
  }

  // JFT Browser: Wayfern is an optional proprietary engine. It is fetched
  // ahead of time only for an installation that already has Wayfern
  // profiles; a new installation starts on Chromium and downloads nothing.
  let has_wayfern_profiles = crate::profile::ProfileManager::instance()
    .list_profiles()
    .map(|profiles| profiles.iter().any(|p| p.browser == "wayfern"))
    .unwrap_or(false);
  if !has_wayfern_profiles {
    log::debug!("Proactive Wayfern download skipped: no Wayfern profiles");
    return Ok(Vec::new());
  }

  let registry = DownloadedBrowsersRegistry::instance();
  let version_manager = crate::browser_version_manager::BrowserVersionManager::instance();
  let mut downloaded = Vec::new();

  for browser in &["wayfern"] {
    // Check if any version is already downloaded
    let existing = registry.get_downloaded_versions(browser);
    if !existing.is_empty() {
      continue;
    }

    // Resolve the version to download. For wayfern, only the currently
    // published version is downloadable, so ask the API fresh — the release-type
    // cache can be stale right after a new version is published, and the
    // downloader rejects requests for versions that are no longer available.
    let version = if *browser == "wayfern" {
      match crate::api_client::ApiClient::instance()
        .fetch_wayfern_version_with_caching(true)
        .await
      {
        Ok(info) => info.version,
        Err(e) => {
          log::warn!(
            "Browser version lookup failed browser={browser} err=\"{}\"",
            crate::log_redaction::text(&e.to_string())
          );
          // The first-run screen listens for this. Without it the screen
          // waits at 0% for a download that never starts (issue #625).
          let _ = crate::events::emit(
            "download-progress",
            crate::downloader::DownloadProgress::failed(browser, "", Some(e.to_string())),
          );
          continue;
        }
      }
    } else {
      // Get the latest release type for this browser
      let release_types = match version_manager.get_browser_release_types(browser).await {
        Ok(rt) => rt,
        Err(e) => {
          log::warn!(
            "Browser release lookup failed browser={browser} err=\"{}\"",
            crate::log_redaction::text(&e.to_string())
          );
          continue;
        }
      };

      // Use stable version (the only release type for these browsers)
      match release_types.stable {
        Some(v) => v,
        None => {
          log::debug!("No stable version available for {browser} on this platform, skipping");
          continue;
        }
      }
    };

    // Retry transient failures a few times. An attempt that stops moving is
    // dropped, so a hang anywhere in the pipeline (version resolution, a stalled
    // stream, extraction) cannot block the next browser forever. Only a stall
    // counts: a fixed limit cut off every slow connection in the middle of
    // Wayfern's gigabyte.
    const MAX_ATTEMPTS: u32 = 3;
    const ATTEMPT_STALL: std::time::Duration = std::time::Duration::from_secs(600);
    let mut succeeded = false;
    for attempt in 1..=MAX_ATTEMPTS {
      let result = crate::downloader::unless_stalled(
        crate::downloader::download_browser(
          app_handle.clone(),
          browser.to_string(),
          version.clone(),
        ),
        browser,
        &version,
        ATTEMPT_STALL,
      )
      .await;

      match result {
        Some(Ok(_)) => {
          downloaded.push(format!("{browser} {version}"));
          succeeded = true;
          break;
        }
        Some(Err(e)) => {
          // A proxy setting stays wrong until the user changes it.
          if crate::system_proxy::is_unreachable_error(&e.to_string()) {
            break;
          }
        }
        None => {
          // The download future stalled and was dropped, so its own cleanup
          // never ran. Clear any leftover in-progress bookkeeping (by browser
          // prefix, as a catch-all for whatever key was in flight) and emit a
          // terminal error event so the UI stops spinning.
          log::warn!(
            "Browser auto-download stalled browser={browser} version={version} attempt={attempt}/{MAX_ATTEMPTS} stall_s={}",
            ATTEMPT_STALL.as_secs()
          );
          crate::downloader::clear_download_state_for_browser(browser);
          let progress = crate::downloader::DownloadProgress::failed(browser, &version, None);
          let _ = crate::events::emit("download-progress", &progress);
        }
      }

      if attempt < MAX_ATTEMPTS {
        // Short backoff before retrying a transient failure.
        let backoff = std::time::Duration::from_secs(2u64.pow(attempt - 1));
        tokio::time::sleep(backoff).await;
      }
    }

    if !succeeded {
      // Do NOT abort the whole routine: continue with remaining browsers
      // still gets its chance even though this one failed/timed out.
      log::error!(
        "Browser auto-download gave up browser={browser} version={version} attempts={MAX_ATTEMPTS}"
      );
    }
  }

  Ok(downloaded)
}

#[tauri::command]
pub fn get_downloaded_browser_versions(browser_str: String) -> Result<Vec<String>, String> {
  let registry = DownloadedBrowsersRegistry::instance();
  Ok(registry.get_downloaded_versions(&browser_str))
}

#[tauri::command]
pub fn is_browser_downloaded(browser_str: String, version: String) -> bool {
  let registry = DownloadedBrowsersRegistry::instance();
  registry.is_browser_downloaded(&browser_str, &version)
}

#[tauri::command]
pub async fn check_missing_binaries() -> Result<Vec<(String, String, String)>, String> {
  let registry = DownloadedBrowsersRegistry::instance();
  registry
    .check_missing_binaries()
    .await
    .map_err(|e| format!("Failed to check missing binaries: {e}"))
}

#[tauri::command]
pub async fn ensure_all_binaries_exist(
  app_handle: tauri::AppHandle,
) -> Result<Vec<String>, String> {
  #[cfg(feature = "e2e")]
  if crate::e2e_automation_enabled()
    && std::env::var_os("DONUT_E2E_DISABLE_STARTUP_NETWORK").is_some()
  {
    log::debug!("E2E: skipping proactive binary and GeoIP downloads");
    return Ok(Vec::new());
  }

  let registry = DownloadedBrowsersRegistry::instance();
  registry
    .ensure_all_binaries_exist(&app_handle)
    .await
    .map_err(|e| format!("Failed to ensure all binaries exist: {e}"))
}
