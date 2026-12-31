/*!
# App Auto Updater

This module provides comprehensive self-update functionality for the Donut Browser application
across multiple operating systems and installation methods.

## Supported Platforms

### macOS
- **Format**: DMG files
- **Installation**: Replaces the .app bundle in place
- **Architecture**: Apple Silicon

### Windows
- **Formats**: MSI (preferred), EXE, ZIP
- **Installation**:
  - MSI: Silent installation using msiexec
  - EXE: Silent installation with multiple fallback flags (NSIS, Inno Setup)
  - ZIP: Binary replacement
  - Portable ZIP: files swapped at restart, data kept (`portable_update.rs`)
- **Architecture**: x64 and ARM64. An x64 Donut on an ARM PC moves to the ARM64 build

### Linux
- **Formats**: DEB, RPM, AppImage, TAR.GZ
- **Installation Methods**:
  - **DEB**: Uses dpkg or apt with pkexec for privilege escalation
  - **RPM**: Uses rpm, dnf, yum, or zypper with pkexec
  - **AppImage**: Direct replacement or installation to ~/.local/bin
  - **TAR.GZ**: Binary extraction and replacement
- **Architecture**: x64 and ARM64

## Linux Installation Detection

The updater automatically detects how the application was installed:
- **AppImage**: Detected via APPIMAGE environment variable
- **Package Manager**: Detected by executable location and package queries
- **Manual**: Detected by location in user directories
- **System**: Detected by location in system directories

## Update Process

1. **Check**: Fetches releases from GitHub and from Donut's copy on donutbrowser.com, every hour
2. **Filter**: Filters releases based on build type (stable vs nightly)
3. **Compare**: Compares versions using semantic versioning or commit hashes
4. **Download**: Downloads appropriate asset with progress tracking
5. **Extract**: Extracts or prepares installer based on format
6. **Install**: Installs using platform-appropriate method
7. **Restart**: Restarts application after successful installation

## Error Handling

- Comprehensive error messages for each platform
- Fallback mechanisms for different package managers
- Backup creation before installation
- Cleanup of temporary files
- Graceful handling of permission issues

## Testing

Includes comprehensive unit tests for:
- Version comparison logic
- Platform detection
- Asset selection
- Installation method detection (Linux)
- File format support
*/

use crate::events;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "linux")]
#[derive(Debug, Clone)]
enum LinuxInstallationMethod {
  Deb,      // Installed via DEB package
  Rpm,      // Installed via RPM package
  AppImage, // Running from AppImage
  Manual,   // Manually installed (e.g., extracted tarball)
  Unknown,  // Cannot determine
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppReleaseAsset {
  pub name: String,
  pub browser_download_url: String,
  pub size: u64,
  /// GitHub-computed digest ("sha256:<hex>"); absent on assets uploaded
  /// before GitHub started calculating digests.
  #[serde(default)]
  pub digest: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppRelease {
  pub tag_name: String,
  /// GitHub sends `null` for a release with no name, notes or date yet.
  #[serde(default, deserialize_with = "null_as_empty")]
  pub name: String,
  #[serde(default, deserialize_with = "null_as_empty")]
  pub body: String,
  #[serde(default, deserialize_with = "null_as_empty")]
  pub published_at: String,
  #[serde(default)]
  pub prerelease: bool,
  #[serde(default)]
  pub assets: Vec<AppReleaseAsset>,
}

fn null_as_empty<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
  Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

/// GitHub's API for this repository.
const GITHUB_REPO_API: &str = "https://api.github.com/repos/donutbrowser/donutbrowser";
/// Donut's copy of the newest stable and nightly releases, which the cloud
/// reads from GitHub with a token. It still answers when GitHub refuses an
/// address that many installs share (60 unauthenticated requests an hour).
const DONUT_RELEASES_URL: &str = "https://api.donutbrowser.com/api/app-releases";
/// One release list is small; a source slower than this is skipped.
const SOURCE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// How long after a check the next one runs.
const CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60 * 60);
/// The next check after one that found the newest release still missing
/// SHA256SUMS.txt, which the release workflow uploads minutes after the builds.
const NOT_READY_RECHECK: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// The next check after one that reached no source.
const FAILED_RECHECK: std::time::Duration = std::time::Duration::from_secs(15 * 60);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppUpdateInfo {
  pub current_version: String,
  pub new_version: String,
  pub release_notes: String,
  pub download_url: String,
  pub is_nightly: bool,
  pub published_at: String,
  pub manual_update_required: bool,
  pub release_page_url: Option<String>,
  /// True when a system package manager repo is configured (apt/dnf/zypper)
  pub repo_update: bool,
  /// URL of the release's SHA256SUMS.txt asset. The downloaded update is
  /// verified against it before installation; without it the update is
  /// refused.
  #[serde(default)]
  pub checksums_url: Option<String>,
  /// GitHub's server-side digest of the chosen asset ("sha256:<hex>"),
  /// cross-checked in addition to SHA256SUMS.txt when present.
  #[serde(default)]
  pub asset_digest: Option<String>,
  /// True when the app downloads and installs this update without asking.
  /// False for a manual update and when the person turned automatic updates
  /// off: the UI then offers the update and waits.
  #[serde(default)]
  pub auto_install: bool,
}

impl AppUpdateInfo {
  /// What this install may do with the update. A copy replaced by hand only
  /// hears about it; with automatic updates off, the person starts the
  /// install.
  fn with_install_policy(mut self, replaced_by_hand: bool, auto_updates_disabled: bool) -> Self {
    if replaced_by_hand {
      self.manual_update_required = true;
    }
    self.auto_install = !self.manual_update_required && !auto_updates_disabled;
    self
  }
}

pub struct AppAutoUpdater {
  client: Client,
  extractor: &'static crate::extraction::Extractor,
}

impl AppAutoUpdater {
  fn new() -> Self {
    Self {
      client: Client::new(),
      extractor: crate::extraction::Extractor::instance(),
    }
  }

  pub fn instance() -> &'static AppAutoUpdater {
    &APP_AUTO_UPDATER
  }

  /// Check if running a nightly build based on environment variable
  pub fn is_nightly_build() -> bool {
    // If STABLE_RELEASE env var is set at compile time, it's a stable build
    if option_env!("STABLE_RELEASE").is_some() {
      return false;
    }

    // Also check if the current version starts with "nightly-"
    let current_version = Self::get_current_version();
    if current_version.starts_with("nightly-") {
      return true;
    }

    // If STABLE_RELEASE is not set and version doesn't start with "nightly-",
    // it's still considered a nightly build (dev builds, main branch builds, etc.)
    true
  }

  /// How this copy was installed, for bug reports: `portable`, `flatpak`,
  /// `snap`, `appimage`, `deb`, `rpm`, `manual`, `app` (macOS), `installer`
  /// (Windows) or `unknown`.
  pub fn install_kind() -> &'static str {
    if crate::app_dirs::is_portable() {
      return "portable";
    }
    #[cfg(target_os = "linux")]
    {
      match crate::app_dirs::linux_sandbox() {
        Some(crate::app_dirs::LinuxSandbox::Flatpak) => "flatpak",
        Some(crate::app_dirs::LinuxSandbox::Snap) => "snap",
        None => match Self::instance().detect_linux_installation_method() {
          LinuxInstallationMethod::AppImage => "appimage",
          LinuxInstallationMethod::Deb => "deb",
          LinuxInstallationMethod::Rpm => "rpm",
          LinuxInstallationMethod::Manual => "manual",
          LinuxInstallationMethod::Unknown => "unknown",
        },
      }
    }
    #[cfg(target_os = "macos")]
    {
      "app"
    }
    #[cfg(target_os = "windows")]
    {
      "installer"
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
      "unknown"
    }
  }

  /// Get current app version from build-time injection
  pub fn get_current_version() -> String {
    // Use build-time injected version instead of CARGO_PKG_VERSION
    env!("BUILD_VERSION").to_string()
  }

  /// Check for app updates
  pub async fn check_for_updates(
    &self,
  ) -> Result<Option<AppUpdateInfo>, Box<dyn std::error::Error + Send + Sync>> {
    self.check(false).await
  }

  /// Runs one check and writes its one result line: at info when the outcome
  /// differs from the previous check (or the person asked), else at debug.
  async fn check(
    &self,
    manual: bool,
  ) -> Result<Option<AppUpdateInfo>, Box<dyn std::error::Error + Send + Sync>> {
    let started = std::time::Instant::now();
    let current_version = Self::get_current_version();
    let channel = if Self::is_nightly_build() {
      "nightly"
    } else {
      "stable"
    };
    let releases = match self.fetch_app_releases(channel == "nightly").await {
      Ok(releases) => {
        APP_UPDATE_CHECK_STREAK.succeeded();
        releases
      }
      Err(e) => {
        APP_UPDATE_CHECK_STREAK.failed(&e);
        schedule_next_check(FAILED_RECHECK);
        return Err(e);
      }
    };
    let (update, latest, result) = self.evaluate_releases(&releases, current_version.clone());
    schedule_next_check(if result.starts_with("not_ready") {
      NOT_READY_RECHECK
    } else {
      CHECK_INTERVAL
    });

    let outcome = format!("{latest} {result}");
    let changed = APP_UPDATE_LAST_OUTCOME
      .lock()
      .map(|mut last| last.replace(outcome.clone()) != Some(outcome))
      .unwrap_or(true);
    let level = if changed || manual {
      log::Level::Info
    } else {
      log::Level::Debug
    };
    log::log!(
      level,
      "App update check current={current_version} latest={latest} channel={channel} result={result} manual={manual} elapsed_ms={}",
      started.elapsed().as_millis()
    );
    Ok(update)
  }

  /// Picks the newest release of this build's channel and decides what the
  /// check found. Returns the update, the latest tag (`-` when none) and a
  /// `key=value` result fragment for the log line.
  fn evaluate_releases(
    &self,
    releases: &[AppRelease],
    current_version: String,
  ) -> (Option<AppUpdateInfo>, String, String) {
    let is_nightly = Self::is_nightly_build();
    let filtered_releases: Vec<&AppRelease> = if is_nightly {
      releases
        .iter()
        .filter(|release| release.tag_name.starts_with("nightly-"))
        .collect()
    } else {
      releases
        .iter()
        .filter(|release| release.tag_name.starts_with('v'))
        .collect()
    };

    let Some(latest_release) = newest_for_this_system(&filtered_releases, |assets| {
      self.get_download_url_for_platform(assets).is_some()
    }) else {
      return (
        None,
        "-".to_string(),
        format!("no_releases fetched={}", releases.len()),
      );
    };
    let latest = latest_release.tag_name.clone();

    if !self.should_update(&current_version, &latest_release.tag_name, is_nightly)
      && !moves_to_native_build(
        crate::browser_version_manager::is_emulated(),
        &current_version,
        latest_release,
      )
    {
      return (None, latest, "none".to_string());
    }

    let release_page_url = format!(
      "https://github.com/donutbrowser/donutbrowser/releases/tag/{}",
      latest_release.tag_name
    );

    let download_url = self.get_download_url_for_platform(&latest_release.assets);
    let asset = download_url
      .as_deref()
      .and_then(|url| url.rsplit('/').next())
      .unwrap_or("-")
      .to_string();

    // Locate the release's checksums file and the chosen asset's
    // GitHub-computed digest for post-download verification.
    let checksums_url = Self::find_checksums_url(&latest_release.assets);
    let asset_digest = download_url.as_deref().and_then(|url| {
      latest_release
        .assets
        .iter()
        .find(|a| a.browser_download_url == url)
        .and_then(|a| a.digest.clone())
    });

    // Both release workflows upload SHA256SUMS.txt only after every platform
    // build finishes, so a release without it is still being assembled (or
    // its pipeline broke). Downloading now is guaranteed to fail closed, so
    // treat the release as not ready and retry on a later check instead of
    // surfacing an error for a healthy in-progress release. Applies only to
    // the auto-download path — manual/repo notifications don't download.
    let auto_download_possible = download_url.is_some();
    #[cfg(target_os = "linux")]
    let auto_download_possible = auto_download_possible && !self.is_repo_configured();
    if auto_download_possible && checksums_url.is_none() {
      return (
        None,
        latest,
        format!("not_ready missing={}", Self::CHECKSUMS_ASSET_NAME),
      );
    }

    // On Linux, when a package repo is configured, notify users to update via
    // their package manager instead of auto-downloading from GitHub.
    #[cfg(target_os = "linux")]
    {
      let repo_update = self.is_repo_configured();
      let manual_update_required = download_url.is_none() || repo_update;
      let update_info = AppUpdateInfo {
        current_version,
        new_version: latest_release.tag_name.clone(),
        release_notes: latest_release.body.clone(),
        download_url: download_url.unwrap_or_else(|| release_page_url.clone()),
        is_nightly,
        published_at: latest_release.published_at.clone(),
        manual_update_required,
        release_page_url: Some(release_page_url),
        repo_update,
        checksums_url,
        asset_digest,
        auto_install: !manual_update_required,
      };
      let result = format!(
        "available asset={asset} manual_update_required={manual_update_required} repo_update={repo_update}"
      );
      (Some(update_info), latest, result)
    }

    #[cfg(not(target_os = "linux"))]
    {
      let Some(url) = download_url else {
        return (None, latest, "no_asset".to_string());
      };
      let update_info = AppUpdateInfo {
        current_version,
        new_version: latest_release.tag_name.clone(),
        release_notes: latest_release.body.clone(),
        download_url: url,
        is_nightly,
        published_at: latest_release.published_at.clone(),
        manual_update_required: false,
        release_page_url: Some(release_page_url),
        repo_update: false,
        checksums_url,
        asset_digest,
        auto_install: true,
      };
      (
        Some(update_info),
        latest,
        format!("available asset={asset}"),
      )
    }
  }

  /// The releases of this build's channel from every source that answers,
  /// newest first: GitHub and Donut's copy, asked at the same time. Fails
  /// only when neither answers.
  async fn fetch_app_releases(
    &self,
    nightly: bool,
  ) -> Result<Vec<AppRelease>, Box<dyn std::error::Error + Send + Sync>> {
    let (github, donut) = tokio::join!(
      self.fetch_github_releases(nightly),
      self.fetch_donut_releases()
    );
    let mut lists = Vec::new();
    let mut failures = Vec::new();
    for (source, fetched) in [("github", github), ("donutbrowser.com", donut)] {
      match fetched {
        Ok(releases) => lists.push((source, releases)),
        Err(e) => failures.push((source, e.to_string())),
      }
    }
    if lists.is_empty() {
      let all = failures
        .iter()
        .map(|(source, e)| format!("{source}: {e}"))
        .collect::<Vec<_>>()
        .join("; ");
      return Err(all.into());
    }
    for (source, _) in &lists {
      APP_UPDATE_SOURCE_STREAK.succeeded(source);
    }
    for (source, e) in &failures {
      APP_UPDATE_SOURCE_STREAK.failed(source, e);
    }
    Ok(merge_releases(
      lists.into_iter().map(|(_, releases)| releases),
    ))
  }

  /// The latest stable release alone (a few kilobytes), or the newest ten
  /// for a nightly build, whose tags GitHub does not mark as latest.
  async fn fetch_github_releases(
    &self,
    nightly: bool,
  ) -> Result<Vec<AppRelease>, Box<dyn std::error::Error + Send + Sync>> {
    let url = if nightly {
      format!("{GITHUB_REPO_API}/releases?per_page=10")
    } else {
      format!("{GITHUB_REPO_API}/releases/latest")
    };
    let response = self
      .client
      .get(&url)
      .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36")
      .header("Accept", "application/vnd.github+json")
      .timeout(SOURCE_TIMEOUT)
      .send()
      .await?;
    if !response.status().is_success() {
      return Err(format!("GitHub API request failed: {}", response.status()).into());
    }
    if nightly {
      Ok(response.json().await?)
    } else {
      Ok(vec![response.json().await?])
    }
  }

  async fn fetch_donut_releases(
    &self,
  ) -> Result<Vec<AppRelease>, Box<dyn std::error::Error + Send + Sync>> {
    let response = self
      .client
      .get(DONUT_RELEASES_URL)
      .header(
        "User-Agent",
        format!("DonutBrowser/{}", Self::get_current_version()),
      )
      .timeout(SOURCE_TIMEOUT)
      .send()
      .await?;
    if !response.status().is_success() {
      return Err(format!("Donut releases request failed: {}", response.status()).into());
    }
    Ok(response.json().await?)
  }

  /// Determine if an update should be performed
  fn should_update(&self, current_version: &str, new_version: &str, is_nightly: bool) -> bool {
    if current_version.starts_with("dev-") {
      return false;
    }

    if is_nightly {
      if let (Some(current), Some(new)) = (
        current_version.strip_prefix("nightly-"),
        new_version.strip_prefix("nightly-"),
      ) {
        // `nightly-<commit date>-<hash>`. A nightly of an older commit is not
        // an update: a build of newer code made here would go back to it.
        return match (nightly_date(current), nightly_date(new)) {
          (Some(current_date), Some(new_date)) if new_date != current_date => {
            new_date > current_date
          }
          _ => new != current,
        };
      }

      // If current version doesn't have nightly prefix but we're in nightly mode,
      // this could be a dev build or stable build upgrading to nightly
      if !current_version.starts_with("nightly-") {
        return true;
      }
    } else {
      // For stable builds, use semantic versioning comparison
      return self.is_version_newer(new_version, current_version);
    }

    false
  }

  /// Compare semantic versions (returns true if version1 > version2)
  fn is_version_newer(&self, version1: &str, version2: &str) -> bool {
    let v1 = self.parse_semver(version1);
    let v2 = self.parse_semver(version2);
    v1 > v2
  }

  /// Parse semantic version string into comparable tuple
  fn parse_semver(&self, version: &str) -> (u32, u32, u32) {
    let clean_version = version.trim_start_matches('v');
    let parts: Vec<&str> = clean_version.split('.').collect();

    let major = parts.first().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);

    (major, minor, patch)
  }

  /// Detect if we're running from an AppImage
  #[cfg(target_os = "linux")]
  fn is_running_from_appimage(&self) -> bool {
    // Check APPIMAGE environment variable first
    if std::env::var("APPIMAGE").is_ok() {
      return true;
    }

    // Check if current executable path looks like an AppImage
    if let Ok(exe_path) = std::env::current_exe() {
      if let Some(file_name) = exe_path.file_name().and_then(|n| n.to_str()) {
        if file_name.to_lowercase().contains("appimage") {
          return true;
        }
      }

      // Check if the executable is in a temporary mount point (typical for AppImages)
      if let Some(path_str) = exe_path.to_str() {
        if path_str.contains("/tmp/.mount_") || path_str.contains("/tmp/appimage") {
          return true;
        }
      }
    }

    false
  }

  /// Detect how the application was installed on Linux
  #[cfg(target_os = "linux")]
  fn detect_linux_installation_method(&self) -> LinuxInstallationMethod {
    // First check if we're running from an AppImage
    if self.is_running_from_appimage() {
      return LinuxInstallationMethod::AppImage;
    }

    // Get current executable path
    let exe_path = match std::env::current_exe() {
      Ok(path) => path,
      Err(_) => return LinuxInstallationMethod::Unknown,
    };

    let exe_path_str = exe_path.to_string_lossy();

    // Check if installed via package manager by querying package databases
    if let Some(exe_name) = exe_path.file_name().and_then(|n| n.to_str()) {
      // Try to find the package that owns this file

      // Check DEB systems (dpkg)
      if let Ok(output) = Command::new("dpkg").args(["-S", &exe_path_str]).output() {
        if output.status.success() {
          let stdout = String::from_utf8_lossy(&output.stdout);
          if !stdout.trim().is_empty() && !stdout.contains("no path found") {
            return LinuxInstallationMethod::Deb;
          }
        }
      }

      // Check RPM systems (rpm)
      if let Ok(output) = Command::new("rpm").args(["-qf", &exe_path_str]).output() {
        if output.status.success() {
          let stdout = String::from_utf8_lossy(&output.stdout);
          if !stdout.trim().is_empty() && !stdout.contains("not owned") {
            return LinuxInstallationMethod::Rpm;
          }
        }
      }

      // Alternative RPM check with different systems
      for rpm_cmd in &["dnf", "yum", "zypper"] {
        if let Ok(output) = Command::new(rpm_cmd)
          .args(["provides", &exe_path_str])
          .output()
        {
          if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if !stdout.trim().is_empty() && stdout.contains(exe_name) {
              return LinuxInstallationMethod::Rpm;
            }
          }
        }
      }
    }

    // Check installation location to infer method
    if exe_path_str.starts_with("/usr/bin/") || exe_path_str.starts_with("/usr/local/bin/") {
      // Likely installed via package manager or system-wide installation

      // Try to determine which package system is available
      if Command::new("dpkg").arg("--version").output().is_ok() {
        return LinuxInstallationMethod::Deb;
      } else if Command::new("rpm").arg("--version").output().is_ok() {
        return LinuxInstallationMethod::Rpm;
      }

      return LinuxInstallationMethod::Manual;
    } else if exe_path_str.contains("/.local/") || exe_path_str.starts_with("/home/") {
      // User-local installation
      return LinuxInstallationMethod::Manual;
    }

    LinuxInstallationMethod::Unknown
  }

  /// Check if the APT repository is configured
  #[cfg(target_os = "linux")]
  fn is_deb_repo_configured() -> bool {
    Path::new("/etc/apt/sources.list.d/donutbrowser.list").exists()
  }

  /// Check if an RPM repository is configured (yum/dnf or zypper)
  #[cfg(target_os = "linux")]
  fn is_rpm_repo_configured() -> bool {
    Path::new("/etc/yum.repos.d/donutbrowser.repo").exists()
      || Path::new("/etc/zypp/repos.d/donutbrowser.repo").exists()
  }

  /// Check if a system package manager repo is configured for this installation.
  #[cfg(target_os = "linux")]
  fn is_repo_configured(&self) -> bool {
    // flatpak and snapd update these installs. Nothing inside the sandbox can
    // replace the app, so report the release the way a repository install does
    // instead of downloading a .deb that cannot be installed from in here.
    if crate::app_dirs::linux_sandbox().is_some() {
      return true;
    }
    let installation_method = self.detect_linux_installation_method();
    match installation_method {
      LinuxInstallationMethod::Deb => Self::is_deb_repo_configured(),
      LinuxInstallationMethod::Rpm => Self::is_rpm_repo_configured(),
      _ => false,
    }
  }

  /// Get the appropriate download URL for the current platform
  fn get_download_url_for_platform(&self, assets: &[AppReleaseAsset]) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
      Self::get_macos_download_url(assets)
    }

    #[cfg(target_os = "windows")]
    {
      let archs = windows_asset_archs(
        &crate::browser_version_manager::host_platform().1,
        crate::browser_version_manager::is_emulated(),
      );
      if crate::app_dirs::is_portable() {
        return archs
          .iter()
          .find_map(|arch| crate::portable_update::asset_url(assets, arch));
      }
      archs
        .iter()
        .find_map(|arch| self.get_windows_download_url(assets, arch))
    }

    #[cfg(target_os = "linux")]
    {
      // If we're running from an AppImage, disable auto-updates for safety
      if self.is_running_from_appimage() {
        log::debug!("No auto-update asset: running from an AppImage");
        return None;
      }
      let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
      } else {
        "x64"
      };
      self.get_linux_download_url(assets, arch)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
      None
    }
  }

  /// The Apple Silicon DMG. Donut has no build for Intel Macs, so an Intel
  /// build made from source gets no update.
  #[cfg(target_os = "macos")]
  fn get_macos_download_url(assets: &[AppReleaseAsset]) -> Option<String> {
    if !cfg!(target_arch = "aarch64") {
      return None;
    }
    let asset = assets.iter().find(|asset| {
      let name = asset.name.to_lowercase();
      name.ends_with(".dmg") && (name.contains("aarch64") || name.contains("arm64"))
    })?;
    log::debug!(
      "Asset picked asset={} rule=\"Apple Silicon DMG\"",
      asset.name
    );
    Some(asset.browser_download_url.clone())
  }

  #[cfg(target_os = "windows")]
  fn get_windows_download_url(&self, assets: &[AppReleaseAsset], arch: &str) -> Option<String> {
    // Priority order: MSI > EXE > ZIP
    let extensions = ["msi", "exe", "zip"];

    for ext in &extensions {
      // Look for exact architecture match
      for asset in assets {
        if asset.name.to_lowercase().ends_with(&format!(".{ext}"))
          && (asset.name.contains(&format!("_{arch}.{ext}"))
            || asset.name.contains(&format!("-{arch}.{ext}"))
            || asset.name.contains(&format!("_{arch}_"))
            || asset.name.contains(&format!("-{arch}-"))
            || asset.name.contains(&format!("_{arch}-")))
        {
          log::debug!(
            "Asset picked asset={} rule=\"Windows {ext} with exact arch match\"",
            asset.name
          );
          return Some(asset.browser_download_url.clone());
        }
      }

      // Look for x86_64 variations if we're looking for x64
      if arch == "x64" {
        for asset in assets {
          if asset.name.to_lowercase().ends_with(&format!(".{ext}"))
            && (asset.name.contains("x86_64") || asset.name.contains("x86-64"))
          {
            log::debug!(
              "Asset picked asset={} rule=\"Windows {ext} with x86_64 variant\"",
              asset.name
            );
            return Some(asset.browser_download_url.clone());
          }
        }
      }

      // Fallback to any Windows file of this type
      for asset in assets {
        if asset.name.to_lowercase().ends_with(&format!(".{ext}"))
          && (asset.name.to_lowercase().contains("windows")
            || asset.name.to_lowercase().contains("win32")
            || asset.name.to_lowercase().contains("win64"))
        {
          log::debug!(
            "Asset picked asset={} rule=\"Windows {ext} fallback\"",
            asset.name
          );
          return Some(asset.browser_download_url.clone());
        }
      }
    }

    None
  }

  #[cfg(target_os = "linux")]
  fn get_linux_download_url(&self, assets: &[AppReleaseAsset], arch: &str) -> Option<String> {
    // Detect installation method to prioritize appropriate formats
    let installation_method = self.detect_linux_installation_method();
    log::debug!("Linux install detected method={installation_method:?}");

    // Priority order based on installation method
    let extensions = match installation_method {
      LinuxInstallationMethod::Deb => vec!["deb", "tar.gz"],
      LinuxInstallationMethod::Rpm => vec!["rpm", "tar.gz"],
      LinuxInstallationMethod::AppImage => {
        // AppImages should not auto-update for safety
        return None;
      }
      LinuxInstallationMethod::Manual | LinuxInstallationMethod::Unknown => {
        vec!["deb", "rpm", "tar.gz"]
      }
    };

    for ext in &extensions {
      // Look for exact architecture match
      for asset in assets {
        let asset_name_lower = asset.name.to_lowercase();
        if asset_name_lower.ends_with(&format!(".{ext}"))
          && (asset.name.contains(&format!("_{arch}.{ext}"))
            || asset.name.contains(&format!("-{arch}.{ext}"))
            || asset.name.contains(&format!("_{arch}_"))
            || asset.name.contains(&format!("-{arch}-"))
            || asset.name.contains(&format!("_{arch}-")))
        {
          log::debug!(
            "Asset picked asset={} rule=\"Linux {ext} with exact arch match\"",
            asset.name
          );
          return Some(asset.browser_download_url.clone());
        }
      }

      // Look for x86_64 variations if we're looking for x64
      if arch == "x64" {
        for asset in assets {
          let asset_name_lower = asset.name.to_lowercase();
          if asset_name_lower.ends_with(&format!(".{ext}"))
            && (asset.name.contains("x86_64")
              || asset.name.contains("x86-64")
              || asset.name.contains("amd64"))
          {
            log::debug!(
              "Asset picked asset={} rule=\"Linux {ext} with x86_64 variant\"",
              asset.name
            );
            return Some(asset.browser_download_url.clone());
          }
        }
      }

      // Look for arm64 variations if we're looking for aarch64
      if arch == "aarch64" {
        for asset in assets {
          let asset_name_lower = asset.name.to_lowercase();
          if asset_name_lower.ends_with(&format!(".{ext}"))
            && (asset.name.contains("arm64") || asset.name.contains("aarch64"))
          {
            log::debug!(
              "Asset picked asset={} rule=\"Linux {ext} with arm64 variant\"",
              asset.name
            );
            return Some(asset.browser_download_url.clone());
          }
        }
      }

      // Fallback to any Linux file of this type
      for asset in assets {
        let asset_name_lower = asset.name.to_lowercase();
        if asset_name_lower.ends_with(&format!(".{ext}"))
          && (asset_name_lower.contains("linux")
            || asset_name_lower.contains("ubuntu")
            || asset_name_lower.contains("debian"))
        {
          log::debug!(
            "Asset picked asset={} rule=\"Linux {ext} fallback\"",
            asset.name
          );
          return Some(asset.browser_download_url.clone());
        }
      }
    }

    None
  }

  /// Name of the checksums asset both release workflows publish.
  const CHECKSUMS_ASSET_NAME: &'static str = "SHA256SUMS.txt";

  fn find_checksums_url(assets: &[AppReleaseAsset]) -> Option<String> {
    assets
      .iter()
      .find(|a| a.name == Self::CHECKSUMS_ASSET_NAME)
      .map(|a| a.browser_download_url.clone())
  }

  /// Fetch the release's SHA256SUMS.txt and return the expected digest for
  /// `filename`. Called BEFORE the (large) asset download so an unverifiable
  /// release is rejected without wasting the transfer. Every failure mode
  /// maps to the UPDATE_CHECKSUMS_UNAVAILABLE code; details go to the log.
  async fn fetch_expected_checksum(
    &self,
    update_info: &AppUpdateInfo,
    filename: &str,
  ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let unavailable = || -> Box<dyn std::error::Error + Send + Sync> {
      serde_json::json!({
        "code": "UPDATE_CHECKSUMS_UNAVAILABLE",
        "params": { "version": update_info.new_version }
      })
      .to_string()
      .into()
    };

    let Some(checksums_url) = update_info.checksums_url.as_deref() else {
      log::warn!(
        "App update checksums missing version={} asset={}",
        update_info.new_version,
        Self::CHECKSUMS_ASSET_NAME
      );
      return Err(unavailable());
    };

    let response = match self
      .client
      .get(checksums_url)
      .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36")
      .send()
      .await
    {
      Ok(response) if response.status().is_success() => response,
      Ok(response) => {
        log::warn!(
          "App update checksums fetch failed version={} status={}",
          update_info.new_version,
          response.status().as_u16()
        );
        return Err(unavailable());
      }
      Err(e) => {
        log::warn!(
          "App update checksums fetch failed version={} err=\"{e}\"",
          update_info.new_version
        );
        return Err(unavailable());
      }
    };

    let checksums_text = match response.text().await {
      Ok(text) => text,
      Err(e) => {
        log::warn!(
          "App update checksums read failed version={} err=\"{e}\"",
          update_info.new_version
        );
        return Err(unavailable());
      }
    };

    let Some(expected) = crate::checksum::find_checksum_for_file(&checksums_text, filename) else {
      log::warn!(
        "App update checksum entry missing file={filename} in={}",
        Self::CHECKSUMS_ASSET_NAME
      );
      return Err(unavailable());
    };
    Ok(expected)
  }

  /// Verify the downloaded update against the expected SHA256SUMS.txt digest
  /// (and GitHub's server-side asset digest when available) before anything
  /// is extracted or installed. A corrupt download is deleted so the next
  /// attempt starts fresh.
  fn verify_update_checksum(
    file_path: &Path,
    filename: &str,
    expected: &str,
    asset_digest: Option<&str>,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let actual = crate::checksum::sha256_file(file_path)?;

    let mut mismatch = !actual.eq_ignore_ascii_case(expected);

    // Cross-check GitHub's server-side digest: SHA256SUMS.txt is computed by
    // re-downloading assets in CI, so this catches corruption in that step.
    if !mismatch {
      if let Some(hex) = asset_digest.and_then(|d| d.strip_prefix("sha256:")) {
        mismatch = !actual.eq_ignore_ascii_case(hex);
      }
    }

    if mismatch {
      log::warn!(
        "App update checksum mismatch file={filename} expected={expected} actual={actual} asset_digest={}",
        asset_digest.unwrap_or("-")
      );
      let _ = fs::remove_file(file_path);
      return Err(
        serde_json::json!({
          "code": "UPDATE_CHECKSUM_MISMATCH",
          "params": { "file": filename }
        })
        .to_string()
        .into(),
      );
    }

    log::debug!("App update checksum verified file={filename} sha256={actual}");
    Ok(())
  }

  /// Where an update is downloaded. A portable copy keeps it on its own drive.
  #[cfg(target_os = "windows")]
  fn download_dir() -> PathBuf {
    if let Some(install_dir) = crate::app_dirs::portable_dir() {
      return crate::portable_update::update_dir(install_dir);
    }
    std::env::temp_dir().join("donut_app_update")
  }

  /// Download the update file without progress tracking (silent download)
  async fn download_update_silent(
    &self,
    download_url: &str,
    dest_dir: &Path,
    filename: &str,
  ) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let file_path = dest_dir.join(filename);

    let response = self
      .client
      .get(download_url)
      .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36")
      .send()
      .await?;

    if !response.status().is_success() {
      return Err(format!("Download failed with status: {}", response.status()).into());
    }

    let raw_file = fs::File::create(&file_path)?;
    let mut file = std::io::BufWriter::with_capacity(8 * 1024 * 1024, raw_file);
    let mut stream = response.bytes_stream();

    use futures_util::StreamExt;
    while let Some(chunk) = stream.next().await {
      let chunk = chunk?;
      file.write_all(&chunk)?;
    }
    std::io::Write::flush(&mut file)?;
    Ok(file_path)
  }

  /// Download and prepare app update (silent download + install + notify)
  pub async fn download_and_prepare_update(
    &self,
    _app_handle: &tauri::AppHandle,
    update_info: &AppUpdateInfo,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let started = std::time::Instant::now();
    let mut stage = "checksums";
    match self.download_and_prepare(update_info, &mut stage).await {
      Ok((asset, bytes, result)) => {
        log::info!(
          "App update ready from={} to={} asset={asset} bytes={bytes} result={result} elapsed_ms={}",
          update_info.current_version,
          update_info.new_version,
          started.elapsed().as_millis()
        );
        crate::whats_new::remember(&update_info.new_version, &update_info.release_notes);
        let _ = events::emit("app-update-ready", update_info.new_version.clone());
        Ok(())
      }
      Err(e) => {
        log::error!(
          "App update failed from={} to={} stage={stage} elapsed_ms={} err=\"{e}\"",
          update_info.current_version,
          update_info.new_version,
          started.elapsed().as_millis()
        );
        Err(e)
      }
    }
  }

  /// Returns the asset name, its size and what was done with it.
  async fn download_and_prepare(
    &self,
    update_info: &AppUpdateInfo,
    stage: &mut &'static str,
  ) -> Result<(String, u64, &'static str), Box<dyn std::error::Error + Send + Sync>> {
    #[cfg(target_os = "windows")]
    let temp_dir = Self::download_dir();
    #[cfg(target_os = "windows")]
    fs::create_dir_all(&temp_dir)?;
    // A new name each time: with a fixed one, another user of the machine could
    // make the folder first and change the file after its checksum was checked.
    #[cfg(not(target_os = "windows"))]
    let download = tempfile::Builder::new()
      .prefix("donut_app_update-")
      .tempdir()?;
    #[cfg(not(target_os = "windows"))]
    let temp_dir = download.path().to_path_buf();

    let filename = update_info
      .download_url
      .split('/')
      .next_back()
      .unwrap_or("update.dmg")
      .to_string();

    // Resolve the expected checksum first so an unverifiable release is
    // rejected before the multi-hundred-MB download, not after.
    let expected_sha256 = self.fetch_expected_checksum(update_info, &filename).await?;

    *stage = "download";
    let download_path = self
      .download_update_silent(&update_info.download_url, &temp_dir, &filename)
      .await?;
    let bytes = fs::metadata(&download_path).map(|m| m.len()).unwrap_or(0);

    *stage = "verify";
    Self::verify_update_checksum(
      &download_path,
      &filename,
      &expected_sha256,
      update_info.asset_digest.as_deref(),
    )?;

    // The swap needs every Donut process gone, so it waits for the restart.
    #[cfg(target_os = "windows")]
    if let Some(install_dir) = crate::app_dirs::portable_dir() {
      *stage = "extract";
      let package = crate::portable_update::stage(&download_path, install_dir).await?;
      let _ = fs::remove_file(&download_path);
      *PENDING_UPDATE.lock().unwrap() = Some(PendingUpdate::Portable(package));
      return Ok((filename, bytes, "portable_deferred_to_restart"));
    }

    *stage = "extract";
    let extracted_app_path = self.extract_update(&download_path, &temp_dir).await?;

    // On Windows, MSI/EXE installers close the running app, so running them now
    // would kill the process before the "Update ready" toast can appear. Instead,
    // defer execution to restart_application() when the user clicks "Restart Now".
    #[cfg(target_os = "windows")]
    {
      let ext = extracted_app_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
      if ext == "msi" || ext == "exe" {
        *PENDING_UPDATE.lock().unwrap() = Some(PendingUpdate::Installer(extracted_app_path));
        return Ok((filename, bytes, "installer_deferred_to_restart"));
      }
      *stage = "install";
      self.install_update(&extracted_app_path).await?;
      let _ = fs::remove_dir_all(&temp_dir);
      Ok((filename, bytes, "installed"))
    }

    #[cfg(not(target_os = "windows"))]
    {
      *stage = "install";
      self.install_update(&extracted_app_path).await?;
      let _ = fs::remove_dir_all(&temp_dir);
      Ok((filename, bytes, "installed"))
    }
  }

  /// Extract the update using the extraction module
  async fn extract_update(
    &self,
    archive_path: &Path,
    dest_dir: &Path,
  ) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let file_name = archive_path
      .file_name()
      .and_then(|name| name.to_str())
      .unwrap_or("");

    // Handle compound extensions like .tar.gz
    if file_name.ends_with(".tar.gz") {
      return self
        .extractor
        .extract_tar_gz(archive_path, dest_dir, None)
        .await;
    }

    let extension = archive_path
      .extension()
      .and_then(|ext| ext.to_str())
      .unwrap_or("");

    match extension {
      "dmg" => {
        #[cfg(target_os = "macos")]
        {
          self
            .extractor
            .extract_dmg(archive_path, dest_dir, None)
            .await
        }
        #[cfg(not(target_os = "macos"))]
        {
          Err("DMG extraction is only supported on macOS".into())
        }
      }
      "msi" => {
        #[cfg(target_os = "windows")]
        {
          // For MSI files on Windows, we need to run the installer
          // MSI files can't be extracted like archives, they need to be executed
          // Return the path to the MSI file itself for installation
          Ok(archive_path.to_path_buf())
        }
        #[cfg(not(target_os = "windows"))]
        {
          Err("MSI installation is only supported on Windows".into())
        }
      }
      "exe" => {
        #[cfg(target_os = "windows")]
        {
          // For exe installers on Windows, return the path for execution
          Ok(archive_path.to_path_buf())
        }
        #[cfg(not(target_os = "windows"))]
        {
          Err("EXE installation is only supported on Windows".into())
        }
      }
      "deb" => {
        #[cfg(target_os = "linux")]
        {
          // For DEB files on Linux, return the path for installation
          Ok(archive_path.to_path_buf())
        }
        #[cfg(not(target_os = "linux"))]
        {
          Err("DEB installation is only supported on Linux".into())
        }
      }
      "rpm" => {
        #[cfg(target_os = "linux")]
        {
          // For RPM files on Linux, return the path for installation
          Ok(archive_path.to_path_buf())
        }
        #[cfg(not(target_os = "linux"))]
        {
          Err("RPM installation is only supported on Linux".into())
        }
      }
      "appimage" => {
        #[cfg(target_os = "linux")]
        {
          // For AppImage files, return the path for installation
          Ok(archive_path.to_path_buf())
        }
        #[cfg(not(target_os = "linux"))]
        {
          Err("AppImage installation is only supported on Linux".into())
        }
      }
      "zip" => {
        self
          .extractor
          .extract_zip(archive_path, dest_dir, None)
          .await
      }
      _ => Err(format!("Unsupported archive format: {extension}").into()),
    }
  }

  /// Install the update by replacing the current app
  async fn install_update(
    &self,
    #[allow(unused_variables)] installer_path: &Path,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    #[cfg(target_os = "macos")]
    {
      // Get the current application bundle path
      let current_app_path = self.get_current_app_path()?;

      // Create a backup of the current app
      let backup_path = current_app_path.with_extension("app.backup");
      if backup_path.exists() {
        fs::remove_dir_all(&backup_path)?;
      }

      // Move current app to backup
      fs::rename(&current_app_path, &backup_path)?;

      // Move new app to current location
      fs::rename(installer_path, &current_app_path)?;

      // Remove the macOS quarantine attribute from the freshly-installed app
      // so Gatekeeper doesn't block its first launch — but only if it's
      // actually present. macOS Sequoia's App Management TCC fires on the
      // modify-class syscall regardless of whether anything is actually
      // modified, so we gate the call behind a read-only `getxattr` check.
      let needs_quarantine_removal = {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let path_c = CString::new(current_app_path.as_os_str().as_bytes()).ok();
        let attr_c = CString::new("com.apple.quarantine").ok();
        match (path_c, attr_c) {
          (Some(p), Some(a)) => {
            // SAFETY: getxattr with a null buffer is a read-only size query.
            let result =
              unsafe { libc::getxattr(p.as_ptr(), a.as_ptr(), std::ptr::null_mut(), 0, 0, 0) };
            result >= 0
          }
          _ => false,
        }
      };
      if needs_quarantine_removal {
        let _ = output_logged(
          Command::new("xattr").args([
            "-dr",
            "com.apple.quarantine",
            current_app_path.to_str().unwrap(),
          ]),
          "clear quarantine on updated app",
        );
      }

      // Clean up backup after successful installation
      let _ = fs::remove_dir_all(&backup_path);

      // Clean up old "Donut Browser.app" if it exists (from before the project rename)
      if let Some(parent_dir) = current_app_path.parent() {
        let old_app_path = parent_dir.join("Donut Browser.app");
        if old_app_path.exists() && old_app_path != current_app_path {
          match fs::remove_dir_all(&old_app_path) {
            Ok(()) => log::info!(
              "Removed pre-rename app bundle path=\"{}\"",
              old_app_path.display()
            ),
            Err(e) => log::warn!(
              "Pre-rename app bundle removal failed path=\"{}\" err=\"{e}\"",
              old_app_path.display()
            ),
          }
        }
      }

      Ok(())
    }

    #[cfg(target_os = "windows")]
    {
      let extension = installer_path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("");

      match extension {
        "msi" => {
          let mut cmd = Command::new("msiexec");
          cmd.args([
            "/i",
            installer_path.to_str().unwrap(),
            "/quiet",
            "/norestart",
            "REBOOT=ReallySuppress",
            "/l*v", // Enable verbose logging
            &format!("{}.log", installer_path.to_str().unwrap()),
          ]);

          use std::os::windows::process::CommandExt;
          const CREATE_NO_WINDOW: u32 = 0x08000000;
          cmd.creation_flags(CREATE_NO_WINDOW);

          let output = output_logged(&mut cmd, "msi update installer")?;

          if !output.status.success() {
            let error_msg = String::from_utf8_lossy(&output.stderr);
            let exit_code = output.status.code().unwrap_or(-1);

            let log_path = format!("{}.log", installer_path.to_str().unwrap());
            let log_content = fs::read_to_string(&log_path).unwrap_or_default();
            let log_tail = log_content
              .chars()
              .rev()
              .take(500)
              .collect::<String>()
              .chars()
              .rev()
              .collect::<String>();
            log::warn!("MSI install log tail code={exit_code} tail={log_tail:?}");

            return Err(
              format!("MSI installation failed (exit code {exit_code}): {error_msg}").into(),
            );
          }
        }
        "exe" => {
          // Try NSIS silent flag first (most common for Tauri)
          let mut success = false;
          let mut last_error = String::new();

          // NSIS installer flags (used by Tauri)
          let nsis_args = vec![
            vec!["/S"],                                             // Standard NSIS silent flag
            vec!["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"], // Inno Setup flags
            vec!["/quiet"],                                         // Generic quiet flag
            vec!["/silent"],                                        // Alternative silent flag
          ];

          for args in nsis_args {
            let purpose = format!("exe update installer args={}", args.join(" "));
            let output = output_logged(Command::new(installer_path).args(&args), &purpose);

            match output {
              Ok(output) if output.status.success() => {
                success = true;
                break;
              }
              Ok(output) => {
                let error_msg = String::from_utf8_lossy(&output.stderr);
                last_error = format!(
                  "Exit code {}: {}",
                  output.status.code().unwrap_or(-1),
                  error_msg
                );
              }
              Err(e) => {
                last_error = format!("Failed to execute installer: {e}");
              }
            }
          }

          if !success {
            return Err(
              format!(
                "EXE installation failed after trying multiple methods. Last error: {last_error}"
              )
              .into(),
            );
          }
        }
        "zip" => {
          // Handle ZIP files by extracting and replacing the current executable
          let temp_extract_dir = installer_path.parent().unwrap().join("extracted");
          fs::create_dir_all(&temp_extract_dir)?;

          // Extract ZIP file
          let extracted_path = self
            .extractor
            .extract_zip(installer_path, &temp_extract_dir, None)
            .await?;

          // Find the executable in the extracted files
          let current_exe = self.get_current_app_path()?;
          let current_exe_name = current_exe.file_name().unwrap();

          // Look for the new executable
          let new_exe_path =
            if extracted_path.is_file() && extracted_path.file_name() == Some(current_exe_name) {
              extracted_path
            } else {
              // Search in extracted directory
              let mut found_exe = None;
              if let Ok(entries) = fs::read_dir(&extracted_path) {
                for entry in entries.flatten() {
                  let path = entry.path();
                  if path.file_name() == Some(current_exe_name) {
                    found_exe = Some(path);
                    break;
                  }
                }
              }
              found_exe.ok_or("Could not find executable in ZIP file")?
            };

          // Create backup of current executable
          let backup_path = current_exe.with_extension("exe.backup");
          if backup_path.exists() {
            fs::remove_file(&backup_path)?;
          }
          fs::copy(&current_exe, &backup_path)?;

          // Replace current executable
          fs::copy(&new_exe_path, &current_exe)?;

          // Clean up
          let _ = fs::remove_dir_all(&temp_extract_dir);
        }
        _ => {
          return Err(format!("Unsupported installer format: {extension}").into());
        }
      }

      Ok(())
    }

    #[cfg(target_os = "linux")]
    {
      let file_name = installer_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");

      // Handle compound extensions like .tar.gz
      if file_name.ends_with(".tar.gz") {
        return self.install_linux_tarball(installer_path).await;
      }

      let extension = installer_path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("");

      match extension {
        "deb" => self.install_linux_deb(installer_path).await,
        "rpm" => self.install_linux_rpm(installer_path).await,
        "appimage" => self.install_linux_appimage(installer_path).await,
        _ => Err(format!("Unsupported Linux installer format: {extension}").into()),
      }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
      Err("Auto-update installation not supported on this platform".into())
    }
  }

  /// Install Linux DEB package
  #[cfg(target_os = "linux")]
  async fn install_linux_deb(
    &self,
    deb_path: &Path,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    Self::install_linux_package_with_privileges(deb_path, "dpkg", "-i")
  }

  /// Install Linux RPM package
  #[cfg(target_os = "linux")]
  async fn install_linux_rpm(
    &self,
    rpm_path: &Path,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    Self::install_linux_package_with_privileges(rpm_path, "rpm", "-Uvh")
  }

  /// Install a Linux package with privilege escalation, using a fallback chain:
  /// 1. pkexec (graphical PolicyKit prompt — most common on desktop Linux)
  /// 2. zenity/kdialog password dialog → sudo -S (graphical sudo experience)
  /// 3. sudo (terminal fallback — works in TTY sessions)
  #[cfg(target_os = "linux")]
  fn install_linux_package_with_privileges(
    pkg_path: &Path,
    install_cmd: &str,
    install_arg: &str,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let pkg = pkg_path.to_str().unwrap_or_default();

    // 1. Try pkexec (graphical PolicyKit prompt)
    if let Ok(status) = status_logged(
      Command::new("pkexec").args([install_cmd, install_arg, pkg]),
      &format!("{install_cmd} update package via pkexec"),
    ) {
      if status.success() {
        return Ok(());
      }
    }

    // 2. Try graphical password dialog → sudo -S
    if let Some(password) = Self::get_password_graphically() {
      if Self::install_with_sudo_stdin(pkg_path, &password, install_cmd, install_arg) {
        return Ok(());
      }
    }

    // 3. Terminal sudo fallback
    if let Ok(status) = status_logged(
      Command::new("sudo").args([install_cmd, install_arg, pkg]),
      &format!("{install_cmd} update package via sudo"),
    ) {
      if status.success() {
        return Ok(());
      }
    }

    Err(format!("Failed to install {pkg} — all privilege escalation methods failed").into())
  }

  /// Try zenity then kdialog to get a password graphically.
  #[cfg(target_os = "linux")]
  fn get_password_graphically() -> Option<String> {
    // Try zenity
    if let Ok(output) = Command::new("zenity")
      .args([
        "--password",
        "--title=Authentication Required",
        "--text=Enter your password to install the update:",
      ])
      .output()
    {
      if output.status.success() {
        let pw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !pw.is_empty() {
          return Some(pw);
        }
      }
    }

    // Fall back to kdialog
    if let Ok(output) = Command::new("kdialog")
      .args(["--password", "Enter your password to install the update:"])
      .output()
    {
      if output.status.success() {
        let pw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !pw.is_empty() {
          return Some(pw);
        }
      }
    }

    None
  }

  /// Pipe a password to `sudo -S <install_cmd> <install_arg> <pkg>`.
  #[cfg(target_os = "linux")]
  fn install_with_sudo_stdin(
    pkg_path: &Path,
    password: &str,
    install_cmd: &str,
    install_arg: &str,
  ) -> bool {
    use std::io::Write;

    let child = Command::new("sudo")
      .args([
        "-S",
        install_cmd,
        install_arg,
        pkg_path.to_str().unwrap_or_default(),
      ])
      .stdin(std::process::Stdio::piped())
      .stdout(std::process::Stdio::piped())
      .stderr(std::process::Stdio::piped())
      .spawn();

    match child {
      Ok(mut child) => {
        let pid = child.id();
        log::info!(
          "Process spawned pid={pid} purpose=\"{install_cmd} update package via sudo -S\""
        );
        if let Some(mut stdin) = child.stdin.take() {
          let _ = writeln!(stdin, "{password}");
        }
        let status = child.wait();
        log::info!(
          "Process exited pid={pid} purpose=\"{install_cmd} update package via sudo -S\" code={}",
          status.as_ref().map_or("wait_failed".to_string(), exit_code)
        );
        status.map(|s| s.success()).unwrap_or(false)
      }
      Err(_) => false,
    }
  }

  /// Install Linux AppImage
  #[cfg(target_os = "linux")]
  async fn install_linux_appimage(
    &self,
    appimage_path: &Path,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // This function should not be called for AppImages since we disable auto-updates for them
    // But if it somehow gets called, we'll handle it safely

    if !self.is_running_from_appimage() {
      return Err("AppImage installation attempted but not running from AppImage".into());
    }

    let current_exe = self.get_current_app_path()?;

    // Detect if we're running from an AppImage using multiple methods
    let current_appimage = if let Ok(appimage_env) = std::env::var("APPIMAGE") {
      PathBuf::from(appimage_env)
    } else {
      // Fallback: use current executable path
      current_exe.clone()
    };

    // Create backup
    let backup_path = current_appimage.with_extension("appimage.backup");
    if backup_path.exists() {
      fs::remove_file(&backup_path)?;
    }
    fs::copy(&current_appimage, &backup_path)?;

    // Make new AppImage executable
    let _ = output_logged(
      Command::new("chmod").args(["+x", appimage_path.to_str().unwrap()]),
      "chmod updated AppImage",
    );

    // Replace the AppImage
    fs::copy(appimage_path, &current_appimage)?;
    Ok(())
  }

  /// Install Linux tarball
  #[cfg(target_os = "linux")]
  async fn install_linux_tarball(
    &self,
    tarball_path: &Path,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let current_exe = self.get_current_app_path()?;
    let temp_extract_dir = tarball_path.parent().unwrap().join("extracted");
    fs::create_dir_all(&temp_extract_dir)?;

    // Extract tarball
    let extracted_path = self
      .extractor
      .extract_tar_gz(tarball_path, &temp_extract_dir, None)
      .await?;

    // Find the executable in the extracted files
    let current_exe_name = current_exe.file_name().unwrap();
    let new_exe_path =
      if extracted_path.is_file() && extracted_path.file_name() == Some(current_exe_name) {
        extracted_path
      } else {
        // Search in extracted directory
        let mut found_exe = None;
        if let Ok(entries) = fs::read_dir(&extracted_path) {
          for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name() == Some(current_exe_name) {
              found_exe = Some(path);
              break;
            }
            // Also check subdirectories
            if path.is_dir() {
              if let Ok(sub_entries) = fs::read_dir(&path) {
                for sub_entry in sub_entries.flatten() {
                  let sub_path = sub_entry.path();
                  if sub_path.file_name() == Some(current_exe_name) {
                    found_exe = Some(sub_path);
                    break;
                  }
                }
              }
            }
          }
        }
        found_exe.ok_or("Could not find executable in tarball")?
      };

    // Create backup of current executable
    let backup_path = current_exe.with_extension("backup");
    if backup_path.exists() {
      fs::remove_file(&backup_path)?;
    }
    fs::copy(&current_exe, &backup_path)?;

    // Replace current executable
    fs::copy(&new_exe_path, &current_exe)?;

    // Make sure it's executable
    let _ = output_logged(
      Command::new("chmod").args(["+x", current_exe.to_str().unwrap()]),
      "chmod updated binary",
    );

    // Clean up
    let _ = fs::remove_dir_all(&temp_extract_dir);
    Ok(())
  }

  /// Get the current application bundle path
  fn get_current_app_path(&self) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    #[cfg(target_os = "macos")]
    {
      // Get the current executable path
      let exe_path = std::env::current_exe()?;

      // Navigate up to find the .app bundle
      let mut current = exe_path.as_path();
      while let Some(parent) = current.parent() {
        if parent.extension().is_some_and(|ext| ext == "app") {
          return Ok(parent.to_path_buf());
        }
        current = parent;
      }

      Err("Could not find application bundle".into())
    }

    #[cfg(target_os = "windows")]
    {
      // On Windows, just return the current executable path
      std::env::current_exe().map_err(|e| e.into())
    }

    #[cfg(target_os = "linux")]
    {
      // On Linux, return the current executable path
      std::env::current_exe().map_err(|e| e.into())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
      Err("Platform not supported".into())
    }
  }

  #[cfg(any(target_os = "windows", test))]
  async fn prepare_windows_installer() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let profiles = match crate::profile::ProfileManager::instance().list_profiles() {
      Ok(profiles) => profiles,
      Err(e) => {
        log::error!("App update preparation failed step=list_profiles err=\"{e}\"");
        return Err(
          serde_json::json!({
            "code": "UPDATE_PREPARATION_FAILED"
          })
          .to_string()
          .into(),
        );
      }
    };

    let has_running_profiles = profiles.into_iter().any(|profile| {
      profile
        .process_id
        .is_some_and(|pid| pid != 0 && crate::proxy_storage::is_process_running(pid))
    });
    if has_running_profiles {
      return Err(
        serde_json::json!({
          "code": "UPDATE_PROFILES_RUNNING"
        })
        .to_string()
        .into(),
      );
    }

    let proxy_configs = crate::proxy_storage::list_proxy_configs();
    let vpn_configs = crate::vpn_worker_storage::list_vpn_worker_configs();
    let mut worker_pids: Vec<u32> = proxy_configs
      .iter()
      .filter_map(|config| config.pid)
      .chain(vpn_configs.iter().filter_map(|config| config.pid))
      .collect();
    worker_pids.sort_unstable();
    worker_pids.dedup();

    let proxy_ids: Vec<String> = proxy_configs.into_iter().map(|config| config.id).collect();
    let vpn_ids: Vec<String> = vpn_configs.into_iter().map(|config| config.id).collect();

    let stop_proxies = futures_util::future::join_all(proxy_ids.iter().map(|id| async move {
      crate::proxy_runner::stop_proxy_process(id)
        .await
        .map_err(|error| error.to_string())
    }));
    let stop_vpns = futures_util::future::join_all(vpn_ids.iter().map(|id| async move {
      crate::vpn_worker_runner::stop_vpn_worker(id)
        .await
        .map_err(|error| error.to_string())
    }));
    let (proxy_results, vpn_results) = tokio::join!(stop_proxies, stop_vpns);

    for result in proxy_results.into_iter().chain(vpn_results) {
      if let Err(e) = result {
        log::warn!("Worker stop before app update failed err=\"{e}\"");
      }
    }

    for _ in 0..20 {
      if worker_pids
        .iter()
        .all(|pid| !crate::proxy_storage::is_process_running(*pid))
      {
        return Ok(());
      }
      tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    }

    let remaining: Vec<u32> = worker_pids
      .into_iter()
      .filter(|pid| crate::proxy_storage::is_process_running(*pid))
      .collect();
    log::error!("App update aborted: workers still running pids={remaining:?}");
    Err(
      serde_json::json!({
        "code": "UPDATE_PREPARATION_FAILED"
      })
      .to_string()
      .into(),
    )
  }

  /// Moves the staged portable update into place once no Donut process runs
  /// from the old files. On failure the current version stays.
  #[cfg(target_os = "windows")]
  async fn install_portable_update(
    package: &Path,
    exe: &Path,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    Self::prepare_windows_installer().await?;
    let started = std::time::Instant::now();
    let (Some(install_dir), Some(exe_name)) = (exe.parent(), exe.file_name()) else {
      return Err("The portable executable has no folder".into());
    };
    let package = package.to_path_buf();
    let install_dir = install_dir.to_path_buf();
    let exe_name = exe_name.to_os_string();
    let applied = tokio::task::spawn_blocking(move || {
      crate::portable_update::apply(&package, &install_dir, &exe_name)
    })
    .await?;
    match applied {
      Ok(files) => {
        log::info!(
          "Portable update installed files={files} elapsed_ms={}",
          started.elapsed().as_millis()
        );
        Ok(())
      }
      Err(e) => {
        log::error!("Portable update failed, current version kept err=\"{e}\"");
        Err(
          serde_json::json!({ "code": "PORTABLE_UPDATE_FAILED" })
            .to_string()
            .into(),
        )
      }
    }
  }

  /// Starts `app_path` once this process has exited, from a detached script.
  #[cfg(target_os = "windows")]
  fn relaunch_after_exit(app_path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let current_pid = std::process::id();
    let script_path = std::env::temp_dir().join("donut_restart.bat");
    let script_content = format!(
      "@echo off\n\
       :w\n\
       tasklist /fi \"PID eq {current_pid}\" 2>nul | find \"{current_pid}\" >nul && (timeout /t 1 /nobreak >nul & goto w)\n\
       timeout /t 1 /nobreak >nul\n\
       start \"\" \"{app}\"\n\
       del \"%~f0\"\n",
      app = app_path.to_str().unwrap(),
    );
    fs::write(&script_path, script_content)?;

    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let child = Command::new("cmd")
      .args(["/C", script_path.to_str().unwrap()])
      .creation_flags(CREATE_NO_WINDOW)
      .spawn()?;
    log::info!(
      "Process spawned pid={} purpose=\"relaunch after exit\" waits_for_pid={current_pid}",
      child.id()
    );
    Ok(())
  }

  /// Starts `app_path` once process `pid` has exited. The script is an argument:
  /// as a file in the temp folder, another user could change it before it runs.
  #[cfg(unix)]
  fn relaunch_after_exit(pid: u32, app_path: &Path) -> Command {
    const SCRIPT: &str = if cfg!(target_os = "macos") {
      r#"while kill -0 "$1" 2>/dev/null; do sleep 0.5; done; sleep 1; open "$2""#
    } else {
      r#"while kill -0 "$1" 2>/dev/null; do sleep 0.5; done; sleep 1; "$2" &"#
    };
    let mut command = Command::new("sh");
    command
      .args(["-c", SCRIPT, "donut-restart", &pid.to_string()])
      .arg(app_path);
    command
  }

  /// Restart the application
  async fn restart_application(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    #[cfg(target_os = "macos")]
    {
      let app_path = self.get_current_app_path()?;
      let current_pid = std::process::id();

      let mut cmd = Self::relaunch_after_exit(current_pid, &app_path);

      // Detach the process completely
      use std::os::unix::process::CommandExt;
      cmd.process_group(0);

      let child = cmd.spawn()?;
      log::info!(
        "Process spawned pid={} purpose=\"relaunch after exit\" waits_for_pid={current_pid}",
        child.id()
      );

      // Give the script a moment to start
      tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

      // Exit the current process
      std::process::exit(0);
    }

    #[cfg(target_os = "windows")]
    {
      use std::ffi::OsStr;
      use std::os::windows::ffi::OsStrExt;

      let pending = PENDING_UPDATE.lock().unwrap().take();

      if let Some(PendingUpdate::Portable(package)) = pending {
        // Read before the swap gives the running file another name.
        let exe = std::env::current_exe()?;
        if let Err(e) = Self::install_portable_update(&package, &exe).await {
          *PENDING_UPDATE.lock().unwrap() = Some(PendingUpdate::Portable(package));
          return Err(e);
        }
        Self::relaunch_after_exit(&exe)?;
      } else if let Some(PendingUpdate::Installer(installer_path)) = pending {
        if let Err(e) = Self::prepare_windows_installer().await {
          *PENDING_UPDATE.lock().unwrap() = Some(PendingUpdate::Installer(installer_path));
          return Err(e);
        }

        // Use ShellExecuteW to run the installer directly — no batch script,
        // no cmd.exe console window. The NSIS/MSI installer handles killing the
        // old process and restarting the app natively (via /UPDATE and
        // AUTOLAUNCHAPP flags).
        let ext = installer_path
          .extension()
          .and_then(|e| e.to_str())
          .unwrap_or("")
          .to_lowercase();

        let (file, parameters) = match ext.as_str() {
          "exe" => {
            // NSIS installer: /S for silent, /UPDATE tells it this is an update
            let file = installer_path.as_os_str().to_os_string();
            let params = std::ffi::OsString::from("/S /UPDATE");
            (file, params)
          }
          "msi" => {
            // MSI: run msiexec.exe with the package
            let msiexec = std::env::var("SYSTEMROOT")
              .map(|p| format!("{p}\\System32\\msiexec.exe"))
              .unwrap_or_else(|_| "msiexec.exe".to_string());
            let file = std::ffi::OsString::from(msiexec);
            let params = std::ffi::OsString::from(format!(
              "/i {} /quiet /norestart /promptrestart AUTOLAUNCHAPP=True",
              installer_path
                .to_str()
                .map(|p| format!("\"{p}\""))
                .unwrap_or_default()
            ));
            (file, params)
          }
          _ => {
            return Err("Unsupported Windows installer format for restart".into());
          }
        };

        fn encode_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
          s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
        }

        let file_w = encode_wide(&file);
        let params_w = encode_wide(&parameters);

        // Take the binding from the `windows` crate rather than writing the
        // declaration here. A hand-written one is what put the wrong width on
        // `SendMessageTimeoutA`'s out-parameter in `default_browser.rs`, and
        // that killed the process on every click of "Set as default browser".
        // No compiler and no lint can see such a mistake. The generated binding
        // cannot drift from the real ABI, so there is nothing to get wrong.
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let result = unsafe {
          ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(file_w.as_ptr()),
            PCWSTR(params_w.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
          )
        };

        // ShellExecuteW reports success as a value above 32. Anything at or
        // below that is an error code wearing a handle's type. Read it as a
        // signed value: the old `as usize` turned every negative code into a
        // very large number, which read as success.
        let code = result.0 as isize;
        if code <= 32 {
          return Err(format!("ShellExecuteW failed with code {code}").into());
        }
        log::info!(
          "Update installer launched via ShellExecuteW file={:?} params={:?}; exiting so it can replace the app",
          file,
          parameters
        );
      } else {
        Self::relaunch_after_exit(&self.get_current_app_path()?)?;
      }

      tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
      std::process::exit(0);
    }

    #[cfg(target_os = "linux")]
    {
      let app_path = self.get_current_app_path()?;
      let current_pid = std::process::id();

      let mut cmd = Self::relaunch_after_exit(current_pid, &app_path);

      // Detach the process completely
      use std::os::unix::process::CommandExt;
      cmd.process_group(0);

      let child = cmd.spawn()?;
      log::info!(
        "Process spawned pid={} purpose=\"relaunch after exit\" waits_for_pid={current_pid}",
        child.id()
      );

      // Give the script a moment to start
      tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

      // Exit the current process
      std::process::exit(0);
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
      Err("Application restart not supported on this platform".into())
    }
  }
}

// Tauri commands

#[tauri::command]
pub async fn check_for_app_updates() -> Result<Option<AppUpdateInfo>, String> {
  #[cfg(feature = "e2e")]
  if crate::e2e_automation_enabled()
    && std::env::var_os("DONUT_E2E_DISABLE_STARTUP_NETWORK").is_some()
  {
    log::debug!("App update check skipped reason=e2e");
    return Ok(None);
  }

  let updater = AppAutoUpdater::instance();
  updater
    .check_for_updates()
    .await
    .map(with_install_policy)
    .map_err(|e| format!("Failed to check for app updates: {e}"))
}

/// Every install hears about a new version, also a portable one and one with
/// automatic updates off; only how it installs differs.
fn with_install_policy(update: Option<AppUpdateInfo>) -> Option<AppUpdateInfo> {
  // The disable_auto_updates setting controls app self-updates only.
  let auto_updates_disabled = crate::settings_manager::SettingsManager::instance()
    .load_settings()
    .map(|s| s.disable_auto_updates)
    .unwrap_or(false);
  // Releases ship a portable ZIP for Windows only. Anywhere else a `.portable`
  // copy would lose its marker to the installer.
  let replaced_by_hand = crate::app_dirs::is_portable() && !cfg!(target_os = "windows");
  update.map(|info| info.with_install_policy(replaced_by_hand, auto_updates_disabled))
}

#[tauri::command]
pub async fn download_and_prepare_app_update(
  app_handle: tauri::AppHandle,
  update_info: AppUpdateInfo,
) -> Result<(), String> {
  let updater = AppAutoUpdater::instance();
  updater
    .download_and_prepare_update(&app_handle, &update_info)
    .await
    .map_err(|e| {
      let msg = e.to_string();
      // Structured error codes (`{"code": ...}`) must reach the frontend
      // unwrapped so translateBackendError can resolve them.
      if msg.starts_with('{') {
        msg
      } else {
        format!("Failed to download and prepare app update: {msg}")
      }
    })
}

#[tauri::command]
pub async fn restart_application() -> Result<(), String> {
  let updater = AppAutoUpdater::instance();
  updater
    .restart_application()
    .await
    .map_err(|e| crate::wrap_backend_error(e, "Failed to restart application"))
}

#[tauri::command]
pub async fn check_for_app_updates_manual() -> Result<Option<AppUpdateInfo>, String> {
  #[cfg(feature = "e2e")]
  if crate::e2e_automation_enabled()
    && std::env::var_os("DONUT_E2E_DISABLE_STARTUP_NETWORK").is_some()
  {
    log::debug!("App update check skipped reason=e2e manual=true");
    return Ok(None);
  }

  let updater = AppAutoUpdater::instance();
  updater
    .check(true)
    .await
    .map(with_install_policy)
    .map_err(|e| format!("Failed to check for app updates: {e}"))
}

// Global singleton instance
static APP_AUTO_UPDATER: std::sync::LazyLock<AppAutoUpdater> =
  std::sync::LazyLock::new(AppAutoUpdater::new);
static APP_UPDATE_CHECK_STREAK: crate::log_streak::Streak =
  crate::log_streak::Streak::new(module_path!(), "App update check");
/// One source failing while the other answers; keyed by source.
static APP_UPDATE_SOURCE_STREAK: crate::log_streak::KeyedStreak =
  crate::log_streak::KeyedStreak::new(module_path!(), "App update source");
/// `<latest> <result>` of the previous check, so an unchanged outcome logs at debug.
static APP_UPDATE_LAST_OUTCOME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// When the periodic check runs next; any check, also one the window asked
/// for, moves it.
static NEXT_CHECK_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

fn schedule_next_check(after: std::time::Duration) {
  if let Ok(mut next) = NEXT_CHECK_AT.lock() {
    *next = Some(std::time::Instant::now() + after);
  }
}

/// Every release the sources listed, once, newest first. When both list a
/// release, the copy that already carries SHA256SUMS.txt wins, so the source
/// that saw it first is not held back by the other.
fn merge_releases(lists: impl IntoIterator<Item = Vec<AppRelease>>) -> Vec<AppRelease> {
  let mut merged: Vec<AppRelease> = Vec::new();
  for release in lists.into_iter().flatten() {
    match merged.iter_mut().find(|r| r.tag_name == release.tag_name) {
      Some(known) => {
        let has_sums = |r: &AppRelease| AppAutoUpdater::find_checksums_url(&r.assets).is_some();
        if !has_sums(known) && has_sums(&release) {
          *known = release;
        }
      }
      None => merged.push(release),
    }
  }
  // RFC 3339 times of one format sort as text.
  merged.sort_by(|a, b| b.published_at.cmp(&a.published_at));
  merged
}

/// Checks for an update once an hour, or sooner after a check that found
/// the newest release not ready yet or reached no source, and tells the
/// window about an update it finds. The window's own check at startup
/// counts, so the two do not ask twice.
pub async fn run_periodic_checks() {
  const TICK: std::time::Duration = std::time::Duration::from_secs(60);
  // The window checks at startup; this check runs only if it has not.
  schedule_next_check(std::time::Duration::from_secs(2 * 60));
  loop {
    tokio::time::sleep(TICK).await;
    let due = NEXT_CHECK_AT
      .lock()
      .map(|next| next.is_none_or(|at| std::time::Instant::now() >= at))
      .unwrap_or(true);
    if !due {
      continue;
    }
    // Moves the schedule itself; the line after a failure is the check's.
    if let Ok(Some(update_info)) = check_for_app_updates().await {
      if let Err(e) = events::emit("app-update-available", &update_info) {
        log::error!("Emit app-update-available failed err=\"{e}\"");
      }
    }
  }
}

fn exit_code(status: &std::process::ExitStatus) -> String {
  status
    .code()
    .map_or_else(|| "signal".to_string(), |code| code.to_string())
}

/// `Command::output`, with the spawn and the exit logged by pid.
fn output_logged(cmd: &mut Command, purpose: &str) -> std::io::Result<std::process::Output> {
  let started = std::time::Instant::now();
  let child = cmd
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped())
    .spawn()?;
  let pid = child.id();
  log::info!("Process spawned pid={pid} purpose=\"{purpose}\"");
  let output = child.wait_with_output()?;
  log::info!(
    "Process exited pid={pid} purpose=\"{purpose}\" code={} elapsed_ms={}",
    exit_code(&output.status),
    started.elapsed().as_millis()
  );
  Ok(output)
}

/// `Command::status`, with the spawn and the exit logged by pid.
#[cfg(target_os = "linux")]
fn status_logged(cmd: &mut Command, purpose: &str) -> std::io::Result<std::process::ExitStatus> {
  let started = std::time::Instant::now();
  let mut child = cmd.spawn()?;
  let pid = child.id();
  log::info!("Process spawned pid={pid} purpose=\"{purpose}\"");
  let status = child.wait()?;
  log::info!(
    "Process exited pid={pid} purpose=\"{purpose}\" code={} elapsed_ms={}",
    exit_code(&status),
    started.elapsed().as_millis()
  );
  Ok(status)
}

/// A downloaded Windows update that runs at "Restart now".
#[cfg(target_os = "windows")]
enum PendingUpdate {
  /// An NSIS or MSI installer.
  Installer(PathBuf),
  /// The unpacked files of the portable ZIP.
  Portable(PathBuf),
}

#[cfg(target_os = "windows")]
static PENDING_UPDATE: std::sync::Mutex<Option<PendingUpdate>> = std::sync::Mutex::new(None);

/// The CPU names in the Windows assets this copy takes, best first. An x64
/// Donut on an ARM PC moves to the ARM64 build, and keeps getting x64 updates
/// from a release that has none. An ARM64 Donut never goes back to emulation.
#[cfg(any(target_os = "windows", test))]
fn windows_asset_archs(native_arch: &str, emulated: bool) -> &'static [&'static str] {
  match (native_arch, emulated) {
    ("arm64", true) => &["arm64", "x64"],
    ("arm64", false) => &["arm64"],
    _ => &["x64"],
  }
}

/// The newest release with a file for this copy. A release can go out without
/// one system when its build failed. It has its checksums by then, so one
/// without them is still being built and is waited for. When no release has a
/// file, as for an AppImage, the newest one is still worth telling about.
fn newest_for_this_system<'a>(
  releases: &[&'a AppRelease],
  has_file: impl Fn(&[AppReleaseAsset]) -> bool,
) -> Option<&'a AppRelease> {
  releases
    .iter()
    .find(|release| {
      has_file(&release.assets) || AppAutoUpdater::find_checksums_url(&release.assets).is_none()
    })
    .or(releases.first())
    .copied()
}

/// Whether an emulated x64 copy should install the release it already has once
/// more, now as the ARM64 build.
fn moves_to_native_build(emulated: bool, current_version: &str, release: &AppRelease) -> bool {
  emulated
    && release.tag_name == current_version
    && release.assets.iter().any(|asset| {
      asset.name.ends_with("_arm64-setup.exe") || asset.name.ends_with("_arm64-portable.zip")
    })
}

/// The commit date of a nightly tag without its `nightly-` prefix
/// (`2026-12-08-8928ee8`), when it has one.
fn nightly_date(tag: &str) -> Option<&str> {
  let date = tag.get(..10)?;
  let digits_and_dashes = date.bytes().enumerate().all(|(i, b)| {
    if i == 4 || i == 7 {
      b == b'-'
    } else {
      b.is_ascii_digit()
    }
  });
  digits_and_dashes.then_some(date)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_is_nightly_build() {
    // This will depend on whether STABLE_RELEASE is set during test compilation
    let is_nightly = AppAutoUpdater::is_nightly_build();
    log::info!("Is nightly build: {is_nightly}");

    // The result should be true for test builds since STABLE_RELEASE is not set
    // unless the test is run in a stable release environment
    assert!(is_nightly || option_env!("STABLE_RELEASE").is_some());
  }

  #[test]
  fn test_version_comparison() {
    let updater = AppAutoUpdater::instance();

    // Test semantic version comparison
    assert!(updater.is_version_newer("v1.1.0", "v1.0.0"));
    assert!(updater.is_version_newer("v2.0.0", "v1.9.9"));
    assert!(updater.is_version_newer("v1.0.1", "v1.0.0"));
    assert!(!updater.is_version_newer("v1.0.0", "v1.0.0"));
    assert!(!updater.is_version_newer("v1.0.0", "v1.0.1"));
  }

  #[test]
  fn test_parse_semver() {
    let updater = AppAutoUpdater::instance();

    assert_eq!(updater.parse_semver("v1.2.3"), (1, 2, 3));
    assert_eq!(updater.parse_semver("1.2.3"), (1, 2, 3));
    assert_eq!(updater.parse_semver("v2.0.0"), (2, 0, 0));
    assert_eq!(updater.parse_semver("0.1.0"), (0, 1, 0));
  }

  #[test]
  fn test_should_update_stable() {
    let updater = AppAutoUpdater::instance();

    // Stable version updates
    assert!(updater.should_update("v1.0.0", "v1.1.0", false));
    assert!(updater.should_update("v1.0.0", "v2.0.0", false));
    assert!(!updater.should_update("v1.1.0", "v1.0.0", false));
    assert!(!updater.should_update("v1.0.0", "v1.0.0", false));
  }

  #[test]
  fn test_should_update_nightly() {
    let updater = AppAutoUpdater::instance();

    // Nightly version updates
    assert!(updater.should_update("nightly-abc123", "nightly-def456", true));
    assert!(!updater.should_update("nightly-abc123", "nightly-abc123", true));

    // Upgrade from stable to nightly
    assert!(updater.should_update("v1.0.0", "nightly-abc123", true));

    // A nightly of an older commit never replaces a newer build.
    assert!(!updater.should_update(
      "nightly-2026-12-08-8928ee8",
      "nightly-2026-12-06-13fcd8b",
      true
    ));
    assert!(updater.should_update(
      "nightly-2026-12-06-13fcd8b",
      "nightly-2026-12-08-8928ee8",
      true
    ));
    // Two nightlies of one day cannot be ordered by their tags.
    assert!(updater.should_update(
      "nightly-2026-12-08-8928ee8",
      "nightly-2026-12-08-1234567",
      true
    ));

    // Don't upgrade dev, ever
    assert!(!updater.should_update("dev-0.1.0", "nightly-xyz987", false));
    assert!(!updater.should_update("dev-0.1.0", "nightly-xyz987", true));
    assert!(!updater.should_update("dev-0.1.0", "v1.2.3", false));
  }

  #[test]
  fn test_should_update_edge_cases() {
    let updater = AppAutoUpdater::instance();

    // Test with different nightly formats
    assert!(updater.should_update("nightly-abc123", "nightly-def456", true));
    assert!(!updater.should_update("nightly-abc123", "nightly-abc123", true));

    // Test stable version edge cases
    assert!(updater.should_update("v0.9.9", "v1.0.0", false));
    assert!(!updater.should_update("v1.0.0", "v0.9.9", false));
    assert!(!updater.should_update("v1.0.0", "v1.0.0", false));

    // Test version without 'v' prefix
    assert!(updater.should_update("0.9.9", "v1.0.0", false));
    assert!(updater.should_update("v0.9.9", "1.0.0", false));
  }

  #[test]
  fn test_extract_update_uses_extractor() {
    // This test verifies that the extract_update method properly uses the Extractor
    // We can't run the actual extraction in unit tests without real DMG files,
    // but we can verify the method signature and basic logic
    let updater = AppAutoUpdater::instance();

    // Test that unsupported formats would be rejected
    let temp_dir = std::env::temp_dir();
    let unsupported_file = temp_dir.join("test.rar");

    // Create a mock runtime to test the logic
    let rt = tokio::runtime::Runtime::new().expect("Failed to create tokio runtime");

    // This would fail because .rar is not supported, which proves
    // our method is using the Extractor logic
    let result = rt.block_on(async { updater.extract_update(&unsupported_file, &temp_dir).await });

    // Should fail with unsupported format error
    assert!(result.is_err(), "Unsupported format should return error");
    let error_msg = result.expect_err("Should have error").to_string();
    assert!(
      error_msg.contains("Unsupported archive format: rar")
        || error_msg.contains("unknown")
        || error_msg.contains("unsupported"),
      "Error should mention unsupported format, got: {error_msg}"
    );
  }

  #[test]
  fn test_find_checksums_url() {
    let assets = vec![
      AppReleaseAsset {
        name: "Donut_0.29.0_x64.dmg".to_string(),
        browser_download_url: "https://example.com/x64.dmg".to_string(),
        size: 1,
        digest: None,
      },
      AppReleaseAsset {
        name: "SHA256SUMS.txt".to_string(),
        browser_download_url: "https://example.com/SHA256SUMS.txt".to_string(),
        size: 1,
        digest: None,
      },
    ];
    assert_eq!(
      AppAutoUpdater::find_checksums_url(&assets).as_deref(),
      Some("https://example.com/SHA256SUMS.txt")
    );
    assert_eq!(AppAutoUpdater::find_checksums_url(&assets[..1]), None);
  }

  #[test]
  fn test_release_asset_digest_is_optional_in_api_json() {
    // Assets uploaded before GitHub started computing digests omit the field.
    let without: AppReleaseAsset = serde_json::from_str(
      r#"{"name": "a.dmg", "browser_download_url": "https://example.com/a.dmg", "size": 5}"#,
    )
    .expect("asset without digest should deserialize");
    assert_eq!(without.digest, None);

    let with: AppReleaseAsset = serde_json::from_str(
      r#"{"name": "a.dmg", "browser_download_url": "https://example.com/a.dmg", "size": 5, "digest": "sha256:ab12"}"#,
    )
    .expect("asset with digest should deserialize");
    assert_eq!(with.digest.as_deref(), Some("sha256:ab12"));
  }

  #[test]
  fn test_windows_installer_hook_protects_sidecar_replacement() {
    let _ = AppAutoUpdater::prepare_windows_installer;

    let config: serde_json::Value =
      serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    assert_eq!(
      config["bundle"]["windows"]["nsis"]["installerHooks"].as_str(),
      Some("installer-hooks.nsh")
    );

    let hooks = include_str!("../installer-hooks.nsh");
    assert!(hooks.contains("NSIS_HOOK_PREINSTALL"));
    assert!(hooks.contains("IfFileExists \"$INSTDIR\\donut-proxy.exe\""));
    assert!(hooks.contains("taskkill.exe"));
    assert!(hooks.contains("donut-proxy.exe"));
    assert!(hooks.contains("Delete \"$INSTDIR\\donut-proxy.exe\""));
  }

  #[test]
  fn test_windows_installer_preparation_future_is_send() {
    fn assert_send<T: Send>(_: T) {}

    assert_send(AppAutoUpdater::prepare_windows_installer());
  }

  #[test]
  fn windows_on_arm_moves_to_the_arm64_build_and_never_back() {
    let assets = |names: &[&str]| -> Vec<AppReleaseAsset> {
      names
        .iter()
        .map(|name| AppReleaseAsset {
          name: name.to_string(),
          browser_download_url: format!("https://example.invalid/{name}"),
          size: 1,
          digest: None,
        })
        .collect()
    };
    let pick = |assets: &[AppReleaseAsset], native: &str, emulated: bool| {
      windows_asset_archs(native, emulated)
        .iter()
        .find_map(|arch| crate::portable_update::asset_url(assets, arch))
    };
    let both = assets(&[
      "Donut_0.38.0_x64-portable.zip",
      "Donut_0.38.0_arm64-portable.zip",
    ]);
    for emulated in [true, false] {
      assert_eq!(
        pick(&both, "arm64", emulated).as_deref(),
        Some("https://example.invalid/Donut_0.38.0_arm64-portable.zip")
      );
    }
    assert_eq!(
      pick(&both, "x64", false).as_deref(),
      Some("https://example.invalid/Donut_0.38.0_x64-portable.zip")
    );
    let x64_only = assets(&["Donut_0.37.3_x64-portable.zip"]);
    assert_eq!(
      pick(&x64_only, "arm64", true).as_deref(),
      Some("https://example.invalid/Donut_0.37.3_x64-portable.zip")
    );
    assert_eq!(pick(&x64_only, "arm64", false), None);
    let arm64_only = assets(&["Donut_0.38.0_arm64-portable.zip"]);
    assert_eq!(pick(&arm64_only, "x64", false), None);
  }

  #[test]
  fn an_emulated_copy_takes_its_own_release_again_as_arm64() {
    let release = |names: &[&str]| AppRelease {
      assets: names
        .iter()
        .map(|name| AppReleaseAsset {
          name: name.to_string(),
          browser_download_url: String::new(),
          size: 1,
          digest: None,
        })
        .collect(),
      ..listed("v0.39.0", "2027-01-10T00:00:00Z", true)
    };
    let both = release(&["Donut_0.39.0_x64-setup.exe", "Donut_0.39.0_arm64-setup.exe"]);
    assert!(moves_to_native_build(true, "v0.39.0", &both));
    assert!(!moves_to_native_build(false, "v0.39.0", &both));
    assert!(!moves_to_native_build(true, "v0.40.0", &both));
    let x64_only = release(&["Donut_0.39.0_x64-setup.exe"]);
    assert!(!moves_to_native_build(true, "v0.39.0", &x64_only));
  }

  #[test]
  fn a_release_without_this_system_is_passed_over() {
    let day = "2027-01-10T00:00:00Z";
    let without = AppRelease {
      assets: listed("v0.40.0", day, true)
        .assets
        .into_iter()
        .filter(|asset| asset.name == AppAutoUpdater::CHECKSUMS_ASSET_NAME)
        .collect(),
      ..listed("v0.40.0", day, true)
    };
    let with = listed("v0.39.0", day, true);
    let has_file =
      |assets: &[AppReleaseAsset]| assets.iter().any(|asset| asset.name.ends_with(".dmg"));
    let pick = |releases: &[&AppRelease]| {
      newest_for_this_system(releases, has_file).map(|release| release.tag_name.clone())
    };
    assert_eq!(pick(&[&without, &with]).as_deref(), Some("v0.39.0"));

    let building = AppRelease {
      assets: Vec::new(),
      ..listed("v0.41.0", day, false)
    };
    assert_eq!(pick(&[&building, &with]).as_deref(), Some("v0.41.0"));
    assert_eq!(pick(&[&without]).as_deref(), Some("v0.40.0"));
    assert_eq!(pick(&[]), None);
  }

  #[test]
  fn test_platform_specific_download_urls() {
    let updater = AppAutoUpdater::instance();

    // Create comprehensive assets for all platforms
    let all_assets = vec![
      // macOS assets
      AppReleaseAsset {
        name: "Donut.Browser_0.1.0_aarch64.dmg".to_string(),
        browser_download_url: "https://example.com/aarch64.dmg".to_string(),
        size: 12345,
        digest: None,
      },
      AppReleaseAsset {
        name: "Donut.Browser_0.1.0_x64.dmg".to_string(),
        browser_download_url: "https://example.com/x64.dmg".to_string(),
        size: 12345,
        digest: None,
      },
      // Windows assets (NSIS naming: _ARCH-setup.exe)
      AppReleaseAsset {
        name: "Donut_0.1.0_x64-setup.exe".to_string(),
        browser_download_url: "https://example.com/x64-setup.exe".to_string(),
        size: 12345,
        digest: None,
      },
      AppReleaseAsset {
        name: "Donut_0.1.0_arm64-setup.exe".to_string(),
        browser_download_url: "https://example.com/arm64-setup.exe".to_string(),
        size: 12345,
        digest: None,
      },
      // Linux assets
      AppReleaseAsset {
        name: "donutbrowser_0.1.0_amd64.deb".to_string(),
        browser_download_url: "https://example.com/amd64.deb".to_string(),
        size: 12345,
        digest: None,
      },
      AppReleaseAsset {
        name: "donutbrowser-0.1.0-1.x86_64.rpm".to_string(),
        browser_download_url: "https://example.com/x86_64.rpm".to_string(),
        size: 12345,
        digest: None,
      },
      AppReleaseAsset {
        name: "Donut.Browser-0.1.0-x86_64.AppImage".to_string(),
        browser_download_url: "https://example.com/x86_64.AppImage".to_string(),
        size: 12345,
        digest: None,
      },
    ];

    // Test that the method returns a URL for the current platform
    let url = updater.get_download_url_for_platform(&all_assets);
    assert!(
      url.is_some(),
      "Should find a suitable download URL for current platform"
    );

    // Test platform-specific behavior
    #[cfg(target_os = "macos")]
    {
      let url = url.unwrap();
      assert!(url.contains(".dmg"), "macOS should prefer DMG files");
    }

    #[cfg(target_os = "windows")]
    {
      let url = url.unwrap();
      assert!(
        url.contains(".msi") || url.contains(".exe") || url.contains(".zip"),
        "Windows should prefer MSI, EXE, or ZIP files"
      );
    }

    #[cfg(target_os = "linux")]
    {
      let url = url.unwrap();
      assert!(
        url.contains(".deb")
          || url.contains(".rpm")
          || url.contains(".appimage")
          || url.contains(".tar.gz"),
        "Linux should prefer DEB, RPM, AppImage, or TAR.GZ files"
      );
    }
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn the_app_starts_again_once_the_old_process_is_gone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Donut \"$(false)\" app");
    let started = dir.path().join("started");
    std::fs::write(&app, format!("#!/bin/sh\ntouch '{}'\n", started.display())).unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut old = Command::new("sleep").arg("60").spawn().unwrap();
    let mut relaunch = AppAutoUpdater::relaunch_after_exit(old.id(), &app)
      .spawn()
      .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(!started.exists(), "the old process still runs");
    old.kill().unwrap();
    old.wait().unwrap();
    assert!(relaunch.wait().unwrap().success());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !started.exists() && std::time::Instant::now() < deadline {
      std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(started.exists());
  }

  #[test]
  fn test_supported_file_extensions() {
    let updater = AppAutoUpdater::instance();
    let temp_dir = std::env::temp_dir();
    let rt = tokio::runtime::Runtime::new().unwrap();

    // Test that all supported extensions are handled
    let supported_extensions = ["dmg", "msi", "exe", "deb", "rpm", "appimage", "zip"];

    for ext in &supported_extensions {
      let test_file = temp_dir.join(format!("test.{ext}"));
      let result = rt.block_on(async { updater.extract_update(&test_file, &temp_dir).await });

      // The result should either succeed or fail with a platform-specific error,
      // but not with "Unsupported archive format"
      if let Err(e) = result {
        let error_msg = e.to_string();
        assert!(
          !error_msg.contains("Unsupported archive format"),
          "Extension {ext} should be supported but got: {error_msg}"
        );
      }
    }

    // Test tar.gz compound extension
    let tar_gz_file = temp_dir.join("test.tar.gz");
    let result = rt.block_on(async { updater.extract_update(&tar_gz_file, &temp_dir).await });

    if let Err(e) = result {
      let error_msg = e.to_string();
      assert!(
        !error_msg.contains("Unsupported archive format"),
        "tar.gz should be supported but got: {error_msg}"
      );
    }
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn test_appimage_detection() {
    let updater = AppAutoUpdater::instance();

    // Test that AppImage detection works with various scenarios
    // Note: These tests can't fully simulate AppImage environment without actual AppImage

    // Test that the method exists and doesn't panic
    let _is_appimage = updater.is_running_from_appimage();

    // Test installation method detection
    let _method = updater.detect_linux_installation_method();
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn test_appimage_auto_update_disabled() {
    let updater = AppAutoUpdater::instance();

    // Create mock assets including AppImage
    let assets = vec![
      AppReleaseAsset {
        name: "donutbrowser_0.1.0_amd64.deb".to_string(),
        browser_download_url: "https://example.com/amd64.deb".to_string(),
        size: 12345,
        digest: None,
      },
      AppReleaseAsset {
        name: "Donut.Browser-0.1.0-x86_64.AppImage".to_string(),
        browser_download_url: "https://example.com/x86_64.AppImage".to_string(),
        size: 12345,
        digest: None,
      },
    ];

    // If we're running from AppImage, should return None (disabled)
    // If not, should return a suitable download URL
    let url = updater.get_download_url_for_platform(&assets);

    // The test should pass regardless of whether we're in AppImage or not
    // If in AppImage: url should be None
    // If not in AppImage: url should be Some(...)
    if updater.is_running_from_appimage() {
      assert!(
        url.is_none(),
        "Auto-updates should be disabled for AppImages"
      );
    } else {
      // Should find a suitable non-AppImage download
      if let Some(url_str) = url {
        assert!(
          !url_str.contains("AppImage"),
          "Should not select AppImage when not running from AppImage"
        );
      }
    }
  }

  #[test]
  fn test_appimage_detection_logic() {
    let updater = AppAutoUpdater::instance();

    // Test that the get_download_url_for_platform method properly handles AppImage detection
    // This test can run on all platforms

    // Create comprehensive assets for all platforms including AppImage
    let all_assets = vec![
      // macOS assets
      AppReleaseAsset {
        name: "Donut.Browser_0.1.0_aarch64.dmg".to_string(),
        browser_download_url: "https://example.com/aarch64.dmg".to_string(),
        size: 12345,
        digest: None,
      },
      // Windows assets
      AppReleaseAsset {
        name: "Donut.Browser_0.1.0_x64.msi".to_string(),
        browser_download_url: "https://example.com/x64.msi".to_string(),
        size: 12345,
        digest: None,
      },
      AppReleaseAsset {
        name: "Donut.Browser_0.1.0_arm64.msi".to_string(),
        browser_download_url: "https://example.com/arm64.msi".to_string(),
        size: 12345,
        digest: None,
      },
      // Linux assets
      AppReleaseAsset {
        name: "donutbrowser_0.1.0_amd64.deb".to_string(),
        browser_download_url: "https://example.com/amd64.deb".to_string(),
        size: 12345,
        digest: None,
      },
      AppReleaseAsset {
        name: "Donut.Browser-0.1.0-x86_64.AppImage".to_string(),
        browser_download_url: "https://example.com/x86_64.AppImage".to_string(),
        size: 12345,
        digest: None,
      },
    ];

    // Test that the method returns a URL for the current platform
    let url = updater.get_download_url_for_platform(&all_assets);

    // On non-Linux platforms, should always return a URL
    #[cfg(not(target_os = "linux"))]
    {
      assert!(
        url.is_some(),
        "Should find a suitable download URL for non-Linux platforms"
      );
      let url_str = url.unwrap();
      assert!(
        !url_str.contains("AppImage"),
        "Non-Linux platforms should not get AppImage downloads"
      );
    }

    // On Linux platforms, behavior depends on AppImage detection
    #[cfg(target_os = "linux")]
    {
      // The URL might be None if AppImage is detected, or Some if not
      // This is expected behavior based on our implementation
      if let Some(url_str) = url {
        // If we get a URL, it should not be an AppImage
        assert!(
          !url_str.contains("AppImage"),
          "Should not select AppImage format"
        );
      }
      // If url is None, it means AppImage was detected and auto-updates are disabled
    }
  }

  #[test]
  #[cfg(target_os = "linux")]
  fn test_repo_detection_returns_bool() {
    // These just verify the functions run without panicking.
    // Actual values depend on the host system configuration.
    let _deb = AppAutoUpdater::is_deb_repo_configured();
    let _rpm = AppAutoUpdater::is_rpm_repo_configured();
  }

  fn update_info(manual_update_required: bool) -> AppUpdateInfo {
    AppUpdateInfo {
      current_version: "v0.34.0".to_string(),
      new_version: "v0.35.0".to_string(),
      release_notes: String::new(),
      download_url: "https://example.invalid/Donut.msi".to_string(),
      is_nightly: false,
      published_at: String::new(),
      manual_update_required,
      release_page_url: None,
      repo_update: false,
      checksums_url: None,
      asset_digest: None,
      auto_install: !manual_update_required,
    }
  }

  #[test]
  fn an_installed_app_with_automatic_updates_installs_by_itself() {
    let info = update_info(false).with_install_policy(false, false);
    assert!(info.auto_install);
    assert!(!info.manual_update_required);
  }

  #[test]
  fn automatic_updates_off_still_reports_the_update_and_waits() {
    let info = update_info(false).with_install_policy(false, true);
    assert!(!info.auto_install);
    assert!(!info.manual_update_required);
    assert_eq!(info.new_version, "v0.35.0");
  }

  #[test]
  fn a_copy_replaced_by_hand_is_told_to_download() {
    for disabled in [false, true] {
      let info = update_info(false).with_install_policy(true, disabled);
      assert!(info.manual_update_required);
      assert!(!info.auto_install);
    }
  }

  #[test]
  fn a_manual_update_never_installs_by_itself() {
    let info = update_info(true).with_install_policy(false, false);
    assert!(!info.auto_install);
  }

  fn listed(tag: &str, published_at: &str, with_sums: bool) -> AppRelease {
    let mut assets = vec![AppReleaseAsset {
      name: "Donut_aarch64.dmg".to_string(),
      browser_download_url: format!("https://example.com/{tag}/Donut_aarch64.dmg"),
      size: 1,
      digest: None,
    }];
    if with_sums {
      assets.push(AppReleaseAsset {
        name: "SHA256SUMS.txt".to_string(),
        browser_download_url: format!("https://example.com/{tag}/SHA256SUMS.txt"),
        size: 1,
        digest: None,
      });
    }
    AppRelease {
      tag_name: tag.to_string(),
      name: tag.to_string(),
      body: String::new(),
      published_at: published_at.to_string(),
      prerelease: tag.starts_with("nightly-"),
      assets,
    }
  }

  #[test]
  fn releases_from_both_sources_are_merged_newest_first() {
    let github = vec![
      listed("v0.35.2", "2026-10-24T10:00:00Z", false),
      listed("v0.35.1", "2026-10-23T04:39:59Z", true),
    ];
    let donut = vec![
      listed("nightly-2026-10-24-abc1234", "2026-10-24T12:00:00Z", true),
      listed("v0.35.2", "2026-10-24T10:00:00Z", true),
    ];
    let merged = merge_releases([github, donut]);
    let tags: Vec<&str> = merged.iter().map(|r| r.tag_name.as_str()).collect();
    assert_eq!(tags, ["nightly-2026-10-24-abc1234", "v0.35.2", "v0.35.1"]);
    // The source that already lists SHA256SUMS.txt wins for v0.35.2.
    assert!(AppAutoUpdater::find_checksums_url(&merged[1].assets).is_some());
  }

  #[test]
  fn a_release_github_lists_without_notes_still_parses() {
    let json = r#"{"tag_name":"v0.35.2","name":null,"body":null,"published_at":null,"prerelease":false,"assets":[]}"#;
    let release: AppRelease = serde_json::from_str(json).unwrap();
    assert_eq!(release.tag_name, "v0.35.2");
    assert!(release.body.is_empty() && release.name.is_empty());
  }
}
