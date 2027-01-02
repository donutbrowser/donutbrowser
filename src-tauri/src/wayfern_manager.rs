use crate::browser_output::{BrowserOutput, EXIT_OUTPUT_WAIT};
use crate::browser_runner::BrowserRunner;
use crate::profile::BrowserProfile;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tauri::AppHandle;
use tokio::process::Command as TokioCommand;
use tokio::sync::Mutex as AsyncMutex;
use tokio_tungstenite::{connect_async, tungstenite::Message};

/// A field that holds a JSON object as text. Scripts and hand edits often
/// write the object itself; it is read as its text, so the profile still
/// loads.
fn json_text<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
  D: serde::Deserializer<'de>,
{
  Ok(
    match Option::<serde_json::Value>::deserialize(deserializer)? {
      None | Some(serde_json::Value::Null) => None,
      Some(serde_json::Value::String(text)) => Some(text),
      Some(value) => Some(value.to_string()),
    },
  )
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WayfernConfig {
  #[serde(
    default,
    deserialize_with = "json_text",
    skip_serializing_if = "Option::is_none"
  )]
  pub fingerprint: Option<String>,
  #[serde(default)]
  pub randomize_fingerprint_on_launch: Option<bool>,
  #[serde(default)]
  pub os: Option<String>,
  #[serde(default)]
  pub screen_max_width: Option<u32>,
  #[serde(default)]
  pub screen_max_height: Option<u32>,
  #[serde(default)]
  pub screen_min_width: Option<u32>,
  #[serde(default)]
  pub screen_min_height: Option<u32>,
  #[serde(default)]
  pub geoip: Option<serde_json::Value>, // For compatibility with shared config form
  #[serde(default)]
  pub block_images: Option<bool>, // For compatibility with shared config form
  /// LEGACY on/off switch kept for stored configs; `webrtc_mode` wins when
  /// both are present, and `Some(true)` alone reads as `block`.
  #[serde(default)]
  pub block_webrtc: Option<bool>,
  /// How WebRTC may connect: `auto`, `tcp_only` or `block`. `None` is `auto`.
  #[serde(default)]
  pub webrtc_mode: Option<String>,
  /// The user's edits to the profile's persona, as a JSON array of
  /// `{id,label,value}`. It holds only edits. An empty value removes that row
  /// from what the browser offers.
  #[serde(default, deserialize_with = "json_text")]
  pub persona: Option<String>,
  /// A still (.png) or clip (.y4m/.mjpeg) the camera shows, as an absolute
  /// path. `None` means the computer's own camera. A file that is set is
  /// always used, never the computer's camera.
  #[serde(default)]
  pub camera_file: Option<String>,
  /// `x,y,width,height` in SOURCE pixels, cropped before the frame is scaled.
  #[serde(default)]
  pub camera_crop: Option<String>,
  /// Whether an interactive launch reopens the windows and tabs of the last
  /// session. `None` is the default, which is on. Some launch kinds never
  /// restore, whatever this says.
  #[serde(default)]
  pub restore_session: Option<bool>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub launch_args: Vec<String>,
  #[serde(default)]
  pub block_webgl: Option<bool>,
  #[serde(default, skip_serializing)]
  pub proxy: Option<String>,
  /// The screen for a new profile, one of `screen_options`. Read only while
  /// the profile is created, and never stored.
  #[serde(default, skip_serializing)]
  pub screen: Option<ScreenSize>,
  /// Stable signature of the proxy/VPN/geoip the fingerprint's location data
  /// (timezone, latitude/longitude, language) was last computed for. Compared
  /// on launch to detect that the routing changed since creation, so the
  /// location can be refreshed instead of showing stale data.
  #[serde(default)]
  pub geo_proxy_signature: Option<String>,
  #[serde(default)]
  pub identity_id: Option<String>,
  #[serde(
    default,
    deserialize_with = "json_text",
    skip_serializing_if = "Option::is_none"
  )]
  pub identity_baseline: Option<String>,
  /// The user's own edits to the fingerprint, as a JSON object of fingerprint
  /// fields, sent as `setIdentity` overrides. `None` means no edits.
  #[serde(default, deserialize_with = "json_text")]
  pub identity_overrides: Option<String>,
  /// The location of the profile's exit (timezone, timezoneOffset, language,
  /// languages, latitude, longitude, accuracy) as a JSON object.
  #[serde(default, deserialize_with = "json_text")]
  pub location: Option<String>,
}

/// A claimed screen in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScreenSize {
  pub width: u32,
  pub height: u32,
}

/// The screens of each desktop OS, by `operatingSystem` name.
type ScreensByOs = HashMap<String, Vec<ScreenSize>>;

/// The OS values that offer a screen choice.
pub fn has_screen_choice(os: &str) -> bool {
  matches!(os, "windows" | "macos" | "linux")
}

/// Ask `Wayfern.createIdentity` for `screen`, for an OS that has the choice.
fn add_screen(params: &mut serde_json::Value, screen: Option<ScreenSize>, os: &str) {
  let Some(screen) = screen.filter(|_| has_screen_choice(os)) else {
    return;
  };
  if let Some(params) = params.as_object_mut() {
    params.insert("screenWidth".to_string(), json!(screen.width));
    params.insert("screenHeight".to_string(), json!(screen.height));
  }
}

/// Launch arguments in their stored form. Any argument needs a plan with
/// browser automation; clearing them never does.
pub async fn checked_launch_args(args: &[String]) -> Result<Vec<String>, String> {
  let has_args = args.iter().any(|arg| !arg.trim().is_empty());
  let allowed = !has_args
    || crate::cloud_auth::CLOUD_AUTH
      .can_use_browser_automation()
      .await;
  validate_launch_args(args, allowed)
}

impl WayfernConfig {
  /// For imports: keep only arguments this account may store, or none.
  pub async fn sanitize_launch_args(&mut self) {
    match checked_launch_args(&self.launch_args).await {
      Ok(args) => self.launch_args = args,
      Err(error) => {
        log::warn!("Imported launch arguments dropped err=\"{error}\"");
        self.launch_args.clear();
      }
    }
  }
}

pub const MAX_LAUNCH_ARGS: usize = 64;
pub const MAX_LAUNCH_ARG_CHARS: usize = 1024;

#[derive(Clone, Copy)]
enum SwitchValue {
  Flag,
  OneOf(&'static [&'static str]),
  Count(u32, u32),
  Features,
}

// The switches a user may add, with the value each takes. Arguments come from
// team members, sync and archives, so only switches that cannot run programs,
// weaken the sandbox or change what Donut controls are allowed.
const ALLOWED_LAUNCH_SWITCHES: &[(&str, SwitchValue)] = &[
  (
    "--autoplay-policy",
    SwitchValue::OneOf(&[
      "no-user-gesture-required",
      "user-gesture-required",
      "document-user-activation-required",
    ]),
  ),
  ("--disable-background-networking", SwitchValue::Flag),
  (
    "--disable-backgrounding-occluded-windows",
    SwitchValue::Flag,
  ),
  ("--disable-default-apps", SwitchValue::Flag),
  ("--disable-features", SwitchValue::Features),
  ("--disable-gpu", SwitchValue::Flag),
  ("--disable-gpu-compositing", SwitchValue::Flag),
  ("--disable-hang-monitor", SwitchValue::Flag),
  ("--disable-ipc-flooding-protection", SwitchValue::Flag),
  ("--disable-notifications", SwitchValue::Flag),
  ("--disable-pinch", SwitchValue::Flag),
  ("--disable-popup-blocking", SwitchValue::Flag),
  ("--disable-print-preview", SwitchValue::Flag),
  ("--disable-renderer-backgrounding", SwitchValue::Flag),
  ("--disable-session-crashed-bubble", SwitchValue::Flag),
  ("--disable-smooth-scrolling", SwitchValue::Flag),
  ("--disable-software-rasterizer", SwitchValue::Flag),
  ("--enable-features", SwitchValue::Features),
  ("--enable-gpu-rasterization", SwitchValue::Flag),
  ("--enable-smooth-scrolling", SwitchValue::Flag),
  ("--enable-zero-copy", SwitchValue::Flag),
  ("--force-dark-mode", SwitchValue::Flag),
  ("--hide-scrollbars", SwitchValue::Flag),
  ("--ignore-gpu-blocklist", SwitchValue::Flag),
  ("--mute-audio", SwitchValue::Flag),
  ("--num-raster-threads", SwitchValue::Count(1, 16)),
  ("--process-per-site", SwitchValue::Flag),
  ("--renderer-process-limit", SwitchValue::Count(1, 64)),
];

// Switches Donut sets itself. The refusal names them.
const DONUT_MANAGED_SWITCHES: &[&str] = &[
  "--accept-lang",
  "--crash-server-url",
  "--disable-extensions-except",
  "--disk-cache-dir",
  "--disk-cache-size",
  "--headless",
  "--host-resolver-rules",
  "--host-rules",
  "--kiosk",
  "--lang",
  "--load-extension",
  "--log-file",
  "--no-proxy-server",
  "--no-sandbox",
  "--password-store",
  "--profile-directory",
  "--restore-last-session",
  "--start-fullscreen",
  "--start-maximized",
  "--type",
  "--use-mock-keychain",
  "--user-agent",
  "--user-data-dir",
  "--window-position",
  "--window-size",
];

// A feature name that contains one of these lowercase fragments is refused.
const BLOCKED_FEATURE_FRAGMENTS: &[&str] = &[
  "automation",
  "bluetooth",
  "certificate",
  "cookie",
  "devtools",
  "dns",
  "extension",
  "headless",
  "hid",
  "incognito",
  "insecure",
  "isolation",
  "partition",
  "prefetch",
  "privacy",
  "privatenetwork",
  "proxy",
  "remote",
  "sandbox",
  "serial",
  "storage",
  "sync",
  "thirdparty",
  "tracking",
  "unsafe",
  "update",
  "usb",
];

fn feature_list_allowed(value: &str) -> bool {
  !value.is_empty()
    && value.split(',').all(|feature| {
      let lower = feature.to_ascii_lowercase();
      feature.starts_with(|c: char| c.is_ascii_alphabetic())
        && feature.chars().all(|c| c.is_ascii_alphanumeric())
        && !BLOCKED_FEATURE_FRAGMENTS
          .iter()
          .any(|fragment| lower.contains(fragment))
    })
}

fn launch_arg_error(code: &str, name: &str) -> String {
  serde_json::json!({ "code": code, "params": { "argument": name } }).to_string()
}

fn validate_launch_args(args: &[String], allowed: bool) -> Result<Vec<String>, String> {
  let args: Vec<&str> = args
    .iter()
    .map(|arg| arg.trim())
    .filter(|arg| !arg.is_empty())
    .collect();
  if args.is_empty() {
    return Ok(Vec::new());
  }
  if !allowed {
    return Err(crate::backend_error("WAYFERN_LAUNCH_ARGS_REQUIRES_PRO"));
  }
  if args.len() > MAX_LAUNCH_ARGS
    || args
      .iter()
      .any(|arg| arg.chars().count() > MAX_LAUNCH_ARG_CHARS)
  {
    return Err(
      serde_json::json!({
        "code": "WAYFERN_LAUNCH_ARGS_LIMIT",
        "params": {
          "count": MAX_LAUNCH_ARGS.to_string(),
          "length": MAX_LAUNCH_ARG_CHARS.to_string(),
        }
      })
      .to_string(),
    );
  }
  let mut result = Vec::new();
  for arg in args {
    let (name, value) = match arg.split_once('=') {
      Some((name, value)) => (name, Some(value)),
      None => (arg, None),
    };
    let valid_name = name.strip_prefix("--").is_some_and(|name| {
      name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
          .chars()
          .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    });
    if !valid_name || arg.chars().any(char::is_control) {
      return Err(crate::backend_error("WAYFERN_LAUNCH_ARG_INVALID"));
    }
    let Some((_, kind)) = ALLOWED_LAUNCH_SWITCHES
      .iter()
      .find(|(allowed, _)| *allowed == name)
    else {
      let managed = DONUT_MANAGED_SWITCHES.contains(&name)
        || name.starts_with("--remote-debugging-")
        || name.starts_with("--proxy-")
        || name.starts_with("--wayfern-");
      return Err(launch_arg_error(
        if managed {
          "WAYFERN_LAUNCH_ARG_RESERVED"
        } else {
          "WAYFERN_LAUNCH_ARG_NOT_ALLOWED"
        },
        name,
      ));
    };
    let value_ok = match (kind, value) {
      (SwitchValue::Flag, None) => true,
      (SwitchValue::OneOf(choices), Some(value)) => choices.contains(&value),
      (SwitchValue::Count(min, max), Some(value)) => value
        .parse::<u32>()
        .is_ok_and(|count| (*min..=*max).contains(&count)),
      (SwitchValue::Features, Some(value)) => feature_list_allowed(value),
      _ => false,
    };
    if !value_ok {
      return Err(launch_arg_error("WAYFERN_LAUNCH_ARG_VALUE_INVALID", name));
    }
    result.push(arg.to_string());
  }
  Ok(result)
}

fn apply_launch_args(args: &mut Vec<String>, custom: &[String]) {
  for arg in custom {
    let name = arg.split('=').next().unwrap_or_default();
    if name == "--disable-features" || name == "--enable-features" {
      let mut features = Vec::new();
      for value in args.iter().chain(std::iter::once(arg)) {
        if let Some((key, value)) = value.split_once('=') {
          if key == name {
            for feature in value.split(',').filter(|feature| !feature.is_empty()) {
              if !features.contains(&feature) {
                features.push(feature);
              }
            }
          }
        }
      }
      let merged = format!("{name}={}", features.join(","));
      args.retain(|existing| existing.split('=').next() != Some(name));
      args.push(merged);
    } else {
      args.retain(|existing| existing.split('=').next() != Some(name));
      args.push(arg.clone());
    }
  }
}

/// The oldest Wayfern build this app starts. Missing components compare as
/// zero, so `"158"` admits every 158 build.
const MIN_WAYFERN_VERSION: &str = "158";

/// Whether this app starts Wayfern `version`, which is
/// `BrowserProfile::version`: the binary the launch resolves. An unparsable
/// version reads as 0.0.0.0, so it is too old.
pub fn is_supported_version(version: &str) -> bool {
  crate::api_client::compare_versions(version, MIN_WAYFERN_VERSION) != std::cmp::Ordering::Less
}

/// The agent starts only in a Wayfern newer than this one, which has a fault
/// in its agent that the next one fixes.
const AGENT_NEEDS_NEWER_THAN: &str = "159.0.8154.64";

/// Whether the agent may work in Wayfern `version`. MCP tools do not ask this.
pub fn runs_agent(version: &str) -> bool {
  crate::api_client::is_version_newer(version, AGENT_NEEDS_NEWER_THAN)
}

/// Install a Wayfern that runs the agent and move the stopped profiles to it.
/// A running one moves when it stops. `AGENT_NO_BROWSER_UPDATE` when the
/// published Wayfern is not new enough.
#[tauri::command]
pub async fn update_browser_for_agent(app_handle: AppHandle) -> Result<String, String> {
  let failed = |e: String| crate::backend_error_with_detail("AGENT_BROWSER_UPDATE_FAILED", e);
  let version = match newest_install().filter(|version| runs_agent(version)) {
    Some(version) => version,
    None => {
      let published = published_version().await.map_err(failed)?;
      if !runs_agent(&published) {
        return Err(crate::backend_error("AGENT_NO_BROWSER_UPDATE"));
      }
      download_supported(&app_handle).await.map_err(failed)?
    }
  };
  let moved = crate::auto_updater::AutoUpdater::instance()
    .auto_update_profile_versions(&app_handle, "wayfern", &version)
    .await
    .map_err(|e| failed(e.to_string()))?;
  log::info!(
    "Browser updated for the agent to={version} profiles={}",
    moved.len()
  );
  Ok(version)
}

pub(crate) fn update_required() -> String {
  crate::backend_error("BROWSER_UPDATE_REQUIRED")
}

/// What a launch or a creation answers when no Wayfern could be installed for
/// it: the terms or the system proxy when they stopped the download, because
/// each has its own fix, else `BROWSER_UPDATE_REQUIRED`.
pub(crate) fn update_failure(reason: &str) -> String {
  let code = serde_json::from_str::<serde_json::Value>(reason)
    .ok()
    .and_then(|value| value.get("code")?.as_str().map(str::to_string));
  match code.as_deref() {
    Some("WAYFERN_TERMS_REQUIRED" | "SYSTEM_PROXY_UNREACHABLE") => reason.to_string(),
    _ => update_required(),
  }
}

/// Download the published Wayfern: the button of `BROWSER_UPDATE_REQUIRED`,
/// and Retry after a failed download. Answers the version.
#[tauri::command]
pub async fn download_current_wayfern(app_handle: AppHandle) -> Result<String, String> {
  download_supported(&app_handle).await.map_err(|e| {
    log::warn!(
      "Wayfern download failed err=\"{}\"",
      crate::log_redaction::text(&e)
    );
    if e.starts_with('{') {
      e
    } else {
      crate::backend_error("BROWSER_DOWNLOAD_FAILED")
    }
  })
}

fn newest_install() -> Option<String> {
  crate::auto_updater::AutoUpdater::instance().get_latest_installed_version("wayfern")
}

/// Whether a folder of Wayfern `version` is on disk but not whole: its
/// unpacking failed, or files of it are missing. Such a build is not started.
fn is_broken_install(version: &str) -> bool {
  use crate::browser::Browser;
  let binaries = crate::app_dirs::binaries_dir();
  binaries.join("wayfern").join(version).exists()
    && !crate::browser::WayfernBrowser::new().is_version_downloaded(version, &binaries)
}

/// The build that runs in place of `requested` without a download:
/// `requested` when this app starts it and it is `usable`, else
/// `newest_installed` when this app starts that.
fn installed_choice(
  requested: &str,
  usable: bool,
  newest_installed: Option<String>,
) -> Option<String> {
  if usable && is_supported_version(requested) {
    Some(requested.to_string())
  } else {
    newest_installed.filter(|version| is_supported_version(version))
  }
}

async fn published_version() -> Result<String, String> {
  crate::api_client::ApiClient::instance()
    .fetch_wayfern_version_with_caching(true)
    .await
    .map(|info| info.version)
    .map_err(|e| e.to_string())
}

/// Download the published Wayfern and answer its version. A download of it
/// that is already running is awaited.
async fn download_supported(app_handle: &AppHandle) -> Result<String, String> {
  crate::wayfern_terms::WayfernTermsManager::instance().refuse_download()?;
  let published = published_version().await?;
  if !is_supported_version(&published) {
    return Err(format!("published version {published} is too old"));
  }
  match crate::downloader::Downloader::instance()
    .download_browser_full(app_handle, "wayfern".to_string(), published.clone())
    .await
  {
    // Refused because another download of it (the updater's, or another
    // launch's or creation's) holds the slot: that one is awaited.
    Err(_) if crate::downloader::is_downloading("wayfern", &published) => {
      if crate::downloader::wait_for_download("wayfern", &published).await {
        Ok(published)
      } else {
        Err(format!(
          "the running download of {published} did not install it"
        ))
      }
    }
    result => result.map_err(|e| e.to_string()),
  }
}

/// The Wayfern build a new profile records in place of `version`: `version`
/// when this app starts it, else the newest installed build it starts,
/// downloaded first when none is installed.
pub async fn supported_version(app_handle: &AppHandle, version: &str) -> Result<String, String> {
  choose_version(app_handle, version, true).await
}

/// As `supported_version`, but a launch of a broken build runs another, or
/// downloads it again.
async fn launch_version(app_handle: &AppHandle, version: &str) -> Result<String, String> {
  choose_version(app_handle, version, !is_broken_install(version)).await
}

async fn choose_version(
  app_handle: &AppHandle,
  version: &str,
  usable: bool,
) -> Result<String, String> {
  match installed_choice(version, usable, newest_install()) {
    Some(version) => Ok(version),
    None => download_supported(app_handle).await,
  }
}

/// `profile` on a Wayfern this app starts. A profile on an older or broken
/// build moves to `launch_version`, as the updater moves it.
/// The error of `update_failure` when that fails.
pub async fn on_supported_version(
  app_handle: &AppHandle,
  profile: &BrowserProfile,
) -> Result<BrowserProfile, String> {
  let from = crate::log_redaction::Plain(&profile.version).to_string();
  let version = launch_version(app_handle, &profile.version)
    .await
    .map_err(|e| {
      log::warn!(
        "Browser update before launch failed profile={} from={from} err=\"{e}\"",
        profile.id
      );
      update_failure(&e)
    })?;
  if version == profile.version {
    return Ok(profile.clone());
  }
  let moved = crate::profile::ProfileManager::instance()
    .update_profile_version(app_handle, &profile.id.to_string(), &version)
    .map_err(|e| {
      log::warn!(
        "Browser update before launch failed profile={} from={from} to={version} err=\"{e}\"",
        profile.id
      );
      update_required()
    })?;
  log::info!(
    "Profile browser updated before launch profile={} from={from} to={version}",
    profile.id
  );
  Ok(moved)
}

/// The file in the profile directory that the browser reads at launch.
/// Rewritten before every launch; sync skips it.
pub const LAUNCH_IDENTITY_FILE: &str = "wayfern-identity.json";

/// The file in the profile directory that the browser writes at launch.
/// Deleted before every launch, so a file found afterwards is from that launch.
pub const LAUNCH_RESULT_FILE: &str = "wayfern-identity-result.json";

/// What kind of launch this is, from the browser's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchKind {
  /// A person opened the profile from the app: the window is theirs, and the
  /// session they left is the one they expect to find again.
  Interactive,
  /// REST, MCP or a batch run drives the browser: it starts clean on the URL
  /// the caller named and never reopens what a person left behind.
  Automation,
}

/// Whether this launch reopens the last session, or why it does not.
///
/// `identity_at_launch` says the browser gets the fingerprint in its launch
/// file, or that the profile has none. A launch that sets the fingerprint
/// after the window opens starts on a fresh tab.
pub fn session_restore_verdict(
  config: &WayfernConfig,
  kind: LaunchKind,
  headless: bool,
  ephemeral: bool,
  clear_on_close: bool,
  identity_at_launch: bool,
  has_start_pages: bool,
) -> Result<(), &'static str> {
  if kind == LaunchKind::Automation {
    return Err("an automation run starts clean");
  }
  // As in Chrome: a set of start pages replaces the last session, also on a
  // launch that opens a given URL. Restoring would add the start pages to
  // the restored tabs on every launch, or bring them back with the URL.
  if has_start_pages {
    return Err("the profile starts on its start pages, not its last session");
  }
  if headless {
    return Err("a headless launch has no session to show");
  }
  if ephemeral {
    return Err("an ephemeral profile keeps nothing between launches");
  }
  if clear_on_close {
    return Err("the profile clears its data on close");
  }
  if config.randomize_fingerprint_on_launch == Some(true) {
    return Err("a device randomized on every launch has no session to continue");
  }
  if config.restore_session == Some(false) {
    return Err("the profile has session restore switched off");
  }
  if !identity_at_launch {
    return Err("the fingerprint is set after the window opens");
  }
  Ok(())
}

/// What a launch opens: the URL it was given, or else, for a person's own
/// launch, the profile's start pages. An automation run without a URL starts
/// on a blank tab, as its caller expects.
pub fn launch_pages<'a>(
  url: Option<&'a str>,
  start_urls: &'a [String],
  kind: LaunchKind,
) -> Vec<&'a str> {
  match (url, kind) {
    (Some(url), _) => vec![url],
    (None, LaunchKind::Interactive) => start_urls.iter().map(String::as_str).collect(),
    (None, LaunchKind::Automation) => Vec::new(),
  }
}

/// The switches that shape the first window: session restore and the launch
/// identity. Kept apart from the rest of the command line so a test can pin
/// them per launch kind.
pub fn session_switches(restore_session: bool, identity_file: Option<&Path>) -> Vec<String> {
  let mut switches = Vec::new();
  if let Some(path) = identity_file {
    switches.push(format!("--wayfern-identity-file={}", path.display()));
  }
  if restore_session {
    switches.push("--restore-last-session".to_string());
  }
  switches
}

/// The WebRTC mode of a launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebRtcMode {
  Auto,
  TcpOnly,
  Block,
}

impl WebRtcMode {
  pub fn parse(value: &str) -> Option<Self> {
    match value.trim().to_ascii_lowercase().as_str() {
      "auto" => Some(Self::Auto),
      "tcp_only" | "tcp-only" | "tcponly" => Some(Self::TcpOnly),
      "block" | "blocked" | "off" => Some(Self::Block),
      _ => None,
    }
  }

  /// The mode a stored config asks for. `webrtc_mode` wins; the legacy
  /// `block_webrtc: true` reads as `block`; anything else is `auto`. An
  /// unknown string is `auto` too, logged by the caller, never a launch error.
  pub fn from_config(config: &WayfernConfig) -> Self {
    if let Some(mode) = config.webrtc_mode.as_deref().and_then(Self::parse) {
      return mode;
    }
    if config.block_webrtc == Some(true) {
      return Self::Block;
    }
    Self::Auto
  }

  pub fn switch_value(self) -> &'static str {
    match self {
      Self::Auto => "auto",
      Self::TcpOnly => "tcp_only",
      Self::Block => "block",
    }
  }
}

/// The WebRTC switches for a launch: the mode always, and the exit IP whenever
/// one is known and the mode can use it.
pub fn webrtc_switches(mode: WebRtcMode, exit_ip: Option<&str>) -> Vec<String> {
  let mut switches = vec![format!("--wayfern-webrtc-mode={}", mode.switch_value())];
  if mode != WebRtcMode::Block {
    if let Some(ip) = exit_ip.map(str::trim).filter(|ip| !ip.is_empty()) {
      if let Ok(address) = ip.parse::<std::net::IpAddr>() {
        switches.push(format!("--wayfern-webrtc-exit-ip={address}"));
      }
    }
  }
  switches
}

/// Log a warning when the profile's screen is larger than the display.
impl WayfernManager {
  fn warn_on_screen_over_host(device_json: &str, profile: &BrowserProfile, app_handle: &AppHandle) {
    if let Some((claimed_w, claimed_h, host_w, host_h)) =
      screen_claim_over_host(Some(device_json), host_screen_size(app_handle))
    {
      log::warn!(
        "Profile screen larger than the display profile={} claimed={claimed_w}x{claimed_h} display={host_w}x{host_h}",
        profile.id
      );
    }
  }
}

/// The screen a stored fingerprint names, in CSS pixels.
fn claimed_screen(fingerprint_json: &str) -> Option<(u32, u32)> {
  let device = WayfernManager::fingerprint_object(fingerprint_json)?;
  let read = |key: &str| device.get(key).and_then(|v| v.as_u64()).map(|v| v as u32);
  Some((read("screenWidth")?, read("screenHeight")?))
}

/// The profile's screen and the display size, when the profile's screen is
/// larger than the display the browser opens on.
pub fn screen_claim_over_host(
  fingerprint_json: Option<&str>,
  host: Option<(u32, u32)>,
) -> Option<(u32, u32, u32, u32)> {
  let (claimed_width, claimed_height) = claimed_screen(fingerprint_json?)?;
  let (host_width, host_height) = host?;
  if host_width == 0 || host_height == 0 {
    return None;
  }
  (claimed_width > host_width || claimed_height > host_height).then_some((
    claimed_width,
    claimed_height,
    host_width,
    host_height,
  ))
}

/// The primary display's size in CSS pixels, which is what a page reads.
pub fn host_screen_size(app_handle: &AppHandle) -> Option<(u32, u32)> {
  let monitor = app_handle.primary_monitor().ok().flatten()?;
  let scale = monitor.scale_factor();
  let size = monitor.size().to_logical::<f64>(scale);
  if size.width < 1.0 || size.height < 1.0 {
    return None;
  }
  Some((size.width as u32, size.height as u32))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkArea {
  pub origin: (i32, i32),
  pub size: (u32, u32),
}

pub fn host_work_area(app_handle: &AppHandle) -> Option<WorkArea> {
  let monitor = app_handle.primary_monitor().ok().flatten()?;
  let scale = monitor.scale_factor();
  let area = monitor.work_area();
  let size = area.size.to_logical::<f64>(scale);
  let origin = area.position.to_logical::<f64>(scale);
  if size.width < 1.0 || size.height < 1.0 {
    return None;
  }
  Some(WorkArea {
    origin: (origin.x as i32, origin.y as i32),
    size: (size.width as u32, size.height as u32),
  })
}

pub fn fit_window_to_work_area(requested: (u32, u32), work_area: Option<(u32, u32)>) -> (u32, u32) {
  let (width, height) = requested;
  match work_area {
    Some((max_width, max_height)) if max_width > 0 && max_height > 0 => {
      (width.min(max_width), height.min(max_height))
    }
    _ => (width, height),
  }
}

pub fn cdp_error_message(detail: &str) -> String {
  if let Some((_, rest)) = detail.split_once("CDP error: ") {
    if let Ok(error) = serde_json::from_str::<serde_json::Value>(rest.trim()) {
      if let Some(message) = error.get("message").and_then(|m| m.as_str()) {
        return message.to_string();
      }
    }
  }
  detail.trim().to_string()
}

pub fn known_wayfern_failure(detail: &str, claimed_os: Option<&str>) -> Option<String> {
  let message = cdp_error_message(detail);
  let says = |needle: &str| detail.contains(needle) || message.contains(needle);
  if says("temporarily unavailable") {
    return Some(crate::backend_error("WAYFERN_PLAN_CHECK_UNAVAILABLE"));
  }
  if says("Cross-OS fingerprinting requires")
    || says("Cross-OS fingerprinting authorization failed")
    || says("a cross-OS claim requires")
  {
    return Some(crate::backend_error_with_detail(
      "WAYFERN_CROSS_OS_REQUIRES_PLAN",
      claimed_os.unwrap_or("another operating system"),
    ));
  }
  if says("Custom fingerprints require") {
    return Some(crate::backend_error(
      "WAYFERN_CUSTOM_FINGERPRINT_REQUIRES_PLAN",
    ));
  }
  if says("generation limit reached") || says("Too many profiles") {
    return Some(crate::backend_error("WAYFERN_GENERATION_LIMIT_REACHED"));
  }
  if says("Fingerprint generation state is unavailable") {
    return Some(crate::backend_error("WAYFERN_GENERATION_UNAVAILABLE"));
  }
  if says("identity change is in progress")
    || says("Target closed during fingerprint identity change")
    || says("another identity change already owns this profile")
    || says("the identity could not be derived")
    || says("the derived identity was not committed")
  {
    return Some(crate::backend_error("WAYFERN_BROWSER_BUSY"));
  }
  if says("Wayfern.getScreenOptions lists them") {
    return Some(crate::backend_error("WAYFERN_SCREEN_NOT_OFFERED"));
  }
  if says("No fresh identity with that screen was found") {
    return Some(crate::backend_error("WAYFERN_SCREEN_NOT_FOUND"));
  }
  None
}

pub fn wayfern_failure(detail: &str, fallback_code: &str, claimed_os: Option<&str>) -> String {
  if detail.trim_start().starts_with('{') {
    return detail.to_string();
  }
  known_wayfern_failure(detail, claimed_os)
    .unwrap_or_else(|| crate::backend_error_with_detail(fallback_code, cdp_error_message(detail)))
}

/// A cross-OS refusal as the user must read it: the primary-device error when
/// the server refused a token to this device. Call after the token retry.
pub fn explain_cross_os_refusal(error: String) -> String {
  let device_refused = crate::cloud_auth::CLOUD_AUTH
    .wayfern_device_refusal()
    .is_some();
  primary_device_refusal(&error, device_refused).unwrap_or(error)
}

fn primary_device_refusal(error: &str, device_refused: bool) -> Option<String> {
  if !device_refused {
    return None;
  }
  let value = serde_json::from_str::<serde_json::Value>(error).ok()?;
  if value.get("code")?.as_str()? != "WAYFERN_CROSS_OS_REQUIRES_PLAN" {
    return None;
  }
  let os = value
    .pointer("/params/detail")
    .and_then(|detail| detail.as_str())
    .unwrap_or("another operating system");
  Some(crate::backend_error_with_detail(
    "WAYFERN_CROSS_OS_PRIMARY_DEVICE",
    os,
  ))
}

/// How many profiles the browser admits now, as the create dialog shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ProfileCreationAllowance {
  /// Profiles the hour still admits; -1 when the plan has no hourly limit.
  pub remaining: i64,
  /// Seconds until the next one is admitted, when none remains.
  pub retry_after_secs: Option<u64>,
}

/// How long an answer of the browser is shown before it is asked again.
const CREATION_ALLOWANCE_TTL: Duration = Duration::from_secs(30);

static CREATION_ALLOWANCE: std::sync::Mutex<
  Option<(std::time::Instant, ProfileCreationAllowance)>,
> = std::sync::Mutex::new(None);

/// Held from the allowance check to the generation, so concurrent creations
/// cannot both take the hour's last generation and block creation for a day.
static GENERATION_TURN: AsyncMutex<()> = AsyncMutex::const_new(());

/// Forget the shown allowance, after a profile is generated.
fn forget_creation_allowance() {
  *CREATION_ALLOWANCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Tell the page that a creation it did not start, from the REST API or an
/// MCP client, met a limit. `error` is the coded error of that creation.
pub(crate) fn announce_creation_limit(error: &str) {
  let _ = crate::events::emit(
    "profile-generation-limit-reached",
    serde_json::json!({ "error": error }),
  );
}

/// The refusal of a generation while new profiles are paused, with the wait
/// when the browser states it.
fn generation_pause_error(allowance: Option<ProfileCreationAllowance>) -> String {
  match allowance.and_then(|allowance| allowance.retry_after_secs) {
    Some(seconds) if seconds > 0 => serde_json::json!({
      "code": "WAYFERN_GENERATION_LIMIT_REACHED",
      "params": { "retryAfterSeconds": seconds.to_string() }
    })
    .to_string(),
    _ => crate::backend_error("WAYFERN_GENERATION_LIMIT_REACHED"),
  }
}

/// The refusal of a generation the allowance does not admit. Each limit has a
/// wait: none left and no wait means that the browser could not say.
fn generation_limit_error(retry_after_secs: Option<u64>) -> String {
  if retry_after_secs == Some(0) {
    return crate::backend_error("WAYFERN_GENERATION_UNAVAILABLE");
  }
  serde_json::json!({
    "code": "PROFILE_GENERATION_LIMIT_REACHED",
    "params": {
      "retryAfterSeconds": retry_after_secs.unwrap_or(60).to_string(),
    }
  })
  .to_string()
}

/// The allowance a `Wayfern.getGenerationAllowance` answer states.
fn allowance_from_answer(answer: &serde_json::Value) -> Option<ProfileCreationAllowance> {
  let remaining = answer.get("remaining")?.as_i64()?;
  let retry_after = answer
    .get("retryAfterSeconds")
    .and_then(serde_json::Value::as_u64)
    .unwrap_or(0);
  Some(ProfileCreationAllowance {
    remaining,
    retry_after_secs: (remaining == 0).then_some(retry_after),
  })
}

/// How many profiles the browser admits now, from a status query that starts
/// no browser. `None` when it cannot say.
async fn status_allowance(token: Option<String>) -> Option<ProfileCreationAllowance> {
  let status = tauri::async_runtime::spawn_blocking(move || {
    crate::wayfern_terms::WayfernTermsManager::instance().status(token.as_deref())
  })
  .await
  .ok()??;
  let (remaining, retry_after) = status.allowance?;
  Some(ProfileCreationAllowance {
    remaining,
    retry_after_secs: (remaining == 0).then_some(retry_after),
  })
}

/// How many profiles the browser admits now, for the create dialog. The
/// answer is kept briefly. `None` when the browser cannot say.
#[tauri::command]
pub async fn get_profile_creation_allowance() -> Option<ProfileCreationAllowance> {
  if let Some((asked, allowance)) = *CREATION_ALLOWANCE.lock().unwrap_or_else(|e| e.into_inner()) {
    if asked.elapsed() < CREATION_ALLOWANCE_TTL {
      return Some(allowance);
    }
  }
  let token = crate::cloud_auth::CLOUD_AUTH.get_wayfern_token().await;
  let allowance = status_allowance(token)
    .await
    .filter(|allowance| allowance.retry_after_secs != Some(0))?;
  *CREATION_ALLOWANCE.lock().unwrap_or_else(|e| e.into_inner()) =
    Some((std::time::Instant::now(), allowance));
  Some(allowance)
}

/// The error for a browser that quit before it started, from the reason it
/// wrote to the launch result.
fn early_exit_error(
  result: Option<&crate::wayfern_identity_storage::LaunchResult>,
  status: &std::process::ExitStatus,
) -> String {
  let exited = result.filter(|result| result.launch.as_deref() == Some("exited"));
  match exited.and_then(|result| result.reason.as_deref()) {
    Some("termsRequired") => {
      // The cached answer was wrong for this browser; ask it again next time.
      crate::wayfern_terms::WayfernTermsManager::instance().forget_answers();
      crate::backend_error("WAYFERN_TERMS_REQUIRED")
    }
    Some("instanceLimit") => crate::backend_error("WAYFERN_INSTANCE_LIMIT_REACHED"),
    Some("installIncomplete") => crate::backend_error("WAYFERN_REINSTALLING"),
    Some("planRequired") => crate::backend_error_with_detail(
      "WAYFERN_CROSS_OS_REQUIRES_PLAN",
      exited
        .and_then(|result| result.operating_system.as_deref())
        .unwrap_or("another operating system"),
    ),
    _ => crate::backend_error_with_detail("WAYFERN_BROWSER_EXITED", status.to_string()),
  }
}

/// Whether the browser quit because files of its install are missing.
fn install_incomplete(result: Option<&crate::wayfern_identity_storage::LaunchResult>) -> bool {
  result.is_some_and(|result| {
    result.launch.as_deref() == Some("exited")
      && result.reason.as_deref() == Some("installIncomplete")
  })
}

/// Stop counting the Wayfern `version` the browser found incomplete, and
/// download the published build again.
fn reinstall(app_handle: &AppHandle, version: &str) {
  crate::downloader::discard_install("wayfern", version);
  let app_handle = app_handle.clone();
  tauri::async_runtime::spawn(async move {
    if let Err(e) = download_supported(&app_handle).await {
      log::warn!("Wayfern reinstall failed err=\"{e}\"");
    }
  });
}

/// The error for a launch the browser refused, from the result's reason code.
fn launch_refusal_error(result: &crate::wayfern_identity_storage::LaunchResult) -> String {
  match result.reason.as_deref() {
    Some("planRequired") => crate::backend_error_with_detail(
      "WAYFERN_CROSS_OS_REQUIRES_PLAN",
      result
        .operating_system
        .as_deref()
        .unwrap_or("another operating system"),
    ),
    Some("planUnavailable") => crate::backend_error("WAYFERN_PLAN_CHECK_UNAVAILABLE"),
    Some("busy" | "notDerived" | "notCommitted") => crate::backend_error("WAYFERN_BROWSER_BUSY"),
    _ => crate::backend_error_with_detail(
      "WAYFERN_IDENTITY_REFUSED",
      result
        .detail
        .as_deref()
        .or(result.reason.as_deref())
        .unwrap_or("the browser refused the launch identity"),
    ),
  }
}

/// Whether the browser started without the profile's edits because the plan
/// could not be checked.
fn overrides_dropped_for_plan_check(
  result: &crate::wayfern_identity_storage::LaunchResult,
) -> bool {
  result.overrides.as_deref() == Some("dropped")
    && matches!(
      result.overrides_reason.as_deref(),
      Some("planUnavailable" | "planUnknown")
    )
}

/// How long the browser may take to report the launch token's standing.
const LAUNCH_TOKEN_REPORT_WAIT: Duration = Duration::from_secs(60);

/// Renew `token` when the launch result says it grants no plan, or that the
/// plan's limit of running browsers stopped the launch. The browser writes the
/// token's standing once it has verified it, which can be after the first
/// window, so the result is read again until it says.
fn renew_token_on_refusal(result_file: PathBuf, profile_id: uuid::Uuid, token: String) {
  tauri::async_runtime::spawn(async move {
    let deadline = std::time::Instant::now() + LAUNCH_TOKEN_REPORT_WAIT;
    loop {
      let result = crate::wayfern_identity_storage::read_launch_result(&result_file, &profile_id);
      let exited = result
        .as_ref()
        .is_some_and(|result| result.launch.as_deref() == Some("exited"));
      let refused = result.as_ref().is_some_and(|result| {
        result.token.as_deref() == Some("refused")
          || (exited && result.reason.as_deref() == Some("instanceLimit"))
      });
      if refused {
        crate::cloud_auth::CLOUD_AUTH
          .renew_refused_wayfern_token(&token)
          .await;
        return;
      }
      let settled = exited || result.as_ref().is_some_and(|result| result.token.is_some());
      if settled || std::time::Instant::now() >= deadline {
        return;
      }
      tokio::time::sleep(Duration::from_secs(1)).await;
    }
  });
}

/// Remove the edits the browser could not apply from the stored profile, so
/// the next launch does not send them again. Not an edit of the person's, so
/// `updated_at` stays and sync is not woken.
fn forget_dropped_overrides(profile: &BrowserProfile, dropped: &[String]) {
  if dropped.is_empty() {
    return;
  }
  log::warn!(
    "Overrides not applied by the browser, removed from the profile profile={} properties={dropped:?}",
    profile.id
  );
  let saved = crate::profile::ProfileManager::instance().update_stored(&profile.id, |stored| {
    let mut changed = false;
    for property in dropped {
      changed |= crate::browser_runner::remove_override(stored, property);
    }
    changed
  });
  if let Err(e) = saved {
    log::warn!(
      "Dropped overrides not saved profile={} err=\"{e}\"",
      profile.id
    );
  }
}

/// This launch's result, read when the browser quit before it started.
fn read_exit_result(
  result_file: Option<&Path>,
  profile_id: &uuid::Uuid,
) -> Option<crate::wayfern_identity_storage::LaunchResult> {
  result_file.and_then(|path| crate::wayfern_identity_storage::read_launch_result(path, profile_id))
}

/// Write the profile's persona file and return the switch that gives it to
/// the browser.
pub fn persona_switch(profile_path: &str, seed: &str, edits: Option<&str>) -> Option<String> {
  let edits: Vec<crate::wayfern_persona::PersonaField> = edits
    .map(str::trim)
    .filter(|edits| !edits.is_empty())
    .and_then(|edits| serde_json::from_str(edits).ok())
    .unwrap_or_default();
  let fields = crate::wayfern_persona::with_edits(seed, &edits);
  if fields.is_empty() {
    return None;
  }
  let path = Path::new(profile_path).join("wayfern-persona.json");
  let body = serde_json::to_vec(&crate::wayfern_persona::document(&fields)).ok()?;
  if let Err(e) = std::fs::write(&path, body) {
    log::warn!(
      "Persona write failed, browser offers no fill entries path={} err=\"{e}\"",
      path.display()
    );
    return None;
  }
  crate::app_dirs::restrict_to_owner(&path);
  let path = path.canonicalize().unwrap_or(path);
  Some(format!("--wayfern-profile-persona={}", path.display()))
}

/// The folder in the profile directory that holds a copy of the camera source,
/// so the source travels with the profile to every machine.
const CARRIED_CAMERA_DIR: &str = "Camera Source";

/// The last component of a path written on any OS.
fn path_file_name(path: &str) -> Option<&str> {
  path
    .rsplit(['/', '\\'])
    .next()
    .filter(|name| !name.is_empty() && *name != "." && *name != "..")
}

/// The camera source for a launch. The configured file is an absolute path on
/// the machine where it was chosen. When it is here, a copy goes into the
/// profile directory; when it is not, the copy that came with the profile is
/// used.
fn camera_source(profile_path: &Path, file: &str) -> String {
  let Some(name) = path_file_name(file) else {
    return file.to_string();
  };
  let carried_dir = profile_path.join(CARRIED_CAMERA_DIR);
  let carried = carried_dir.join(name);
  let source = Path::new(file);
  if source.is_file() {
    let current = match (std::fs::metadata(source), std::fs::metadata(&carried)) {
      (Ok(source), Ok(copy)) => {
        source.len() == copy.len()
          && matches!(
            (source.modified(), copy.modified()),
            (Ok(source), Ok(copy)) if copy >= source
          )
      }
      _ => false,
    };
    if !current {
      let _ = std::fs::remove_dir_all(&carried_dir);
      let copied =
        std::fs::create_dir_all(&carried_dir).and_then(|_| std::fs::copy(source, &carried));
      if let Err(e) = copied {
        log::warn!("Camera source not copied into the profile file={file} err=\"{e}\"");
      }
    }
    return file.to_string();
  }
  if carried.is_file() {
    return carried.to_string_lossy().to_string();
  }
  file.to_string()
}

/// The camera switches for a launch. A file that is not there is still passed,
/// so the camera serves dark frames rather than the computer's own camera; the
/// log line here names the file.
pub fn camera_switches(profile_path: &Path, config: &WayfernConfig) -> Vec<String> {
  let Some(file) = config
    .camera_file
    .as_deref()
    .map(str::trim)
    .filter(|file| !file.is_empty())
  else {
    return Vec::new();
  };
  let file = camera_source(profile_path, file);
  if !Path::new(&file).is_file() {
    log::warn!("Camera source missing, camera serves dark frames file={file}");
  }
  let mut switches = vec![format!("--wayfern-camera-file={file}")];
  if let Some(crop) = config
    .camera_crop
    .as_deref()
    .map(str::trim)
    .filter(|crop| !crop.is_empty())
  {
    if valid_camera_crop(crop) {
      switches.push(format!("--wayfern-camera-crop={crop}"));
    } else {
      log::warn!("Camera crop is not x,y,width,height, using the whole frame crop={crop:?}");
    }
  }
  switches
}

/// `x,y,width,height`, all non-negative integers, width and height non-zero.
fn valid_camera_crop(crop: &str) -> bool {
  let parts: Vec<&str> = crop.split(',').map(str::trim).collect();
  if parts.len() != 4 {
    return false;
  }
  let Ok(values) = parts
    .iter()
    .map(|part| part.parse::<u32>())
    .collect::<Result<Vec<_>, _>>()
  else {
    return false;
  };
  values[2] > 0 && values[3] > 0
}

/// The profile id inside a profile data path (`profiles/<uuid>/profile`, or an
/// ephemeral `<base>/<uuid>`), so a line names the profile and not the path.
fn profile_id_in_path(path: &str) -> String {
  Path::new(path)
    .components()
    .rev()
    .filter_map(|component| component.as_os_str().to_str())
    .find(|component| uuid::Uuid::parse_str(component).is_ok())
    .unwrap_or("unknown")
    .to_string()
}

/// How long a headless profile left behind by a crash is kept.
const STALE_HEADLESS_PROFILE: Duration = Duration::from_secs(24 * 60 * 60);

/// Where a headless browser keeps its throwaway profile: Donut's own cache,
/// not the system temp folder.
fn headless_profiles_root() -> PathBuf {
  let root = crate::app_dirs::cache_dir().join("headless");
  if let Ok(entries) = std::fs::read_dir(&root) {
    for entry in entries.flatten() {
      let stale = entry
        .metadata()
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age > STALE_HEADLESS_PROFILE);
      if stale {
        let _ = std::fs::remove_dir_all(entry.path());
      }
    }
  }
  root
}

pub(crate) struct HeadlessWayfern {
  child: tokio::process::Child,
  user_data_dir: PathBuf,
  page_ws_url: String,
  label: String,
}

impl HeadlessWayfern {
  /// `label` is `key=value` text saying what the browser is for.
  pub(crate) async fn start(
    manager: &WayfernManager,
    profile: &BrowserProfile,
    token: Option<&str>,
    label: &str,
  ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
    let started = std::time::Instant::now();
    // An older build runs as the newest installed one, which is the build the
    // profile moves to at its next launch.
    let version = installed_choice(
      &profile.version,
      !is_broken_install(&profile.version),
      newest_install(),
    )
    .ok_or_else(update_required)?;
    let supported;
    let profile = if version == profile.version {
      profile
    } else {
      supported = BrowserProfile {
        version,
        ..profile.clone()
      };
      &supported
    };
    let executable_path = BrowserRunner::instance()
      .get_browser_executable_path(profile)
      .map_err(|e| format!("Failed to get Wayfern executable path: {e}"))?;

    let port = WayfernManager::find_free_port().await?;

    let user_data_dir = headless_profiles_root().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&user_data_dir)?;

    // A document that names only the result file: the browser applies no
    // identity and reports why it quit there.
    let profile_path = user_data_dir.to_string_lossy().into_owned();
    let result_file = WayfernManager::clear_launch_result(&profile_path, profile);
    let identity_file = result_file.as_ref().and_then(|result_file| {
      WayfernManager::write_launch_identity(
        &profile_path,
        &json!({
          "profileSalt": profile.id.to_string(),
          "resultFile": result_file.to_string_lossy(),
        }),
      )
      .ok()
    });
    let mut cmd = TokioCommand::new(&executable_path);
    cmd
      .arg("--headless=new")
      .arg(format!("--remote-debugging-port={port}"))
      .arg(format!("--user-data-dir={}", user_data_dir.display()))
      .args(session_switches(false, identity_file.as_deref()));

    #[cfg(target_os = "linux")]
    cmd.arg("--no-sandbox").arg("--disable-dev-shm-usage");

    cmd
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::piped());
    if let Some(token) = token {
      cmd.env("WAYFERN_TOKEN", token);
    }

    let mut child = match cmd.spawn() {
      Ok(child) => child,
      Err(e) => {
        let _ = std::fs::remove_dir_all(&user_data_dir);
        let hint = if e.raw_os_error() == Some(14001) {
          ". This usually means the Visual C++ Redistributable is not installed. \
           Download it from https://aka.ms/vs/17/release/vc_redist.x64.exe"
        } else {
          ""
        };
        return Err(format!("Failed to spawn headless Wayfern: {e}{hint}").into());
      }
    };
    let output = BrowserOutput::watch(&mut child);
    if let (Some(result_file), Some(token)) = (&result_file, token) {
      renew_token_on_refusal(result_file.clone(), profile.id, token.to_string());
    }

    let mut session = Self {
      child,
      user_data_dir,
      page_ws_url: String::new(),
      label: label.to_string(),
    };

    let targets = match manager
      .wait_for_cdp_ready_while_running(
        port,
        &mut session.child,
        &output,
        result_file.as_deref(),
        &profile.id,
      )
      .await
    {
      Ok(targets) => targets,
      Err(e) => {
        session.stop().await;
        if install_incomplete(read_exit_result(result_file.as_deref(), &profile.id).as_ref()) {
          crate::downloader::discard_install("wayfern", &profile.version);
        }
        return Err(e);
      }
    };
    session.page_ws_url = targets
      .into_iter()
      .find_map(|target| target.websocket_debugger_url)
      .expect("CDP is ready only when a page has a socket");
    log::info!(
      "Headless browser started pid={} cdp_port={port} version={} {label} elapsed_ms={}",
      session.child.id().unwrap_or_default(),
      crate::log_redaction::Plain(&profile.version),
      started.elapsed().as_millis()
    );
    Ok(session)
  }

  pub(crate) fn page_ws_url(&self) -> &str {
    &self.page_ws_url
  }

  fn is_running(&mut self) -> bool {
    matches!(self.child.try_wait(), Ok(None))
  }

  pub(crate) async fn call(
    &self,
    manager: &WayfernManager,
    method: &str,
    params: serde_json::Value,
  ) -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
    manager
      .send_cdp_command(&self.page_ws_url, method, params)
      .await
  }

  pub(crate) async fn stop(mut self) {
    if let Some(pid) = self.child.id() {
      kill_browser_process(pid);
      let how = if tokio::time::timeout(Duration::from_secs(5), self.child.wait())
        .await
        .is_err()
      {
        let _ = self.child.start_kill();
        match tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await {
          Ok(_) => "killed",
          Err(_) => "still_running",
        }
      } else {
        "terminated"
      };
      log::info!(
        "Headless browser stopped pid={pid} how={how} {}",
        self.label
      );
    }
    let _ = std::fs::remove_dir_all(&self.user_data_dir);
  }
}

/// How a browser process ended up stopping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
  /// It shut itself down after `Browser.close`, so its session files are
  /// complete and the next launch can restore them.
  Closed,
  /// It exited on a termination request.
  Terminated,
  /// It had to be killed outright.
  Killed,
  /// Nothing this function did stopped it.
  StillRunning,
}

impl std::fmt::Display for StopOutcome {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(match self {
      Self::Closed => "closed",
      Self::Terminated => "terminated",
      Self::Killed => "killed",
      Self::StillRunning => "still_running",
    })
  }
}

/// Ask a process to exit: SIGTERM, which Chromium handles as a normal
/// shutdown, or `taskkill` without `/F`, which only reaches a process with a
/// window. The caller escalates when this is not enough.
fn terminate_process(pid: u32) {
  #[cfg(unix)]
  {
    use nix::sys::signal::{kill, Signal};
    use nix::unistd::Pid;
    let _ = kill(Pid::from_raw(pid as i32), Signal::SIGTERM);
  }
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let _ = std::process::Command::new("taskkill")
      .args(["/PID", &pid.to_string()])
      .creation_flags(CREATE_NO_WINDOW)
      .output();
  }
}

/// End a process without asking.
fn force_kill_process(pid: u32) {
  #[cfg(unix)]
  {
    use nix::sys::signal::{kill, Signal};
    use nix::unistd::Pid;
    let _ = kill(Pid::from_raw(pid as i32), Signal::SIGKILL);
  }
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let _ = std::process::Command::new("taskkill")
      .args(["/PID", &pid.to_string(), "/F"])
      .creation_flags(CREATE_NO_WINDOW)
      .output();
  }
}

/// Wait up to `limit` for `pid` to leave the process table.
async fn wait_for_exit(pid: u32, limit: Duration) -> bool {
  let started = std::time::Instant::now();
  loop {
    if !crate::proxy_storage::is_process_running(pid) {
      return true;
    }
    if started.elapsed() >= limit {
      return false;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
  }
}

/// Fingerprint fields the browser takes as dedicated parameters rather than as
/// overrides. They describe the exit IP, so they travel through their own
/// channel instead of being duplicated into `overrides`.
const GEO_PARAM_KEYS: [&str; 4] = ["timezone", "language", "latitude", "longitude"];

/// The `geo_proxy_signature` of a location a person or an API caller named.
/// Nothing resolves such a location again by itself.
pub const NAMED_LOCATION_SIGNATURE: &str = "v2:named";

/// Location fields donutbrowser owns end to end (`apply_geolocation` writes all
/// of them). Any of these the browser does not echo back after an identity is
/// applied is refilled from the stored fingerprint, so what donut persists
/// always carries the location the launch gate reads.
const LOCALE_CARRY_OVER_KEYS: [&str; 7] = [
  "timezone",
  "timezoneOffset",
  "language",
  "languages",
  "latitude",
  "longitude",
  "accuracy",
];

/// How the geolocation probe reaches this profile's exit.
///
/// Every variant either genuinely carries the traffic or refuses. There is no
/// "try it and see" arm on purpose: a probe that does not cross the profile's
/// upstream resolves THIS MACHINE'S address, and its location was then written
/// into the fingerprint as the exit's.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ProbeRoute {
  /// `reqwest` proxies this scheme itself. Carries the rewritten URL, so
  /// `httpstls` is already the `https` reqwest understands.
  Reqwest(String),
  /// A temporary local `donut-proxy` worker dials this upstream. Carries the
  /// URL the WORKER should dial, which is not always the stored one.
  Worker(String),
  /// The upstream is an Xray share link (VLESS, VMess, Trojan, Hysteria2),
  /// which no `donut-proxy` worker can speak. An Xray-core sidecar carries the
  /// hop and a `donut-proxy` worker fronts its loopback SOCKS5 endpoint, the
  /// same two-stage path `browser_runner` builds for such a launch. Carries the
  /// share link.
  Xray(String),
  /// Nothing available here carries this upstream. The probe is skipped and
  /// the fingerprint keeps no location at all, which is the only honest
  /// outcome: a location that is neither the user's nor the exit's is worse
  /// than none.
  Unroutable,
}

/// A probe transport built for one fingerprint generation, plus the temporary
/// workers that have to be stopped once the probe is done.
#[derive(Default)]
struct ProbeTransport {
  /// The proxy URL to hand `reqwest`, or `None` when nothing could carry the
  /// probe and it must be skipped rather than sent unproxied.
  proxy: Option<String>,
  donut_worker_id: Option<String>,
  xray_worker_id: Option<String>,
  /// The VPN worker the probe went through, given back after it.
  vpn: Option<crate::vpn_worker_runner::VpnWorkerStart>,
}

impl ProbeTransport {
  /// Stop everything this transport started. The `donut-proxy` worker goes
  /// first because it is the one holding connections open through the Xray
  /// sidecar behind it.
  async fn shutdown(self) {
    if let Some(id) = self.donut_worker_id {
      let _ = crate::proxy_runner::stop_proxy_process_because(&id, "geo_probe_done").await;
    }
    if let Some(id) = self.xray_worker_id {
      let _ = crate::xray_worker_runner::stop_xray_worker(&id).await;
    }
    if let Some(vpn) = self.vpn {
      crate::vpn_worker_runner::give_back(
        &vpn.config.id,
        &vpn.config.vpn_id,
        vpn.created,
        vpn.claim,
      )
      .await;
    }
  }
}

/// A new fingerprint and its identity id.
pub struct GeneratedFingerprint {
  /// The new fingerprint, as a flat camelCase JSON object, for the caller to
  /// show once.
  pub fingerprint: String,
  pub identity_id: String,
  /// `WayfernConfig::location` for the exit this device was generated
  /// against, or `None` when no location field was resolved.
  pub location: Option<String>,
  /// Whether fresh geolocation was resolved and applied. Callers must only
  /// stamp `geo_proxy_signature` when this is true.
  pub geolocation_applied: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(non_snake_case)]
pub struct WayfernLaunchResult {
  pub id: String,
  #[serde(alias = "process_id")]
  pub processId: Option<u32>,
  #[serde(alias = "profile_path")]
  pub profilePath: Option<String>,
  pub url: Option<String>,
  pub cdp_port: Option<u16>,
  /// The profile as stored after this launch, when the launch changed it.
  /// The caller saves this copy instead of its own.
  #[serde(skip)]
  pub stored_profile: Option<BrowserProfile>,
}

/// How long a started browser has to open its DevTools port.
const CDP_READY_LIMIT: Duration = Duration::from_secs(90);
/// How long one DevTools command may take to answer.
const CDP_COMMAND_LIMIT: Duration = Duration::from_secs(60);
/// How long a browser that agreed to close may take. On a busy computer
/// Chromium needs up to the 10 seconds that its own shutdown watchdog allows.
const CLOSE_WAIT: Duration = Duration::from_secs(12);
/// The same for one that did not answer: it may still have heard.
const UNANSWERED_CLOSE_WAIT: Duration = Duration::from_secs(5);

struct WayfernInstance {
  process_id: Option<u32>,
  profile_path: Option<String>,
  url: Option<String>,
  cdp_port: Option<u16>,
}

struct WayfernManagerInner {
  instances: HashMap<String, WayfernInstance>,
}

pub struct WayfernManager {
  inner: Arc<AsyncMutex<WayfernManagerInner>>,
  http_client: Client,
}

#[derive(Debug, Deserialize)]
struct CdpTarget {
  #[serde(rename = "type")]
  target_type: String,
  #[serde(rename = "webSocketDebuggerUrl")]
  websocket_debugger_url: Option<String>,
}

impl WayfernManager {
  fn new() -> Self {
    Self {
      inner: Arc::new(AsyncMutex::new(WayfernManagerInner {
        instances: HashMap::new(),
      })),
      // CDP is always on loopback. Disable env/system proxies so a Windows
      // WinHTTP/IE proxy (or HTTP_PROXY) cannot intercept /json/version and
      // return 502 Bad Gateway while the browser is actually listening.
      http_client: Client::builder()
        .timeout(Duration::from_secs(2))
        .no_proxy()
        .build()
        .expect("Failed to build reqwest client for wayfern_manager"),
    }
  }

  pub fn instance() -> &'static WayfernManager {
    &WAYFERN_MANAGER
  }

  #[allow(dead_code)]
  pub fn get_profiles_dir(&self) -> PathBuf {
    crate::app_dirs::profiles_dir()
  }

  #[allow(dead_code)]
  fn get_binaries_dir(&self) -> PathBuf {
    crate::app_dirs::binaries_dir()
  }

  pub(crate) async fn find_free_port() -> Result<u16, Box<dyn std::error::Error + Send + Sync>> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
  }

  /// Normalize fingerprint data from Wayfern CDP format to our storage format.
  /// Wayfern returns fields like fonts, webglParameters as JSON strings which we keep as-is.
  fn normalize_fingerprint(fingerprint: serde_json::Value) -> serde_json::Value {
    // Our storage format matches what Wayfern returns:
    // - fonts, plugins, mimeTypes, voices are JSON strings
    // - webglParameters, webgl2Parameters, etc. are JSON strings
    // The form displays them as JSON text areas, so no conversion needed.
    fingerprint
  }

  /// Denormalize fingerprint data from our storage format to Wayfern CDP format.
  /// Wayfern expects certain fields as JSON strings.
  fn denormalize_fingerprint(fingerprint: serde_json::Value) -> serde_json::Value {
    // Our storage format matches what Wayfern expects:
    // - fonts, plugins, mimeTypes, voices are JSON strings
    // - webglParameters, webgl2Parameters, etc. are JSON strings
    // So no conversion is needed
    fingerprint
  }

  /// The window size to open at, from the stored fingerprint, so the window
  /// has the profile's size.
  ///
  /// Keys, in order of preference:
  /// 1. `windowOuterWidth` / `windowOuterHeight`: the window size.
  /// 2. `screenAvailWidth` / `screenAvailHeight`: the usable screen area.
  /// 3. `screenWidth` / `screenHeight`: the full screen.
  ///
  /// Returns `None` when the fingerprint carries no usable dimensions, leaving
  /// Chromium's default untouched. The fingerprint JSON may be the bare object
  /// or the legacy `{ "fingerprint": {...} }` wrapper.
  fn window_size_from_fingerprint(fingerprint_json: &str) -> Option<(u32, u32)> {
    let obj = Self::fingerprint_object(fingerprint_json)?;

    // Accept both numeric and stringified numbers (Wayfern emits numbers, but a
    // CDP echo or older saved fingerprint may stringify them).
    let read = |key: &str| -> Option<u32> {
      let v = obj.get(key)?;
      v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .filter(|n| *n > 0)
        .map(|n| n as u32)
    };
    let pair = |w: &str, h: &str| -> Option<(u32, u32)> { Some((read(w)?, read(h)?)) };

    pair("windowOuterWidth", "windowOuterHeight")
      .or_else(|| pair("screenAvailWidth", "screenAvailHeight"))
      .or_else(|| pair("screenWidth", "screenHeight"))
  }

  /// The fingerprint value a stored `WayfernConfig::fingerprint` string holds:
  /// the object itself, or the one nested in the legacy
  /// `{ "fingerprint": {...} }` wrapper some old profiles carry.
  ///
  /// The single place that shape is resolved. Everything that reads a stored
  /// fingerprint goes through this or through [`Self::fingerprint_object`], so
  /// no two readers can end up disagreeing about which shapes count.
  fn unwrap_stored_fingerprint(stored: &serde_json::Value) -> &serde_json::Value {
    stored.get("fingerprint").unwrap_or(stored)
  }

  /// Parse a stored fingerprint JSON into its object, tolerating the legacy
  /// `{ "fingerprint": {...} }` wrapper some old profiles carry.
  ///
  /// Shared with `fingerprint_consistency`, which reads the timezone and
  /// language it compares against the measured exit through this exact
  /// accessor. Two readers with their own idea of the stored shape is how the
  /// gate came to report "this profile declares no timezone" for a wrapped
  /// fingerprint whose launch presented the timezone nested one level down.
  pub fn fingerprint_object(
    fingerprint_json: &str,
  ) -> Option<serde_json::Map<String, serde_json::Value>> {
    let parsed: serde_json::Value = serde_json::from_str(fingerprint_json).ok()?;
    Self::unwrap_stored_fingerprint(&parsed)
      .as_object()
      .cloned()
  }

  /// The fingerprint this launch gives the browser, built from what the
  /// profile stores. Pure, so a test can check the payload without a browser.
  ///
  /// It never invents a field: a stored fingerprint without a timezone gives
  /// a payload without one.
  pub(crate) fn launch_fingerprint_payload(
    fingerprint_json: &str,
  ) -> Result<serde_json::Value, String> {
    let stored: serde_json::Value = serde_json::from_str(fingerprint_json)
      .map_err(|e| format!("Failed to parse stored fingerprint JSON: {e}"))?;

    // Denormalize for Wayfern CDP (arrays/objects travel as JSON strings).
    let mut payload =
      Self::denormalize_fingerprint(Self::unwrap_stored_fingerprint(&stored).clone());

    // Normalize languages: a comma-separated string becomes the array the
    // browser expects.
    if let Some(obj) = payload.as_object_mut() {
      if let Some(serde_json::Value::String(s)) = obj.get("languages").cloned() {
        let arr: Vec<&str> = s.split(',').map(|l| l.trim()).collect();
        obj.insert("languages".to_string(), json!(arr));
      }
    }

    Ok(payload)
  }

  /// A stored JSON object field (`identity_overrides`, `location`), or an
  /// empty map when absent or unparsable.
  pub fn stored_object(json: Option<&str>) -> serde_json::Map<String, serde_json::Value> {
    json.and_then(Self::fingerprint_object).unwrap_or_default()
  }

  /// `base` with the fields of `named` written over it. A named timezone
  /// brings its own offset, which follows from it, and a named language its
  /// own ladder unless `named` gives one: a value left from the old place
  /// would contradict the new one.
  pub fn merged_location(base: Option<&str>, named: &str) -> Option<String> {
    let named = Self::stored_object(Some(named));
    let mut location = Self::stored_object(base);
    location.extend(named.clone());
    if let Some(offset) = named
      .get("timezone")
      .and_then(serde_json::Value::as_str)
      .and_then(Self::timezone_offset_minutes)
    {
      location.insert("timezoneOffset".to_string(), json!(offset));
    }
    if let (Some(language), false) = (
      named.get("language").and_then(serde_json::Value::as_str),
      named.contains_key("languages"),
    ) {
      location.insert(
        "languages".to_string(),
        json!([language, Self::base_language(language)]),
      );
    }
    (!location.is_empty())
      .then(|| serde_json::to_string(&location).ok())
      .flatten()
  }

  /// Whether a routed profile's location was never resolved through its
  /// route: no signature, and the exit decides the location (no pinned IP,
  /// not off). Such a location is the one the identity was made with, for a
  /// profile made before this computer could reach its exit the location of
  /// this computer's network.
  pub fn location_never_resolved(profile: &BrowserProfile) -> bool {
    let Some(config) = profile.wayfern_config.as_ref() else {
      return false;
    };
    (config.identity_id.is_some() || config.fingerprint.is_some())
      && config.geo_proxy_signature.is_none()
      && (profile.proxy_id.is_some() || profile.vpn_id.is_some())
      && !matches!(
        config.geoip,
        Some(serde_json::Value::Bool(false)) | Some(serde_json::Value::String(_))
      )
  }

  /// The exit-derived location fields a device object carries, in the shape
  /// `WayfernConfig::location` stores; `None` when it carries none.
  pub fn location_of(device: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let mut location = serde_json::Map::new();
    for key in LOCALE_CARRY_OVER_KEYS {
      if let Some(value) = device.get(key) {
        if !value.is_null() {
          location.insert(key.to_string(), value.clone());
        }
      }
    }
    if location.is_empty() {
      None
    } else {
      serde_json::to_string(&location).ok()
    }
  }

  /// Edits from a whole fingerprint that an API or MCP caller gave for an
  /// identity profile: every field it names, except the reserved keys and the
  /// location keys, which go in `location`.
  pub fn overrides_from_explicit_fingerprint(
    fingerprint: &serde_json::Map<String, serde_json::Value>,
  ) -> serde_json::Map<String, serde_json::Value> {
    let mut overrides = serde_json::Map::new();
    for (key, value) in fingerprint {
      if GEO_PARAM_KEYS.contains(&key.as_str())
        || LOCALE_CARRY_OVER_KEYS.contains(&key.as_str())
        || value.is_null()
      {
        continue;
      }
      overrides.insert(key.clone(), value.clone());
    }
    overrides
  }

  /// The offset of `timezone` from UTC in minutes, in the sign convention
  /// `Date.prototype.getTimezoneOffset` uses (positive west of UTC), or `None`
  /// when the IANA name does not parse.
  ///
  /// It reads the offset AT THE CURRENT INSTANT, so a zone that observes DST
  /// answers differently either side of a transition. That is what a browser
  /// reports too.
  fn timezone_offset_minutes(timezone: &str) -> Option<i32> {
    use chrono::Offset;
    let tz = timezone.parse::<chrono_tz::Tz>().ok()?;
    let offset_seconds = chrono::Utc::now()
      .with_timezone(&tz)
      .offset()
      .fix()
      .local_minus_utc();
    Some(-(offset_seconds / 60))
  }

  /// The bare language subtag of a BCP 47 tag (`de-DE` -> `de`), which is the
  /// second entry of the `languages` ladder donut builds. `Locale::language` is
  /// itself the first `-`-separated part of the tag, so this reproduces it.
  fn base_language(locale: &str) -> &str {
    locale.split('-').next().unwrap_or(locale)
  }

  /// The `setIdentity` geolocation parameters carried by a stored fingerprint.
  fn geo_params(
    fingerprint: &serde_json::Map<String, serde_json::Value>,
  ) -> serde_json::Map<String, serde_json::Value> {
    let mut params = serde_json::Map::new();
    for key in GEO_PARAM_KEYS {
      if let Some(value) = fingerprint.get(key) {
        if !value.is_null() {
          params.insert(key.to_string(), value.clone());
        }
      }
    }
    params
  }

  /// One of Wayfern's five `operatingSystem` names, or `None` for anything
  /// else. Unknown names are not guessed at: the caller treats `None` as "donut
  /// does not know what this profile claims" and lets the browser decide.
  pub(crate) fn normalize_os_name(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
      "windows" => Some("windows"),
      "macos" => Some("macos"),
      "linux" => Some("linux"),
      "android" => Some("android"),
      "ios" => Some("ios"),
      _ => None,
    }
  }

  /// The OS a `navigator.platform` value names. `Linux armv8l` and `aarch64`
  /// read as android, so they are tested before plain `Linux`.
  fn os_from_platform(platform: &str) -> Option<&'static str> {
    if platform.contains("Win") {
      Some("windows")
    } else if platform.contains("Mac") {
      Some("macos")
    } else if platform.contains("iPhone") || platform.contains("iPad") {
      Some("ios")
    } else if platform.contains("Android")
      || platform.contains("Linux armv")
      || platform.contains("aarch64")
    {
      Some("android")
    } else if platform.contains("Linux") {
      Some("linux")
    } else {
      None
    }
  }

  /// The OS this profile claims, or `None` when nothing on it says so.
  ///
  /// `WayfernConfig::os` is authoritative because it is what generation was
  /// asked for; the stored fingerprint's `platform` is the fallback for
  /// profiles created before that field existed. Deliberately conservative — an
  /// unrecognised value on either yields `None` rather than a guess, because
  /// the only caller uses this to REFUSE a launch.
  fn claimed_operating_system(
    config: &WayfernConfig,
    stored: Option<&serde_json::Map<String, serde_json::Value>>,
  ) -> Option<&'static str> {
    if let Some(os) = config.os.as_deref().and_then(Self::normalize_os_name) {
      return Some(os);
    }
    stored
      .and_then(|fp| fp.get("platform"))
      .and_then(|v| v.as_str())
      .and_then(Self::os_from_platform)
  }

  /// Translate a refused apply into a code the frontend can explain.
  fn apply_failure_error(detail: &str, claimed_os: Option<&str>) -> String {
    wayfern_failure(detail, "WAYFERN_FINGERPRINT_APPLY_FAILED", claimed_os)
  }

  /// The launch file for this profile, given through `--wayfern-identity-file`.
  /// `None` for a stored device payload, no identity or no timezone.
  ///
  /// `native_os` is `BrowserProfile::native_os`: the OS a profile with no OS
  /// set was created for, which stays its OS on every machine.
  pub fn launch_identity_document(
    config: &WayfernConfig,
    native_os: &str,
  ) -> Option<serde_json::Value> {
    if config.fingerprint.is_some() {
      return None;
    }
    let identity_id = config
      .identity_id
      .as_deref()
      .map(str::trim)
      .filter(|id| !id.is_empty())?;
    // A profile with no OS set keeps the OS of the machine that created it.
    let os = Self::claimed_operating_system(config, None).unwrap_or(native_os);
    let location = Self::stored_object(config.location.as_deref());
    let geo = Self::geo_params(&location);
    let timezone = geo
      .get("timezone")
      .and_then(|v| v.as_str())
      .filter(|tz| !tz.is_empty())?;

    let mut document = serde_json::Map::new();
    document.insert("identityId".to_string(), json!(identity_id));
    document.insert("operatingSystem".to_string(), json!(os));
    document.insert("timezone".to_string(), json!(timezone));
    if let Some(language) = geo
      .get("language")
      .and_then(|v| v.as_str())
      .filter(|l| !l.is_empty())
    {
      document.insert("language".to_string(), json!(language));
    }
    if let (Some(latitude), Some(longitude)) = (
      geo.get("latitude").and_then(|v| v.as_f64()),
      geo.get("longitude").and_then(|v| v.as_f64()),
    ) {
      document.insert("latitude".to_string(), json!(latitude));
      document.insert("longitude".to_string(), json!(longitude));
    }
    let overrides = Self::stored_object(config.identity_overrides.as_deref());
    if !overrides.is_empty() {
      document.insert(
        "overrides".to_string(),
        serde_json::Value::Object(overrides),
      );
    }
    Some(serde_json::Value::Object(document))
  }

  /// The `Wayfern.setIdentity` parameters of an identity profile: the id, the
  /// OS, the user's edits and the stored location. `None` for a profile that
  /// stores a device payload or no id.
  fn identity_params(
    config: &WayfernConfig,
    native_os: &str,
  ) -> Option<serde_json::Map<String, serde_json::Value>> {
    if config.fingerprint.is_some() {
      return None;
    }
    let identity_id = config
      .identity_id
      .as_deref()
      .map(str::trim)
      .filter(|id| !id.is_empty())?;
    let os = Self::claimed_operating_system(config, None).unwrap_or(native_os);
    let mut params = serde_json::Map::new();
    params.insert("identityId".to_string(), json!(identity_id));
    params.insert("operatingSystem".to_string(), json!(os));
    let overrides = Self::stored_object(config.identity_overrides.as_deref());
    if !overrides.is_empty() {
      params.insert(
        "overrides".to_string(),
        serde_json::Value::Object(overrides),
      );
    }
    params.extend(Self::geo_params(&Self::stored_object(
      config.location.as_deref(),
    )));
    Some(params)
  }

  /// The device in an identity answer, with the stored location filling the
  /// location fields the answer leaves out. `None` when the answer carries no
  /// device.
  fn identity_view(
    answer: &serde_json::Value,
    location: &serde_json::Map<String, serde_json::Value>,
  ) -> Option<serde_json::Map<String, serde_json::Value>> {
    let mut view = answer
      .get("identity")?
      .as_object()
      .filter(|device| !device.is_empty())?
      .clone();
    for key in LOCALE_CARRY_OVER_KEYS {
      if let Some(value) = location.get(key).filter(|_| !view.contains_key(key)) {
        view.insert(key.to_string(), value.clone());
      }
    }
    Some(view)
  }

  /// Write the launch identity into the profile directory and return the
  /// absolute path the browser is given. Private to the user on Unix: the
  /// document names the identity and the user's overrides.
  fn write_launch_identity(
    profile_path: &str,
    document: &serde_json::Value,
  ) -> Result<PathBuf, String> {
    let dir = PathBuf::from(profile_path);
    std::fs::create_dir_all(&dir)
      .map_err(|e| format!("could not create the profile directory for the identity file: {e}"))?;
    let path = dir.join(LAUNCH_IDENTITY_FILE);
    let body = serde_json::to_vec(document)
      .map_err(|e| format!("could not encode the identity document: {e}"))?;
    #[cfg(unix)]
    {
      use std::io::Write;
      use std::os::unix::fs::OpenOptionsExt;
      let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| format!("could not write the identity file: {e}"))?;
      file
        .write_all(&body)
        .map_err(|e| format!("could not write the identity file: {e}"))?;
    }
    #[cfg(not(unix))]
    {
      std::fs::write(&path, &body)
        .map_err(|e| format!("could not write the identity file: {e}"))?;
    }
    let path = path.canonicalize().unwrap_or(path);
    Ok(path)
  }

  /// Delete the result file a previous launch left and return the absolute
  /// path the browser writes this launch's result to. `None` when the old file
  /// cannot be removed, so it can never be read as this launch's result.
  fn clear_launch_result(profile_path: &str, profile: &BrowserProfile) -> Option<PathBuf> {
    let dir = PathBuf::from(profile_path);
    if let Err(e) = std::fs::create_dir_all(&dir) {
      log::warn!(
        "Profile directory not created for the launch result profile={} err=\"{e}\"",
        profile.id
      );
      return None;
    }
    let path = dir.canonicalize().unwrap_or(dir).join(LAUNCH_RESULT_FILE);
    match std::fs::remove_file(&path) {
      Ok(()) => Some(path),
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(path),
      Err(e) => {
        log::warn!(
          "Old launch result not removed profile={} err=\"{e}\"",
          profile.id
        );
        None
      }
    }
  }

  /// Add the OS from the launch result to a cross-OS refusal.
  fn with_refused_claim(
    error: Box<dyn std::error::Error + Send + Sync>,
    result: Option<&crate::wayfern_identity_storage::LaunchResult>,
  ) -> Box<dyn std::error::Error + Send + Sync> {
    if !error
      .to_string()
      .contains("\"WAYFERN_CROSS_OS_REQUIRES_PLAN\"")
    {
      return error;
    }
    match result.and_then(|result| result.operating_system.as_deref()) {
      Some(os) => crate::backend_error_with_detail("WAYFERN_CROSS_OS_REQUIRES_PLAN", os).into(),
      None => error,
    }
  }

  /// Read this launch's result and store the config it returns.
  fn store_launch_result(
    profile: &BrowserProfile,
    sent: &WayfernConfig,
    result_file: Option<&Path>,
  ) -> (
    Option<crate::wayfern_identity_storage::LaunchResult>,
    Option<BrowserProfile>,
  ) {
    let Some(result) = result_file
      .and_then(|path| crate::wayfern_identity_storage::read_launch_result(path, &profile.id))
    else {
      return (None, None);
    };
    let stored = crate::wayfern_identity_storage::store_launch_result(profile, sent, &result);
    (Some(result), stored)
  }

  /// Whether the browser started on the identity the launcher gave it.
  fn launch_identity_verdict(
    document: &serde_json::Value,
    observed: Option<&serde_json::Value>,
    cdp_error: Option<&str>,
    result: Option<&crate::wayfern_identity_storage::LaunchResult>,
  ) -> Result<&'static str, String> {
    match result.map(|result| (result.launch.as_deref(), result)) {
      Some((Some("refused"), result)) => return Err(launch_refusal_error(result)),
      Some((Some("applied"), _)) => {
        return Ok("the browser reports the launch identity as applied")
      }
      _ => {}
    }
    let expected_id = document["identityId"].as_str().unwrap_or_default();
    let observed_id = observed.and_then(|o| o["identityId"].as_str());
    if !expected_id.is_empty() && observed_id == Some(expected_id) {
      return Ok("the browser reports the identity");
    }
    let Some(observed) = observed else {
      return Err(match cdp_error {
        Some(error) => format!("Wayfern.getIdentity failed: {error}"),
        None => "the browser exposed no page target to verify the identity on".to_string(),
      });
    };
    let identity = &observed["identity"];
    let same = |key: &str| identity[key].as_str() == document[key].as_str();
    let platform = identity["platform"].as_str().unwrap_or_default();
    let os_matches = Self::os_from_platform(platform) == document["operatingSystem"].as_str();
    if same("timezone") && (document.get("language").is_none() || same("language")) && os_matches {
      return Ok("the running device matches the document's timezone, language and platform");
    }
    Err(format!(
      "the browser reports identity {} (timezone {}, language {}, platform {}) instead of {expected_id} ({}, {}, {})",
      observed_id.unwrap_or("none"),
      identity["timezone"].as_str().unwrap_or("unknown"),
      identity["language"].as_str().unwrap_or("unknown"),
      if platform.is_empty() { "unknown" } else { platform },
      document["timezone"].as_str().unwrap_or("unknown"),
      document["language"].as_str().unwrap_or("any"),
      document["operatingSystem"].as_str().unwrap_or("unknown"),
    ))
  }

  /// Wait until the browser answers CDP with a page. `result_file` is where
  /// it reports why it quit, for the profile `profile_id`.
  async fn wait_for_cdp_ready_while_running(
    &self,
    port: u16,
    child: &mut tokio::process::Child,
    output: &BrowserOutput,
    result_file: Option<&Path>,
    profile_id: &uuid::Uuid,
  ) -> Result<Vec<CdpTarget>, Box<dyn std::error::Error + Send + Sync>> {
    self
      .wait_for_cdp_ready_within(
        port,
        child,
        output,
        result_file,
        profile_id,
        CDP_READY_LIMIT,
      )
      .await
  }

  async fn wait_for_cdp_ready_within(
    &self,
    port: u16,
    child: &mut tokio::process::Child,
    output: &BrowserOutput,
    result_file: Option<&Path>,
    profile_id: &uuid::Uuid,
    limit: Duration,
  ) -> Result<Vec<CdpTarget>, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("http://127.0.0.1:{port}/json/version");
    let delay = Duration::from_millis(500);
    // A refused connection can take seconds on Windows, so the wait is bounded
    // by time, not by a count of tries.
    let deadline = std::time::Instant::now() + limit;

    let pid = child.id().unwrap_or_default();
    let mut last_error: Option<String> = None;
    let mut attempt = 0u32;
    while std::time::Instant::now() < deadline {
      attempt += 1;
      if let Ok(Some(status)) = child.try_wait() {
        let result = read_exit_result(result_file, profile_id);
        let said = output.settle(EXIT_OUTPUT_WAIT).await;
        log::warn!(
          "Browser exited before CDP was ready pid={pid} cdp_port={port} status=\"{status}\" reason={:?} {said}",
          result.as_ref().and_then(|result| result.reason.as_deref())
        );
        return Err(early_exit_error(result.as_ref(), &status).into());
      }
      match self.http_client.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => {
          log::debug!("CDP port open pid={pid} cdp_port={port} attempts={attempt}");
          return self
            .wait_for_page_targets_while_running(port, child, output, result_file, profile_id)
            .await;
        }
        Ok(resp) => {
          last_error = Some(format!("HTTP {} from {url}", resp.status()));
          tokio::time::sleep(delay).await;
        }
        Err(e) => {
          last_error = Some(format!("request failed: {e}"));
          tokio::time::sleep(delay).await;
        }
      }
    }

    let detail = last_error.unwrap_or_else(|| "no attempts completed".to_string());
    log::warn!(
      "Browser did not answer CDP pid={pid} cdp_port={port} attempts={attempt} err=\"{detail}\" {}",
      output.summary()
    );
    Err(
      serde_json::json!({
        "code": "WAYFERN_NOT_RESPONDING",
        "params": {
          "seconds": limit.as_secs().to_string(),
          "detail": format!("CDP not ready on port {port}: {detail}"),
        }
      })
      .to_string()
      .into(),
    )
  }

  // The control port can open before the first tab. Both launch paths must
  // wait for a page socket before they apply or check the fingerprint.
  async fn wait_for_page_targets_while_running(
    &self,
    port: u16,
    child: &mut tokio::process::Child,
    output: &BrowserOutput,
    result_file: Option<&Path>,
    profile_id: &uuid::Uuid,
  ) -> Result<Vec<CdpTarget>, Box<dyn std::error::Error + Send + Sync>> {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let pid = child.id().unwrap_or_default();
    loop {
      if let Ok(Some(status)) = child.try_wait() {
        let result = read_exit_result(result_file, profile_id);
        let said = output.settle(EXIT_OUTPUT_WAIT).await;
        log::warn!(
          "Browser exited before a page was ready pid={pid} cdp_port={port} status=\"{status}\" reason={:?} {said}",
          result.as_ref().and_then(|result| result.reason.as_deref())
        );
        return Err(early_exit_error(result.as_ref(), &status).into());
      }
      let detail = match self.get_cdp_targets(port).await {
        Ok(mut targets) => {
          targets.retain(|target| {
            target.target_type == "page"
              && target
                .websocket_debugger_url
                .as_ref()
                .is_some_and(|url| !url.is_empty())
          });
          if !targets.is_empty() {
            return Ok(targets);
          }
          "the browser reported no page target with a socket".to_string()
        }
        Err(e) => e.to_string(),
      };
      if std::time::Instant::now() >= deadline {
        log::warn!(
          "Browser opened no page pid={pid} cdp_port={port} err=\"{detail}\" {}",
          output.summary()
        );
        return Err(
          crate::backend_error_with_detail(
            "WAYFERN_FINGERPRINT_APPLY_FAILED",
            format!("No page target found for CDP: {detail}"),
          )
          .into(),
        );
      }
      tokio::time::sleep(Duration::from_millis(100)).await;
    }
  }

  async fn get_cdp_targets(
    &self,
    port: u16,
  ) -> Result<Vec<CdpTarget>, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("http://127.0.0.1:{port}/json");
    let resp = self
      .http_client
      .get(&url)
      .send()
      .await?
      .error_for_status()?;
    let targets: Vec<CdpTarget> = resp.json().await?;
    Ok(targets)
  }

  pub(crate) async fn send_cdp_command(
    &self,
    ws_url: &str,
    method: &str,
    params: serde_json::Value,
  ) -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
    match tokio::time::timeout(CDP_COMMAND_LIMIT, self.cdp_exchange(ws_url, method, params)).await {
      Ok(result) => result,
      Err(_) => Err(
        format!(
          "CDP command {method} got no answer in {} s",
          CDP_COMMAND_LIMIT.as_secs()
        )
        .into(),
      ),
    }
  }

  async fn cdp_exchange(
    &self,
    ws_url: &str,
    method: &str,
    params: serde_json::Value,
  ) -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
    let (mut ws_stream, _) = connect_async(ws_url).await?;

    let command = json!({
      "id": 1,
      "method": method,
      "params": params
    });

    use futures_util::sink::SinkExt;
    use futures_util::stream::StreamExt;

    ws_stream
      .send(Message::Text(command.to_string().into()))
      .await?;

    while let Some(msg) = ws_stream.next().await {
      match msg? {
        Message::Text(text) => {
          let response: serde_json::Value = serde_json::from_str(text.as_str())?;
          if response.get("id") == Some(&json!(1)) {
            if let Some(error) = response.get("error") {
              return Err(format!("CDP error: {}", error).into());
            }
            return Ok(response.get("result").cloned().unwrap_or(json!({})));
          }
        }
        Message::Close(_) => break,
        _ => {}
      }
    }

    Err("No response received from CDP".into())
  }

  /// Stable signature describing what determines this profile's geolocation
  /// (timezone, latitude/longitude, language): the geoip mode first, then the
  /// VPN, the proxy, or a direct connection. Compared across creation and
  /// launch to detect a change. The VPN case keys off `vpn_id` rather than the
  /// per-launch local port, and the proxy case off type/host/port/username so
  /// that editing the proxy is also caught.
  pub fn geo_signature(
    proxy: Option<&crate::browser::ProxySettings>,
    vpn_id: Option<&str>,
    geoip: Option<&serde_json::Value>,
  ) -> String {
    // The "v2:" prefix invalidates every signature stamped before geolocation
    // failures stopped being stamped: those may describe fingerprints that
    // silently carry the host's location, so each pre-v2 profile gets one
    // launch-time refresh and is re-stamped in the current format.
    let base = match geoip {
      Some(serde_json::Value::Bool(false)) => "off".to_string(),
      Some(serde_json::Value::String(ip)) if !ip.is_empty() => format!("ip:{ip}"),
      _ => {
        if let Some(id) = vpn_id {
          format!("vpn:{id}")
        } else if let Some(p) = proxy {
          format!(
            "proxy:{}://{}@{}:{}",
            p.proxy_type.to_lowercase(),
            p.username.as_deref().unwrap_or(""),
            p.host,
            p.port
          )
        } else {
          "direct".to_string()
        }
      }
    };
    format!("v2:{base}")
  }

  /// Apply timezone/geolocation fields to a fingerprint object from the proxy's
  /// exit IP (or a fixed geoip IP). Mutates `fingerprint` in place. Returns true
  /// if fresh geolocation was fetched and applied, false if geolocation is
  /// disabled or could not be resolved (in which case only safe defaults are
  /// filled in). Shared by fingerprint generation and the launch-time refresh
  /// so both produce identical location data.
  async fn apply_geolocation(
    fingerprint: &mut serde_json::Value,
    proxy: Option<&str>,
    geoip: Option<&serde_json::Value>,
  ) -> bool {
    match Self::resolve_geolocation(proxy, geoip).await {
      Some(geo) => {
        Self::write_geolocation(fingerprint, &geo);
        true
      }
      None => false,
    }
  }

  /// The exit's location, or None when geolocation is off or the exit could
  /// not be resolved.
  async fn resolve_geolocation(
    proxy: Option<&str>,
    geoip: Option<&serde_json::Value>,
  ) -> Option<crate::geolocation::Geolocation> {
    // Default to auto-detect; only an explicit `false` disables geolocation.
    let should_geolocate = !matches!(geoip, Some(serde_json::Value::Bool(false)));
    if !should_geolocate {
      return None;
    }

    let geo_result = async {
      let ip = match geoip {
        Some(serde_json::Value::String(ip_str)) => ip_str.clone(),
        _ => crate::ip_utils::fetch_public_ip(proxy)
          .await
          .map_err(|e| format!("Failed to fetch public IP: {e}"))?,
      };
      crate::geolocation::get_geolocation(&ip)
        .map_err(|e| format!("Failed to get geolocation for IP {ip}: {e}"))
    }
    .await;

    match geo_result {
      Ok(geo) => Some(geo),
      Err(e) => {
        // NOTHING is written here, deliberately. A failed probe used to fill in
        // America/New_York and offset 300, which made "we could not resolve the
        // exit" indistinguishable from "the exit is in New York": the profile
        // then presented a US location as its proxy's, in the one field the
        // consistency gate and the user both read as authoritative. A location
        // that is neither the user's nor the exit's is worse than no location,
        // so the fields are left ungenerated.
        //
        // Returning false is what makes that recoverable: the caller must not
        // stamp `geo_proxy_signature`, so the launch-time refresh sees a
        // signature mismatch and probes again through the local worker the
        // browser is about to use.
        log::warn!(
          "Geolocation failed, fingerprint location left ungenerated err=\"{}\"",
          crate::log_redaction::text(&e.to_string())
        );
        None
      }
    }
  }

  /// Writes the exit's location into a fingerprint.
  fn write_geolocation(fingerprint: &mut serde_json::Value, geo: &crate::geolocation::Geolocation) {
    if let Some(obj) = fingerprint.as_object_mut() {
      obj.insert("timezone".to_string(), json!(geo.timezone));
      // Both derived fields go through the same helpers `identity_overrides`
      // uses to recognise them, so a value written here can never look like
      // a user edit to the override diff.
      if let Some(offset_minutes) = Self::timezone_offset_minutes(&geo.timezone) {
        obj.insert("timezoneOffset".to_string(), json!(offset_minutes));
      }
      obj.insert("latitude".to_string(), json!(geo.latitude));
      obj.insert("longitude".to_string(), json!(geo.longitude));
      let locale_str = geo.locale.as_string();
      obj.insert("language".to_string(), json!(&locale_str));
      obj.insert(
        "languages".to_string(),
        json!([&locale_str, Self::base_language(&locale_str)]),
      );
    }
    log::debug!("Geolocation applied to fingerprint");
  }

  /// The exit's location, as `Wayfern.createIdentity` parameters.
  fn identity_location(geo: &crate::geolocation::Geolocation) -> serde_json::Value {
    json!({
      "timezone": geo.timezone,
      "language": geo.locale.as_string(),
      "latitude": geo.latitude,
      "longitude": geo.longitude,
    })
  }

  /// Refresh ONLY the location fields (timezone, offset, latitude/longitude,
  /// language) of an already-generated fingerprint to match the current proxy,
  /// leaving every other fingerprint field untouched. `proxy` is the local
  /// proxy URL the browser will use. Returns the updated fingerprint JSON on
  /// success, or None if geolocation is disabled or could not be resolved, in
  /// which case the caller keeps the existing fingerprint and retries on the
  /// next launch.
  pub async fn refresh_fingerprint_geolocation(
    fingerprint_json: &str,
    proxy: Option<&str>,
    geoip: Option<&serde_json::Value>,
  ) -> Option<String> {
    let mut fp: serde_json::Value = serde_json::from_str(fingerprint_json).ok()?;
    if Self::apply_geolocation(&mut fp, proxy, geoip).await {
      serde_json::to_string(&fp).ok()
    } else {
      None
    }
  }

  /// True when `url` is a socks proxy on a remote (non-loopback) host — the
  /// case where reqwest's SOCKS connector can't be trusted with the
  /// geolocation fetch. Loopback socks URLs are the app's own donut-proxy
  /// workers, whose single-segment replies don't trigger the connector bug.
  /// Upstreams the geolocation probe must reach through a local donut-proxy
  /// worker instead of handing to `reqwest`.
  ///
  /// Two groups. Remote SOCKS, which reqwest could proxy but which this code has
  /// always routed through a worker. And EVERY scheme reqwest cannot proxy,
  /// whatever its host, that group is the dangerous one: `Proxy::all` ACCEPTS
  /// such a URL, then matches nothing, so the probe went out from the user's
  /// REAL address and its geolocation was written into the profile fingerprint.
  /// Nothing failed and nothing was logged: exactly the exit-vs-fingerprint
  /// mismatch `fingerprint_consistency.rs` exists to catch, manufactured by the
  /// fingerprint generator itself. And `probe_url` skips `ss`/`vless` entirely,
  /// so the launch-time gate cannot catch it either.
  ///
  /// The loopback exemption applies ONLY to schemes reqwest can proxy. A
  /// loopback SOCKS upstream IS the local worker, so it needs no second one; a
  /// loopback `ss://127.0.0.1:8388` is still a scheme reqwest discards, and
  /// exempting it re-opened the whole leak.
  ///
  /// True here means only "reqwest must not be handed this". It does NOT mean a
  /// `donut-proxy` worker can carry it, reading it that way is what sent
  /// `vless://` to a worker that cannot speak VLESS, so the probe could never
  /// succeed. `worker_upstream_url` answers what a worker can actually dial,
  /// and `probe_route` puts the two together.
  fn needs_local_worker_for_probe(url: &str) -> bool {
    // Measured on the REWRITTEN url, because `httpstls://` becomes `https://`
    // before reqwest ever sees it and is proxyable from that point on.
    let rewritten = crate::proxy_storage::reqwest_upstream_url(url);
    let scheme = rewritten
      .split("://")
      .next()
      .unwrap_or_default()
      .to_ascii_lowercase();

    if !crate::proxy_storage::reqwest_can_proxy(&rewritten) {
      // No host exemption here: reqwest discards it wherever it points.
      return true;
    }

    scheme.starts_with("socks")
      && url::Url::parse(&rewritten)
        .ok()
        .and_then(|u| match u.host() {
          Some(url::Host::Ipv4(ip)) => Some(!ip.is_loopback()),
          Some(url::Host::Ipv6(ip)) => Some(!ip.is_loopback()),
          // socks is a non-special scheme, so the url crate keeps even
          // IP-literal hosts as Domain — parse them before comparing.
          Some(url::Host::Domain(domain)) => Some(
            domain != "localhost"
              && domain
                .parse::<std::net::IpAddr>()
                .map(|ip| !ip.is_loopback())
                .unwrap_or(true),
          ),
          None => None,
        })
        .unwrap_or(false)
  }

  /// The URL a `donut-proxy` worker can actually dial for this upstream, or
  /// `None` when no worker can carry it at all.
  ///
  /// The allow-list is the exact set `proxy_server::dial_upstream` matches on.
  /// Everything outside it reaches that function's `_` arm, so every request
  /// through the worker dies as "Unsupported upstream proxy scheme", a worker
  /// started on such a URL is not a fallback, it is a guaranteed failure. That
  /// is how `vless://` came to be routed here: `needs_local_worker_for_probe`
  /// answers "reqwest cannot proxy this", which was read as "a worker can", and
  /// the probe could then never succeed. VLESS is carried by an Xray-core
  /// sidecar instead (see `probe_route`), and anything else honestly has no
  /// transport here.
  ///
  /// `socks5h`/`socks4a` are the "resolve at the exit" spellings of `socks5`/
  /// `socks4`. The worker hands the target hostname to the SOCKS server rather
  /// than resolving it locally, which is exactly what the `h` asks for, so they
  /// are normalized to the spelling the worker matches instead of rejected.
  fn worker_upstream_url(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    match scheme.as_str() {
      "http" | "https" | "httpstls" | "socks4" | "socks5" | "ss" | "shadowsocks" => {
        Some(format!("{scheme}://{rest}"))
      }
      "socks5h" => Some(format!("socks5://{rest}")),
      "socks4a" => Some(format!("socks4://{rest}")),
      _ => None,
    }
  }

  /// Decide how the geolocation probe for `url` reaches the exit.
  ///
  /// Preference order, and the reason for it: probe through something that
  /// genuinely carries the traffic, or do not probe at all. Every arm that
  /// cannot carry it resolves to `Unroutable`, which the caller turns into a
  /// skipped probe and an ungenerated location, never into a probe sent from
  /// this machine's own address, and never into a default location presented as
  /// the exit's.
  fn probe_route(url: &str) -> ProbeRoute {
    if !Self::needs_local_worker_for_probe(url) {
      let rewritten = crate::proxy_storage::reqwest_upstream_url(url);
      // Checked rather than assumed. `needs_local_worker_for_probe` already
      // returns true for everything reqwest cannot proxy, but handing reqwest a
      // URL it cannot match makes it send the request DIRECT with no error and
      // no log line, so the invariant is re-asserted where it matters.
      return if crate::proxy_storage::reqwest_can_proxy(&rewritten) {
        ProbeRoute::Reqwest(rewritten)
      } else {
        ProbeRoute::Unroutable
      };
    }

    // The worker gets the STORED url, never the reqwest rewrite: to
    // `donut-proxy`, `httpstls` means "TLS to the proxy, then CONNECT" while
    // `https` means a plaintext CONNECT, so handing it the reqwest spelling
    // would silently downgrade that hop.
    if let Some(upstream) = Self::worker_upstream_url(url) {
      return ProbeRoute::Worker(upstream);
    }

    if crate::xray::XrayProtocol::from_share_link(url).is_some() {
      return match crate::xray::parse_share_link(url) {
        Ok(_) => ProbeRoute::Xray(url.to_string()),
        // A `vless://host:port` with no id or security parameters is what a
        // stored Xray proxy collapses to when it is rendered as
        // `type://host:port`. Xray cannot dial that, so there is nothing to
        // probe through and the launch-time refresh does the location instead -
        // by then the upstream is the loopback SOCKS5 endpoint of a real Xray
        // worker, which any transport here can carry.
        Err(_) => ProbeRoute::Unroutable,
      };
    }

    ProbeRoute::Unroutable
  }

  /// Whether the probe has to be skipped outright.
  ///
  /// True when the profile routes its traffic somewhere, the probe would
  /// actually leave this machine, and no transport was built to carry it.
  /// Probing anyway resolves this machine's own address and writes its location
  /// into the fingerprint as the exit's.
  ///
  /// `probe_leaves_this_machine` is false when the location comes from a pinned
  /// geoip IP or geolocation is switched off. `apply_geolocation` never touches
  /// the network through the proxy in either case, so a routed profile with a
  /// pinned IP must still get its location.
  fn must_skip_probe(
    routes_traffic: bool,
    probe_leaves_this_machine: bool,
    have_probe_proxy: bool,
  ) -> bool {
    routes_traffic && probe_leaves_this_machine && !have_probe_proxy
  }

  /// Build the transport the geolocation probe for `url` will use. Callers must
  /// `shutdown()` the result once the probe is done, on every path.
  async fn build_probe_transport(url: &str) -> ProbeTransport {
    match Self::probe_route(url) {
      ProbeRoute::Reqwest(proxy) => ProbeTransport {
        proxy: Some(proxy),
        ..Default::default()
      },
      ProbeRoute::Worker(upstream) => Self::front_with_local_worker(upstream, None).await,
      ProbeRoute::Xray(uri) => {
        // The error is flattened to a String on the spot. `start_xray_worker`
        // reports a bare `Box<dyn Error>`, which is not `Send`, and holding one
        // across the `front_with_local_worker` await below would make this
        // whole future non-`Send`, and with it every Tauri command and spawned
        // task that reaches fingerprint generation.
        let started = crate::xray_worker_runner::start_xray_worker(None, &uri)
          .await
          .map_err(|error| error.to_string());
        match started {
          Ok(worker) => {
            let upstream =
              crate::proxy_manager::ProxyManager::build_proxy_url(&worker.local_proxy_settings());
            Self::front_with_local_worker(upstream, Some(worker.id)).await
          }
          Err(e) => {
            log::warn!(
              "Geolocation probe skipped, Xray worker start failed err=\"{}\"",
              crate::log_redaction::text(&e)
            );
            ProbeTransport::default()
          }
        }
      }
      ProbeRoute::Unroutable => {
        log::warn!("Geolocation probe skipped, no transport can carry it through the upstream");
        ProbeTransport::default()
      }
    }
  }

  /// The probe through the profile's own VPN: the worker a running profile on
  /// the same VPN already uses, or a new one that stops after the probe. A
  /// profile is made before its first launch starts the tunnel, and without
  /// this the identity took the location of this computer's network.
  async fn vpn_probe_transport(vpn_id: &str) -> ProbeTransport {
    // Flattened to a String at once: the boxed error is not `Send`.
    let started = crate::vpn_worker_runner::start_vpn_worker_tracked(vpn_id)
      .await
      .map_err(|error| error.to_string());
    match started {
      Ok(started) => ProbeTransport {
        proxy: started
          .config
          .local_port
          .map(|port| format!("socks5h://127.0.0.1:{port}")),
        vpn: Some(started),
        ..Default::default()
      },
      Err(e) => {
        log::warn!(
          "Geolocation probe skipped, VPN worker start failed vpn={vpn_id} err=\"{}\"",
          crate::log_redaction::text(&e)
        );
        ProbeTransport::default()
      }
    }
  }

  /// Put a temporary local `donut-proxy` worker in front of `upstream`, the
  /// same path the browser itself uses. `xray_worker_id` is threaded through so
  /// a sidecar started for a VLESS upstream is still stopped when the worker in
  /// front of it fails to start.
  async fn front_with_local_worker(
    upstream: String,
    xray_worker_id: Option<String>,
  ) -> ProbeTransport {
    match crate::proxy_runner::start_proxy_process(Some(upstream), None).await {
      Ok(worker) => ProbeTransport {
        proxy: Some(format!(
          "http://127.0.0.1:{}",
          worker.local_port.unwrap_or(0)
        )),
        donut_worker_id: Some(worker.id),
        xray_worker_id,
        vpn: None,
      },
      Err(e) => {
        // NOT the raw upstream. reqwest silently ignores a proxy URL it cannot
        // match, so handing it back here sent the probe from this machine's
        // real address. `None` means "no proxied probe available", and the
        // caller skips the probe entirely rather than making it unproxied.
        log::warn!(
          "Geolocation probe skipped, proxy worker start failed err=\"{}\"",
          crate::log_redaction::text(&e.to_string())
        );
        ProbeTransport {
          xray_worker_id,
          ..Default::default()
        }
      }
    }
  }

  /// Create an identity for `config` on a headless Wayfern, and return its id
  /// with its fingerprint.
  ///
  /// Callers stamp `geo_proxy_signature` only when `geolocation_applied` is
  /// true, so the launch-time refresh can still set the location.
  /// How many profiles the browser on `ws_url` admits now, for `token`'s
  /// plan. `None` when it does not answer.
  async fn generation_allowance(
    &self,
    ws_url: &str,
    token: Option<&str>,
  ) -> Option<ProfileCreationAllowance> {
    let params = match token {
      Some(token) => json!({ "wayfernToken": token }),
      None => json!({}),
    };
    match self
      .send_cdp_command(ws_url, "Wayfern.getGenerationAllowance", params)
      .await
    {
      Ok(answer) => allowance_from_answer(&answer),
      Err(e) => {
        log::debug!("Generation allowance not read err=\"{e}\"");
        None
      }
    }
  }

  pub async fn generate_fingerprint_config(
    &self,
    _app_handle: &AppHandle,
    profile: &BrowserProfile,
    config: &WayfernConfig,
  ) -> Result<GeneratedFingerprint, Box<dyn std::error::Error + Send + Sync>> {
    let wayfern_token = crate::cloud_auth::CLOUD_AUTH.get_wayfern_token().await;
    // A spent allowance stops before any browser starts.
    if let Some(allowance) = status_allowance(wayfern_token.clone())
      .await
      .filter(|allowance| allowance.remaining == 0)
    {
      return Err(generation_limit_error(allowance.retry_after_secs).into());
    }
    let session = match take_screen_helper(&profile.version).await {
      Some(mut helper) => {
        helper.label = format!("purpose=generation profile={}", profile.id);
        log::info!(
          "Headless browser reused pid={} {}",
          helper.child.id().unwrap_or_default(),
          helper.label
        );
        helper
      }
      None => {
        HeadlessWayfern::start(
          self,
          profile,
          wayfern_token.as_deref(),
          &format!("purpose=generation profile={}", profile.id),
        )
        .await?
      }
    };
    let ws_url = session.page_ws_url().to_string();

    // A profile without an explicit claim keeps the OS of the machine that
    // created it, wherever it is regenerated.
    let native_os = profile.native_os();
    let os = config.os.as_deref().unwrap_or(&native_os);

    // Pass the account token when there is one.
    let mut generate_params = json!({ "operatingSystem": os });
    if let Some(ref token) = wayfern_token {
      generate_params
        .as_object_mut()
        .unwrap()
        .insert("wayfernToken".to_string(), json!(token));
    }

    // Build a transport that genuinely carries the probe through this
    // profile's upstream, or none at all. `probe_route` decides which:
    // reqwest where it can proxy the scheme itself, a temporary local
    // donut-proxy worker for the schemes that worker speaks (including
    // every remote SOCKS one, because reqwest's SOCKS connector corrupts
    // its parse buffer when a proxy splits a handshake reply across TCP
    // segments), an Xray-core sidecar behind such a worker for VLESS, and
    // nothing for an upstream none of them can speak.
    //
    // No transport is built when the probe would not leave this machine
    // anyway: `resolve_geolocation` ignores `proxy` entirely when geolocation
    // is off or the location comes from a pinned geoip IP.
    let probe_leaves_this_machine = !matches!(
      config.geoip.as_ref(),
      Some(serde_json::Value::Bool(false)) | Some(serde_json::Value::String(_))
    );
    let transport = match (config.proxy.as_deref(), profile.vpn_id.as_deref()) {
      (Some(url), _) if probe_leaves_this_machine => Self::build_probe_transport(url).await,
      (None, Some(vpn_id)) if probe_leaves_this_machine => Self::vpn_probe_transport(vpn_id).await,
      _ => ProbeTransport::default(),
    };

    // Resolve the location of the exit this fingerprint is generated against.
    // Shared with the launch-time location refresh.
    // A profile that ROUTES ITS TRAFFIC must never probe from the real
    // address: `resolve_geolocation` treats `None` as "no proxy configured",
    // which is right for a direct profile and an IP leak for a routed one.
    //
    // `config.proxy.is_some()` alone was not that predicate. A WireGuard
    // profile carries its route in `vpn_id` and reaches here with
    // `config.proxy == None`, so the guard never fired and the host's own
    // timezone, latitude/longitude and language were written into the
    // fingerprint as authoritative.
    let routes_traffic = config.proxy.is_some() || profile.vpn_id.is_some();
    let exit_location = if Self::must_skip_probe(
      routes_traffic,
      probe_leaves_this_machine,
      transport.proxy.is_some(),
    ) {
      log::warn!(
        "Geolocation probe skipped, profile has an upstream but no proxied probe profile={}",
        profile.id
      );
      None
    } else {
      Self::resolve_geolocation(transport.proxy.as_deref(), config.geoip.as_ref()).await
    };

    transport.shutdown().await;

    // Send the exit's location, resolved through the profile's own route.
    // Without one, the launch-time refresh sets the location later.
    if let (Some(geo), Some(params)) = (&exit_location, generate_params.as_object_mut()) {
      if let Some(location) = Self::identity_location(geo).as_object() {
        params.extend(location.clone());
      }
    }
    add_screen(&mut generate_params, config.screen, os);
    // A generation past the hour's allowance blocks new profiles for a day,
    // so the browser is asked first and a spent allowance stops here.
    let generation_turn = GENERATION_TURN.lock().await;
    if let Some(allowance) = self
      .generation_allowance(&ws_url, wayfern_token.as_deref())
      .await
      .filter(|allowance| allowance.remaining == 0)
    {
      drop(generation_turn);
      session.stop().await;
      return Err(generation_limit_error(allowance.retry_after_secs).into());
    }
    let mut generate_result = self
      .send_cdp_command(&ws_url, "Wayfern.createIdentity", generate_params.clone())
      .await;
    forget_creation_allowance();
    // A plan refusal gets one retry with a new token.
    let refused_for_plan = generate_result.as_ref().is_err_and(|e| {
      wayfern_failure(&e.to_string(), "", Some(os)).contains("\"WAYFERN_CROSS_OS_REQUIRES_PLAN\"")
    });
    if refused_for_plan {
      if let Some(fresh) = crate::cloud_auth::CLOUD_AUTH
        .wayfern_token_after_refusal(wayfern_token.as_deref())
        .await
      {
        log::info!(
          "Fingerprint generation retried with a new Wayfern token profile={}",
          profile.id
        );
        generate_params["wayfernToken"] = json!(fresh);
        generate_result = self
          .send_cdp_command(&ws_url, "Wayfern.createIdentity", generate_params)
          .await;
      }
    }
    drop(generation_turn);

    let (fingerprint, identity_id, geolocation_applied) = match generate_result {
      Ok(result) => {
        // An answer without identityId is rejected below.
        let identity_id = result
          .get("identityId")
          .and_then(|v| v.as_str())
          .map(str::to_string);
        let fp = result.get("identity").cloned().unwrap_or(result);
        // Normalize the fingerprint: convert JSON string fields to proper types
        let mut normalized = Self::normalize_fingerprint(fp);

        let geolocation_applied = match &exit_location {
          Some(geo) => {
            Self::write_geolocation(&mut normalized, geo);
            true
          }
          None => false,
        };

        (normalized, identity_id, geolocation_applied)
      }
      Err(e) => {
        let detail = e.to_string();
        let mut coded = explain_cross_os_refusal(wayfern_failure(
          &detail,
          "WAYFERN_FINGERPRINT_GENERATION_FAILED",
          config.os.as_deref(),
        ));
        if coded == generation_pause_error(None) {
          coded = generation_pause_error(
            self
              .generation_allowance(&ws_url, wayfern_token.as_deref())
              .await,
          );
        }
        session.stop().await;
        log::warn!(
          "Fingerprint generation refused profile={} err=\"{}\"",
          profile.id,
          crate::log_redaction::Plain(&cdp_error_message(&detail))
        );
        return Err(coded.into());
      }
    };

    session.stop().await;

    let fingerprint_json = serde_json::to_string(&fingerprint)
      .map_err(|e| format!("Failed to serialize fingerprint: {e}"))?;

    // The produced platform beside the requested OS: a device that came back
    // as something else is only visible when both are on the line.
    log::info!(
      "Fingerprint generated profile={} os={} platform={} identity={} geolocation={}",
      profile.id,
      crate::log_redaction::Plain(os),
      crate::log_redaction::Plain(
        fingerprint
          .get("platform")
          .and_then(|p| p.as_str())
          .unwrap_or("none")
      ),
      identity_id.is_some(),
      if geolocation_applied {
        "applied"
      } else {
        "skipped"
      }
    );

    let Some(identity_id) = identity_id else {
      return Err("Wayfern.createIdentity returned no identityId".into());
    };

    Ok(GeneratedFingerprint {
      location: fingerprint.as_object().and_then(Self::location_of),
      fingerprint: fingerprint_json,
      identity_id,
      geolocation_applied,
    })
  }

  /// The screen sizes Wayfern offers for `os` on `version`, most common first.
  /// `None` when `os` has no screen choice. One headless browser reads them
  /// once per version and app run, and stays for the profile creation that
  /// follows (`take_screen_helper`).
  pub async fn screen_options(
    &self,
    version: &str,
    os: &str,
  ) -> Result<Option<Vec<ScreenSize>>, String> {
    if !has_screen_choice(os) {
      return Ok(None);
    }
    let mut choice = SCREEN_CHOICE.lock().await;
    if !choice.known.contains_key(version) {
      let (read, session) = self.read_screen_options(version).await?;
      choice.known.insert(version.to_string(), read);
      if let Some(previous) = choice.keep(version, session) {
        previous.stop().await;
      }
    }
    Ok(
      choice
        .known
        .get(version)
        .and_then(|by_os| by_os.get(os).cloned()),
    )
  }

  /// The sizes `version` offers, and the browser that read them.
  async fn read_screen_options(
    &self,
    version: &str,
  ) -> Result<(ScreensByOs, HeadlessWayfern), String> {
    let failure = |detail: String| wayfern_failure(&detail, "WAYFERN_SCREEN_OPTIONS_FAILED", None);
    let profile = BrowserProfile {
      browser: "wayfern".to_string(),
      version: version.to_string(),
      ..Default::default()
    };
    // The account token, as for a profile creation.
    let token = crate::cloud_auth::CLOUD_AUTH.get_wayfern_token().await;
    let session = HeadlessWayfern::start(
      self,
      &profile,
      token.as_deref(),
      &format!("purpose=screen_options version={version}"),
    )
    .await
    .map_err(|e| failure(e.to_string()))?;
    let started = std::time::Instant::now();
    let mut by_os = HashMap::new();
    let mut outcome = Ok(());
    for os in ["windows", "macos", "linux"] {
      let call = session.call(
        self,
        "Wayfern.getScreenOptions",
        json!({ "operatingSystem": os }),
      );
      match tokio::time::timeout(SCREEN_OPTIONS_LIMIT, call).await {
        Ok(Ok(reply)) => {
          by_os.insert(os.to_string(), screen_options_of(&reply));
        }
        Ok(Err(e)) => {
          outcome = Err(failure(e.to_string()));
          break;
        }
        Err(_) => {
          outcome = Err(failure(format!(
            "Wayfern.getScreenOptions got no answer in {} s",
            SCREEN_OPTIONS_LIMIT.as_secs()
          )));
          break;
        }
      }
    }
    if let Err(e) = outcome {
      session.stop().await;
      return Err(e);
    }
    log::info!(
      "Screen options read version={} windows={} macos={} linux={} elapsed_ms={}",
      crate::log_redaction::Plain(version),
      by_os.get("windows").map_or(0, Vec::len),
      by_os.get("macos").map_or(0, Vec::len),
      by_os.get("linux").map_or(0, Vec::len),
      started.elapsed().as_millis()
    );
    Ok((by_os, session))
  }

  /// The fingerprint a profile presents, as a JSON object string. Nothing is
  /// stored. `None` when the profile has none, or the browser does not return
  /// it to this account.
  pub async fn profile_fingerprint(
    &self,
    profile: &BrowserProfile,
  ) -> Result<Option<String>, String> {
    let config = profile.wayfern_config.clone().unwrap_or_default();
    if config.fingerprint.is_some() {
      return Ok(config.fingerprint);
    }
    let Some(mut params) = Self::identity_params(&config, &profile.native_os()) else {
      return Ok(None);
    };
    let claimed_os = params["operatingSystem"].as_str().map(str::to_string);
    let failure = |e: Box<dyn std::error::Error + Send + Sync>| {
      explain_cross_os_refusal(wayfern_failure(
        &e.to_string(),
        "WAYFERN_FINGERPRINT_APPLY_FAILED",
        claimed_os.as_deref(),
      ))
    };
    let auth = &crate::cloud_auth::CLOUD_AUTH;
    // A fingerprint read once is shown again from memory while the plan
    // allows it.
    let view_key = format!(
      "{}|{}",
      profile.version,
      serde_json::Value::Object(params.clone())
    );
    let entitled = auth.can_use_cross_os_fingerprints().await;
    if let Some(view) = FINGERPRINT_VIEWS
      .lock()
      .ok()
      .and_then(|views| views.get(&view_key).cloned())
      .filter(|_| entitled)
    {
      return Ok(Some(view));
    }
    let mut token = auth.get_wayfern_token().await;
    // Request a token if none is cached.
    if token.is_none() && auth.is_entitled_to_wayfern_token().await {
      if let Err(e) = auth.request_wayfern_token().await {
        log::warn!(
          "Wayfern token request for a fingerprint view failed profile={} err=\"{e}\"",
          profile.id
        );
      }
      token = auth.get_wayfern_token().await;
    }
    if let Some(token) = &token {
      params.insert("wayfernToken".to_string(), json!(token));
    }
    let session = HeadlessWayfern::start(
      self,
      profile,
      token.as_deref(),
      &format!("purpose=fingerprint_view profile={}", profile.id),
    )
    .await
    .map_err(failure)?;
    let answer = session
      .call(
        self,
        "Wayfern.setIdentity",
        serde_json::Value::Object(params),
      )
      .await;
    session.stop().await;
    let location = Self::stored_object(config.location.as_deref());
    match Self::identity_view(&answer.map_err(failure)?, &location) {
      Some(view) => {
        let view = serde_json::Value::Object(view).to_string();
        if let Ok(mut views) = FINGERPRINT_VIEWS.lock() {
          views.insert(view_key, view.clone());
        }
        Ok(Some(view))
      }
      // No fingerprint in the answer: an entitled account gets an error it
      // can retry, any other account has nothing to show.
      None if entitled => {
        log::warn!(
          "Fingerprint view empty profile={} token={}",
          profile.id,
          token.is_some()
        );
        Err(crate::backend_error("WAYFERN_PLAN_CHECK_UNAVAILABLE"))
      }
      None => Ok(None),
    }
  }

  #[allow(clippy::too_many_arguments)]
  pub async fn launch_wayfern(
    &self,
    app_handle: &AppHandle,
    profile: &BrowserProfile,
    profile_path: &str,
    config: &WayfernConfig,
    url: Option<&str>,
    proxy_url: Option<&str>,
    ephemeral: bool,
    extension_paths: &[String],
    remote_debugging_port: Option<u16>,
    headless: bool,
    kind: LaunchKind,
    exit_ip: Option<&str>,
  ) -> Result<WayfernLaunchResult, Box<dyn std::error::Error + Send + Sync>> {
    let custom_launch_args = match checked_launch_args(&config.launch_args).await {
      Ok(args) => args,
      Err(error) => {
        log::warn!(
          "Custom launch arguments dropped profile={} err=\"{error}\"",
          profile.id
        );
        let _ = crate::events::emit(
          "profile-launch-args-skipped",
          serde_json::json!({ "profile_name": profile.name, "error": error }),
        );
        Vec::new()
      }
    };
    if !is_supported_version(&profile.version) {
      return Err(update_required().into());
    }
    let executable_path = BrowserRunner::instance()
      .get_browser_executable_path(profile)
      .map_err(|e| format!("Failed to get Wayfern executable path: {e}"))?;

    let port = match remote_debugging_port {
      Some(p) => p,
      None => Self::find_free_port().await?,
    };

    crate::cookie_health::log_before_launch(
      &profile.id.to_string(),
      std::path::Path::new(profile_path),
    );

    let mut args = vec![
      format!("--remote-debugging-port={port}"),
      format!("--user-data-dir={profile_path}"),
    ];

    if headless {
      args.push("--headless=new".to_string());
    } else if let Some((w, h)) = config
      .fingerprint
      .as_deref()
      .and_then(Self::window_size_from_fingerprint)
    {
      let work_area = host_work_area(app_handle);
      let (fit_w, fit_h) = fit_window_to_work_area((w, h), work_area.map(|area| area.size));
      let (x, y) = work_area.map_or((0, 0), |area| area.origin);

      log::debug!(
        "Window size profile={} window={fit_w}x{fit_h} described={w}x{h}",
        profile.id
      );
      args.push(format!("--window-size={fit_w},{fit_h}"));
      args.push(format!("--window-position={x},{y}"));
    }

    #[cfg(target_os = "linux")]
    {
      args.push("--no-sandbox".to_string());
      args.push("--disable-dev-shm-usage".to_string());
    }

    if ephemeral {
      args.push("--disk-cache-size=1".to_string());
    }

    if !extension_paths.is_empty() {
      args.push(format!("--load-extension={}", extension_paths.join(",")));
    }

    // Per-profile window label + distinct frame color so concurrent profile
    // windows are easy to tell apart. The browser reads these switches and uses
    // them for the window title (label) and the frame colour. The label is the
    // profile name; the color is the user's window_color when set, otherwise
    // deterministically derived from the profile id so every profile still gets
    // a stable, distinct color.
    if !profile.name.is_empty() {
      args.push(format!("--wayfern-profile-label={}", profile.name));
    }
    // Profiles created before this feature have no stored color; persist the
    // id-derived one so the info dialog shows the same frame color the window
    // uses. It's deterministic per id, so no updated_at bump/sync is needed.
    if profile
      .window_color
      .as_deref()
      .map(str::trim)
      .unwrap_or("")
      .is_empty()
    {
      let mut backfilled = profile.clone();
      backfilled.window_color = Some(derive_profile_color(&backfilled.id));
      let _ = crate::profile::ProfileManager::instance().save_profile(&backfilled);
    }
    let profile_color = profile
      .window_color
      .clone()
      .filter(|c| !c.trim().is_empty())
      .unwrap_or_else(|| derive_profile_color(&profile.id));
    // Wayfern expects the frame color as bare RRGGBB hex, with no leading '#'
    // (the stored/user value may include one).
    let profile_color = profile_color.trim().trim_start_matches('#');
    args.push(format!("--wayfern-profile-color={profile_color}"));

    let mut wayfern_token = crate::cloud_auth::CLOUD_AUTH.get_wayfern_token().await;
    // Wait only when the account can get a token.
    if wayfern_token.is_none()
      && crate::cloud_auth::CLOUD_AUTH
        .is_entitled_to_wayfern_token()
        .await
    {
      // Wait up to three seconds for the token fetch. Without a token the
      // browser still starts, and the next launch uses the token once it
      // arrives.
      for _ in 0..3 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        wayfern_token = crate::cloud_auth::CLOUD_AUTH.get_wayfern_token().await;
        if wayfern_token.is_some() {
          break;
        }
      }
      if wayfern_token.is_none() {
        TOKEN_AT_LAUNCH.failed("not issued within 3s, launching without it");
      }
    }
    if wayfern_token.is_some() {
      TOKEN_AT_LAUNCH.succeeded();
    }

    if wayfern_token.is_none()
      && !Self::stored_object(config.identity_overrides.as_deref()).is_empty()
      && crate::cloud_auth::CLOUD_AUTH
        .can_use_cross_os_fingerprints()
        .await
    {
      log::warn!(
        "Launch refused, plan check unavailable profile={}",
        profile.id
      );
      return Err(crate::backend_error("WAYFERN_PLAN_CHECK_UNAVAILABLE").into());
    }

    if let Some(proxy) = proxy_url {
      // Map the local proxy scheme to the matching PAC directive. Through
      // SOCKS5 the browser sends TCP and WebRTC UDP, and QUIC only when the
      // local port grants it; PROXY is HTTP CONNECT (TCP only). The
      // host:port is the same either way.
      let (pac_directive, host_port) = if let Some(rest) = proxy.strip_prefix("socks5://") {
        ("SOCKS5", rest)
      } else {
        (
          "PROXY",
          proxy
            .trim_start_matches("http://")
            .trim_start_matches("https://"),
        )
      };
      let pac_data = format!(
        "data:application/x-ns-proxy-autoconfig,function FindProxyForURL(url,host){{return \"{pac_directive} {host_port}\";}}",
      );
      args.push(format!("--proxy-pac-url={pac_data}"));
    }

    // The identity goes in the launch file. A stored device payload, or a
    // location with no timezone, is applied over CDP after launch.
    let identity_document = Self::launch_identity_document(config, &profile.native_os());
    // After the launch, the launcher stores what the browser writes to the
    // result file.
    let result_file = Self::clear_launch_result(profile_path, profile);
    if identity_document.is_none()
      && result_file.is_none()
      && config.identity_id.is_some()
      && config.fingerprint.is_none()
    {
      log::warn!("Identity applied after launch profile={}", profile.id);
    }
    let launch_identity = match result_file.as_deref() {
      Some(result_file) => {
        let account_known = (wayfern_token.is_some()
          || !crate::cloud_auth::CLOUD_AUTH
            .can_use_cross_os_fingerprints()
            .await)
          && crate::cloud_auth::CLOUD_AUTH.is_logged_in().await;
        let mut document = identity_document
          .as_ref()
          .and_then(|document| document.as_object().cloned())
          .unwrap_or_default();
        document.extend(crate::wayfern_identity_storage::launch_document_keys(
          profile,
          config,
          result_file,
          account_known,
        ));
        // The plan of the signed-in account, as this app knows it.
        if let Some(auth) = crate::cloud_auth::CLOUD_AUTH.get_user().await {
          let plan = if auth.user.entitlements().active {
            auth.user.effective_plan().to_string()
          } else {
            "free".to_string()
          };
          document.insert("accountPlan".to_string(), json!(plan));
        }
        Some(serde_json::Value::Object(document))
      }
      None => identity_document.clone(),
    };
    let identity_file = match &launch_identity {
      Some(document) => Some(
        Self::write_launch_identity(profile_path, document)
          .map_err(|e| crate::backend_error_with_detail("WAYFERN_IDENTITY_REFUSED", e))?,
      ),
      None => None,
    };
    let identity_at_launch =
      identity_document.is_some() || (config.identity_id.is_none() && config.fingerprint.is_none());
    let pages = launch_pages(url, &profile.start_urls, kind);
    let restore_session = match session_restore_verdict(
      config,
      kind,
      headless,
      ephemeral,
      profile.clear_on_close,
      identity_at_launch,
      !profile.start_urls.is_empty(),
    ) {
      Ok(()) => true,
      Err(reason) => {
        log::debug!(
          "Session restore off profile={} reason=\"{reason}\"",
          profile.id
        );
        false
      }
    };
    args.extend(session_switches(restore_session, identity_file.as_deref()));

    // WebRTC posture, plus the route's exit that the launch measured. A
    // direct connection has none and needs none: its real egress is already
    // what every HTTP request shows.
    let webrtc_mode = WebRtcMode::from_config(config);
    if let Some(unknown) = config
      .webrtc_mode
      .as_deref()
      .filter(|value| WebRtcMode::parse(value).is_none())
    {
      log::warn!(
        "Unknown WebRTC mode, launching with auto profile={} mode={unknown:?}",
        profile.id
      );
    }
    let webrtc = webrtc_switches(webrtc_mode, exit_ip);
    if !webrtc.is_empty() {
      log::debug!(
        "WebRTC profile={} mode={} exit_ip_known={}",
        profile.id,
        webrtc_mode.switch_value(),
        exit_ip.is_some()
      );
    }
    args.extend(webrtc);
    // The persona stays the same for each profile on every launch.
    let persona_seed = config
      .identity_id
      .as_deref()
      .map(str::trim)
      .filter(|id| !id.is_empty())
      .map(str::to_string)
      .unwrap_or_else(|| profile.id.to_string());
    args.extend(persona_switch(
      profile_path,
      &persona_seed,
      config.persona.as_deref(),
    ));
    args.extend(camera_switches(Path::new(profile_path), config));

    apply_launch_args(&mut args, &custom_launch_args);
    let mut command = TokioCommand::new(&executable_path);
    command
      .args(&args)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::piped());
    if let Some(ref token) = wayfern_token {
      command.env("WAYFERN_TOKEN", token);
    }

    let mut child = command
      .spawn()
      .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        let hint = if e.raw_os_error() == Some(14001) {
          ". This usually means the Visual C++ Redistributable is not installed. \
           Download it from https://aka.ms/vs/17/release/vc_redist.x64.exe"
        } else {
          ""
        };
        format!("Failed to spawn Wayfern: {e}{hint}").into()
      })?;
    let process_id = child.id();
    let output = BrowserOutput::watch(&mut child);
    if let (Some(result_file), Some(token)) = (&result_file, &wayfern_token) {
      renew_token_on_refusal(result_file.clone(), profile.id, token.clone());
    }

    let page_targets = match self
      .wait_for_cdp_ready_while_running(
        port,
        &mut child,
        &output,
        result_file.as_deref(),
        &profile.id,
      )
      .await
    {
      Ok(targets) => targets,
      Err(e) => {
        if let Some(pid) = process_id {
          if crate::proxy_storage::is_process_running(pid) {
            log::warn!(
              "Browser killed during launch profile={} pid={pid} reason=cdp_not_ready",
              profile.id
            );
          }
          kill_browser_process(pid);
        }
        let (launch_result, _) = Self::store_launch_result(profile, config, result_file.as_deref());
        if install_incomplete(launch_result.as_ref()) {
          reinstall(app_handle, &profile.version);
        }
        return Err(Self::with_refused_claim(e, launch_result.as_ref()));
      }
    };
    crate::browser_output::report_crash(child, output, profile.id);

    log::debug!(
      "Page targets ready profile={} pid={process_id:?} targets={}",
      profile.id,
      page_targets.len()
    );

    let (launch_result, stored_profile) =
      Self::store_launch_result(profile, config, result_file.as_deref());
    if let Some(result) = &launch_result {
      forget_dropped_overrides(profile, &result.dropped_overrides);
    }
    // The browser names the identity it launched on; that is the one to check.
    let verify_document = match launch_result
      .as_ref()
      .and_then(|result| result.identity_id.as_deref())
    {
      Some(identity_id) => {
        let mut document = identity_document
          .as_ref()
          .and_then(|document| document.as_object().cloned())
          .unwrap_or_default();
        document.insert("identityId".to_string(), json!(identity_id));
        if let Some(os) = launch_result
          .as_ref()
          .and_then(|result| result.operating_system.as_deref())
        {
          document.insert("operatingSystem".to_string(), json!(os));
        }
        Some(serde_json::Value::Object(document))
      }
      None => identity_document.clone(),
    };

    // An identity profile stores only its id, edits and location.
    let identity_only = config.identity_id.is_some() && config.fingerprint.is_none();
    if let Some(document) = verify_document.as_ref() {
      // Check that the browser runs the profile's identity, and close it if
      // not.
      let mut observed: Option<serde_json::Value> = None;
      let mut last_error: Option<String> = None;
      for target in &page_targets {
        if let Some(ws_url) = &target.websocket_debugger_url {
          match self
            .send_cdp_command(ws_url, "Wayfern.getIdentity", json!({}))
            .await
          {
            Ok(result) => {
              observed = Some(result);
              break;
            }
            Err(e) => last_error = Some(e.to_string()),
          }
        }
      }
      match Self::launch_identity_verdict(
        document,
        observed.as_ref(),
        last_error.as_deref(),
        launch_result.as_ref(),
      ) {
        Ok(confirmation) => {
          if launch_result
            .as_ref()
            .is_some_and(overrides_dropped_for_plan_check)
            && crate::cloud_auth::CLOUD_AUTH
              .can_use_cross_os_fingerprints()
              .await
          {
            log::warn!(
              "Browser killed during launch profile={} pid={process_id:?} reason=fingerprint_edits_dropped",
              profile.id
            );
            if let Some(pid) = process_id {
              kill_browser_process(pid);
            }
            return Err(crate::backend_error("WAYFERN_PLAN_CHECK_UNAVAILABLE").into());
          }
          log::debug!(
            "Launch identity confirmed profile={} how=\"{confirmation}\"",
            profile.id
          );
          // An identity profile's screen is known only from the browser.
          if let Some(device) = observed
            .as_ref()
            .and_then(|value| value.get("identity"))
            .map(ToString::to_string)
          {
            Self::warn_on_screen_over_host(&device, profile, app_handle);
          }
        }
        Err(reason) => {
          log::warn!(
            "Browser killed during launch profile={} pid={process_id:?} reason=identity_not_applied",
            profile.id
          );
          if let Some(pid) = process_id {
            kill_browser_process(pid);
          }
          return Err(
            wayfern_failure(
              &reason,
              "WAYFERN_IDENTITY_REFUSED",
              document["operatingSystem"].as_str(),
            )
            .into(),
          );
        }
      }
    } else if identity_only {
      let identity_id = config.identity_id.clone().unwrap_or_default();
      let overrides = Self::stored_object(config.identity_overrides.as_deref());
      let location = Self::stored_object(config.location.as_deref());
      let wayfern_token = crate::cloud_auth::CLOUD_AUTH.get_wayfern_token().await;

      let mut params = serde_json::Map::new();
      params.insert("identityId".to_string(), json!(identity_id));
      if let Some(os) = config.os.as_deref().filter(|os| !os.is_empty()) {
        params.insert("operatingSystem".to_string(), json!(os));
      }
      if !overrides.is_empty() {
        params.insert(
          "overrides".to_string(),
          serde_json::Value::Object(overrides.clone()),
        );
      }
      // Location is a property of the exit, not of the identity, so it travels
      // in setIdentity's own parameters rather than as an override.
      params.extend(Self::geo_params(&location));
      if let Some(ref token) = wayfern_token {
        params.insert("wayfernToken".to_string(), json!(token));
      }
      log::debug!(
        "Applying identity profile={} identity={} overrides={:?}",
        profile.id,
        identity_id,
        overrides.keys().collect::<Vec<_>>()
      );

      let mut applied_ok = false;
      let mut last_apply_error: Option<String> = None;
      for target in &page_targets {
        if let Some(ws_url) = &target.websocket_debugger_url {
          match self
            .send_cdp_command(
              ws_url,
              "Wayfern.setIdentity",
              serde_json::Value::Object(params.clone()),
            )
            .await
          {
            Ok(_) => {
              applied_ok = true;
            }
            Err(e) => {
              log::warn!(
                "Identity apply to a page failed profile={} err=\"{e}\"",
                profile.id
              );
              last_apply_error = Some(e.to_string());
            }
          }
        }
      }
      if !applied_ok {
        let detail = last_apply_error
          .unwrap_or_else(|| "the browser exposed no page target to apply it to".to_string());
        log::warn!(
          "Browser killed during launch profile={} pid={process_id:?} reason=identity_not_applied",
          profile.id
        );
        if let Some(pid) = process_id {
          kill_browser_process(pid);
        }
        return Err(
          Self::apply_failure_error(&detail, Self::claimed_operating_system(config, None)).into(),
        );
      }
    } else if let Some(fingerprint_json) = &config.fingerprint {
      Self::warn_on_screen_over_host(fingerprint_json, profile, app_handle);

      // Both stored shapes, the bare object and the legacy
      // `{"fingerprint": {...}}` wrapper, are resolved by the same accessor the
      // consistency gate reads, and nothing is defaulted in. A profile that
      // declares no timezone is launched with none, which is exactly what the
      // gate reports to the user.
      let fingerprint_for_cdp = Self::launch_fingerprint_payload(fingerprint_json)?;

      // Pass the account token when there is one.
      let wayfern_token = crate::cloud_auth::CLOUD_AUTH.get_wayfern_token().await;

      // The device as donut holds it, for the diagnostic below.
      let stored = fingerprint_for_cdp.as_object().cloned().unwrap_or_default();

      let mut apply_params = fingerprint_for_cdp.clone();
      if let Some(ref token) = wayfern_token {
        if let Some(obj) = apply_params.as_object_mut() {
          obj.insert("wayfernToken".to_string(), json!(token));
        }
      }

      // An apply that never lands is the worst outcome this launch has: the
      // window opens on an unmanaged device while every surface in the app
      // still shows the profile's stored one. Track it so the launch can fail
      // instead of reporting success.
      let mut applied_ok = false;
      let mut last_apply_error: Option<String> = None;

      for target in &page_targets {
        if let Some(ws_url) = &target.websocket_debugger_url {
          match self
            .send_cdp_command(ws_url, "Wayfern.setFingerprint", apply_params.clone())
            .await
          {
            Ok(_) => {
              applied_ok = true;
            }
            Err(e) => {
              log::warn!(
                "Fingerprint apply to a page failed profile={} err=\"{e}\"",
                profile.id
              );
              last_apply_error = Some(e.to_string());
            }
          }
        }
      }

      if !applied_ok {
        // Includes `page_targets` being empty: there was no target to send to,
        // so the device was never applied either. Kill the browser rather than
        // leave a window running a device the user did not choose and the app
        // does not know about.
        let detail = last_apply_error
          .unwrap_or_else(|| "the browser exposed no page target to apply it to".to_string());
        log::warn!(
          "Browser killed during launch profile={} pid={process_id:?} reason=fingerprint_not_applied",
          profile.id
        );
        if let Some(pid) = process_id {
          kill_browser_process(pid);
        }
        return Err(
          Self::apply_failure_error(
            &detail,
            Self::claimed_operating_system(config, Some(&stored)),
          )
          .into(),
        );
      }
    } else {
      log::warn!(
        "No fingerprint stored, browser uses its default device profile={}",
        profile.id
      );
    }

    for (index, page) in pages.iter().enumerate() {
      // The first page takes the window's first tab. Every other page, and
      // any page next to tabs the browser reopened (those are the user's),
      // gets a tab of its own.
      let navigate_first_tab = index == 0 && !restore_session;
      let target = page_targets
        .first()
        .and_then(|t| t.websocket_debugger_url.as_ref());
      match (navigate_first_tab, target) {
        (true, Some(ws_url)) => {
          if let Err(e) = self
            .send_cdp_command(ws_url, "Page.navigate", json!({ "url": page }))
            .await
          {
            log::warn!(
              "Launch URL navigation failed profile={} err=\"{}\"",
              profile.id,
              crate::log_redaction::text(&e.to_string())
            );
          }
        }
        (true, None) => {}
        (false, _) => {
          if let Err(e) = self.open_url_on_port(port, page).await {
            log::warn!(
              "Launch URL tab open failed profile={} err=\"{}\"",
              profile.id,
              crate::log_redaction::text(&e.to_string())
            );
          }
        }
      }
    }

    for target in &page_targets {
      if let Some(ws_url) = &target.websocket_debugger_url {
        let _ = self
          .send_cdp_command(ws_url, "Emulation.clearDeviceMetricsOverride", json!({}))
          .await;
        let _ = self
          .send_cdp_command(
            ws_url,
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": false }),
          )
          .await;
        let _ = self
          .send_cdp_command(
            ws_url,
            "Emulation.setEmulatedMedia",
            json!({ "media": "", "features": [] }),
          )
          .await;
      }
    }

    let id = uuid::Uuid::new_v4().to_string();
    let instance = WayfernInstance {
      process_id,
      profile_path: Some(profile_path.to_string()),
      url: url.map(|s| s.to_string()),
      cdp_port: Some(port),
    };

    let mut inner = self.inner.lock().await;
    inner.instances.insert(id.clone(), instance);

    Ok(WayfernLaunchResult {
      id,
      processId: process_id,
      profilePath: Some(profile_path.to_string()),
      url: url.map(|s| s.to_string()),
      cdp_port: Some(port),
      stored_profile,
    })
  }

  pub async fn stop_wayfern(
    &self,
    id: &str,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Taken out of the map first, and the lock dropped: a clean shutdown can
    // take seconds, and nothing else should wait on it.
    let instance = {
      let mut inner = self.inner.lock().await;
      inner.instances.remove(id)
    };

    if let Some(instance) = instance {
      if let Some(pid) = instance.process_id {
        let started = std::time::Instant::now();
        let outcome = self.stop_browser_process(pid, instance.cdp_port).await;
        let profile = profile_id_in_path(instance.profile_path.as_deref().unwrap_or_default());
        let elapsed_ms = started.elapsed().as_millis();
        if outcome == StopOutcome::StillRunning {
          log::warn!(
            "Browser stop failed, still running profile={profile} pid={pid} elapsed_ms={elapsed_ms}"
          );
        } else {
          log::info!(
            "Browser stopped profile={profile} pid={pid} how={outcome} elapsed_ms={elapsed_ms}"
          );
        }
      }
    }

    Ok(())
  }

  /// Stop a browser the way its session files need: ask it to close over
  /// CDP so Chromium runs its own shutdown (that is what writes the session
  /// and commits the cookie jar), then terminate, then kill. Each step gets a
  /// bounded wait, so a wedged browser still ends within seconds.
  pub async fn stop_browser_process(&self, pid: u32, cdp_port: Option<u16>) -> StopOutcome {
    if !crate::proxy_storage::is_process_running(pid) {
      return StopOutcome::Closed;
    }
    if let Some(port) = cdp_port {
      let wait = match tokio::time::timeout(Duration::from_secs(3), self.browser_close(port)).await
      {
        Ok(Ok(())) => CLOSE_WAIT,
        Ok(Err(e)) => {
          log::debug!("Browser.close refused pid={pid} cdp_port={port} err=\"{e}\"");
          UNANSWERED_CLOSE_WAIT
        }
        Err(_) => {
          log::debug!("Browser.close timed out pid={pid} cdp_port={port}");
          UNANSWERED_CLOSE_WAIT
        }
      };
      if wait_for_exit(pid, wait).await {
        return StopOutcome::Closed;
      }
    }
    terminate_process(pid);
    if wait_for_exit(pid, Duration::from_secs(5)).await {
      return StopOutcome::Terminated;
    }
    force_kill_process(pid);
    if wait_for_exit(pid, Duration::from_secs(2)).await {
      return StopOutcome::Killed;
    }
    StopOutcome::StillRunning
  }

  /// Send `Browser.close` on the browser endpoint. The browser answers with an
  /// empty result, or simply drops the socket on its way out; both mean it
  /// agreed, and the caller watches the process rather than the reply.
  async fn browser_close(&self, port: u16) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let version: serde_json::Value = self
      .http_client
      .get(format!("http://127.0.0.1:{port}/json/version"))
      .send()
      .await?
      .json()
      .await?;
    let ws_url = version["webSocketDebuggerUrl"]
      .as_str()
      .ok_or("the browser reported no webSocketDebuggerUrl")?;
    match self
      .send_cdp_command(ws_url, "Browser.close", json!({}))
      .await
    {
      Ok(_) => Ok(()),
      Err(e) if e.to_string().contains("No response received") => Ok(()),
      Err(e) => Err(e),
    }
  }

  /// Opens a URL in a new tab for an existing Wayfern instance.
  pub async fn open_url_in_tab(
    &self,
    profile_path: &str,
    url: &str,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let inner = self.inner.lock().await;
    let target_path = std::path::Path::new(profile_path)
      .canonicalize()
      .unwrap_or_else(|_| std::path::Path::new(profile_path).to_path_buf());

    let port = inner
      .instances
      .values()
      .find(|i| {
        i.profile_path
          .as_deref()
          .map(|p| {
            std::path::Path::new(p)
              .canonicalize()
              .unwrap_or_else(|_| std::path::Path::new(p).to_path_buf())
              == target_path
          })
          .unwrap_or(false)
      })
      .and_then(|i| i.cdp_port)
      .ok_or("Wayfern instance (with CDP port) not found for profile")?;
    drop(inner);
    self.open_url_on_port(port, url).await
  }

  /// Open `url` in a new tab of the browser on `port`, through the CDP HTTP
  /// convenience endpoint, which needs no page target to exist yet.
  async fn open_url_on_port(
    &self,
    port: u16,
    url: &str,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let new_tab_url = format!(
      "http://127.0.0.1:{port}/json/new?{}",
      urlencoding::encode(url)
    );
    let resp = self
      .http_client
      .put(&new_tab_url)
      .send()
      .await
      .map_err(|e| format!("Failed to open new tab: {e}"))?;
    if !resp.status().is_success() {
      return Err(format!("CDP /json/new returned HTTP {}", resp.status()).into());
    }

    log::debug!("Opened URL in new tab cdp_port={port}");
    Ok(())
  }

  /// The DevTools port of the browser running `profile`. An ephemeral or
  /// password-protected profile runs from its RAM directory, not from its
  /// path under the profiles dir, so the lookup goes by the path it ran with.
  pub async fn cdp_port_for_profile(&self, profile: &BrowserProfile) -> Option<u16> {
    let profiles_dir = crate::profile::ProfileManager::instance().get_profiles_dir();
    let path = crate::ephemeral_dirs::get_effective_profile_path(profile, &profiles_dir);
    self.get_cdp_port(&path.to_string_lossy()).await
  }

  pub async fn get_cdp_port(&self, profile_path: &str) -> Option<u16> {
    let inner = self.inner.lock().await;
    let target_path = std::path::Path::new(profile_path)
      .canonicalize()
      .unwrap_or_else(|_| std::path::Path::new(profile_path).to_path_buf());

    for instance in inner.instances.values() {
      if let Some(path) = &instance.profile_path {
        let instance_path = std::path::Path::new(path)
          .canonicalize()
          .unwrap_or_else(|_| std::path::Path::new(path).to_path_buf());
        if instance_path == target_path {
          return instance.cdp_port;
        }
      }
    }
    None
  }

  /// The in-memory instance registered for a profile path, if any.
  fn instance_for_path(
    inner: &WayfernManagerInner,
    target_path: &std::path::Path,
  ) -> Option<WayfernLaunchResult> {
    inner.instances.iter().find_map(|(id, instance)| {
      let path = instance.profile_path.as_deref()?;
      let instance_path = std::path::Path::new(path)
        .canonicalize()
        .unwrap_or_else(|_| std::path::Path::new(path).to_path_buf());
      (instance_path == target_path).then(|| WayfernLaunchResult {
        id: id.clone(),
        processId: instance.process_id,
        profilePath: instance.profile_path.clone(),
        url: instance.url.clone(),
        cdp_port: instance.cdp_port,
        stored_profile: None,
      })
    })
  }

  /// The running browser of a profile. Process checks run without the
  /// `inner` lock, so launch, stop and CDP calls never wait on them.
  pub async fn find_wayfern_by_profile(&self, profile_path: &str) -> Option<WayfernLaunchResult> {
    let target_path = std::path::Path::new(profile_path)
      .canonicalize()
      .unwrap_or_else(|_| std::path::Path::new(profile_path).to_path_buf());

    let known = {
      let inner = self.inner.lock().await;
      Self::instance_for_path(&inner, &target_path)
    };

    if let Some(found) = known {
      if let Some(pid) = found.processId {
        if crate::proxy_storage::is_process_running(pid) {
          return Some(found);
        }
        let mut inner = self.inner.lock().await;
        let same_process = inner
          .instances
          .get(&found.id)
          .is_some_and(|instance| instance.process_id == Some(pid));
        if same_process {
          log::info!(
            "Browser exited profile={} pid={pid}",
            profile_id_in_path(profile_path)
          );
          inner.instances.remove(&found.id);
        }
        return None;
      }
    }

    // If not found in in-memory instances, scan system processes.
    // This handles the case where the GUI was restarted but Wayfern is still running.
    let scan_path = target_path.clone();
    let scanned =
      tokio::task::spawn_blocking(move || Self::find_wayfern_process_by_profile(&scan_path))
        .await
        .ok()
        .flatten();
    if let Some((pid, found_profile_path, cdp_port)) = scanned {
      // A browser seconds old is almost always one this app is still
      // launching: its instance is registered only once the launch finishes.
      let age_s = crate::proxy_storage::process_age_secs(pid);

      let mut inner = self.inner.lock().await;
      // A launch may have registered its browser while the scan ran.
      if let Some(registered) = Self::instance_for_path(&inner, &target_path)
        .filter(|registered| registered.processId.is_some())
      {
        return Some(registered);
      }

      let level = if age_s.is_some_and(|age| age < 120) {
        log::Level::Debug
      } else {
        log::Level::Info
      };
      log::log!(
        level,
        "Browser adopted from a running process profile={} pid={pid} cdp_port={cdp_port:?} age_s={age_s:?}",
        profile_id_in_path(&found_profile_path)
      );

      let instance_id = format!("recovered_{}", pid);
      inner.instances.insert(
        instance_id.clone(),
        WayfernInstance {
          process_id: Some(pid),
          profile_path: Some(found_profile_path.clone()),
          url: None,
          cdp_port,
        },
      );

      return Some(WayfernLaunchResult {
        id: instance_id,
        processId: Some(pid),
        profilePath: Some(found_profile_path),
        url: None,
        cdp_port,
        stored_profile: None,
      });
    }

    None
  }

  /// Scan system processes to find a Wayfern/Chromium process using a specific profile path
  fn find_wayfern_process_by_profile(
    target_path: &std::path::Path,
  ) -> Option<(u32, String, Option<u16>)> {
    use sysinfo::{ProcessRefreshKind, RefreshKind, UpdateKind};

    let system = crate::proxy_storage::process_table(
      RefreshKind::nothing().with_processes(
        ProcessRefreshKind::nothing()
          .with_cmd(UpdateKind::OnlyIfNotSet)
          .without_tasks(),
      ),
    );

    let target_path_str = target_path.to_string_lossy();

    for (pid, process) in system.processes() {
      let cmd = process.cmd();
      if cmd.is_empty() {
        continue;
      }

      let exe_name = process.name().to_string_lossy().to_lowercase();
      let is_chromium_like = exe_name.contains("wayfern")
        || exe_name.contains("chromium")
        || exe_name.contains("chrome");

      if !is_chromium_like {
        continue;
      }

      // Skip child processes: only the main browser process has no --type=.
      let is_child = cmd
        .iter()
        .any(|a| a.to_str().is_some_and(|s| s.starts_with("--type=")));
      if is_child {
        continue;
      }

      let mut matched = false;
      let mut cdp_port: Option<u16> = None;

      for arg in cmd.iter() {
        if let Some(arg_str) = arg.to_str() {
          if let Some(dir_val) = arg_str.strip_prefix("--user-data-dir=") {
            let cmd_path = std::path::Path::new(dir_val)
              .canonicalize()
              .unwrap_or_else(|_| std::path::Path::new(dir_val).to_path_buf());
            if cmd_path == target_path {
              matched = true;
            }
          }

          if let Some(port_val) = arg_str.strip_prefix("--remote-debugging-port=") {
            cdp_port = port_val.parse().ok();
          }
        }
      }

      if matched {
        return Some((pid.as_u32(), target_path_str.to_string(), cdp_port));
      }
    }

    None
  }

  #[allow(dead_code)]
  pub async fn launch_wayfern_profile(
    &self,
    app_handle: &AppHandle,
    profile: &BrowserProfile,
    config: &WayfernConfig,
    url: Option<&str>,
    proxy_url: Option<&str>,
  ) -> Result<WayfernLaunchResult, Box<dyn std::error::Error + Send + Sync>> {
    let profiles_dir = self.get_profiles_dir();
    let profile_path = profiles_dir.join(profile.id.to_string()).join("profile");
    let profile_path_str = profile_path.to_string_lossy().to_string();

    std::fs::create_dir_all(&profile_path)?;

    if let Some(existing) = self.find_wayfern_by_profile(&profile_path_str).await {
      self.stop_wayfern(&existing.id).await?;
    }

    self
      .launch_wayfern(
        app_handle,
        profile,
        &profile_path_str,
        config,
        url,
        proxy_url,
        profile.ephemeral,
        &[],
        None,
        false,
        LaunchKind::Interactive,
        None,
      )
      .await
  }

  #[allow(dead_code)]
  pub async fn cleanup_dead_instances(&self) {
    let known: Vec<(String, u32)> = {
      let inner = self.inner.lock().await;
      inner
        .instances
        .iter()
        .filter_map(|(id, instance)| instance.process_id.map(|pid| (id.clone(), pid)))
        .collect()
    };
    let dead: Vec<(String, u32)> = known
      .into_iter()
      .filter(|(_, pid)| !crate::proxy_storage::is_process_running(*pid))
      .collect();
    if dead.is_empty() {
      return;
    }

    let mut inner = self.inner.lock().await;
    for (id, pid) in dead {
      if inner
        .instances
        .get(&id)
        .is_some_and(|instance| instance.process_id == Some(pid))
      {
        log::debug!("Removed dead browser instance id={id}");
        inner.instances.remove(&id);
      }
    }
  }
}

/// Terminate a browser process by pid.
///
/// Shared with the launch path, which cannot go through `stop_wayfern`: an
/// instance is only registered in `inner.instances` at the very end of
/// `launch_wayfern`, so a launch that aborts part-way has a live process and no
/// id to stop it by.
fn kill_browser_process(pid: u32) {
  #[cfg(unix)]
  terminate_process(pid);
  #[cfg(windows)]
  force_kill_process(pid);
}

static TOKEN_AT_LAUNCH: crate::log_streak::Streak =
  crate::log_streak::Streak::new(module_path!(), "Wayfern token at launch");

/// Fingerprints already read, keyed by browser version and the identity
/// parameters. Kept in memory only.
static FINGERPRINT_VIEWS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, String>>> =
  std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// What the create dialog's screen choice holds. Locked while sizes are read,
/// so a second reader, or a creation that wants the helper, waits for that
/// browser instead of starting another one.
#[derive(Default)]
struct ScreenChoice {
  /// The sizes of each Wayfern version read so far.
  known: HashMap<String, ScreensByOs>,
  /// The browser that read them, kept for the creation that follows.
  helper: Option<ScreenHelper>,
  kept: u64,
}

struct ScreenHelper {
  version: String,
  id: u64,
  session: HeadlessWayfern,
}

impl ScreenChoice {
  /// Keep `session` as the helper and stop it after `SCREEN_HELPER_IDLE`
  /// unless a creation takes it first. Returns the helper it replaces.
  fn keep(&mut self, version: &str, session: HeadlessWayfern) -> Option<HeadlessWayfern> {
    self.kept += 1;
    let id = self.kept;
    tauri::async_runtime::spawn(async move {
      tokio::time::sleep(SCREEN_HELPER_IDLE).await;
      release_screen_helper(Some(id)).await;
    });
    self
      .helper
      .replace(ScreenHelper {
        version: version.to_string(),
        id,
        session,
      })
      .map(|helper| helper.session)
  }
}

static SCREEN_CHOICE: std::sync::LazyLock<AsyncMutex<ScreenChoice>> =
  std::sync::LazyLock::new(|| AsyncMutex::new(ScreenChoice::default()));

/// How long the helper waits for a creation once the sizes are read.
const SCREEN_HELPER_IDLE: Duration = Duration::from_secs(5 * 60);

/// The helper browser for a creation on `version`, when one runs. Waits for
/// sizes being read. A helper of another version is stopped, so a creation
/// never runs beside it.
pub(crate) async fn take_screen_helper(version: &str) -> Option<HeadlessWayfern> {
  let helper = SCREEN_CHOICE.lock().await.helper.take()?;
  let mut session = helper.session;
  if helper.version == version && session.is_running() {
    return Some(session);
  }
  session.stop().await;
  None
}

/// Stop the helper browser; with `only`, only while it is still that one.
pub async fn release_screen_helper(only: Option<u64>) {
  let helper = {
    let mut choice = SCREEN_CHOICE.lock().await;
    match (&choice.helper, only) {
      (Some(helper), Some(id)) if helper.id != id => None,
      _ => choice.helper.take(),
    }
  };
  if let Some(helper) = helper {
    helper.session.stop().await;
  }
}

/// At exit: stop the helper unless sizes are being read right now.
pub fn release_screen_helper_at_exit() {
  let helper = SCREEN_CHOICE
    .try_lock()
    .ok()
    .and_then(|mut choice| choice.helper.take());
  if let Some(helper) = helper {
    tauri::async_runtime::block_on(helper.session.stop());
  }
}

/// How long one `Wayfern.getScreenOptions` call may take.
const SCREEN_OPTIONS_LIMIT: Duration = Duration::from_secs(30);

/// The sizes of a `Wayfern.getScreenOptions` reply, in its order.
fn screen_options_of(reply: &serde_json::Value) -> Vec<ScreenSize> {
  reply
    .get("options")
    .and_then(serde_json::Value::as_array)
    .map(|options| {
      options
        .iter()
        .filter_map(|option| serde_json::from_value::<ScreenSize>(option.clone()).ok())
        .collect()
    })
    .unwrap_or_default()
}

/// The screens a new profile can claim on `version` for `os`, most common
/// first; `None` when there is no choice to offer.
#[tauri::command]
pub async fn get_wayfern_screen_options(
  version: String,
  os: String,
) -> Result<Option<Vec<ScreenSize>>, String> {
  WayfernManager::instance()
    .screen_options(&version, &os)
    .await
}

/// The create dialog closed: its helper browser has nothing left to do.
#[tauri::command]
pub async fn release_wayfern_screen_helper() {
  release_screen_helper(None).await;
}

static WAYFERN_MANAGER: std::sync::LazyLock<WayfernManager> =
  std::sync::LazyLock::new(WayfernManager::new);

/// Deterministically derive a pleasant, distinct window frame color from a
/// profile id so concurrent profile windows are visually distinguishable even
/// when the user has not picked a custom color. Stable per profile (same id
/// always yields the same color). Returns "#RRGGBB".
pub fn derive_profile_color(id: &uuid::Uuid) -> String {
  // FNV-1a over the 16 id bytes -> hue in [0,360). The hue varies per profile
  // while saturation/lightness are fixed to a pastel band (see below).
  let mut h: u32 = 2166136261;
  for &b in id.as_bytes() {
    h = (h ^ u32::from(b)).wrapping_mul(16777619);
  }
  let hue = f64::from(h % 360);
  // Pastel: high lightness + soft saturation so windows stay easy to tell apart
  // without a garish frame.
  let (r, g, b) = hsl_to_rgb(hue, 0.6, 0.8);
  format!("#{r:02x}{g:02x}{b:02x}")
}

/// Convert HSL (h in [0,360), s/l in [0,1]) to 8-bit RGB.
fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
  let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
  let hp = h / 60.0;
  let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
  let (r1, g1, b1) = match hp as i32 {
    0 => (c, x, 0.0),
    1 => (x, c, 0.0),
    2 => (0.0, c, x),
    3 => (0.0, x, c),
    4 => (x, 0.0, c),
    _ => (c, 0.0, x),
  };
  let m = l - c / 2.0;
  let to_u8 = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
  (to_u8(r1), to_u8(g1), to_u8(b1))
}

#[cfg(test)]
mod screen_tests {
  use super::*;

  #[test]
  fn a_chosen_screen_is_sent_for_a_desktop_os_only() {
    let screen = Some(ScreenSize {
      width: 1920,
      height: 1080,
    });
    let mut params = json!({ "operatingSystem": "windows" });
    add_screen(&mut params, screen, "windows");
    assert_eq!(
      params,
      json!({ "operatingSystem": "windows", "screenWidth": 1920, "screenHeight": 1080 })
    );
    for os in ["android", "ios"] {
      let mut params = json!({ "operatingSystem": os });
      add_screen(&mut params, screen, os);
      assert_eq!(params, json!({ "operatingSystem": os }));
    }
    let mut params = json!({ "operatingSystem": "linux" });
    add_screen(&mut params, None, "linux");
    assert_eq!(params, json!({ "operatingSystem": "linux" }));
  }

  #[test]
  fn the_screen_choice_is_read_but_never_stored() {
    let config: WayfernConfig = serde_json::from_value(json!({
      "os": "macos",
      "screen": { "width": 1512, "height": 982 }
    }))
    .unwrap();
    assert_eq!(
      config.screen,
      Some(ScreenSize {
        width: 1512,
        height: 982
      })
    );
    let stored = serde_json::to_value(&config).unwrap();
    assert!(stored.get("screen").is_none());
    assert!(serde_json::from_value::<WayfernConfig>(json!({ "screen": { "width": 1 } })).is_err());
  }

  #[test]
  fn screen_options_keep_the_browsers_order_and_drop_bad_rows() {
    let reply = json!({ "options": [
      { "width": 1920, "height": 1080, "share": 0.4 },
      { "width": 1366 },
      { "width": 2560, "height": 1440, "share": 0.1 },
    ] });
    assert_eq!(
      screen_options_of(&reply),
      vec![
        ScreenSize {
          width: 1920,
          height: 1080
        },
        ScreenSize {
          width: 2560,
          height: 1440
        },
      ]
    );
    assert!(screen_options_of(&json!({})).is_empty());
  }

  #[test]
  fn only_a_desktop_os_has_the_screen_choice() {
    assert!(has_screen_choice("macos") && !has_screen_choice("ios"));
  }

  #[test]
  fn screen_refusals_have_their_own_codes() {
    let code = |message: &str| {
      let detail = format!(
        "CDP error: {}",
        json!({ "code": -32602, "message": message })
      );
      let coded = wayfern_failure(&detail, "WAYFERN_FINGERPRINT_GENERATION_FAILED", None);
      serde_json::from_str::<serde_json::Value>(&coded).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_string()
    };
    assert_eq!(
      code("Wayfern.getScreenOptions lists them"),
      "WAYFERN_SCREEN_NOT_OFFERED"
    );
    assert_eq!(
      code("No fresh identity with that screen was found"),
      "WAYFERN_SCREEN_NOT_FOUND"
    );
  }
}

#[cfg(test)]
mod tests {
  const TIRANA: &str = r#"{"timezone":"Europe/Tirane","timezoneOffset":-60,"language":"sq-AL","languages":["sq-AL","sq"],"latitude":41.3253,"longitude":19.8184}"#;

  #[test]
  fn a_named_location_wins_and_brings_its_offset_and_ladder() {
    let merged = super::WayfernManager::merged_location(
      Some(TIRANA),
      r#"{"language":"en-US","timezone":"America/Chicago","timezoneOffset":-360}"#,
    )
    .unwrap();
    let merged = super::WayfernManager::stored_object(Some(&merged));
    assert_eq!(merged["language"], "en-US");
    assert_eq!(merged["languages"], serde_json::json!(["en-US", "en"]));
    assert_eq!(merged["timezone"], "America/Chicago");
    assert_eq!(
      merged["timezoneOffset"],
      serde_json::json!(super::WayfernManager::timezone_offset_minutes("America/Chicago").unwrap()),
      "the offset follows from the timezone"
    );
    assert_eq!(
      merged["latitude"],
      serde_json::json!(41.3253),
      "unnamed fields stay"
    );

    let ladder = super::WayfernManager::merged_location(
      Some(TIRANA),
      r#"{"language":"en-US","languages":["en-US","de"]}"#,
    )
    .unwrap();
    assert_eq!(
      super::WayfernManager::stored_object(Some(&ladder))["languages"],
      serde_json::json!(["en-US", "de"])
    );
  }

  #[test]
  fn only_a_routed_profile_with_a_location_from_nowhere_is_resolved_at_launch() {
    let routed = crate::profile::BrowserProfile {
      vpn_id: Some("vpn-1".to_string()),
      wayfern_config: Some(super::WayfernConfig {
        identity_id: Some("id-1".to_string()),
        location: Some(TIRANA.to_string()),
        ..Default::default()
      }),
      ..Default::default()
    };
    assert!(super::WayfernManager::location_never_resolved(&routed));

    let with = |edit: fn(&mut crate::profile::BrowserProfile)| {
      let mut profile = routed.clone();
      edit(&mut profile);
      super::WayfernManager::location_never_resolved(&profile)
    };
    assert!(
      !with(|p| p.vpn_id = None),
      "a direct profile has this computer's location"
    );
    assert!(!with(|p| {
      p.wayfern_config.as_mut().unwrap().geo_proxy_signature = Some("v2:vpn:vpn-1".to_string())
    }));
    assert!(!with(|p| {
      p.wayfern_config.as_mut().unwrap().geo_proxy_signature =
        Some(super::NAMED_LOCATION_SIGNATURE.to_string())
    }));
    assert!(!with(|p| {
      p.wayfern_config.as_mut().unwrap().geoip = Some(serde_json::Value::Bool(false))
    }));
    assert!(!with(
      |p| p.wayfern_config.as_mut().unwrap().identity_id = None
    ));
  }

  #[test]
  fn json_text_fields_read_an_object_as_its_text() {
    let config: super::WayfernConfig = serde_json::from_value(serde_json::json!({
      "fingerprint": "{\"platform\":\"Win32\"}",
      "identity_overrides": { "brand": "Google Chrome" },
      "location": { "timezone": "Europe/Paris" },
      "persona": [{ "id": "name", "label": "Name", "value": "A" }],
      "identity_baseline": null,
    }))
    .unwrap();
    assert_eq!(
      config.fingerprint.as_deref(),
      Some(r#"{"platform":"Win32"}"#)
    );
    assert_eq!(
      config.identity_overrides.as_deref(),
      Some(r#"{"brand":"Google Chrome"}"#)
    );
    assert_eq!(
      config.location.as_deref(),
      Some(r#"{"timezone":"Europe/Paris"}"#)
    );
    assert_eq!(
      config.persona.as_deref(),
      Some(r#"[{"id":"name","label":"Name","value":"A"}]"#)
    );
    assert_eq!(config.identity_baseline, None);
    assert_eq!(
      serde_json::from_str::<super::WayfernConfig>("{}")
        .unwrap()
        .identity_overrides,
      None
    );
  }

  #[test]
  fn identity_location_carries_the_exit_for_create_identity() {
    let geo = crate::geolocation::Geolocation {
      locale: crate::geolocation::Locale {
        language: "pt".into(),
        region: Some("BR".into()),
      },
      longitude: -46.63,
      latitude: -23.55,
      timezone: "America/Sao_Paulo".into(),
    };
    assert_eq!(
      super::WayfernManager::identity_location(&geo),
      serde_json::json!({
        "timezone": "America/Sao_Paulo",
        "language": "pt-BR",
        "latitude": -23.55,
        "longitude": -46.63,
      })
    );
  }

  use super::*;

  #[test]
  fn launch_args_default_and_round_trip() {
    let legacy: WayfernConfig = serde_json::from_str("{}").unwrap();
    assert!(legacy.launch_args.is_empty());
    let config: WayfernConfig = serde_json::from_str(
      r#"{"launch_args":["--disable-gpu","--disk-cache-dir=/tmp/cache with spaces"]}"#,
    )
    .unwrap();
    let saved = serde_json::to_string(&config).unwrap();
    let loaded: WayfernConfig = serde_json::from_str(&saved).unwrap();
    assert_eq!(loaded.launch_args, config.launch_args);
  }

  fn code_and_argument(error: &str) -> (String, String) {
    let value: serde_json::Value = serde_json::from_str(error).unwrap();
    (
      value["code"].as_str().unwrap_or_default().to_string(),
      value["params"]["argument"]
        .as_str()
        .unwrap_or_default()
        .to_string(),
    )
  }

  #[test]
  fn launch_args_accept_supported_switches_as_single_arguments() {
    let args = vec![
      "  --disable-gpu  ".to_string(),
      "".to_string(),
      "--autoplay-policy=no-user-gesture-required".to_string(),
      "--renderer-process-limit=8".to_string(),
      "--disable-features=OverlayScrollbar,TranslateUI".to_string(),
    ];
    assert_eq!(
      validate_launch_args(&args, true).unwrap(),
      vec![
        "--disable-gpu",
        "--autoplay-policy=no-user-gesture-required",
        "--renderer-process-limit=8",
        "--disable-features=OverlayScrollbar,TranslateUI",
      ]
    );
  }

  #[test]
  fn launch_args_need_automation_but_clearing_them_does_not() {
    assert!(validate_launch_args(&[], false).unwrap().is_empty());
    assert!(validate_launch_args(&["  ".to_string()], false)
      .unwrap()
      .is_empty());
    let error = validate_launch_args(&["--disable-gpu".to_string()], false).unwrap_err();
    assert_eq!(
      code_and_argument(&error).0,
      "WAYFERN_LAUNCH_ARGS_REQUIRES_PRO"
    );
  }

  #[test]
  fn launch_args_refuse_switches_that_run_programs_or_weaken_the_browser() {
    for arg in [
      "--renderer-cmd-prefix=/tmp/x",
      "--gpu-launcher=/tmp/x",
      "--utility-cmd-prefix=/tmp/x",
      "--browser-subprocess-path=/tmp/x",
      "--zygote-cmd-prefix=/tmp/x",
      "--disable-web-security",
      "--ignore-certificate-errors",
      "--allow-file-access-from-files",
      "--remote-allow-origins=*",
      "--custom-devtools-frontend=http://x",
      "--js-flags=--expose-gc",
      "--single-process",
      "--log-net-log=/tmp/net.json",
      "--force-webrtc-ip-handling-policy=default",
      "--disable-blink-features=AutomationControlled",
      "--enable-automation",
      "--enable-logging=stderr",
      "--log-level=3",
    ] {
      let error = validate_launch_args(&[arg.to_string()], true).unwrap_err();
      let (code, argument) = code_and_argument(&error);
      assert_eq!(code, "WAYFERN_LAUNCH_ARG_NOT_ALLOWED", "{arg}");
      assert_eq!(argument, arg.split('=').next().unwrap());
    }
  }

  #[test]
  fn launch_args_name_the_switches_donut_controls() {
    for arg in [
      "--user-data-dir=/tmp/other",
      "--profile-directory=Other",
      "--remote-debugging-port=9222",
      "--remote-debugging-pipe",
      "--proxy-server=http://other:8080",
      "--no-proxy-server",
      "--host-resolver-rules=MAP * other",
      "--host-rules=MAP * other",
      "--headless=new",
      "--wayfern-identity-file=/tmp/other",
      "--window-size=800,600",
      "--load-extension=/tmp/ext",
      "--password-store=gnome",
      "--no-sandbox",
      "--user-agent=Other",
      "--lang=de",
      "--disk-cache-dir=/tmp/cache",
    ] {
      let error = validate_launch_args(&[arg.to_string()], true).unwrap_err();
      let (code, argument) = code_and_argument(&error);
      assert_eq!(code, "WAYFERN_LAUNCH_ARG_RESERVED", "{arg}");
      assert_eq!(argument, arg.split('=').next().unwrap());
    }
  }

  #[test]
  fn launch_args_reject_malformed_input_and_bad_values() {
    for arg in [
      "--",
      "https://example.com",
      "--window-size 800,600",
      "--USER-DATA-DIR=/tmp/other",
      "-disable-gpu",
      "/disable-gpu",
      "--disable\u{200b}-gpu",
      "--value=one\ntwo",
      "--value=one\0two",
    ] {
      let error = validate_launch_args(&[arg.to_string()], true).unwrap_err();
      assert!(error.contains("WAYFERN_LAUNCH_ARG_INVALID"), "{arg:?}");
    }
    for arg in [
      "--disable-gpu=1",
      "--autoplay-policy=always",
      "--renderer-process-limit=0",
      "--renderer-process-limit=1000",
      "--num-raster-threads=two",
      "--disable-features=",
      "--enable-features=BluetoothScanning",
      "--enable-features=Good,AsyncDns",
      "--enable-features=Name<Trial",
      "--enable-features=Name:param/value",
    ] {
      let error = validate_launch_args(&[arg.to_string()], true).unwrap_err();
      assert_eq!(
        code_and_argument(&error).0,
        "WAYFERN_LAUNCH_ARG_VALUE_INVALID",
        "{arg}"
      );
    }
  }

  #[test]
  fn launch_args_are_limited_in_count_and_length() {
    let many = vec!["--disable-gpu".to_string(); MAX_LAUNCH_ARGS + 1];
    let error = validate_launch_args(&many, true).unwrap_err();
    assert_eq!(code_and_argument(&error).0, "WAYFERN_LAUNCH_ARGS_LIMIT");
    let long = format!("--disable-features={}", "A".repeat(MAX_LAUNCH_ARG_CHARS));
    let error = validate_launch_args(&[long], true).unwrap_err();
    assert_eq!(code_and_argument(&error).0, "WAYFERN_LAUNCH_ARGS_LIMIT");
    assert!(validate_launch_args(&vec!["--mute-audio".to_string(); MAX_LAUNCH_ARGS], true).is_ok());
  }

  #[test]
  fn launch_args_merge_repeated_feature_lists() {
    let mut args = vec!["--user-data-dir=/tmp/profile".to_string()];
    let custom = validate_launch_args(
      &[
        "--disable-features=OverlayScrollbar,CustomFeature".to_string(),
        "--disable-features=AnotherFeature".to_string(),
        "--enable-features=EnabledFeature".to_string(),
        "--enable-features=OtherEnabledFeature".to_string(),
        "--disable-gpu".to_string(),
      ],
      true,
    )
    .unwrap();
    apply_launch_args(&mut args, &custom);
    assert_eq!(
      args,
      vec![
        "--user-data-dir=/tmp/profile",
        "--disable-features=OverlayScrollbar,CustomFeature,AnotherFeature",
        "--enable-features=EnabledFeature,OtherEnabledFeature",
        "--disable-gpu",
      ]
    );
  }

  #[test]
  fn remote_socks_url_detection() {
    // Remote socks upstreams (the hyper-util-affected case) are detected...
    assert!(WayfernManager::needs_local_worker_for_probe(
      "socks5://user:pass@gw.dataimpulse.com:10000"
    ));
    assert!(WayfernManager::needs_local_worker_for_probe(
      "socks5://1.2.3.4:1080"
    ));
    assert!(WayfernManager::needs_local_worker_for_probe(
      "socks4://1.2.3.4:1080"
    ));

    // ...but the app's own loopback workers are not. socks is a non-special
    // URL scheme, so the IP literal parses as Host::Domain — the launch-time
    // randomize path depends on this returning false.
    assert!(!WayfernManager::needs_local_worker_for_probe(
      "socks5://127.0.0.1:24001"
    ));
    assert!(!WayfernManager::needs_local_worker_for_probe(
      "socks5://[::1]:24001"
    ));
    assert!(!WayfernManager::needs_local_worker_for_probe(
      "socks5://localhost:24001"
    ));

    // http/https reqwest proxies natively, so they stay on the direct path.
    assert!(!WayfernManager::needs_local_worker_for_probe(
      "http://gw.dataimpulse.com:10000"
    ));
    assert!(!WayfernManager::needs_local_worker_for_probe(
      "https://gw.dataimpulse.com:10000"
    ));
    // A hostless socks URL has nothing to route to; reqwest cannot use it, and
    // the worker path ends in a skipped probe rather than an unproxied one.
    assert!(!WayfernManager::needs_local_worker_for_probe("socks5://"));
    // An unparsable upstream asks for a worker ON PURPOSE. It used to answer
    // "no worker needed", which sent it down the arm that hands reqwest the raw
    // string, and reqwest answers garbage by silently going DIRECT. The worker
    // will fail to start for a malformed URL, and that failure now skips the
    // probe entirely, which is the outcome we want: no geolocation beats
    // geolocation taken from the user's own address.
    assert!(WayfernManager::needs_local_worker_for_probe("not a url"));

    // The schemes reqwest ACCEPTS and then silently does not proxy. Before
    // these were routed through a local worker, the fingerprint's geolocation
    // probe went out from the user's real address with nothing logged.
    // `httpstls` is NOT in this group: `reqwest_upstream_url` rewrites it to
    // `https://`, which reqwest proxies natively and over TLS, so the probe
    // genuinely goes through the proxy without spawning a worker. The rewrite
    // is what makes it safe, which is why the filter measures the REWRITTEN url
    // rather than the stored one.
    assert!(!WayfernManager::needs_local_worker_for_probe(
      "httpstls://user:pass@proxy.example.com:443"
    ));
    assert!(WayfernManager::needs_local_worker_for_probe(
      "ss://method:pass@1.2.3.4:8388"
    ));
    assert!(WayfernManager::needs_local_worker_for_probe(
      "vless://uuid@1.2.3.4:443"
    ));
    // Loopback is exempt ONLY for schemes reqwest can proxy. `httpstls` is
    // rewritten to `https`, so a loopback one genuinely needs no worker.
    assert!(!WayfernManager::needs_local_worker_for_probe(
      "httpstls://127.0.0.1:8443"
    ));
    // But a LOOPBACK ss/vless is still a scheme reqwest discards. Exempting
    // these re-opened the entire leak for anyone pointing at a locally
    // forwarded Shadowsocks or VLESS endpoint.
    for loopback in [
      "ss://cipher:pw@127.0.0.1:8388",
      "ss://cipher:pw@localhost:8388",
      "ss://cipher:pw@[::1]:8388",
      "shadowsocks://cipher:pw@127.0.0.1:8388",
      "vless://uuid@127.0.0.1:443",
    ] {
      assert!(
        WayfernManager::needs_local_worker_for_probe(loopback),
        "{loopback} must still go through a worker"
      );
    }
    // An ALLOW-list, so a scheme nobody anticipated cannot fall through.
    // `proxy_type` is free text via POST /v1/proxies, import_proxies_json and
    // the MCP tool, so this is reachable without a code change. Note this only
    // says "reqwest must not be handed it", whether anything here can carry it
    // is `probe_route`'s answer, tested below.
    for unknown in [
      "trojan://gw.example.com:443",
      "hysteria2://gw.example.com:443",
      "wireguard://gw.example.com:51820",
      "SS://cipher:pw@1.2.3.4:8388",
    ] {
      assert!(
        WayfernManager::needs_local_worker_for_probe(unknown),
        "{unknown} is not proxyable by reqwest and must not be handed to it"
      );
    }
    // socks5h is proxyable and remote, so it keeps the socks rule.
    assert!(WayfernManager::needs_local_worker_for_probe(
      "socks5h://1.2.3.4:1080"
    ));
    // http/https reqwest proxies natively, so they stay on the direct path.
    assert!(!WayfernManager::needs_local_worker_for_probe(
      "https://user:pass@proxy.example.com:8443"
    ));
  }

  /// A complete VLESS + XTLS Vision + REALITY URI.
  fn valid_vless_uri() -> String {
    "vless://6d6e21a1-4829-4d2b-bc7f-1b25707b61e4@vpn.example.com:443\
?security=reality&flow=xtls-rprx-vision&encryption=none&type=tcp&sni=a.com\
&pbk=mQB9jxUDHO7g49VaNXLEdcNQ_jLhTbLolUsMUNwb6W4&sid=00&fp=chrome"
      .to_string()
  }

  #[test]
  fn worker_upstream_url_mirrors_what_donut_proxy_can_actually_dial() {
    // This list is `proxy_server::dial_upstream`'s match arms. Anything outside
    // it reaches that function's `_` arm, and every request through the worker
    // fails as "Unsupported upstream proxy scheme".
    for carried in [
      "http://gw.example.com:8080",
      "https://gw.example.com:8080",
      "httpstls://user:pass@gw.example.com:443",
      "socks4://1.2.3.4:1080",
      "socks5://user:pass@gw.example.com:1080",
      "ss://aes-256-gcm:pw@1.2.3.4:8388",
      "shadowsocks://aes-256-gcm:pw@1.2.3.4:8388",
    ] {
      assert_eq!(
        WayfernManager::worker_upstream_url(carried).as_deref(),
        Some(carried),
        "{carried} is dialable by a donut-proxy worker and must pass through unchanged"
      );
    }

    // VLESS is the whole point of this defect: a worker started on it can never
    // complete a single request, so it must not be offered as a transport.
    assert_eq!(
      WayfernManager::worker_upstream_url(&valid_vless_uri()),
      None,
      "a donut-proxy worker cannot speak VLESS"
    );
    for unspeakable in [
      "vless://uuid@1.2.3.4:443",
      "trojan://gw.example.com:443",
      "hysteria2://gw.example.com:443",
      "wireguard://gw.example.com:51820",
      // A proxy behind another one: only its relay carries traffic.
      "chained+http://gw.example.com:8080",
      "chained+socks5://user:pass@gw.example.com:1080",
      "not a url",
    ] {
      assert_eq!(
        WayfernManager::worker_upstream_url(unspeakable),
        None,
        "{unspeakable} is not dialable by a donut-proxy worker"
      );
    }

    // The "resolve at the exit" spellings mean the same thing to the worker,
    // which hands the target hostname to the SOCKS server rather than resolving
    // it here, but `dial_upstream` matches the scheme literally, so they have
    // to arrive spelled the way it matches.
    assert_eq!(
      WayfernManager::worker_upstream_url("socks5h://user:pass@gw.example.com:1080").as_deref(),
      Some("socks5://user:pass@gw.example.com:1080")
    );
    assert_eq!(
      WayfernManager::worker_upstream_url("socks4a://1.2.3.4:1080").as_deref(),
      Some("socks4://1.2.3.4:1080")
    );
    // An uppercase scheme is still the same scheme; `Url::parse` lowercases it
    // anyway, so normalizing here keeps the allow-list from rejecting it.
    assert_eq!(
      WayfernManager::worker_upstream_url("SS://aes-256-gcm:pw@1.2.3.4:8388").as_deref(),
      Some("ss://aes-256-gcm:pw@1.2.3.4:8388")
    );
  }

  #[test]
  fn vless_is_probed_through_xray_or_not_at_all_but_never_through_a_worker() {
    // A complete VLESS URI: an Xray-core sidecar carries the hop, exactly as
    // browser_runner does for a VLESS launch.
    let uri = valid_vless_uri();
    assert_eq!(
      WayfernManager::probe_route(&uri),
      ProbeRoute::Xray(uri.clone())
    );
    // Every other protocol the sidecar speaks takes the same route.
    for link in [
      "vless://6d6e21a1-4829-4d2b-bc7f-1b25707b61e4@a.com:443?security=tls&type=ws",
      "trojan://pw@tj.example.com:443?sni=tj.example.com",
      "hysteria2://pw@hy.example.com:443/",
    ] {
      assert_eq!(
        WayfernManager::probe_route(link),
        ProbeRoute::Xray(link.to_string())
      );
    }

    // A `vless://host:port` is what a stored VLESS proxy collapses to when it
    // is rendered as `type://host:port`: no id, no flow, no REALITY key. Xray
    // cannot dial it and neither can a worker, so the probe is skipped and the
    // location is left ungenerated rather than defaulted.
    for lossy in [
      "vless://vpn.example.com:443",
      "vless://uuid@vpn.example.com:443",
      // Right shape, unsupported transport, still nothing that can carry it.
      "vless://6d6e21a1-4829-4d2b-bc7f-1b25707b61e4@a.com:443?security=tls&type=kcp",
      "trojan://gw.example.com:443",
    ] {
      assert_eq!(
        WayfernManager::probe_route(lossy),
        ProbeRoute::Unroutable,
        "{lossy} has no transport and must not start a worker"
      );
    }

    // And no VLESS shape may EVER resolve to a plain donut-proxy worker: that
    // worker answers every request with "Unsupported upstream proxy scheme",
    // which used to land as a default America/New_York in the fingerprint.
    for any_vless in [
      uri.as_str(),
      "vless://vpn.example.com:443",
      "vless://uuid@127.0.0.1:443",
      "VLESS://vpn.example.com:443",
    ] {
      assert!(
        !matches!(
          WayfernManager::probe_route(any_vless),
          ProbeRoute::Worker(_) | ProbeRoute::Reqwest(_)
        ),
        "{any_vless} must never be handed to a donut-proxy worker or to reqwest"
      );
    }
  }

  #[test]
  fn probe_route_sends_each_upstream_to_something_that_carries_it() {
    // reqwest proxies these itself; `httpstls` arrives already rewritten to the
    // `https` spelling reqwest understands.
    assert_eq!(
      WayfernManager::probe_route("http://gw.example.com:8080"),
      ProbeRoute::Reqwest("http://gw.example.com:8080".into())
    );
    assert_eq!(
      WayfernManager::probe_route("httpstls://user:pass@gw.example.com:443"),
      ProbeRoute::Reqwest("https://user:pass@gw.example.com:443".into())
    );
    // A loopback socks upstream IS the local worker the browser already uses,
    // so it needs no second one. This is the launch-time path.
    assert_eq!(
      WayfernManager::probe_route("socks5://127.0.0.1:24001"),
      ProbeRoute::Reqwest("socks5://127.0.0.1:24001".into())
    );

    // Remote SOCKS and Shadowsocks go through a worker, which speaks both.
    assert_eq!(
      WayfernManager::probe_route("socks5://user:pass@gw.example.com:1080"),
      ProbeRoute::Worker("socks5://user:pass@gw.example.com:1080".into())
    );
    assert_eq!(
      WayfernManager::probe_route("ss://aes-256-gcm:pw@1.2.3.4:8388"),
      ProbeRoute::Worker("ss://aes-256-gcm:pw@1.2.3.4:8388".into())
    );
    // The worker matches `socks5`, not `socks5h`, so the route carries the
    // spelling it dials rather than the stored one.
    assert_eq!(
      WayfernManager::probe_route("socks5h://1.2.3.4:1080"),
      ProbeRoute::Worker("socks5://1.2.3.4:1080".into())
    );

    // Schemes nothing here speaks, and Xray links with no credential to dial.
    // `proxy_type` is free text through the REST API and MCP, so these are
    // reachable without a code change, and each one must end in a skipped
    // probe rather than a fabricated location.
    for unroutable in [
      "trojan://gw.example.com:443",
      "hysteria2://gw.example.com:443",
      "wireguard://gw.example.com:51820",
      // A proxy behind another one: only its relay carries traffic.
      "chained+http://gw.example.com:8080",
      "chained+socks5://user:pass@gw.example.com:1080",
      "not a url",
    ] {
      assert_eq!(
        WayfernManager::probe_route(unroutable),
        ProbeRoute::Unroutable,
        "{unroutable} has no transport that carries it"
      );
    }
  }

  #[test]
  fn a_pinned_geoip_ip_still_resolves_on_a_routed_profile() {
    // The probe is skipped only when it would actually leave this machine with
    // nothing to carry it. A routed profile whose location comes from a pinned
    // geoip IP resolves it locally, so it must not be skipped for want of a
    // transport it never needed.
    assert!(!WayfernManager::must_skip_probe(true, false, false));
    // Geolocation genuinely going out over a routed profile's upstream, with no
    // transport built: this is the case that must never probe.
    assert!(WayfernManager::must_skip_probe(true, true, false));
    // Transport built, or nothing routed: probe away.
    assert!(!WayfernManager::must_skip_probe(true, true, true));
    assert!(!WayfernManager::must_skip_probe(false, true, false));
  }

  #[tokio::test]
  async fn a_failed_geolocation_probe_leaves_the_location_ungenerated() {
    // A geoip string skips the network fetch entirely and fails in the local
    // MaxMind lookup, so this drives apply_geolocation's Err branch with no
    // network, no proxy and no worker.
    let mut fingerprint = json!({ "platform": "Win32" });
    let applied =
      WayfernManager::apply_geolocation(&mut fingerprint, None, Some(&json!("not-an-ip"))).await;

    assert!(!applied, "a failed lookup must not report success");
    let obj = fingerprint
      .as_object()
      .expect("fingerprint stays an object");
    for invented in [
      "timezone",
      "timezoneOffset",
      "latitude",
      "longitude",
      "language",
      "languages",
    ] {
      assert!(
        !obj.contains_key(invented),
        "a failed probe must not invent {invented}: {obj:?}"
      );
    }
    assert_eq!(obj.get("platform"), Some(&json!("Win32")));
  }

  #[tokio::test]
  async fn a_failed_geolocation_probe_does_not_overwrite_a_real_location() {
    // The other half: a fingerprint that already carries a resolved location
    // keeps it verbatim when a later probe fails.
    let mut fingerprint = json!({
      "timezone": "Europe/Berlin",
      "timezoneOffset": -60,
      "latitude": 52.52,
    });
    let applied =
      WayfernManager::apply_geolocation(&mut fingerprint, None, Some(&json!("not-an-ip"))).await;

    assert!(!applied);
    assert_eq!(fingerprint["timezone"], json!("Europe/Berlin"));
    assert_eq!(fingerprint["timezoneOffset"], json!(-60));
    assert_eq!(fingerprint["latitude"], json!(52.52));
  }

  fn obj(json: &str) -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str(json).expect("test fixture must be an object")
  }

  fn identity_config(timezone: Option<&str>) -> WayfernConfig {
    let mut location = serde_json::Map::new();
    if let Some(tz) = timezone {
      location.insert("timezone".into(), json!(tz));
      location.insert("timezoneOffset".into(), json!(60));
    }
    location.insert("language".into(), json!("de-DE"));
    location.insert("languages".into(), json!(["de-DE", "de"]));
    location.insert("latitude".into(), json!(52.52));
    location.insert("longitude".into(), json!(13.405));
    WayfernConfig {
      identity_id: Some("3fa85f64-5717-4562-b3fc-2c963f66afa6".into()),
      os: Some("windows".into()),
      location: Some(serde_json::Value::Object(location).to_string()),
      identity_overrides: Some(r#"{"hardwareConcurrency":8}"#.into()),
      ..Default::default()
    }
  }

  #[test]
  fn the_launch_identity_document_carries_exactly_what_the_browser_reads() {
    let document =
      WayfernManager::launch_identity_document(&identity_config(Some("Europe/Berlin")), "macos")
        .expect("a complete identity profile yields a document");
    assert_eq!(
      document,
      json!({
        "identityId": "3fa85f64-5717-4562-b3fc-2c963f66afa6",
        "operatingSystem": "windows",
        "timezone": "Europe/Berlin",
        "language": "de-DE",
        "latitude": 52.52,
        "longitude": 13.405,
        "overrides": {"hardwareConcurrency": 8}
      })
    );
  }

  #[test]
  fn the_launch_identity_document_needs_a_timezone_and_an_identity() {
    assert!(WayfernManager::launch_identity_document(&identity_config(None), "windows").is_none());
    let mut no_identity = identity_config(Some("Europe/Berlin"));
    no_identity.identity_id = Some("  ".into());
    assert!(WayfernManager::launch_identity_document(&no_identity, "windows").is_none());
    // A stored device payload gets no launch file.
    let mut legacy = identity_config(Some("Europe/Berlin"));
    legacy.fingerprint = Some("{}".into());
    assert!(WayfernManager::launch_identity_document(&legacy, "windows").is_none());
  }

  #[test]
  fn an_unclaimed_identity_keeps_the_os_of_the_machine_that_created_it() {
    // A profile with no OS set keeps the OS of the machine that created it,
    // also after sync to another OS.
    let mut no_os = identity_config(Some("Europe/Berlin"));
    no_os.os = None;
    for created_on in ["macos", "windows", "linux"] {
      let profile = BrowserProfile {
        browser: "wayfern".into(),
        host_os: Some(created_on.into()),
        ..Default::default()
      };
      assert_eq!(
        WayfernManager::launch_identity_document(&no_os, &profile.native_os()).unwrap()
          ["operatingSystem"],
        json!(created_on)
      );
    }
    // An OS that is set wins over the creating machine.
    assert_eq!(
      WayfernManager::launch_identity_document(&identity_config(Some("Europe/Berlin")), "linux")
        .unwrap()["operatingSystem"],
      json!("windows")
    );
  }

  #[test]
  fn the_launch_identity_document_omits_what_the_location_lacks() {
    let mut config = identity_config(Some("Asia/Tokyo"));
    config.location = Some(r#"{"timezone":"Asia/Tokyo","latitude":35.6}"#.into());
    config.identity_overrides = None;
    let document = WayfernManager::launch_identity_document(&config, "macos").unwrap();
    assert_eq!(
      document,
      json!({
        "identityId": "3fa85f64-5717-4562-b3fc-2c963f66afa6",
        "operatingSystem": "windows",
        "timezone": "Asia/Tokyo"
      }),
      "a lone latitude, an absent language and empty overrides must not travel"
    );
  }

  #[test]
  fn the_device_is_read_from_the_stored_identity_edits_and_location() {
    let params = WayfernManager::identity_params(&identity_config(None), "macos")
      .expect("an identity profile is read through its identity");
    assert_eq!(
      serde_json::Value::Object(params),
      json!({
        "identityId": "3fa85f64-5717-4562-b3fc-2c963f66afa6",
        "operatingSystem": "windows",
        "language": "de-DE",
        "latitude": 52.52,
        "longitude": 13.405,
        "overrides": {"hardwareConcurrency": 8}
      }),
      "the edits travel, and a location without a timezone still does"
    );

    let mut no_os = identity_config(Some("Europe/Berlin"));
    no_os.os = None;
    assert_eq!(
      WayfernManager::identity_params(&no_os, "linux").unwrap()["operatingSystem"],
      json!("linux")
    );

    let mut legacy = identity_config(Some("Europe/Berlin"));
    legacy.fingerprint = Some("{}".into());
    assert!(WayfernManager::identity_params(&legacy, "windows").is_none());
    let mut no_identity = identity_config(Some("Europe/Berlin"));
    no_identity.identity_id = None;
    assert!(WayfernManager::identity_params(&no_identity, "windows").is_none());
  }

  #[test]
  fn the_device_view_is_the_answer_with_the_stored_location_filled_in() {
    let location = obj(
      r#"{"timezone":"Europe/Berlin","timezoneOffset":-60,"languages":["de-DE","de"],"accuracy":20}"#,
    );
    let answer = json!({
      "identity": {
        "platform": "Win32",
        "hardwareConcurrency": 8,
        "timezone": "Europe/Berlin",
        "languages": ["de-DE"]
      }
    });
    let view = WayfernManager::identity_view(&answer, &location).unwrap();
    assert_eq!(view["hardwareConcurrency"], json!(8));
    assert_eq!(view["timezoneOffset"], json!(-60));
    assert_eq!(view["accuracy"], json!(20));
    assert_eq!(
      view["languages"],
      json!(["de-DE"]),
      "what the browser answers wins over the stored location"
    );

    for empty in [
      json!({"identity": {}}),
      json!({}),
      json!({"identity": null}),
    ] {
      assert!(
        WayfernManager::identity_view(&empty, &location).is_none(),
        "{empty}: an answer without a fingerprint gives none, location or not"
      );
    }
  }

  #[test]
  fn start_pages_open_on_a_persons_launch_and_replace_the_last_session() {
    let pages = vec![
      "https://a.example/".to_string(),
      "https://b.example/".to_string(),
    ];
    assert_eq!(
      launch_pages(None, &pages, LaunchKind::Interactive),
      ["https://a.example/", "https://b.example/"]
    );
    assert_eq!(
      launch_pages(
        Some("https://given.example/"),
        &pages,
        LaunchKind::Interactive
      ),
      ["https://given.example/"],
      "an explicit URL wins over the start pages"
    );
    assert!(launch_pages(None, &pages, LaunchKind::Automation).is_empty());
    assert!(session_restore_verdict(
      &WayfernConfig::default(),
      LaunchKind::Interactive,
      false,
      false,
      false,
      true,
      true
    )
    .is_err());
  }

  #[test]
  fn session_restore_is_only_for_a_persons_launch_with_a_launch_file() {
    let config = WayfernConfig::default();
    let interactive = |c: &WayfernConfig| {
      session_restore_verdict(c, LaunchKind::Interactive, false, false, false, true, false)
    };
    assert_eq!(interactive(&config), Ok(()));
    assert!(session_restore_verdict(
      &config,
      LaunchKind::Automation,
      false,
      false,
      false,
      true,
      false
    )
    .is_err());
    assert!(session_restore_verdict(
      &config,
      LaunchKind::Interactive,
      true,
      false,
      false,
      true,
      false
    )
    .is_err());
    assert!(session_restore_verdict(
      &config,
      LaunchKind::Interactive,
      false,
      true,
      false,
      true,
      false
    )
    .is_err());
    assert!(session_restore_verdict(
      &config,
      LaunchKind::Interactive,
      false,
      false,
      true,
      true,
      false
    )
    .is_err());
    assert!(
      session_restore_verdict(
        &config,
        LaunchKind::Interactive,
        false,
        false,
        false,
        false,
        false
      )
      .is_err(),
      "a fingerprint set after the window opens gets no restored session"
    );
    let off = WayfernConfig {
      restore_session: Some(false),
      ..Default::default()
    };
    assert!(interactive(&off).is_err());
    let randomized = WayfernConfig {
      randomize_fingerprint_on_launch: Some(true),
      ..Default::default()
    };
    assert!(interactive(&randomized).is_err());
    let explicit_on = WayfernConfig {
      restore_session: Some(true),
      ..Default::default()
    };
    assert_eq!(interactive(&explicit_on), Ok(()));
  }

  #[test]
  fn the_webrtc_mode_reads_the_new_field_then_the_legacy_flag() {
    assert_eq!(
      WebRtcMode::from_config(&WayfernConfig::default()),
      WebRtcMode::Auto
    );
    let legacy = WayfernConfig {
      block_webrtc: Some(true),
      ..Default::default()
    };
    assert_eq!(WebRtcMode::from_config(&legacy), WebRtcMode::Block);
    let both = WayfernConfig {
      block_webrtc: Some(true),
      webrtc_mode: Some("tcp_only".into()),
      ..Default::default()
    };
    assert_eq!(WebRtcMode::from_config(&both), WebRtcMode::TcpOnly);
    let unknown = WayfernConfig {
      webrtc_mode: Some("sideways".into()),
      ..Default::default()
    };
    assert_eq!(WebRtcMode::from_config(&unknown), WebRtcMode::Auto);
    assert_eq!(WebRtcMode::parse("TCP-ONLY"), Some(WebRtcMode::TcpOnly));
  }

  #[test]
  fn the_webrtc_switches_carry_the_exit_only_when_it_can_be_used() {
    assert_eq!(
      webrtc_switches(WebRtcMode::Block, Some("8.8.8.8")),
      vec!["--wayfern-webrtc-mode=block".to_string()]
    );
    assert_eq!(
      webrtc_switches(WebRtcMode::TcpOnly, Some(" 8.8.8.8 ")),
      vec![
        "--wayfern-webrtc-mode=tcp_only".to_string(),
        "--wayfern-webrtc-exit-ip=8.8.8.8".to_string()
      ]
    );
    assert_eq!(
      webrtc_switches(WebRtcMode::Auto, Some("not an ip")),
      vec!["--wayfern-webrtc-mode=auto".to_string()],
      "a literal the browser would refuse is not passed at all"
    );
    assert_eq!(
      webrtc_switches(WebRtcMode::Auto, None),
      vec!["--wayfern-webrtc-mode=auto".to_string()]
    );
  }

  #[test]
  fn the_persona_document_is_written_per_profile() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_string_lossy().to_string();
    let seed = "3fa85f64-5717-4562-b3fc-2c963f66afa6";
    let switch = persona_switch(&dir, seed, None).unwrap();
    let path = root
      .path()
      .join("wayfern-persona.json")
      .canonicalize()
      .unwrap();
    assert_eq!(
      switch,
      format!("--wayfern-profile-persona={}", path.display())
    );
    let document: serde_json::Value =
      serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
      document["fields"].as_array().unwrap().len(),
      crate::wayfern_persona::FIELD_IDS.len()
    );

    // An edit lands, and a malformed edit blob is ignored rather than fatal.
    persona_switch(
      &dir,
      seed,
      Some(r#"[{"id":"email","label":"Email","value":"me@example.com"}]"#),
    )
    .unwrap();
    let edited: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(edited["fields"]
      .as_array()
      .unwrap()
      .iter()
      .any(|f| f["id"] == "email" && f["value"] == "me@example.com"));
    assert!(persona_switch(&dir, seed, Some("not json")).is_some());
  }

  #[test]
  fn the_camera_switches_pass_the_file_and_a_sane_crop() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("frame.png");
    std::fs::write(&file, b"not really a png").unwrap();
    let path = file.to_string_lossy().to_string();
    let config = |file: Option<&str>, crop: Option<&str>| WayfernConfig {
      camera_file: file.map(str::to_string),
      camera_crop: crop.map(str::to_string),
      ..Default::default()
    };
    let profile = tempfile::tempdir().unwrap();
    let camera_switches = |config: &WayfernConfig| camera_switches(profile.path(), config);
    assert!(camera_switches(&config(None, Some("0,0,10,10"))).is_empty());
    assert_eq!(
      camera_switches(&config(Some("/nope/frame.png"), None)),
      vec!["--wayfern-camera-file=/nope/frame.png".to_string()],
      "a missing file still keeps the computer's camera off"
    );
    assert_eq!(
      camera_switches(&config(Some(&path), Some("0,0,640,480"))),
      vec![
        format!("--wayfern-camera-file={path}"),
        "--wayfern-camera-crop=0,0,640,480".to_string()
      ]
    );
    assert_eq!(
      camera_switches(&config(Some(&path), Some("0,0,0,480"))),
      vec![format!("--wayfern-camera-file={path}")],
      "a crop with no area is dropped, the source is not"
    );
    assert!(!valid_camera_crop("1,2,3"));
    assert!(!valid_camera_crop("-1,0,10,10"));
    assert!(valid_camera_crop(" 1, 2, 30, 40 "));
  }

  #[test]
  fn the_camera_source_travels_with_the_profile() {
    let chosen_on = tempfile::tempdir().unwrap();
    let file = chosen_on.path().join("frame.png");
    std::fs::write(&file, b"frame").unwrap();
    let path = file.to_string_lossy().to_string();
    let profile = tempfile::tempdir().unwrap();

    assert_eq!(camera_source(profile.path(), &path), path);
    let carried = profile.path().join(CARRIED_CAMERA_DIR).join("frame.png");
    assert_eq!(std::fs::read(&carried).unwrap(), b"frame");

    // Another machine has neither the folder nor the file, only the profile.
    drop(chosen_on);
    assert_eq!(
      camera_source(profile.path(), &path),
      carried.to_string_lossy().to_string()
    );
    assert_eq!(
      camera_source(profile.path(), r"C:\Users\me\Pictures\frame.png"),
      carried.to_string_lossy().to_string(),
      "a path written on Windows names the same copy"
    );
    assert_eq!(
      camera_source(profile.path(), "/nope/other.png"),
      "/nope/other.png"
    );
  }

  #[test]
  fn a_screen_claim_is_only_reported_when_it_is_bigger_than_the_display() {
    let device = |w: u32, h: u32| format!(r#"{{"screenWidth":{w},"screenHeight":{h}}}"#);
    assert_eq!(
      screen_claim_over_host(Some(&device(3840, 2160)), Some((2560, 1440))),
      Some((3840, 2160, 2560, 1440))
    );
    // Taller but not wider still cannot be shown.
    assert_eq!(
      screen_claim_over_host(Some(&device(1920, 2160)), Some((2560, 1440))),
      Some((1920, 2160, 2560, 1440))
    );
    assert_eq!(
      screen_claim_over_host(Some(&device(1920, 1080)), Some((2560, 1440))),
      None
    );
    assert_eq!(
      screen_claim_over_host(Some(&device(2560, 1440)), Some((2560, 1440))),
      None,
      "an exact fit is not a mismatch"
    );
    // Nothing to compare: no device, no host, a device with no screen, or a
    // display that reports nothing.
    assert_eq!(screen_claim_over_host(None, Some((2560, 1440))), None);
    assert_eq!(
      screen_claim_over_host(Some(&device(3840, 2160)), None),
      None
    );
    assert_eq!(
      screen_claim_over_host(Some(r#"{"platform":"MacIntel"}"#), Some((2560, 1440))),
      None
    );
    assert_eq!(
      screen_claim_over_host(Some(&device(3840, 2160)), Some((0, 0))),
      None
    );
  }

  #[test]
  fn the_session_switches_follow_the_verdict() {
    assert!(session_switches(false, None).is_empty());
    assert_eq!(
      session_switches(true, None),
      vec!["--restore-last-session".to_string()]
    );
    let file = Path::new("/tmp/p/wayfern-identity.json");
    assert_eq!(
      session_switches(true, Some(file)),
      vec![
        "--wayfern-identity-file=/tmp/p/wayfern-identity.json".to_string(),
        "--restore-last-session".to_string()
      ]
    );
  }

  fn launch_result(
    launch: &str,
    reason: Option<&str>,
  ) -> crate::wayfern_identity_storage::LaunchResult {
    crate::wayfern_identity_storage::LaunchResult {
      launch: Some(launch.to_string()),
      reason: reason.map(str::to_string),
      operating_system: Some("windows".to_string()),
      ..Default::default()
    }
  }

  #[test]
  fn the_identity_verdict_trusts_the_launch_result_first() {
    let document = json!({
      "identityId": "3fa85f64-5717-4562-b3fc-2c963f66afa6",
      "operatingSystem": "macos",
      "timezone": "Europe/Berlin",
      "language": "de-DE"
    });
    let observed = json!({"identityId": "3fa85f64-5717-4562-b3fc-2c963f66afa6", "identity": {}});
    let refused = launch_result("refused", Some("notCommitted"));
    let error =
      WayfernManager::launch_identity_verdict(&document, Some(&observed), None, Some(&refused))
        .unwrap_err();
    assert_eq!(
      code_of(&error),
      "WAYFERN_BROWSER_BUSY",
      "a refusal in the result wins even over a matching id"
    );
    assert!(
      WayfernManager::launch_identity_verdict(&document, Some(&observed), None, None).is_ok()
    );

    // Without an identityId in the answer, the result settles it.
    let anonymous = json!({"identity": {"timezone": "Europe/Berlin", "language": "de-DE", "platform": "MacIntel"}});
    let applied = launch_result("applied", None);
    assert!(WayfernManager::launch_identity_verdict(
      &document,
      Some(&anonymous),
      None,
      Some(&applied)
    )
    .is_ok());

    // No result at all: the running device is compared with the document.
    assert!(
      WayfernManager::launch_identity_verdict(&document, Some(&anonymous), None, None).is_ok()
    );
    let host = json!({"identity": {"timezone": "America/New_York", "language": "en-US", "platform": "MacIntel"}});
    let error =
      WayfernManager::launch_identity_verdict(&document, Some(&host), None, None).unwrap_err();
    assert!(error.contains("America/New_York"), "{error}");
    assert!(error.contains("Europe/Berlin"), "{error}");
    assert_eq!(
      WayfernManager::launch_identity_verdict(&document, None, Some("boom"), None),
      Err("Wayfern.getIdentity failed: boom".to_string())
    );
  }

  #[test]
  fn a_generation_allowance_answer_reads_as_the_dialog_shows_it() {
    assert_eq!(
      allowance_from_answer(&json!({"remaining": 3, "retryAfterSeconds": 0})),
      Some(ProfileCreationAllowance {
        remaining: 3,
        retry_after_secs: None
      })
    );
    assert_eq!(
      allowance_from_answer(&json!({"remaining": 0, "retryAfterSeconds": 1200})),
      Some(ProfileCreationAllowance {
        remaining: 0,
        retry_after_secs: Some(1200)
      })
    );
    assert_eq!(
      allowance_from_answer(&json!({"remaining": -1, "retryAfterSeconds": 0})),
      Some(ProfileCreationAllowance {
        remaining: -1,
        retry_after_secs: None
      })
    );
    assert_eq!(allowance_from_answer(&json!({})), None);
    let refusal = generation_limit_error(Some(1200));
    assert_eq!(code_of(&refusal), "PROFILE_GENERATION_LIMIT_REACHED");
    assert!(refusal.contains("\"1200\""), "{refusal}");
    // None left and no wait is no limit, so no wait is promised.
    assert_eq!(
      code_of(&generation_limit_error(Some(0))),
      "WAYFERN_GENERATION_UNAVAILABLE"
    );
  }

  #[test]
  fn a_pause_states_its_wait_only_when_the_browser_does() {
    let paused = |retry_after_secs| {
      generation_pause_error(Some(ProfileCreationAllowance {
        remaining: 0,
        retry_after_secs,
      }))
    };
    assert_eq!(
      serde_json::from_str::<serde_json::Value>(&paused(Some(82_800))).unwrap(),
      json!({
        "code": "WAYFERN_GENERATION_LIMIT_REACHED",
        "params": { "retryAfterSeconds": "82800" }
      })
    );
    let unknown = crate::backend_error("WAYFERN_GENERATION_LIMIT_REACHED");
    assert_eq!(generation_pause_error(None), unknown);
    assert_eq!(paused(None), unknown);
    assert_eq!(paused(Some(0)), unknown);
    // The code the page compares with is the one a refusal maps to.
    assert_eq!(
      known_wayfern_failure("generation limit reached", None),
      Some(unknown)
    );
  }

  #[test]
  fn a_failed_install_names_the_reason_that_has_its_own_fix() {
    let terms = crate::backend_error("WAYFERN_TERMS_REQUIRED");
    assert_eq!(update_failure(&terms), terms);
    let proxy = crate::backend_error_with_detail("SYSTEM_PROXY_UNREACHABLE", "127.0.0.1:1");
    assert_eq!(update_failure(&proxy), proxy);
    for reason in [
      "the running download did not install it".to_string(),
      crate::backend_error("WAYFERN_VERSION_NOT_AVAILABLE"),
    ] {
      assert_eq!(code_of(&update_failure(&reason)), "BROWSER_UPDATE_REQUIRED");
    }
  }

  #[test]
  fn a_launch_refusal_maps_its_reason_code() {
    for (reason, expected) in [
      (Some("planRequired"), "WAYFERN_CROSS_OS_REQUIRES_PLAN"),
      (Some("planUnavailable"), "WAYFERN_PLAN_CHECK_UNAVAILABLE"),
      (Some("busy"), "WAYFERN_BROWSER_BUSY"),
      (Some("notDerived"), "WAYFERN_BROWSER_BUSY"),
      (Some("notCommitted"), "WAYFERN_BROWSER_BUSY"),
      (Some("invalidDocument"), "WAYFERN_IDENTITY_REFUSED"),
      (None, "WAYFERN_IDENTITY_REFUSED"),
    ] {
      let coded = launch_refusal_error(&launch_result("refused", reason));
      assert_eq!(code_of(&coded), expected, "{reason:?}");
    }
    let cross_os = launch_refusal_error(&launch_result("refused", Some("planRequired")));
    assert!(cross_os.contains("windows"), "{cross_os}");
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn a_termination_request_ends_a_process_and_the_wait_notices() {
    let mut child = std::process::Command::new("sleep")
      .arg("30")
      .spawn()
      .expect("sleep spawns");
    let pid = child.id();
    assert!(!wait_for_exit(pid, Duration::from_millis(200)).await);
    terminate_process(pid);
    let _ = child.wait();
    assert!(wait_for_exit(pid, Duration::from_secs(5)).await);
  }

  fn cdp_test_process() -> tokio::process::Child {
    #[cfg(unix)]
    let mut command = {
      let mut command = TokioCommand::new("sleep");
      command.arg("60");
      command
    };
    #[cfg(windows)]
    let mut command = {
      let mut command = TokioCommand::new("ping");
      command.args(["-n", "60", "127.0.0.1"]);
      command
    };
    command
      .kill_on_drop(true)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
      .unwrap()
  }

  async fn cdp_startup_server(
    replies: Vec<(axum::http::StatusCode, serde_json::Value)>,
  ) -> (
    u16,
    Arc<std::sync::atomic::AtomicUsize>,
    tokio::task::JoinHandle<()>,
  ) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let requests = Arc::new(AtomicUsize::new(0));
    let seen = requests.clone();
    let app = axum::Router::new()
      .route("/json/version", axum::routing::get(|| async { "{}" }))
      .route(
        "/json",
        axum::routing::get(move || {
          let attempt = seen.fetch_add(1, Ordering::SeqCst);
          let (status, body) = replies[attempt.min(replies.len() - 1)].clone();
          async move { (status, axum::Json(body)) }
        }),
      );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
      axum::serve(listener, app).await.unwrap();
    });
    (port, requests, server)
  }

  #[tokio::test]
  async fn cdp_readiness_waits_for_a_page_socket_after_the_port_opens() {
    use axum::http::StatusCode;
    use std::sync::atomic::Ordering;

    let ready = json!([
      { "type": "page" },
      { "type": "page", "webSocketDebuggerUrl": "" },
      { "type": "service_worker", "webSocketDebuggerUrl": "ws://worker" },
      { "type": "page", "webSocketDebuggerUrl": "ws://ready-page" }
    ]);
    let (port, requests, server) = cdp_startup_server(vec![
      (StatusCode::OK, json!([])),
      (StatusCode::SERVICE_UNAVAILABLE, ready.clone()),
      (StatusCode::OK, json!([{ "type": "page" }])),
      (StatusCode::OK, ready),
    ])
    .await;
    let mut child = cdp_test_process();
    let targets = tokio::time::timeout(
      Duration::from_secs(5),
      WayfernManager::new().wait_for_cdp_ready_while_running(
        port,
        &mut child,
        &BrowserOutput::none(),
        None,
        &uuid::Uuid::nil(),
      ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(requests.load(Ordering::SeqCst), 4);
    assert_eq!(targets.len(), 1);
    assert_eq!(
      targets[0].websocket_debugger_url.as_deref(),
      Some("ws://ready-page")
    );
    child.kill().await.unwrap();
    server.abort();
  }

  #[tokio::test]
  async fn a_browser_that_never_opens_cdp_is_reported_in_time() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let mut child = cdp_test_process();
    let pid = child.id().unwrap();
    let error = tokio::time::timeout(
      Duration::from_secs(10),
      WayfernManager::new().wait_for_cdp_ready_within(
        port,
        &mut child,
        &BrowserOutput::none(),
        None,
        &uuid::Uuid::nil(),
        Duration::from_secs(1),
      ),
    )
    .await
    .expect("the wait ends at its limit")
    .unwrap_err();
    assert_eq!(code_of(&error.to_string()), "WAYFERN_NOT_RESPONDING");
    force_kill_process(pid);
  }

  #[tokio::test]
  async fn cdp_page_wait_stops_when_the_browser_exits() {
    use std::sync::atomic::Ordering;

    let (port, requests, server) =
      cdp_startup_server(vec![(axum::http::StatusCode::OK, json!([]))]).await;
    let mut child = cdp_test_process();
    let pid = child.id().unwrap();
    let stop = tokio::spawn(async move {
      while requests.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
      }
      force_kill_process(pid);
    });
    let dir = tempfile::tempdir().unwrap();
    let result_file = dir.path().join(LAUNCH_RESULT_FILE);
    let profile_id = uuid::Uuid::new_v4();
    std::fs::write(
      &result_file,
      json!({
        "version": 1,
        "profileSalt": profile_id.to_string(),
        "status": "refused",
        "launch": "exited",
        "reason": "instanceLimit",
      })
      .to_string(),
    )
    .unwrap();
    let error = tokio::time::timeout(
      Duration::from_secs(5),
      WayfernManager::new().wait_for_cdp_ready_while_running(
        port,
        &mut child,
        &BrowserOutput::none(),
        Some(&result_file),
        &profile_id,
      ),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(
      code_of(&error.to_string()),
      "WAYFERN_INSTANCE_LIMIT_REACHED"
    );
    stop.await.unwrap();
    server.abort();
  }

  #[test]
  fn only_a_supported_build_is_started() {
    assert!(!is_supported_version("156.0.8078.80"));
    assert!(!is_supported_version("157.0.8100.12-4"));
    assert!(is_supported_version("158"));
    assert!(is_supported_version("158.0.8127.37"));
    assert!(is_supported_version("158.0.8127.37-9"));
    assert!(is_supported_version("159.0.1.0"));
    assert!(!is_supported_version(""));
    assert!(!is_supported_version("not a version"));
  }

  #[test]
  fn the_agent_needs_a_newer_build_than_a_profile_does() {
    for old in [
      "158.0.8127.37",
      "159.0.8154.59-24",
      AGENT_NEEDS_NEWER_THAN,
      "",
    ] {
      assert!(!runs_agent(old), "{old}");
    }
    for new in ["159.0.8154.65", "159.0.8154.70-2", "160"] {
      assert!(runs_agent(new), "{new}");
    }
    assert!(is_supported_version(AGENT_NEEDS_NEWER_THAN));
  }

  #[test]
  fn an_older_build_runs_as_the_newest_supported_install() {
    let choice = |requested: &str, newest: Option<&str>| {
      installed_choice(requested, true, newest.map(str::to_string))
    };
    assert_eq!(
      choice("158.0.8127.37", None).as_deref(),
      Some("158.0.8127.37")
    );
    assert_eq!(
      choice("158.0.8127.37", Some("159.0.1.0")).as_deref(),
      Some("158.0.8127.37")
    );
    assert_eq!(
      choice("156.0.8078.80", Some("158.0.8127.37")).as_deref(),
      Some("158.0.8127.37")
    );
    assert_eq!(choice("", Some("158")).as_deref(), Some("158"));
    // No supported build is installed: the caller downloads one.
    assert_eq!(choice("156.0.8078.80", Some("156.0.8078.86")), None);
    assert_eq!(choice("156.0.8078.80", None), None);
  }

  /// A profile whose build is broken runs on the newest whole install, or
  /// downloads its build again.
  #[test]
  fn a_build_that_is_not_installed_whole_is_not_started() {
    assert_eq!(
      installed_choice("158.0.8127.39", false, Some("158.0.8127.37".to_string())).as_deref(),
      Some("158.0.8127.37")
    );
    assert_eq!(installed_choice("158.0.8127.39", false, None), None);
  }

  #[test]
  fn the_location_travels_as_its_own_parameters() {
    let stored = obj(
      r#"{"timezone": "Europe/Berlin", "language": "de-DE", "platform": "Win32", "doNotTrack": "1"}"#,
    );
    let geo = WayfernManager::geo_params(&stored);
    assert_eq!(geo.get("timezone"), Some(&json!("Europe/Berlin")));
    assert_eq!(geo.get("language"), Some(&json!("de-DE")));
    assert!(geo.get("platform").is_none());
    assert!(geo.get("doNotTrack").is_none());
  }

  #[test]
  fn the_claimed_os_comes_from_the_config_then_the_stored_platform() {
    let stored = obj(r#"{"platform": "MacIntel"}"#);

    // An explicit claim wins.
    let config = WayfernConfig {
      os: Some("android".to_string()),
      ..Default::default()
    };
    assert_eq!(
      WayfernManager::claimed_operating_system(&config, Some(&stored)),
      Some("android")
    );

    // Profiles created before `os` existed fall back to the stored device.
    let config = WayfernConfig::default();
    assert_eq!(
      WayfernManager::claimed_operating_system(&config, Some(&stored)),
      Some("macos")
    );

    // Nothing to read, and an unrecognised claim, both stay unknown so the
    // launch is never refused on a guess.
    assert_eq!(
      WayfernManager::claimed_operating_system(&WayfernConfig::default(), None),
      None
    );
    let config = WayfernConfig {
      os: Some("freebsd".to_string()),
      ..Default::default()
    };
    assert_eq!(
      WayfernManager::claimed_operating_system(&config, None),
      None
    );
  }

  #[test]
  fn platform_strings_map_to_their_os() {
    // armv8l and aarch64 read as android, not linux.
    assert_eq!(WayfernManager::os_from_platform("Win32"), Some("windows"));
    assert_eq!(WayfernManager::os_from_platform("MacIntel"), Some("macos"));
    assert_eq!(WayfernManager::os_from_platform("iPhone"), Some("ios"));
    assert_eq!(
      WayfernManager::os_from_platform("Linux armv8l"),
      Some("android")
    );
    assert_eq!(
      WayfernManager::os_from_platform("Linux aarch64"),
      Some("android")
    );
    assert_eq!(
      WayfernManager::os_from_platform("Linux x86_64"),
      Some("linux")
    );
    assert_eq!(WayfernManager::os_from_platform("Nintendo"), None);
  }

  #[test]
  fn a_device_refusal_names_the_primary_device() {
    let refused = crate::backend_error_with_detail("WAYFERN_CROSS_OS_REQUIRES_PLAN", "macos");
    let explained = primary_device_refusal(&refused, true).unwrap();
    assert!(explained.contains("WAYFERN_CROSS_OS_PRIMARY_DEVICE"));
    assert!(explained.contains("macos"));

    // Without a device refusal the plan message stands, and other codes pass.
    assert_eq!(primary_device_refusal(&refused, false), None);
    let busy = crate::backend_error("WAYFERN_BROWSER_BUSY");
    assert_eq!(primary_device_refusal(&busy, true), None);
    assert_eq!(primary_device_refusal("not json", true), None);
  }

  #[test]
  fn a_refused_apply_is_translated_to_a_code_the_frontend_knows() {
    let cross_os = WayfernManager::apply_failure_error(
      "CDP error: Cross-OS fingerprinting requires",
      Some("macos"),
    );
    assert!(cross_os.contains("WAYFERN_CROSS_OS_REQUIRES_PLAN"));
    assert!(cross_os.contains("macos"));

    let quota = WayfernManager::apply_failure_error("CDP error: generation limit reached", None);
    assert!(quota.contains("WAYFERN_GENERATION_LIMIT_REACHED"));

    // Anything else keeps the raw text for support, under the generic code.
    let other = WayfernManager::apply_failure_error("CDP error: No response received", None);
    assert!(other.contains("WAYFERN_FINGERPRINT_APPLY_FAILED"));
    assert!(other.contains("No response received"));
  }

  fn cdp(code: i64, message: &str) -> String {
    format!("CDP error: {}", json!({ "code": code, "message": message }))
  }

  fn code_of(coded: &str) -> String {
    serde_json::from_str::<serde_json::Value>(coded).unwrap()["code"]
      .as_str()
      .unwrap()
      .to_string()
  }

  #[test]
  fn every_browser_refusal_reaches_the_frontend_as_its_own_code() {
    for (message, expected) in [
      (
        "Custom fingerprints require",
        "WAYFERN_CUSTOM_FINGERPRINT_REQUIRES_PLAN",
      ),
      ("temporarily unavailable", "WAYFERN_PLAN_CHECK_UNAVAILABLE"),
      (
        "Cross-OS fingerprinting requires",
        "WAYFERN_CROSS_OS_REQUIRES_PLAN",
      ),
      (
        "Cross-OS fingerprinting authorization failed",
        "WAYFERN_CROSS_OS_REQUIRES_PLAN",
      ),
      (
        "generation limit reached",
        "WAYFERN_GENERATION_LIMIT_REACHED",
      ),
      ("Too many profiles", "WAYFERN_GENERATION_LIMIT_REACHED"),
      (
        "Fingerprint generation state is unavailable",
        "WAYFERN_GENERATION_UNAVAILABLE",
      ),
      ("identity change is in progress", "WAYFERN_BROWSER_BUSY"),
      (
        "Target closed during fingerprint identity change",
        "WAYFERN_BROWSER_BUSY",
      ),
      (
        "An unknown refusal",
        "WAYFERN_FINGERPRINT_GENERATION_FAILED",
      ),
    ] {
      let coded = wayfern_failure(
        &cdp(-32000, message),
        "WAYFERN_FINGERPRINT_GENERATION_FAILED",
        Some("macos"),
      );
      assert_eq!(code_of(&coded), expected, "{message}");
    }

    let generic = wayfern_failure(
      &format!(
        "Failed to create identity: {}",
        cdp(-32000, "Some new refusal.")
      ),
      "WAYFERN_FINGERPRINT_GENERATION_FAILED",
      None,
    );
    assert_eq!(code_of(&generic), "WAYFERN_FINGERPRINT_GENERATION_FAILED");
    assert!(generic.contains("Some new refusal."));
    assert!(!generic.contains("-32000"));

    let already_coded = crate::backend_error("WAYFERN_INSTANCE_LIMIT_REACHED");
    assert_eq!(
      wayfern_failure(&already_coded, "WAYFERN_FINGERPRINT_APPLY_FAILED", None),
      already_coded
    );
  }

  #[test]
  fn launch_identity_refusals_keep_their_meaning() {
    for (reason, expected) in [
      (
        "a cross-OS claim requires",
        "WAYFERN_CROSS_OS_REQUIRES_PLAN",
      ),
      (
        "another identity change already owns this profile",
        "WAYFERN_BROWSER_BUSY",
      ),
      ("the identity could not be derived", "WAYFERN_BROWSER_BUSY"),
      (
        "the derived identity was not committed",
        "WAYFERN_BROWSER_BUSY",
      ),
      ("an unknown launch refusal", "WAYFERN_IDENTITY_REFUSED"),
    ] {
      let coded = wayfern_failure(reason, "WAYFERN_IDENTITY_REFUSED", Some("windows"));
      assert_eq!(code_of(&coded), expected, "{reason}");
    }
  }

  #[test]
  fn a_dropped_override_batch_is_visible_to_the_launcher() {
    let dropped = |reason: Option<&str>| crate::wayfern_identity_storage::LaunchResult {
      overrides: Some("dropped".to_string()),
      overrides_reason: reason.map(str::to_string),
      ..launch_result("applied", None)
    };
    assert!(!overrides_dropped_for_plan_check(&launch_result(
      "applied", None
    )));
    assert!(overrides_dropped_for_plan_check(&dropped(Some(
      "planUnavailable"
    ))));
    assert!(overrides_dropped_for_plan_check(&dropped(Some(
      "planUnknown"
    ))));
    assert!(!overrides_dropped_for_plan_check(&dropped(Some(
      "notIncluded"
    ))));
    assert!(!overrides_dropped_for_plan_check(&dropped(Some(
      "notApplied"
    ))));
  }

  #[test]
  fn a_browser_that_exits_before_it_is_ready_says_why() {
    let status = exit_status(1);
    let limit = early_exit_error(
      Some(&launch_result("exited", Some("instanceLimit"))),
      &status,
    );
    assert_eq!(code_of(&limit), "WAYFERN_INSTANCE_LIMIT_REACHED");

    let terms = early_exit_error(
      Some(&launch_result("exited", Some("termsRequired"))),
      &status,
    );
    assert_eq!(code_of(&terms), "WAYFERN_TERMS_REQUIRED");

    let plan = early_exit_error(
      Some(&launch_result("exited", Some("planRequired"))),
      &status,
    );
    assert_eq!(code_of(&plan), "WAYFERN_CROSS_OS_REQUIRES_PLAN");
    assert!(plan.contains("windows"), "{plan}");

    let incomplete = launch_result("exited", Some("installIncomplete"));
    assert_eq!(
      code_of(&early_exit_error(Some(&incomplete), &status)),
      "WAYFERN_REINSTALLING"
    );
    assert!(install_incomplete(Some(&incomplete)));
    assert!(!install_incomplete(Some(&launch_result(
      "applied",
      Some("installIncomplete")
    ))));
    assert!(!install_incomplete(None));

    // A reason only counts when the browser says it exited.
    let running = early_exit_error(
      Some(&launch_result("applied", Some("instanceLimit"))),
      &status,
    );
    assert_eq!(code_of(&running), "WAYFERN_BROWSER_EXITED");
    let unknown = early_exit_error(None, &status);
    assert_eq!(code_of(&unknown), "WAYFERN_BROWSER_EXITED");
  }

  #[cfg(unix)]
  fn exit_status(code: i32) -> std::process::ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    std::process::ExitStatus::from_raw(code << 8)
  }

  #[cfg(windows)]
  fn exit_status(code: u32) -> std::process::ExitStatus {
    use std::os::windows::process::ExitStatusExt;
    std::process::ExitStatus::from_raw(code)
  }

  #[test]
  fn protocol_messages_are_read_from_the_error_object() {
    assert_eq!(cdp_error_message(&cdp(-32000, "the words")), "the words");
    assert_eq!(cdp_error_message("  plain text "), "plain text");
  }

  #[test]
  fn the_launch_payload_never_invents_a_location() {
    // The regression, and the whole reason the gate is allowed to say "nothing
    // was compared": the launcher used to insert `America/New_York` and offset
    // 300 into any fingerprint that declared no timezone. The browser then
    // presented a US clock behind whatever exit the profile routed through,
    // while the app told the user the timezone had never been compared, the
    // exact mismatch `fingerprint_consistency` exists to surface, manufactured
    // by the launcher and then hidden by it.
    for stored in [
      r#"{"platform": "Win32"}"#,
      // The legacy wrapper takes the same path.
      r#"{"fingerprint": {"platform": "Win32"}}"#,
    ] {
      let payload =
        WayfernManager::launch_fingerprint_payload(stored).expect("a stored fingerprint parses");
      let obj = payload.as_object().expect("stays an object");
      for invented in ["timezone", "timezoneOffset", "latitude", "longitude"] {
        assert!(
          !obj.contains_key(invented),
          "the launch payload invented {invented} for {stored}: {obj:?}"
        );
      }
      assert_eq!(obj.get("platform"), Some(&json!("Win32")));
    }
  }

  #[test]
  fn the_launch_payload_unwraps_the_legacy_shape_and_keeps_a_declared_location() {
    let payload = WayfernManager::launch_fingerprint_payload(
      r#"{"fingerprint": {"timezone": "Europe/Berlin", "timezoneOffset": -60,
                          "languages": "de-DE, de"}}"#,
    )
    .expect("the legacy wrapper parses");

    assert_eq!(payload["timezone"], json!("Europe/Berlin"));
    assert_eq!(payload["timezoneOffset"], json!(-60));
    // A comma-separated list still becomes the array the browser expects.
    assert_eq!(payload["languages"], json!(["de-DE", "de"]));
    // The wrapper itself must never reach the browser.
    assert!(payload.get("fingerprint").is_none());
  }

  #[test]
  fn the_launch_payload_refuses_unparsable_json() {
    assert!(WayfernManager::launch_fingerprint_payload("not json").is_err());
  }

  #[test]
  fn window_size_prefers_outer_window_dimensions() {
    // Sample fingerprint fields.
    let fp = r#"{"windowOuterWidth": 1268, "windowOuterHeight": 764,
                 "windowInnerWidth": 1253, "windowInnerHeight": 630,
                 "screenAvailWidth": 1280, "screenAvailHeight": 775,
                 "screenWidth": 1280, "screenHeight": 800}"#;
    assert_eq!(
      WayfernManager::window_size_from_fingerprint(fp),
      Some((1268, 764))
    );
  }

  #[test]
  fn window_size_falls_back_to_avail_then_full_screen() {
    let avail = r#"{"screenAvailWidth": 1280, "screenAvailHeight": 775,
                    "screenWidth": 1280, "screenHeight": 800}"#;
    assert_eq!(
      WayfernManager::window_size_from_fingerprint(avail),
      Some((1280, 775))
    );

    let full = r#"{"screenWidth": 2560, "screenHeight": 1440}"#;
    assert_eq!(
      WayfernManager::window_size_from_fingerprint(full),
      Some((2560, 1440))
    );
  }

  #[test]
  fn window_size_handles_wrapper_and_stringified_numbers() {
    let wrapped = r#"{"fingerprint": {"windowOuterWidth": "1366", "windowOuterHeight": "768"}}"#;
    assert_eq!(
      WayfernManager::window_size_from_fingerprint(wrapped),
      Some((1366, 768))
    );
  }

  #[test]
  fn window_size_none_when_missing_or_invalid() {
    // No dimensions at all.
    assert_eq!(
      WayfernManager::window_size_from_fingerprint(r#"{"userAgent": "x"}"#),
      None
    );
    // A width with no matching height is not a usable pair.
    assert_eq!(
      WayfernManager::window_size_from_fingerprint(r#"{"windowOuterWidth": 1268}"#),
      None
    );
    // Zero is rejected as a degenerate size.
    assert_eq!(
      WayfernManager::window_size_from_fingerprint(
        r#"{"windowOuterWidth": 0, "windowOuterHeight": 0}"#
      ),
      None
    );
    // Not valid JSON.
    assert_eq!(
      WayfernManager::window_size_from_fingerprint("not json"),
      None
    );
  }

  const WORK_AREA: Option<(u32, u32)> = Some((1536, 816));

  #[test]
  fn a_window_that_fits_is_left_exactly_as_asked() {
    assert_eq!(fit_window_to_work_area((1268, 764), WORK_AREA), (1268, 764));
    assert_eq!(fit_window_to_work_area((1536, 816), WORK_AREA), (1536, 816));
  }

  #[test]
  fn an_oversized_window_is_brought_back_inside_the_usable_area() {
    for requested in [(1920, 1050), (1658, 1222), (2560, 1392)] {
      assert!(
        requested.0 > 1536 || requested.1 > 816,
        "{requested:?} already fits, so this case proves nothing"
      );
      let fitted = fit_window_to_work_area(requested, WORK_AREA);
      assert!(
        fitted.0 <= 1536 && fitted.1 <= 816,
        "{requested:?} still overflows the usable area as {fitted:?}"
      );
    }
  }

  #[test]
  fn only_the_axis_that_overflows_moves() {
    assert_eq!(fit_window_to_work_area((1920, 700), WORK_AREA), (1536, 700));
    assert_eq!(
      fit_window_to_work_area((1200, 1222), WORK_AREA),
      (1200, 816)
    );
  }

  #[test]
  fn an_unknown_or_degenerate_usable_area_changes_nothing() {
    assert_eq!(fit_window_to_work_area((1920, 1050), None), (1920, 1050));
    assert_eq!(
      fit_window_to_work_area((1920, 1050), Some((0, 0))),
      (1920, 1050)
    );
    assert_eq!(
      fit_window_to_work_area((1920, 1050), Some((1536, 0))),
      (1920, 1050)
    );
  }

  #[test]
  fn fitting_never_grows_a_window() {
    assert_eq!(
      fit_window_to_work_area((800, 600), Some((3840, 2160))),
      (800, 600)
    );
  }

  #[tokio::test]
  #[serial_test::serial]
  async fn an_ephemeral_profile_finds_the_browser_running_from_its_ram_dir() {
    let root = tempfile::tempdir().unwrap();
    std::env::set_var("DONUTBROWSER_EPHEMERAL_ROOT", root.path());
    let profile = BrowserProfile {
      id: uuid::Uuid::new_v4(),
      browser: "wayfern".to_string(),
      ephemeral: true,
      ..Default::default()
    };
    let id = profile.id.to_string();
    let ram_dir = crate::ephemeral_dirs::create_ephemeral_dir(&id).unwrap();

    let manager = WayfernManager::new();
    manager.inner.lock().await.instances.insert(
      "launch".to_string(),
      WayfernInstance {
        process_id: Some(1),
        profile_path: Some(ram_dir.to_string_lossy().into_owned()),
        url: None,
        cdp_port: Some(9333),
      },
    );

    assert_eq!(manager.cdp_port_for_profile(&profile).await, Some(9333));

    crate::ephemeral_dirs::remove_ephemeral_dir(&id);
    std::env::remove_var("DONUTBROWSER_EPHEMERAL_ROOT");
  }
}
