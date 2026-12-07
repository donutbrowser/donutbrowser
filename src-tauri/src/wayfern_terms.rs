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
/// A status query starts no browser, so it answers well within this.
const STATUS_QUERY_TIMEOUT: Duration = Duration::from_secs(5);

pub struct WayfernTermsManager {
  /// The terms answer of each browser executable, asked once.
  answers: Mutex<HashMap<PathBuf, bool>>,
}

/// What a browser answers to a status query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WayfernStatus {
  pub terms_accepted: bool,
  /// Profiles the hour still admits (-1 for no hourly limit) and the seconds
  /// until the next one is admitted; `None` when the browser cannot say
  /// before it starts.
  pub allowance: Option<(i64, u64)>,
  /// `Some(false)` when files of the install are missing; `None` from a
  /// browser that does not check.
  pub install_complete: Option<bool>,
}

/// The status a query's result file states.
fn status_from_result(result: &serde_json::Value) -> Option<WayfernStatus> {
  let terms_accepted = match result.get("terms")?.as_str()? {
    "accepted" => true,
    "required" => false,
    _ => return None,
  };
  let allowance = result.get("allowance").and_then(|allowance| {
    Some((
      allowance.get("remaining")?.as_i64()?,
      allowance
        .get("retryAfterSeconds")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0),
    ))
  });
  let install_complete = match result.get("install").and_then(serde_json::Value::as_str) {
    Some("complete") => Some(true),
    Some("incomplete") => Some(false),
    _ => None,
  };
  Some(WayfernStatus {
    terms_accepted,
    allowance,
    install_complete,
  })
}

/// Ask `executable` for its status through a status query document. The
/// browser answers and exits before it starts; one that does not know the
/// query runs headless on a throwaway profile and is stopped at the timeout,
/// so it never shows a window or touches a profile.
fn status_query(executable: &Path, token: Option<&str>) -> Option<WayfernStatus> {
  let dir = std::env::temp_dir().join(format!("donut-status-{}", uuid::Uuid::new_v4()));
  let profile = dir.join("profile");
  let document = dir.join("query.json");
  let result_file = dir.join("result.json");
  let written = std::fs::create_dir_all(&profile).and_then(|()| {
    std::fs::write(
      &document,
      serde_json::json!({
        "profileSalt": "status",
        "resultFile": result_file.to_string_lossy(),
        "query": "status",
      })
      .to_string(),
    )
  });
  let answer = match written {
    Ok(()) => run_status_query(executable, token, &document, &profile, &result_file),
    Err(e) => {
      log::warn!("Wayfern status query not written err=\"{e}\"");
      None
    }
  };
  let _ = std::fs::remove_dir_all(&dir);
  answer
}

fn run_status_query(
  executable: &Path,
  token: Option<&str>,
  document: &Path,
  profile: &Path,
  result_file: &Path,
) -> Option<WayfernStatus> {
  let mut command = std::process::Command::new(executable);
  command
    .args(crate::wayfern_manager::session_switches(
      false,
      Some(document),
    ))
    .arg(format!("--user-data-dir={}", profile.display()))
    .arg("--headless=new")
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .env_remove("WAYFERN_TOKEN");
  if let Some(token) = token {
    command.env("WAYFERN_TOKEN", token);
  }
  let mut child = match command.spawn() {
    Ok(child) => child,
    Err(e) => {
      log::warn!("Wayfern status not asked err=\"{e}\"");
      return None;
    }
  };
  let deadline = Instant::now() + STATUS_QUERY_TIMEOUT;
  loop {
    match child.try_wait() {
      Ok(Some(_)) => break,
      Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
      _ => {
        let _ = child.kill();
        let _ = child.wait();
        return None;
      }
    }
  }
  let content = std::fs::read_to_string(result_file).ok()?;
  status_from_result(&serde_json::from_str(&content).ok()?)
}

/// The downloaded version that answers for the terms: the newest one this app
/// starts, which is the build every profile moves to. An older build is never
/// asked, so it never holds back the download of a newer one.
fn terms_version(downloaded: Vec<String>) -> Option<String> {
  downloaded
    .into_iter()
    .filter(|version| crate::wayfern_manager::is_supported_version(version))
    .max_by(|a, b| crate::api_client::compare_versions(a, b))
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

  /// Whether the newest downloaded Wayfern this app starts says the terms are
  /// accepted; `false` when there is none. Each executable is asked once; a
  /// launch that stops for the terms clears the answers through
  /// `forget_answers`.
  pub fn is_terms_accepted(&self) -> bool {
    let Some(executable) = self.terms_executable() else {
      return false;
    };
    if let Some(known) = self.answers().get(&executable) {
      return *known;
    }
    match self.ask(&executable, None) {
      Some(status) => status.terms_accepted,
      None => {
        // A browser that gives no answer reads as not accepted, and that is
        // kept too, so it is not asked again on every check; accepting the
        // terms or a launch that stops for them changes the answer.
        self.answers().insert(executable, false);
        false
      }
    }
  }

  /// The status of the newest downloaded Wayfern this app starts for
  /// `token`'s plan, asked now. Blocks for up to the query's timeout.
  pub fn status(&self, token: Option<&str>) -> Option<WayfernStatus> {
    let executable = self.terms_executable()?;
    self.ask(&executable, token)
  }

  /// Ask `executable`, the newest install this app starts, for its status. An
  /// install the browser finds incomplete stops counting, and the next check
  /// for missing browsers downloads it again.
  fn ask(&self, executable: &Path, token: Option<&str>) -> Option<WayfernStatus> {
    let status = status_query(executable, token)?;
    if status.install_complete == Some(false) {
      if let Some(version) = self.downloaded_terms_version() {
        crate::downloader::discard_install("wayfern", &version);
      }
    } else {
      self
        .answers()
        .insert(executable.to_path_buf(), status.terms_accepted);
    }
    Some(status)
  }

  /// Forget every answer, so the next check asks the browser again.
  pub fn forget_answers(&self) {
    self.answers().clear();
  }

  fn answers(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, bool>> {
    self.answers.lock().unwrap_or_else(|e| e.into_inner())
  }

  fn downloaded_terms_version(&self) -> Option<String> {
    terms_version(DownloadedBrowsersRegistry::instance().get_downloaded_versions("wayfern"))
  }

  /// Whether a Wayfern this app starts is downloaded. Only such a build asks
  /// for the terms, so only then do the terms hold back downloads.
  pub fn is_supported_wayfern_downloaded(&self) -> bool {
    self.downloaded_terms_version().is_some()
  }

  fn get_any_wayfern_executable(&self) -> Option<PathBuf> {
    let version = self.downloaded_terms_version()?;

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
  fn a_status_result_reads_as_an_answer() {
    let status = |value: serde_json::Value| status_from_result(&value);
    assert_eq!(
      status(serde_json::json!({
        "terms": "accepted",
        "allowance": {"remaining": 3, "retryAfterSeconds": 0},
      })),
      Some(WayfernStatus {
        terms_accepted: true,
        allowance: Some((3, 0)),
        install_complete: None,
      })
    );
    assert_eq!(
      status(serde_json::json!({"terms": "required", "allowance": null, "install": "incomplete"})),
      Some(WayfernStatus {
        terms_accepted: false,
        allowance: None,
        install_complete: Some(false),
      })
    );
    assert_eq!(
      status(serde_json::json!({"terms": "accepted", "install": "complete"}))
        .and_then(|status| status.install_complete),
      Some(true)
    );
    assert_eq!(status(serde_json::json!({"allowance": null})), None);
    assert_eq!(status(serde_json::json!({"terms": "maybe"})), None);
  }

  #[test]
  fn only_a_build_this_app_starts_answers_for_the_terms() {
    let version =
      |downloaded: &[&str]| terms_version(downloaded.iter().map(|v| v.to_string()).collect());
    assert_eq!(version(&[]), None);
    // Only an older build: the terms hold back no download.
    assert_eq!(version(&["156.0.8078.86"]), None);
    assert_eq!(
      version(&["156.0.8078.86", "158.0.8127.38"]).as_deref(),
      Some("158.0.8127.38")
    );
    assert_eq!(
      version(&["159.0.1.0", "158.0.8127.38", "156.0.8078.86"]).as_deref(),
      Some("159.0.1.0")
    );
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
