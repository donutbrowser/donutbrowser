//! Cookie Bot: functional tests of browser sessions on the person's own (or
//! explicitly allowed) web resources and on a built-in local test server.
//!
//! A task runs a declarative scenario (navigate, click, fill, cookie and
//! session checks, restart, isolation) in one profile or a group, on
//! demand or on a schedule. Every request the browser makes, each redirect
//! hop included, is checked against the task's domain allowlist; anything
//! else is blocked and recorded. Results keep cookie names and attributes,
//! never values.
//!
//! It does not warm accounts, imitate people, hide automation or get past
//! CAPTCHAs: the browser runs as it is and the steps act directly.

pub mod allowlist;
pub mod browser;
pub mod executor;
mod host;
pub mod model;
pub mod report;
pub mod runner;
pub mod scenario;
pub mod schedule;
pub mod store;
pub mod test_server;

#[cfg(test)]
mod integration_test;

use executor::{BrowserHost, JobControl};
use model::{not_found, now_ms, Invalid, RunStatus, SessionRun, Trigger};
use report::{ReportFormat, SessionStats};
use scenario::Scenario;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use store::{SessionTask, Settings, Store, Target, TaskDraft};

const CHANGED_EVENT: &str = "session-tests-changed";
const SCHEDULER_TICK: Duration = Duration::from_secs(20);

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

struct State {
  store: Store,
  controls: HashMap<String, JobControl>,
  queue: VecDeque<String>,
  running: usize,
}

static STATE: LazyLock<Mutex<Option<State>>> = LazyLock::new(|| Mutex::new(None));

/// The state, loaded from disk on first use.
fn state() -> MutexGuard<'static, Option<State>> {
  let mut guard = STATE.lock().unwrap_or_else(|p| p.into_inner());
  if guard.is_none() {
    *guard = Some(State {
      store: Store::load(Store::default_dir()),
      controls: HashMap::new(),
      queue: VecDeque::new(),
      running: 0,
    });
  }
  guard
}

fn with_state<T>(work: impl FnOnce(&mut State) -> T) -> T {
  let mut guard = state();
  work(guard.as_mut().expect("loaded above"))
}

fn changed() {
  let _ = crate::events::emit(CHANGED_EVENT, serde_json::json!({}));
}

/// Called once at startup: launches need the app handle, and scheduled
/// tasks start from here.
pub fn init(app: &tauri::AppHandle) {
  let _ = APP.set(app.clone());
  tauri::async_runtime::spawn(async {
    loop {
      tokio::time::sleep(SCHEDULER_TICK).await;
      fire_due_tasks(now_ms()).await;
    }
  });
}

fn profiles_of(target: &Target) -> Result<Vec<String>, String> {
  let profiles = crate::profile::ProfileManager::instance()
    .list_profiles()
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  let ids: Vec<String> = match target {
    Target::Profile(id) => profiles
      .iter()
      .filter(|p| &p.id.to_string() == id)
      .map(|p| p.id.to_string())
      .collect(),
    Target::Group(group) => profiles
      .iter()
      .filter(|p| p.group_id.as_deref() == Some(group.as_str()))
      .map(|p| p.id.to_string())
      .collect(),
  };
  if ids.is_empty() {
    return Err(Invalid::new("target", "no_profiles").to_error());
  }
  Ok(ids)
}

/// Queue a run of `task_id` and start what the parallel limit allows.
fn enqueue(task_id: &str, trigger: Trigger) -> Result<SessionRun, String> {
  let (task, scenario) = with_state(|s| {
    let task = s
      .store
      .task(task_id)
      .cloned()
      .ok_or_else(|| not_found("task"))?;
    let scenario = s
      .store
      .scenario(&task.scenario_id)
      .ok_or_else(|| not_found("scenario"))?;
    Ok::<_, String>((task, scenario))
  })?;
  let profiles = profiles_of(&task.target)?;
  let run = runner::new_run(&task, &scenario, &profiles, trigger);
  with_state(|s| {
    if s
      .store
      .runs
      .iter()
      .any(|r| r.task_id == task.id && !r.status.is_finished())
    {
      return Err(crate::backend_error("SESSION_TEST_BUSY"));
    }
    s.store.runs.push(run.clone());
    s.controls.insert(run.id.clone(), JobControl::new());
    s.queue.push_back(run.id.clone());
    s.store.save_runs()
  })?;
  log::info!(
    "Session test run queued run={} task={} trigger={:?} profiles={}",
    run.id,
    task.id,
    trigger,
    profiles.len()
  );
  pump();
  changed();
  Ok(run)
}

/// Start queued jobs while the parallel limit allows.
fn pump() {
  enum Next {
    Start(Box<(SessionRun, SessionTask, Scenario, JobControl)>),
    /// Its task or scenario is gone: the run ends without starting.
    Drop(String),
    Idle,
  }
  loop {
    let next = with_state(|s| {
      if s.running >= s.store.settings.max_parallel_jobs as usize {
        return Next::Idle;
      }
      let Some(run_id) = s.queue.pop_front() else {
        return Next::Idle;
      };
      let run = s.store.runs.iter().find(|r| r.id == run_id).cloned();
      let task = run.as_ref().and_then(|r| s.store.task(&r.task_id).cloned());
      let scenario = run.as_ref().and_then(|r| s.store.scenario(&r.scenario_id));
      let control = s.controls.get(&run_id).cloned();
      match (run, task, scenario, control) {
        (Some(run), Some(task), Some(scenario), Some(control)) => {
          s.running += 1;
          Next::Start(Box::new((run, task, scenario, control)))
        }
        _ => {
          s.controls.remove(&run_id);
          if let Some(slot) = s.store.runs.iter_mut().find(|r| r.id == run_id) {
            for profile in &mut slot.profiles {
              profile.status = RunStatus::Stopped;
            }
            slot.status = RunStatus::Stopped;
            slot.finished_at = Some(now_ms());
          }
          let _ = s.store.save_runs();
          Next::Drop(run_id)
        }
      }
    });
    match next {
      Next::Start(job) => {
        let (run, task, scenario, control) = *job;
        tauri::async_runtime::spawn(execute(run, task, scenario, control));
      }
      Next::Drop(run_id) => log::info!("Session test run dropped, its task is gone run={run_id}"),
      Next::Idle => return,
    }
  }
}

fn store_run(run: &SessionRun) {
  with_state(|s| {
    if let Some(slot) = s.store.runs.iter_mut().find(|r| r.id == run.id) {
      // A pause shows on the run while its profiles keep their own state.
      let paused = slot.status == RunStatus::Paused && run.status == RunStatus::Running;
      *slot = run.clone();
      if paused {
        slot.status = RunStatus::Paused;
      }
    }
    if let Err(e) = s.store.save_runs() {
      log::warn!("Session test runs not saved err=\"{e}\"");
    }
  });
  changed();
}

async fn execute(run: SessionRun, task: SessionTask, scenario: Scenario, control: JobControl) {
  let run_id = run.id.clone();
  let finished = match (test_server::shared().await, APP.get()) {
    (Ok(server), Some(app)) => {
      let host: Arc<dyn BrowserHost> = Arc::new(host::AppHost::new(app.clone(), task.headless));
      let spec = runner::JobSpec {
        task: task.clone(),
        scenario,
        placeholders: server.placeholders(),
        implicit: server.implicit_entries(),
      };
      runner::run_job(host, spec, run, control, Arc::new(store_run)).await
    }
    (server, _) => {
      let error = server
        .err()
        .unwrap_or_else(|| crate::backend_error("SESSION_TEST_SERVER_FAILED"));
      let mut run = run;
      for profile in &mut run.profiles {
        profile.status = RunStatus::Error;
        profile.error = Some(error.clone());
      }
      run.settle();
      run.started_at = Some(now_ms());
      run.finished_at = Some(now_ms());
      run
    }
  };
  store_run(&finished);
  with_state(|s| {
    s.running = s.running.saturating_sub(1);
    s.controls.remove(&run_id);
    if let Some(task) = s.store.tasks.iter_mut().find(|t| t.id == finished.task_id) {
      task.last_run_at = finished.finished_at;
      task.last_status = Some(finished.status);
    }
    let _ = s.store.save_tasks();
  });
  pump();
  changed();
}

/// Queue every scheduled task that is due and not already queued or running.
async fn fire_due_tasks(now: u64) {
  let due: Vec<String> = with_state(|s| {
    if !s.store.settings.scheduler_enabled {
      return Vec::new();
    }
    let mut due = Vec::new();
    let busy: Vec<String> = s
      .store
      .runs
      .iter()
      .filter(|r| !r.status.is_finished())
      .map(|r| r.task_id.clone())
      .collect();
    for task in &mut s.store.tasks {
      let Some(at) = task.next_run_at else {
        continue;
      };
      if task.paused || at > now {
        continue;
      }
      task.next_run_at = schedule::next_run_ms(&task.schedule, now);
      if !busy.contains(&task.id) {
        due.push(task.id.clone());
      }
    }
    if !due.is_empty() {
      let _ = s.store.save_tasks();
    }
    due
  });
  for task_id in due {
    if let Err(e) = enqueue(&task_id, Trigger::Schedule) {
      log::warn!(
        "Scheduled session test not queued task={task_id} err=\"{}\"",
        crate::log_redaction::text(&e)
      );
    }
  }
}

// ---- Commands ----

#[tauri::command]
pub fn list_session_tasks() -> Vec<SessionTask> {
  with_state(|s| s.store.tasks.clone())
}

#[tauri::command]
pub fn save_session_task(task: TaskDraft) -> Result<SessionTask, String> {
  let saved = with_state(|s| {
    let saved = s.store.put_task(task).map_err(|e| e.to_error())?;
    s.store.save_tasks()?;
    Ok::<_, String>(saved)
  })?;
  log::info!("Session test task saved task={}", saved.id);
  changed();
  Ok(saved)
}

#[tauri::command]
pub fn delete_session_task(task_id: String) -> Result<(), String> {
  with_state(|s| {
    let before = s.store.tasks.len();
    s.store.tasks.retain(|t| t.id != task_id);
    if s.store.tasks.len() == before {
      return Err(not_found("task"));
    }
    let runs: Vec<String> = s
      .store
      .runs
      .iter()
      .filter(|r| r.task_id == task_id && !r.status.is_finished())
      .map(|r| r.id.clone())
      .collect();
    for run_id in runs {
      if let Some(position) = s.queue.iter().position(|id| id == &run_id) {
        s.queue.remove(position);
        s.controls.remove(&run_id);
        if let Some(slot) = s.store.runs.iter_mut().find(|r| r.id == run_id) {
          for profile in &mut slot.profiles {
            profile.status = RunStatus::Stopped;
          }
          slot.status = RunStatus::Stopped;
          slot.finished_at = Some(now_ms());
        }
      } else if let Some(control) = s.controls.get(&run_id) {
        control.stop();
      }
    }
    s.store.save_runs()?;
    s.store.save_tasks()
  })?;
  log::info!("Session test task deleted task={task_id}");
  changed();
  Ok(())
}

#[tauri::command]
pub fn set_session_task_paused(task_id: String, paused: bool) -> Result<SessionTask, String> {
  let task = with_state(|s| {
    let task = s
      .store
      .tasks
      .iter_mut()
      .find(|t| t.id == task_id)
      .ok_or_else(|| not_found("task"))?;
    task.paused = paused;
    // A resumed schedule starts counting from now, not from what it missed.
    if !paused {
      task.next_run_at = schedule::next_run_ms(&task.schedule, now_ms());
    }
    let task = task.clone();
    s.store.save_tasks()?;
    Ok::<_, String>(task)
  })?;
  changed();
  Ok(task)
}

#[tauri::command]
pub fn list_session_scenarios() -> Vec<Scenario> {
  with_state(|s| s.store.all_scenarios())
}

#[tauri::command]
pub fn save_session_scenario(json: String) -> Result<Scenario, String> {
  let draft = scenario::parse_draft(&json).map_err(|e| e.to_error())?;
  let saved = with_state(|s| {
    let saved = s.store.put_scenario(draft).map_err(|e| e.to_error())?;
    s.store.save_scenarios()?;
    Ok::<_, String>(saved)
  })?;
  changed();
  Ok(saved)
}

#[tauri::command]
pub fn delete_session_scenario(scenario_id: String) -> Result<(), String> {
  with_state(|s| {
    s.store
      .remove_scenario(&scenario_id)
      .map_err(|e| e.to_error())?;
    s.store.save_scenarios()
  })?;
  changed();
  Ok(())
}

#[tauri::command]
pub fn run_session_task(task_id: String) -> Result<SessionRun, String> {
  enqueue(&task_id, Trigger::Manual)
}

fn run_by_id(s: &State, run_id: &str) -> Result<SessionRun, String> {
  s.store
    .runs
    .iter()
    .find(|r| r.id == run_id)
    .cloned()
    .ok_or_else(|| not_found("run"))
}

#[tauri::command]
pub fn pause_session_run(run_id: String) -> Result<SessionRun, String> {
  let run = with_state(|s| {
    let run = run_by_id(s, &run_id)?;
    if run.status != RunStatus::Running {
      return Err(Invalid::new("run", "not_running").to_error());
    }
    if let Some(control) = s.controls.get(&run_id) {
      control.pause();
    }
    let slot = s.store.runs.iter_mut().find(|r| r.id == run_id);
    if let Some(slot) = slot {
      slot.status = RunStatus::Paused;
    }
    run_by_id(s, &run_id)
  })?;
  log::info!("Session test run paused run={run_id}");
  changed();
  Ok(run)
}

#[tauri::command]
pub fn resume_session_run(run_id: String) -> Result<SessionRun, String> {
  let run = with_state(|s| {
    let run = run_by_id(s, &run_id)?;
    if run.status != RunStatus::Paused {
      return Err(Invalid::new("run", "not_paused").to_error());
    }
    if let Some(control) = s.controls.get(&run_id) {
      control.resume();
    }
    if let Some(slot) = s.store.runs.iter_mut().find(|r| r.id == run_id) {
      slot.status = RunStatus::Running;
    }
    run_by_id(s, &run_id)
  })?;
  log::info!("Session test run resumed run={run_id}");
  changed();
  Ok(run)
}

#[tauri::command]
pub fn stop_session_run(run_id: String) -> Result<SessionRun, String> {
  let run = with_state(|s| {
    let run = run_by_id(s, &run_id)?;
    if run.status.is_finished() {
      return Ok(run);
    }
    if let Some(position) = s.queue.iter().position(|id| id == &run_id) {
      // Never started: it ends here.
      s.queue.remove(position);
      s.controls.remove(&run_id);
      if let Some(slot) = s.store.runs.iter_mut().find(|r| r.id == run_id) {
        for profile in &mut slot.profiles {
          profile.status = RunStatus::Stopped;
        }
        slot.status = RunStatus::Stopped;
        slot.finished_at = Some(now_ms());
      }
      s.store.save_runs()?;
    } else if let Some(control) = s.controls.get(&run_id) {
      control.stop();
    }
    run_by_id(s, &run_id)
  })?;
  log::info!("Session test run stop requested run={run_id}");
  changed();
  Ok(run)
}

#[tauri::command]
pub fn list_session_runs() -> Vec<SessionRun> {
  with_state(|s| s.store.runs.clone())
}

/// Remove finished runs from the history. Returns how many went.
#[tauri::command]
pub fn clear_session_runs() -> Result<usize, String> {
  let removed = with_state(|s| {
    let before = s.store.runs.len();
    s.store.runs.retain(|r| !r.status.is_finished());
    let removed = before - s.store.runs.len();
    s.store.save_runs()?;
    Ok::<_, String>(removed)
  })?;
  changed();
  Ok(removed)
}

#[tauri::command]
pub fn get_session_test_stats() -> SessionStats {
  with_state(|s| {
    let active = s.store.tasks.iter().filter(|t| !t.paused).count();
    report::stats(s.store.tasks.len(), active, &s.store.runs)
  })
}

#[tauri::command]
pub fn export_session_report(
  run_ids: Vec<String>,
  format: ReportFormat,
  title: String,
) -> Result<String, String> {
  let runs: Vec<SessionRun> = with_state(|s| {
    s.store
      .runs
      .iter()
      .filter(|r| run_ids.is_empty() || run_ids.contains(&r.id))
      .cloned()
      .collect()
  });
  report::export(&runs, format, &title)
}

#[tauri::command]
pub fn get_session_test_settings() -> Settings {
  with_state(|s| s.store.settings.clone())
}

#[tauri::command]
pub fn save_session_test_settings(settings: Settings) -> Result<Settings, String> {
  settings.validate().map_err(|e| e.to_error())?;
  with_state(|s| {
    s.store.settings = settings.clone();
    s.store.save_settings()
  })?;
  pump();
  changed();
  Ok(settings)
}

#[derive(Debug, Clone, Serialize)]
pub struct TestServerInfo {
  pub base_url: String,
  pub alt_url: String,
  pub test_user: String,
}

#[tauri::command]
pub async fn get_session_test_server() -> Result<TestServerInfo, String> {
  let server = test_server::shared().await?;
  Ok(TestServerInfo {
    base_url: server.base_url(),
    alt_url: server.alt_url(),
    test_user: test_server::TEST_USER_NAME.to_string(),
  })
}
