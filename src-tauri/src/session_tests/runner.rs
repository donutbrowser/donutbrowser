//! Jobs: a run of one task over its profiles, with a profile concurrency
//! limit, retries on technical errors and a time limit per attempt. Jobs wait
//! in a queue and at most `max_parallel_jobs` run at once.

use super::allowlist::{Allowlist, Entry};
use super::executor::{self, BrowserHost, JobControl, RunContext};
use super::model::{now_ms, ProfileRun, RunStatus, SessionRun, Trigger};
use super::scenario::{Placeholders, Scenario};
use super::store::SessionTask;
use futures_util::StreamExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(not(test))]
const RETRY_BACKOFF: Duration = Duration::from_secs(2);
#[cfg(test)]
const RETRY_BACKOFF: Duration = Duration::from_millis(10);
const TIMER_TICK: Duration = Duration::from_millis(250);

/// What one job needs besides its run record.
pub struct JobSpec {
  pub task: SessionTask,
  pub scenario: Scenario,
  pub placeholders: Placeholders,
  pub implicit: Vec<Entry>,
}

/// Cancel `control` once `limit` of unpaused time has passed. Returns
/// whether it fired.
fn start_timer(
  control: JobControl,
  limit: Duration,
) -> (tokio::task::JoinHandle<()>, Arc<AtomicBool>) {
  let fired = Arc::new(AtomicBool::new(false));
  let flag = fired.clone();
  let task = tokio::spawn(async move {
    let mut spent = Duration::ZERO;
    while spent < limit {
      tokio::select! {
        _ = tokio::time::sleep(TIMER_TICK) => {}
        _ = control.stopped() => return,
      }
      if !control.is_paused() {
        spent += TIMER_TICK;
      }
    }
    flag.store(true, Ordering::SeqCst);
    control.stop();
  });
  (task, fired)
}

fn time_limit_error(secs: u64) -> String {
  serde_json::json!({ "code": "SESSION_TEST_TIME_LIMIT", "params": { "seconds": secs.to_string() } })
    .to_string()
}

fn stopped_profile(profile: &mut ProfileRun) {
  profile.status = RunStatus::Stopped;
  profile.finished_at.get_or_insert_with(now_ms);
}

/// One profile: attempts until it passes or fails its checks, is stopped,
/// runs out of time, or runs out of retries.
async fn run_profile(
  host: Arc<dyn BrowserHost>,
  spec: &JobSpec,
  allowlist: Arc<Allowlist>,
  profile_id: String,
  control: JobControl,
  update: &(dyn Fn(ProfileRun) + Send + Sync),
) -> ProfileRun {
  let mut record = ProfileRun::queued(&profile_id);
  let limit = Duration::from_secs(spec.task.time_limit_secs);
  for attempt in 1..=spec.task.retries + 1 {
    if !control.checkpoint().await {
      stopped_profile(&mut record);
      return record;
    }
    record.attempts = attempt;
    record.status = RunStatus::Running;
    record.started_at.get_or_insert_with(now_ms);
    update(record.clone());
    let attempt_control = control.child();
    let (timer, timed_out) = start_timer(attempt_control.clone(), limit);
    let ctx = RunContext {
      allowlist: allowlist.clone(),
      placeholders: spec.placeholders.clone(),
      control: attempt_control,
    };
    let outcome =
      executor::run_profile(host.as_ref(), &profile_id, &spec.scenario.steps, &ctx).await;
    timer.abort();
    record.steps = outcome.steps.clone();
    record.violations = outcome.violations.clone();
    record.finished_at = Some(now_ms());
    if timed_out.load(Ordering::SeqCst) {
      record.status = RunStatus::TimedOut;
      record.error = Some(time_limit_error(spec.task.time_limit_secs));
      return record;
    }
    if outcome.stopped || control.is_stopped() {
      stopped_profile(&mut record);
      return record;
    }
    match outcome.error {
      Some(error) => {
        record.status = RunStatus::Error;
        record.error = Some(error);
        if attempt <= spec.task.retries {
          log::debug!(
            "Session test attempt failed, retrying profile={profile_id} attempt={attempt}"
          );
          update(record.clone());
          tokio::select! {
            _ = tokio::time::sleep(RETRY_BACKOFF * attempt) => {}
            _ = control.stopped() => {}
          }
          continue;
        }
        return record;
      }
      None => {
        record.error = None;
        record.status = if outcome.failed_checks() {
          RunStatus::Failed
        } else {
          RunStatus::Passed
        };
        return record;
      }
    }
  }
  record
}

/// Run a whole job. `update` is called with the run each time a profile
/// changes state; the finished run is returned.
pub async fn run_job(
  host: Arc<dyn BrowserHost>,
  spec: JobSpec,
  mut run: SessionRun,
  control: JobControl,
  update: Arc<dyn Fn(&SessionRun) + Send + Sync>,
) -> SessionRun {
  let started = std::time::Instant::now();
  run.status = RunStatus::Running;
  run.started_at = Some(now_ms());
  update(&run);
  let allowlist = Arc::new(spec.task.allowlist().with_implicit(spec.implicit.clone()));
  let shared = Arc::new(Mutex::new(run));
  let concurrency = spec.task.concurrency.max(1) as usize;
  let profile_ids: Vec<String> = shared
    .lock()
    .unwrap_or_else(|p| p.into_inner())
    .profiles
    .iter()
    .map(|p| p.profile_id.clone())
    .collect();
  let spec = &spec;
  futures_util::stream::iter(profile_ids)
    .map(|profile_id| {
      let host = host.clone();
      let allowlist = allowlist.clone();
      let control = control.clone();
      let shared = shared.clone();
      let update = update.clone();
      async move {
        let publish = {
          let shared = shared.clone();
          let update = update.clone();
          move |profile: ProfileRun| {
            let snapshot = {
              let mut run = shared.lock().unwrap_or_else(|p| p.into_inner());
              if let Some(slot) = run
                .profiles
                .iter_mut()
                .find(|p| p.profile_id == profile.profile_id)
              {
                *slot = profile;
              }
              run.clone()
            };
            update(&snapshot);
          }
        };
        let record = run_profile(host, spec, allowlist, profile_id, control, &publish).await;
        if matches!(record.status, RunStatus::Error | RunStatus::TimedOut) {
          log::warn!(
            "Session test profile run failed profile={} status={} attempts={} err=\"{}\"",
            record.profile_id,
            record.status.as_str(),
            record.attempts,
            crate::log_redaction::text(record.error.as_deref().unwrap_or_default())
          );
        }
        publish(record);
      }
    })
    .buffer_unordered(concurrency)
    .collect::<Vec<()>>()
    .await;
  let mut run = shared.lock().unwrap_or_else(|p| p.into_inner()).clone();
  for profile in &mut run.profiles {
    if !profile.status.is_finished() {
      stopped_profile(profile);
    }
  }
  run.settle();
  run.finished_at = Some(now_ms());
  let (passed, failed) = run.check_counts();
  log::info!(
    "Session test run finished run={} task={} status={} profiles={} checks_passed={passed} checks_failed={failed} violations={} elapsed_ms={}",
    run.id,
    run.task_id,
    run.status.as_str(),
    run.profiles.len(),
    run.violation_count(),
    started.elapsed().as_millis()
  );
  update(&run);
  run
}

/// A new, queued run of `task` over `profile_ids`.
pub fn new_run(
  task: &SessionTask,
  scenario: &Scenario,
  profile_ids: &[String],
  trigger: Trigger,
) -> SessionRun {
  SessionRun {
    id: uuid::Uuid::new_v4().to_string(),
    task_id: task.id.clone(),
    task_name: task.name.clone(),
    scenario_id: scenario.id.clone(),
    scenario_name: scenario.name.clone(),
    trigger,
    status: RunStatus::Queued,
    queued_at: now_ms(),
    started_at: None,
    finished_at: None,
    profiles: profile_ids
      .iter()
      .map(|id| ProfileRun::queued(id))
      .collect(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::session_tests::scenario::{builtin_by_id, Step};
  use crate::session_tests::schedule::Schedule;
  use crate::session_tests::store::Target;
  use std::sync::atomic::AtomicU32;

  /// A host whose browsers never start, or start only after a delay.
  struct FakeHost {
    starts: AtomicU32,
    delay: Duration,
    fail: bool,
  }

  #[async_trait::async_trait]
  impl BrowserHost for FakeHost {
    async fn start(&self, _profile_id: &str) -> Result<u16, String> {
      self.starts.fetch_add(1, Ordering::SeqCst);
      tokio::time::sleep(self.delay).await;
      if self.fail {
        Err(crate::backend_error_with_detail(
          "SESSION_TEST_BROWSER_FAILED",
          "no browser",
        ))
      } else {
        // Nothing listens there: the connection fails as a technical error.
        Ok(1)
      }
    }
    async fn stop(&self, _profile_id: &str) {}
    async fn start_scratch(&self, _like: &str) -> Result<(String, u16), String> {
      Err("unsupported".into())
    }
    async fn stop_scratch(&self, _handle: &str) {}
  }

  fn task(retries: u32, time_limit_secs: u64, concurrency: u32) -> SessionTask {
    SessionTask {
      id: "task".into(),
      name: "Task".into(),
      target: Target::Group("g".into()),
      allowed_domains: vec![],
      scenario_id: "builtin:secure".into(),
      schedule: Schedule::Manual,
      concurrency,
      retries,
      time_limit_secs,
      headless: true,
      paused: false,
      created_at: 0,
      updated_at: 0,
      next_run_at: None,
      last_run_at: None,
      last_status: None,
    }
  }

  fn spec(task: SessionTask) -> JobSpec {
    JobSpec {
      scenario: builtin_by_id(&task.scenario_id).unwrap(),
      task,
      placeholders: Placeholders {
        server: "http://127.0.0.1:1".into(),
        server_alt: "http://localhost:1".into(),
        test_user: "u".into(),
        test_password: "p".into(),
      },
      implicit: vec![],
    }
  }

  fn host(delay_ms: u64, fail: bool) -> Arc<FakeHost> {
    Arc::new(FakeHost {
      starts: AtomicU32::new(0),
      delay: Duration::from_millis(delay_ms),
      fail,
    })
  }

  fn no_updates() -> Arc<dyn Fn(&SessionRun) + Send + Sync> {
    Arc::new(|_| {})
  }

  #[tokio::test]
  async fn technical_errors_are_retried_up_to_the_limit() {
    let host = host(0, true);
    let task = task(2, 60, 2);
    let spec = spec(task.clone());
    let run = new_run(
      &task,
      &spec.scenario,
      &["a".into(), "b".into()],
      Trigger::Manual,
    );
    let done = run_job(host.clone(), spec, run, JobControl::new(), no_updates()).await;
    assert_eq!(done.status, RunStatus::Error);
    assert_eq!(host.starts.load(Ordering::SeqCst), 6);
    for profile in &done.profiles {
      assert_eq!(profile.attempts, 3);
      assert_eq!(profile.status, RunStatus::Error);
      assert!(profile
        .error
        .as_deref()
        .unwrap()
        .contains("SESSION_TEST_BROWSER_FAILED"));
      assert!(profile
        .steps
        .iter()
        .all(|s| s.status == crate::session_tests::model::StepStatus::Skipped));
    }
    assert!(done.finished_at.is_some());
  }

  #[tokio::test]
  async fn the_time_limit_ends_an_attempt_without_a_retry() {
    let host = host(1_500, false);
    let task = task(3, 1, 1);
    let spec = spec(task.clone());
    let run = new_run(&task, &spec.scenario, &["a".into()], Trigger::Manual);
    let done = run_job(host.clone(), spec, run, JobControl::new(), no_updates()).await;
    // The start is let finish; the timer has fired by then and nothing more runs.
    assert_eq!(done.profiles[0].status, RunStatus::TimedOut);
    assert_eq!(done.status, RunStatus::TimedOut);
    assert_eq!(host.starts.load(Ordering::SeqCst), 1);
    assert!(done.profiles[0]
      .error
      .as_deref()
      .unwrap()
      .contains("SESSION_TEST_TIME_LIMIT"));
  }

  #[tokio::test]
  async fn a_stopped_job_stops_every_profile_and_a_paused_one_waits() {
    let host = host(0, true);
    let task = task(5, 60, 1);
    let spec = spec(task.clone());
    let run = new_run(
      &task,
      &spec.scenario,
      &["a".into(), "b".into()],
      Trigger::Manual,
    );
    let control = JobControl::new();
    control.pause();
    let updates = Arc::new(Mutex::new(Vec::new()));
    let seen = updates.clone();
    let job = tokio::spawn(run_job(
      host.clone(),
      spec,
      run,
      control.clone(),
      Arc::new(move |run: &SessionRun| seen.lock().unwrap().push(run.status)),
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
      host.starts.load(Ordering::SeqCst),
      0,
      "a paused job starts nothing"
    );
    control.stop();
    let done = job.await.unwrap();
    assert_eq!(done.status, RunStatus::Stopped);
    assert!(done.profiles.iter().all(|p| p.status == RunStatus::Stopped));
    assert_eq!(updates.lock().unwrap().first(), Some(&RunStatus::Running));
  }

  #[tokio::test]
  async fn concurrency_limits_profiles_in_flight() {
    let host = host(300, true);
    let task = task(0, 60, 2);
    let spec = spec(task.clone());
    let ids: Vec<String> = (0..4).map(|i| format!("p{i}")).collect();
    let run = new_run(&task, &spec.scenario, &ids, Trigger::Manual);
    let job = tokio::spawn(run_job(
      host.clone(),
      spec,
      run,
      JobControl::new(),
      no_updates(),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(host.starts.load(Ordering::SeqCst), 2);
    let done = job.await.unwrap();
    assert_eq!(host.starts.load(Ordering::SeqCst), 4);
    assert_eq!(done.profiles.len(), 4);
  }

  #[test]
  fn a_new_run_is_queued_with_one_record_per_profile() {
    let task = task(0, 60, 1);
    let scenario = Scenario {
      id: "s".into(),
      name: "S".into(),
      description: String::new(),
      builtin: false,
      steps: vec![Step::RestartBrowser],
      updated_at: 0,
    };
    let run = new_run(
      &task,
      &scenario,
      &["a".into(), "b".into()],
      Trigger::Schedule,
    );
    assert_eq!(run.status, RunStatus::Queued);
    assert_eq!(run.trigger, Trigger::Schedule);
    assert_eq!(run.profiles.len(), 2);
    assert!(run.profiles.iter().all(|p| p.status == RunStatus::Queued));
  }
}
