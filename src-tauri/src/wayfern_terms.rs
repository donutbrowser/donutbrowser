use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::process::Command as TokioCommand;

use crate::browser::{create_browser, BrowserType};
use crate::downloaded_browsers_registry::DownloadedBrowsersRegistry;
use crate::profile::ProfileManager;

const ACCEPT_TERMS_FLAG: &str = "--accept-terms-and-conditions";
const TERMS_STATUS_FLAG: &str = "--terms-status";
/// The exit code of a terms status query when the terms are not accepted.
const TERMS_NOT_ACCEPTED_EXIT_CODE: i32 = 64;
/// A terms status query starts no browser, so it answers well within this.
const TERMS_STATUS_TIMEOUT: Duration = Duration::from_secs(5);

pub struct WayfernTermsManager {
  /// The answer of each browser executable, asked once.
  answers: Mutex<HashMap<PathBuf, bool>>,
}

/// What a terms status query's exit code says: accepted, not accepted, or
/// nothing.
fn terms_answer(exit_code: Option<i32>) -> Option<bool> {
  match exit_code {
    Some(0) => Some(true),
    Some(TERMS_NOT_ACCEPTED_EXIT_CODE) => Some(false),
    _ => None,
  }
}

/// Ask `executable` whether the terms are accepted. It runs headless on a
/// throwaway profile and is stopped at the timeout, so a build that does not
/// answer the query never shows a window or touches a profile.
fn query_terms(executable: &Path) -> Option<bool> {
  let profile = std::env::temp_dir().join(format!("donut-terms-{}", uuid::Uuid::new_v4()));
  let child = std::process::Command::new(executable)
    .arg(TERMS_STATUS_FLAG)
    .arg("--headless=new")
    .arg(format!("--user-data-dir={}", profile.display()))
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn();
  let answer = match child {
    Ok(mut child) => {
      let deadline = Instant::now() + TERMS_STATUS_TIMEOUT;
      loop {
        match child.try_wait() {
          Ok(Some(status)) => break terms_answer(status.code()),
          Ok(None) if Instant::now() < deadline => {
            std::thread::sleep(Duration::from_millis(50));
          }
          _ => {
            let _ = child.kill();
            let _ = child.wait();
            break None;
          }
        }
      }
    }
    Err(e) => {
      log::warn!("Wayfern terms status not asked err=\"{e}\"");
      None
    }
  };
  let _ = std::fs::remove_dir_all(&profile);
  answer
}

impl WayfernTermsManager {
  fn new() -> Self {
    Self {
      answers: Mutex::new(HashMap::new()),
    }
  }

  pub fn instance() -> &'static WayfernTermsManager {
    &WAYFERN_TERMS_MANAGER
  }

  /// Whether the newest downloaded browser says the terms are accepted. Each
  /// executable is asked once; a launch that stops for the terms clears the
  /// answers through `forget_answers`.
  pub fn is_terms_accepted(&self) -> bool {
    let Some(executable) = self.terms_executable() else {
      return false;
    };
    if let Some(known) = self.answers().get(&executable) {
      return *known;
    }
    match query_terms(&executable) {
      Some(answer) => {
        self.answers().insert(executable, answer);
        answer
      }
      None => false,
    }
  }

  /// Forget every answer, so the next check asks the browser again.
  pub fn forget_answers(&self) {
    self.answers().clear();
  }

  fn answers(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, bool>> {
    self.answers.lock().unwrap_or_else(|e| e.into_inner())
  }

  pub fn is_wayfern_downloaded(&self) -> bool {
    let registry = DownloadedBrowsersRegistry::instance();
    let versions = registry.get_downloaded_versions("wayfern");
    !versions.is_empty()
  }

  fn get_any_wayfern_executable(&self) -> Option<PathBuf> {
    let registry = DownloadedBrowsersRegistry::instance();
    let versions = registry.get_downloaded_versions("wayfern");
    // The newest version is the build every profile moves to.
    let version = versions
      .iter()
      .max_by(|a, b| crate::api_client::compare_versions(a, b))?;

    let mut browser_dir = ProfileManager::instance().get_binaries_dir();
    browser_dir.push("wayfern");
    browser_dir.push(version);

    let browser = create_browser(BrowserType::Wayfern);
    browser.get_executable_path(&browser_dir).ok()
  }

  /// The program to run for the terms: on macOS the executable inside an app
  /// bundle.
  fn terms_executable(&self) -> Option<PathBuf> {
    let executable_path = self.get_any_wayfern_executable()?;
    #[cfg(target_os = "macos")]
    {
      if executable_path.to_string_lossy().ends_with(".app") {
        let macos_dir = executable_path.join("Contents").join("MacOS");
        return std::fs::read_dir(&macos_dir)
          .ok()?
          .flatten()
          .map(|entry| entry.path())
          .find(|path| path.is_file());
      }
    }
    Some(executable_path)
  }

  pub async fn accept_terms(&self) -> Result<(), String> {
    if self.get_any_wayfern_executable().is_none() {
      return Err(
        "No Wayfern browser downloaded. Please download a Wayfern browser version first."
          .to_string(),
      );
    }
    let executable_path = self
      .terms_executable()
      .ok_or_else(|| "Could not find executable in Wayfern app bundle".to_string())?;
    self.run_accept_command(&executable_path).await
  }

  async fn run_accept_command(&self, executable_path: &PathBuf) -> Result<(), String> {
    let output = TokioCommand::new(executable_path)
      .arg(ACCEPT_TERMS_FLAG)
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .output()
      .await
      .map_err(|e| format!("Failed to run Wayfern: {e}"))?;

    if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      log::error!(
        "Wayfern terms acceptance failed status=\"{}\" stderr={:?}",
        output.status,
        crate::log_redaction::text(stderr.trim())
      );
      return Err(format!(
        "Wayfern terms acceptance failed with exit code: {:?}",
        output.status.code()
      ));
    }

    self.answers().insert(executable_path.clone(), true);
    log::info!("Wayfern terms accepted");
    // The frontend only re-reads the marker when it drove the acceptance
    // itself. Anything else that accepts (the REST API, a WebDriver session)
    // would leave the blocking dialog open, so the change is announced.
    let _ = crate::events::emit_empty("wayfern-terms-accepted");
    Ok(())
  }
}

static WAYFERN_TERMS_MANAGER: std::sync::LazyLock<WayfernTermsManager> =
  std::sync::LazyLock::new(WayfernTermsManager::new);

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_terms_status_exit_code_reads_as_an_answer() {
    assert_eq!(terms_answer(Some(0)), Some(true));
    assert_eq!(
      terms_answer(Some(TERMS_NOT_ACCEPTED_EXIT_CODE)),
      Some(false)
    );
    assert_eq!(terms_answer(Some(1)), None);
    assert_eq!(terms_answer(None), None);
  }

  #[test]
  fn an_answer_is_kept_until_it_is_forgotten() {
    let manager = WayfernTermsManager::new();
    let executable = PathBuf::from("/tmp/wayfern");
    manager.answers().insert(executable.clone(), true);
    assert_eq!(manager.answers().get(&executable), Some(&true));
    manager.forget_answers();
    assert!(manager.answers().is_empty());
  }
}
