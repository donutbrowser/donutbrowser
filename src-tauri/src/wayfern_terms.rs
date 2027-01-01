use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::process::Command as TokioCommand;

use crate::browser::{create_browser, BrowserType};
use crate::downloaded_browsers_registry::DownloadedBrowsersRegistry;
use crate::profile::ProfileManager;

const ACCEPT_TERMS_FLAG: &str = "--accept-terms-and-conditions";
/// A status query starts no browser, so it answers well within this.
const STATUS_QUERY_TIMEOUT: Duration = Duration::from_secs(5);
/// The first start of a new copy waits for the system to check it, which can
/// take far longer than an answer.
const FIRST_START_TIMEOUT: Duration = Duration::from_secs(120);

pub struct WayfernTermsManager {
  /// The terms answer of each browser executable, asked once. Only answers
  /// the browser gave are here: a query it did not answer in time is unknown.
  answers: Mutex<HashMap<PathBuf, bool>>,
  /// Executables asked again in the background after a query timed out.
  settling: Mutex<std::collections::HashSet<PathBuf>>,
  /// How often the terms were accepted since the app started. Changed only
  /// while `answers` is locked.
  acceptances: AtomicU64,
}

/// The last terms answer any build gave on this device, kept across updates
/// and restarts.
fn last_answer_path() -> PathBuf {
  crate::app_dirs::settings_dir().join("wayfern_terms_answer.json")
}

fn last_answer() -> Option<bool> {
  let bytes = std::fs::read(last_answer_path()).ok()?;
  serde_json::from_slice::<serde_json::Value>(&bytes)
    .ok()?
    .get("accepted")?
    .as_bool()
}

fn remember_answer(accepted: bool) {
  if last_answer() == Some(accepted) {
    return;
  }
  let path = last_answer_path();
  let written = path
    .parent()
    .map_or(Ok(()), std::fs::create_dir_all)
    .and_then(|()| {
      std::fs::write(
        &path,
        serde_json::json!({ "accepted": accepted }).to_string(),
      )
    });
  if let Err(e) = written {
    log::warn!("Wayfern terms answer not saved err=\"{e}\"");
  }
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
fn status_query(
  executable: &Path,
  token: Option<&str>,
  timeout: Duration,
) -> Option<WayfernStatus> {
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
    Ok(()) => run_status_query(
      executable,
      token,
      &document,
      &profile,
      &result_file,
      timeout,
    ),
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
  timeout: Duration,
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
  let deadline = Instant::now() + timeout;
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
      settling: Mutex::new(std::collections::HashSet::new()),
      acceptances: AtomicU64::new(0),
    }
  }

  pub fn instance() -> &'static WayfernTermsManager {
    &WAYFERN_TERMS_MANAGER
  }

  /// Whether the newest downloaded Wayfern this app starts says the terms are
  /// accepted; `false` when there is none. Each executable is asked once; a
  /// launch that stops for the terms clears the answers through
  /// `forget_answers`.
  ///
  /// A query the browser does not answer in time says nothing: the first start
  /// of a newly downloaded build can outlast it. The check then answers with
  /// the last answer any build gave on this device, and asks this build again
  /// in the background for longer. Only a build that says the terms are
  /// required, or no answer ever, reads as not accepted.
  pub fn is_terms_accepted(&self) -> bool {
    let Some(executable) = self.terms_executable() else {
      return false;
    };
    if let Some(known) = self.answers().get(&executable) {
      return *known;
    }
    match self.ask(&executable, None, STATUS_QUERY_TIMEOUT) {
      Some(status) => status.terms_accepted,
      None => {
        self.settle_in_background(executable);
        last_answer().unwrap_or(false)
      }
    }
  }

  /// Ask `executable` again with the first-start timeout, once at a time.
  fn settle_in_background(&self, executable: PathBuf) {
    if !self.settling().insert(executable.clone()) {
      return;
    }
    log::info!("Wayfern terms not answered in time, asking again");
    std::thread::spawn(move || {
      let manager = WayfernTermsManager::instance();
      let status = manager.ask(&executable, None, FIRST_START_TIMEOUT);
      manager.settling().remove(&executable);
      match status {
        Some(status) if status.terms_accepted => {
          // A terms dialog opened on an earlier answer closes.
          let _ = crate::events::emit_empty("wayfern-terms-accepted");
        }
        Some(_) => {}
        None => log::warn!(
          "Wayfern terms not answered timeout_s={}",
          FIRST_START_TIMEOUT.as_secs()
        ),
      }
    });
  }

  /// The status of the newest downloaded Wayfern this app starts for
  /// `token`'s plan, asked now. Blocks for up to the query's timeout.
  pub fn status(&self, token: Option<&str>) -> Option<WayfernStatus> {
    let executable = self.terms_executable()?;
    self.ask(&executable, token, STATUS_QUERY_TIMEOUT)
  }

  /// Ask `executable`, the newest install this app starts, for its status. An
  /// install the browser finds incomplete stops counting, and the next check
  /// for missing browsers downloads it again.
  fn ask(
    &self,
    executable: &Path,
    token: Option<&str>,
    timeout: Duration,
  ) -> Option<WayfernStatus> {
    let acceptances = self.acceptances.load(Ordering::SeqCst);
    let mut status = status_query(executable, token, timeout)?;
    if status.install_complete == Some(false) {
      if let Some(version) = self.downloaded_terms_version() {
        crate::downloader::discard_install("wayfern", &version);
      }
    } else {
      status.terms_accepted = self.note_answer(executable, status.terms_accepted, acceptances);
    }
    Some(status)
  }

  /// Keep an answer the browser gave, for this executable and as the last
  /// answer on this device. Returns the answer that counts: a slow query that
  /// started before the person accepted (`acceptances` as it was then) still
  /// says "required", and must not undo the acceptance.
  fn note_answer(&self, executable: &Path, accepted: bool, acceptances: u64) -> bool {
    let mut answers = self.answers();
    let accepted = accepted || self.acceptances.load(Ordering::SeqCst) != acceptances;
    answers.insert(executable.to_path_buf(), accepted);
    remember_answer(accepted);
    accepted
  }

  /// Keep that the person accepted the terms.
  fn note_acceptance(&self, executable: &Path) {
    let mut answers = self.answers();
    self.acceptances.fetch_add(1, Ordering::SeqCst);
    answers.insert(executable.to_path_buf(), true);
    remember_answer(true);
  }

  /// Forget every answer, so the next check asks the browser again.
  pub fn forget_answers(&self) {
    self.answers().clear();
  }

  fn answers(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, bool>> {
    self.answers.lock().unwrap_or_else(|e| e.into_inner())
  }

  fn settling(&self) -> std::sync::MutexGuard<'_, std::collections::HashSet<PathBuf>> {
    self.settling.lock().unwrap_or_else(|e| e.into_inner())
  }

  fn downloaded_terms_version(&self) -> Option<String> {
    terms_version(DownloadedBrowsersRegistry::instance().get_downloaded_versions("wayfern"))
  }

  /// The refusal of a download while the terms of the installed Wayfern wait
  /// for an answer.
  pub fn refuse_download(&self) -> Result<(), String> {
    if self.is_supported_wayfern_downloaded() && !self.is_terms_accepted() {
      return Err(crate::backend_error("WAYFERN_TERMS_REQUIRED"));
    }
    Ok(())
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

    self.note_acceptance(executable_path);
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
  fn the_last_answer_outlives_a_new_build_and_a_restart() {
    let dir = tempfile::TempDir::new().unwrap();
    let _guard = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    assert_eq!(last_answer(), None);

    let manager = WayfernTermsManager::new();
    manager.note_answer(Path::new("/tmp/wayfern-158"), true, 0);
    assert_eq!(last_answer(), Some(true));
    // A new build has no answer of its own yet, and a restart forgets the
    // answers in memory: the one on disk stays.
    manager.forget_answers();
    assert!(manager.answers().is_empty());
    assert_eq!(last_answer(), Some(true));

    manager.note_answer(Path::new("/tmp/wayfern-159"), false, 0);
    assert_eq!(last_answer(), Some(false));
  }

  #[test]
  fn a_query_from_before_the_acceptance_does_not_undo_it() {
    let dir = tempfile::TempDir::new().unwrap();
    let _guard = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let manager = WayfernTermsManager::new();
    let executable = Path::new("/tmp/wayfern");

    // A slow query starts, the person accepts, and the query answers late.
    let asked = manager.acceptances.load(Ordering::SeqCst);
    manager.note_acceptance(executable);
    assert!(manager.note_answer(executable, false, asked));
    assert_eq!(manager.answers().get(executable), Some(&true));
    assert_eq!(last_answer(), Some(true));

    // A query from after it is believed: new terms can ask again.
    let asked = manager.acceptances.load(Ordering::SeqCst);
    assert!(!manager.note_answer(executable, false, asked));
    assert_eq!(last_answer(), Some(false));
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
