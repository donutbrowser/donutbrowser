// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
use std::env;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{Emitter, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
#[cfg(not(feature = "e2e"))]
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_log::{Target, TargetKind};

// Store pending URLs that need to be handled when the window is ready
static PENDING_URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

// Set to true once the user has confirmed they want to quit, so the close
// interceptor lets the next CloseRequested through instead of looping back
// to the confirmation dialog.
static QUIT_CONFIRMED: AtomicBool = AtomicBool::new(false);

pub(crate) fn backend_error(code: &str) -> String {
  serde_json::json!({ "code": code }).to_string()
}

pub(crate) fn backend_error_with_detail(code: &str, detail: impl std::fmt::Display) -> String {
  serde_json::json!({ "code": code, "params": { "detail": detail.to_string() } }).to_string()
}

/// A share link Donut cannot use, carrying which part is unsupported so the UI
/// can say so instead of implying a typo. The code keeps its VLESS name because
/// REST clients already match on it.
pub(crate) fn vless_config_error(error: &crate::xray::XrayError) -> String {
  serde_json::json!({
    "code": "VLESS_CONFIG_INVALID",
    "params": { "reason": error.reason_code(), "detail": error.to_string() }
  })
  .to_string()
}

/// `donutbrowser_lib::sync::scheduler` -> `sync::scheduler`, `lib.rs` itself
/// -> `app`, and `webview::<script url:line:col>` -> `webview`. The crate name
/// and the logging call's own location are on every line and say nothing.
fn short_log_target(target: &str) -> &str {
  if target.starts_with(tauri_plugin_log::WEBVIEW_TARGET) {
    return tauri_plugin_log::WEBVIEW_TARGET;
  }
  match target.strip_prefix("donutbrowser_lib") {
    Some("") => "app",
    Some(rest) => rest.strip_prefix("::").unwrap_or(target),
    None => target,
  }
}

static PROXY_CLEANUP: log_streak::Streak =
  log_streak::Streak::new(module_path!(), "Dead-browser proxy cleanup");
static STATUS_CHECK: log_streak::Streak =
  log_streak::Streak::new(module_path!(), "Browser status check");

/// Opens once startup has cleared the PIDs of browsers that exited while the
/// app was closed and logged what an earlier run left behind. Startup tasks
/// that act on a stored PID wait for it.
static STARTUP_SCAN_DONE: tokio::sync::SetOnce<()> = tokio::sync::SetOnce::const_new();

/// The profiles whose stored browser PID no longer runs.
fn with_stale_pid(
  profiles: Vec<profile::BrowserProfile>,
  is_running: impl Fn(u32) -> bool,
) -> Vec<profile::BrowserProfile> {
  profiles
    .into_iter()
    .filter(|profile| profile.process_id.is_some_and(|pid| !is_running(pid)))
    .collect()
}

/// Clear the PIDs of browsers that exited while the app was closed. A page
/// that loaded the list first learns of each one through the usual events.
fn clear_stale_browser_pids() {
  let profile_manager = profile::ProfileManager::instance();
  let Ok(profiles) = profile_manager.list_profiles() else {
    return;
  };
  for stale in with_stale_pid(profiles, proxy_storage::is_process_running) {
    let mut profile = stale.clone();
    profile.process_id = None;
    // This runs beside the UI: a launch that stored a new PID meanwhile wins.
    match profile_manager.save_profile_unchanged(&stale, &profile) {
      Ok(true) => {}
      Ok(false) => continue,
      Err(e) => {
        log::warn!("Profile pid save failed profile={} err=\"{e}\"", profile.id);
        continue;
      }
    }
    log::info!(
      "Cleared stale browser pid profile={} pid={}",
      profile.id,
      stale.process_id.unwrap_or_default()
    );
    crate::profile::activity::stopped(&profile.id.to_string());
    let _ = events::emit("profile-updated", &profile);
    let _ = events::emit(
      "profile-running-changed",
      serde_json::json!({ "id": profile.id.to_string(), "is_running": false }),
    );
  }
}

/// Erase the in-memory directory of each ephemeral profile whose browser is
/// gone (`ephemeral_dirs::stale_dirs`). One such directory keeps the macOS RAM
/// disk mounted after Donut quits, and its disk image helper makes macOS list
/// Donut as running in the background; on Windows it keeps the RAM volume's
/// host running.
async fn discard_stale_ephemeral_dirs() {
  fn browser_running(profile: &profile::BrowserProfile) -> bool {
    profile
      .process_id
      .is_some_and(proxy_storage::is_process_running)
  }
  fn current(id: &str) -> Option<profile::BrowserProfile> {
    profile::ProfileManager::instance()
      .list_profiles()
      .ok()?
      .into_iter()
      .find(|profile| profile.id.to_string() == id)
  }

  let stale = tauri::async_runtime::spawn_blocking(|| {
    let profiles = profile::ProfileManager::instance()
      .list_profiles()
      .unwrap_or_default();
    ephemeral_dirs::stale_dirs(&profiles, browser_running)
  })
  .await
  .unwrap_or_default();

  for id in stale {
    // A launch of the profile owns its directory.
    let Some(_launch) = browser_runner::try_lock_profile_launch(&id).await else {
      continue;
    };
    let _ = tauri::async_runtime::spawn_blocking(move || {
      if current(&id).is_some_and(|profile| !browser_running(&profile))
        && ephemeral_dirs::remove_ephemeral_dir(&id)
      {
        traffic_stats::delete_traffic_stats(&id);
      }
    })
    .await;
  }
}

fn e2e_automation_enabled() -> bool {
  #[cfg(feature = "e2e")]
  {
    std::env::var("TAURI_AUTOMATION")
      .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
  }
  #[cfg(not(feature = "e2e"))]
  {
    false
  }
}

#[cfg(feature = "e2e")]
fn e2e_automation_profile_dir() -> Option<std::path::PathBuf> {
  e2e_automation_enabled()
    .then(|| std::env::var_os("TAURI_AUTOMATION_PROFILE_DIR").map(std::path::PathBuf::from))
    .flatten()
}

mod access;
mod api_client;
mod api_server;
mod app_auto_updater;
pub mod app_dirs;
mod app_icon;
mod auto_updater;
mod automation_rate_limiter;
mod bookmark_import;
mod browser;
mod browser_output;
mod browser_runner;
mod browser_tabs;
mod browser_version_manager;
pub mod bypass_rules;
mod cdp_target;
mod checksum;
mod connect_udp;
mod default_browser;
mod diagnostics;
mod dialer;
pub mod dns_blocklist;
mod downloaded_browsers_registry;
mod downloader;
mod entity_trash;
mod ephemeral_dirs;
mod extension_fetch;
mod extension_manager;
mod extension_updates;
mod extraction;
mod feedback;
mod file_stamp;
mod fingerprint_consistency;
mod fs_secure;
mod geoip_downloader;
mod geolocation;
mod group_bookmarks;
mod group_manager;
mod group_suggestions;
mod human_hold;
mod human_typing;
mod indexed_db;
mod ip_utils;
mod launch_gate;
mod launch_gate_prefs;
mod legacy_autostart;
mod live_view;
mod log_redaction;
pub mod log_streak;
mod log_viewer;
mod main_window;
mod platform_browser;
mod portable_update;
mod process_report;
mod profile;
mod profile_dns;
mod profile_import;
mod profile_importer;
mod profile_previews;
mod profile_requests;
mod profile_statuses;
mod profile_table;
mod profile_templates;
mod profile_totp;
pub mod proxy_chain;
mod proxy_distribution;
mod proxy_manager;
mod proxy_rotation;
pub mod proxy_runner;
pub mod proxy_server;
pub mod proxy_storage;
pub mod proxy_udp;
pub mod ramfs;
mod recipes;
mod recorder;
mod remote_exit;
mod remote_handoff;
mod remote_session;
mod reveal_dir;
mod settings_manager;
mod shared_exit;
mod site_storage;
mod sound_player;
pub mod socks5_local;
pub mod sync;
mod synchronizer;
mod system_notification;
mod system_proxy;
mod template_link;
pub mod traffic_stats;
pub mod translation;
mod wayfern_cdp;
mod wayfern_identity_storage;
mod wayfern_manager;
mod wayfern_persona;
mod wayfern_terms;
mod whats_new;
mod window_decorations;
// mod theme_detector; // removed: theme detection handled in webview via CSS prefers-color-scheme
mod agent_console;
mod agent_schedules;
mod agent_tasks;
mod agent_uploads;
mod autostart;
mod cloud_api;
pub mod cloud_auth;
mod cloud_errors;
mod cloud_profiles;
mod commercial_license;
mod cookie_bot;
mod cookie_bot_exit;
mod cookie_health;
mod cookie_manager;
mod cookie_paste;
mod credits;
mod credits_api;
mod download_behavior;
pub mod events;
mod human_activity;
mod local_storage;
mod mcp_integrations;
mod mcp_jobs;
mod mcp_policy;
mod mcp_profile_ids;
mod mcp_redact;
mod mcp_redact_frames;
mod mcp_remote;
mod mcp_remote_exit;
mod mcp_secrets;
mod mcp_server;
mod mcp_tab_scope;
mod mcp_toolsets;
mod mcp_transfer;
mod mcp_views;
mod navigation_watch;
mod network_capture;
mod page_dialog;
mod tag_manager;
pub mod team_activity;
mod team_lock;
mod team_lock_stream;
mod team_members;
#[path = "../../donut-sync/src/team_rights.rs"]
mod team_rights;
pub mod team_roles;
mod team_rules;
mod telegram;
#[cfg(test)]
mod test_secrets;
mod totp;
mod tray;
mod vault;
mod version_updater;
pub mod vpn;
mod vpn_extension_detect;
pub mod vpn_worker_runner;
pub mod vpn_worker_storage;
pub mod xray;
pub mod xray_worker_runner;
pub mod xray_worker_storage;

use browser_runner::{
  check_browser_exists, kill_browser_profile, launch_browser_profile, open_url_with_profile,
};

use profile::manager::{
  bulk_update_profiles, check_browser_status, clone_profile, create_browser_profile_new,
  delete_profile, list_browser_profiles, rename_profile, update_profile_clear_on_close,
  update_profile_dns_blocklist, update_profile_dns_server, update_profile_launch_hook,
  update_profile_note, update_profile_proxy, update_profile_proxy_bypass_rules,
  update_profile_start_urls, update_profile_tags, update_profile_vpn, update_profile_window_color,
  update_wayfern_config,
};

use profile::trash::{
  empty_trash, list_trashed_profiles, purge_trashed_profile, restore_trashed_profile,
};

use profile::password::{
  change_profile_password, is_profile_locked, lock_profile, remove_profile_password,
  set_profile_password, unlock_profile, verify_profile_password,
};

use browser_version_manager::{
  fetch_browser_versions_cached_first, fetch_browser_versions_with_count,
  fetch_browser_versions_with_count_cached_first, get_supported_browsers,
  is_browser_supported_on_platform,
};

use downloaded_browsers_registry::{
  check_missing_binaries, ensure_active_browsers_downloaded, ensure_all_binaries_exist,
  get_downloaded_browser_versions,
};

use downloader::{cancel_download, download_browser};

use settings_manager::{
  complete_onboarding, dismiss_window_resize_warning, get_app_settings, get_onboarding_completed,
  get_sync_settings, get_system_info, get_system_language, get_table_preferences, get_tips_state,
  get_window_resize_warning_dismissed, mark_tip_seen, note_tip_feature_used, observe_cloud_plan,
  open_log_directory, read_log_files, release_inline_tip, save_app_settings, save_sync_settings,
  save_table_preferences, set_tips_auto_show, show_inline_tip,
};

use sync::{
  cancel_profile_sync, check_has_e2e_password, check_sync_server_connection, delete_e2e_password,
  enable_sync_for_all_entities, get_unsynced_entity_counts, is_group_in_use_by_synced_profile,
  is_proxy_in_use_by_synced_profile, is_vpn_in_use_by_synced_profile, request_profile_sync,
  rollover_encryption_for_all_entities, set_e2e_password, set_extension_group_sync_enabled,
  set_extension_sync_enabled, set_group_sync_enabled, set_profile_sync_mode,
  set_proxy_sync_enabled, set_vpn_sync_enabled, verify_e2e_password,
};

use tag_manager::get_all_tags;

use default_browser::{is_default_browser, set_as_default_browser};

use version_updater::{
  clear_all_version_cache_and_refetch, get_version_update_status, get_version_updater,
  trigger_manual_version_update,
};

use auto_updater::{
  check_for_browser_updates, complete_browser_update_with_auto_update, dismiss_update_notification,
};

use app_auto_updater::{
  check_for_app_updates, check_for_app_updates_manual, download_and_prepare_app_update,
  restart_application,
};

use profile_importer::{
  cancel_profile_import, cleanup_profile_import_scratch, detect_existing_profiles,
  import_browser_profiles, scan_folder_for_profiles, scan_profile_archive,
};

use extension_fetch::fetch_extension_from_url;

use extension_manager::{
  add_extension, add_extension_to_group, add_unpacked_extension, assign_extension_group_to_profile,
  create_extension_group, delete_extension, delete_extension_group,
  get_extension_group_for_profile, get_extension_icon, list_extension_groups, list_extensions,
  remove_extension_from_group, update_extension, update_extension_from_path,
  update_extension_group,
};

use group_bookmarks::{apply_group_bookmarks_to_profile, get_group_bookmarks, set_group_bookmarks};

use group_manager::{
  assign_profiles_to_group, create_profile_group, delete_selected_profiles,
  get_groups_with_profile_counts, get_profile_groups, update_profile_group,
};

use proxy_distribution::{distribute_proxies_to_profiles, plan_proxy_distribution};

use geoip_downloader::{check_missing_geoip_database, GeoIPDownloader};

use browser_version_manager::get_browser_release_types;

use api_server::{get_api_server_status, start_api_server, stop_api_server};

pub trait WindowExt {
  #[cfg(target_os = "macos")]
  fn disable_native_fullscreen(&self) -> Result<(), String>;
}

/// Height of the header the frontend draws across the top of the window.
#[cfg(target_os = "macos")]
const HEADER_HEIGHT: f64 = 44.0;

/// The `y` that `traffic_light_position` needs to centre the traffic lights in
/// the header.
///
/// wry and tao cut the titlebar container down to one button plus `y`, and the
/// buttons keep their distance from the container's bottom edge. That distance
/// changes between macOS releases (9pt on macOS 26), so it is measured on a
/// window with the main window's style that is never shown.
#[cfg(target_os = "macos")]
fn traffic_light_offset() -> Option<f64> {
  use objc2::MainThreadMarker;
  use objc2_app_kit::{
    NSBackingStoreType, NSWindow, NSWindowButton, NSWindowStyleMask, NSWindowTitleVisibility,
  };
  use objc2_foundation::{NSPoint, NSRect, NSSize};

  let mtm = MainThreadMarker::new()?;
  let style = NSWindowStyleMask::Titled
    | NSWindowStyleMask::Closable
    | NSWindowStyleMask::Miniaturizable
    | NSWindowStyleMask::Resizable
    | NSWindowStyleMask::FullSizeContentView;
  let window = unsafe {
    NSWindow::initWithContentRect_styleMask_backing_defer(
      mtm.alloc(),
      NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(880.0, 500.0)),
      style,
      NSBackingStoreType::Buffered,
      true,
    )
  };
  unsafe { window.setReleasedWhenClosed(false) };
  window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
  window.setTitlebarAppearsTransparent(true);

  let close = window.standardWindowButton(NSWindowButton::CloseButton)?;
  // The button's own titlebar view, then the container wry and tao resize.
  let titlebar = unsafe { close.superview() }?;
  let container = unsafe { titlebar.superview() }?;
  let button = titlebar.convertRect_toView(close.frame(), Some(&container));
  let bottom = if container.isFlipped() {
    container.frame().size.height - button.origin.y - button.size.height
  } else {
    button.origin.y
  };
  Some((HEADER_HEIGHT - button.size.height) / 2.0 + bottom)
}

impl<R: Runtime> WindowExt for WebviewWindow<R> {
  #[cfg(target_os = "macos")]
  fn disable_native_fullscreen(&self) -> Result<(), String> {
    use objc2::rc::Retained;
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};

    unsafe {
      let ns_window: Retained<NSWindow> =
        Retained::retain(self.ns_window().unwrap().cast()).unwrap();

      // Make the green title-bar button (and titlebar double-click) "zoom"
      // the window to fill the screen as an ordinary window instead of
      // entering immersive native fullscreen that hides the menu bar and
      // moves to its own Space. Mirrors Electron's `fullscreenable: false`:
      // clear FullScreenPrimary and set FullScreenNone. AppKit then maps the
      // green button to the standard zoom, expanding to the visible screen
      // frame while keeping the window chrome and the current Space.
      const FULL_SCREEN_PRIMARY: usize = 1 << 7;
      const FULL_SCREEN_NONE: usize = 1 << 9;
      let current = ns_window.collectionBehavior();
      let updated =
        NSWindowCollectionBehavior((current.0 & !FULL_SCREEN_PRIMARY) | FULL_SCREEN_NONE);
      ns_window.setCollectionBehavior(updated);
    }

    Ok(())
  }
}

/// True when the app runs under a headless automation driver: the `e2e`
/// feature is compiled in, the tauri-wd WebDriver launched this process
/// (`TAURI_AUTOMATION`), and the session asked for the `headless` capability
/// (`TAURI_WEBDRIVER_HEADLESS`). In that mode the app must not create, show or
/// focus a visible window, so an e2e run never steals focus from whatever the
/// user is working in. Gated on the feature so a production binary ignores the
/// variables even when a shell exports them: only the e2e harness links the
/// plugin that keeps a concealed window rendering.
pub(crate) fn headless_automation() -> bool {
  fn truthy(key: &str) -> bool {
    std::env::var(key)
      .map(|value| {
        let value = value.trim();
        value == "1" || value.eq_ignore_ascii_case("true")
      })
      .unwrap_or(false)
  }
  cfg!(feature = "e2e") && truthy("TAURI_AUTOMATION") && truthy("TAURI_WEBDRIVER_HEADLESS")
}

// Called internally for deep-link / startup URL handling — not invoked from the
// frontend, so it is intentionally not a `#[tauri::command]`.
async fn handle_url_open(app: tauri::AppHandle, url: String) -> Result<(), String> {
  log::debug!("Opening URL from the OS");

  // Donut's own links open a page of the app, never a browser.
  let ours = template_link::is_ours(&url);
  if ours && !access::api_request::open(&url) {
    template_link::open(&url);
  }

  // Check if the main window exists and is ready
  if let Some(window) = app.get_webview_window("main") {
    // Try to show and focus the window first. Skip under a headless automation
    // driver so an e2e run never steals the user's focus.
    if !headless_automation() {
      let _ = window.show();
      let _ = window.set_focus();
      let _ = window.unminimize();
    }

    if !ours {
      events::emit("show-profile-selector", url.clone())
        .map_err(|e| format!("Failed to emit URL open event: {e}"))?;
    }
  } else if !ours {
    // Window doesn't exist yet - add to pending URLs
    let mut pending = PENDING_URLS.lock().unwrap();
    pending.push(url);
  }

  Ok(())
}

/// Preserve structured backend errors and wrap lower-level diagnostics in the
/// generic structured error shape expected by the frontend.
pub(crate) fn wrap_backend_error(e: impl std::fmt::Display, context: &str) -> String {
  let msg = e.to_string();
  if msg.starts_with('{') {
    msg
  } else {
    backend_error_with_detail("INTERNAL_ERROR", format!("{context}: {msg}"))
  }
}

#[tauri::command]
async fn create_stored_proxy(
  app_handle: tauri::AppHandle,
  name: String,
  proxy_settings: Option<crate::browser::ProxySettings>,
  via_proxy_id: Option<String>,
) -> Result<crate::proxy_manager::StoredProxy, String> {
  if let Some(settings) = proxy_settings {
    crate::proxy_manager::PROXY_MANAGER
      .create_stored_proxy_via(&app_handle, name, settings, via_proxy_id)
      .map_err(|e| wrap_backend_error(e, "Failed to create stored proxy"))
  } else {
    Err("proxy_settings is required".to_string())
  }
}

/// What the proxy form shows for a share link it cannot read itself: VMess
/// hides its server inside base64.
#[derive(serde::Serialize)]
struct ShareLinkSummary {
  proxy_type: &'static str,
  host: String,
  port: u16,
}

/// Validate an Xray share link without touching the network, so the proxy
/// form can tell the user their setup is unsupported while they are still
/// editing it rather than only after they try to save or launch.
#[tauri::command]
fn validate_vless_uri(uri: String) -> Result<ShareLinkSummary, String> {
  crate::xray::parse_share_link(uri.trim())
    .map(|parsed| ShareLinkSummary {
      proxy_type: parsed.config.protocol().proxy_type(),
      host: parsed.config.address,
      port: parsed.config.port,
    })
    .map_err(|error| vless_config_error(&error))
}

#[tauri::command]
async fn get_stored_proxies() -> Result<Vec<crate::proxy_manager::StoredProxy>, String> {
  Ok(crate::proxy_manager::PROXY_MANAGER.get_stored_proxies())
}

#[tauri::command]
async fn update_stored_proxy(
  app_handle: tauri::AppHandle,
  proxy_id: String,
  name: Option<String>,
  proxy_settings: Option<crate::browser::ProxySettings>,
  via_proxy_id: Option<String>,
) -> Result<crate::proxy_manager::StoredProxy, String> {
  crate::proxy_manager::PROXY_MANAGER
    .update_stored_proxy_via(&app_handle, &proxy_id, name, proxy_settings, via_proxy_id)
    .map_err(|e| wrap_backend_error(e, "Failed to update stored proxy"))
}

#[tauri::command]
async fn delete_stored_proxy(app_handle: tauri::AppHandle, proxy_id: String) -> Result<(), String> {
  crate::proxy_manager::PROXY_MANAGER
    .delete_stored_proxy(&app_handle, &proxy_id)
    .map_err(|e| format!("Failed to delete stored proxy: {e}"))
}

#[tauri::command]
async fn check_proxy_validity(
  proxy_id: String,
  proxy_settings: Option<crate::browser::ProxySettings>,
) -> Result<crate::proxy_manager::ProxyCheckResult, String> {
  let settings = if let Some(s) = proxy_settings {
    crate::proxy_manager::PROXY_MANAGER.on_saved_route(&proxy_id, s)
  } else {
    crate::proxy_manager::PROXY_MANAGER
      .get_proxy_settings_by_id(&proxy_id)
      .ok_or_else(|| format!("Proxy '{proxy_id}' not found"))?
  };
  crate::proxy_manager::PROXY_MANAGER
    .check_proxy_validity(&proxy_id, &settings)
    .await
}

#[tauri::command]
fn get_cached_proxy_check(proxy_id: String) -> Option<crate::proxy_manager::ProxyCheckResult> {
  crate::proxy_manager::PROXY_MANAGER.get_cached_proxy_check(&proxy_id)
}

/// Every check a proxy remembers, newest first, capped at
/// `PROXY_CHECK_HISTORY_LIMIT`.
#[tauri::command]
fn get_proxy_check_history(proxy_id: String) -> Vec<crate::proxy_manager::ProxyCheckHistoryEntry> {
  crate::proxy_manager::PROXY_MANAGER.get_proxy_check_history(&proxy_id)
}

#[tauri::command]
fn export_proxies(format: String) -> Result<String, String> {
  match format.as_str() {
    "json" => crate::proxy_manager::PROXY_MANAGER.export_proxies_json(),
    "txt" => Ok(crate::proxy_manager::PROXY_MANAGER.export_proxies_txt()),
    _ => Err(format!("Unsupported export format: {format}")),
  }
}

#[tauri::command]
async fn import_proxies_json(
  app_handle: tauri::AppHandle,
  content: String,
) -> Result<crate::proxy_manager::ProxyImportResult, String> {
  crate::proxy_manager::PROXY_MANAGER
    .import_proxies_json(&app_handle, &content)
    .map_err(|e| format!("Failed to import proxies: {e}"))
}

#[tauri::command]
fn parse_txt_proxies(content: String) -> Vec<crate::proxy_manager::ProxyParseResult> {
  crate::proxy_manager::ProxyManager::parse_txt_proxies(&content)
}

#[tauri::command]
async fn import_proxies_from_parsed(
  app_handle: tauri::AppHandle,
  parsed_proxies: Vec<crate::proxy_manager::ParsedProxyLine>,
  name_prefix: Option<String>,
) -> Result<crate::proxy_manager::ProxyImportResult, String> {
  crate::proxy_manager::PROXY_MANAGER
    .import_proxies_from_parsed(&app_handle, parsed_proxies, name_prefix)
    .map_err(|e| format!("Failed to import proxies: {e}"))
}

#[tauri::command]
async fn read_profile_cookies(
  profile_id: String,
) -> Result<cookie_manager::CookieReadResult, String> {
  tokio::task::spawn_blocking(move || cookie_manager::CookieManager::read_cookies(&profile_id))
    .await
    .map_err(|e| format!("Failed to read profile cookies: {e}"))?
}

#[tauri::command]
async fn get_profile_cookie_stats(
  profile_id: String,
) -> Result<cookie_manager::CookieStats, String> {
  tokio::task::spawn_blocking(move || cookie_manager::CookieManager::read_stats(&profile_id))
    .await
    .map_err(|e| format!("Failed to read profile cookie stats: {e}"))?
}

#[tauri::command]
async fn copy_profile_cookies(
  app_handle: tauri::AppHandle,
  request: cookie_manager::CookieCopyRequest,
) -> Result<Vec<cookie_manager::CookieCopyResult>, String> {
  cookie_manager::CookieManager::copy_cookies(&app_handle, request).await
}

#[tauri::command]
async fn analyze_pasted_cookies(
  app_handle: tauri::AppHandle,
  profile_id: String,
  content: String,
  site: Option<String>,
) -> Result<cookie_manager::CookiePasteAnalysis, String> {
  cookie_manager::CookieManager::analyze_paste(&app_handle, &profile_id, &content, site.as_deref())
    .await
}

#[tauri::command]
async fn import_pasted_cookies(
  app_handle: tauri::AppHandle,
  profile_id: String,
  content: String,
  site: Option<String>,
  mode: cookie_manager::CookieWriteMode,
  include_expired: bool,
) -> Result<cookie_manager::CookiePasteImportResult, String> {
  cookie_manager::CookieManager::import_paste(
    &app_handle,
    &profile_id,
    &content,
    site.as_deref(),
    mode,
    include_expired,
  )
  .await
}

#[tauri::command]
async fn export_profile_cookies(profile_id: String, format: String) -> Result<String, String> {
  cookie_manager::CookieManager::export_cookies(&profile_id, &format)
}

#[tauri::command]
fn check_wayfern_terms_accepted() -> bool {
  wayfern_terms::WayfernTermsManager::instance().is_terms_accepted()
}

#[tauri::command]
fn check_wayfern_downloaded() -> bool {
  wayfern_terms::WayfernTermsManager::instance().is_supported_wayfern_downloaded()
}

#[tauri::command]
async fn accept_wayfern_terms() -> Result<(), String> {
  wayfern_terms::WayfernTermsManager::instance()
    .accept_terms()
    .await
}

#[tauri::command]
async fn get_commercial_trial_status(
  app_handle: tauri::AppHandle,
) -> Result<commercial_license::TrialStatus, String> {
  commercial_license::CommercialLicenseManager::instance()
    .get_trial_status(&app_handle)
    .await
}

#[tauri::command]
async fn acknowledge_trial_expiration(app_handle: tauri::AppHandle) -> Result<(), String> {
  commercial_license::CommercialLicenseManager::instance()
    .acknowledge_expiration(&app_handle)
    .await
}

#[tauri::command]
fn has_acknowledged_trial_expiration(app_handle: tauri::AppHandle) -> Result<bool, String> {
  commercial_license::CommercialLicenseManager::instance().has_acknowledged(&app_handle)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum IntegrationTarget {
  Api,
  Remote,
}

#[derive(serde::Serialize)]
struct IntegrationDiagnostic {
  configured: bool,
  reachable: Option<bool>,
  authorized: Option<bool>,
  http_status: Option<u16>,
  checked_at: u64,
}

/// A read-only authenticated probe. Never returns credentials or response bodies.
#[tauri::command]
async fn check_integration_connection(
  app_handle: tauri::AppHandle,
  target: IntegrationTarget,
) -> Result<IntegrationDiagnostic, String> {
  let manager = settings_manager::SettingsManager::instance();
  let mut diagnostic = IntegrationDiagnostic {
    configured: false,
    reachable: None,
    authorized: None,
    http_status: None,
    checked_at: crate::proxy_manager::now_secs(),
  };
  let client = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(10))
    .redirect(reqwest::redirect::Policy::none());
  let request = match target {
    IntegrationTarget::Api => {
      let token = manager
        .get_api_token(&app_handle)
        .await
        .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?;
      diagnostic.configured = token.is_some();
      let Some(port) = get_api_server_status().await? else {
        diagnostic.reachable = Some(false);
        return Ok(diagnostic);
      };
      client
        .no_proxy()
        .build()
        .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?
        .get(format!("http://127.0.0.1:{port}/v1/profiles"))
        .bearer_auth(token.unwrap_or_default())
    }
    IntegrationTarget::Remote => {
      let Some(token) = manager
        .get_mcp_remote_key()
        .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?
      else {
        return Ok(diagnostic);
      };
      diagnostic.configured = true;
      // The same opening request every configured client sends, against the
      // endpoint those clients are configured with, so the receipt reflects
      // the real route. Only the status is read; the body is dropped.
      client
        .build()
        .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?
        .post(mcp_integrations::remote_mcp_url())
        .bearer_auth(token.key)
        .header(
          reqwest::header::ACCEPT,
          "application/json, text/event-stream",
        )
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "id": 1,
          "method": "initialize",
          "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {
              "name": "donut-browser",
              "version": env!("CARGO_PKG_VERSION"),
            },
          },
        }))
    }
  };
  match request.send().await {
    Ok(response) => {
      let status = response.status();
      diagnostic.reachable = Some(true);
      diagnostic.http_status = Some(status.as_u16());
      diagnostic.authorized = if status.is_success() {
        Some(true)
      } else if matches!(status.as_u16(), 401 | 403) {
        Some(false)
      } else {
        None
      };
    }
    Err(_) => diagnostic.reachable = Some(false),
  }
  diagnostic.checked_at = crate::proxy_manager::now_secs();
  Ok(diagnostic)
}

/// Open the remote-control bridge to Donut cloud.
///
/// Gated on being signed in and on the Wayfern terms. Everything else, whether
/// the plan includes remote
/// control, and whether another instance already holds the slot, is the
/// relay's answer to give, so the app asks rather than guessing from a cached
/// entitlement that may be a refresh cycle out of date.
#[tauri::command]
async fn start_mcp_remote_bridge(
  app_handle: tauri::AppHandle,
) -> Result<mcp_remote::McpRemoteStatus, String> {
  if !wayfern_terms::WayfernTermsManager::instance().is_terms_accepted() {
    return Err(backend_error("WAYFERN_TERMS_REQUIRED"));
  }
  if !cloud_auth::CLOUD_AUTH.is_logged_in().await {
    return Err(backend_error("MCP_REMOTE_REQUIRES_SIGN_IN"));
  }

  mcp_remote::start(app_handle);

  settings_manager::SettingsManager::instance()
    .edit(|settings| settings.mcp_remote_enabled = true)
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?;

  Ok(mcp_remote::status())
}

#[tauri::command]
async fn stop_mcp_remote_bridge(
  app_handle: tauri::AppHandle,
) -> Result<mcp_remote::McpRemoteStatus, String> {
  mcp_remote::stop(Some(&app_handle));

  settings_manager::SettingsManager::instance()
    .edit(|settings| settings.mcp_remote_enabled = false)
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?;

  Ok(mcp_remote::status())
}

#[tauri::command]
fn get_mcp_remote_status() -> mcp_remote::McpRemoteStatus {
  mcp_remote::status()
}

/// Whether this account may drive a desktop remotely, per the SERVER.
///
/// Kept separate from `get_mcp_remote_status`, which is local and instant: this
/// one is a network call, and the UI must not block the status line on it. The
/// local entitlements cache cannot answer this for a team member, and the
/// socket cannot answer it at all, see `fetch_remote_control_entitlement`.
#[tauri::command]
async fn get_remote_control_entitlement() -> Result<bool, String> {
  cloud_auth::CLOUD_AUTH
    .fetch_remote_control_entitlement()
    .await
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))
}

// ---------------------------------------------------------------------------
// Remote MCP credential
//
// The durable `dmk_` key an agent presents to https://api.donutbrowser.com/api/mcp.
// Minted by the account, stored encrypted on this machine, shown to the UI as
// a prefix only, and written into agent configs by the installer.
// ---------------------------------------------------------------------------

/// What the Integrations page shows about the remote MCP credential.
#[derive(serde::Serialize)]
struct McpRemoteCredential {
  present: bool,
  token_prefix: Option<String>,
}

/// The answer to a rotation: the prefix of the key that now lives in every
/// remote agent config, and the ids of the clients it could not be written
/// into. The key is stored either way, so those are a retry for the user, not
/// a failure of the rotation.
#[derive(serde::Serialize)]
struct McpRemoteCredentialRotation {
  token_prefix: String,
  failed_clients: Vec<String>,
}

/// How many characters of a key identify it on screen.
///
/// The account page shows `dmk_` plus the next eight characters; deriving the
/// same twelve locally means the desktop can name the stored key without
/// keeping a second copy of anything the server said.
const MCP_KEY_DISPLAY_CHARS: usize = 12;

fn mcp_key_display_prefix(key: &str) -> String {
  key.chars().take(MCP_KEY_DISPLAY_CHARS).collect()
}

/// The label a rotation mints under, so the account page can tell this
/// machine's key from another's. Kept short so the server accepts it.
fn mcp_remote_key_label() -> String {
  const MAX_LABEL_CHARS: usize = 80;
  let host = sysinfo::System::host_name()
    .ok()
    .map(|h| h.trim().to_string())
    .filter(|h| !h.is_empty())
    .unwrap_or_else(|| "this computer".to_string());
  format!("Donut Browser on {host}")
    .chars()
    .take(MAX_LABEL_CHARS)
    .collect()
}

fn is_mcp_key_limit(error: &str) -> bool {
  serde_json::from_str::<serde_json::Value>(error)
    .ok()
    .and_then(|v| v.get("code").and_then(|c| c.as_str()).map(str::to_string))
    .is_some_and(|code| code == "MCP_REMOTE_KEY_LIMIT")
}

#[tauri::command]
async fn get_mcp_remote_credential() -> Result<McpRemoteCredential, String> {
  let stored = settings_manager::SettingsManager::instance()
    .get_mcp_remote_key()
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?;
  Ok(McpRemoteCredential {
    present: stored.is_some(),
    token_prefix: stored.map(|s| mcp_key_display_prefix(&s.key)),
  })
}

/// Mint a new remote MCP credential, retire the one it replaces, and rewrite
/// every remote agent config to carry it.
#[tauri::command]
async fn rotate_mcp_remote_credential() -> Result<McpRemoteCredentialRotation, String> {
  mint_mcp_credential_and_reinstall().await
}

/// The rotation itself, shared with the sign-in restore.
///
/// Minted BEFORE the old key is revoked, so a mint that fails leaves the
/// agents working on the old key. The one exception is the account key cap:
/// when the server refuses the mint and one of the live keys is ours, ours is
/// retired first and the mint tried once more.
///
/// The key it replaces is named by the id in the settings JSON, not by the
/// stored key: a session that expired drops the plaintext but keeps the id,
/// and that key is still live on the server until a mint retires it.
async fn mint_mcp_credential_and_reinstall() -> Result<McpRemoteCredentialRotation, String> {
  if !cloud_auth::CLOUD_AUTH.is_logged_in().await {
    return Err(backend_error("MCP_REMOTE_REQUIRES_SIGN_IN"));
  }
  let settings_manager = settings_manager::SettingsManager::instance();
  let previous = settings_manager
    .load_settings()
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?
    .mcp_remote_key_id;

  let label = mcp_remote_key_label();
  let grant = match cloud_auth::CLOUD_AUTH.create_mcp_key(&label).await {
    Ok(grant) => grant,
    Err(e) if is_mcp_key_limit(&e) => match previous.as_deref() {
      Some(id) => {
        log::info!("Retiring MCP credential at the cap id={id}");
        cloud_auth::CLOUD_AUTH.revoke_mcp_key(id).await?;
        match cloud_auth::CLOUD_AUTH.create_mcp_key(&label).await {
          Ok(grant) => grant,
          Err(e) => {
            // Ours is revoked by now. Kept, it would read as a working key and
            // the page would offer Rotate for a credential that is dead.
            if let Err(err) = settings_manager.remove_mcp_remote_key() {
              log::warn!("Revoked MCP credential not removed locally err=\"{err}\"");
            }
            return Err(e);
          }
        }
      }
      None => return Err(e),
    },
    Err(e) => return Err(e),
  };

  settings_manager
    .store_mcp_remote_key(&grant.key, &grant.id)
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?;
  access::callers::made_here().await;

  if let Some(old) = previous.filter(|id| id != &grant.id) {
    // Best effort: the new key is already stored and installed below, and a
    // key that outlives its replacement is visible on the account page.
    if let Err(e) = cloud_auth::CLOUD_AUTH.revoke_mcp_key(&old).await {
      log::warn!("Revoking the replaced MCP credential failed id={old} err=\"{e}\"");
    }
  }

  log::info!(
    "Rotated MCP credential key_prefix={}",
    mcp_key_display_prefix(&grant.key)
  );
  // Every client whose entry points at the remote endpoint is rewritten with
  // the new key, or the old one keeps failing in them with a 401 the user has
  // no way to trace back here. The key is stored and its predecessor revoked
  // by now, so a client that could not be rewritten is named rather than
  // turned into an error: an Err here reads as "mint again" to the UI, and a
  // second mint would retire the key just installed everywhere else.
  let failed_clients = reinstall_mcp_agents();

  Ok(McpRemoteCredentialRotation {
    token_prefix: mcp_key_display_prefix(&grant.key),
    failed_clients,
  })
}

/// Whether the key left with the session: its plaintext is gone and its id
/// stays (`forget_mcp_key_locally`). A key forgotten on purpose takes its id
/// with it. Errors are stringified at once: the settings error is not `Send`.
fn mcp_key_left_with_session() -> Result<bool, String> {
  let manager = settings_manager::SettingsManager::instance();
  let stored = manager.get_mcp_remote_key().map_err(|e| e.to_string())?;
  let id = manager
    .load_settings()
    .map_err(|e| e.to_string())?
    .mcp_remote_key_id;
  Ok(stored.is_none() && id.is_some())
}

/// Give the clients connected before a sign-out a working key again.
///
/// Signing out revokes and forgets the key, and a session that expires
/// forgets it, while every client keeps presenting the old one. Called after a
/// sign-in; mints only when the key left with the session and a client is
/// connected, so a person who never connected a client, or who forgot the key
/// on purpose, gets no key. Best effort: a failure is logged and the page
/// still offers Create.
pub(crate) async fn restore_mcp_credential_after_sign_in() {
  match mcp_key_left_with_session() {
    Ok(true) => {}
    Ok(false) => return,
    Err(e) => {
      log::warn!("MCP credential restore skipped: key unreadable err=\"{e}\"");
      return;
    }
  }
  let clients = connected_mcp_clients();
  if clients.is_empty() {
    return;
  }
  match mint_mcp_credential_and_reinstall().await {
    Ok(rotation) if rotation.failed_clients.is_empty() => log::info!(
      "MCP credential restored after sign-in clients={}",
      clients.join(",")
    ),
    Ok(rotation) => log::warn!(
      "MCP credential restored after sign-in clients={} failed={}",
      clients.join(","),
      rotation.failed_clients.join(",")
    ),
    Err(e) => log::warn!(
      "MCP credential not restored after sign-in clients={} err=\"{e}\"",
      clients.join(",")
    ),
  }
}

/// Revoke the stored remote MCP credential and forget it.
///
/// Signed in, a revoke that fails keeps the key: an agent config still
/// carries it, and "forgotten here, live on the server" is the one state the
/// user cannot see. Signed out there is nothing to revoke with, so the local
/// copy goes and the account page is where the key is retired.
#[tauri::command]
async fn forget_mcp_remote_credential() -> Result<(), String> {
  let settings_manager = settings_manager::SettingsManager::instance();
  let Some(stored) = settings_manager
    .get_mcp_remote_key()
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?
  else {
    return Ok(());
  };

  match stored.id {
    Some(id) if cloud_auth::CLOUD_AUTH.is_logged_in().await => {
      cloud_auth::CLOUD_AUTH.revoke_mcp_key(&id).await?;
    }
    Some(id) => log::warn!(
      "Forgot MCP credential while signed out id={id}; it stays valid until revoked on the account page"
    ),
    None => log::warn!(
      "Forgot MCP credential while signed out id=unknown; it stays valid until revoked on the account page"
    ),
  }

  settings_manager
    .remove_mcp_remote_key()
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))
}

const CLAUDE_DESKTOP_EXT_ID: &str = "local.mcpb.donut-browser.donut-browser";
/// The bridge script declares its target on this line; detection reads it back.
const BRIDGE_URL_MARKER: &str = "const MCP_URL = ";

/// The stdio-to-HTTP bridge Claude Desktop runs as a local extension. A
/// template with two placeholders rather than a `format!` string so the
/// JavaScript braces stay readable.
const CLAUDE_DESKTOP_BRIDGE_JS: &str = r##"#!/usr/bin/env node
// Bridges Claude Desktop's stdio transport to Donut Browser's streamable HTTP endpoint.
const http = require("http");
const https = require("https");
const readline = require("readline");
const MCP_URL = __MCP_URL__;
const AUTHORIZATION = __AUTHORIZATION__;
let sid = null;

function send(method, body) {
  return new Promise((resolve, reject) => {
    const u = new URL(MCP_URL);
    const headers = { Accept: "application/json, text/event-stream" };
    if (body != null) headers["Content-Type"] = "application/json";
    if (AUTHORIZATION) headers.Authorization = AUTHORIZATION;
    if (sid) headers["mcp-session-id"] = sid;
    const options = {
      hostname: u.hostname,
      port: u.port || undefined,
      path: u.pathname + u.search,
      method,
      headers,
    };
    const request = (u.protocol === "https:" ? https : http).request(options, (res) => {
      const s = res.headers["mcp-session-id"];
      if (s) sid = s;
      let b = "";
      res.setEncoding("utf8");
      res.on("data", (c) => (b += c));
      res.on("end", () =>
        resolve({ status: res.statusCode || 0, type: String(res.headers["content-type"] || ""), body: b })
      );
    });
    request.on("error", reject);
    if (body != null) request.write(body);
    request.end();
  });
}

// A streamable HTTP server may answer with an SSE stream; every data line is one JSON-RPC message.
function messages(res) {
  if (res.type.includes("text/event-stream")) {
    return res.body
      .split(/\r?\n/)
      .filter((l) => l.startsWith("data:"))
      .map((l) => l.slice(5).trim())
      .filter(Boolean);
  }
  const body = res.body.trim();
  return body ? [body] : [];
}

function isJsonObject(text) {
  try {
    const parsed = JSON.parse(text);
    return parsed !== null && typeof parsed === "object";
  } catch (_) {
    return false;
  }
}

function rpcError(id, message) {
  return JSON.stringify({ jsonrpc: "2.0", id, error: { code: -32000, message } }) + "\n";
}

// The endpoint answers refusals with a JSON body carrying a code; surface that code rather than the raw body.
function describe(res) {
  try {
    const parsed = JSON.parse(res.body);
    const reason = parsed && (parsed.code || parsed.message);
    if (reason) return "HTTP " + res.status + ": " + reason;
  } catch (_) {}
  const body = res.body.trim();
  return "HTTP " + res.status + (body ? ": " + body.slice(0, 200) : "");
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  if (!line.trim()) return;
  let id = null;
  try {
    const parsed = JSON.parse(line);
    id = parsed.id === undefined ? null : parsed.id;
  } catch (_) {
    return;
  }
  const isRequest = id !== null;
  send("POST", line)
    .then((res) => {
      if (res.status < 200 || res.status >= 300) {
        if (isRequest) process.stdout.write(rpcError(id, describe(res)));
        return;
      }
      for (const message of messages(res)) {
        if (isJsonObject(message)) process.stdout.write(message + "\n");
        else if (isRequest) process.stdout.write(rpcError(id, "Non-JSON response from the MCP endpoint"));
      }
    })
    .catch((e) => {
      if (isRequest) process.stdout.write(rpcError(id, "HTTP error: " + e.message));
    });
});
rl.on("close", () => {
  // Tell the server the session is over so it does not linger until its idle timeout.
  const done = () => process.exit(0);
  if (!sid) {
    done();
    return;
  }
  send("DELETE", null).then(done, done);
  setTimeout(done, 2000).unref();
});
"##;

fn claude_desktop_extension_dir() -> Option<std::path::PathBuf> {
  mcp_integrations::claude_desktop_dir()
    .map(|dir| dir.join("Claude Extensions").join(CLAUDE_DESKTOP_EXT_ID))
}

fn is_mcp_in_claude_desktop_internal() -> bool {
  claude_desktop_extension_dir().is_some_and(|dir| dir.join("manifest.json").exists())
}

/// The URL the installed bridge talks to, read back from the literal baked
/// into its script.
fn claude_desktop_bridge_url() -> Option<String> {
  let script = std::fs::read_to_string(
    claude_desktop_extension_dir()?
      .join("server")
      .join("index.js"),
  )
  .ok()?;
  let start = script.find(BRIDGE_URL_MARKER)? + BRIDGE_URL_MARKER.len();
  let literal = script[start..].lines().next()?.trim_end_matches(';');
  serde_json::from_str(literal).ok()
}

/// Installed and talking to the endpoint: a bundle left over from the old
/// local server reads as not connected, and adding replaces it.
fn claude_desktop_connected() -> bool {
  is_mcp_in_claude_desktop_internal()
    && claude_desktop_bridge_url().is_some_and(|url| mcp_integrations::is_remote_url(&url))
}

/// Whether the installed bridge presents `key`, quoted the way the install
/// writes it.
fn claude_desktop_presents(key: &str) -> bool {
  let Some(script) = claude_desktop_extension_dir()
    .and_then(|dir| std::fs::read_to_string(dir.join("server").join("index.js")).ok())
  else {
    return false;
  };
  serde_json::to_string(&format!("Bearer {key}")).is_ok_and(|literal| script.contains(&literal))
}

fn add_mcp_to_claude_desktop_internal(target: &mcp_integrations::McpTarget) -> Result<(), String> {
  let ext_dir = claude_desktop_extension_dir().ok_or("Unsupported platform")?;
  let server_dir = ext_dir.join("server");
  std::fs::create_dir_all(&server_dir)
    .map_err(|e| format!("Failed to create extension directory: {e}"))?;

  let manifest = serde_json::json!({
    "manifest_version": "0.3",
    "name": "donut-browser",
    "display_name": "Donut Browser",
    "version": env!("CARGO_PKG_VERSION"),
    "description": "Control Donut Browser profiles, proxies, and automation via MCP",
    "author": { "name": "Donut Browser" },
    "tools_generated": true,
    "server": {
      "type": "node",
      "entry_point": "server/index.js",
      "mcp_config": {
        "command": "node",
        "args": ["${__dirname}/server/index.js"],
        "env": {}
      }
    },
    "license": "AGPL-3.0"
  });
  std::fs::write(
    ext_dir.join("manifest.json"),
    serde_json::to_string_pretty(&manifest)
      .map_err(|e| format!("Failed to serialize manifest: {e}"))?,
  )
  .map_err(|e| format!("Failed to write manifest: {e}"))?;

  // A JSON string literal is a valid JavaScript string literal, so the URL and
  // the credential are quoted through serde_json rather than by hand.
  let url_literal =
    serde_json::to_string(&target.url).map_err(|e| format!("Failed to quote the URL: {e}"))?;
  let authorization_literal = serde_json::to_string(&target.authorization())
    .map_err(|e| format!("Failed to quote the credential: {e}"))?;
  let bridge_js = CLAUDE_DESKTOP_BRIDGE_JS
    .replace("__MCP_URL__", &url_literal)
    .replace("__AUTHORIZATION__", &authorization_literal);
  let script_path = server_dir.join("index.js");
  // The script carries a credential that works from anywhere, so it is
  // owner-only from its first byte: a write followed by a chmod leaves a
  // window in which anybody on the machine can read it.
  crate::app_dirs::write_owner_only(&script_path, bridge_js.as_bytes())
    .map_err(|e| format!("Failed to write bridge script: {e}"))?;

  update_claude_extensions_registry(CLAUDE_DESKTOP_EXT_ID, Some(manifest))?;

  Ok(())
}

fn remove_mcp_from_claude_desktop_internal() -> Result<(), String> {
  let ext_dir = claude_desktop_extension_dir().ok_or("Unsupported platform")?;
  if ext_dir.exists() {
    std::fs::remove_dir_all(&ext_dir).map_err(|e| format!("Failed to remove extension: {e}"))?;
  }
  update_claude_extensions_registry(CLAUDE_DESKTOP_EXT_ID, None)?;
  Ok(())
}

/// Add or drop Donut's entry in `extensions-installations.json`, the registry
/// Claude Desktop reads its local extensions from. Every other extension on
/// the machine is listed in the same file, so a registry that cannot be
/// parsed is left alone rather than replaced with an empty one.
fn update_claude_extensions_registry(
  ext_id: &str,
  manifest: Option<serde_json::Value>,
) -> Result<(), String> {
  let registry_path = claude_desktop_extension_dir()
    .ok_or("Unsupported platform")?
    .parent()
    .and_then(|p| p.parent())
    .map(|p| p.join("extensions-installations.json"))
    .ok_or("Failed to resolve registry path")?;

  let mut registry: serde_json::Value = if registry_path.exists() {
    let content = std::fs::read_to_string(&registry_path)
      .map_err(|e| format!("Failed to read registry: {e}"))?;
    if content.trim().is_empty() {
      serde_json::json!({"extensions": {}})
    } else {
      serde_json::from_str(&content).map_err(|e| {
        format!(
          "Claude Desktop's extension registry could not be parsed, so it was left untouched: {e}"
        )
      })?
    }
  } else {
    serde_json::json!({"extensions": {}})
  };

  let entries = registry
    .as_object_mut()
    .ok_or("Claude Desktop's extension registry is not a JSON object")?
    .entry("extensions")
    .or_insert_with(|| serde_json::json!({}));
  let entries = entries
    .as_object_mut()
    .ok_or("Claude Desktop's extension registry has a non-object \"extensions\" field")?;

  match manifest {
    Some(m) => {
      entries.insert(
        ext_id.to_string(),
        serde_json::json!({
          "id": ext_id,
          "version": m.get("version").and_then(|v| v.as_str()).unwrap_or("0.0.0"),
          "hash": "",
          "installedAt": chrono::Utc::now().to_rfc3339(),
          "manifest": m,
          "signatureInfo": { "status": "unsigned" },
          "source": "local"
        }),
      );
    }
    None => {
      entries.remove(ext_id);
    }
  }

  let output =
    serde_json::to_string(&registry).map_err(|e| format!("Failed to serialize registry: {e}"))?;
  let tmp = registry_path.with_extension("json.tmp");
  std::fs::write(&tmp, &output).map_err(|e| format!("Failed to write registry: {e}"))?;
  std::fs::rename(&tmp, &registry_path).map_err(|e| format!("Failed to save registry: {e}"))?;
  Ok(())
}

/// What gets written into a client: the endpoint and the stored credential.
/// Minting one is the credential commands' job, so a missing key is reported
/// rather than created here.
fn mcp_target() -> Result<mcp_integrations::McpTarget, String> {
  let manager = settings_manager::SettingsManager::instance();
  let stored = manager
    .get_mcp_remote_key()
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?;
  let key = stored
    .map(|stored| stored.key)
    .filter(|key| !key.is_empty())
    .ok_or_else(|| backend_error("MCP_REMOTE_KEY_MISSING"))?;
  let toolsets = manager
    .load_settings()
    .map(|settings| settings.mcp_toolsets)
    .unwrap_or_default();
  Ok(mcp_integrations::McpTarget::remote_with(key, &toolsets))
}

/// Choose the toolsets connected clients list, and rewrite every connected
/// client to match. Returns the ids of the clients that could not be
/// rewritten.
#[tauri::command]
async fn set_mcp_toolsets(toolsets: Vec<String>) -> Result<Vec<String>, String> {
  let toolsets = mcp_toolsets::normalize_choice(&toolsets)
    .ok_or_else(|| backend_error("MCP_TOOLSET_UNKNOWN"))?;
  let previous = settings_manager::SettingsManager::instance()
    .edit(|settings| std::mem::replace(&mut settings.mcp_toolsets, toolsets.clone()))
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))?;
  if previous == toolsets {
    return Ok(Vec::new());
  }
  log::info!(
    "MCP toolsets set toolsets={}",
    if toolsets.is_empty() {
      "all".to_string()
    } else {
      toolsets.join(",")
    }
  );
  Ok(reinstall_mcp_agents())
}

fn install_mcp_agent(agent_id: &str, target: &mcp_integrations::McpTarget) -> Result<(), String> {
  if agent_id == "claude-desktop" {
    add_mcp_to_claude_desktop_internal(target)
  } else {
    mcp_integrations::install_generic(agent_id, target)
  }
}

#[tauri::command]
async fn list_mcp_agents() -> Result<Vec<mcp_integrations::McpAgentInfo>, String> {
  // An unreadable key file reads as no key: every client shows as not current.
  let key = settings_manager::SettingsManager::instance()
    .get_mcp_remote_key()
    .ok()
    .flatten()
    .map(|stored| stored.key);
  let desktop_connected = claude_desktop_connected();
  let desktop_current = desktop_connected && key.as_deref().is_some_and(claude_desktop_presents);
  Ok(mcp_integrations::list_agents_with_status(
    key.as_deref(),
    &[("claude-desktop", desktop_connected, desktop_current)],
  ))
}

#[tauri::command]
async fn add_mcp_to_agent(agent_id: String) -> Result<(), String> {
  if !mcp_integrations::agent_exists(&agent_id) {
    return Err(backend_error("MCP_AGENT_UNKNOWN"));
  }
  install_mcp_agent(&agent_id, &mcp_target()?)
    .map_err(|e| backend_error_with_detail("MCP_AGENT_INSTALL_FAILED", e))
}

/// Ids of every connected client, Claude Desktop included (its bundle is
/// inspected here, not by `mcp_integrations`).
fn connected_mcp_clients() -> Vec<String> {
  let mut agents = mcp_integrations::connected_agents();
  if claude_desktop_connected() {
    agents.push("claude-desktop".to_string());
  }
  agents
}

/// Re-run the install for every client that carries Donut's entry, so a
/// rotated credential does not leave them talking with a dead one. Every
/// client is attempted; the ids of the ones that could not be rewritten come
/// back, each already logged with its reason.
fn reinstall_mcp_agents() -> Vec<String> {
  match mcp_target() {
    Ok(target) => reinstall_mcp_agents_with(&target),
    Err(e) => {
      log::warn!("MCP client refresh skipped: target unresolved err=\"{e}\"");
      connected_mcp_clients()
    }
  }
}

fn reinstall_mcp_agents_with(target: &mcp_integrations::McpTarget) -> Vec<String> {
  let mut failed = mcp_integrations::reinstall_generic(target);
  // Any bundle of ours, one from the old local server included.
  if is_mcp_in_claude_desktop_internal() {
    if let Err(e) = add_mcp_to_claude_desktop_internal(target) {
      log::warn!("MCP client entry refresh failed agent=claude-desktop err=\"{e}\"");
      failed.push("claude-desktop".to_string());
    }
  }
  failed
}

/// Write the stored key into every client that carries Donut's entry, without
/// minting: the retry for the clients a rotation could not reach. Minting
/// again would revoke the key the other clients just got. Returns the ids
/// that still could not be rewritten.
#[tauri::command]
async fn refresh_mcp_agents() -> Result<Vec<String>, String> {
  let target = mcp_target()?;
  Ok(reinstall_mcp_agents_with(&target))
}

#[tauri::command]
async fn remove_mcp_from_agent(agent_id: String) -> Result<(), String> {
  if !mcp_integrations::agent_exists(&agent_id) {
    return Err(backend_error("MCP_AGENT_UNKNOWN"));
  }
  let result = if agent_id == "claude-desktop" {
    remove_mcp_from_claude_desktop_internal()
  } else {
    mcp_integrations::uninstall_generic(&agent_id)
  };
  result.map_err(|e| backend_error_with_detail("MCP_AGENT_REMOVE_FAILED", e))
}

#[tauri::command]
async fn is_geoip_database_available() -> Result<bool, String> {
  Ok(GeoIPDownloader::is_geoip_database_available())
}

#[tauri::command]
async fn get_all_traffic_snapshots() -> Result<Vec<crate::traffic_stats::TrafficSnapshot>, String> {
  // Real-time snapshots merge in-memory data with the files on disk; the file
  // reads stay off the async workers.
  tauri::async_runtime::spawn_blocking(crate::traffic_stats::get_all_traffic_snapshots_realtime)
    .await
    .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))
}

#[tauri::command]
async fn get_profile_traffic_snapshot(
  profile_id: String,
) -> Result<Option<crate::traffic_stats::TrafficSnapshot>, String> {
  tauri::async_runtime::spawn_blocking(move || {
    crate::traffic_stats::get_traffic_snapshot_for_profile(&profile_id)
  })
  .await
  .map_err(|e| backend_error_with_detail("INTERNAL_ERROR", e))
}

#[tauri::command]
async fn clear_all_traffic_stats() -> Result<(), String> {
  crate::traffic_stats::clear_all_traffic_stats()
    .map_err(|e| format!("Failed to clear traffic stats: {e}"))
}

#[tauri::command]
async fn clear_profile_traffic_stats(profile_id: String) -> Result<(), String> {
  crate::traffic_stats::delete_traffic_stats(&profile_id);
  let _ = events::emit_empty("traffic-stats-changed");
  Ok(())
}

#[tauri::command]
async fn get_traffic_stats_for_period(
  profile_id: String,
  seconds: u64,
) -> Result<Option<crate::traffic_stats::FilteredTrafficStats>, String> {
  Ok(crate::traffic_stats::get_traffic_stats_for_period(
    &profile_id,
    seconds,
  ))
}

#[tauri::command]
async fn download_geoip_database(app_handle: tauri::AppHandle) -> Result<(), String> {
  let downloader = GeoIPDownloader::instance();
  downloader
    .download_geoip_database(&app_handle)
    .await
    .map_err(|e| format!("Failed to download GeoIP database: {e}"))
}

// VPN commands
#[tauri::command]
async fn import_vpn_config(
  content: String,
  filename: String,
  name: Option<String>,
) -> Result<vpn::VpnImportResult, String> {
  let storage = vpn::VPN_STORAGE
    .lock()
    .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;

  match storage.import_config(&content, &filename, name.clone()) {
    Ok(config) => {
      if config.sync_enabled {
        crate::team_activity::record("vpn.create", &config.id, Some(&config.name), None);
        crate::sync::queue_sync(crate::sync::EntityKind::Vpn, &config.id);
      }
      let _ = events::emit("vpn-configs-changed", ());
      Ok(vpn::VpnImportResult {
        success: true,
        vpn_id: Some(config.id),
        vpn_type: Some(config.vpn_type),
        name: config.name,
        error: None,
      })
    }
    Err(e) => Ok(vpn::VpnImportResult {
      success: false,
      vpn_id: None,
      vpn_type: None,
      name: name.unwrap_or_else(|| filename.clone()),
      error: Some(e.to_string()),
    }),
  }
}

#[tauri::command]
async fn list_vpn_configs() -> Result<Vec<vpn::VpnConfig>, String> {
  let storage = vpn::VPN_STORAGE
    .lock()
    .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;

  storage
    .list_configs()
    .map_err(|e| format!("Failed to list VPN configs: {e}"))
}

#[tauri::command]
async fn get_vpn_config(vpn_id: String) -> Result<vpn::VpnConfig, String> {
  let storage = vpn::VPN_STORAGE
    .lock()
    .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;

  storage
    .load_config(&vpn_id)
    .map_err(|e| format!("Failed to load VPN config: {e}"))
}

/// The values the VPN form edits, read from the stored config.
#[tauri::command]
async fn get_vpn_config_fields(vpn_id: String) -> Result<vpn::WireGuardFields, String> {
  let storage = vpn::VPN_STORAGE
    .lock()
    .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;
  let config = storage
    .load_config(&vpn_id)
    .map_err(|e| format!("Failed to load VPN config: {e}"))?;
  Ok(vpn::WireGuardFields::read(&config.config_data))
}

#[tauri::command]
async fn delete_vpn_config(_app_handle: tauri::AppHandle, vpn_id: String) -> Result<(), String> {
  // First disconnect if connected (stop VPN worker)
  let _ = vpn_worker_runner::stop_vpn_worker_by_vpn_id(&vpn_id).await;

  // Check if sync was enabled before deleting
  let was_sync_enabled = {
    let storage = vpn::VPN_STORAGE
      .lock()
      .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;
    storage
      .load_config(&vpn_id)
      .map(|c| c.sync_enabled)
      .unwrap_or(false)
  };

  // Delete from storage
  {
    let storage = vpn::VPN_STORAGE
      .lock()
      .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;

    storage
      .delete_config(&vpn_id)
      .map_err(|e| format!("Failed to delete VPN config: {e}"))?;
  }

  // If sync was enabled, also delete from remote
  if was_sync_enabled {
    crate::team_activity::record("vpn.delete", &vpn_id, None, None);
    sync::delete_from_cloud(sync::EntityKind::Vpn, &vpn_id);
  }

  let _ = events::emit("vpn-configs-changed", ());

  Ok(())
}

#[tauri::command]
async fn create_vpn_config_manual(
  name: String,
  vpn_type: vpn::VpnType,
  config_data: String,
) -> Result<vpn::VpnConfig, String> {
  let config = {
    let storage = vpn::VPN_STORAGE
      .lock()
      .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;

    storage
      .create_config_manual(&name, vpn_type, &config_data)
      .map_err(|e| format!("Failed to create VPN config: {e}"))?
  };

  if config.sync_enabled {
    crate::team_activity::record("vpn.create", &config.id, Some(&config.name), None);
    crate::sync::queue_sync(crate::sync::EntityKind::Vpn, &config.id);
  }

  let _ = events::emit("vpn-configs-changed", ());
  Ok(config)
}

#[tauri::command]
async fn update_vpn_config(
  vpn_id: String,
  name: String,
  fields: Option<vpn::WireGuardFields>,
) -> Result<vpn::VpnConfig, String> {
  let config = {
    let storage = vpn::VPN_STORAGE
      .lock()
      .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;

    storage
      .update_config(&vpn_id, &name, fields.as_ref())
      .map_err(|e| format!("Failed to update VPN config: {e}"))?
  };

  if config.sync_enabled {
    crate::team_activity::record("vpn.update", &config.id, Some(&config.name), None);
    crate::sync::queue_sync(crate::sync::EntityKind::Vpn, &config.id);
  }

  let _ = events::emit("vpn-configs-changed", ());
  Ok(config)
}

#[tauri::command]
async fn check_vpn_validity(
  vpn_id: String,
) -> Result<crate::proxy_manager::ProxyCheckResult, String> {
  check_vpn_validity_core(&vpn_id).await
}

pub async fn check_vpn_validity_core(
  vpn_id: &str,
) -> Result<crate::proxy_manager::ProxyCheckResult, String> {
  let now = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .unwrap_or_default()
    .as_secs();

  let had_existing_worker = vpn_worker_storage::find_vpn_worker_by_vpn_id(vpn_id).is_some();

  let vpn_worker = vpn_worker_runner::start_vpn_worker(vpn_id)
    .await
    .map_err(|e| format!("Failed to start VPN worker: {e}"))?;

  let socks_url = format!(
    "socks5://127.0.0.1:{}",
    vpn_worker.local_port.unwrap_or_default()
  );

  let local_proxy = crate::proxy_runner::start_proxy_process(Some(socks_url), None)
    .await
    .map_err(|error| error.to_string());
  let local_proxy = match local_proxy {
    Ok(proxy) => proxy,
    Err(error_message) => {
      if !had_existing_worker {
        let _ = vpn_worker_runner::stop_vpn_worker(&vpn_worker.id).await;
      }
      return Err(format!("Failed to start validation proxy: {error_message}"));
    }
  };

  let local_proxy_url = format!(
    "http://127.0.0.1:{}",
    local_proxy.local_port.unwrap_or_default()
  );

  let mut result = None;
  let mut last_error = String::new();
  for attempt in 0..3 {
    if attempt > 0 {
      tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }

    match ip_utils::fetch_public_ip(Some(&local_proxy_url)).await {
      Ok(ip) => {
        let (city, country, country_code) = crate::geolocation::lookup_place(&ip);

        let insight = crate::geolocation::lookup_exit_insight(&ip);
        result = Some(crate::proxy_manager::ProxyCheckResult {
          ip,
          city,
          country,
          country_code,
          timestamp: now,
          is_valid: true,
          isp: insight.organization,
          timezone: insight.timezone,
          // A tunnel is not a SOCKS5 endpoint the UDP probe can question, and
          // claiming either answer without asking would be a guess.
          udp: crate::proxy_udp::UdpSupport::Unknown,
          udp_ip: None,
          latency_ms: None,
        });
        break;
      }
      Err(error) => {
        log::debug!(
          "VPN check attempt failed attempt={} err=\"{error}\"",
          attempt + 1
        );
        last_error = error.to_string();
      }
    }
  }

  let _ = crate::proxy_runner::stop_proxy_process(&local_proxy.id).await;
  if !had_existing_worker {
    let _ = vpn_worker_runner::stop_vpn_worker(&vpn_worker.id).await;
  }
  if result.is_none() {
    log::warn!("VPN check failed vpn={vpn_id} attempts=3 err=\"{last_error}\"");
  }

  let result = result.unwrap_or(crate::proxy_manager::ProxyCheckResult {
    ip: String::new(),
    city: None,
    country: None,
    country_code: None,
    timestamp: now,
    is_valid: false,
    isp: None,
    timezone: None,
    udp: crate::proxy_udp::UdpSupport::Unknown,
    udp_ip: None,
    latency_ms: None,
  });

  Ok(result)
}

/// Validate that a profile's selected proxy or VPN actually works before the
/// profile is created. Shared by the Tauri command, REST API, and MCP create
/// paths so a dead/unreachable proxy or VPN (or a 402 from an expired proxy
/// subscription) fails creation identically everywhere. Returns structured
/// `{ "code": ... }` error strings the frontend translates via backend-errors.ts.
pub async fn validate_profile_network(
  proxy_id: Option<&str>,
  vpn_id: Option<&str>,
) -> Result<(), String> {
  if let Some(vpn_id) = vpn_id.filter(|s| !s.is_empty()) {
    let result = check_vpn_validity_core(vpn_id).await?;
    if !result.is_valid {
      return Err(serde_json::json!({ "code": "VPN_NOT_WORKING" }).to_string());
    }
    return Ok(());
  }

  if let Some(proxy_id) = proxy_id.filter(|s| !s.is_empty()) {
    // The cloud-included proxy is managed infrastructure; its only failure mode
    // is the user hitting their usage limit, which surfaces as a 402 at request
    // time. There's nothing to pre-validate here.
    if proxy_id == crate::proxy_manager::CLOUD_PROXY_ID {
      return Ok(());
    }
    let settings = crate::proxy_manager::PROXY_MANAGER
      .get_proxy_settings_by_id(proxy_id)
      .ok_or_else(|| format!("Proxy '{proxy_id}' not found"))?;
    match crate::proxy_manager::PROXY_MANAGER
      .check_proxy_validity(proxy_id, &settings)
      .await
    {
      Ok(result) if result.is_valid => {}
      Ok(_) => {
        return Err(serde_json::json!({ "code": "PROXY_NOT_WORKING" }).to_string());
      }
      Err(err) if err.contains("402") => {
        return Err(serde_json::json!({ "code": "PROXY_PAYMENT_REQUIRED" }).to_string());
      }
      Err(_) => {
        return Err(serde_json::json!({ "code": "PROXY_NOT_WORKING" }).to_string());
      }
    }
  }

  Ok(())
}

#[tauri::command]
async fn connect_vpn(vpn_id: String) -> Result<(), String> {
  // Start VPN worker process (detached, survives GUI shutdown)
  vpn_worker_runner::start_vpn_worker(&vpn_id)
    .await
    .map_err(|e| format!("Failed to connect VPN: {e}"))?;

  // Update last_used timestamp
  {
    let storage = vpn::VPN_STORAGE
      .lock()
      .map_err(|e| format!("Failed to lock VPN storage: {e}"))?;
    let _ = storage.update_last_used(&vpn_id);
  }

  Ok(())
}

#[tauri::command]
async fn disconnect_vpn(vpn_id: String) -> Result<(), String> {
  vpn_worker_runner::stop_vpn_worker_by_vpn_id(&vpn_id)
    .await
    .map_err(|e| format!("Failed to disconnect VPN: {e}"))?;
  Ok(())
}

#[tauri::command]
async fn get_vpn_status(vpn_id: String) -> Result<vpn::VpnStatus, String> {
  if let Some(worker) = vpn_worker_storage::find_vpn_worker_by_vpn_id(&vpn_id) {
    let connected = vpn_worker_runner::vpn_worker_alive(&worker);
    Ok(vpn::VpnStatus {
      connected,
      vpn_id,
      connected_at: None,
      bytes_sent: None,
      bytes_received: None,
      last_handshake: None,
    })
  } else {
    Ok(vpn::VpnStatus {
      connected: false,
      vpn_id,
      connected_at: None,
      bytes_sent: None,
      bytes_received: None,
      last_handshake: None,
    })
  }
}

#[tauri::command]
async fn list_active_vpn_connections() -> Result<Vec<vpn::VpnStatus>, String> {
  let workers = vpn_worker_storage::list_vpn_worker_configs();
  Ok(
    workers
      .into_iter()
      .filter(vpn_worker_runner::vpn_worker_alive)
      .map(|w| vpn::VpnStatus {
        connected: true,
        vpn_id: w.vpn_id,
        connected_at: None,
        bytes_sent: None,
        bytes_received: None,
        last_handshake: None,
      })
      .collect(),
  )
}

/// What the fingerprint form gets back from `generate_sample_fingerprint`.
///
/// The identity fields travel with the fingerprint: the form writes all three
/// into the profile's Wayfern config in one edit, and the launch path replaces
/// a fingerprint stored without its identity.
#[derive(serde::Serialize)]
struct SampleFingerprint {
  fingerprint: String,
  identity_id: Option<String>,
  location: Option<String>,
}

#[tauri::command]
async fn generate_sample_fingerprint(
  app_handle: tauri::AppHandle,
  browser: String,
  version: String,
  config_json: String,
) -> Result<SampleFingerprint, String> {
  let temp_profile = crate::profile::BrowserProfile {
    id: uuid::Uuid::new_v4(),
    name: "temp_fingerprint_gen".to_string(),
    browser: browser.clone(),
    version: version.clone(),
    process_id: None,
    proxy_id: None,
    vpn_id: None,
    launch_hook: None,
    last_launch: None,
    release_type: "stable".to_string(),
    wayfern_config: None,
    group_id: None,
    tags: Vec::new(),
    note: None,
    note_icon: None,
    note_color: None,
    external_id: None,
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

  if browser == "wayfern" {
    let config: crate::wayfern_manager::WayfernConfig =
      serde_json::from_str(&config_json).map_err(|e| format!("Failed to parse config: {e}"))?;
    let manager = crate::wayfern_manager::WayfernManager::instance();
    manager
      .generate_fingerprint_config(&app_handle, &temp_profile, &config)
      .await
      .map(|generated| SampleFingerprint {
        fingerprint: generated.fingerprint,
        identity_id: Some(generated.identity_id),
        location: generated.location,
      })
      .map_err(|e| {
        crate::wayfern_manager::wayfern_failure(
          &e.to_string(),
          "WAYFERN_FINGERPRINT_GENERATION_FAILED",
          config.os.as_deref(),
        )
      })
  } else {
    Err(format!(
      "Unsupported browser for fingerprint generation: {browser}"
    ))
  }
}

/// The device the fingerprint form shows for a saved profile, as a JSON
/// object string, or `None` when there is none to show.
#[tauri::command]
async fn get_profile_fingerprint(profile_id: String) -> Result<Option<String>, String> {
  let profile = crate::profile::ProfileManager::instance()
    .list_profiles()
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
    .into_iter()
    .find(|profile| profile.id.to_string() == profile_id)
    .ok_or_else(|| crate::backend_error("PROFILE_NOT_FOUND"))?;
  crate::wayfern_manager::WayfernManager::instance()
    .profile_fingerprint(&profile)
    .await
}

// --- Remote sessions --------------------------------------------------------
//
// Everything below is transport only. The session state machine, the schedule,
// the browsing behaviour and the budget all live in Donut cloud; these commands
// carry the user's own scalars there and render back what the server says.

/// Turn a remote-session failure into the code the frontend translates.
///
/// The typed variants carry the backend's own English, which reaches the user
/// untranslated if it is surfaced as-is. The raw text is kept in the app log,
/// where support can read it, and never in the toast.
fn remote_session_error(context: &str, err: remote_session::RemoteSessionError) -> String {
  log::warn!("Remote session {context} failed err=\"{err}\"");
  err.to_error_json()
}

/// Every remote session the signed-in user currently owns.
#[tauri::command]
async fn list_remote_sessions() -> Result<Vec<remote_session::RemoteSessionState>, String> {
  remote_session::list_remote_sessions()
    .await
    .map_err(|e| remote_session_error("list", e))
}

/// One session's real state.
///
/// The stream is how the desktop normally learns a transition; this is the
/// one-shot read for a window opened after the fact, or a reconnect confirming
/// what it missed.
#[tauri::command]
async fn get_remote_session(
  session_id: String,
) -> Result<remote_session::RemoteSessionState, String> {
  remote_session::get_remote_session(&session_id)
    .await
    .map_err(|e| remote_session_error("read", e))
}

/// Stop a remote session and settle what it cost.
///
/// Without this a session runs to its maximum duration however briefly it was
/// used, so a handful of short launches exhausts an allowance meant for many.
#[tauri::command]
async fn stop_remote_session(
  app_handle: tauri::AppHandle,
  session_id: String,
) -> Result<remote_session::EndRemoteSessionOutcome, String> {
  let outcome = remote_session::end_remote_session(&session_id)
    .await
    .map_err(|e| remote_session_error("stop", e))?;
  // The stream normally reports the close, but a stop must not depend on a
  // socket being up: without this the session's work would sit in cloud storage
  // with nothing to pull it, and the profile would look ready to open locally
  // while its local copy still predated the session.
  remote_session::note_session_stopped(&app_handle, &session_id, &outcome.status);
  Ok(outcome)
}

/// Which profiles cannot be launched locally right now, and why.
///
/// Backed by the same store the launch gate reads, so the button the UI disables
/// and the refusal the backend would produce can never disagree.
#[tauri::command]
fn get_remote_handoff_states() -> std::collections::HashMap<String, remote_handoff::HandoffState> {
  remote_handoff::states()
}

/// Subscribe to session transitions. Idempotent.
///
/// Called once the desktop has a cloud session: signed out there is nothing to
/// stream and the socket would only be refused on a loop.
#[tauri::command]
fn start_remote_session_events(app_handle: tauri::AppHandle) {
  remote_session::start_session_events(app_handle);
}

/// Unsubscribe. Safe when nothing is running; called on sign-out.
#[tauri::command]
fn stop_remote_session_events() {
  remote_session::stop_session_events();
}

/// Whether the desktop is subscribed to session transitions.
///
/// A UI that mounts after the stream started has no `remote-session-stream`
/// event to read, so this is how it decides whether to trust the live state or
/// fall back to `list_remote_sessions`.
#[tauri::command]
fn get_remote_session_events_status() -> bool {
  remote_session::session_events_running()
}

// --- Cookie bot -------------------------------------------------------------

/// Turn a cookie-bot failure into the code the frontend translates.
fn cookie_bot_error(context: &str, err: cookie_bot::CookieBotError) -> String {
  // Signed out is a state the page shows, not a fault.
  let level = if err.code() == "CLOUD_NOT_SIGNED_IN" {
    log::Level::Debug
  } else {
    log::Level::Warn
  };
  log::log!(
    level,
    "Cookie bot {context} failed code={} http={}",
    err.code(),
    err.status()
  );
  err.to_error_json()
}

/// The local profile a cookie-bot write refers to.
///
/// Enrolment and run-now act on a profile this machine holds: the client-side
/// preconditions read its sync mode, OS and exit node, and none of that can be
/// checked for a profile that is not here.
fn cookie_bot_profile(profile_id: &str) -> Result<profile::BrowserProfile, String> {
  let profiles = profile::manager::ProfileManager::instance()
    .list_profiles()
    .map_err(|e| wrap_backend_error(e, "Failed to read profiles"))?;
  profiles
    .into_iter()
    .find(|p| p.id.to_string() == profile_id)
    .ok_or_else(|| backend_error("PROFILE_NOT_FOUND"))
}

/// Every enrolment the caller can see. `scope` is `mine` or `team`.
#[tauri::command]
async fn get_cookie_bot_schedules(
  scope: Option<String>,
) -> Result<cookie_bot::CookieBotScheduleList, String> {
  cookie_bot::list_schedules(scope.as_deref())
    .await
    .map_err(|e| cookie_bot_error("schedule list", e))
}

/// This profile's enrolment, or `None` when it has none.
#[tauri::command]
async fn get_cookie_bot_schedule(
  profile_id: String,
) -> Result<Option<cookie_bot::CookieBotSchedule>, String> {
  cookie_bot::get_schedule(&profile_id)
    .await
    .map_err(|e| cookie_bot_error("schedule read", e))
}

/// Create or replace this profile's enrolment.
///
/// `acknowledge_conflict` is the second half of a two-step write: a teammate's
/// existing enrolment refuses the first PUT and names them, and the same call
/// with the flag set goes through.
#[tauri::command]
async fn save_cookie_bot_schedule(
  profile_id: String,
  schedule: cookie_bot::CookieBotScheduleInput,
  acknowledge_conflict: bool,
) -> Result<cookie_bot::CookieBotScheduleSaved, String> {
  // Refused here rather than when the run is due: a profile that can never be
  // warmed should never reach an enrolment, an hour of quota or a leased host.
  let profile = cookie_bot_profile(&profile_id)?;
  cookie_bot::run_precondition(&profile)?;
  // The frontend sends the user's choices; the profile facts the server refuses
  // a run on are stamped here, from the profile itself, so a caller cannot
  // assert them.
  let schedule = schedule.with_profile_state(cookie_bot::profile_state(&profile));
  cookie_bot::save_schedule(&profile_id, &schedule, acknowledge_conflict)
    .await
    .map_err(|e| cookie_bot_error("schedule write", e))
}

/// Turn the bot off for this profile. `false` means there was nothing enrolled.
#[tauri::command]
async fn delete_cookie_bot_schedule(profile_id: String) -> Result<bool, String> {
  cookie_bot::delete_schedule(&profile_id)
    .await
    .map(|outcome| outcome.deleted)
    .map_err(|e| cookie_bot_error("schedule delete", e))
}

/// Who else already warms this profile, without writing anything.
#[tauri::command]
async fn check_cookie_bot_conflicts(
  profile_id: String,
  run_at_minute: Option<u16>,
  timezone: Option<String>,
  days_mask: Option<u8>,
) -> Result<Vec<cookie_bot::CookieBotConflict>, String> {
  cookie_bot::check_conflicts(&profile_id, run_at_minute, timezone.as_deref(), days_mask)
    .await
    .map(|check| check.conflicts)
    .map_err(|e| cookie_bot_error("conflict check", e))
}

/// One page of run history, newest first.
#[tauri::command]
async fn get_cookie_bot_runs(
  profile_id: Option<String>,
  scope: Option<String>,
  limit: Option<u32>,
  before: Option<String>,
) -> Result<cookie_bot::CookieBotRunPage, String> {
  cookie_bot::list_runs(
    profile_id.as_deref(),
    scope.as_deref(),
    limit,
    before.as_deref(),
  )
  .await
  .map_err(|e| cookie_bot_error("run list", e))
}

/// Start a run now instead of waiting for tonight.
///
/// The preset and the site list come from the stored enrolment, so an
/// unenrolled profile is refused rather than run with client-chosen defaults.
#[tauri::command]
async fn run_cookie_bot_now(
  profile_id: String,
  max_minutes: Option<u32>,
) -> Result<cookie_bot::CookieBotRunStarted, String> {
  let profile = cookie_bot_profile(&profile_id)?;
  cookie_bot::run_precondition(&profile)?;
  cookie_bot::run_now(&profile_id, max_minutes)
    .await
    .map_err(|e| cookie_bot_error("run start", e))
}

/// Stop a run that is still going.
#[tauri::command]
async fn cancel_cookie_bot_run(run_id: String) -> Result<cookie_bot::CookieBotRun, String> {
  cookie_bot::cancel_run(&run_id)
    .await
    .map_err(|e| cookie_bot_error("run cancel", e))
}

/// The intensities the server offers today. Opaque ids and a typical duration —
/// what each one actually does is the server's to know.
#[tauri::command]
async fn get_cookie_bot_presets() -> Result<cookie_bot::CookieBotPresetList, String> {
  cookie_bot::list_presets()
    .await
    .map_err(|e| cookie_bot_error("preset list", e))
}

/// The pooled remote-hour budget: bot and interactive sessions share one pool.
///
/// Being refused a launch must not be the only way to learn a limit exists.
#[tauri::command]
async fn get_remote_hours_quota() -> Result<cookie_bot::RemoteHoursQuota, String> {
  cookie_bot::remote_hours_quota()
    .await
    .map_err(|e| cookie_bot_error("quota read", e))
}

/// Per-member and per-profile spend for a calendar month (`YYYY-MM`).
#[tauri::command]
async fn get_cookie_bot_usage(
  period: Option<String>,
) -> Result<cookie_bot::CookieBotUsage, String> {
  cookie_bot::team_usage(period.as_deref())
    .await
    .map_err(|e| cookie_bot_error("usage read", e))
}

/// Confirm a quit chosen from the close-confirmation dialog and exit the app.
#[tauri::command]
fn confirm_quit(app_handle: tauri::AppHandle) {
  QUIT_CONFIRMED.store(true, Ordering::SeqCst);
  app_handle.exit(0);
}

/// Hide the main window so the app keeps running behind its tray icon.
#[tauri::command]
fn hide_to_tray(app_handle: tauri::AppHandle) -> Result<(), String> {
  if let Some(window) = app_handle.get_webview_window("main") {
    window.hide().map_err(|e| e.to_string())?;
  }
  Ok(())
}

/// Pick the things to open out of a command line.
///
/// This is how the desktop hands a browser its work. Windows and Linux both
/// start the executable with the target as an argument: a URL for a link, and a
/// plain path for a file, because the ProgId command in the registry passes
/// `%1` through unchanged. A path becomes a `file://` URL here, so callers only
/// ever deal with URLs.
///
/// A path that does not exist is ignored. Guessing at one would turn a stray
/// flag into a navigation. The first argument is the executable's own path and
/// is never a target.
fn urls_from_args<'a>(args: impl IntoIterator<Item = &'a String>) -> Vec<String> {
  args
    .into_iter()
    .skip(1)
    .filter_map(|arg| {
      if arg.starts_with("http://") || arg.starts_with("https://") || template_link::is_ours(arg) {
        return Some(arg.clone());
      }

      let path = std::path::Path::new(arg);
      if !path.is_file() {
        return None;
      }

      let absolute = if path.is_absolute() {
        path.to_path_buf()
      } else {
        env::current_dir().ok()?.join(path)
      };

      url::Url::from_file_path(absolute)
        .ok()
        .map(|url| url.to_string())
    })
    .collect()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  run_with_builder(|builder| builder);
}

/// The async runtime, set before anything spawns on it.
///
/// A debug build keeps every local of a large `async fn` in one poll frame,
/// and the MCP tool dispatcher's frame, nested under the HTTP and bridge
/// layers, passes the 2 MiB that tokio gives a worker by default: the app
/// aborted with a stack overflow on a tool call. 8 MiB is address space a
/// thread reserves, not memory it uses.
fn install_runtime() {
  const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;
  match tokio::runtime::Builder::new_multi_thread()
    .enable_all()
    .thread_stack_size(WORKER_STACK_BYTES)
    .build()
  {
    Ok(runtime) => {
      tauri::async_runtime::set(runtime.handle().clone());
      // Lives as long as the app; Tauri holds only a handle.
      std::mem::forget(runtime);
    }
    Err(e) => eprintln!("Async runtime with larger stacks unavailable, using the default: {e}"),
  }
}

#[doc(hidden)]
pub fn run_with_builder(
  configure_builder: impl FnOnce(tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry>,
) {
  let args: Vec<String> = env::args().collect();
  if args.get(1).is_some_and(|arg| arg == "--mcp-tools") {
    println!("{}", mcp_server::public_tool_list());
    return;
  }
  #[cfg(target_os = "linux")]
  if args.get(1).is_some_and(|arg| arg == sound_player::ARG) {
    std::process::exit(sound_player::run_player());
  }
  install_runtime();
  let startup_url = urls_from_args(args.iter()).into_iter().next();

  if let Some(url) = startup_url.clone() {
    let mut pending = PENDING_URLS.lock().unwrap();
    pending.push(url.clone());
  }

  let log_file_name = app_dirs::app_name();

  // Honor DONUTBROWSER_DATA_ROOT and portable mode: logs go to <root>/logs or
  // <exe dir>/logs instead of the platform default app log dir, so all on-disk
  // state lives under one root rather than leaking onto the host machine.
  let file_log_target = match app_dirs::log_dir_override() {
    Some(path) => Target::new(TargetKind::Folder {
      path,
      file_name: Some(log_file_name.to_string()),
    }),
    None => Target::new(TargetKind::LogDir {
      file_name: Some(log_file_name.to_string()),
    }),
  };

  let builder = configure_builder(tauri::Builder::default());

  let builder = builder.plugin(
    tauri_plugin_log::Builder::new()
      .clear_targets() // Clear default targets to avoid duplicates
      .target(Target::new(TargetKind::Stdout))
      // Each line sent here is an IPC event for the devtools console. The
      // log viewer reads the file, so only warnings and errors are sent.
      .target(
        Target::new(TargetKind::Webview).filter(|metadata| metadata.level() <= log::Level::Warn),
      )
      .target(file_log_target)
      // Keep enough context for customer support without letting a long-running
      // installation accumulate logs without bound.
      .max_file_size(5 * 1024 * 1024)
      .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(10))
      .level(log::LevelFilter::Info)
      // The D-Bus client logs every handshake step at info.
      .level_for("zbus", log::LevelFilter::Warn)
      .level_for("tracing::span", log::LevelFilter::Warn)
      .format(|out, message, record| {
        use chrono::Local;
        let now = Local::now();
        let timestamp = format!(
          "{}.{:03}",
          now.format("%Y-%m-%d %H:%M:%S"),
          now.timestamp_subsec_millis()
        );
        if crate::mcp_secrets::any_held() {
          let message = message.to_string();
          return out.finish(format_args!(
            "[{}][{}][{}] {}",
            timestamp,
            short_log_target(record.target()),
            record.level(),
            crate::mcp_secrets::scrub_text(&message)
          ));
        }
        out.finish(format_args!(
          "[{}][{}][{}] {}",
          timestamp,
          short_log_target(record.target()),
          record.level(),
          message
        ))
      })
      .build(),
  );

  #[cfg(not(feature = "e2e"))]
  let builder = builder.plugin(tauri_plugin_single_instance::init(
    |app_handle, args, _cwd| {
      log::info!(
        "Second launch forwarded args={}",
        args.len().saturating_sub(1)
      );
      if let Some(window) = app_handle.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
        let _ = window.unminimize();
      }

      // A second launch is how the desktop hands a running browser its next
      // link. The shell starts the executable with the target in argv, this
      // callback receives that argv, and the second process exits. The callback
      // used to log the arguments and drop them, so clicking a link did nothing
      // whenever Donut was already open, which is every time after the first.
      for url in urls_from_args(args.iter()) {
        let handle = app_handle.clone();
        tauri::async_runtime::spawn(async move {
          if let Err(e) = handle_url_open(handle, url).await {
            log::error!("Forwarded URL failed err=\"{e}\"");
          }
        });
      }
    },
  ));

  let builder = builder
    .plugin(tauri_plugin_deep_link::init())
    .plugin(tauri_plugin_fs::init())
    .plugin(tauri_plugin_opener::init())
    .plugin(tauri_plugin_shell::init())
    .plugin(tauri_plugin_dialog::init())
    .plugin(tauri_plugin_macos_permissions::init())
    .plugin(tauri_plugin_clipboard_manager::init());

  // A headless E2E session must not post real notifications or write a login
  // item on the machine that runs it.
  #[cfg(not(feature = "e2e"))]
  let builder = builder.plugin(
    tauri_plugin_autostart::Builder::new()
      .app_name(app_dirs::app_name())
      .build(),
  );
  #[cfg(all(not(feature = "e2e"), not(target_os = "macos")))]
  let builder = builder.plugin(tauri_plugin_notification::init());

  #[cfg(not(feature = "e2e"))]
  let builder = builder
    // Persist window size/position across restarts. VISIBLE is excluded
    // because the app hides to tray: restoring visibility would otherwise
    // relaunch with an invisible window after quitting from the tray while
    // hidden. FULLSCREEN is excluded because native fullscreen is disabled
    // (the green button zooms instead) — the maximized flag captures the
    // "filled screen" state, including green-button zoom on macOS.
    .plugin(
      {
        let mut window_state = tauri_plugin_window_state::Builder::default();
        // Keep window geometry with the rest of the relocated state instead of
        // the host's app-config dir. The plugin only lets us name the file, so
        // the name is an absolute path; see `window_state_path_override`.
        if let Some(path) = app_dirs::window_state_path_override() {
          if let Some(parent) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
              log::warn!("Window-state directory create failed err=\"{e}\"");
            }
          }
          window_state = window_state.with_filename(path.to_string_lossy().into_owned());
        }
        window_state
      }
      .with_state_flags(
        tauri_plugin_window_state::StateFlags::all()
            & !tauri_plugin_window_state::StateFlags::VISIBLE
            & !tauri_plugin_window_state::StateFlags::FULLSCREEN
            // Whether the window is decorated is decided per-session by
            // `window_decorations::use_client_side_decorations()`, not by what
            // a previous run saved. Restoring it would put a real titlebar back
            // on top of the one the app draws — or strip both.
            & !tauri_plugin_window_state::StateFlags::DECORATIONS,
      )
      .build(),
    );

  builder.setup(|app| {
      // The home folder carries the OS user name, and this line is in every
      // log someone attaches to an issue.
      let data_dir = app_dirs::data_dir();
      let data_dir = dirs::home_dir()
        .and_then(|home| data_dir.strip_prefix(home).ok())
        .map(|rest| format!("~/{}", rest.display()))
        .unwrap_or_else(|| data_dir.display().to_string());
      log::info!(
        "Donut started version={} os=\"{}\" arch={} pid={} tz={} portable={} data_dir={}",
        env!("BUILD_VERSION"),
        sysinfo::System::long_os_version().unwrap_or_else(|_| std::env::consts::OS.to_string()),
        std::env::consts::ARCH,
        std::process::id(),
        chrono::Local::now().format("%:z"),
        app_dirs::is_portable(),
        data_dir
      );

      // Before an update check can stage a new portable update there.
      #[cfg(target_os = "windows")]
      if let Some(dir) = app_dirs::portable_dir() {
        portable_update::clean_up(dir);
      }

      // Recover ephemeral dir mappings from RAM-backed storage (tmpfs/ramdisk)
      ephemeral_dirs::recover_ephemeral_dirs();

      // Agents' open requests and the profiles held for them survive a restart.
      agent_console::restore();
      system_notification::setup(app.handle());

      // Create the main window programmatically, on the saved theme's colors.
      // On macOS and Windows it is built hidden and unfocused: `main_window`
      // shows it once the page has drawn itself, so the restored size and the
      // first content never flash. Under a headless automation driver it is
      // never shown; the tauri-wd plugin
      // keeps it off the user's screen (on macOS ordered in transparent,
      // click-through and never key, so WebKit keeps rendering), and it never
      // activates the app or steals focus.
      let headless = headless_automation();
      if headless {
        log::info!(
          "Headless automation: the main window is created hidden and never focused"
        );
      }
      // Set through `App`, not the handle, so it lands in tao's own launch
      // state and survives `applicationDidFinishLaunching`; a policy set only
      // through the handle before the event loop starts is written back to
      // Regular at launch, and a Dock tile appears.
      #[cfg(target_os = "macos")]
      if headless {
        app.set_activation_policy(tauri::ActivationPolicy::Accessory);
      }
      let launch_theme = main_window::LaunchTheme::load();
      let shown_at_once = !headless && !main_window::HIDDEN_UNTIL_READY;
      #[allow(unused_variables)]
      let win_builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
        .title("Donut Browser")
        .inner_size(880.0, 500.0)
        .min_inner_size(640.0, 400.0)
        .resizable(true)
        .fullscreen(false)
        .center()
        .focused(shown_at_once)
        .visible(shown_at_once)
        .initialization_script(launch_theme.script());
      let win_builder = match launch_theme.background(None) {
        Some(color) => win_builder.background_color(color),
        None => win_builder,
      };

      #[cfg(feature = "e2e")]
      let win_builder = match e2e_automation_profile_dir() {
          Some(profile_dir) => win_builder
            .data_directory(profile_dir.join("webview"))
            // WKWebView ignores data_directory on macOS. Incognito gives every
            // launched app process a non-persistent data store there, and also
            // prevents WebView2/WebKitGTK caches from escaping the session on
            // the other platforms. Durable app state is still exercised via
            // DONUTBROWSER_DATA_ROOT; only browser-engine storage is ephemeral.
            .incognito(true),
          None => win_builder,
      };

      // The app draws its own titlebar. macOS keeps the native one and makes
      // it transparent; Windows and Linux drop decorations entirely and render
      // their own controls.
      //
      // The traffic lights sit 15pt in from the left and are centred in the
      // header. Left at the default they ride high, and on macOS 26 they also
      // run past the space the header leaves for them.
      //
      // Donut mostly sits behind the browsers it started. The click that brings
      // it forward also presses what is under it, or Launch does nothing.
      #[cfg(target_os = "macos")]
      let win_builder = win_builder
        .accept_first_mouse(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(
          15.0,
          traffic_light_offset().unwrap_or(24.0),
        ));
      #[cfg(target_os = "windows")]
      let win_builder = win_builder.decorations(false);

      // Linux opts out on the one configuration where dropping decorations can
      // make things worse rather than better — see `use_client_side_decorations`.
      #[cfg(target_os = "linux")]
      let win_builder = if window_decorations::use_client_side_decorations() {
        win_builder.decorations(false)
      } else {
        win_builder
      };

      #[allow(unused_variables)]
      let window = win_builder.build().unwrap();
      settings_manager::apply_interface_zoom(&window);
      if !headless {
        main_window::prepare(app.handle(), &window, &launch_theme);
      }

      // Extract icons and metadata for existing extensions that don't have
      // them yet. It reads every extension's files, so it waits for no one.
      tauri::async_runtime::spawn_blocking(|| {
        // Held so an edit or a sync download in the meantime is not written
        // over with the record this pass read.
        let manager = extension_manager::EXTENSION_MANAGER
          .lock()
          .unwrap_or_else(|e| e.into_inner());
        manager.ensure_icons_extracted();
      });

      // System tray so the user can keep the app running after the close
      // dialog's "Minimize" action hides the window. Best-effort: a tray
      // failure (e.g. missing libayatana-appindicator on Linux) must never
      // prevent the app from launching, so we log and continue without it.
      #[cfg(not(feature = "e2e"))]
      {
        if let Err(e) = tray::setup(app.handle()) {
          log::warn!("System tray unavailable err=\"{e}\"");
        }
      }

      // Intercept the window close so the frontend can ask the user whether
      // to minimize or quit. The app exits when `confirm_quit` flips
      // QUIT_CONFIRMED — until then, every CloseRequested is held back.
      {
        let app_handle = app.handle().clone();
        window.on_window_event(move |event| {
          // The app came in front of the browsers, or went behind one.
          if let tauri::WindowEvent::Focused(_) = event {
            live_view::look_again();
          }
          if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            if QUIT_CONFIRMED.load(Ordering::SeqCst) {
              return;
            }
            api.prevent_close();
            if let Err(e) = app_handle.emit("close-confirm-requested", ()) {
              log::warn!("Emit close-confirm-requested failed err=\"{e}\"");
            }
          }
        });
      }

      // Publish the desktop's titlebar button layout to the frontend. Runs
      // here because `setup` is the GTK main thread, which `gtk::Settings`
      // requires.
      //
      // The decorated state is logged alongside it: "my window has no titlebar"
      // and "my window has two titlebars" are both reports that hinge on this
      // one boolean, and it is otherwise invisible after the fact.
      #[cfg(target_os = "linux")]
      {
        log::info!(
          "Linux window decorations server_side={:?}",
          window.is_decorated()
        );

        // tao makes the window visible before it clears the decorations, so it
        // is realized while still framed and the frame extents come out of the
        // size we asked for (a requested 880x500 arrives noticeably smaller).
        //
        // Only correct that on a first run. Once window-state has geometry
        // saved, that geometry is the user's and has already been restored —
        // re-applying the default here would move and resize their window on
        // every launch, and the plugin would then persist the reset.
        // Must resolve through the same helper the plugin was configured with:
        // probing the platform default while the plugin writes elsewhere would
        // read "first run" on every launch and reset the user's window.
        let has_saved_geometry = app_dirs::window_state_path(app.handle())
          .map(|path| path.exists())
          .unwrap_or(false);
        if window_decorations::use_client_side_decorations() && !has_saved_geometry {
          if let Err(e) = window.set_size(tauri::LogicalSize::new(880.0, 500.0)) {
            log::warn!("Window resize after dropping decorations failed err=\"{e}\"");
          }
          if let Err(e) = window.center() {
            log::warn!("Window re-center after dropping decorations failed err=\"{e}\"");
          }
        }
      }
      window_decorations::init(app.handle());

      // Green title-bar button maximizes (zoom) the window rather than
      // entering immersive native fullscreen.
      #[cfg(target_os = "macos")]
      if let Err(e) = window.disable_native_fullscreen() {
        log::warn!("Disabling native fullscreen failed err=\"{e}\"");
      }

      // Set up deep link handler
      let handle = app.handle().clone();

      // Initialize the global event emitter for the events module
      let emitter = std::sync::Arc::new(events::TauriEmitter::new(handle.clone()));
      if let Err(e) = events::set_global_emitter(emitter) {
        log::warn!("Setting the global event emitter failed err=\"{e}\"");
      }
      agent_tasks::init(&handle);
      telegram::init(&handle);
      sync::lease::init(&handle);

      #[cfg(all(windows, not(feature = "e2e")))]
      {
        // For Windows, register all deep links at runtime
        if let Err(e) = app.deep_link().register_all() {
          log::warn!("Deep link registration failed err=\"{e}\"");
        }
      }

      #[cfg(all(target_os = "linux", not(feature = "e2e")))]
      template_link::register_for_appimage(&handle);

      #[cfg(all(target_os = "macos", not(feature = "e2e")))]
      {
        // On macOS, try to register deep links for development builds
        if let Err(e) = app.deep_link().register_all() {
          log::debug!(
            "Note: Deep link registration failed on macOS (this is normal for production): {e}"
          );
        }
      }

      #[cfg(not(feature = "e2e"))]
      {
        app.deep_link().on_open_url({
          let handle = handle.clone();
          move |event| {
            let urls = event.urls();
            log::info!("Deep link received urls={}", urls.len());

            for url in urls {
              let url_string = url.to_string();
              let handle_clone = handle.clone();

              tauri::async_runtime::spawn(async move {
                if let Err(e) = handle_url_open(handle_clone, url_string.clone()).await {
                  log::error!("Deep link failed err=\"{e}\"");
                }
              });
            }
          }
        });
      }

      if let Some(startup_url) = startup_url {
        let handle_clone = handle.clone();
        tauri::async_runtime::spawn(async move {
          if let Err(e) = handle_url_open(handle_clone, startup_url.clone()).await {
            log::error!("Startup URL failed err=\"{e}\"");
          }
        });
      }

      if !e2e_automation_enabled() {
        // Initialize and start background version updater
        let app_handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
          let version_updater = get_version_updater();

          {
            let mut updater_guard = version_updater.lock().await;
            updater_guard.set_app_handle(app_handle);
          }

          {
            let updater_guard = version_updater.lock().await;
            if let Err(e) = updater_guard.start_background_updates().await {
              log::error!("Background version updates failed to start err=\"{e}\"");
            }
          }
        });

        tauri::async_runtime::spawn(async move {
          version_updater::VersionUpdater::run_background_task().await;
        });
      }

      // Always log the remote-control decision so customer logs reveal
      // whether this browser can be driven over MCP: "automation features
      // don't work" is otherwise indistinguishable from "remote control is off".
      {
        let bridge_handle = app.handle().clone();
        let engine_handle = app.handle().clone();

        tauri::async_runtime::spawn(async move {
          mcp_server::McpServer::instance()
            .attach_app_handle(engine_handle)
            .await;
        });

        let settings_mgr = settings_manager::SettingsManager::instance();
        match settings_mgr.load_settings() {
          Ok(settings) => {
            if settings.mcp_remote_enabled {
              // One helper, shared with the sign-in path and the ten-minute
              // reconnect tick, so "when may the bridge open" has exactly one
              // answer. It re-reads the setting itself; the branch here only
              // decides whether to say anything in the log.
              tauri::async_runtime::spawn(async move {
                cloud_auth::ensure_remote_bridge(&bridge_handle).await;
                if !mcp_remote::is_running() {
                  log::info!(
                    "MCP remote control enabled; bridge waits for sign-in"
                  );
                }
              });
            } else {
              log::info!(
                "MCP remote control disabled mcp_remote_enabled=false"
              );
            }
          }
          Err(e) => {
            log::warn!("Reading settings for MCP state failed err=\"{e}\"");
          }
        }
      }

      // Startup work that reads every profile or scans processes runs off the
      // main thread, in its old order: stale PIDs are cleared and the report
      // of an earlier run is written before STARTUP_SCAN_DONE opens (the
      // orphan sweep and every loop that acts on a stored PID wait for it),
      // and profiles move to the latest installed browser before the update
      // check starts.
      {
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
          if let Err(e) = tauri::async_runtime::spawn_blocking(|| {
            clear_stale_browser_pids();
            log::info!("Found from an earlier run {}", process_report::summary());
          })
          .await
          {
            log::error!("Stale browser pid sweep failed err=\"{e}\"");
          }
          let _ = STARTUP_SCAN_DONE.set(());
          discard_stale_ephemeral_dirs().await;

          let bump = handle.clone();
          let moved = tauri::async_runtime::spawn_blocking(move || {
            auto_updater::AutoUpdater::instance().update_profiles_to_latest_installed(&bump)
          })
          .await
          .map_err(|e| e.to_string())
          .and_then(|moved| moved.map_err(|e| e.to_string()));
          match moved {
            Ok(updated) => {
              if !updated.is_empty() {
                log::info!(
                  "Moved profiles to the latest installed browser count={}",
                  updated.len()
                );
              }
            }
            Err(e) => {
              log::error!("Moving profiles to the latest installed browser failed err=\"{e}\"");
            }
          }

          if !e2e_automation_enabled() {
            auto_updater::check_for_updates_with_progress(handle).await;
          }
        });
      }

      // The legacy cleanup touches only the old daemon's entry names, never
      // the login item `autostart` keeps.
      {
        let handle = app.handle().clone();
        tauri::async_runtime::spawn_blocking(move || {
          legacy_autostart::remove();
          autostart::reconcile(&handle);
        });
      }

      // Kill orphaned proxy and VPN worker processes from previous app runs.
      // Since active_proxies is an in-memory map that starts empty, any running
      // donut-proxy workers on disk must be orphans the current app can't track.
      // Without this cleanup, users on Windows accumulate dozens of idle workers
      // (one per profile launch) that the periodic cleanup won't touch because
      // profile-associated workers are deliberately skipped to avoid regressions.
      //
      // Preserves workers whose associated profile still has a running browser
      // process — if the app crashed while a browser was running, its detached
      // browser keeps going and needs the proxy/VPN worker to stay alive.
      tauri::async_runtime::spawn(async move {
        use crate::proxy_storage::{delete_proxy_config, is_process_running, list_proxy_configs};
        use crate::vpn_worker_storage::{delete_vpn_worker_config, list_vpn_worker_configs};

        // After the startup report, which lists these workers.
        STARTUP_SCAN_DONE.wait().await;

        // Build sets of (profile_id, vpn_id) whose browsers are still running
        let profile_manager = crate::profile::ProfileManager::instance();
        let profiles = profile_manager.list_profiles().unwrap_or_default();

        let running_profile_ids: std::collections::HashSet<String> = profiles
          .iter()
          .filter(|p| p.process_id.is_some_and(is_process_running))
          .map(|p| p.id.to_string())
          .collect();

        let running_vpn_ids: std::collections::HashSet<String> = profiles
          .iter()
          .filter(|p| p.process_id.is_some_and(is_process_running))
          .filter_map(|p| p.vpn_id.clone())
          .collect();

        for config in list_proxy_configs() {
          // Prefer the owner identity the worker itself recorded: it pins the
          // browser to one exact process, so a recycled PID cannot make a dead
          // browser look alive and strand this worker for good. Configs written
          // before that field existed fall back to the profile's stored PID,
          // which is all the information those workers have.
          let has_running_browser = if config.browser_pid_start_time.is_some() {
            crate::proxy_storage::browser_owner_is_alive(&config)
          } else {
            config
              .profile_id
              .as_ref()
              .is_some_and(|pid| running_profile_ids.contains(pid))
          };
          if has_running_browser {
            continue;
          }

          if let Some(pid) = config.pid {
            if is_process_running(pid) {
              let _ =
                crate::proxy_runner::stop_proxy_process_because(&config.id, "orphan_at_startup")
                  .await;
              continue;
            }
          }
          delete_proxy_config(&config.id);
        }

        for worker in list_vpn_worker_configs() {
          if running_vpn_ids.contains(&worker.vpn_id) {
            continue;
          }

          if crate::vpn_worker_runner::vpn_worker_alive(&worker) {
            // stop_vpn_worker writes the stop line.
            let _ = crate::vpn_worker_runner::stop_vpn_worker(&worker.id).await;
            continue;
          }
          delete_vpn_worker_config(&worker.id);
        }
      });

      // Handle any pending URLs that were received before the window was ready
      let handle_pending = handle.clone();
      tauri::async_runtime::spawn(async move {
        // Wait a bit for the window to be fully ready
        tokio::time::sleep(tokio::time::Duration::from_millis(1000)).await;

        let pending_urls = {
          let mut pending = PENDING_URLS.lock().unwrap();
          let urls = pending.clone();
          pending.clear();
          urls
        };

        for url in pending_urls {
          if let Err(e) = handle_url_open(handle_pending.clone(), url).await {
            log::error!("Pending URL failed err=\"{e}\"");
          }
        }
      });

      // Expired trash entries are swept at startup and every six hours. Local
      // only, so it runs in every mode, e2e included.
      profile::trash::start_expiry_sweeper();

      // Files staged for an agent's upload are kept until the browser stops.
      crate::agent_uploads::clear_all();
      crate::mcp_transfer::sweep_received();
      tauri::async_runtime::spawn(async {
        // After sign-in and sync settings load, as other startup sync work.
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        crate::mcp_server::McpServer::instance()
          .sweep_scratch_profiles()
          .await;
      });

      // A temporary profile is destroyed when its browser stops. One that
      // outlived a crash has nothing left to stop it, so startup does.
      {
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
          STARTUP_SCAN_DONE.wait().await;
          let swept = profile::ProfileManager::instance().sweep_temporary_profiles(&handle);
          if swept > 0 {
            log::info!("Swept temporary profiles from an earlier run count={swept}");
          }
          // Then the downloads of profiles that are gone.
          let _ = tauri::async_runtime::spawn_blocking(|| {
            crate::download_behavior::sweep_deleted(
              &crate::app_dirs::profiles_dir(),
              &profile::trash::trash_dir(),
            );
          })
          .await;
        });
      }

      if !e2e_automation_enabled() {
        // Start periodic cleanup task for unused binaries.
        tauri::async_runtime::spawn(async move {
          let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(43200));
          loop {
            interval.tick().await;
            if let Some(scheduler) = sync::get_global_scheduler() {
              if scheduler.is_sync_in_progress().await {
                log::debug!("Skipping cleanup: sync is in progress");
                continue;
              }
            }

            let registry =
              crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance();
            if let Err(e) = registry.cleanup_unused_binaries() {
              log::error!("Unused browser binary cleanup failed err=\"{e}\"");
            }
          }
        });

        tauri::async_runtime::spawn(async move {
          let manager = dns_blocklist::BlocklistManager::instance();
          let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(43200));
          interval.tick().await;
          loop {
            interval.tick().await;
            manager.refresh_all_stale().await;
          }
        });

        tauri::async_runtime::spawn(app_auto_updater::run_periodic_checks());

        let app_handle_geoip = app.handle().clone();
        tauri::async_runtime::spawn(async move {
          tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;
          let geoip_downloader = crate::geoip_downloader::GeoIPDownloader::instance();
          match geoip_downloader.check_missing_geoip_database() {
            Ok(true) => {
              let started = std::time::Instant::now();
              let geoip_downloader = GeoIPDownloader::instance();
              match geoip_downloader
                .download_geoip_database(&app_handle_geoip)
                .await
              {
                Ok(_) => log::info!(
                  "GeoIP database downloaded reason=missing elapsed_ms={}",
                  started.elapsed().as_millis()
                ),
                Err(e) => log::error!("GeoIP database download failed reason=missing err=\"{e}\""),
              }
            }
            Ok(false) => {}
            Err(e) => log::error!("GeoIP database check failed err=\"{e}\""),
          }
        });
      }

      // Start proxy cleanup task for dead browser processes
      let app_handle_proxy_cleanup = app.handle().clone();
      tauri::async_runtime::spawn(async move {
        STARTUP_SCAN_DONE.wait().await;
        let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(30));

        loop {
          interval.tick().await;

          match crate::proxy_manager::PROXY_MANAGER
            .cleanup_dead_proxies(app_handle_proxy_cleanup.clone())
            .await
          {
            Ok(dead_pids) => {
              PROXY_CLEANUP.succeeded();
              if !dead_pids.is_empty() {
                log::info!("Stopped proxies of exited browsers browser_pids={dead_pids:?}");
              }
            }
            Err(e) => PROXY_CLEANUP.failed(e),
          }
        }
      });

      // Periodically broadcast browser running status to the frontend.
      // When no profiles have stored PIDs (nothing was ever launched this
      // session), we use a long interval (30s) to avoid burning CPU on
      // full process-table scans via sysinfo. Once any profile is running
      // we switch to the fast interval (5s) for responsive UI updates.
      let app_handle_status = app.handle().clone();
      tauri::async_runtime::spawn(async move {
        // A PID from an earlier run must not read as a browser that just exited.
        STARTUP_SCAN_DONE.wait().await;
        const FAST_INTERVAL_SECS: u64 = 5;
        const IDLE_INTERVAL_SECS: u64 = 30;

        let mut interval =
          tokio::time::interval(tokio::time::Duration::from_secs(FAST_INTERVAL_SECS));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_running_states: std::collections::HashMap<String, bool> =
          std::collections::HashMap::new();
        let mut current_interval_secs = FAST_INTERVAL_SECS;

        loop {
          // A launch ends the idle wait, so a browser is watched at the fast
          // interval from its start.
          tokio::select! {
            _ = interval.tick() => {}
            _ = crate::browser_runner::BROWSER_STARTED.notified() => {}
          }

          let runner = crate::browser_runner::BrowserRunner::instance();
          let profiles = match runner.profile_manager.list_profiles() {
            Ok(p) => p,
            Err(e) => {
              STATUS_CHECK.failed(format!("list profiles: {e}"));
              continue;
            }
          };

          // If no profile has a stored PID and we have no previously-known
          // running states, there's nothing to check — skip the expensive
          // process scan entirely.
          let any_has_pid = profiles.iter().any(|p| p.process_id.is_some());
          let any_was_running = last_running_states.values().any(|&v| v);

          if !any_has_pid && !any_was_running {
            // Switch to the idle interval to reduce CPU
            if current_interval_secs != IDLE_INTERVAL_SECS {
              current_interval_secs = IDLE_INTERVAL_SECS;
              interval =
                tokio::time::interval(tokio::time::Duration::from_secs(IDLE_INTERVAL_SECS));
              interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            }
            continue;
          }

          // At least one profile might be running — use the fast interval
          if current_interval_secs != FAST_INTERVAL_SECS {
            current_interval_secs = FAST_INTERVAL_SECS;
            interval = tokio::time::interval(tokio::time::Duration::from_secs(FAST_INTERVAL_SECS));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
          }

          // Only walk profiles that either have a stored PID or that we last
          // saw as running — for users with hundreds of idle profiles this
          // turns an O(N) sysinfo scan into an O(running) scan. The Rust
          // launch path always emits profile-running-changed when a profile
          // STARTS, so newly-running profiles still get tracked here.
          let profiles_to_check: Vec<_> = profiles
            .into_iter()
            .filter(|p| {
              p.process_id.is_some()
                || last_running_states
                  .get(&p.id.to_string())
                  .copied()
                  .unwrap_or(false)
            })
            .collect();

          let mut status_error = None;
          for profile in profiles_to_check {
            let had_pid = profile.process_id.is_some();
            // Check browser status and track changes
            match runner
              .check_browser_status(app_handle_status.clone(), &profile)
              .await
            {
              Ok(is_running) => {
                let profile_id = profile.id.to_string();
                let last_state = last_running_states
                  .get(&profile_id)
                  .copied()
                  .unwrap_or(false);

                // Emit when the running state changed, or when we still had a
                // stored PID but the browser is gone — the launch path sets the
                // frontend to "running" immediately, and a missed transition
                // here leaves the stop button stuck.
                let should_emit =
                  last_state != is_running || (!is_running && had_pid);

                if should_emit {
                  // A Stop seals its own quit and a launch makes the profile
                  // run again; this exit is handled once neither is under way.
                  let _launch_guard = if is_running {
                    None
                  } else {
                    let Some(guard) =
                      crate::browser_runner::try_lock_profile_launch(&profile_id).await
                    else {
                      continue;
                    };
                    if runner
                      .check_browser_status(app_handle_status.clone(), &profile)
                      .await
                      .unwrap_or(false)
                    {
                      continue;
                    }
                    Some(guard)
                  };
                  log::debug!(
                    "Browser running state changed profile={profile_id} running={is_running} was={last_state}"
                  );

                  #[derive(serde::Serialize)]
                  struct RunningChangedPayload {
                    id: String,
                    is_running: bool,
                  }

                  let payload = RunningChangedPayload {
                    id: profile_id.clone(),
                    is_running,
                  };

                  if let Err(e) = events::emit("profile-running-changed", &payload) {
                    log::warn!("Emit profile-running-changed failed err=\"{e}\"");
                  }

                  // Re-encrypt password-protected profiles when the browser
                  // exits naturally (user closing the window) — the explicit
                  // kill path in browser_runner.rs handles app-driven stops.
                  // Must run BEFORE `mark_profile_stopped` because that
                  // releases any queued sync run, and a sync that picks up
                  // the on-disk dir before re-encryption finishes uploads
                  // the previous snapshot (issue: encrypted profiles not
                  // syncing fresh data).
                  if !is_running && profile.password_protected {
                    crate::profile::password::complete_after_quit_and_wait(&profile)
                      .await;
                  }

                  // Clear-on-close for natural exits (user closed the window).
                  // The explicit kill path in browser_runner.rs handles
                  // app-driven stops. Must also run before
                  // `mark_profile_stopped` so a queued sync sees the cleared
                  // dir rather than re-uploading the wiped browsing data.
                  if !is_running {
                    crate::profile::clear_on_close::clear_profile_browsing_data(&profile)
                      .await;
                    crate::site_storage::check_after_exit(profile.clone());
                    if let Some(pid) = profile.process_id {
                      crate::proxy_manager::PROXY_MANAGER
                        .stop_worker_of_exited_browser(pid)
                        .await;
                    }
                  }

                  // Notify sync scheduler of running state changes
                  if let Some(scheduler) = sync::get_global_scheduler() {
                    if is_running {
                      scheduler.mark_profile_running(&profile_id).await;
                    } else {
                      // Sync was queued at launch; mark_profile_stopped triggers it
                      scheduler.mark_profile_stopped(&profile_id).await;
                    }
                  }

                  // Release the cloud team lock when the browser exits naturally
                  // (window closed by the user). The explicit kill path in
                  // browser_runner.rs already releases it, but this branch did
                  // not — leaking the lock, which the 30s heartbeat then renews
                  // indefinitely. No-op for non-sync/non-paid
                  // profiles thanks to the guards inside the helper.
                  if !is_running {
                    crate::team_lock::release_team_lock_if_needed(&profile).await;
                  }

                  last_running_states.insert(profile_id, is_running);
                } else {
                  // Update the state even if unchanged to ensure we have it tracked
                  last_running_states.insert(profile_id, is_running);
                }
              }
              Err(e) => {
                status_error = Some(format!("profile={} {e}", profile.id));
                continue;
              }
            }
          }
          match status_error {
            Some(e) => STATUS_CHECK.failed(e),
            None => STATUS_CHECK.succeeded(),
          }
        }
      });

      // Nodecar warm-up is now triggered from the frontend to allow UI blocking overlay

      // Start API server if enabled in settings
      let app_handle_api = app.handle().clone();
      tauri::async_runtime::spawn(async move {
        match crate::settings_manager::get_app_settings(app_handle_api.clone()).await {
          Ok(settings) => {
            if settings.api_enabled {
              match crate::api_server::start_api_server_internal(settings.api_port, &app_handle_api)
                .await
              {
                Ok(port) => {
                  log::info!("API server started port={port}");
                  // Emit success toast to frontend
                  if let Err(e) = events::emit(
                    "show-toast",
                    crate::api_server::ToastPayload {
                      message: "API server started successfully".to_string(),
                      variant: "success".to_string(),
                      title: "Local API Started".to_string(),
                      description: Some(format!("API server running on port {port}")),
                    },
                  ) {
                    log::error!("Emit API start toast failed err=\"{e}\"");
                  }
                }
                Err(e) => {
                  log::error!("API server start failed port={} err=\"{e}\"", settings.api_port);
                  // Emit error toast to frontend
                  if let Err(toast_err) = events::emit(
                    "show-toast",
                    crate::api_server::ToastPayload {
                      message: "Failed to start API server".to_string(),
                      variant: "error".to_string(),
                      title: "Failed to Start Local API".to_string(),
                      description: Some(format!("Error: {e}")),
                    },
                  ) {
                    log::error!("Emit API error toast failed err=\"{toast_err}\"");
                  }
                }
              }
            }
          }
          Err(e) => {
            log::error!("Reading settings for API startup failed err=\"{e}\"");
          }
        }
      });

      // Start sync subscription and scheduler if configured
      let app_handle_sync = app.handle().clone();
      tauri::async_runtime::spawn(async move {
        STARTUP_SCAN_DONE.wait().await;
        sync::start_pipeline(app_handle_sync).await;
      });

      tauri::async_runtime::spawn(cookie_bot_exit::run_checks());
      // Launches wait briefly for the first look at remote work done while
      // the app was shut; the session stream's connect ends that wait.
      remote_handoff::begin_startup_check();

      // Start cloud auth background refresh loop
      let app_handle_cloud = app.handle().clone();
      tauri::async_runtime::spawn(async move {
        // On startup, refresh sync token, proxy config, and wayfern token in
        // PARALLEL. Previously they were awaited sequentially, so the wayfern
        // token request didn't even start until the earlier two API calls had
        // finished. Wayfern launch can race with this task — a few seconds of
        // serialized API calls translates directly into a slow first launch
        // because launch_wayfern blocks waiting for the token to land.
        // api_call_with_retry handles 401/refresh internally — no direct
        // refresh_access_token call needed.
        if cloud_auth::CLOUD_AUTH.is_logged_in().await {
          // Both calls log their failures through cloud_auth's streaks.
          let sync_token_fut = async {
            let _ = cloud_auth::CLOUD_AUTH.get_or_refresh_sync_token().await;
          };
          let proxy_fut = async {
            cloud_auth::CLOUD_AUTH.sync_cloud_proxy().await;
          };
          let wayfern_fut = async {
            let _ = cloud_auth::CLOUD_AUTH.request_wayfern_token().await;
          };
          tokio::join!(sync_token_fut, proxy_fut, wayfern_fut);

          // Subscribe to remote-session transitions. Started here rather than
          // unconditionally because a signed-out desktop has nothing to stream
          // and would only be refused on a loop; the frontend starts it again
          // through `start_remote_session_events` once the user signs in.
          remote_session::start_session_events(app_handle_cloud.clone());

          // A session that finished while this machine was shut, or whose pull
          // ran out of retries offline, leaves a profile blocked from launching
          // with its work still in cloud storage. Signing in is the first moment
          // that pull can succeed, so it is where it is retried.
          remote_handoff::resume_pending_pulls(&app_handle_cloud);

          tauri::async_runtime::spawn(cookie_bot::report_enrolled_profiles());
        } else {
          remote_handoff::finish_startup_check();
        }
        cloud_auth::CloudAuthManager::start_sync_token_refresh_loop(app_handle_cloud).await;
      });

      Ok(())
    })
    .invoke_handler(team_roles::guarded(tauri::generate_handler![
      confirm_quit,
      hide_to_tray,
      tray::update_tray_menu,
      autostart::take_reopen_profiles,
      get_supported_browsers,
      is_browser_supported_on_platform,
      download_browser,
      cancel_download,
      delete_profile,
      list_trashed_profiles,
      restore_trashed_profile,
      purge_trashed_profile,
      empty_trash,
      entity_trash::trash_entity,
      entity_trash::trash_entities,
      entity_trash::list_trashed_entities,
      entity_trash::restore_trashed_entity,
      entity_trash::purge_trashed_entity,
      clone_profile,
      check_browser_exists,
      create_browser_profile_new,
      list_browser_profiles,
      profile::unreadable::list_unreadable_profiles,
      profile::unreadable::open_profiles_directory,
      launch_browser_profile,
      browser_runner::cancel_profile_launch,
      fetch_browser_versions_with_count,
      fetch_browser_versions_cached_first,
      fetch_browser_versions_with_count_cached_first,
      get_downloaded_browser_versions,
      get_all_tags,
      get_browser_release_types,
      update_profile_proxy,
      update_profile_vpn,
      update_profile_tags,
      update_profile_note,
      update_profile_clear_on_close,
      download_behavior::set_profile_save_downloads,
      update_profile_launch_hook,
      update_profile_window_color,
      update_profile_proxy_bypass_rules,
      update_profile_dns_blocklist,
      update_profile_dns_server,
      update_profile_start_urls,
      bulk_update_profiles,
      profile::activity::get_profile_activity,
      profile_dns::describe_dns_server,
      profile_statuses::list_profile_statuses,
      profile_statuses::create_profile_status,
      profile_statuses::update_profile_status,
      profile_statuses::delete_profile_status,
      profile_statuses::set_profiles_status,
      profile_templates::list_profile_templates,
      profile_templates::create_profile_template,
      profile_templates::update_profile_template,
      profile_templates::delete_profile_template,
      profile_templates::save_profile_template_from_profile,
      profile_templates::bulk_create_profiles,
      profile_templates::cancel_bulk_create_profiles,
      profile_table::open_profile_table,
      profile_table::preview_profile_table,
      profile_table::import_profile_table,
      profile_table::cancel_profile_table_import,
      profile_table::save_profile_table_rest,
      profile_table::save_sample_profile_table,
      profile_table::close_profile_table,
      totp::generate_totp_code,
      profile_totp::list_profile_totp,
      profile_totp::add_profile_totp,
      profile_totp::delete_profile_totp,
      profile_totp::get_profile_totp_codes,
      proxy_rotation::set_proxy_rotation_url,
      proxy_rotation::rotate_proxy_ip,
      proxy_rotation::rotate_proxy_ips,
      check_browser_status,
      kill_browser_profile,
      browser_runner::get_profile_debug_endpoint,
      network_capture::start_network_capture,
      network_capture::stop_network_capture,
      network_capture::list_network_requests,
      network_capture::get_network_request,
      rename_profile,
      get_app_settings,
      settings_manager::set_interface_zoom,
      settings_manager::get_profiles_view,
      settings_manager::set_profiles_view,
      settings_manager::set_profiles_tile_size,
      main_window::main_window_ready,
      app_icon::set_app_icon_state,
      system_notification::get_notification_permission,
      system_notification::request_notification_permission,
      system_notification::show_system_notification,
      system_notification::clear_system_notification,
      system_notification::open_notification_settings,
      save_app_settings,
      read_log_files,
      log_viewer::read_app_log,
      open_log_directory,
      get_table_preferences,
      save_table_preferences,
      get_system_language,
      get_system_info,
      sound_player::play_interface_sound,
      dismiss_window_resize_warning,
      get_window_resize_warning_dismissed,
      get_onboarding_completed,
      complete_onboarding,
      get_tips_state,
      mark_tip_seen,
      show_inline_tip,
      release_inline_tip,
      note_tip_feature_used,
      set_tips_auto_show,
      observe_cloud_plan,
      clear_all_version_cache_and_refetch,
      is_default_browser,
      open_url_with_profile,
      set_as_default_browser,
      trigger_manual_version_update,
      get_version_update_status,
      check_for_browser_updates,
      dismiss_update_notification,
      complete_browser_update_with_auto_update,
      check_for_app_updates,
      check_for_app_updates_manual,
      download_and_prepare_app_update,
      restart_application,
      whats_new::take_whats_new,
      detect_existing_profiles,
      import_browser_profiles,
      cancel_profile_import,
      scan_folder_for_profiles,
      scan_profile_archive,
      cleanup_profile_import_scratch,
      check_missing_binaries,
      check_missing_geoip_database,
      ensure_all_binaries_exist,
      ensure_active_browsers_downloaded,
      create_stored_proxy,
      get_stored_proxies,
      update_stored_proxy,
      delete_stored_proxy,
      check_proxy_validity,
      get_cached_proxy_check,
      get_proxy_check_history,
      export_proxies,
      import_proxies_json,
      parse_txt_proxies,
      import_proxies_from_parsed,
      update_wayfern_config,
      generate_sample_fingerprint,
      wayfern_manager::get_wayfern_screen_options,
      wayfern_manager::update_browser_for_agent,
      wayfern_manager::download_current_wayfern,
      wayfern_manager::release_wayfern_screen_helper,
      get_profile_fingerprint,
      get_profile_groups,
      get_groups_with_profile_counts,
      create_profile_group,
      update_profile_group,
      assign_profiles_to_group,
      group_suggestions::suggest_groups,
      group_suggestions::get_word_table,
      get_group_bookmarks,
      set_group_bookmarks,
      group_bookmarks::get_shared_bookmarks,
      group_bookmarks::set_shared_bookmarks,
      bookmark_import::read_bookmarks_file,
      apply_group_bookmarks_to_profile,
      delete_selected_profiles,
      plan_proxy_distribution,
      distribute_proxies_to_profiles,
      list_extensions,
      get_extension_icon,
      add_extension,
      add_unpacked_extension,
      fetch_extension_from_url,
      extension_updates::check_extension_updates,
      extension_updates::update_extension_from_store,
      profile_previews::capture_profile_preview,
      live_view::open_live_pictures,
      live_view::watch_live_pictures,
      live_view::live_pictures_drawn,
      live_view::live_view_input,
      live_view::get_live_picture_settings,
      live_view::set_live_pictures_shown,
      live_view::set_profile_picture_hidden,
      update_extension,
      update_extension_from_path,
      delete_extension,
      list_extension_groups,
      create_extension_group,
      update_extension_group,
      delete_extension_group,
      add_extension_to_group,
      remove_extension_from_group,
      assign_extension_group_to_profile,
      get_extension_group_for_profile,
      is_geoip_database_available,
      download_geoip_database,
      start_api_server,
      stop_api_server,
      get_api_server_status,
      check_integration_connection,
      get_all_traffic_snapshots,
      get_profile_traffic_snapshot,
      clear_all_traffic_stats,
      clear_profile_traffic_stats,
      get_traffic_stats_for_period,
      fingerprint_consistency::match_profile_fingerprint_to_exit,
      launch_gate::get_profile_pre_launch_checks,
      wayfern_persona::get_profile_persona,
      recorder::start_recipe_recording,
      recorder::stop_recipe_recording,
      recorder::get_recipe_recording,
      profile::portable::export_profile,
      profile::portable::preview_profile_archive,
      profile::portable::import_profile_archive,
      launch_gate::ack_launch_gate,
      window_decorations::get_window_decoration_layout,
      validate_vless_uri,
      get_sync_settings,
      save_sync_settings,
      check_sync_server_connection,
      sync::account_server::get_sync_source,
      sync::account_server::set_sync_source,
      sync::account_server::set_account_sync_server,
      sync::health::get_sync_health,
      set_profile_sync_mode,
      cancel_profile_sync,
      request_profile_sync,
      set_proxy_sync_enabled,
      set_group_sync_enabled,
      is_proxy_in_use_by_synced_profile,
      is_group_in_use_by_synced_profile,
      set_vpn_sync_enabled,
      is_vpn_in_use_by_synced_profile,
      set_extension_sync_enabled,
      set_extension_group_sync_enabled,
      get_unsynced_entity_counts,
      enable_sync_for_all_entities,
      set_e2e_password,
      check_has_e2e_password,
      verify_e2e_password,
      delete_e2e_password,
      rollover_encryption_for_all_entities,
      read_profile_cookies,
      get_profile_cookie_stats,
      copy_profile_cookies,
      analyze_pasted_cookies,
      import_pasted_cookies,
      export_profile_cookies,
      check_wayfern_terms_accepted,
      check_wayfern_downloaded,
      accept_wayfern_terms,
      get_commercial_trial_status,
      acknowledge_trial_expiration,
      has_acknowledged_trial_expiration,
      list_mcp_agents,
      add_mcp_to_agent,
      remove_mcp_from_agent,
      set_mcp_toolsets,
      local_storage::get_profile_local_storage_stats,
      site_storage::get_profile_site_storage,
      site_storage::repair_profile_site_storage,
      site_storage::delete_profile_site_storage_backup,
      local_storage::export_profile_storage_state,
      local_storage::import_profile_storage_state,
      agent_schedules::list_agent_schedules,
      agent_schedules::create_agent_schedule,
      agent_schedules::update_agent_schedule,
      agent_schedules::delete_agent_schedule,
      agent_schedules::run_agent_schedule_now,
      agent_schedules::list_agent_schedule_runs,
      agent_schedules::test_agent_schedule_notice,
      agent_tasks::get_agent_credits,
      agent_tasks::start_agent_batch,
      agent_tasks::list_agent_batches,
      agent_tasks::get_agent_task_steps,
      agent_tasks::control_agent_task,
      agent_tasks::answer_agent_approval,
      agent_tasks::stop_agent_batch,
      agent_tasks::retry_agent_batch,
      agent_tasks::dismiss_agent_batch,
      agent_tasks::list_agent_routines,
      agent_tasks::create_agent_routine,
      agent_tasks::update_agent_routine,
      agent_tasks::delete_agent_routine,
      agent_tasks::list_agent_routine_runs,
      agent_tasks::run_agent_routine,
      agent_tasks::chat::list_agent_chats,
      agent_tasks::chat::get_agent_chat,
      agent_tasks::chat::create_agent_chat,
      agent_tasks::chat::send_agent_chat_message,
      agent_tasks::chat::control_agent_chat,
      agent_tasks::web::get_web_tasks,
      access::api_request::get_local_api_request,
      access::api_request::answer_local_api_request,
      access::codes::enter_access_code,
      access::callers::get_mcp_access,
      access::callers::forget_mcp_access,
      access::plans::list_foreign_plans,
      access::plans::answer_foreign_plan,
      agent_tasks::web::forget_web_browser,
      agent_tasks::chat::answer_agent_chat_approval,
      agent_tasks::chat::delete_agent_chat,
      agent_tasks::chat_sync::get_agent_chat_sync,
      agent_tasks::chat_sync::watch_agent_chats,
      agent_tasks::chat_sync::erase_synced_agent_chats,
      agent_tasks::chat_sync::show_new_access_code,
      agent_tasks::host::answer_agent_chat_host_call,
      agent_tasks::inbox::list_agent_inbox,
      agent_tasks::memory::get_agent_profile_memory,
      agent_tasks::memory::save_agent_memory_note,
      agent_tasks::memory::delete_agent_memory_note,
      agent_tasks::memory::set_agent_history_use,
      agent_tasks::memory::get_agent_profile_sites,
      agent_tasks::options::get_agent_action_usage,
      agent_tasks::output::get_agent_routine_table,
      agent_tasks::output::export_agent_routine_table,
      agent_tasks::output::export_agent_batch,
      agent_tasks::playbooks::list_agent_playbooks,
      agent_tasks::playbooks::create_agent_playbook,
      agent_tasks::playbooks::update_agent_playbook,
      agent_tasks::playbooks::delete_agent_playbook,
      agent_tasks::templates::list_agent_templates,
      agent_tasks::templates::create_agent_template,
      agent_tasks::templates::update_agent_template,
      agent_tasks::templates::delete_agent_template,
      agent_tasks::templates::share_agent_template,
      template_link::take_template_link,
      agent_tasks::integrations::set_agent_routine_hook,
      agent_tasks::integrations::delete_agent_routine_hook,
      agent_tasks::integrations::list_agent_subscriptions,
      agent_tasks::integrations::create_agent_subscription,
      agent_tasks::integrations::test_agent_subscription,
      agent_tasks::integrations::delete_agent_subscription,
      start_mcp_remote_bridge,
      stop_mcp_remote_bridge,
      get_mcp_remote_status,
      get_remote_control_entitlement,
      get_mcp_remote_credential,
      rotate_mcp_remote_credential,
      forget_mcp_remote_credential,
      refresh_mcp_agents,
      wayfern_manager::get_profile_creation_allowance,
      // VPN commands
      import_vpn_config,
      list_vpn_configs,
      get_vpn_config,
      delete_vpn_config,
      create_vpn_config_manual,
      update_vpn_config,
      get_vpn_config_fields,
      check_vpn_validity,
      connect_vpn,
      disconnect_vpn,
      get_vpn_status,
      list_active_vpn_connections,
      // Cloud auth commands
      cloud_auth::cloud_exchange_device_code,
      cloud_auth::cloud_get_user,
      cloud_auth::cloud_refresh_profile,
      cloud_auth::cloud_logout,
      cloud_auth::cloud_get_proxy_usage,
      cloud_auth::cloud_get_countries,
      cloud_auth::create_cloud_location_proxy,
      cloud_auth::restart_sync_service,
      cloud_auth::cloud_get_wayfern_token,
      cloud_auth::cloud_refresh_wayfern_token,
      // Team lock commands
      team_lock::get_team_locks,
      team_lock::get_team_lock_status,
      profile_requests::get_profile_requests,
      profile_requests::request_profile,
      profile_requests::cancel_profile_request,
      profile_requests::answer_profile_request,
      sync::lease::take_over_profile_lease,
      // Synchronizer commands
      synchronizer::start_sync_session,
      synchronizer::stop_sync_session,
      synchronizer::remove_sync_follower,
      synchronizer::get_sync_sessions,
      synchronizer::set_sync_session_paused,
      synchronizer::set_sync_follower_held,
      synchronizer::arrange_sync_windows,
      // DNS blocklist commands
      dns_blocklist::get_dns_blocklist_cache_status,
      dns_blocklist::refresh_dns_blocklists,
      dns_blocklist::get_custom_dns_config,
      dns_blocklist::set_custom_dns_config,
      dns_blocklist::import_custom_dns_rules,
      translation::get_translation_state,
      translation::set_translation_settings,
      translation::set_translation_texts,
      translation::download_translation_language,
      translation::remove_translation_language,
      dns_blocklist::export_custom_dns_rules,
      // Remote session commands
      list_remote_sessions,
      get_remote_session,
      stop_remote_session,
      get_remote_handoff_states,
      start_remote_session_events,
      stop_remote_session_events,
      get_remote_session_events_status,
      remote_session::start_profile_remote_session,
      // Cookie bot commands
      get_cookie_bot_schedules,
      get_cookie_bot_schedule,
      save_cookie_bot_schedule,
      delete_cookie_bot_schedule,
      check_cookie_bot_conflicts,
      get_cookie_bot_runs,
      run_cookie_bot_now,
      cancel_cookie_bot_run,
      get_cookie_bot_presets,
      get_remote_hours_quota,
      cloud_profiles::get_cloud_profiles,
      cloud_profiles::quote_cloud_profiles,
      cloud_profiles::start_cloud_profiles,
      cloud_profiles::get_cloud_profile_size,
      credits::get_credits,
      credits::are_credits_offered,
      credits::get_credit_usage,
      credits::get_credit_history,
      get_cookie_bot_usage,
      // Defined in `cookie_bot.rs` rather than here because they carry no local
      // precondition — there is no profile to look up and no `bot_precondition`
      // to apply. Unregistered they are unreachable, and the saved-list tab
      // fails at runtime with "command not found" rather than at build time.
      cookie_bot::estimate_cookie_bot,
      cookie_bot::get_cookie_bot_progress,
      cookie_bot::get_cookie_bot_user_templates,
      cookie_bot::create_cookie_bot_user_template,
      cookie_bot::update_cookie_bot_user_template,
      cookie_bot::delete_cookie_bot_user_template,
      feedback::send_feedback,
      feedback::preview_feedback_logs,
      recipes::get_agent_recipes,
      recipes::create_agent_recipe,
      recipes::update_agent_recipe,
      recipes::delete_agent_recipe,
      recipes::run_agent_recipe_now,
      agent_console::get_agent_console,
      agent_console::answer_agent_request,
      agent_console::dismiss_agent_request,
      agent_console::send_agent_note,
      agent_console::take_over_profile,
      agent_console::hand_back_profile,
      agent_console::set_agents_paused,
      agent_console::allow_agent_approvals,
      agent_console::clear_agent_activity,
      agent_console::show_profile_window,
      telegram::get_telegram,
      telegram::set_telegram_texts,
      telegram::connect_telegram,
      telegram::disconnect_telegram,
      telegram::start_telegram_pairing,
      telegram::unpair_telegram,
      telegram::send_telegram_test,
      telegram::set_telegram_options,
      telegram::dismiss_telegram_warning,
      // Profile password commands
      set_profile_password,
      change_profile_password,
      remove_profile_password,
      verify_profile_password,
      unlock_profile,
      lock_profile,
      is_profile_locked,
      ephemeral_dirs::get_ephemeral_storage_status,
      sync::restore_points::list_restore_points,
      sync::restore_points::create_restore_point,
      sync::restore_points::delete_restore_point,
      sync::restore_points::restore_restore_point,
      team_activity::list_team_activity,
      team_activity::export_team_activity_csv,
      team_members::list_team_members,
      team_members::set_team_member_access,
      team_members::set_team_member_rules,
      team_rules::get_team_rights,
    ]))
    .build(tauri::generate_context!())
    .expect("error while building tauri application")
    .run(|_app_handle, _event| {
      // Drop the session stream before the runtime goes away, so a shutdown
      // never waits out a reconnect backoff that is about to be pointless.
      if let tauri::RunEvent::Exit = _event {
        // The steps below run on the main thread and can take seconds (a RAM
        // disk detach, the team-lock release). Quit from the menu or Cmd+Q
        // lands here directly, so the window goes first and nothing on screen
        // looks frozen.
        for window in _app_handle.webview_windows().into_values() {
          let _ = window.hide();
        }
        // Before the running profiles are remembered: it closes the hidden
        // browsers of routines.
        tauri::async_runtime::block_on(agent_tasks::shutdown());
        // After the tasks: their questions close with them.
        tauri::async_runtime::block_on(telegram::shutdown());
        autostart::remember_running_profiles();
        crate::profile::activity::close_all();
        remote_session::stop_session_events();
        // Same reasoning for the remote-control bridge, plus one of its own:
        // one account holds one bridge at a time, so an instance that exits
        // without hanging up delays the account's next machine.
        mcp_remote::stop(None);
        tauri::async_runtime::block_on(discard_stale_ephemeral_dirs());
        ephemeral_dirs::detach_unused_ram_disk();
        wayfern_manager::release_screen_helper_at_exit();
        log::info!("Donut exiting {}", process_report::summary());
        tauri::async_runtime::block_on(
          team_lock::PROFILE_LOCK.release_all_held_within(team_lock::SHUTDOWN_RELEASE_TIMEOUT),
        );
      }

      #[cfg(target_os = "macos")]
      if let tauri::RunEvent::Reopen { .. } = _event {
        if !headless_automation() {
          if let Some(window) = _app_handle.get_webview_window("main") {
            let _ = window.show();
            let _ = window.set_focus();
            let _ = window.unminimize();
          }
        }
      }
    });
}

#[cfg(test)]
mod tests {
  use std::fs;

  #[test]
  fn log_targets_drop_what_every_line_repeats() {
    assert_eq!(
      super::short_log_target("donutbrowser_lib::sync::scheduler"),
      "sync::scheduler"
    );
    assert_eq!(super::short_log_target("donutbrowser_lib"), "app");
    assert_eq!(
      super::short_log_target("webview::http://tauri.localhost/_next/static/chunks/app.js:1:2"),
      "webview"
    );
    assert_eq!(super::short_log_target("donut_proxy"), "donut_proxy");
  }

  #[test]
  fn only_a_pid_whose_browser_is_gone_is_stale() {
    let profile = |process_id: Option<u32>| super::profile::BrowserProfile {
      id: uuid::Uuid::new_v4(),
      process_id,
      ..Default::default()
    };
    let stale = super::with_stale_pid(
      vec![profile(Some(10)), profile(Some(20)), profile(None)],
      |pid| pid == 20,
    );
    let pids: Vec<_> = stale.iter().map(|p| p.process_id).collect();
    assert_eq!(pids, [Some(10)]);
  }

  #[test]
  fn a_command_line_yields_the_links_and_files_it_carries() {
    let exe = "C:/Program Files/Donut Browser/donutbrowser.exe".to_string();

    // The executable's own path leads every command line and is not a target,
    // even on a machine where that path happens to exist.
    assert!(super::urls_from_args([&exe]).is_empty());

    let link = "https://example.com/a?b=c".to_string();
    let insecure = "http://example.com".to_string();
    assert_eq!(
      super::urls_from_args([&exe, &link, &insecure]),
      vec![link.clone(), insecure]
    );

    // Flags and stray words are not links. The old filter took anything
    // starting with "http", which is looser than it looks.
    let flag = "--headless".to_string();
    let near_miss = "httpsomething".to_string();
    assert_eq!(
      super::urls_from_args([&exe, &flag, &near_miss]),
      Vec::<String>::new()
    );

    // A path that is not there is ignored rather than guessed at.
    let missing = "C:/no/such/page.html".to_string();
    assert!(super::urls_from_args([&exe, &missing]).is_empty());

    // Explorer hands a browser a bare path, not a URL, because the registered
    // command passes `%1` straight through. Turning it into a `file://` URL
    // here is what makes the .html association in `default_browser.rs` a real
    // claim rather than an empty one.
    let directory = tempfile::tempdir().expect("temp dir");
    let page = directory.path().join("page.html");
    fs::write(&page, "<html></html>").expect("write the page");
    let page_arg = page.to_string_lossy().to_string();

    let found = super::urls_from_args([&exe, &page_arg]);
    assert_eq!(found.len(), 1, "the file should have produced one URL");
    assert!(
      found[0].starts_with("file:///"),
      "expected a file URL, got {}",
      found[0]
    );
    assert!(
      found[0].ends_with("page.html"),
      "expected the page's own name, got {}",
      found[0]
    );
  }

  #[test]
  fn the_display_prefix_matches_what_the_server_shows() {
    // `dmk_` plus eight characters, matching what the account page shows, so
    // the account page and the desktop name one key the same way.
    assert_eq!(
      super::mcp_key_display_prefix("dmk_abcdefghijklmnopqrstuvwxyz"),
      "dmk_abcdefgh"
    );
    // Never longer than the key: a truncated file must not panic the screen.
    assert_eq!(super::mcp_key_display_prefix("dmk_ab"), "dmk_ab");
  }

  #[test]
  fn the_key_label_names_this_machine_and_fits_the_servers_cap() {
    let label = super::mcp_remote_key_label();
    assert!(label.starts_with("Donut Browser on "), "{label}");
    assert!(label.chars().count() <= 80, "{label}");
    assert!(label.len() > "Donut Browser on ".len(), "{label}");
  }

  #[test]
  fn only_the_cap_refusal_triggers_a_retire_and_retry() {
    assert!(super::is_mcp_key_limit(&super::backend_error(
      "MCP_REMOTE_KEY_LIMIT"
    )));
    assert!(!super::is_mcp_key_limit(&super::backend_error(
      "MCP_REMOTE_KEY_UNAVAILABLE"
    )));
    assert!(!super::is_mcp_key_limit(&super::backend_error_with_detail(
      "MCP_REMOTE_KEY_UNAVAILABLE",
      "409: something else"
    )));
    assert!(!super::is_mcp_key_limit("Not logged in"));
  }

  #[test]
  fn backend_error_helpers_preserve_codes_and_structure_diagnostics() {
    let coded = super::backend_error("PROFILE_NOT_FOUND");
    assert_eq!(
      serde_json::from_str::<serde_json::Value>(&coded).unwrap()["code"],
      "PROFILE_NOT_FOUND"
    );
    assert_eq!(super::wrap_backend_error(&coded, "ignored"), coded);

    let wrapped = super::wrap_backend_error("disk unavailable", "Failed to save");
    let parsed = serde_json::from_str::<serde_json::Value>(&wrapped).unwrap();
    assert_eq!(parsed["code"], "INTERNAL_ERROR");
    assert_eq!(
      parsed["params"]["detail"],
      "Failed to save: disk unavailable"
    );
  }

  #[test]
  fn the_frontend_listens_for_the_remote_session_events_that_are_emitted() {
    // These names are the whole of BUG-2's fix: the backend answers a launch
    // with `provisioning` and nothing else, so a desktop that subscribes to a
    // name the emitter does not use is blind between launch and stop and shows
    // nothing at all. Renaming one side is silent everywhere else.
    let client = fs::read_to_string("../src/lib/remote-sessions.ts")
      .expect("the frontend remote-session client must exist");
    for event in [
      crate::remote_session::EVENT_SESSION_STATE,
      crate::remote_session::EVENT_SESSION_SNAPSHOT,
      crate::remote_session::EVENT_STREAM_STATUS,
      // The launch gate is emitted from the same place for the same reason: a
      // Run button that does not hear about it stays enabled over a profile the
      // backend will refuse, or over unsynced work it must not open.
      crate::remote_handoff::EVENT_REMOTE_HANDOFF,
    ] {
      assert!(
        client.contains(&format!("\"{event}\"")),
        "no frontend listener for the emitted event {event}"
      );
    }
  }

  #[test]
  fn test_no_unused_tauri_commands() {
    check_unused_commands(false); // Run in strict mode for CI
  }

  #[test]
  fn test_unused_tauri_commands_detailed() {
    check_unused_commands(true); // Run in verbose mode for development
  }

  fn check_unused_commands(verbose: bool) {
    // Commands that are intentionally not used in the frontend
    // but are used via MCP server or other programmatic APIs
    let mcp_only_commands = [
      "connect_vpn",
      "disconnect_vpn",
      "get_vpn_status",
      "get_vpn_config",
      "list_active_vpn_connections",
      "get_team_lock_status",
      "cloud_get_wayfern_token",
      "cloud_refresh_wayfern_token",
      "lock_profile",
      // The credential's revoke-and-clear, exercised by the integrations E2E
      // suite; the Integrations page mints and rotates but has no Forget
      // action yet.
      "forget_mcp_remote_credential",
      // Permanent deletes. The UI moves these entities to the trash; REST,
      // the E2E suites and sync tests still delete at once.
      "delete_stored_proxy",
      "delete_extension",
      "delete_extension_group",
      "delete_vpn_config",
      "delete_profile_template",
    ];

    // Extract command names from the generate_handler! macro in this file
    let lib_rs_content = fs::read_to_string("src/lib.rs").expect("Failed to read lib.rs");
    let commands = extract_tauri_commands(&lib_rs_content);

    // Get all frontend files
    let frontend_files = get_frontend_files("../src");

    // Check which commands are actually used
    let mut unused_commands = Vec::new();
    let mut used_commands = Vec::new();

    for command in &commands {
      // Skip commands that are intentionally MCP-only
      if mcp_only_commands.contains(&command.as_str()) {
        used_commands.push(command.clone());
        if verbose {
          println!("✅ {command} (MCP-only)");
        }
        continue;
      }

      let mut is_used = false;

      for file_content in &frontend_files {
        // More comprehensive search for command usage
        if is_command_used(file_content, command) {
          is_used = true;
          break;
        }
      }

      if is_used {
        used_commands.push(command.clone());
        if verbose {
          println!("✅ {command}");
        }
      } else {
        unused_commands.push(command.clone());
        if verbose {
          println!("❌ {command} (UNUSED)");
        }
      }
    }

    if verbose {
      println!("\n📊 Summary:");
      println!("  ✅ Used commands: {}", used_commands.len());
      println!("  ❌ Unused commands: {}", unused_commands.len());
    }

    if !unused_commands.is_empty() {
      let message = format!(
        "Found {} unused Tauri commands: {}\n\nThese commands are exported in generate_handler! but not used in the frontend.\nConsider removing them or add them to the allowlist if they're used elsewhere.\n\nRun `pnpm check-unused-commands` for detailed analysis.",
        unused_commands.len(),
        unused_commands.join(", ")
      );

      if verbose {
        println!("\n🚨 {message}");
      } else {
        panic!("{}", message);
      }
    } else if verbose {
      println!("\n🎉 All exported commands are being used!");
    } else {
      println!(
        "✅ All {} exported Tauri commands are being used in the frontend",
        commands.len()
      );
    }
  }

  fn is_command_used(content: &str, command: &str) -> bool {
    // Check various patterns for invoke usage
    let patterns = vec![
      format!("invoke<{}>(\"{}\"", "", command), // invoke<Type>("command"
      format!("invoke(\"{}\"", command),         // invoke("command"
      format!("invoke<{}>(\"{}\",", "", command), // invoke<Type>("command",
      format!("invoke(\"{}\",", command),        // invoke("command",
      format!("\"{}\"", command),                // Just the command name in quotes
    ];

    for pattern in patterns {
      if content.contains(&pattern) {
        return true;
      }
    }

    // Also check for the command name appearing after "invoke" within a reasonable distance
    if let Some(invoke_pos) = content.find("invoke") {
      let after_invoke = &content[invoke_pos..];
      if let Some(cmd_pos) = after_invoke.find(&format!("\"{command}\"")) {
        // If the command appears within 100 characters of "invoke", consider it used
        if cmd_pos < 100 {
          return true;
        }
      }
    }

    false
  }

  fn extract_tauri_commands(content: &str) -> Vec<String> {
    let mut commands = Vec::new();

    // Find the generate_handler! macro
    if let Some(start) = content.find("tauri::generate_handler![") {
      if let Some(end) = content[start..].find("])") {
        let handler_content = &content[start + 25..start + end]; // Skip "tauri::generate_handler!["

        // Extract command names
        for line in handler_content.lines() {
          let line = line.trim();
          if !line.is_empty() && !line.starts_with("//") {
            // Remove trailing comma and whitespace
            let command = line.trim_end_matches(',').trim();
            if !command.is_empty() {
              // Strip module prefix (e.g., "cloud_auth::cloud_get_user" -> "cloud_get_user")
              let command = command.rsplit("::").next().unwrap_or(command);
              commands.push(command.to_string());
            }
          }
        }
      }
    }

    commands
  }

  fn get_frontend_files(src_dir: &str) -> Vec<String> {
    let mut files_content = Vec::new();

    if let Ok(entries) = fs::read_dir(src_dir) {
      for entry in entries.flatten() {
        let path = entry.path();

        if path.is_dir() {
          // Recursively read subdirectories
          let subdir_files = get_frontend_files(&path.to_string_lossy());
          files_content.extend(subdir_files);
        } else if let Some(extension) = path.extension() {
          if matches!(
            extension.to_str(),
            Some("ts") | Some("tsx") | Some("js") | Some("jsx")
          ) {
            if let Ok(content) = fs::read_to_string(&path) {
              files_content.push(content);
            }
          }
        }
      }
    }

    files_content
  }
}
