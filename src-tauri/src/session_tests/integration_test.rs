//! End to end with a real Chromium snapshot, the way `engines::isolation_test`
//! gets one: every built-in scenario runs in a real profile directory against
//! the local test server, a redirect to a host off the allowlist is blocked
//! and recorded, a group job goes through the runner, and the reports carry
//! no cookie value or password the server issued.
//!
//! It downloads about 200 MB, so it only runs when asked:
//!
//! ```text
//! cargo test --lib session_tests -- --ignored --nocapture
//! ```
//!
//! `JFT_CHROMIUM_WORKDIR=<dir>` keeps the download between runs,
//! `JFT_CHROMIUM_REVISION=<n>` pins a revision, `JFT_CHROMIUM_PLATFORM=Mac`
//! takes another bucket platform (an Intel build under Rosetta 2).

use super::allowlist::Allowlist;
use super::executor::{run_profile, BrowserHost, JobControl, RunContext};
use super::model::{RunStatus, StepStatus, Trigger};
use super::report::{export, ReportFormat};
use super::runner::{new_run, run_job, JobSpec};
use super::scenario::builtin_scenarios;
use super::schedule::Schedule;
use super::store::{SessionTask, Target};
use super::test_server::{TestServer, BLOCKED_REDIRECT_TARGET};
use crate::engines::chromium::{self, LaunchPlan};
use crate::engines::{install, snapshots};
use crate::wayfern_manager::WayfernManager;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;

async fn download(url: &str, to: &Path) {
  use futures_util::StreamExt;
  let response = reqwest::Client::new()
    .get(url)
    .send()
    .await
    .expect("download request")
    .error_for_status()
    .expect("download status");
  let mut file = tokio::fs::File::create(to).await.expect("archive file");
  let mut stream = response.bytes_stream();
  while let Some(chunk) = stream.next().await {
    file
      .write_all(&chunk.expect("download chunk"))
      .await
      .expect("archive write");
  }
  file.flush().await.expect("archive flush");
}

/// A verified, unpacked Chromium snapshot, and whether it runs emulated.
async fn chromium_executable(work: &Path) -> (PathBuf, bool) {
  let platform = match std::env::var("JFT_CHROMIUM_PLATFORM") {
    Ok(folder) => snapshots::platform_by_folder(&folder).expect("known bucket platform"),
    Err(_) => snapshots::host_platform().expect("this machine has snapshot builds"),
  };
  let client = snapshots::SnapshotClient::new();
  let object = match std::env::var("JFT_CHROMIUM_REVISION") {
    Ok(revision) => client
      .object(
        &platform,
        snapshots::parse_revision(&revision).expect("revision"),
      )
      .await
      .expect("snapshot metadata")
      .expect("the revision has a browser archive"),
    Err(_) => client.latest(&platform).await.expect("latest snapshot"),
  };
  let archive = work.join(format!(
    "{}-{}-{}",
    platform.folder, object.revision, platform.archive
  ));
  if !archive.exists() {
    let started = std::time::Instant::now();
    download(&object.media_link, &archive).await;
    println!(
      "downloaded revision {} in {} s",
      object.revision,
      started.elapsed().as_secs()
    );
  }
  let digests = snapshots::digest_file(&archive).unwrap();
  if let Err(mismatch) = snapshots::verify_digests(&object, &digests) {
    let _ = std::fs::remove_file(&archive);
    panic!("archive failed verification: {mismatch:?}");
  }
  let install_dir = work.join(format!("install-{}-{}", platform.folder, object.revision));
  if install::chromium_executable_in(&install_dir).is_err() {
    let _ = std::fs::remove_dir_all(&install_dir);
    crate::extraction::Extractor::instance()
      .extract_zip(&archive, &install_dir, None)
      .await
      .expect("archive unpacks");
  }
  println!(
    "chromium revision {} platform {}",
    object.revision, platform.folder
  );
  (
    install::chromium_executable_in(&install_dir).expect("executable"),
    snapshots::host_platform() != Some(platform),
  )
}

struct Started {
  pid: u32,
  port: u16,
}

/// Profiles are directories under `root`, started with the snapshot.
struct SnapshotHost {
  executable: PathBuf,
  extra: Vec<&'static str>,
  root: PathBuf,
  running: Mutex<HashMap<String, Started>>,
  scratch: Mutex<HashMap<String, tempfile::TempDir>>,
}

impl SnapshotHost {
  async fn launch(&self, key: &str, dir: &Path) -> Result<u16, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let port = WayfernManager::find_free_port()
      .await
      .map_err(|e| e.to_string())?;
    let user_data_dir = dir.to_string_lossy().to_string();
    let plan = LaunchPlan {
      user_data_dir: &user_data_dir,
      debugging_port: port,
      proxy: None,
      headless: true,
      ephemeral: false,
      extensions: &[],
      pages: &["about:blank"],
    };
    let started = chromium::start_with(&self.executable, &plan, &self.extra).await?;
    self.running.lock().unwrap().insert(
      key.to_string(),
      Started {
        pid: started.pid,
        port: started.port,
      },
    );
    Ok(port)
  }

  async fn halt(&self, key: &str) {
    let started = self.running.lock().unwrap().remove(key);
    if let Some(started) = started {
      WayfernManager::instance()
        .stop_browser_process(started.pid, Some(started.port))
        .await;
    }
  }
}

impl Drop for SnapshotHost {
  fn drop(&mut self) {
    for started in self.running.lock().unwrap().values() {
      #[cfg(unix)]
      let _ = nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(started.pid as i32),
        nix::sys::signal::Signal::SIGKILL,
      );
      #[cfg(windows)]
      crate::wayfern_manager::kill_browser_process(started.pid);
    }
  }
}

#[async_trait::async_trait]
impl BrowserHost for SnapshotHost {
  async fn start(&self, profile_id: &str) -> Result<u16, String> {
    let dir = self.root.join(profile_id);
    self.launch(profile_id, &dir).await
  }
  async fn stop(&self, profile_id: &str) {
    self.halt(profile_id).await;
  }
  async fn start_scratch(&self, _like: &str) -> Result<(String, u16), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let handle = uuid::Uuid::new_v4().to_string();
    let port = self.launch(&handle, dir.path()).await?;
    self.scratch.lock().unwrap().insert(handle.clone(), dir);
    Ok((handle, port))
  }
  async fn stop_scratch(&self, handle: &str) {
    self.halt(handle).await;
    self.scratch.lock().unwrap().remove(handle);
  }
}

fn task(scenario_id: &str) -> SessionTask {
  SessionTask {
    id: "integration".into(),
    name: "Integration".into(),
    target: Target::Group("group".into()),
    allowed_domains: vec![],
    scenario_id: scenario_id.into(),
    schedule: Schedule::Manual,
    concurrency: 2,
    retries: 1,
    time_limit_secs: 300,
    headless: true,
    paused: false,
    created_at: 0,
    updated_at: 0,
    next_run_at: None,
    last_run_at: None,
    last_status: None,
  }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "downloads a Chromium snapshot (~200 MB) and runs it"]
async fn builtin_scenarios_pass_in_real_chromium() {
  let scratch = tempfile::tempdir().unwrap();
  let work = std::env::var("JFT_CHROMIUM_WORKDIR")
    .map(PathBuf::from)
    .unwrap_or_else(|_| scratch.path().to_path_buf());
  std::fs::create_dir_all(&work).unwrap();
  let (executable, emulated) = chromium_executable(&work).await;
  let profiles = tempfile::tempdir().unwrap();
  let host = Arc::new(SnapshotHost {
    executable,
    extra: if emulated {
      vec!["--disable-gpu"]
    } else {
      vec![]
    },
    root: profiles.path().to_path_buf(),
    running: Mutex::new(HashMap::new()),
    scratch: Mutex::new(HashMap::new()),
  });
  let server = TestServer::start().await.unwrap();
  let allowlist = Arc::new(Allowlist::default().with_implicit(server.implicit_entries()));

  let mut failures = Vec::new();
  let mut runs = Vec::new();
  for scenario in builtin_scenarios() {
    let ctx = RunContext {
      allowlist: allowlist.clone(),
      placeholders: server.placeholders(),
      control: JobControl::new(),
    };
    let profile = scenario.id.replace(':', "-");
    let started = std::time::Instant::now();
    let outcome = run_profile(host.as_ref(), &profile, &scenario.steps, &ctx).await;
    let passed = outcome
      .steps
      .iter()
      .filter(|s| s.status == StepStatus::Passed)
      .count();
    println!(
      "{:<32} {passed}/{} steps passed, {} blocked, {} ms{}",
      scenario.id,
      outcome.steps.len(),
      outcome.violations.len(),
      started.elapsed().as_millis(),
      outcome
        .error
        .as_deref()
        .map(|e| format!(" error={e}"))
        .unwrap_or_default()
    );
    for step in outcome
      .steps
      .iter()
      .filter(|s| s.status != StepStatus::Passed)
    {
      println!(
        "    step {} {} [{}] {:?} reason={:?} observed={:?}",
        step.index, step.kind, step.label, step.status, step.reason, step.observed
      );
      failures.push(format!("{} step {} {}", scenario.id, step.index, step.kind));
    }
    if scenario.id == "builtin:allowlist_redirect" {
      let redirect = outcome
        .violations
        .iter()
        .find(|v| v.host == "cookie-bot-blocked.invalid" && v.step == Some(2))
        .unwrap_or_else(|| panic!("no recorded redirect violation: {:?}", outcome.violations));
      assert!(
        redirect.redirect,
        "the blocked request is a redirect hop: {redirect:?}"
      );
      assert!(BLOCKED_REDIRECT_TARGET.contains(&redirect.host));
      assert!(outcome
        .violations
        .iter()
        .any(|v| v.step == Some(3) && !v.redirect));
    } else {
      assert!(
        outcome.violations.is_empty(),
        "{} touched hosts off the list: {:?}",
        scenario.id,
        outcome.violations
      );
    }
    let mut run = new_run(
      &task(&scenario.id),
      &scenario,
      std::slice::from_ref(&profile),
      Trigger::Manual,
    );
    run.status = if outcome.failed_checks() || outcome.error.is_some() {
      RunStatus::Failed
    } else {
      RunStatus::Passed
    };
    run.profiles[0].steps = outcome.steps;
    run.profiles[0].violations = outcome.violations;
    run.profiles[0].status = run.status;
    runs.push(run);
  }

  // Wrong expectations fail: the checks above are not passing vacuously.
  let wrong: Vec<super::scenario::Step> = serde_json::from_str(
    r##"[
      { "type": "navigate", "url": "{{server}}/cookies/set?name=jft_ct_wrong&secure=1&max_age=60" },
      { "type": "expect_cookie", "name": "jft_ct_wrong", "secure": false },
      { "type": "expect_cookie", "name": "jft_ct_wrong", "expires_in": { "min_secs": 3000, "max_secs": 4000 } },
      { "type": "expect_no_cookie", "name": "jft_ct_wrong" },
      { "type": "expect_element", "selector": "#not-there" },
      { "type": "expect_blocked", "url": "{{server}}/echo" },
      { "type": "navigate", "url": "http://cookie-bot-blocked.invalid/" },
      { "type": "click", "selector": "#missing" }
    ]"##,
  )
  .unwrap();
  let ctx = RunContext {
    allowlist: allowlist.clone(),
    placeholders: server.placeholders(),
    control: JobControl::new(),
  };
  let outcome = run_profile(host.as_ref(), "negative", &wrong, &ctx).await;
  let reasons: Vec<_> = outcome
    .steps
    .iter()
    .map(|s| (s.status, s.reason.clone()))
    .collect();
  println!("negative scenario: {reasons:?}");
  assert_eq!(outcome.steps[0].status, StepStatus::Passed);
  for (index, reason) in [
    (1, "attribute:secure"),
    (2, "attribute:expires"),
    (3, "cookie_present"),
    (4, "element_missing"),
    (5, "not_blocked"),
    (6, "blocked_by_allowlist"),
    (7, "element_missing"),
  ] {
    assert_eq!(
      outcome.steps[index].status,
      StepStatus::Failed,
      "step {index}"
    );
    assert_eq!(
      outcome.steps[index].reason.as_deref(),
      Some(reason),
      "step {index}"
    );
  }
  assert!(outcome.error.is_none());

  // A group job through the runner: two profiles at once, isolation and
  // clearing in each.
  let isolation = builtin_scenarios()
    .into_iter()
    .find(|s| s.id == "builtin:isolation")
    .unwrap();
  let group_task = task(&isolation.id);
  let run = new_run(
    &group_task,
    &isolation,
    &["group-a".into(), "group-b".into()],
    Trigger::Manual,
  );
  let spec = JobSpec {
    task: group_task,
    scenario: isolation,
    placeholders: server.placeholders(),
    implicit: server.implicit_entries(),
  };
  let job = run_job(host.clone(), spec, run, JobControl::new(), Arc::new(|_| {})).await;
  println!(
    "runner group job: {} with {} profiles, checks {:?}",
    job.status.as_str(),
    job.profiles.len(),
    job.check_counts()
  );
  assert_eq!(job.status, RunStatus::Passed, "{job:#?}");
  runs.push(job);

  // Reports carry names and attributes, never what the server issued.
  let issued = super::test_server::issued_values();
  assert!(
    issued.len() > 50,
    "the server issued {} values",
    issued.len()
  );
  let password = server.placeholders().test_password;
  for format in [ReportFormat::Json, ReportFormat::Csv, ReportFormat::Html] {
    let text = export(&runs, format, "Integration").unwrap();
    assert!(
      text.contains("jft_ct_m_ma_s_h_strict"),
      "{format:?} lost names"
    );
    assert!(
      !text.contains(&password),
      "{format:?} leaks the test password"
    );
    for value in &issued {
      assert!(
        !text.contains(value.as_str()),
        "{format:?} leaks a cookie value"
      );
    }
    println!("{format:?} report: {} bytes, no values", text.len());
  }

  assert!(
    host.running.lock().unwrap().is_empty(),
    "browsers left running"
  );
  server.stop();
  assert!(failures.is_empty(), "failed steps: {failures:#?}");
}
