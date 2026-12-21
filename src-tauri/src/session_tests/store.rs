//! Tasks, custom scenarios, run history and settings, kept as JSON files in
//! `<data dir>/session_tests/`, each written whole or not at all.

use super::allowlist::{self, Allowlist};
use super::model::{now_ms, storage_failed, Invalid, RunStatus, SessionRun};
use super::scenario::{self, Scenario, ScenarioDraft, BUILTIN_PREFIX};
use super::schedule::{next_run_ms, Schedule};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_CONCURRENCY: u32 = 8;
pub const MAX_RETRIES: u32 = 5;
pub const MIN_TIME_LIMIT_SECS: u64 = 10;
pub const MAX_TIME_LIMIT_SECS: u64 = 3600;
const MAX_DOMAINS: usize = 100;
const MAX_TASK_NAME: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Target {
  Profile(String),
  Group(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionTask {
  pub id: String,
  pub name: String,
  pub target: Target,
  #[serde(default)]
  pub allowed_domains: Vec<String>,
  pub scenario_id: String,
  #[serde(default)]
  pub schedule: Schedule,
  pub concurrency: u32,
  pub retries: u32,
  pub time_limit_secs: u64,
  pub headless: bool,
  #[serde(default)]
  pub paused: bool,
  pub created_at: u64,
  pub updated_at: u64,
  #[serde(default)]
  pub next_run_at: Option<u64>,
  #[serde(default)]
  pub last_run_at: Option<u64>,
  #[serde(default)]
  pub last_status: Option<RunStatus>,
}

impl SessionTask {
  pub fn allowlist(&self) -> Allowlist {
    Allowlist::new(allowlist::validate(&self.allowed_domains).unwrap_or_default())
  }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDraft {
  #[serde(default)]
  pub id: Option<String>,
  pub name: String,
  pub target: Target,
  #[serde(default)]
  pub allowed_domains: Vec<String>,
  pub scenario_id: String,
  #[serde(default)]
  pub schedule: Schedule,
  pub concurrency: u32,
  pub retries: u32,
  pub time_limit_secs: u64,
  pub headless: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
  /// Jobs (runs) that may run at once across all tasks.
  pub max_parallel_jobs: u32,
  /// Finished runs kept in the history.
  pub history_limit: u32,
  /// Whether scheduled tasks start by themselves.
  pub scheduler_enabled: bool,
}

impl Default for Settings {
  fn default() -> Self {
    Self {
      max_parallel_jobs: 2,
      history_limit: 200,
      scheduler_enabled: true,
    }
  }
}

impl Settings {
  pub fn validate(&self) -> Result<(), Invalid> {
    if !(1..=MAX_CONCURRENCY).contains(&self.max_parallel_jobs) {
      return Err(Invalid::new("max_parallel_jobs", "out_of_range"));
    }
    if !(10..=1000).contains(&self.history_limit) {
      return Err(Invalid::new("history_limit", "out_of_range"));
    }
    Ok(())
  }
}

pub struct Store {
  dir: PathBuf,
  pub tasks: Vec<SessionTask>,
  pub scenarios: Vec<Scenario>,
  pub runs: Vec<SessionRun>,
  pub settings: Settings,
}

fn read_json<T: DeserializeOwned + Default>(path: &Path) -> T {
  let Ok(bytes) = std::fs::read(path) else {
    return T::default();
  };
  match serde_json::from_slice(&bytes) {
    Ok(value) => value,
    Err(e) => {
      let aside = path.with_extension(format!("corrupt-{}", now_ms()));
      let _ = std::fs::rename(path, &aside);
      log::warn!(
        "Session test file unreadable, moved aside file={} err=\"{e}\"",
        path
          .file_name()
          .and_then(|n| n.to_str())
          .unwrap_or_default()
      );
      T::default()
    }
  }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
  let bytes = serde_json::to_vec_pretty(value).map_err(storage_failed)?;
  crate::app_dirs::write_private(path, &bytes).map_err(storage_failed)
}

impl Store {
  pub fn default_dir() -> PathBuf {
    crate::app_dirs::data_dir().join("session_tests")
  }

  /// Load from `dir`. Runs the app was in the middle of when it closed are
  /// marked as errors: their browsers are gone.
  pub fn load(dir: PathBuf) -> Store {
    let mut store = Store {
      tasks: read_json(&dir.join("tasks.json")),
      scenarios: read_json(&dir.join("scenarios.json")),
      runs: read_json(&dir.join("runs.json")),
      settings: read_json(&dir.join("settings.json")),
      dir,
    };
    let mut interrupted = 0;
    for run in &mut store.runs {
      if !run.status.is_finished() {
        for profile in &mut run.profiles {
          if !profile.status.is_finished() {
            profile.status = RunStatus::Error;
            profile.error = Some(crate::backend_error("SESSION_TEST_INTERRUPTED"));
          }
        }
        run.settle();
        run
          .finished_at
          .get_or_insert(run.started_at.unwrap_or(run.queued_at));
        interrupted += 1;
      }
    }
    if interrupted > 0 {
      log::info!("Session test runs interrupted by an app exit count={interrupted}");
      let _ = store.save_runs();
    }
    store
  }

  pub fn save_tasks(&self) -> Result<(), String> {
    write_json(&self.dir.join("tasks.json"), &self.tasks)
  }

  pub fn save_scenarios(&self) -> Result<(), String> {
    write_json(&self.dir.join("scenarios.json"), &self.scenarios)
  }

  pub fn save_settings(&self) -> Result<(), String> {
    write_json(&self.dir.join("settings.json"), &self.settings)
  }

  /// Keep every unfinished run and the newest finished ones up to the
  /// history limit, then write.
  pub fn save_runs(&mut self) -> Result<(), String> {
    let limit = self.settings.history_limit as usize;
    self
      .runs
      .sort_by_key(|run| std::cmp::Reverse(run.queued_at));
    let mut finished = 0;
    self.runs.retain(|run| {
      if run.status.is_finished() {
        finished += 1;
        finished <= limit
      } else {
        true
      }
    });
    write_json(&self.dir.join("runs.json"), &self.runs)
  }

  pub fn scenario(&self, id: &str) -> Option<Scenario> {
    if id.starts_with(BUILTIN_PREFIX) {
      return scenario::builtin_by_id(id);
    }
    self.scenarios.iter().find(|s| s.id == id).cloned()
  }

  pub fn all_scenarios(&self) -> Vec<Scenario> {
    let mut all = scenario::builtin_scenarios();
    all.extend(self.scenarios.iter().cloned());
    all
  }

  pub fn task(&self, id: &str) -> Option<&SessionTask> {
    self.tasks.iter().find(|t| t.id == id)
  }

  /// Validate a draft and create or update the task.
  pub fn put_task(&mut self, draft: TaskDraft) -> Result<SessionTask, Invalid> {
    let name = draft.name.trim().to_string();
    if name.is_empty() {
      return Err(Invalid::new("name", "empty"));
    }
    if name.chars().count() > MAX_TASK_NAME {
      return Err(Invalid::new("name", "too_long"));
    }
    match &draft.target {
      Target::Profile(id) | Target::Group(id) if id.trim().is_empty() => {
        return Err(Invalid::new("target", "empty"))
      }
      _ => {}
    }
    if draft.allowed_domains.len() > MAX_DOMAINS {
      return Err(Invalid::new("allowed_domains", "too_many"));
    }
    let entries = allowlist::validate(&draft.allowed_domains)
      .map_err(|(index, e)| Invalid::new(format!("allowed_domains[{index}]"), e.reason()))?;
    let scenario = self
      .scenario(&draft.scenario_id)
      .ok_or_else(|| Invalid::new("scenario_id", "not_found"))?;
    scenario::check_against_allowlist(&scenario.steps, &Allowlist::new(entries.clone()))?;
    draft.schedule.validate()?;
    if !(1..=MAX_CONCURRENCY).contains(&draft.concurrency) {
      return Err(Invalid::new("concurrency", "out_of_range"));
    }
    if draft.retries > MAX_RETRIES {
      return Err(Invalid::new("retries", "out_of_range"));
    }
    if !(MIN_TIME_LIMIT_SECS..=MAX_TIME_LIMIT_SECS).contains(&draft.time_limit_secs) {
      return Err(Invalid::new("time_limit_secs", "out_of_range"));
    }
    let now = now_ms();
    // Stored in the ASCII form the guard compares, deduplicated.
    let mut domains: Vec<String> = Vec::new();
    for entry in &entries {
      let display = entry.display();
      if !domains.contains(&display) {
        domains.push(display);
      }
    }
    let existing = draft
      .id
      .as_deref()
      .and_then(|id| self.tasks.iter().position(|t| t.id == id));
    if draft.id.is_some() && existing.is_none() {
      return Err(Invalid::new("id", "not_found"));
    }
    let previous = existing.map(|index| self.tasks[index].clone());
    let schedule_changed = previous
      .as_ref()
      .is_none_or(|p| p.schedule != draft.schedule);
    let task = SessionTask {
      id: previous
        .as_ref()
        .map(|p| p.id.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
      name,
      target: draft.target,
      allowed_domains: domains,
      scenario_id: draft.scenario_id,
      schedule: draft.schedule,
      concurrency: draft.concurrency,
      retries: draft.retries,
      time_limit_secs: draft.time_limit_secs,
      headless: draft.headless,
      paused: previous.as_ref().is_some_and(|p| p.paused),
      created_at: previous.as_ref().map_or(now, |p| p.created_at),
      updated_at: now,
      next_run_at: if schedule_changed {
        next_run_ms(&draft.schedule, now)
      } else {
        previous.as_ref().and_then(|p| p.next_run_at)
      },
      last_run_at: previous.as_ref().and_then(|p| p.last_run_at),
      last_status: previous.as_ref().and_then(|p| p.last_status),
    };
    match existing {
      Some(index) => self.tasks[index] = task.clone(),
      None => self.tasks.push(task.clone()),
    }
    Ok(task)
  }

  /// Validate a draft and create or update a custom scenario.
  pub fn put_scenario(&mut self, draft: ScenarioDraft) -> Result<Scenario, Invalid> {
    if draft
      .id
      .as_deref()
      .is_some_and(|id| id.starts_with(BUILTIN_PREFIX))
    {
      return Err(Invalid::new("id", "builtin_readonly"));
    }
    let name = draft.name.trim().to_string();
    scenario::validate(&name, &draft.description, &draft.steps)?;
    let existing = draft
      .id
      .as_deref()
      .and_then(|id| self.scenarios.iter().position(|s| s.id == id));
    if draft.id.is_some() && existing.is_none() {
      return Err(Invalid::new("id", "not_found"));
    }
    // A task keeps working only while its scenario stays inside its list.
    if let Some(index) = existing {
      let id = &self.scenarios[index].id;
      for task in self.tasks.iter().filter(|t| &t.scenario_id == id) {
        scenario::check_against_allowlist(&draft.steps, &task.allowlist())?;
      }
    }
    let scenario = Scenario {
      id: existing
        .map(|index| self.scenarios[index].id.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
      name,
      description: draft.description.trim().to_string(),
      builtin: false,
      steps: draft.steps,
      updated_at: now_ms(),
    };
    match existing {
      Some(index) => self.scenarios[index] = scenario.clone(),
      None => self.scenarios.push(scenario.clone()),
    }
    Ok(scenario)
  }

  /// Remove a custom scenario no task uses.
  pub fn remove_scenario(&mut self, id: &str) -> Result<(), Invalid> {
    if id.starts_with(BUILTIN_PREFIX) {
      return Err(Invalid::new("id", "builtin_readonly"));
    }
    if self.tasks.iter().any(|t| t.scenario_id == id) {
      return Err(Invalid::new("id", "in_use"));
    }
    let before = self.scenarios.len();
    self.scenarios.retain(|s| s.id != id);
    if self.scenarios.len() == before {
      return Err(Invalid::new("id", "not_found"));
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn draft(scenario_id: &str) -> TaskDraft {
    TaskDraft {
      id: None,
      name: "Nightly".into(),
      target: Target::Profile(uuid::Uuid::new_v4().to_string()),
      allowed_domains: vec!["Пример.РФ".into(), "*.example.com:8443".into()],
      scenario_id: scenario_id.into(),
      schedule: Schedule::Interval { minutes: 30 },
      concurrency: 2,
      retries: 1,
      time_limit_secs: 120,
      headless: true,
    }
  }

  #[test]
  fn tasks_scenarios_and_settings_survive_a_reload() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path().to_path_buf());
    let task = store.put_task(draft("builtin:secure")).unwrap();
    assert_eq!(
      task.allowed_domains,
      vec!["xn--e1afmkfd.xn--p1ai", "*.example.com:8443"]
    );
    assert!(task.next_run_at.is_some());
    store.save_tasks().unwrap();
    let custom = store
      .put_scenario(
        scenario::parse_draft(
          r#"{"name":"Mine","steps":[{"type":"navigate","url":"https://a.example.com/"}]}"#,
        )
        .unwrap(),
      )
      .unwrap();
    store.save_scenarios().unwrap();
    store.settings.max_parallel_jobs = 4;
    store.save_settings().unwrap();

    let reloaded = Store::load(dir.path().to_path_buf());
    assert_eq!(reloaded.tasks, vec![task.clone()]);
    assert_eq!(reloaded.scenario(&custom.id), Some(custom.clone()));
    assert_eq!(reloaded.settings.max_parallel_jobs, 4);
    assert_eq!(reloaded.all_scenarios().len(), 15);

    // Editing keeps identity and history fields and the schedule's next run.
    let mut reloaded = reloaded;
    let mut edit = draft("builtin:secure");
    edit.id = Some(task.id.clone());
    edit.name = "Renamed".into();
    let edited = reloaded.put_task(edit).unwrap();
    assert_eq!(edited.id, task.id);
    assert_eq!(edited.created_at, task.created_at);
    assert_eq!(edited.next_run_at, task.next_run_at);
    assert_eq!(reloaded.tasks.len(), 1);
    // Files are written whole: no temporary files remain.
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
      .unwrap()
      .flatten()
      .filter(|e| e.file_name().to_string_lossy().starts_with(".write-"))
      .collect();
    assert!(leftovers.is_empty());
  }

  #[test]
  fn task_drafts_are_checked_field_by_field() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path().to_path_buf());
    let mut bad = draft("builtin:secure");
    bad.allowed_domains = vec!["ok.example".into(), "*.com".into()];
    assert_eq!(
      store.put_task(bad).unwrap_err(),
      Invalid::new("allowed_domains[1]", "wildcard_too_broad")
    );
    assert_eq!(
      store.put_task(draft("builtin:nope")).unwrap_err(),
      Invalid::new("scenario_id", "not_found")
    );
    let mut bad = draft("builtin:secure");
    bad.concurrency = 0;
    assert_eq!(store.put_task(bad).unwrap_err().field, "concurrency");
    let mut bad = draft("builtin:secure");
    bad.retries = MAX_RETRIES + 1;
    assert_eq!(store.put_task(bad).unwrap_err().field, "retries");
    let mut bad = draft("builtin:secure");
    bad.time_limit_secs = 5;
    assert_eq!(store.put_task(bad).unwrap_err().field, "time_limit_secs");
    let mut bad = draft("builtin:secure");
    bad.schedule = Schedule::Interval { minutes: 1 };
    assert_eq!(store.put_task(bad).unwrap_err().field, "schedule.minutes");
    let mut bad = draft("builtin:secure");
    bad.id = Some("missing".into());
    assert_eq!(
      store.put_task(bad).unwrap_err(),
      Invalid::new("id", "not_found")
    );

    // A scenario that opens a host outside the task's list is refused.
    let outside = store
      .put_scenario(
        scenario::parse_draft(
          r#"{"name":"Out","steps":[{"type":"navigate","url":"https://elsewhere.org/"}]}"#,
        )
        .unwrap(),
      )
      .unwrap();
    assert_eq!(
      store.put_task(draft(&outside.id)).unwrap_err(),
      Invalid::new("steps[0].url", "host_not_allowed")
    );
  }

  #[test]
  fn builtin_scenarios_are_read_only_and_used_ones_stay() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path().to_path_buf());
    assert_eq!(
      store.remove_scenario("builtin:secure").unwrap_err().reason,
      "builtin_readonly"
    );
    let mut overwrite =
      scenario::parse_draft(r#"{"name":"x","steps":[{"type":"restart_browser"}]}"#).unwrap();
    overwrite.id = Some("builtin:secure".into());
    assert_eq!(
      store.put_scenario(overwrite).unwrap_err().reason,
      "builtin_readonly"
    );
    let mine = store
      .put_scenario(
        scenario::parse_draft(r#"{"name":"x","steps":[{"type":"restart_browser"}]}"#).unwrap(),
      )
      .unwrap();
    store.put_task(draft(&mine.id)).unwrap();
    assert_eq!(
      store.remove_scenario(&mine.id).unwrap_err().reason,
      "in_use"
    );
    store.tasks.clear();
    store.remove_scenario(&mine.id).unwrap();
    assert_eq!(
      store.remove_scenario(&mine.id).unwrap_err().reason,
      "not_found"
    );
  }

  fn run(id: &str, queued_at: u64, status: RunStatus) -> SessionRun {
    SessionRun {
      id: id.into(),
      task_id: "t".into(),
      task_name: "t".into(),
      scenario_id: "s".into(),
      scenario_name: "s".into(),
      trigger: super::super::model::Trigger::Manual,
      status,
      queued_at,
      started_at: Some(queued_at),
      finished_at: None,
      profiles: vec![super::super::model::ProfileRun::queued("p")],
    }
  }

  #[test]
  fn history_keeps_the_newest_runs_and_closes_interrupted_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path().to_path_buf());
    store.settings.history_limit = 10;
    for i in 0..15 {
      store.runs.push(run(&format!("r{i}"), i, RunStatus::Passed));
    }
    store.runs.push(run("live", 1, RunStatus::Running));
    store.save_runs().unwrap();
    assert_eq!(store.runs.len(), 11);
    assert_eq!(store.runs[0].id, "r14");
    assert!(store.runs.iter().any(|r| r.id == "live"));
    assert!(!store.runs.iter().any(|r| r.id == "r4"));

    let reloaded = Store::load(dir.path().to_path_buf());
    let live = reloaded.runs.iter().find(|r| r.id == "live").unwrap();
    assert_eq!(live.status, RunStatus::Error);
    assert!(live.profiles[0]
      .error
      .as_deref()
      .unwrap()
      .contains("SESSION_TEST_INTERRUPTED"));
  }

  #[test]
  fn a_corrupt_file_is_moved_aside_not_trusted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tasks.json"), b"{not json").unwrap();
    let store = Store::load(dir.path().to_path_buf());
    assert!(store.tasks.is_empty());
    assert!(!dir.path().join("tasks.json").exists());
    assert!(std::fs::read_dir(dir.path())
      .unwrap()
      .flatten()
      .any(|e| e.file_name().to_string_lossy().contains("corrupt")));
  }
}
