use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ProxySettings {
  pub proxy_type: String,
  pub host: String,
  pub port: u16,
  pub username: Option<String>,
  pub password: Option<String>,
  /// The share link of a `vless`, `vmess`, `trojan` or `hysteria2` proxy. It
  /// holds the whole server configuration; the name predates the other three.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub vless_uri: Option<String>,
}

/// The browser engines a profile can run on. Both are Chromium underneath:
/// the profile directory layout, `--user-data-dir`, the DevTools protocol and
/// the process model are the same, so process discovery, stop and CDP work the
/// same way for either. Everything Wayfern adds on top (its fingerprint
/// identity, terms, token and generation allowance) belongs to Wayfern alone.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum BrowserType {
  Wayfern,
  /// Open-source Chromium: a snapshot build from the public
  /// `chromium-browser-snapshots` bucket, or a Chromium the user installed.
  Chromium,
}

impl BrowserType {
  pub const ALL: [BrowserType; 2] = [BrowserType::Wayfern, BrowserType::Chromium];

  pub fn as_str(&self) -> &'static str {
    match self {
      BrowserType::Wayfern => "wayfern",
      BrowserType::Chromium => "chromium",
    }
  }

  /// Brand name for user-facing strings. `as_str` is the internal id and is
  /// the wrong thing to put in a message the user reads.
  pub fn display_name(&self) -> &'static str {
    match self {
      BrowserType::Wayfern => "Wayfern",
      BrowserType::Chromium => "Chromium",
    }
  }

  pub fn from_str(s: &str) -> Result<Self, String> {
    match s {
      "wayfern" => Ok(BrowserType::Wayfern),
      "chromium" => Ok(BrowserType::Chromium),
      _ => Err(format!("Unknown browser type: {s}")),
    }
  }

  /// Whether the app moves this engine's profiles to newer installed builds
  /// and removes builds no profile uses. Wayfern has one current build and the
  /// app follows it. A Chromium install is the user's choice: a snapshot
  /// revision they installed, or a Chromium already on the machine, so it is
  /// never swapped or deleted behind their back.
  pub fn auto_updates_profiles(&self) -> bool {
    matches!(self, BrowserType::Wayfern)
  }
}

/// `BrowserType::auto_updates_profiles` for a stored browser id. An id this
/// build does not know (a removed browser's leftovers) is cleaned up as before.
pub fn engine_auto_updates(browser: &str) -> bool {
  BrowserType::from_str(browser).map_or(true, |engine| engine.auto_updates_profiles())
}

/// Whether profiles of `browser` run as a Chromium-family process this app
/// starts with `--user-data-dir` and a DevTools port, which is what process
/// discovery, stop and CDP rely on.
pub fn is_chromium_family(browser: &str) -> bool {
  BrowserType::from_str(browser).is_ok()
}

#[allow(dead_code)]
pub trait Browser: Send + Sync {
  fn get_executable_path(&self, install_dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>>;
  fn is_version_downloaded(&self, version: &str, binaries_dir: &Path) -> bool;
  fn prepare_executable(&self, executable_path: &Path) -> Result<(), Box<dyn std::error::Error>>;
}

// Platform-specific modules
#[cfg(target_os = "macos")]
mod macos {
  use super::*;

  pub fn get_wayfern_executable_path(
    install_dir: &Path,
  ) -> Result<PathBuf, Box<dyn std::error::Error>> {
    // Newer builds ship as Wayfern.app; older ones as Chromium.app. Either way,
    // find the .app bundle in the version directory.
    let app_path = std::fs::read_dir(install_dir)?
      .filter_map(Result::ok)
      .find(|entry| entry.path().extension().is_some_and(|ext| ext == "app"))
      .ok_or("Wayfern app not found")?;

    // Construct the browser executable path
    let mut executable_dir = app_path.path();
    executable_dir.push("Contents");
    executable_dir.push("MacOS");

    // Find the main executable inside Contents/MacOS. The renamed builds name it
    // `Wayfern`; older Chromium-named builds name it `Chromium`. Helper binaries
    // such as `chrome_crashpad_handler` contain neither token and are skipped.
    let executable_path = std::fs::read_dir(&executable_dir)?
      .filter_map(Result::ok)
      .find(|entry| {
        let binding = entry.file_name();
        let name = binding.to_string_lossy();
        name.contains("Wayfern") || name.contains("Chromium")
      })
      .map(|entry| entry.path())
      .ok_or("No Wayfern executable found in MacOS directory")?;

    Ok(executable_path)
  }

  pub fn is_wayfern_version_downloaded(install_dir: &Path) -> bool {
    // On macOS, check for the .app bundle (Wayfern.app or legacy Chromium.app)
    if let Ok(entries) = std::fs::read_dir(install_dir) {
      for entry in entries.flatten() {
        if entry.path().extension().is_some_and(|ext| ext == "app") {
          return true;
        }
      }
    }
    false
  }

  #[allow(dead_code)]
  pub fn prepare_executable(_executable_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    // On macOS, no special preparation needed
    Ok(())
  }
}

#[cfg(target_os = "linux")]
mod linux {
  use super::*;
  use std::os::unix::fs::PermissionsExt;

  /// Candidate paths for the Wayfern executable on Linux, in priority order.
  /// Newer builds ship the binary named `wayfern`; the `chromium`/`chrome` names
  /// are retained as fallbacks so versions extracted before the rename still
  /// launch. Each name is probed at the version root and in the subdirectory
  /// layouts the archive may unpack into.
  fn wayfern_executable_candidates(install_dir: &Path) -> Vec<PathBuf> {
    const NAMES: [&str; 3] = ["wayfern", "chromium", "chrome"];
    let dirs = [
      install_dir.to_path_buf(),
      install_dir.join("wayfern"),
      install_dir.join("wayfern-linux"),
      install_dir.join("chrome-linux"),
    ];
    dirs
      .iter()
      .flat_map(|dir| NAMES.iter().map(move |name| dir.join(name)))
      .collect()
  }

  pub fn get_wayfern_executable_path(
    install_dir: &Path,
  ) -> Result<PathBuf, Box<dyn std::error::Error>> {
    for executable_path in wayfern_executable_candidates(install_dir) {
      if executable_path.exists() && executable_path.is_file() {
        return Ok(executable_path);
      }
    }

    Err(format!("Wayfern executable not found in {}", install_dir.display()).into())
  }

  pub fn is_wayfern_version_downloaded(install_dir: &Path) -> bool {
    wayfern_executable_candidates(install_dir)
      .iter()
      .any(|exe_path| exe_path.exists() && exe_path.is_file())
  }

  #[allow(dead_code)]
  pub fn prepare_executable(executable_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    // On Linux, ensure the executable has proper permissions

    let metadata = std::fs::metadata(executable_path)?;
    let mut permissions = metadata.permissions();

    // Add execute permissions for owner, group, and others
    let mode = permissions.mode();
    permissions.set_mode(mode | 0o755);

    std::fs::set_permissions(executable_path, permissions)?;

    log::debug!("Execute permission set path={}", executable_path.display());
    Ok(())
  }
}

#[cfg(target_os = "windows")]
mod windows {
  use super::*;

  /// Candidate paths for the Wayfern executable on Windows, in priority order.
  /// Newer builds ship `wayfern.exe`; the `chromium.exe`/`chrome.exe` names are
  /// retained as fallbacks so versions extracted before the rename still launch.
  /// Each name is probed at the version root and in the subdirectory layouts the
  /// archive may unpack into.
  fn wayfern_executable_candidates(install_dir: &Path) -> Vec<PathBuf> {
    const NAMES: [&str; 3] = ["wayfern.exe", "chromium.exe", "chrome.exe"];
    let dirs = [
      install_dir.to_path_buf(),
      install_dir.join("bin"),
      install_dir.join("wayfern"),
      install_dir.join("wayfern-win"),
      install_dir.join("chrome-win"),
    ];
    dirs
      .iter()
      .flat_map(|dir| NAMES.iter().map(move |name| dir.join(name)))
      .collect()
  }

  /// Whether `path` is an .exe whose name looks like the browser (Wayfern or a
  /// legacy Chromium-named build). Guards against archives wrongly given a
  /// `*.exe` name by requiring a valid PE header.
  fn is_wayfern_exe(path: &Path) -> bool {
    if path.extension().is_none_or(|ext| ext != "exe") || !is_pe_executable(path) {
      return false;
    }
    let name = path
      .file_stem()
      .unwrap_or_default()
      .to_string_lossy()
      .to_lowercase();
    name.contains("wayfern") || name.contains("chromium") || name.contains("chrome")
  }

  pub fn get_wayfern_executable_path(
    install_dir: &Path,
  ) -> Result<PathBuf, Box<dyn std::error::Error>> {
    for path in wayfern_executable_candidates(install_dir) {
      if path.exists() && path.is_file() {
        return Ok(path);
      }
    }

    // Look for any .exe file that might be the browser
    if let Ok(entries) = std::fs::read_dir(install_dir) {
      for entry in entries.flatten() {
        let path = entry.path();
        if is_wayfern_exe(&path) {
          return Ok(path);
        }
      }
    }

    Err("Wayfern executable not found in Windows installation directory".into())
  }

  pub fn is_wayfern_version_downloaded(install_dir: &Path) -> bool {
    if wayfern_executable_candidates(install_dir)
      .iter()
      .any(|exe_path| exe_path.exists() && exe_path.is_file() && has_sibling_dll(exe_path))
    {
      return true;
    }

    // Check for any .exe file that looks like the browser
    if let Ok(entries) = std::fs::read_dir(install_dir) {
      for entry in entries.flatten() {
        let path = entry.path();
        if is_wayfern_exe(&path) && has_sibling_dll(&path) {
          return true;
        }
      }
    }

    false
  }

  #[allow(dead_code)]
  pub fn prepare_executable(_executable_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    // On Windows, no special preparation needed
    Ok(())
  }
}

pub struct WayfernBrowser;

impl WayfernBrowser {
  pub fn new() -> Self {
    Self
  }
}

impl Browser for WayfernBrowser {
  fn get_executable_path(&self, install_dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    return macos::get_wayfern_executable_path(install_dir);

    #[cfg(target_os = "linux")]
    return linux::get_wayfern_executable_path(install_dir);

    #[cfg(target_os = "windows")]
    return windows::get_wayfern_executable_path(install_dir);

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    Err("Unsupported platform".into())
  }

  fn is_version_downloaded(&self, version: &str, binaries_dir: &Path) -> bool {
    let install_dir = binaries_dir.join("wayfern").join(version);
    if install_dir.join(INSTALLING_MARKER).exists() {
      return false;
    }

    #[cfg(target_os = "macos")]
    let has_browser = macos::is_wayfern_version_downloaded(&install_dir);
    #[cfg(target_os = "linux")]
    let has_browser = linux::is_wayfern_version_downloaded(&install_dir);
    #[cfg(target_os = "windows")]
    let has_browser = windows::is_wayfern_version_downloaded(&install_dir);
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    let has_browser = false;

    // Every build this app starts ships its font packs. An install without
    // them lost them partway and shows no text in the scripts they cover.
    has_browser
      && (!crate::wayfern_manager::is_supported_version(version)
        || self
          .get_executable_path(&install_dir)
          .is_ok_and(|executable| has_font_packs(&executable)))
  }

  fn prepare_executable(&self, executable_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    return macos::prepare_executable(executable_path);

    #[cfg(target_os = "linux")]
    return linux::prepare_executable(executable_path);

    #[cfg(target_os = "windows")]
    return windows::prepare_executable(executable_path);

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    Err("Unsupported platform".into())
  }
}

/// Open-source Chromium. A version is either a snapshot revision (all digits,
/// unpacked under `binaries/chromium/<revision>/`) or a Chromium on this
/// machine registered by path (`local-<id>`), whose version folder holds only
/// the install record that names the executable.
pub struct ChromiumBrowser;

impl ChromiumBrowser {
  pub fn new() -> Self {
    Self
  }
}

impl Browser for ChromiumBrowser {
  fn get_executable_path(&self, install_dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    crate::engines::chromium_executable_in(install_dir).map_err(Into::into)
  }

  fn is_version_downloaded(&self, version: &str, binaries_dir: &Path) -> bool {
    let install_dir = binaries_dir.join("chromium").join(version);
    if install_dir.join(INSTALLING_MARKER).exists() {
      return false;
    }
    self
      .get_executable_path(&install_dir)
      .is_ok_and(|executable| executable.is_file())
  }

  fn prepare_executable(&self, executable_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    return linux::prepare_executable(executable_path);

    #[cfg(not(target_os = "linux"))]
    {
      let _ = executable_path;
      Ok(())
    }
  }
}

pub struct BrowserFactory;

impl BrowserFactory {
  fn new() -> Self {
    Self
  }

  pub fn instance() -> &'static BrowserFactory {
    &BROWSER_FACTORY
  }

  pub fn create_browser(&self, browser_type: BrowserType) -> Box<dyn Browser> {
    match browser_type {
      BrowserType::Wayfern => Box::new(WayfernBrowser::new()),
      BrowserType::Chromium => Box::new(ChromiumBrowser::new()),
    }
  }
}

/// Donut writes this file into a version folder before it unpacks a download
/// there, and removes it when every file is in place. A folder that has it
/// never counts as installed: its unpacking failed or stopped.
pub const INSTALLING_MARKER: &str = ".donut-installing";

/// Whether Wayfern's font packs are beside `executable`, or in the framework
/// Resources of its macOS app bundle, and the folder is not empty.
fn has_font_packs(executable: &Path) -> bool {
  let not_empty =
    |dir: &Path| std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some());
  let Some(dir) = executable.parent() else {
    return false;
  };
  if cfg!(target_os = "macos") {
    // Wayfern.app/Contents/MacOS/Wayfern ->
    // Wayfern.app/Contents/Frameworks/*.framework/Versions/*/Resources/wayfern_fonts
    let Some(contents) = dir.parent() else {
      return false;
    };
    let Ok(frameworks) = std::fs::read_dir(contents.join("Frameworks")) else {
      return false;
    };
    frameworks.flatten().any(|framework| {
      std::fs::read_dir(framework.path().join("Versions")).is_ok_and(|versions| {
        versions
          .flatten()
          .any(|version| not_empty(&version.path().join("Resources").join("wayfern_fonts")))
      })
    })
  } else {
    not_empty(&dir.join("wayfern_fonts"))
  }
}

/// Whether the directory holding `exe_path` also contains at least one `.dll`.
///
/// A Chromium build on Windows cannot start without its sibling libraries
/// (`chrome.dll` and friends) and its `.manifest`; a lone `.exe` is a gutted
/// install, and launching it fails inside the Windows loader with os error
/// 14001 (`ERROR_SXS_CANT_GEN_ACTCTX`, "side-by-side configuration is
/// incorrect"). Treating such a directory as downloaded is what made that state
/// permanent: the registry rescan re-added it as a healthy install, so no
/// re-download was ever offered. The check is scoped to the executable's own
/// directory because the payload may sit at the version root or in a `bin/`,
/// `wayfern/`, `wayfern-win/` or `chrome-win/` subdirectory.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn has_sibling_dll(exe_path: &Path) -> bool {
  let Some(dir) = exe_path.parent() else {
    return false;
  };
  let Ok(entries) = std::fs::read_dir(dir) else {
    return false;
  };
  entries.flatten().any(|entry| {
    entry
      .path()
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
  })
}

/// Check if a file is a valid PE executable by reading its magic bytes (MZ).
/// Returns false for archive files (.zip starts with PK, etc.) that were
/// incorrectly named with a .exe extension.
#[cfg(target_os = "windows")]
fn is_pe_executable(path: &Path) -> bool {
  use std::io::Read;
  let Ok(mut file) = std::fs::File::open(path) else {
    return false;
  };
  let mut magic = [0u8; 2];
  if file.read_exact(&mut magic).is_err() {
    return false;
  }
  magic == [0x4D, 0x5A] // MZ
}

// Factory function to create browser instances (kept for backward compatibility)
pub fn create_browser(browser_type: BrowserType) -> Box<dyn Browser> {
  BrowserFactory::instance().create_browser(browser_type)
}

// Add GithubRelease and GithubAsset structs to browser.rs if they don't already exist
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GithubRelease {
  pub tag_name: String,
  #[serde(default)]
  pub name: String,
  pub assets: Vec<GithubAsset>,
  #[serde(default)]
  pub published_at: String,
  #[serde(default)]
  pub is_nightly: bool,
  #[serde(default)]
  pub prerelease: bool,
  #[serde(default)]
  pub draft: bool,
  #[serde(default)]
  pub body: Option<String>,
  #[serde(default)]
  pub html_url: Option<String>,
  #[serde(default)]
  pub id: Option<u64>,
  #[serde(default)]
  pub node_id: Option<String>,
  #[serde(default)]
  pub target_commitish: Option<String>,
  #[serde(default)]
  pub created_at: Option<String>,
  #[serde(default)]
  pub tarball_url: Option<String>,
  #[serde(default)]
  pub zipball_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GithubAsset {
  pub name: String,
  pub browser_download_url: String,
  #[serde(default)]
  pub size: u64,
  #[serde(default)]
  pub download_count: Option<u64>,
  #[serde(default)]
  pub id: Option<u64>,
  #[serde(default)]
  pub node_id: Option<String>,
  #[serde(default)]
  pub label: Option<String>,
  #[serde(default)]
  pub content_type: Option<String>,
  #[serde(default)]
  pub state: Option<String>,
  #[serde(default)]
  pub created_at: Option<String>,
  #[serde(default)]
  pub updated_at: Option<String>,
}

// Global singleton instance
static BROWSER_FACTORY: std::sync::LazyLock<BrowserFactory> =
  std::sync::LazyLock::new(BrowserFactory::new);

#[cfg(test)]
mod tests {
  use super::*;

  #[cfg(target_os = "macos")]
  #[test]
  fn test_wayfern_named_app_bundle_is_found() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let install_dir = temp.path();

    // New release layout: Wayfern.app/Contents/MacOS/Wayfern
    let macos_dir = install_dir
      .join("Wayfern.app")
      .join("Contents")
      .join("MacOS");
    std::fs::create_dir_all(&macos_dir).unwrap();
    std::fs::File::create(macos_dir.join("Wayfern")).unwrap();
    // Helper binaries in the same dir must not be picked as the main executable.
    std::fs::File::create(macos_dir.join("chrome_crashpad_handler")).unwrap();

    let exe = WayfernBrowser::new()
      .get_executable_path(install_dir)
      .expect("Wayfern executable should be found");
    assert_eq!(exe.file_name().unwrap().to_str().unwrap(), "Wayfern");
  }

  #[cfg(target_os = "macos")]
  #[test]
  fn test_legacy_chromium_app_bundle_still_found() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let install_dir = temp.path();

    // Builds extracted before the rename keep the Chromium.app layout.
    let macos_dir = install_dir
      .join("Chromium.app")
      .join("Contents")
      .join("MacOS");
    std::fs::create_dir_all(&macos_dir).unwrap();
    std::fs::File::create(macos_dir.join("Chromium")).unwrap();

    let exe = WayfernBrowser::new()
      .get_executable_path(install_dir)
      .expect("legacy Chromium executable should still be found");
    assert_eq!(exe.file_name().unwrap().to_str().unwrap(), "Chromium");
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn test_wayfern_linux_executable_preferred_over_legacy() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let install_dir = temp.path();

    // Both the new `wayfern` and a legacy `chrome` are present; wayfern wins.
    std::fs::File::create(install_dir.join("chrome")).unwrap();
    std::fs::File::create(install_dir.join("wayfern")).unwrap();

    let exe = WayfernBrowser::new()
      .get_executable_path(install_dir)
      .expect("Wayfern executable should be found");
    assert_eq!(exe.file_name().unwrap().to_str().unwrap(), "wayfern");
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn test_wayfern_linux_subdir_layout_found() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let install_dir = temp.path();

    // Archive that unpacks into a wayfern-linux/ subdirectory.
    let subdir = install_dir.join("wayfern-linux");
    std::fs::create_dir_all(&subdir).unwrap();
    std::fs::File::create(subdir.join("wayfern")).unwrap();

    let exe = WayfernBrowser::new()
      .get_executable_path(install_dir)
      .expect("Wayfern executable in subdir should be found");
    assert!(exe.ends_with(std::path::Path::new("wayfern-linux").join("wayfern")));
  }

  #[cfg(target_os = "windows")]
  #[test]
  fn test_wayfern_windows_executable_preferred_over_legacy() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let install_dir = temp.path();

    std::fs::File::create(install_dir.join("chrome.exe")).unwrap();
    std::fs::File::create(install_dir.join("wayfern.exe")).unwrap();

    let exe = WayfernBrowser::new()
      .get_executable_path(install_dir)
      .expect("Wayfern executable should be found");
    assert_eq!(exe.file_name().unwrap().to_str().unwrap(), "wayfern.exe");
  }

  #[cfg(target_os = "windows")]
  #[test]
  fn test_wayfern_windows_subdir_layout_found() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let install_dir = temp.path();

    // Archive that unpacks into a wayfern-win/ subdirectory.
    let subdir = install_dir.join("wayfern-win");
    std::fs::create_dir_all(&subdir).unwrap();
    std::fs::File::create(subdir.join("wayfern.exe")).unwrap();

    let exe = WayfernBrowser::new()
      .get_executable_path(install_dir)
      .expect("Wayfern executable in subdir should be found");
    assert!(exe.ends_with(std::path::Path::new("wayfern-win").join("wayfern.exe")));
  }

  /// A Wayfern install of `version` under `binaries`, and the folder its font
  /// packs go in, which is left out.
  fn fake_install(binaries: &Path, version: &str) -> (PathBuf, PathBuf) {
    let install = binaries.join("wayfern").join(version);
    let (executable_dir, executable, fonts) = if cfg!(target_os = "macos") {
      let contents = install.join("Wayfern.app").join("Contents");
      let fonts = contents
        .join("Frameworks")
        .join("Wayfern Framework.framework")
        .join("Versions")
        .join("1")
        .join("Resources")
        .join("wayfern_fonts");
      (contents.join("MacOS"), "Wayfern", fonts)
    } else if cfg!(windows) {
      (
        install.clone(),
        "wayfern.exe",
        install.join("wayfern_fonts"),
      )
    } else {
      (install.clone(), "wayfern", install.join("wayfern_fonts"))
    };
    std::fs::create_dir_all(&executable_dir).unwrap();
    std::fs::File::create(executable_dir.join(executable)).unwrap();
    std::fs::File::create(executable_dir.join("chrome.dll")).unwrap();
    (install, fonts)
  }

  #[test]
  fn a_build_this_app_starts_counts_only_when_whole() {
    let temp = tempfile::TempDir::new().unwrap();
    let binaries = temp.path();
    let browser = WayfernBrowser::new();

    let (install, fonts) = fake_install(binaries, "158.0.8127.39");
    assert!(!browser.is_version_downloaded("158.0.8127.39", binaries));
    std::fs::create_dir_all(&fonts).unwrap();
    assert!(!browser.is_version_downloaded("158.0.8127.39", binaries));
    std::fs::File::create(fonts.join("latin")).unwrap();
    assert!(browser.is_version_downloaded("158.0.8127.39", binaries));

    std::fs::File::create(install.join(INSTALLING_MARKER)).unwrap();
    assert!(!browser.is_version_downloaded("158.0.8127.39", binaries));

    // Builds older than the font packs count as before, so cleanup still finds them.
    fake_install(binaries, "147.0.7727.138");
    assert!(browser.is_version_downloaded("147.0.7727.138", binaries));
  }

  /// A gutted Windows install (the `.exe` survived a cleanup pass that deleted
  /// every `.dll` and the `.manifest`) must not read as downloaded, otherwise it
  /// is re-registered as healthy and launching it fails with os error 14001.
  /// Runs on every platform because the predicate is platform-independent.
  #[test]
  fn test_lone_exe_is_not_a_valid_windows_install() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let install_dir = temp.path();

    let exe = install_dir.join("chrome.exe");
    std::fs::File::create(&exe).unwrap();
    assert!(
      !has_sibling_dll(&exe),
      "an .exe with no sibling .dll is a gutted install"
    );

    std::fs::File::create(install_dir.join("chrome.dll")).unwrap();
    assert!(
      has_sibling_dll(&exe),
      "an .exe next to its libraries is a complete install"
    );
  }

  /// The DLL check is scoped to the executable's own directory, so the nested
  /// `chrome-win/` and `wayfern-win/` layouts are not falsely rejected because
  /// the version root happens to hold no libraries.
  #[test]
  fn test_sibling_dll_check_is_scoped_to_the_executable_directory() {
    use tempfile::TempDir;
    let temp = TempDir::new().unwrap();
    let install_dir = temp.path();

    let subdir = install_dir.join("chrome-win");
    std::fs::create_dir_all(&subdir).unwrap();
    let exe = subdir.join("chrome.exe");
    std::fs::File::create(&exe).unwrap();
    std::fs::File::create(subdir.join("CHROME.DLL")).unwrap();

    assert!(
      has_sibling_dll(&exe),
      "libraries beside the executable count regardless of case or nesting"
    );

    let root_exe = install_dir.join("chrome.exe");
    std::fs::File::create(&root_exe).unwrap();
    assert!(
      !has_sibling_dll(&root_exe),
      "libraries in a sibling subdirectory must not validate a bare root .exe"
    );
  }

  #[test]
  fn test_proxy_settings_serialization() {
    let proxy = ProxySettings {
      proxy_type: "http".to_string(),
      host: "127.0.0.1".to_string(),
      port: 8080,
      username: None,
      password: None,
      vless_uri: None,
    };

    // Test that it can be serialized (implements Serialize)
    let json = serde_json::to_string(&proxy).expect("Failed to serialize proxy settings");
    assert!(json.contains("127.0.0.1"), "JSON should contain host IP");
    assert!(json.contains("8080"), "JSON should contain port number");
    assert!(json.contains("http"), "JSON should contain proxy type");

    // Test that it can be deserialized (implements Deserialize)
    let deserialized: ProxySettings =
      serde_json::from_str(&json).expect("Failed to deserialize proxy settings");
    assert_eq!(
      deserialized.proxy_type, proxy.proxy_type,
      "Proxy type should match"
    );
    assert_eq!(deserialized.host, proxy.host, "Host should match");
    assert_eq!(deserialized.port, proxy.port, "Port should match");
  }

  #[test]
  fn test_wayfern_config_has_no_executable_path() {
    // Verify WayfernConfig does not store executable_path
    let config = crate::wayfern_manager::WayfernConfig::default();
    let json = serde_json::to_value(&config).unwrap();
    assert!(
      json.get("executable_path").is_none(),
      "WayfernConfig should not have executable_path field"
    );
  }

  #[test]
  fn test_profile_data_path_is_dynamic() {
    use crate::profile::BrowserProfile;
    let profiles_dir = std::path::PathBuf::from("/fake/profiles");
    let profile = BrowserProfile {
      id: uuid::Uuid::parse_str("12345678-1234-1234-1234-123456789abc").unwrap(),
      name: "test".to_string(),
      browser: "wayfern".to_string(),
      version: "1.0.0".to_string(),
      proxy_id: None,
      vpn_id: None,
      launch_hook: None,
      process_id: None,
      last_launch: None,
      release_type: "stable".to_string(),
      wayfern_config: None,
      group_id: None,
      tags: Vec::new(),
      note: None,
      note_icon: None,
      note_color: None,
      window_color: None,
      sync_mode: crate::profile::types::SyncMode::Disabled,
      encryption_salt: None,
      last_sync: None,
      host_os: None,
      ephemeral: false,
      temporary: false,
      extension_group_id: None,
      proxy_bypass_rules: Vec::new(),
      created_by_id: None,
      created_by_email: None,
      dns_blocklist: None,
      save_downloads: None,
      dns_server: None,
      status_id: None,
      start_urls: Vec::new(),
      password_protected: false,
      clear_on_close: false,
      created_at: None,
      updated_at: None,
    };

    let path = profile.get_profile_data_path(&profiles_dir);
    assert_eq!(
      path,
      profiles_dir
        .join("12345678-1234-1234-1234-123456789abc")
        .join("profile")
    );
  }
}
