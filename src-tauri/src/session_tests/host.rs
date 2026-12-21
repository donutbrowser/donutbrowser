//! The app's browsers for session tests: the person's own profiles, launched
//! headless (or not, per task) through the normal launch path with its
//! proxy, VPN and DNS rules, and temporary empty Chromium profiles for
//! isolation checks.

use super::browser::browser_failed;
use super::executor::BrowserHost;
use crate::profile::BrowserProfile;
use std::collections::HashMap;
use std::sync::Mutex;

struct Scratch {
  pid: u32,
  port: u16,
  child: tokio::process::Child,
  _dir: tempfile::TempDir,
}

pub struct AppHost {
  app: tauri::AppHandle,
  headless: bool,
  scratch: Mutex<HashMap<String, Scratch>>,
}

fn load_profile(profile_id: &str) -> Result<BrowserProfile, String> {
  crate::profile::ProfileManager::instance()
    .list_profiles()
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
    .into_iter()
    .find(|p| p.id.to_string() == profile_id)
    .ok_or_else(|| crate::backend_error("PROFILE_NOT_FOUND"))
}

impl AppHost {
  pub fn new(app: tauri::AppHandle, headless: bool) -> Self {
    Self {
      app,
      headless,
      scratch: Mutex::new(HashMap::new()),
    }
  }

  /// A Chromium executable for a temporary profile: the profile's own when
  /// it runs on Chromium, else the newest installed Chromium.
  fn scratch_executable(like: &BrowserProfile) -> Result<std::path::PathBuf, String> {
    let runner = crate::browser_runner::BrowserRunner::instance();
    if like.browser == "chromium" {
      if let Ok(path) = runner.get_browser_executable_path(like) {
        return Ok(path);
      }
    }
    let mut versions = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance()
      .get_downloaded_versions("chromium");
    versions.sort_by(|a, b| crate::api_client::compare_versions(b, a));
    versions
      .into_iter()
      .find_map(|version| {
        let probe = BrowserProfile {
          browser: "chromium".into(),
          version,
          ..Default::default()
        };
        runner.get_browser_executable_path(&probe).ok()
      })
      .ok_or_else(|| crate::backend_error("SESSION_TEST_SCRATCH_UNAVAILABLE"))
  }
}

#[async_trait::async_trait]
impl BrowserHost for AppHost {
  async fn start(&self, profile_id: &str) -> Result<u16, String> {
    let profile = load_profile(profile_id)?;
    if !crate::browser::is_chromium_family(&profile.browser) {
      return Err(crate::backend_error("SESSION_TEST_ENGINE_UNSUPPORTED"));
    }
    if crate::browser_runner::browser_is_running_for(profile_id) {
      return Err(crate::backend_error("SESSION_TEST_PROFILE_RUNNING"));
    }
    let port = crate::wayfern_manager::WayfernManager::find_free_port()
      .await
      .map_err(browser_failed)?;
    crate::browser_runner::launch_browser_profile_impl(
      self.app.clone(),
      profile,
      Some("about:blank".to_string()),
      crate::browser_runner::LaunchOptions::automation(Some(port), self.headless),
    )
    .await?;
    Ok(port)
  }

  async fn stop(&self, profile_id: &str) {
    let Ok(profile) = load_profile(profile_id) else {
      return;
    };
    if !crate::browser_runner::browser_is_running_for(profile_id) {
      return;
    }
    if let Err(e) = crate::browser_runner::kill_browser_profile(self.app.clone(), profile).await {
      log::warn!(
        "Session test browser not stopped profile={profile_id} err=\"{}\"",
        crate::log_redaction::text(&e)
      );
    }
  }

  async fn start_scratch(&self, like_profile_id: &str) -> Result<(String, u16), String> {
    let like = load_profile(like_profile_id)?;
    let executable = Self::scratch_executable(&like)?;
    let dir = tempfile::Builder::new()
      .prefix("jft-session-isolation-")
      .tempdir()
      .map_err(browser_failed)?;
    let port = crate::wayfern_manager::WayfernManager::find_free_port()
      .await
      .map_err(browser_failed)?;
    let user_data_dir = dir.path().to_string_lossy().to_string();
    let plan = crate::engines::chromium::LaunchPlan {
      user_data_dir: &user_data_dir,
      debugging_port: port,
      proxy: None,
      headless: true,
      ephemeral: true,
      extensions: &[],
      pages: &[],
    };
    let started = crate::engines::chromium::start(&executable, &plan)
      .await
      .map_err(browser_failed)?;
    log::info!(
      "Session test isolation browser started pid={} port={port}",
      started.pid
    );
    let handle = uuid::Uuid::new_v4().to_string();
    self
      .scratch
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .insert(
        handle.clone(),
        Scratch {
          pid: started.pid,
          port,
          child: started.child,
          _dir: dir,
        },
      );
    Ok((handle, port))
  }

  async fn stop_scratch(&self, handle: &str) {
    let Some(mut scratch) = self
      .scratch
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .remove(handle)
    else {
      return;
    };
    let outcome = crate::wayfern_manager::WayfernManager::instance()
      .stop_browser_process(scratch.pid, Some(scratch.port))
      .await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), scratch.child.wait()).await;
    log::info!(
      "Session test isolation browser stopped pid={} how={outcome}",
      scratch.pid
    );
  }
}
