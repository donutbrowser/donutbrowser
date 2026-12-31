//! A stand-in for Wayfern's agent engine and the cloud agent routes, for the
//! native E2E suites only. On when the e2e build runs under automation with
//! `DONUT_E2E_AGENT_ENGINE=mock`. It grants the entitlement, answers the CDP
//! surface of the contract with a scripted task, and keeps routines and runs
//! in memory.
//!
//! The script follows markers in the prompt: `[approval]` asks before the
//! form step, `[question]` asks for a code there, `[fail]` fails on the third step,
//! `[effect]` asks before a post and shows its text, `[partial]` and `[partial:budget]` end with an answer that is not complete,
//! `[broke:STATE]` ends without credits after the first, with the free credits in that state, `[slow]` paces steps slowly
//! enough to watch, `[mixed]` gives each task of a run its own pace and
//! ending: some fail, one in nine asks, the rest finish, and `[markdown]`
//! answers with a formatted result.
//!
//! `Wayfern.agentMessage` continues the last task with a shorter script whose
//! steps and credits go on from where the task was. A message with `[old]`
//! answers as a Wayfern without the method, one with `[replaced]` as an
//! engine that no longer knows the task.
//!
//! Routines: a scheduled one with `[soon]` in its prompt is due a few seconds
//! after it is saved, then a day later; `[paused]` has no next fire, as when
//! its plan lapsed; `[missed]` starts with a fire missed while Donut was
//! closed. A report on a finished run changes nothing, as in the cloud.
//! Another device changes a routine with `[elsewhere]` in its prompt, or a
//! playbook with it in its text, right after it was saved. With `[meanwhile]`
//! it changes the prompt while the webhook of the routine changes here.
//!
//! A task whose start offered `host` calls the app on a `[host:...]` marker
//! and waits for each reply: `list` reads profiles, routines and credits;
//! `save` proposes a weekday routine on the first two profiles; `edit` turns
//! the first routine off; `run` and `delete` act on the first routine;
//! `tasks` runs a task in every profile. Without `host` the marker is text.
//!
//! Agentic v2: `[echo]` answers with the prompt the engine got (its fences
//! as `~~~`), the settings the cloud had for the task before it started, and
//! the logins it carried (origin host and user, never a password). The whole
//! prompt is in `agent_mock.json` too;
//! `[breaks off]` ends as done in the middle of the work, without a result;
//! `[remember]` ends the answer with a ```memory``` fact and `[json]` with a
//! ```json``` object (`Orders` 3, `Status` "shipped"). `[list:N]` ends it with
//! an array of N rows (`Orders` counts up, `Status` "row 1" and so on). A webhook made on a
//! routine with `[hooked]` in its prompt is called at once with
//! "order 42 shipped" (a new address for it is not). What the cloud was
//! told (task settings, events) is in `agent_mock.json` in the data folder,
//! for the suites to read.

use super::cloud::{Credits, Routine, RoutineDraft, RoutineRun, StartedBatch, StartedRun};
use super::engine::{EngineError, EngineLink, Request};
use super::integrations::{Hook, Subscription, SubscriptionDraft};
use super::options::ActionUsage;
use super::output::{Table, TableRow};
use super::playbooks::{Playbook, PlaybookDraft};
use super::templates::{OwnTemplate, TemplateDraft};
use super::token::AgentToken;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

pub fn active() -> bool {
  crate::e2e_automation_enabled()
    && std::env::var("DONUT_E2E_AGENT_ENGINE").is_ok_and(|value| value == "mock")
}

/// Whether the chats sync with a file in place of the cloud. A suite that
/// brings a cloud of its own says `DONUT_E2E_CHAT_CLOUD=http`.
pub fn keeps_chats() -> bool {
  active() && std::env::var("DONUT_E2E_CHAT_CLOUD").map_or(true, |value| value != "http")
}

/// A window as the account page sees it: one color that changes twice a second.
pub fn picture(profile_id: &str) -> (Vec<u8>, String) {
  let tick = (super::now_ms() / 500 % 200) as u8;
  let pixel = image::Rgb([20 + tick, 90, 160]);
  let mut jpeg = Vec::new();
  let _ = image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
    .encode_image(&image::RgbImage::from_pixel(640, 400, pixel));
  (
    jpeg,
    format!("{}.shop.example", &profile_id[..8.min(profile_id.len())]),
  )
}

pub fn token() -> AgentToken {
  AgentToken {
    token: "e2e-agent-token".to_string(),
    expires_at: crate::proxy_manager::now_secs() + 900,
    ask: false,
  }
}

static ROUTINES: Mutex<Vec<Routine>> = Mutex::new(Vec::new());
static RUNS: Mutex<Vec<(String, RoutineRun)>> = Mutex::new(Vec::new());
/// Host calls waiting for `Wayfern.agentHostReply`, by call id.
static HOST_WAITS: Mutex<Option<HashMap<String, oneshot::Sender<Value>>>> = Mutex::new(None);
/// How many `[mixed]` tasks started, so each one gets its own script.
static MIXED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PLAYBOOKS: Mutex<Vec<Playbook>> = Mutex::new(Vec::new());
static TEMPLATES: Mutex<Vec<OwnTemplate>> = Mutex::new(Vec::new());
static SUBSCRIPTIONS: Mutex<Vec<Subscription>> = Mutex::new(Vec::new());
/// Webhook calls no desktop claimed yet: routine and input.
static HOOK_FIRES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// The profile of each action.
static ACTIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What the cloud was told, as the suites read it back.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Told {
  #[serde(default)]
  settings: serde_json::Map<String, Value>,
  /// The whole prompt of an `[echo]` task, by task: a long result loses its end.
  #[serde(default)]
  prompts: HashMap<String, String>,
  #[serde(default)]
  events: Vec<Value>,
  /// What `Wayfern.agentAnswer` carried.
  #[serde(default)]
  answers: Vec<Value>,
  /// The profiles whose browser was closed after a task, in order.
  #[serde(default)]
  closed: Vec<String>,
}

static TOLD: Mutex<Option<Told>> = Mutex::new(None);

fn told(change: impl FnOnce(&mut Told)) {
  let mut guard = TOLD.lock().unwrap_or_else(|p| p.into_inner());
  let told = guard.get_or_insert_with(Told::default);
  change(told);
  let path = crate::app_dirs::data_dir().join("agent_mock.json");
  if let Ok(json) = serde_json::to_vec_pretty(told) {
    // Whole at once: a suite reads it at any moment.
    let new = path.with_extension("new");
    if std::fs::write(&new, json).is_ok() {
      let _ = std::fs::rename(new, path);
    }
  }
}

pub fn task_settings(task_id: &str, body: Value) {
  told(|told| {
    told.settings.insert(task_id.to_string(), body);
  });
}

fn settings_of(task_id: &str) -> Option<Value> {
  TOLD
    .lock()
    .ok()
    .and_then(|told| told.as_ref()?.settings.get(task_id).cloned())
}

/// The state of the free credits that the last `[broke:STATE]` named.
static FREE: Mutex<Option<&'static str>> = Mutex::new(None);

pub fn free_credits() -> Option<crate::credits::FreeCredits> {
  let state = (*FREE.lock().unwrap_or_else(|p| p.into_inner()))?;
  Some(crate::credits::FreeCredits {
    state: state.to_string(),
    weekly: 100.0,
    left: 0.0,
    resets_at: Some("2099-01-05T00:00:00.000Z".to_string()),
  })
}

pub fn closed(profile_id: &str) {
  told(|told| told.closed.push(profile_id.to_string()));
}

pub fn event(body: Value) {
  told(|told| told.events.push(body));
}

pub fn integrations() -> bool {
  true
}

pub fn usage(profile_id: &str) -> ActionUsage {
  let actions = ACTIONS.lock().map(|list| list.clone()).unwrap_or_default();
  let actions = actions
    .iter()
    .filter(|profile| *profile == profile_id)
    .count() as u64;
  ActionUsage {
    day: chrono::Utc::now().format("%Y-%m-%d").to_string(),
    actions,
  }
}

pub fn playbooks() -> Vec<Playbook> {
  PLAYBOOKS
    .lock()
    .map(|list| list.clone())
    .unwrap_or_default()
}

const FROM_ELSEWHERE: &str = " Then send it to me.";

fn changed_meanwhile(routine: &mut Routine) {
  if routine.prompt.contains("[meanwhile]") {
    routine.prompt.push_str(FROM_ELSEWHERE);
  }
}

/// What the cloud keeps of a text, after the change of another device.
fn as_kept(text: &str) -> String {
  if text.contains("[elsewhere]") {
    format!("{text}{FROM_ELSEWHERE}")
  } else {
    text.to_string()
  }
}

pub fn save_playbook(id: Option<String>, draft: PlaybookDraft) -> Result<Playbook, String> {
  let mut list = PLAYBOOKS.lock().unwrap_or_else(|p| p.into_inner());
  let saved = Playbook {
    id: id
      .clone()
      .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
    name: draft.name,
    instructions: draft.instructions,
    sites: draft.sites,
    shared: draft.shared,
    updated_at: Some(chrono::Utc::now().to_rfc3339()),
    editable: true,
  };
  let kept = Playbook {
    instructions: as_kept(&saved.instructions),
    ..saved.clone()
  };
  match id {
    Some(id) => {
      let known = list
        .iter_mut()
        .find(|playbook| playbook.id == id)
        .ok_or_else(|| crate::backend_error("AGENT_PLAYBOOK_NOT_FOUND"))?;
      *known = kept;
    }
    None => list.insert(0, kept),
  }
  Ok(saved)
}

pub fn delete_playbook(id: &str) -> Result<(), String> {
  let mut list = PLAYBOOKS.lock().unwrap_or_else(|p| p.into_inner());
  let before = list.len();
  list.retain(|playbook| playbook.id != id);
  if list.len() == before {
    return Err(crate::backend_error("AGENT_PLAYBOOK_NOT_FOUND"));
  }
  Ok(())
}

pub fn templates() -> Vec<OwnTemplate> {
  TEMPLATES
    .lock()
    .map(|list| list.clone())
    .unwrap_or_default()
}

pub fn save_template(id: Option<&str>, draft: TemplateDraft) -> Result<OwnTemplate, String> {
  let mut list = TEMPLATES.lock().unwrap_or_else(|p| p.into_inner());
  let saved = OwnTemplate {
    id: id.map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_string),
    draft,
    updated_at: Some(chrono::Utc::now().to_rfc3339()),
    shared: true,
    editable: true,
    author: Some("owner@example.com".into()),
  };
  match id {
    Some(id) => {
      let known = list
        .iter_mut()
        .find(|template| template.id == id)
        .ok_or_else(|| crate::backend_error("TEMPLATE_NOT_FOUND"))?;
      *known = saved.clone();
    }
    None => list.insert(0, saved.clone()),
  }
  Ok(saved)
}

pub fn delete_template(id: &str) -> Result<(), String> {
  let mut list = TEMPLATES.lock().unwrap_or_else(|p| p.into_inner());
  let before = list.len();
  list.retain(|template| template.id != id);
  if list.len() == before {
    return Err(crate::backend_error("TEMPLATE_NOT_FOUND"));
  }
  Ok(())
}

pub fn set_hook(routine_id: &str) -> Result<Hook, String> {
  let mut list = ROUTINES.lock().unwrap_or_else(|p| p.into_inner());
  let routine = list
    .iter_mut()
    .find(|routine| routine.id == routine_id)
    .ok_or_else(|| crate::backend_error("AGENT_ROUTINE_NOT_FOUND"))?;
  let hook = Hook {
    url: format!(
      "https://api.donutbrowser.com/hooks/agent/{}",
      uuid::Uuid::new_v4().simple()
    ),
  };
  let first = routine.hook.replace(hook.clone()).is_none();
  changed_meanwhile(routine);
  if first && routine.prompt.contains("[hooked]") {
    HOOK_FIRES
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .push((routine.id.clone(), "order 42 shipped".to_string()));
  }
  Ok(hook)
}

pub fn delete_hook(routine_id: &str) -> Result<(), String> {
  let mut list = ROUTINES.lock().unwrap_or_else(|p| p.into_inner());
  let routine = list
    .iter_mut()
    .find(|routine| routine.id == routine_id)
    .ok_or_else(|| crate::backend_error("AGENT_ROUTINE_NOT_FOUND"))?;
  routine.hook = None;
  changed_meanwhile(routine);
  Ok(())
}

pub fn subscriptions() -> Vec<Subscription> {
  SUBSCRIPTIONS
    .lock()
    .map(|list| list.clone())
    .unwrap_or_default()
}

pub fn add_subscription(draft: SubscriptionDraft) -> Result<Subscription, String> {
  let mut list = SUBSCRIPTIONS.lock().unwrap_or_else(|p| p.into_inner());
  if list.len() >= 20 {
    return Err(crate::backend_error("AGENT_SUBSCRIPTION_LIMIT"));
  }
  let slack = draft.url.starts_with("https://hooks.slack.com/");
  let saved = Subscription {
    id: uuid::Uuid::new_v4().to_string(),
    event: draft.event,
    url: draft.url,
    routine_id: draft.routine_id,
    created_at: Some(chrono::Utc::now().to_rfc3339()),
    last_error: None,
    last_delivered_at: None,
    secret: None,
  };
  list.push(saved.clone());
  Ok(Subscription {
    secret: (!slack).then(|| "whsec_e2e_secret".to_string()),
    ..saved
  })
}

/// A sample delivery: a Slack address takes it, any other answers 410.
pub fn test_subscription(id: &str) -> Result<Subscription, String> {
  let mut list = SUBSCRIPTIONS.lock().unwrap_or_else(|p| p.into_inner());
  let known = list
    .iter_mut()
    .find(|subscription| subscription.id == id)
    .ok_or_else(|| crate::backend_error("AGENT_SUBSCRIPTION_NOT_FOUND"))?;
  let now = chrono::Utc::now().to_rfc3339();
  if known.url.starts_with("https://hooks.slack.com/") {
    known.last_delivered_at = Some(now);
    known.last_error = None;
  } else {
    known.last_error = Some("HTTP 410".to_string());
  }
  Ok(known.clone())
}

pub fn delete_subscription(id: &str) -> Result<(), String> {
  let mut list = SUBSCRIPTIONS.lock().unwrap_or_else(|p| p.into_inner());
  let before = list.len();
  list.retain(|subscription| subscription.id != id);
  if list.len() == before {
    return Err(crate::backend_error("AGENT_SUBSCRIPTION_NOT_FOUND"));
  }
  Ok(())
}

/// A batch's runs and their data, the newest batch when none is named.
pub fn table(routine_id: &str, batch_id: Option<&str>) -> Result<Table, String> {
  let routine = routine(routine_id)?;
  let runs = runs(routine_id);
  let batch = batch_id
    .map(str::to_string)
    .or_else(|| runs.first().and_then(|run| run.batch_id.clone()));
  Ok(Table {
    batch_id: batch.clone(),
    columns: routine.columns(),
    rows: runs
      .into_iter()
      .filter(|run| run.batch_id == batch)
      .map(|run| TableRow {
        run_id: run.run_id,
        profile_id: run.profile_id,
        status: run.status,
        finished_at: run.finished_at,
        data_more: run.data_more,
        data: run.data.unwrap_or_else(|| json!({})),
      })
      .collect(),
  })
}

const ALLOWANCE: i64 = 3_500;
const ALREADY_USED: i64 = 125;

pub fn credits() -> Credits {
  let spent: i64 = RUNS
    .lock()
    .map(|runs| {
      runs
        .iter()
        .filter_map(|(_, run)| run.credits_used)
        .map(|n| n as i64)
        .sum()
    })
    .unwrap_or(0);
  let used = ALREADY_USED + spent;
  Credits {
    allowance: ALLOWANCE,
    used,
    extra: 0,
    // A task that ended without credits left the account with none.
    balance: if free_credits().is_some() {
      0
    } else {
      ALLOWANCE - used
    },
    period_end: Some("2026-12-01T00:00:00Z".to_string()),
    plan: Some("solo".to_string()),
    unlimited: false,
  }
}

pub fn routines() -> Vec<Routine> {
  ROUTINES.lock().map(|list| list.clone()).unwrap_or_default()
}

pub fn routine(id: &str) -> Result<Routine, String> {
  routines()
    .into_iter()
    .find(|routine| routine.id == id)
    .ok_or_else(|| crate::backend_error("AGENT_ROUTINE_NOT_FOUND"))
}

pub fn save_routine(id: Option<String>, draft: RoutineDraft) -> Routine {
  let now = chrono::Utc::now().to_rfc3339();
  let mut list = ROUTINES.lock().unwrap_or_else(|p| p.into_inner());
  let existing = id
    .as_deref()
    .and_then(|id| list.iter().position(|r| r.id == id));
  let next_run_at = next_fire(&draft.prompt, draft.enabled && draft.schedule.is_some());
  let hook = existing.and_then(|index| list[index].hook.clone());
  let routine = Routine {
    id: id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
    name: draft.name,
    prompt: draft.prompt,
    start_url: draft.start_url,
    profile_ids: draft.profile_ids,
    schedule: draft.schedule,
    max_credits_per_run: draft.max_credits_per_run,
    concurrency: draft.concurrency,
    enabled: draft.enabled,
    effort: draft.effort,
    pace: draft.pace,
    caps: draft.caps,
    autonomy: draft.autonomy,
    output: draft.output,
    playbook_ids: draft.playbook_ids,
    hook,
    next_run_at,
    created_at: existing
      .and_then(|index| list[index].created_at.clone())
      .or_else(|| Some(now.clone())),
    updated_at: Some(now),
  };
  let kept = Routine {
    prompt: as_kept(&routine.prompt),
    ..routine.clone()
  };
  match existing {
    Some(index) => list[index] = kept,
    None => {
      if routine.prompt.contains("[missed]") {
        missed(&routine);
      }
      list.push(kept);
    }
  }
  routine
}

fn in_secs(secs: i64) -> String {
  (chrono::Utc::now() + chrono::Duration::seconds(secs)).to_rfc3339()
}

fn next_fire(prompt: &str, scheduled: bool) -> Option<String> {
  if !scheduled || prompt.contains("[paused]") {
    return None;
  }
  Some(in_secs(if prompt.contains("[soon]") { 4 } else { 86_400 }))
}

fn missed(routine: &Routine) {
  let batch = start_runs(&routine.id, &routine.profile_ids, None);
  let mut runs = RUNS.lock().unwrap_or_else(|p| p.into_inner());
  for (_, run) in runs.iter_mut() {
    if run.batch_id.as_deref() == Some(batch.batch_id.as_str()) {
      run.status = "missed".to_string();
      run.error = Some("DESKTOP_OFFLINE".to_string());
      run.finished_at = run.created_at.clone();
    }
  }
}

/// The due fires: each gets a pending batch, and its routine the next day.
pub fn claim_fires() -> Vec<super::cloud::Fire> {
  let now = chrono::Utc::now();
  let due: Vec<(Routine, Option<String>)> = {
    let mut list = ROUTINES.lock().unwrap_or_else(|p| p.into_inner());
    list
      .iter_mut()
      .filter(|routine| routine.enabled)
      .filter(|routine| {
        routine
          .next_run_at
          .as_deref()
          .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
          .is_some_and(|at| at <= now)
      })
      .map(|routine| {
        let at = routine.next_run_at.replace(in_secs(86_400));
        (routine.clone(), at)
      })
      .collect()
  };
  let hooked: Vec<(String, String)> =
    std::mem::take(&mut *HOOK_FIRES.lock().unwrap_or_else(|p| p.into_inner()));
  let mut fires: Vec<super::cloud::Fire> = due
    .iter()
    .map(|(routine, at)| super::cloud::Fire {
      autonomy: None,
      scheduled_for: at.clone(),
      routine_id: routine.id.clone(),
      batch_id: start_runs(&routine.id, &routine.profile_ids, None).batch_id,
      trigger: Some("schedule".to_string()),
      input: None,
    })
    .collect();
  for (routine_id, input) in hooked {
    let Ok(routine) = routine(&routine_id) else {
      continue;
    };
    fires.push(super::cloud::Fire {
      autonomy: None,
      scheduled_for: None,
      routine_id: routine.id.clone(),
      batch_id: start_runs(&routine.id, &routine.profile_ids, None).batch_id,
      trigger: Some("webhook".to_string()),
      input: Some(input),
    });
  }
  fires
}

pub fn delete_routine(id: &str) -> Result<(), String> {
  let mut list = ROUTINES.lock().unwrap_or_else(|p| p.into_inner());
  let before = list.len();
  list.retain(|routine| routine.id != id);
  if list.len() == before {
    return Err(crate::backend_error("AGENT_ROUTINE_NOT_FOUND"));
  }
  Ok(())
}

pub fn runs(routine_id: &str) -> Vec<RoutineRun> {
  RUNS
    .lock()
    .map(|runs| {
      runs
        .iter()
        .rev()
        .filter(|(owner, _)| owner == routine_id)
        .map(|(_, run)| run.clone())
        .collect()
    })
    .unwrap_or_default()
}

pub fn start_runs(
  routine_id: &str,
  profile_ids: &[String],
  batch_id: Option<&str>,
) -> StartedBatch {
  let mut runs = RUNS.lock().unwrap_or_else(|p| p.into_inner());
  // A claimed fire made its runs; the desktop asks for their ids.
  if let Some(batch_id) = batch_id {
    let made: Vec<StartedRun> = runs
      .iter()
      .filter(|(owner, run)| owner == routine_id && run.batch_id.as_deref() == Some(batch_id))
      .filter_map(|(_, run)| {
        Some(StartedRun {
          run_id: run.run_id.clone(),
          profile_id: run.profile_id.clone()?,
        })
      })
      .collect();
    if !made.is_empty() {
      return StartedBatch {
        batch_id: batch_id.to_string(),
        runs: made,
      };
    }
  }
  let batch_id = batch_id
    .map(str::to_string)
    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
  let now = chrono::Utc::now().to_rfc3339();
  let started = profile_ids
    .iter()
    .map(|profile_id| {
      let run_id = uuid::Uuid::new_v4().to_string();
      runs.push((
        routine_id.to_string(),
        RoutineRun {
          run_id: run_id.clone(),
          batch_id: Some(batch_id.clone()),
          profile_id: Some(profile_id.clone()),
          status: "pending".to_string(),
          summary: None,
          credits_used: None,
          error: None,
          created_at: Some(now.clone()),
          finished_at: None,
          data: None,
          data_more: false,
        },
      ));
      StartedRun {
        run_id,
        profile_id: profile_id.clone(),
      }
    })
    .collect();
  StartedBatch {
    batch_id,
    runs: started,
  }
}

pub fn report_run(run_id: &str, patch: Value) {
  let mut runs = RUNS.lock().unwrap_or_else(|p| p.into_inner());
  const FINAL: [&str; 6] = [
    "done",
    "failed",
    "stopped",
    "no_credits",
    "budget",
    "missed",
  ];
  if let Some((_, run)) = runs
    .iter_mut()
    .find(|(_, run)| run.run_id == run_id && !FINAL.contains(&run.status.as_str()))
  {
    if let Some(status) = patch.get("status").and_then(Value::as_str) {
      run.status = status.to_string();
      if status != "running" {
        run.finished_at = Some(chrono::Utc::now().to_rfc3339());
      }
    }
    run.summary = patch
      .get("summary")
      .and_then(Value::as_str)
      .map(str::to_string)
      .or(run.summary.take());
    run.error = patch
      .get("error")
      .and_then(Value::as_str)
      .map(str::to_string)
      .or(run.error.take());
    run.credits_used = patch
      .get("creditsUsed")
      .and_then(Value::as_u64)
      .or(run.credits_used);
    if let Some(data) = patch.get("data") {
      run.data = Some(data.clone());
      run.data_more = patch.get("dataMore") == Some(&Value::Bool(true));
    }
  }
}

enum Control {
  Pause,
  Resume,
  Stop,
  Steer(String),
  Answer(bool),
}

/// A link that answers like an engine would.
pub fn link(profile_id: &str) -> EngineLink {
  let (link, rx) = EngineLink::channel();
  tokio::spawn(pump(profile_id.to_string(), rx));
  link
}

async fn pump(profile_id: String, mut rx: mpsc::Receiver<Request>) {
  let mut control: Option<mpsc::UnboundedSender<Control>> = None;
  let mut last_task: Option<String> = None;
  // What each task's start offered, so its follow-ups may call too.
  let mut offered: HashMap<String, Value> = HashMap::new();
  while let Some(request) = rx.recv().await {
    let running = control.as_ref().filter(|tx| !tx.is_closed());
    let param = |key: &str| {
      request
        .params
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
    };
    let reply = match request.method.as_str() {
      "Wayfern.agentConfigure" => Ok(json!({})),
      "Wayfern.agentStart" if running.is_some() => Err(EngineError::Coded("AGENT_BUSY".into())),
      "Wayfern.agentStart" => {
        let (tx, rx) = mpsc::unbounded_channel();
        control = Some(tx);
        last_task = Some(param("taskId"));
        offered.insert(
          param("taskId"),
          request.params.get("host").cloned().unwrap_or(Value::Null),
        );
        // What the cloud had for the task when the engine got it.
        let mut params = request.params.clone();
        params["e2eSettings"] = settings_of(&param("taskId")).unwrap_or(Value::Null);
        tokio::spawn(script(profile_id.clone(), params, rx));
        Ok(json!({ "taskId": request.params.get("taskId").cloned().unwrap_or(Value::Null) }))
      }
      "Wayfern.agentMessage" if param("text").contains("[old]") => Err(EngineError::Unsupported),
      "Wayfern.agentMessage"
        if param("text").contains("[replaced]")
          || last_task.as_deref() != Some(param("taskId").as_str()) =>
      {
        Err(EngineError::Coded("AGENT_TASK_UNKNOWN".into()))
      }
      "Wayfern.agentMessage" if running.is_some() => Err(EngineError::Coded("AGENT_BUSY".into())),
      "Wayfern.agentMessage" => {
        let (tx, rx) = mpsc::unbounded_channel();
        control = Some(tx);
        let mut params = json!({
          "taskId": param("taskId"),
          "prompt": param("text"),
          "followUp": true,
        });
        params["startUrl"] = Value::Null;
        params["host"] = offered
          .get(&param("taskId"))
          .cloned()
          .unwrap_or(Value::Null);
        tokio::spawn(script(profile_id.clone(), params, rx));
        Ok(json!({}))
      }
      "Wayfern.agentHostReply" => {
        let waiting = HOST_WAITS
          .lock()
          .unwrap_or_else(|p| p.into_inner())
          .get_or_insert_with(HashMap::new)
          .remove(&param("callId"));
        match waiting {
          Some(reply) => {
            let _ = reply.send(request.params.clone());
            Ok(json!({}))
          }
          None => Err(EngineError::Coded("AGENT_CALL_UNKNOWN".into())),
        }
      }
      "Wayfern.agentControl" | "Wayfern.agentAnswer" => match running {
        None => Err(EngineError::Coded("AGENT_TASK_NOT_FOUND".into())),
        Some(tx) => {
          let params = &request.params;
          let message = if request.method == "Wayfern.agentAnswer" {
            told(|told| told.answers.push(params.clone()));
            Control::Answer(params.get("approve").and_then(Value::as_bool) == Some(true))
          } else {
            match params.get("action").and_then(Value::as_str) {
              Some("pause") => Control::Pause,
              Some("resume") => Control::Resume,
              Some("steer") => Control::Steer(
                params
                  .get("message")
                  .and_then(Value::as_str)
                  .unwrap_or_default()
                  .to_string(),
              ),
              _ => Control::Stop,
            }
          };
          let _ = tx.send(message);
          Ok(json!({}))
        }
      },
      _ => Err(EngineError::Unsupported),
    };
    let _ = request.reply.send(reply);
  }
}

const FOLLOW_UP: [(&str, &str); 3] = [
  ("think", "Reading the follow-up"),
  ("act", "Opening the second result"),
  ("observe", "The details page lists the baggage rules"),
];

const MARKDOWN_RESULT: &str = "**Three fares** match. The cheapest is first:\n\n\
| Flight | Departs | Fare |\n|---|---|---|\n| TP 1235 | 09:40 | €89 |\n| W6 4471 | 13:15 | €104 |\n| FR 8812 | 18:05 | €131 |\n\n\
- Prices include one cabin bag\n- [Fare rules](https://flights.example.test/rules)\n\n\
```\nTIA → LIS · Fri 14 Nov\n```";

/// The text an `[effect]` task wants to post, long enough to scroll.
const OUTGOING: &str = "Our winter opening hours\n\nMonday to Friday: 9:00 to 18:00\nSaturday: 10:00 to 14:00\nSunday: closed\n\nOn 31 December we close at noon, and on 1 January we stay closed. Orders from those days leave on 2 January.\n\nQuestions? Write to us here and we answer the same day.\n\nThank you for a good year. The team of Northbay";

const FOLLOW_UP_RESULT: &str =
  "The **TP 1235** fare allows *one* checked bag of 23 kg for €35 more.\n\n1. Cabin bag: included\n2. Checked bag: €35";

/// Credits each mock task has spent so far, so a follow-up goes on counting.
static SPENT: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
/// Follow-ups so far, so their step indices never meet earlier ones.
static FOLLOW_UPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn spent(task_id: &str) -> u64 {
  SPENT
    .lock()
    .ok()
    .and_then(|list| list.iter().find(|(id, _)| id == task_id).map(|(_, n)| *n))
    .unwrap_or(0)
}

fn remember_spent(task_id: &str, credits: u64) {
  let mut list = SPENT.lock().unwrap_or_else(|p| p.into_inner());
  list.retain(|(id, _)| id != task_id);
  list.push((task_id.to_string(), credits));
}

const SCRIPT: [(&str, &str); 6] = [
  ("think", "Reading the task and planning the steps"),
  ("act", "Opening the start page"),
  ("observe", "The page loaded and shows a sign-in form"),
  ("act", "Filling in the search field"),
  ("observe", "Three results match the request"),
  ("think", "Comparing the results"),
];

async fn script(profile_id: String, params: Value, mut control: mpsc::UnboundedReceiver<Control>) {
  let task_id = params
    .get("taskId")
    .and_then(Value::as_str)
    .unwrap_or_default()
    .to_string();
  // A fresh start carries the chat's earlier turns; only the new message
  // sets the script.
  let full = params
    .get("prompt")
    .and_then(Value::as_str)
    .unwrap_or_default();
  let prompt = full
    .rsplit_once(super::chat::NEW_MESSAGE)
    .map_or(full, |(_, text)| text)
    .to_string();
  let start_url = params.get("startUrl").cloned().unwrap_or(Value::Null);
  let mixed = prompt
    .contains("[mixed]")
    .then(|| MIXED.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
  let pace = match mixed {
    Some(nth) => Duration::from_millis(900 + nth * 389 % 1_800),
    None if prompt.contains("[slow]") => Duration::from_millis(1_500),
    None => Duration::from_millis(200),
  };
  let fails = prompt.contains("[fail]") || mixed.is_some_and(|nth| nth % 7 == 4);
  let question = prompt.contains("[question]");
  let asks_first = params.get("autonomy").and_then(Value::as_str) != Some("auto");
  let asks = question
    || (asks_first && (prompt.contains("[approval]") || prompt.contains("[effect]")))
    || mixed.is_some_and(|nth| nth % 9 == 2);
  let follow_up = params.get("followUp").and_then(Value::as_bool) == Some(true);
  let script: &[(&str, &str)] = if follow_up { &FOLLOW_UP } else { &SCRIPT };
  let base = if follow_up {
    FOLLOW_UP_RESULT
  } else if prompt.contains("[markdown]") {
    MARKDOWN_RESULT
  } else {
    "Three results found; the cheapest is listed first."
  };
  let mut answer = if prompt.contains("[echo]") && !follow_up {
    told(|told| {
      let prompt = full.replace("```", "~~~");
      told.prompts.insert(task_id.clone(), prompt);
    });
    echo(full, &params)
  } else {
    base.to_string()
  };
  if prompt.contains("[json]") && !follow_up {
    answer.push_str("\n\n```json\n{\"Orders\": 3, \"Status\": \"shipped\"}\n```");
  }
  if let Some(count) = prompt
    .split_once("[list:")
    .and_then(|(_, rest)| rest.split(']').next()?.parse::<usize>().ok())
    .filter(|_| !follow_up)
  {
    let rows: Vec<Value> = (1..=count)
      .map(|n| json!({ "Orders": n, "Status": format!("row {n}") }))
      .collect();
    answer.push_str(&format!("\n\n```json\n{}\n```", Value::from(rows)));
  }
  if prompt.contains("[remember]") && !follow_up {
    answer.push_str("\n\n```memory\nThe store account is alice\n```");
  }
  // The person reads what stands under the mark.
  let answer = if prompt.contains("[breaks off]") && !follow_up {
    "The first shop is done. Now the second page.".to_string()
  } else {
    format!("# Result\n\n{answer}")
  };
  let answer = answer.as_str();
  let emit = |method: &str, mut payload: Value| {
    payload["taskId"] = Value::from(task_id.as_str());
    super::on_engine_event(&profile_id, method, &payload);
  };
  let finish = |status: &str, credits: u64, result: Option<&str>, error: Option<&str>| {
    remember_spent(&task_id, credits);
    let mut payload = json!({ "status": status, "creditsUsed": credits });
    if let Some(result) = result {
      payload["result"] = Value::from(result);
    }
    if let Some(error) = error {
      payload["error"] = Value::from(error);
    }
    emit("Wayfern.agentFinished", payload);
  };
  let mut index = if follow_up {
    1_000 * (1 + FOLLOW_UPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
  } else {
    0
  };
  let mut credits = spent(&task_id);
  let offered = params
    .get("host")
    .and_then(Value::as_array)
    .is_some_and(|methods| !methods.is_empty());
  if let Some(scenario) = HOST_SCENARIOS
    .into_iter()
    .find(|name| offered && prompt.contains(&format!("[host:{name}]")))
  {
    let script = HostScript {
      profile_id,
      task_id,
      index,
      credits,
      control,
    };
    return script.run(scenario).await;
  }
  let mut paused = false;
  for (position, (kind, text)) in script.iter().enumerate() {
    loop {
      tokio::select! {
        message = control.recv() => match message {
          None | Some(Control::Stop) => return finish("stopped", credits, None, None),
          Some(Control::Pause) => paused = true,
          Some(Control::Resume) => paused = false,
          Some(Control::Steer(message)) => {
            emit("Wayfern.agentStep", json!({ "index": index, "kind": "observe", "text": format!("Noted: {message}") }));
            index += 1;
          }
          Some(Control::Answer(_)) => {}
        },
        _ = tokio::time::sleep(pace), if !paused => break,
      }
    }
    let mut step = json!({ "index": index, "kind": kind, "text": text });
    if position == 1 && !follow_up {
      step["url"] = start_url.clone();
      step["tool"] = Value::from("navigate");
      step["point"] = json!({ "x": 320, "y": 200, "width": 1280, "height": 800 });
    }
    emit("Wayfern.agentStep", step);
    if *kind == "act" {
      ACTIONS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(profile_id.clone());
    }
    index += 1;
    credits += 7;
    emit("Wayfern.agentCredits", json!({ "creditsUsed": credits }));
    let most = params.get("maxCredits").and_then(Value::as_u64);
    if most.is_some_and(|most| credits >= most) {
      return finish("budget", credits, None, None);
    }
    if position == 0 && prompt.contains("[broke") {
      let state = ["blocked", "network_limit", "used_up"]
        .into_iter()
        .find(|state| prompt.contains(&format!("[broke:{state}]")));
      *FREE.lock().unwrap_or_else(|p| p.into_inner()) = state;
      return finish("no_credits", credits, None, Some("The engine's own words"));
    }
    if position == 2 && prompt.contains("[partial") && !follow_up {
      remember_spent(&task_id, credits);
      let budget = prompt.contains("[partial:budget]");
      emit(
        "Wayfern.agentFinished",
        json!({
          "status": if budget { "budget" } else { "failed" },
          "creditsUsed": credits,
          "partial": true,
          "reason": if budget { "credits_set" } else { "steps" },
          "steps": 40,
          "result": answer,
          "error": if budget {
            "TASK_BUDGET"
          } else {
            "The agent stopped without finishing."
          },
        }),
      );
      return;
    }
    if position == 2 && fails && !follow_up {
      return finish("failed", credits, None, Some("The page did not load"));
    }
    if position == 3 && asks && !follow_up {
      emit(
        "Wayfern.agentApproval",
        if asks_first && prompt.contains("[effect]") {
          json!({
            "approvalId": format!("{task_id}-a1"),
            "question": "Click \"Share\" on social.example? This looks like a post.",
            "kind": "approval",
            "effect": "post",
            "content": OUTGOING,
            "control": "Share",
            "host": "social.example"
          })
        } else if question {
          json!({ "approvalId": format!("{task_id}-a1"), "question": "Which code did the shop send?", "kind": "question" })
        } else {
          json!({ "approvalId": format!("{task_id}-a1"), "question": "Submit the search form on this page?", "kind": "approval" })
        },
      );
      loop {
        match control.recv().await {
          None | Some(Control::Stop) | Some(Control::Answer(false)) => {
            return finish("stopped", credits, None, None)
          }
          Some(Control::Answer(true)) => break,
          Some(_) => {}
        }
      }
    }
  }
  finish("done", credits, Some(answer), None);
}

/// What the engine got: the prompt, the settings the cloud had for the task
/// before it started, and who the logins sign in as.
fn echo(prompt: &str, params: &Value) -> String {
  let count = |value: &Value| value.as_u64().map_or("-".to_string(), |n| n.to_string());
  let settings = params
    .get("e2eSettings")
    .filter(|body| body.is_object())
    .cloned()
    .map_or_else(
      || "none".to_string(),
      |body| {
        let caps = body.get("caps").map_or_else(
          || "none".to_string(),
          |caps| {
            format!(
              "{}/{}",
              count(&caps["actionsPerDay"]),
              count(&caps["actionsPerSitePerDay"])
            )
          },
        );
        format!(
          "effort={} pace={} caps={caps}",
          body["effort"].as_str().unwrap_or_default(),
          body["pace"].as_str().unwrap_or_default()
        )
      },
    );
  let logins: Vec<String> = params
    .get("logins")
    .and_then(Value::as_array)
    .map(|logins| {
      logins
        .iter()
        .map(|login| {
          let host = login["origin"]
            .as_str()
            .and_then(super::logins::host_of)
            .unwrap_or_default();
          let user = login["username"].as_str().unwrap_or("-");
          let password = if login["password"].is_string() {
            " password"
          } else {
            ""
          };
          let totp = if login["totp"]["secret"].is_string() {
            " totp"
          } else {
            ""
          };
          format!("{user}@{host}{password}{totp}")
        })
        .collect()
    })
    .unwrap_or_default();
  let logins = if logins.is_empty() {
    "none".to_string()
  } else {
    logins.join(", ")
  };
  // The prompt is last, because a long result loses its end.
  format!(
    "settings: {settings}\nlogins: {logins}\n\n{}",
    prompt.replace("```", "~~~")
  )
}

const HOST_SCENARIOS: [&str; 6] = ["list", "save", "edit", "run", "delete", "tasks"];

/// A task that calls the app, one call at a time, as a chat engine would.
struct HostScript {
  profile_id: String,
  task_id: String,
  index: u64,
  credits: u64,
  control: mpsc::UnboundedReceiver<Control>,
}

/// Why a host call gave nothing: the task stopped, or the app refused.
enum NoReply {
  Stopped,
  Refused(String),
}

impl HostScript {
  fn emit(&self, method: &str, mut payload: Value) {
    payload["taskId"] = Value::from(self.task_id.as_str());
    super::on_engine_event(&self.profile_id, method, &payload);
  }

  fn step(&mut self, kind: &str, text: &str) {
    self.emit(
      "Wayfern.agentStep",
      json!({ "index": self.index, "kind": kind, "text": text }),
    );
    self.index += 1;
    self.credits += 7;
    self.emit(
      "Wayfern.agentCredits",
      json!({ "creditsUsed": self.credits }),
    );
  }

  fn finish(&self, status: &str, result: &str) {
    remember_spent(&self.task_id, self.credits);
    self.emit(
      "Wayfern.agentFinished",
      json!({ "status": status, "creditsUsed": self.credits, "result": result }),
    );
  }

  async fn call(&mut self, method: &str, params: Value) -> Result<Value, NoReply> {
    let call_id = uuid::Uuid::new_v4().to_string();
    let (tx, mut rx) = oneshot::channel();
    HOST_WAITS
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .get_or_insert_with(HashMap::new)
      .insert(call_id.clone(), tx);
    self.emit(
      "Wayfern.agentHostCall",
      json!({ "callId": call_id, "method": method, "params": params }),
    );
    loop {
      tokio::select! {
        reply = &mut rx => {
          let reply = reply.unwrap_or(Value::Null);
          return match reply.get("result") {
            Some(result) => Ok(result.clone()),
            None => Err(NoReply::Refused(
              reply["error"]["code"].as_str().unwrap_or("FAILED").to_string(),
            )),
          };
        }
        message = self.control.recv() => {
          if matches!(message, None | Some(Control::Stop)) {
            if let Some(waits) = HOST_WAITS.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
              waits.remove(&call_id);
            }
            return Err(NoReply::Stopped);
          }
        }
      }
    }
  }

  async fn list(&mut self, method: &str, key: &str) -> Result<Vec<Value>, NoReply> {
    let reply = self.call(method, json!({})).await?;
    Ok(reply[key].as_array().cloned().unwrap_or_default())
  }

  async fn run(mut self, scenario: &str) {
    self.step("think", "Reading the task and planning the steps");
    let outcome = self.scenario(scenario).await;
    match outcome {
      Ok(result) => {
        self.step("observe", "The app answered");
        self.finish("done", &result);
      }
      Err(NoReply::Refused(code)) => {
        self.step("observe", "The app said no");
        self.finish("done", &format!("Nothing changed ({code})."));
      }
      Err(NoReply::Stopped) => self.finish("stopped", ""),
    }
  }

  async fn scenario(&mut self, scenario: &str) -> Result<String, NoReply> {
    let first_routine = |routines: &[Value]| {
      routines
        .first()
        .cloned()
        .ok_or_else(|| NoReply::Refused("NOT_FOUND".to_string()))
    };
    match scenario {
      "list" => {
        let profiles = self.list("profiles.list", "profiles").await?.len();
        let routines = self.list("routines.list", "routines").await?.len();
        let credits = self.call("credits.get", json!({})).await?;
        Ok(format!(
          "You have {profiles} profiles and {routines} routines. {} credits left.",
          credits["balance"]
        ))
      }
      "save" => {
        let profiles = self.list("profiles.list", "profiles").await?;
        let ids: Vec<Value> = profiles.iter().take(2).map(|p| p["id"].clone()).collect();
        let saved = self
          .call(
            "routines.save",
            json!({
              "name": "Fare watch",
              "prompt": "Check the fare from Tirana to Lisbon and note the cheapest",
              "profileIds": ids,
              "schedule": { "cron": "0 9 * * 1-5" },
            }),
          )
          .await?;
        Ok(format!(
          "Saved **{}**.",
          saved["routine"]["name"].as_str().unwrap_or_default()
        ))
      }
      "edit" => {
        let routine = first_routine(&self.list("routines.list", "routines").await?)?;
        let saved = self
          .call(
            "routines.save",
            json!({ "id": routine["id"], "enabled": false }),
          )
          .await?;
        Ok(format!(
          "Turned off **{}**.",
          saved["routine"]["name"].as_str().unwrap_or_default()
        ))
      }
      "run" => {
        let routine = first_routine(&self.list("routines.list", "routines").await?)?;
        let started = self
          .call("routines.run", json!({ "id": routine["id"] }))
          .await?;
        Ok(format!("Started on {} profiles.", started["profiles"]))
      }
      "delete" => {
        let routine = first_routine(&self.list("routines.list", "routines").await?)?;
        self
          .call("routines.delete", json!({ "id": routine["id"] }))
          .await?;
        Ok("Deleted.".to_string())
      }
      _ => {
        let profiles = self.list("profiles.list", "profiles").await?;
        let ids: Vec<Value> = profiles.iter().map(|p| p["id"].clone()).collect();
        let started = self
          .call(
            "tasks.run",
            json!({ "prompt": "Note the order count", "profileIds": ids }),
          )
          .await?;
        Ok(format!("Started on {} profiles.", started["profiles"]))
      }
    }
  }
}
