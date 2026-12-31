//! Agent tasks: natural-language tasks and routines that the agent runs in a
//! profile's browser. Donut is the interface only. It mints the agent
//! token, launches the profiles, starts, steers and stops tasks over CDP,
//! records what the engine reports, and tells the cloud how each routine run
//! ended. No model is called here. A prompt carries what Donut knows that the
//! task needs (`briefing`): playbooks, the profile's notes and recent sites,
//! the input that fired a routine, and how to end the answer.
//!
//! Everything is behind the `agent` entitlement, which the cloud gives every
//! signed-in account. Signed out, or without it, every command refuses
//! with `AGENT_NOT_ENTITLED` and nothing reaches the cloud agent routes.

pub(crate) mod answers;
mod batch;
mod briefing;
pub mod chat;
pub mod chat_sync;
mod cloud;
mod engine;
pub mod given;
mod given_store;
mod history;
pub mod host;
pub mod inbox;
pub mod integrations;
mod logins;
pub mod memory;
#[cfg(feature = "e2e")]
mod mock;
mod model;
pub mod options;
pub mod output;
pub mod playbooks;
mod prompt;
mod reports;
mod schedule;
pub(crate) mod summary;
pub mod templates;
mod token;
pub mod web;

use crate::access::plans::{self, Plan};
use batch::{Autonomy, Batch, Order, Tally};
use briefing::Brief;
use engine::{EngineError, EngineLink};
use model::{Approval, EngineEvent, Step, Task, TaskStatus};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use tokio::sync::Notify;

pub(crate) use cloud::Fire;
pub use cloud::{Credits, Routine, RoutineDraft, RoutineRun};

/// Finished batches kept for the run view.
const MAX_KEPT_BATCHES: usize = 30;
/// How long a launched browser may take to open its debugging socket.
const CONNECT_PATIENCE: Duration = Duration::from_secs(20);
const TOKEN_CHECK_EVERY: Duration = Duration::from_secs(30);
const MAX_STEER_CHARS: usize = 2_000;
/// A task the engine says nothing about for this long has stalled.
const SILENCE_LIMIT_MS: u64 = 15 * 60 * 1_000;
/// How long the app waits at exit for the engines, the cloud and the browsers.
const EXIT_PATIENCE: Duration = Duration::from_secs(5);

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
static TOKEN_REFRESH: crate::log_streak::Streak =
  crate::log_streak::Streak::new(module_path!(), "Agent token refresh");

/// Called once at startup: launches need the app handle.
pub fn init(app: &tauri::AppHandle) {
  let _ = APP.set(app.clone());
  tauri::async_runtime::spawn(async {
    // Before anything that runs by itself.
    crate::access::start().await;
    schedule::start();
  });
  chat_sync::start(app);
  tauri::async_runtime::spawn_blocking(given_store::restore);
}

#[derive(Default)]
struct Store {
  batches: Vec<Batch>,
  links: HashMap<String, EngineLink>,
  wakers: HashMap<String, Arc<Notify>>,
  driving: HashSet<String>,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(|| Mutex::new(Store::default()));

fn store() -> MutexGuard<'static, Store> {
  STORE
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn now_ms() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|d| d.as_millis() as u64)
    .unwrap_or(0)
}

impl Store {
  fn batch_mut(&mut self, batch_id: &str) -> Option<&mut Batch> {
    self.batches.iter_mut().find(|b| b.id == batch_id)
  }

  /// Whether a profile has an active task other than `except`.
  fn busy(&self, profile_id: &str, except: Option<(&str, usize)>) -> bool {
    let here = self.batches.iter().filter(|batch| !batch.elsewhere);
    here.into_iter().any(|batch| {
      batch.tasks.iter().enumerate().any(|(index, task)| {
        task.profile_id == profile_id
          && task.status.is_active()
          && except != Some((batch.id.as_str(), index))
      })
    })
  }

  fn waker(&mut self, batch_id: &str) -> Arc<Notify> {
    self
      .wakers
      .entry(batch_id.to_string())
      .or_insert_with(|| Arc::new(Notify::new()))
      .clone()
  }

  /// Drop the oldest finished batches past the limits: one for the runs of
  /// routines, one for the person's own, one for the tasks of other agents,
  /// which also grow old. A run that is kept goes from every device.
  fn trim(&mut self) {
    let now = now_ms();
    for (routine, given, limit) in [
      (true, false, MAX_KEPT_BATCHES),
      (false, false, given_store::MAX_OWN),
      (false, true, given_store::MAX_KEPT),
    ] {
      let kind =
        |batch: &Batch| batch.routine_id.is_some() == routine && batch.given_by.is_some() == given;
      let mut over = self
        .batches
        .iter()
        .filter(|batch| kind(batch))
        .count()
        .saturating_sub(limit);
      let gone: Vec<String> = self
        .batches
        .iter()
        .filter(|batch| {
          let goes = kind(batch)
            && batch.is_finished()
            && (over > 0 || (given && given_store::is_old(batch, now)));
          if goes {
            over = over.saturating_sub(1);
          }
          goes
        })
        .map(|batch| batch.id.clone())
        .collect();
      for id in gone {
        self.batches.retain(|batch| batch.id != id);
        self.wakers.remove(&id);
        if !routine {
          forget_kept(&id);
        }
      }
    }
  }
}

// ---- What the window sees ----

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
  profile_id: String,
  task_id: Option<String>,
  run_id: Option<String>,
  status: TaskStatus,
  last_step: Option<Step>,
  pointer: Option<model::Point>,
  step_count: usize,
  approval: Option<Approval>,
  result: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  partial: Option<model::Partial>,
  error: Option<String>,
  data: Option<Value>,
  data_more: bool,
  credits_used: u64,
  started_at: Option<u64>,
  finished_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchView {
  id: String,
  routine_id: Option<String>,
  prompt: String,
  start_url: Option<String>,
  autonomy: Autonomy,
  max_credits: Option<u64>,
  headless: bool,
  concurrency: usize,
  created_at: u64,
  stopping: bool,
  finished: bool,
  tasks: Vec<TaskView>,
  tally: Tally,
  options: options::RunOptions,
  input: Option<String>,
  columns: Vec<output::Column>,
  given_by: Option<given::GivenBy>,
  budget: Option<u64>,
  from_account: bool,
  elsewhere: bool,
  names: HashMap<String, String>,
}

impl From<&Task> for TaskView {
  fn from(task: &Task) -> Self {
    Self {
      profile_id: task.profile_id.clone(),
      task_id: task.task_id.clone(),
      run_id: task.run_id.clone(),
      status: task.status,
      last_step: task.steps.back().cloned(),
      pointer: task.pointer(),
      step_count: task.steps.len(),
      approval: task.approval.clone(),
      result: task.result.clone(),
      partial: task.partial.clone(),
      error: task.error.clone(),
      data: task.data.clone(),
      data_more: task.data_more,
      credits_used: task.total_credits(),
      started_at: task.started_at,
      finished_at: task.finished_at,
    }
  }
}

impl From<&Batch> for BatchView {
  fn from(batch: &Batch) -> Self {
    Self {
      id: batch.id.clone(),
      routine_id: batch.routine_id.clone(),
      prompt: batch.order.prompt.clone(),
      start_url: batch.order.start_url.clone(),
      autonomy: batch.order.autonomy,
      max_credits: batch.order.max_credits,
      headless: batch.order.headless,
      concurrency: batch.concurrency,
      created_at: batch.created_at,
      stopping: batch.stopping,
      finished: batch.is_finished(),
      tasks: batch.tasks.iter().map(TaskView::from).collect(),
      tally: batch.tally(),
      options: batch.order.brief.options,
      input: batch.order.brief.input.clone(),
      columns: batch.order.brief.columns.clone(),
      given_by: batch.given_by.clone(),
      budget: batch.budget,
      from_account: batch.from_account,
      elsewhere: batch.elsewhere,
      names: batch.names.clone(),
    }
  }
}

/// A run changed on this device: show it, keep it and send it on.
fn publish(batch: &mut Batch) {
  batch.updated_at = now_ms().max(batch.updated_at + 1);
  show(batch);
  if batch.is_kept() {
    given_store::save_soon(&batch.id);
    chat_sync::changed();
  }
}

/// Each kept run's id, last change and whether it runs here.
fn stamps() -> Vec<(String, u64, bool)> {
  let store = store();
  let kept = store.batches.iter().filter(|batch| batch.is_kept());
  kept
    .map(|batch| {
      let active = !batch.elsewhere && !batch.is_finished();
      (batch.id.clone(), batch.updated_at, active)
    })
    .collect()
}

fn kept(batch_id: &str) -> Option<Batch> {
  let store = store();
  let mut kept = store.batches.iter().filter(|batch| batch.is_kept());
  kept.find(|batch| batch.id == batch_id).cloned()
}

/// A run of another device, put in place of this copy unless this one wins.
fn take_from_sync(mut remote: Batch) -> chat_sync::Merge {
  let mut store = store();
  let local = store.batches.iter().position(|b| b.id == remote.id);
  let known = local.map(|index| &store.batches[index]);
  let runs_here = known.is_some_and(|batch| !batch.elsewhere && !batch.is_finished());
  let merged = chat_sync::merge(
    known.map(|batch| batch.updated_at),
    remote.updated_at,
    runs_here,
  );
  if merged != chat_sync::Merge::Take {
    return merged;
  }
  remote.elsewhere = !remote.is_finished();
  // Its end is news on the device that ran it, not here.
  remote.restored = true;
  let id = remote.id.clone();
  show(&remote);
  match local {
    Some(index) => store.batches[index] = remote,
    None => {
      let at = store
        .batches
        .partition_point(|batch| batch.created_at <= remote.created_at);
      store.batches.insert(at, remote);
    }
  }
  given_store::save_soon(&id);
  merged
}

/// Another device deleted a run. What runs of it here stops first.
async fn remove_from_sync(batch_id: &str) -> bool {
  if kept(batch_id).is_none() {
    return false;
  }
  let _ = stop_agent_batch(batch_id.to_string()).await;
  let mut store = store();
  store.batches.retain(|batch| batch.id != batch_id);
  store.wakers.remove(batch_id);
  drop(store);
  given_store::save_soon(batch_id);
  true
}

fn show(batch: &Batch) {
  let _ = crate::events::emit("agent-batch", BatchView::from(batch));
  given::changed(batch);
}

/// A run that was kept is gone here: its file and its synced copy go too.
fn forget_kept(batch_id: &str) {
  given_store::save_soon(batch_id);
  chat_sync::deleted(batch_id);
}

// ---- Entitlement and engine support ----

async fn ensure_entitled() -> Result<(), String> {
  #[cfg(feature = "e2e")]
  if mock::active() {
    return Ok(());
  }
  match crate::cloud_auth::CLOUD_AUTH.entitlements().await {
    Some(entitlements) if entitlements.agent => Ok(()),
    _ => {
      token::clear();
      Err(crate::backend_error("AGENT_NOT_ENTITLED"))
    }
  }
}

async fn can_schedule() -> bool {
  #[cfg(feature = "e2e")]
  if mock::active() {
    return true;
  }
  crate::cloud_auth::CLOUD_AUTH
    .entitlements()
    .await
    .is_some_and(|e| e.scheduled_automation)
}

fn locale() -> String {
  crate::settings_manager::SettingsManager::instance()
    .load_settings()
    .ok()
    .and_then(|settings| settings.language)
    .unwrap_or_else(|| "en".to_string())
}

fn configure_params(token: &token::AgentToken) -> Value {
  json!({
    "apiBase": crate::cloud_auth::CLOUD_API_URL,
    "token": token.token,
    "locale": locale(),
  })
}

fn open_links() -> Vec<EngineLink> {
  let mut store = store();
  store.links.retain(|_, link| link.is_open());
  store.links.values().cloned().collect()
}

/// The agent token. Whoever asked, a newly minted one goes to every open
/// engine link, so no browser keeps the old one. A token that asks for a
/// reply goes to no other browser: each gets its own (`configure`).
async fn agent_token() -> Result<token::AgentToken, String> {
  let (token, minted) = token::current().await?;
  if minted && !token.ask {
    hand_out(configure_params(&token));
  }
  Ok(token)
}

fn hand_out(params: Value) {
  for link in open_links() {
    let params = params.clone();
    tokio::spawn(async move {
      let _ = link.call("Wayfern.agentConfigure", params).await;
    });
  }
}

/// The longest reply of a browser that Donut passes on.
const MAX_REPLY_CHARS: usize = 4_096;

/// When the token of a browser that has its own runs out, by profile.
static BROWSER_TOKENS: LazyLock<Mutex<HashMap<String, u64>>> =
  LazyLock::new(|| Mutex::new(HashMap::new()));

fn browser_tokens() -> MutexGuard<'static, HashMap<String, u64>> {
  BROWSER_TOKENS.lock().unwrap_or_else(|p| p.into_inner())
}

/// What a browser replied, for the cloud.
fn browser_reply(result: &Value) -> Option<&str> {
  result
    .get("reply")
    .and_then(Value::as_str)
    .filter(|reply| !reply.is_empty() && reply.chars().count() <= MAX_REPLY_CHARS)
}

/// Hand the current agent token to the engine. When the cloud asks for the
/// browser's reply, the browser then gets a token of its own. The cloud's
/// refusal of that second token stops no task: the first one stays.
async fn configure(profile_id: &str, link: &EngineLink) -> Result<(), String> {
  let account = token::account();
  let token = agent_token().await?;
  let result = link
    .call("Wayfern.agentConfigure", configure_params(&token))
    .await
    .map_err(|e| e.code())?;
  if !token.ask {
    browser_tokens().remove(profile_id);
    return Ok(());
  }
  let expires_at = match cloud::mint_browser_token(browser_reply(&result)).await {
    Ok(own) => match link
      .call("Wayfern.agentConfigure", configure_params(&own))
      .await
    {
      Ok(_) => own.expires_at,
      Err(e) => {
        log::warn!(
          "Browser agent token not taken profile={profile_id} err={}",
          error_code(&e.code())
        );
        token.expires_at
      }
    },
    Err(e) => {
      log::warn!(
        "Browser agent token refused profile={profile_id} err={}",
        error_code(&e)
      );
      token.expires_at
    }
  };
  let mut tokens = browser_tokens();
  if token::account() == account {
    tokens.insert(profile_id.to_string(), expires_at);
  }
  Ok(())
}

/// The account left this device. Nothing keeps its token: a browser that
/// stays open gets one of the next account before its next task.
pub(crate) fn forget_account() {
  // First, so that whatever is on its way sees the change.
  token::account_left();
  browser_tokens().clear();
  store().links.clear();
  playbooks::forget();
}

/// Keep the link to an engine that has the token of `account`, unless that
/// account left meanwhile.
fn keep_link(profile_id: &str, link: &EngineLink, account: u64) -> Result<(), String> {
  let mut store = store();
  if token::account() != account {
    return Err(crate::backend_error("CLOUD_NOT_SIGNED_IN"));
  }
  store.links.insert(profile_id.to_string(), link.clone());
  Ok(())
}

/// Open links whose own token runs out soon.
fn stale_browser_links() -> Vec<(String, EngineLink)> {
  let now = crate::proxy_manager::now_secs();
  let store = store();
  let mut tokens = browser_tokens();
  tokens.retain(|id, _| store.links.get(id).is_some_and(EngineLink::is_open));
  tokens
    .iter()
    .filter(|(_, expires_at)| token::needs_refresh(now, **expires_at))
    .filter_map(|(id, _)| Some((id.clone(), store.links.get(id)?.clone())))
    .collect()
}

/// Keeps every open link on a valid token while any link is open.
fn ensure_token_refresher() {
  static STARTED: AtomicBool = AtomicBool::new(false);
  if STARTED.swap(true, Ordering::SeqCst) {
    return;
  }
  tokio::spawn(async {
    loop {
      tokio::time::sleep(TOKEN_CHECK_EVERY).await;
      if open_links().is_empty() {
        continue;
      }
      match agent_token().await {
        Ok(_) => TOKEN_REFRESH.succeeded(),
        Err(e) => {
          TOKEN_REFRESH.failed(e);
          continue;
        }
      }
      for (profile_id, link) in stale_browser_links() {
        tokio::spawn(async move {
          let _ = configure(&profile_id, &link).await;
        });
      }
    }
  });
}

/// A browser asks for a new token at most this often.
const TOKEN_ASK_EVERY: Duration = Duration::from_secs(30);

/// Whether this ask of a browser is answered, or comes too soon.
fn takes_token_ask(
  asked: &mut HashMap<String, std::time::Instant>,
  profile_id: &str,
  now: std::time::Instant,
) -> bool {
  if asked
    .get(profile_id)
    .is_some_and(|last| now.duration_since(*last) < TOKEN_ASK_EVERY)
  {
    return false;
  }
  asked.insert(profile_id.to_string(), now);
  true
}

/// The engine cannot go on with its token: give its browser a new one. The
/// engine waits and continues its task by itself.
fn on_token_needed(profile_id: &str) {
  static ASKED: LazyLock<Mutex<HashMap<String, std::time::Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
  let mut asked = ASKED.lock().unwrap_or_else(|p| p.into_inner());
  if !takes_token_ask(&mut asked, profile_id, std::time::Instant::now()) {
    return;
  }
  let Some(link) = store().links.get(profile_id).cloned() else {
    return;
  };
  let profile_id = profile_id.to_string();
  tokio::spawn(async move {
    token::clear();
    if let Err(e) = configure(&profile_id, &link).await {
      log::warn!(
        "Agent token not renewed profile={profile_id} err={}",
        error_code(&e)
      );
    }
  });
}

/// Tell an engine to drop a task Donut no longer follows.
async fn stop_engine_task(link: EngineLink, task_id: String) {
  let params = json!({ "taskId": task_id, "action": "stop" });
  let _ = link.call("Wayfern.agentControl", params).await;
}

// ---- Engine events ----

/// Whether a task of the agent works in this profile now: a chat turn or a
/// run. Only an entitled account starts one.
pub(crate) fn working_in(profile_id: &str) -> bool {
  store().busy(profile_id, None) || chat::busy(profile_id, None)
}

/// When the work that goes on in this profile began, in milliseconds.
pub(crate) fn working_since(profile_id: &str) -> Option<u64> {
  let batch = store()
    .batches
    .iter()
    .filter(|batch| !batch.elsewhere)
    .flat_map(|batch| &batch.tasks)
    .find(|task| task.profile_id == profile_id && task.status.is_active())
    .and_then(|task| task.started_at);
  batch.or_else(|| chat::working_since(profile_id))
}

/// The facts an answer ends with, taken out of its text.
fn take_facts(event: EngineEvent) -> (EngineEvent, Vec<String>) {
  match event {
    EngineEvent::Finished {
      partial,
      status,
      result: Some(result),
      error,
      credits_used,
      data,
    } => {
      let (shown, facts) = prompt::take_memory(&result);
      (
        EngineEvent::Finished {
          partial,
          status,
          result: Some(shown),
          error,
          credits_used,
          data,
        },
        facts,
      )
    }
    other => (other, Vec::new()),
  }
}

/// The answer as the person sees it, without the agent's own notes, and its
/// object or list when the task asked for columns.
fn take_answer(event: EngineEvent, columns: &[output::Column]) -> EngineEvent {
  match event {
    EngineEvent::Finished {
      partial,
      status,
      result: Some(result),
      error,
      credits_used,
      data,
    } => {
      let (shown, found) = prompt::take_answer(&result, columns);
      EngineEvent::Finished {
        partial,
        status,
        result: Some(shown),
        error,
        credits_used,
        data: data.or(found),
      }
    }
    other => other,
  }
}

pub(crate) fn on_engine_event(profile_id: &str, method: &str, params: &Value) {
  if method == "Wayfern.agentHostCall" {
    host::on_call(profile_id, params);
    return;
  }
  if method == "Wayfern.agentTokenNeeded" {
    on_token_needed(profile_id);
    return;
  }
  let Some((task_id, event)) = EngineEvent::parse(method, params, now_ms()) else {
    return;
  };
  let first = matches!(event, EngineEvent::Finished { .. })
    .then(|| asked_again().remove(&task_id))
    .flatten();
  let event = match first {
    Some((_, first)) => better_end(first, event),
    None if breaks_off(&task_id, &event) => {
      let profile_id = profile_id.to_string();
      tokio::spawn(ask_for_result(profile_id, task_id, event));
      return;
    }
    None => event,
  };
  if let EngineEvent::Finished {
    status: TaskStatus::NoCredits,
    ..
  } = event
  {
    let profile_id = profile_id.to_string();
    tokio::spawn(async move {
      take_event(&profile_id, task_id, with_credit_reason(event).await);
    });
    return;
  }
  take_event(profile_id, task_id, event);
}

/// Ends without a result that wait for the agent's answer to one more message:
/// by task, with the profile.
static ASKED_AGAIN: LazyLock<Mutex<HashMap<String, (String, EngineEvent)>>> =
  LazyLock::new(Default::default);

fn asked_again() -> MutexGuard<'static, HashMap<String, (String, EngineEvent)>> {
  ASKED_AGAIN
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether a task of a run ended as done in the middle of its work. In a chat
/// the person is there and writes the next message.
fn breaks_off(task_id: &str, event: &EngineEvent) -> bool {
  let EngineEvent::Finished {
    status: TaskStatus::Done,
    result,
    ..
  } = event
  else {
    return false;
  };
  let store = store();
  let batch = store
    .batches
    .iter()
    .find(|batch| batch.task_index(task_id).is_some());
  batch.is_some_and(|batch| {
    let text = result.as_deref().unwrap_or_default();
    !batch.stopping && !prompt::has_result(text, &batch.order.brief.columns)
  })
}

/// The task goes on after this message, and its next end is the one that counts.
async fn ask_for_result(profile_id: String, task_id: String, event: EngineEvent) {
  let link = store().links.get(&profile_id).cloned();
  asked_again().insert(task_id.clone(), (profile_id.clone(), event));
  let sent = match link {
    Some(link) => {
      let message = json!({ "taskId": task_id, "text": prompt::RESULT_MISSING });
      link.call("Wayfern.agentMessage", message).await
    }
    None => Err(EngineError::Unsupported),
  };
  match sent {
    Ok(_) => log::info!("Agent asked for its result profile={profile_id} task={task_id}"),
    Err(e) => {
      log::warn!(
        "Agent not asked for its result profile={profile_id} task={task_id} err={}",
        error_code(&e.code())
      );
      if let Some((_, event)) = asked_again().remove(&task_id) {
        take_event(&profile_id, task_id, event);
      }
    }
  }
}

/// The second end, unless it failed: then the first answer is all there is. The
/// credits are those of both.
fn better_end(first: EngineEvent, second: EngineEvent) -> EngineEvent {
  match (first, second) {
    (
      EngineEvent::Finished {
        partial,
        status,
        result,
        error,
        data,
        ..
      },
      EngineEvent::Finished {
        status: TaskStatus::Failed | TaskStatus::NoCredits | TaskStatus::Budget,
        credits_used,
        ..
      },
    ) => EngineEvent::Finished {
      partial,
      status,
      result,
      error,
      credits_used,
      data,
    },
    (_, second) => second,
  }
}

/// How long the end of a task waits for the reason it got no credits.
const REASON_PATIENCE: Duration = Duration::from_secs(5);

/// The engine knows only that the cloud refused. The account knows why, and
/// the task keeps that reason for its row, its history and other agents.
async fn with_credit_reason(event: EngineEvent) -> EngineEvent {
  let EngineEvent::Finished {
    status,
    result,
    credits_used,
    data,
    partial,
    ..
  } = event
  else {
    return event;
  };
  let free = tokio::time::timeout(REASON_PATIENCE, cloud::free_credits())
    .await
    .ok()
    .flatten();
  EngineEvent::Finished {
    partial,
    status,
    result,
    error: Some(
      free
        .and_then(|free| free.refusal_error())
        .unwrap_or_else(|| crate::backend_error("NO_CREDITS")),
    ),
    credits_used,
    data,
  }
}

fn take_event(profile_id: &str, task_id: String, event: EngineEvent) {
  let (event, facts) = take_facts(event);
  let step = match &event {
    EngineEvent::Step(step) => Some(step.clone()),
    _ => None,
  };
  let question = match &event {
    EngineEvent::Approval(approval) => Some(approval.question.clone()),
    _ => None,
  };
  let (finished, waits) = {
    let mut store = store();
    let Some(batch) = store
      .batches
      .iter_mut()
      .find(|batch| batch.task_index(&task_id).is_some())
    else {
      drop(store);
      if chat::on_engine_event(profile_id, &task_id, take_answer(event, &[])) {
        memory::learn(profile_id, facts);
      }
      return;
    };
    let Some(index) = batch.task_index(&task_id) else {
      return;
    };
    let event = take_answer(event, &batch.order.brief.columns);
    let routine_id = batch.routine_id.clone();
    let task = &mut batch.tasks[index];
    if task.profile_id != profile_id || !task.apply(event, now_ms()) {
      return;
    }
    let done = task.status.is_final();
    let waits = routine_id.zip(task.run_id.clone()).zip(question);
    publish(batch);
    if let Some(step) = step {
      let _ = crate::events::emit(
        "agent-step",
        json!({ "batchId": batch.id, "profileId": profile_id, "taskId": task_id, "step": step }),
      );
    }
    (done.then(|| (batch.id.clone(), index)), waits)
  };
  memory::learn(profile_id, facts);
  if let Some(((routine_id, run_id), question)) = waits {
    integrations::report_needs_you(routine_id, run_id, profile_id.to_string(), question);
  }
  if let Some((batch_id, index)) = finished {
    finalize(&batch_id, index);
  }
}

/// The browser hung up: whatever ran there has ended.
pub(crate) fn on_link_closed(profile_id: &str) {
  let first: Vec<(String, (String, EngineEvent))> = asked_again()
    .extract_if(|_, (id, _)| id == profile_id)
    .collect();
  for (task_id, (_, event)) in first {
    take_event(profile_id, task_id, event);
  }
  let ended: Vec<(String, usize)> = {
    let mut store = store();
    store
      .links
      .retain(|id, link| id != profile_id || link.is_open());
    if store.links.contains_key(profile_id) {
      // An older link went, and what runs there now has a new one.
      return;
    }
    let now = now_ms();
    let mut ended = Vec::new();
    for batch in store.batches.iter_mut().filter(|batch| !batch.elsewhere) {
      let mut changed = false;
      for (index, task) in batch.tasks.iter_mut().enumerate() {
        if task.profile_id == profile_id && task.status.is_active() && task.task_id.is_some() {
          task.fail(crate::backend_error("AGENT_BROWSER_CLOSED"), now);
          ended.push((batch.id.clone(), index));
          changed = true;
        }
      }
      if changed {
        publish(batch);
      }
    }
    ended
  };
  for (batch_id, index) in ended {
    finalize(&batch_id, index);
  }
  chat::on_link_closed(profile_id);
}

/// A task ended: log it, let the batch start the next one, tell the cloud
/// and close a browser opened for it. Called once, by whatever ended it.
fn finalize(batch_id: &str, index: usize) {
  if let Some(after) = end_task(batch_id, index) {
    tokio::spawn(after);
  }
}

/// Profiles that the person took over, or whose window they brought to the
/// front, while a task worked there. That window stays open, also after they
/// gave the profile back.
static LOOKED_AT: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

fn looked_at() -> MutexGuard<'static, HashSet<String>> {
  LOOKED_AT
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The person asked for this profile's window, to look or to work there.
/// Only a task of a run closes a window, so nothing else is kept.
pub(crate) fn person_looks_at(profile_id: &str) {
  let in_a_run = store().busy(profile_id, None);
  if in_a_run {
    looked_at().insert(profile_id.to_string());
  }
}

/// Whether the window belongs to the person now: they took the profile over
/// or looked at it. Asked once, when its task ends.
fn window_is_the_persons(profile_id: &str) -> bool {
  let looked = looked_at().remove(profile_id);
  looked || crate::agent_console::held_by_person(profile_id)
}

/// What `finalize` does at once, and the work it leaves for after.
fn end_task(batch_id: &str, index: usize) -> Option<impl std::future::Future<Output = ()> + Send> {
  let (task, closes, waker) = {
    let mut store = store();
    let waker = store.waker(batch_id);
    let batch = store.batch_mut(batch_id)?;
    let task = batch.tasks.get(index).cloned()?;
    (task, batch.closes_browsers(), waker)
  };
  if let Some(task_id) = &task.task_id {
    let elapsed = task
      .started_at
      .zip(task.finished_at)
      .map(|(start, end)| end.saturating_sub(start))
      .unwrap_or(0);
    log::info!(
      "Agent task finished profile={} task={task_id} batch={batch_id} status={} credits={} err={} elapsed_ms={elapsed}",
      task.profile_id,
      task.status.run_status(),
      task.total_credits(),
      task.error.as_deref().map_or_else(|| "-".to_string(), error_code)
    );
  }
  waker.notify_one();
  crate::credits::changed();
  web::keep_picture(&task);
  let report = task
    .run_id
    .clone()
    .map(|run_id| (run_id, final_report(&task)));
  let theirs = window_is_the_persons(&task.profile_id);
  let close = (task.launched_here && closes && !theirs).then(|| task.profile_id.clone());
  Some(async move {
    let report = async {
      if let Some((run_id, patch)) = report {
        reports::finished(&run_id, patch).await;
      }
    };
    let close = async {
      // A chat or the next task may have the profile by now.
      if let Some(profile_id) = close.filter(|id| !working_in(id)) {
        stop_browser(&profile_id).await;
      }
    };
    tokio::join!(report, close);
  })
}

/// What the cloud records when a task ends. A retry has a run of its own,
/// so the credits are this attempt's.
fn final_report(task: &Task) -> Value {
  cloud::run_patch(
    task.status.run_status(),
    task.result.as_deref(),
    task.credits_used,
    task.error.as_deref(),
    task.data.as_ref(),
    task.data_more,
  )
}

fn open_link(profile_id: &str) -> Option<EngineLink> {
  store()
    .links
    .get(profile_id)
    .filter(|link| link.is_open())
    .cloned()
}

fn load_profile(profile_id: &str) -> Result<crate::profile::BrowserProfile, String> {
  crate::profile::ProfileManager::instance()
    .list_profiles()
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
    .into_iter()
    .find(|profile| profile.id.to_string() == profile_id)
    .ok_or_else(|| crate::backend_error("PROFILE_NOT_FOUND"))
}

/// Browsers on their way down. A new task waits for the end, or it would
/// attach to a browser that is about to go.
static CLOSING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
const CLOSE_PATIENCE: Duration = Duration::from_secs(30);

struct Closing(String);

impl Closing {
  fn start(profile_id: &str) -> Self {
    closing().insert(profile_id.to_string());
    Self(profile_id.to_string())
  }
}

impl Drop for Closing {
  fn drop(&mut self) {
    closing().remove(&self.0);
  }
}

fn closing() -> MutexGuard<'static, HashSet<String>> {
  CLOSING
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

async fn wait_until_closed(profile_id: &str) {
  let _ = tokio::time::timeout(CLOSE_PATIENCE, async {
    while closing().contains(profile_id) {
      tokio::time::sleep(Duration::from_millis(100)).await;
    }
  })
  .await;
}

async fn stop_browser(profile_id: &str) {
  let _closing = Closing::start(profile_id);
  #[cfg(feature = "e2e")]
  if mock::active() {
    store().links.remove(profile_id);
    mock::closed(profile_id);
    return;
  }
  let (Some(app), Ok(profile)) = (APP.get(), load_profile(profile_id)) else {
    return;
  };
  store().links.remove(profile_id);
  if let Err(e) = crate::browser_runner::kill_browser_profile(app.clone(), profile).await {
    log::warn!("Agent browser stop failed profile={profile_id} err=\"{e}\"");
  }
}

// ---- Starting tasks ----

fn browser_too_old() -> String {
  crate::backend_error("AGENT_UPDATE_BROWSER")
}

/// `profile` on a Wayfern whose agent may start. A stopped one moves to the
/// newest install first. A running browser is of the profile's own version,
/// because an update waits until it stops.
fn on_agent_version(
  profile: &crate::profile::BrowserProfile,
) -> Result<crate::profile::BrowserProfile, String> {
  if crate::wayfern_manager::runs_agent(&profile.version) {
    return Ok(profile.clone());
  }
  APP
    .get()
    .and_then(|app| {
      crate::auto_updater::AutoUpdater::instance().update_profile_to_latest_installed(app, profile)
    })
    .filter(|moved| crate::wayfern_manager::runs_agent(&moved.version))
    .ok_or_else(browser_too_old)
}

/// The link to a profile's engine, launching the browser when it is not
/// running. Returns whether this call launched it. `closes` stops a browser
/// launched here when its engine cannot be reached.
async fn attach(
  profile: &crate::profile::BrowserProfile,
  headless: bool,
  closes: bool,
) -> Result<(EngineLink, bool), String> {
  let profile_id = profile.id.to_string();
  let was_closing = closing().contains(&profile_id);
  let fresh;
  let profile = if was_closing {
    wait_until_closed(&profile_id).await;
    fresh = load_profile(&profile_id)?;
    &fresh
  } else {
    profile
  };
  let profile = &on_agent_version(profile)?;
  if let Some(link) = store()
    .links
    .get(&profile_id)
    .filter(|link| link.is_open())
    .cloned()
  {
    return Ok((link, false));
  }
  #[cfg(feature = "e2e")]
  if mock::active() {
    let link = mock::link(&profile_id);
    store().links.insert(profile_id, link.clone());
    return Ok((link, true));
  }
  let running = profile
    .process_id
    .is_some_and(crate::proxy_storage::is_process_running);
  if !running {
    let app = APP
      .get()
      .cloned()
      .ok_or_else(|| crate::backend_error("AGENT_BROWSER_UNREACHABLE"))?;
    crate::browser_runner::launch_browser_profile_impl(
      app,
      profile.clone(),
      None,
      crate::browser_runner::LaunchOptions::automation(None, headless),
    )
    .await?;
  }
  let fresh = load_profile(&profile_id)?;
  // The launch may have replaced a broken install with another build.
  if !crate::wayfern_manager::runs_agent(&fresh.version) {
    if !running && closes {
      stop_browser(&profile_id).await;
    }
    return Err(browser_too_old());
  }
  let link = match engine::connect(&fresh, CONNECT_PATIENCE).await {
    Ok(link) => link,
    Err(e) => {
      if !running && closes {
        stop_browser(&profile_id).await;
      }
      return Err(e.code());
    }
  };
  let account = token::account();
  let ready = match configure(&profile_id, &link).await {
    Ok(()) => keep_link(&profile_id, &link, account),
    refused => refused,
  };
  if let Err(code) = ready {
    if !running && closes {
      stop_browser(&profile_id).await;
    }
    return Err(code);
  }
  ensure_token_refresher();
  chat::stop_orphans(&profile_id, &link).await;
  Ok((link, !running))
}

/// `logins` goes only when the profile has some for the task's site.
fn start_params(task_id: &str, order: &Order, start: &briefing::Start) -> Value {
  let mut params = json!({
    "taskId": task_id,
    "prompt": start.prompt,
    "autonomy": order.autonomy.wire(),
  });
  if let Some(url) = &order.start_url {
    params["startUrl"] = Value::from(url.as_str());
  }
  if let Some(max) = order.max_credits {
    params["maxCredits"] = Value::from(max);
  }
  if !start.logins.is_empty() {
    params["logins"] = serde_json::to_value(&start.logins).unwrap_or(Value::Null);
  }
  params
}

async fn start_task(batch_id: String, index: usize, profile_id: String, order: Order) {
  // The engine's task, or none when the task ended before the engine had it.
  let outcome: Result<Option<String>, String> = async {
    let profile = load_profile(&profile_id)?;
    if profile.browser != "wayfern" {
      return Err(crate::backend_error("AGENT_UNSUPPORTED"));
    }
    let in_a_run = store().busy(&profile_id, Some((&batch_id, index)));
    if in_a_run || chat::busy(&profile_id, None) {
      return Err(crate::backend_error("AGENT_BUSY"));
    }
    let closes = store()
      .batch_mut(&batch_id)
      .is_some_and(|batch| batch.closes_browsers());
    let (link, launched) = attach(&profile, order.headless, closes).await?;
    let task_id = uuid::Uuid::new_v4().to_string();
    {
      let mut store = store();
      let Some(batch) = store.batch_mut(&batch_id) else {
        return Err(crate::backend_error("AGENT_BATCH_NOT_FOUND"));
      };
      let stopping = batch.stopping;
      let task = &mut batch.tasks[index];
      task.launched_here = launched;
      if stopping || task.status.is_final() {
        return Ok(None);
      }
      task.task_id = Some(task_id.clone());
      task.started_at = Some(now_ms());
    }
    let start = briefing::prepare(
      &task_id,
      &profile,
      &order.prompt,
      order.start_url.as_deref(),
      &order.brief,
      order.autonomy == batch::Autonomy::Ask,
    )
    .await?;
    match link
      .call("Wayfern.agentStart", start_params(&task_id, &order, &start))
      .await
    {
      Ok(_) => Ok(Some(task_id)),
      Err(e) => {
        // No answer is not a no: the engine may have the task.
        if matches!(e, EngineError::Gone(_)) {
          tokio::spawn(stop_engine_task(link.clone(), task_id));
        }
        Err(e.code())
      }
    }
  }
  .await;

  enum Next {
    Nothing,
    Finalize,
    Report(String, u64),
    CloseBrowser,
  }
  let next = {
    let mut store = store();
    let Some(batch) = store.batch_mut(&batch_id) else {
      return;
    };
    let closes = batch.closes_browsers();
    let task = &mut batch.tasks[index];
    if task.status.is_final() {
      // It ended meanwhile and was finalized then; a browser launched for it
      // after that is still open.
      if matches!(outcome, Ok(None)) && task.launched_here && closes {
        Next::CloseBrowser
      } else {
        Next::Nothing
      }
    } else {
      let next = match &outcome {
        Ok(None) => {
          task.status = TaskStatus::Stopped;
          task.finished_at = Some(now_ms());
          Next::Finalize
        }
        Ok(Some(task_id)) => {
          if task.status == TaskStatus::Launching {
            task.status = TaskStatus::Running;
          }
          log::info!("Agent task started profile={profile_id} task={task_id} batch={batch_id}");
          match &task.run_id {
            Some(run_id) => Next::Report(run_id.clone(), task.credits_used),
            None => Next::Nothing,
          }
        }
        Err(code) => {
          log::warn!(
            "Agent task did not start profile={profile_id} batch={batch_id} err={}",
            error_code(code)
          );
          task.fail(code.clone(), now_ms());
          Next::Finalize
        }
      };
      publish(batch);
      next
    }
  };
  match next {
    Next::Nothing => {}
    Next::Finalize => finalize(&batch_id, index),
    Next::Report(run_id, spent) => reports::running(&run_id, spent).await,
    Next::CloseBrowser => {
      if !window_is_the_persons(&profile_id) {
        stop_browser(&profile_id).await;
      }
    }
  }
}

/// The bare code out of a `{"code": ...}` string, for a log line.
fn error_code(error: &str) -> String {
  serde_json::from_str::<Value>(error)
    .ok()
    .and_then(|v| v.get("code").and_then(Value::as_str).map(str::to_string))
    .unwrap_or_else(|| "UNKNOWN".to_string())
}

/// Start queued tasks while the batch has room, at most
/// `bulk_launch_concurrency` launching at once and `bulk_launch_delay_ms`
/// apart, as a bulk launch does.
async fn drive(batch_id: String) {
  let settings = crate::settings_manager::SettingsManager::instance()
    .load_settings()
    .ok();
  let delay = Duration::from_millis(
    settings
      .as_ref()
      .map(|s| u64::from(s.bulk_launch_delay_ms))
      .unwrap_or(u64::from(
        crate::settings_manager::DEFAULT_BULK_LAUNCH_DELAY_MS,
      )),
  );
  let launching = Arc::new(tokio::sync::Semaphore::new(
    settings
      .as_ref()
      .map(|s| s.bulk_launch_concurrency as usize)
      .unwrap_or(crate::settings_manager::DEFAULT_BULK_LAUNCH_CONCURRENCY as usize)
      .max(1),
  ));
  let waker = store().waker(&batch_id);
  loop {
    end_silent(&batch_id);
    end_unanswered(&batch_id);
    given::follow_person(&batch_id);
    let next = {
      let mut store = store();
      let Some(batch) = store.batch_mut(&batch_id) else {
        break;
      };
      if batch.is_finished() {
        let tally = batch.tally();
        log::info!(
          "Agent batch finished batch={batch_id} done={} failed={} stopped={} credits={}",
          tally.done,
          tally.failed,
          tally.stopped,
          tally.credits_used
        );
        break;
      }
      let given = batch.given_by.is_some();
      let next = batch.take_next(|id| given && crate::agent_console::person_in_control(id));
      if next.is_some() {
        publish(batch);
      }
      next.map(|index| {
        let mut order = batch.order.clone();
        order.max_credits = batch.max_credits(index);
        (index, batch.tasks[index].profile_id.clone(), order)
      })
    };
    match next {
      // The other profiles used the whole budget.
      Some((index, profile_id, order)) if order.max_credits == Some(0) => {
        set_status(&batch_id, &profile_id, TaskStatus::Budget);
        log::debug!("Agent task not started, budget used batch={batch_id} index={index}");
      }
      Some((index, profile_id, order)) => {
        let Ok(permit) = launching.clone().acquire_owned().await else {
          break;
        };
        let id = batch_id.clone();
        let wake = waker.clone();
        tokio::spawn(async move {
          start_task(id, index, profile_id, order).await;
          drop(permit);
          wake.notify_one();
        });
        tokio::time::sleep(delay).await;
      }
      None => {
        tokio::select! {
          _ = waker.notified() => {}
          _ = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
      }
    }
  }
  store().driving.remove(&batch_id);
}

/// End the tasks the engine has said nothing about for `SILENCE_LIMIT_MS`,
/// so the batch can finish. Their engines are told to stop them.
fn end_silent(batch_id: &str) {
  let ended: Vec<(usize, Option<(EngineLink, String)>)> = {
    let mut store = store();
    let now = now_ms();
    let Some(batch) = store.batch_mut(batch_id) else {
      return;
    };
    let silent = batch.silent(now, SILENCE_LIMIT_MS);
    if silent.is_empty() {
      return;
    }
    let ended: Vec<(usize, String, Option<String>)> = silent
      .into_iter()
      .map(|index| {
        let task = &mut batch.tasks[index];
        task.fail(crate::backend_error("AGENT_TASK_SILENT"), now);
        (index, task.profile_id.clone(), task.task_id.clone())
      })
      .collect();
    publish(batch);
    ended
      .into_iter()
      .map(|(index, profile_id, task_id)| {
        let link = store.links.get(&profile_id).cloned();
        (index, link.zip(task_id))
      })
      .collect()
  };
  for (index, engine) in ended {
    if let Some((link, task_id)) = engine {
      tokio::spawn(stop_engine_task(link, task_id));
    }
    finalize(batch_id, index);
  }
}

/// A question of a routine waits for the person until the routine's next run,
/// and this long at most.
const ANSWER_LIMIT_MS: u64 = 24 * 60 * 60 * 1_000;

/// End the tasks of `batch` that wait for an answer since before `since`, and
/// with them, for a run that a newer one replaces, the tasks that never
/// started. Nothing they asked about happens. Returns each with its engine.
fn give_up_waiting(
  batch: &mut Batch,
  since: u64,
  replaced: bool,
  now: u64,
) -> Vec<(usize, Option<String>)> {
  let waits = |task: &Task| {
    task.status == TaskStatus::NeedsApproval && task.asked_at().is_none_or(|at| at <= since)
  };
  if batch.routine_id.is_none() || !batch.tasks.iter().any(waits) {
    return Vec::new();
  }
  let mut ended = Vec::new();
  for (index, task) in batch.tasks.iter_mut().enumerate() {
    if waits(task) || (replaced && task.status == TaskStatus::Queued) {
      task.status = TaskStatus::Stopped;
      task.approval = None;
      task.error = Some(crate::backend_error("AGENT_NOT_ANSWERED"));
      task.finished_at = Some(now);
      ended.push((index, task.task_id.clone()));
    }
  }
  ended
}

/// The engines of ended tasks, to tell them to stop.
fn engines_of(
  store: &Store,
  batch_id: &str,
  ended: &[(usize, Option<String>)],
) -> Vec<(EngineLink, String)> {
  let Some(batch) = store.batches.iter().find(|batch| batch.id == batch_id) else {
    return Vec::new();
  };
  ended
    .iter()
    .filter_map(|(index, task_id)| {
      let link = store.links.get(&batch.tasks[*index].profile_id)?;
      Some((link.clone(), task_id.clone()?))
    })
    .collect()
}

/// The questions of a routine's run that nobody answered in time.
fn end_unanswered(batch_id: &str) {
  let (ended, engines) = {
    let mut store = store();
    let now = now_ms();
    let Some(batch) = store.batch_mut(batch_id) else {
      return;
    };
    let ended = give_up_waiting(batch, now.saturating_sub(ANSWER_LIMIT_MS), false, now);
    if ended.is_empty() {
      return;
    }
    publish(batch);
    let engines = engines_of(&store, batch_id, &ended);
    (ended, engines)
  };
  for (link, task_id) in engines {
    tokio::spawn(stop_engine_task(link, task_id));
  }
  for (index, _) in ended {
    finalize(batch_id, index);
  }
}

/// A routine runs again: what its earlier runs still ask is not answered any
/// more. Done before the new run starts, so its profiles and their browsers
/// are free. Waits at most `EXIT_PATIENCE`.
async fn end_unanswered_runs(routine_id: &str) {
  let mut stopped = Vec::new();
  let mut engines = Vec::new();
  {
    let mut store = store();
    let now = now_ms();
    let ids: Vec<String> = store
      .batches
      .iter()
      .filter(|batch| batch.routine_id.as_deref() == Some(routine_id))
      .map(|batch| batch.id.clone())
      .collect();
    for id in ids {
      let Some(batch) = store.batch_mut(&id) else {
        continue;
      };
      let ended = give_up_waiting(batch, now, true, now);
      if ended.is_empty() {
        continue;
      }
      publish(batch);
      engines.extend(engines_of(&store, &id, &ended));
      stopped.extend(ended.into_iter().map(|(index, _)| (id.clone(), index)));
    }
  }
  if stopped.is_empty() {
    return;
  }
  log::info!(
    "Agent routine questions ended unanswered routine={routine_id} tasks={}",
    stopped.len()
  );
  let work = async {
    // The engine first: a closed question cannot be acted on.
    futures_util::future::join_all(
      engines
        .into_iter()
        .map(|(link, task_id)| stop_engine_task(link, task_id)),
    )
    .await;
    futures_util::future::join_all(
      stopped
        .iter()
        .filter_map(|(batch_id, index)| end_task(batch_id, *index)),
    )
    .await;
  };
  if tokio::time::timeout(EXIT_PATIENCE, work).await.is_err() {
    log::warn!("Agent routine questions ended slowly routine={routine_id}");
  }
}

fn ensure_driving(batch_id: &str) {
  if store().driving.insert(batch_id.to_string()) {
    tokio::spawn(drive(batch_id.to_string()));
  }
}

struct BatchSpec {
  /// The id the account page gave it; a new one when there is none.
  page_id: Option<String>,
  order: Order,
  profile_ids: Vec<String>,
  concurrency: Option<usize>,
  routine_id: Option<String>,
  cloud_batch_id: Option<String>,
  runs: HashMap<String, String>,
  given_by: Option<given::GivenBy>,
  budget: Option<u64>,
}

impl BatchSpec {
  /// A run that belongs to no routine.
  fn one_off(order: Order, profile_ids: Vec<String>, concurrency: Option<usize>) -> Self {
    Self {
      page_id: None,
      order,
      profile_ids,
      concurrency,
      routine_id: None,
      cloud_batch_id: None,
      runs: HashMap::new(),
      given_by: None,
      budget: None,
    }
  }
}

fn default_concurrency() -> usize {
  crate::settings_manager::SettingsManager::instance()
    .load_settings()
    .map(|s| s.bulk_launch_concurrency as usize)
    .unwrap_or(crate::settings_manager::DEFAULT_BULK_LAUNCH_CONCURRENCY as usize)
}

fn checked_profiles(profile_ids: Vec<String>) -> Result<Vec<String>, String> {
  let profile_ids: Vec<String> = profile_ids
    .into_iter()
    .map(|id| id.trim().to_string())
    .filter(|id| !id.is_empty())
    .collect();
  if profile_ids.is_empty() {
    return Err(crate::backend_error("AGENT_NO_PROFILES"));
  }
  if profile_ids.len() > batch::MAX_PROFILES {
    return Err(too_many_profiles(batch::MAX_PROFILES));
  }
  Ok(profile_ids)
}

pub(crate) fn too_many_profiles(max: usize) -> String {
  json!({ "code": "AGENT_TOO_MANY_PROFILES", "params": { "max": max.to_string() } }).to_string()
}

fn start_batch(spec: BatchSpec) -> Result<BatchView, String> {
  let profile_ids = checked_profiles(spec.profile_ids)?;
  // A person sees which profiles are busy. Another agent does not, and may
  // send the same task twice, so it gets all of its profiles or none.
  let given = spec.given_by.is_some();
  if given && profile_ids.iter().any(|id| chat::busy(id, None)) {
    return Err(crate::backend_error("AGENT_BUSY"));
  }
  let mut store = store();
  let taken = |id: &String| store.batches.iter().any(|b| b.holds(id));
  if profile_ids.iter().all(|id| store.busy(id, None)) || (given && profile_ids.iter().any(taken)) {
    return Err(crate::backend_error("AGENT_BUSY"));
  }
  let concurrency = batch::clamp_concurrency(spec.concurrency, default_concurrency());
  let from_account = spec.page_id.is_some();
  let mut batch = Batch::new(
    spec
      .page_id
      .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
    spec.order,
    profile_ids,
    concurrency,
    now_ms(),
  );
  batch.routine_id = spec.routine_id;
  batch.cloud_batch_id = spec.cloud_batch_id;
  batch.given_by = spec.given_by;
  batch.budget = spec.budget;
  batch.from_account = from_account;
  batch.computer = web::computer_id();
  for task in &mut batch.tasks {
    task.run_id = spec.runs.get(&task.profile_id).cloned();
  }
  log::info!(
    "Agent batch started batch={} profiles={} concurrency={concurrency} headless={} routine={} given_by={}",
    batch.id,
    batch.tasks.len(),
    batch.order.headless,
    batch.routine_id.as_deref().unwrap_or("-"),
    batch.given_by.as_ref().map_or("-", |by| by.via.name())
  );
  let view = BatchView::from(&batch);
  let id = batch.id.clone();
  let is_kept = batch.is_kept();
  store.batches.push(batch);
  store.trim();
  drop(store);
  if is_kept {
    given_store::save_now(&id);
    chat_sync::changed();
  }
  let _ = crate::events::emit("agent-batch", &view);
  ensure_driving(&id);
  Ok(view)
}

fn run_ids(started: cloud::StartedBatch) -> HashMap<String, String> {
  started
    .runs
    .into_iter()
    .map(|run| (run.profile_id, run.run_id))
    .collect()
}

/// A batch of a routine, with a run in the cloud for each profile. For a
/// scheduled fire the cloud made batch `cloud_batch_id` and its runs; else
/// they are made here, and end as failed when the batch cannot start.
async fn run_routine(
  routine: Routine,
  profile_ids: Option<Vec<String>>,
  cloud_batch_id: Option<&str>,
  input: Option<&str>,
) -> Result<BatchView, String> {
  let profile_ids = checked_profiles(profile_ids.unwrap_or_else(|| routine.profile_ids.clone()))?;
  let (prompt, start_url) = cloud::checked_order(&routine.prompt, routine.start_url.as_deref())?;
  end_unanswered_runs(&routine.id).await;
  let started = cloud::start_runs(&routine.id, &profile_ids, cloud_batch_id).await?;
  let batch_id = started.batch_id.clone();
  let runs = run_ids(started);
  let brief = Brief {
    options: routine.options(),
    input: input
      .map(str::trim)
      .filter(|input| !input.is_empty())
      .map(str::to_string),
    columns: routine.columns(),
    playbook_ids: routine.playbook_ids.clone(),
    from_agent: false,
  };
  let view = start_batch(BatchSpec {
    page_id: None,
    order: Order {
      prompt,
      start_url,
      autonomy: routine.autonomy.unwrap_or_default(),
      max_credits: routine.max_credits_per_run,
      headless: true,
      brief,
    },
    profile_ids,
    concurrency: routine.concurrency,
    routine_id: Some(routine.id),
    cloud_batch_id: Some(batch_id),
    runs: runs.clone(),
    given_by: None,
    budget: None,
  });
  if let (Err(e), None) = (&view, cloud_batch_id) {
    reports::fail_runs(runs.into_values(), e).await;
  }
  view
}

/// One fire of a routine: the cloud made batch `batch_id` with a run for
/// each profile. A fire that cannot run ends those runs as failed, with the
/// reason.
pub(crate) async fn run_fire(fire: &Fire) -> Result<Value, String> {
  let (routine_id, batch_id) = (fire.routine_id.as_str(), fire.batch_id.as_str());
  let outcome = async {
    ensure_entitled().await?;
    let mut routine = cloud::get_routine(routine_id).await?;
    plans::may_fire(&routine, fire).await?;
    // The fire can make the agent ask, and never the other way round.
    if fire.autonomy == Some(Autonomy::Ask) {
      routine.autonomy = fire.autonomy;
    }
    log::info!(
      "Agent routine fired routine={routine_id} batch={batch_id} input={}",
      fire.input.is_some()
    );
    run_routine(routine, None, Some(batch_id), fire.input.as_deref()).await
  }
  .await;
  match outcome {
    Ok(view) => Ok(json!({ "batchId": view.id, "profiles": view.tasks.len() })),
    Err(e) => {
      log::warn!(
        "Agent routine fire refused routine={routine_id} batch={batch_id} err={}",
        error_code(&e)
      );
      if let Ok(started) = cloud::start_runs(routine_id, &[], Some(batch_id)).await {
        reports::fail_runs(run_ids(started).into_values(), &e).await;
      }
      Err(e)
    }
  }
}

/// A routine the cloud fired on its schedule, over the remote bridge.
pub(crate) async fn run_routine_from_cloud(params: &Value) -> Result<Value, String> {
  let fire = serde_json::from_value::<Fire>(params.clone())
    .map_err(|_| crate::backend_error("AGENT_ROUTINE_NOT_FOUND"))?;
  run_fire(&fire).await
}

// ---- Commands ----

#[tauri::command]
pub async fn get_agent_credits() -> Result<Credits, String> {
  ensure_entitled().await?;
  cloud::credits().await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRequest {
  profile_ids: Vec<String>,
  prompt: String,
  #[serde(default)]
  start_url: Option<String>,
  #[serde(default)]
  autonomy: Autonomy,
  #[serde(default)]
  max_credits: Option<u64>,
  #[serde(default)]
  concurrency: Option<usize>,
  #[serde(default)]
  effort: Option<options::Effort>,
  #[serde(default)]
  pace: Option<options::Pace>,
  #[serde(default)]
  caps: Option<options::Caps>,
  /// What each profile's answer gives back, for the table.
  #[serde(default)]
  columns: Vec<output::Column>,
}

#[tauri::command]
pub async fn start_agent_batch(request: TaskRequest) -> Result<BatchView, String> {
  ensure_entitled().await?;
  let (prompt, start_url) = cloud::checked_order(&request.prompt, request.start_url.as_deref())?;
  if request.max_credits == Some(0) {
    return Err(crate::backend_error("AGENT_ROUTINE_INVALID"));
  }
  let options = options::RunOptions {
    effort: request.effort.unwrap_or_default(),
    pace: request.pace.unwrap_or_default(),
    caps: request.caps,
  }
  .checked();
  let columns = output::checked(Some(output::Output {
    columns: request.columns,
  }))?
  .map(|output| output.columns)
  .unwrap_or_default();
  start_batch(BatchSpec::one_off(
    Order {
      prompt,
      start_url,
      autonomy: request.autonomy,
      max_credits: request.max_credits,
      headless: false,
      brief: Brief {
        options,
        columns,
        ..Brief::default()
      },
    },
    request.profile_ids,
    request.concurrency,
  ))
}

#[tauri::command]
pub async fn list_agent_batches() -> Result<Vec<BatchView>, String> {
  ensure_entitled().await?;
  Ok(store().batches.iter().rev().map(BatchView::from).collect())
}

#[tauri::command]
pub async fn get_agent_task_steps(
  batch_id: String,
  profile_id: String,
) -> Result<Vec<Step>, String> {
  ensure_entitled().await?;
  let store = store();
  store
    .batches
    .iter()
    .find(|b| b.id == batch_id)
    .and_then(|b| b.tasks.iter().find(|t| t.profile_id == profile_id))
    .map(|task| task.steps.iter().cloned().collect())
    .ok_or_else(|| crate::backend_error("AGENT_TASK_NOT_FOUND"))
}

/// The link and engine task of a profile's active task in a batch.
fn active_task(batch_id: &str, profile_id: &str) -> Result<(EngineLink, String), String> {
  let store = store();
  let task = store
    .batches
    .iter()
    .find(|b| b.id == batch_id && !b.elsewhere)
    .and_then(|b| b.tasks.iter().find(|t| t.profile_id == profile_id))
    .filter(|t| t.status.is_active())
    .ok_or_else(|| crate::backend_error("AGENT_TASK_NOT_FOUND"))?;
  let task_id = task
    .task_id
    .clone()
    .ok_or_else(|| crate::backend_error("AGENT_TASK_NOT_FOUND"))?;
  let link = store
    .links
    .get(profile_id)
    .filter(|link| link.is_open())
    .cloned()
    .ok_or_else(|| crate::backend_error("AGENT_BROWSER_UNREACHABLE"))?;
  Ok((link, task_id))
}

fn set_status(batch_id: &str, profile_id: &str, status: TaskStatus) {
  let ended = {
    let mut store = store();
    let Some(batch) = store.batch_mut(batch_id) else {
      return;
    };
    let Some(index) = batch.tasks.iter().position(|t| t.profile_id == profile_id) else {
      return;
    };
    let task = &mut batch.tasks[index];
    if task.status.is_final() {
      return;
    }
    let now = now_ms();
    task.status = status;
    task.heard_at = Some(now);
    if status.is_final() {
      task.finished_at = Some(now);
    }
    publish(batch);
    status.is_final().then_some(index)
  };
  if let Some(index) = ended {
    finalize(batch_id, index);
  }
}

fn checked_steer(message: Option<String>) -> Result<String, String> {
  let message = message.unwrap_or_default().trim().to_string();
  if message.is_empty() {
    return Err(crate::backend_error("AGENT_NOTE_EMPTY"));
  }
  if message.chars().count() > MAX_STEER_CHARS {
    return Err(
      json!({ "code": "AGENT_TEXT_TOO_LONG", "params": { "max": MAX_STEER_CHARS.to_string() } })
        .to_string(),
    );
  }
  Ok(message)
}

#[tauri::command]
pub async fn control_agent_task(
  batch_id: String,
  profile_id: String,
  action: String,
  message: Option<String>,
) -> Result<(), String> {
  ensure_entitled().await?;
  let mut params = match action.as_str() {
    "pause" | "resume" | "stop" => json!({}),
    "steer" => json!({ "message": checked_steer(message)? }),
    _ => return Err(crate::backend_error("AGENT_ACTION_INVALID")),
  };
  let (link, task_id) = active_task(&batch_id, &profile_id)?;
  params["taskId"] = Value::from(task_id);
  params["action"] = Value::from(action.as_str());
  match link.call("Wayfern.agentControl", params).await {
    Ok(_) => {
      match action.as_str() {
        "pause" => set_status(&batch_id, &profile_id, TaskStatus::Paused),
        "resume" => set_status(&batch_id, &profile_id, TaskStatus::Running),
        _ => {}
      }
      Ok(())
    }
    // A browser that cannot hear the stop has stopped the task anyway.
    Err(EngineError::Gone(_)) if action == "stop" => {
      set_status(&batch_id, &profile_id, TaskStatus::Stopped);
      Ok(())
    }
    Err(e) => Err(e.code()),
  }
}

#[tauri::command]
pub async fn answer_agent_approval(
  batch_id: String,
  profile_id: String,
  approval_id: String,
  approve: bool,
  text: Option<String>,
) -> Result<(), String> {
  ensure_entitled().await?;
  let (link, task_id) = active_task(&batch_id, &profile_id)?;
  let answer = answers::claim(answers::key(&task_id, &approval_id))?;
  let mut params = json!({ "taskId": task_id, "approvalId": approval_id, "approve": approve });
  if let Some(text) = text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
    params["text"] = Value::from(checked_steer(Some(text))?);
  }
  link
    .call("Wayfern.agentAnswer", params)
    .await
    .map_err(|e| e.code())?;
  answer.delivered();
  let mut store = store();
  if let Some(batch) = store.batch_mut(&batch_id) {
    if let Some(task) = batch.tasks.iter_mut().find(|t| t.profile_id == profile_id) {
      if task.answered(&approval_id, now_ms()) {
        publish(batch);
      }
    }
  }
  Ok(())
}

#[tauri::command]
pub async fn stop_agent_batch(batch_id: String) -> Result<(), String> {
  ensure_entitled().await?;
  // The id goes to the log, so it is the kept one and not the caller's text.
  let (batch_id, (running, queued)) = {
    let mut store = store();
    let batch = store
      .batch_mut(&batch_id)
      .ok_or_else(|| crate::backend_error("AGENT_BATCH_NOT_FOUND"))?;
    if batch.elsewhere {
      return Err(crate::backend_error("AGENT_BROWSER_UNREACHABLE"));
    }
    let stopped = batch.stop_all(now_ms());
    publish(batch);
    (batch.id.clone(), stopped)
  };
  log::info!(
    "Agent batch stopping batch={batch_id} running={} queued={}",
    running.len(),
    queued.len()
  );
  for index in queued {
    finalize(&batch_id, index);
  }
  for (profile_id, _) in running {
    let batch_id = batch_id.clone();
    tokio::spawn(async move {
      let _ = control_agent_task(batch_id, profile_id, "stop".to_string(), None).await;
    });
  }
  if let Some(waker) = store().wakers.get(&batch_id) {
    waker.notify_one();
  }
  Ok(())
}

#[tauri::command]
pub async fn retry_agent_batch(batch_id: String) -> Result<usize, String> {
  ensure_entitled().await?;
  let (routine_id, failed) = {
    let store = store();
    let batch = store
      .batches
      .iter()
      .find(|b| b.id == batch_id)
      .ok_or_else(|| crate::backend_error("AGENT_BATCH_NOT_FOUND"))?;
    (batch.routine_id.clone(), batch.failed_profiles())
  };
  // The cloud has a routine's failed runs as ended: each new attempt gets a
  // run of its own.
  let mut runs = match routine_id {
    Some(routine_id) if !failed.is_empty() => {
      run_ids(cloud::start_runs(&routine_id, &failed, None).await?)
    }
    _ => HashMap::new(),
  };
  let count = {
    let mut store = store();
    store.batch_mut(&batch_id).map(|batch| {
      let requeued = batch.retry_failed();
      for &index in &requeued {
        let task = &mut batch.tasks[index];
        task.run_id = runs.remove(&task.profile_id);
      }
      publish(batch);
      requeued.len()
    })
  };
  // Runs no task took: the batch went, or another retry took the task.
  if !runs.is_empty() {
    let error = crate::backend_error("AGENT_TASK_NOT_FOUND");
    reports::fail_runs(runs.into_values(), &error).await;
  }
  let count = count.ok_or_else(|| crate::backend_error("AGENT_BATCH_NOT_FOUND"))?;
  if count > 0 {
    log::info!("Agent batch retrying batch={batch_id} tasks={count}");
    ensure_driving(&batch_id);
  }
  Ok(count)
}

#[tauri::command]
pub async fn dismiss_agent_batch(batch_id: String) -> Result<(), String> {
  ensure_entitled().await?;
  let mut store = store();
  let index = store
    .batches
    .iter()
    .position(|b| b.id == batch_id)
    .ok_or_else(|| crate::backend_error("AGENT_BATCH_NOT_FOUND"))?;
  if !store.batches[index].is_finished() {
    return Err(crate::backend_error("AGENT_BUSY"));
  }
  let gone = store.batches.remove(index);
  store.wakers.remove(&batch_id);
  if gone.is_kept() {
    forget_kept(&batch_id);
  }
  Ok(())
}

#[tauri::command]
pub async fn list_agent_routines() -> Result<Vec<Routine>, String> {
  ensure_entitled().await?;
  let routines = cloud::list_routines().await?;
  schedule::observe(&routines);
  Ok(routines)
}

/// A routine as the cloud has it, when all of it is the person's own.
async fn known_routine(id: &str) -> Option<Routine> {
  let routine = cloud::get_routine(id).await.ok()?;
  plans::knows(&Plan::routine(&routine))
    .await
    .then_some(routine)
}

/// Create a routine (`id` none) or change one. Schedules need the plan.
async fn save_routine(id: Option<&str>, draft: RoutineDraft) -> Result<Routine, String> {
  if draft.schedule.is_some() && !can_schedule().await {
    return Err(crate::backend_error("SCHEDULED_AUTOMATION_NOT_ENTITLED"));
  }
  let before = match id {
    Some(id) => {
      let now = cloud::get_routine(id).await.ok();
      plans::before(now.as_ref().map(Plan::routine)).await
    }
    None => plans::Before::New,
  };
  let chose = draft.autonomy.is_some();
  let saved = match id {
    Some(id) => cloud::update_routine(id, draft).await?,
    None => cloud::create_routine(draft).await?,
  };
  // The webhook has its own button, and the choice is left out until it is made.
  let written = |name: &str| name != "hook" && (chose || name != "autonomy");
  plans::saved_here(Plan::routine(&saved), before, written).await;
  schedule::changed();
  let _ = crate::events::emit_empty("agent-routines-changed");
  Ok(saved)
}

/// The routines of the account, as the cloud keeps them.
pub(crate) async fn routines_of_account() -> Result<Vec<Routine>, String> {
  ensure_entitled().await?;
  cloud::list_routines().await
}

async fn remove_routine(id: &str) -> Result<(), String> {
  cloud::delete_routine(id).await?;
  schedule::changed();
  let _ = crate::events::emit_empty("agent-routines-changed");
  Ok(())
}

#[tauri::command]
pub async fn create_agent_routine(routine: RoutineDraft) -> Result<Routine, String> {
  ensure_entitled().await?;
  save_routine(None, routine).await
}

#[tauri::command]
pub async fn update_agent_routine(id: String, routine: RoutineDraft) -> Result<Routine, String> {
  ensure_entitled().await?;
  save_routine(Some(&id), routine).await
}

#[tauri::command]
pub async fn delete_agent_routine(id: String) -> Result<(), String> {
  ensure_entitled().await?;
  remove_routine(&id).await
}

#[tauri::command]
pub async fn list_agent_routine_runs(id: String) -> Result<Vec<RoutineRun>, String> {
  ensure_entitled().await?;
  cloud::list_runs(&id).await
}

#[tauri::command]
pub async fn run_agent_routine(
  id: String,
  profile_ids: Option<Vec<String>>,
) -> Result<BatchView, String> {
  ensure_entitled().await?;
  let routine = cloud::get_routine(&id).await?;
  // A list shows its name and not what it does, so one that another device
  // changed asks here too.
  plans::may_run(&routine).await?;
  run_routine(routine, profile_ids, None, None).await
}

/// The app quits: every task ends as stopped, its engine is told to stop
/// it, the cloud hears how each routine run ended, and the browsers opened
/// for routines close. Waits at most `EXIT_PATIENCE`.
pub async fn shutdown() {
  stop_everything(StopReason::AppCloses).await;
  let _ = tokio::task::spawn_blocking(given_store::flush).await;
}

/// The account is about to leave: what runs on its credits stops first.
/// Waits at most `EXIT_PATIENCE`.
pub(crate) async fn stop_for_sign_out() {
  stop_everything(StopReason::AccountLeaves).await;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StopReason {
  AppCloses,
  AccountLeaves,
}

async fn stop_everything(reason: StopReason) {
  let (engines, stopped) = {
    let mut store = store();
    let now = now_ms();
    let mut engines = Vec::new();
    let mut stopped = Vec::new();
    for batch in store.batches.iter_mut().filter(|batch| !batch.elsewhere) {
      let ended = batch.end_all(now);
      if batch.is_kept() && !ended.is_empty() && reason == StopReason::AppCloses {
        given_store::cut_off(batch, &ended);
      }
      if !ended.is_empty() {
        publish(batch);
      }
      for index in ended {
        if let Some(task_id) = &batch.tasks[index].task_id {
          engines.push((batch.tasks[index].profile_id.clone(), task_id.clone()));
        }
        stopped.push((batch.id.clone(), index));
      }
    }
    let engines: Vec<(EngineLink, String)> = engines
      .into_iter()
      .filter_map(|(profile_id, task_id)| {
        let link = store.links.get(&profile_id).filter(|l| l.is_open())?;
        Some((link.clone(), task_id))
      })
      .collect();
    (engines, stopped)
  };
  let chats = chat::stop_running();
  if stopped.is_empty() && chats.is_empty() {
    return;
  }
  log::info!(
    "Agent tasks stopping reason={} tasks={} chats={}",
    match reason {
      StopReason::AppCloses => "exit",
      StopReason::AccountLeaves => "sign_out",
    },
    stopped.len(),
    chats.len()
  );
  let mut work: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>> = Vec::new();
  if reason == StopReason::AppCloses {
    // The system can end Donut before the engines answer.
    work.push(Box::pin(async {
      let _ = tokio::task::spawn_blocking(given_store::flush).await;
    }));
  }
  for (link, task_id) in engines.into_iter().chain(chats) {
    work.push(Box::pin(stop_engine_task(link, task_id)));
  }
  for (batch_id, index) in stopped {
    if let Some(after) = end_task(&batch_id, index) {
      work.push(Box::pin(after));
    }
  }
  if tokio::time::timeout(EXIT_PATIENCE, futures_util::future::join_all(work))
    .await
    .is_err()
  {
    log::warn!(
      "Agent tasks stop cut short elapsed_ms={}",
      EXIT_PATIENCE.as_millis()
    );
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// One test at a time works with the links that all of them share.
  static LINKS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

  #[tokio::test]
  async fn a_sign_out_leaves_no_link_and_no_token_behind() {
    let _turn = LINKS.lock().await;
    let (link, _rx) = EngineLink::channel();
    let before = token::account();
    keep_link("left-open", &link, before).unwrap();
    browser_tokens().insert("left-open".into(), u64::MAX);

    forget_account();
    assert!(
      open_link("left-open").is_none(),
      "the next task connects anew"
    );
    assert!(!browser_tokens().contains_key("left-open"));

    let late = keep_link("left-open", &link, before).unwrap_err();
    assert!(late.contains("CLOUD_NOT_SIGNED_IN"), "{late}");
    assert!(open_link("left-open").is_none());
    keep_link("left-open", &link, token::account()).unwrap();
    assert!(open_link("left-open").is_some());
    store().links.remove("left-open");
  }

  #[test]
  fn a_retry_reports_its_own_credits_on_its_own_run() {
    let mut task = Task::queued("p1".into());
    task.run_id = Some("r1".into());
    task.credits_used = 12;
    task.fail("AGENT_BUSY".into(), 1);
    task.requeue();
    assert!(task.run_id.is_none());
    task.run_id = Some("r2".into());
    task.credits_used = 30;
    task.status = TaskStatus::Done;
    task.result = Some("Found it".into());
    assert_eq!(
      final_report(&task),
      json!({ "status": "done", "creditsUsed": 30, "summary": "Found it" })
    );
    assert_eq!(TaskView::from(&task).credits_used, 42);
  }

  #[test]
  fn a_refusal_of_free_credits_names_its_reason() {
    let free = |state: &str| crate::credits::FreeCredits {
      state: state.into(),
      weekly: 100.0,
      left: 0.0,
      resets_at: Some("2099-01-05T00:00:00Z".into()),
    };
    let blocked: Value = serde_json::from_str(&free("blocked").refusal_error().unwrap()).unwrap();
    assert_eq!(blocked["code"], "FREE_CREDITS_BLOCKED");
    assert_eq!(blocked["params"]["resetsAt"], "2099-01-05T00:00:00Z");
    for state in ["active", "used_up", "available", "something_new"] {
      assert_eq!(free(state).refusal_error(), None, "{state}");
    }
  }

  #[test]
  fn a_question_of_a_routine_ends_unanswered_and_never_as_done() {
    let order = Order {
      prompt: "Post the news".into(),
      start_url: None,
      autonomy: Autonomy::Ask,
      max_credits: None,
      headless: true,
      brief: Brief::default(),
    };
    let profiles = (0..4).map(|n| format!("p{n}")).collect();
    let mut batch = Batch::new("b".into(), order, profiles, 3, 0);
    batch.tasks[0].status = TaskStatus::NeedsApproval;
    batch.tasks[0].task_id = Some("t0".into());
    batch.tasks[0].heard_at = Some(1_000);
    batch.tasks[1].status = TaskStatus::Running;
    batch.tasks[2].status = TaskStatus::Done;

    let untouched = give_up_waiting(&mut batch.clone(), 5_000, true, 5_000);
    assert!(
      untouched.is_empty(),
      "a person's own run waits without a limit"
    );

    batch.routine_id = Some("r".into());
    assert!(give_up_waiting(&mut batch, 999, false, 5_000).is_empty());
    let mut late = batch.clone();
    let ended = give_up_waiting(&mut late, 1_000, false, 5_000);
    assert_eq!(ended, [(0, Some("t0".to_string()))]);
    assert_eq!(late.tasks[0].status, TaskStatus::Stopped);
    assert_eq!(late.tasks[3].status, TaskStatus::Queued);

    // The next run of the routine: the queue goes with the question, and
    // what works or is done stays.
    let ended = give_up_waiting(&mut batch, 5_000, true, 5_000);
    assert_eq!(ended.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [0, 3]);
    let error = batch.tasks[0].error.as_deref().unwrap();
    assert!(error.contains("AGENT_NOT_ANSWERED"));
    assert!(batch.tasks[0].approval.is_none());
    assert_eq!(batch.tasks[1].status, TaskStatus::Running);
    assert_eq!(batch.tasks[2].status, TaskStatus::Done);
  }

  #[test]
  fn a_run_report_fits_what_the_cloud_takes() {
    let mut task = Task::queued("p1".into());
    task.fail("é".repeat(4_000), 1);
    task.result = Some("ü".repeat(12_000));
    let patch = final_report(&task);
    assert_eq!(patch["error"].as_str().unwrap().chars().count(), 2_000);
    assert_eq!(patch["summary"].as_str().unwrap().chars().count(), 10_000);
  }

  #[tokio::test]
  async fn a_new_token_reaches_every_open_link() {
    let _turn = LINKS.lock().await;
    let (first, mut first_rx) = EngineLink::channel();
    let (second, mut second_rx) = EngineLink::channel();
    store().links.insert("token-a".into(), first);
    store().links.insert("token-b".into(), second);
    hand_out(json!({ "token": "t2" }));
    for rx in [&mut first_rx, &mut second_rx] {
      let request = rx.recv().await.unwrap();
      assert_eq!(request.method, "Wayfern.agentConfigure");
      assert_eq!(request.params["token"], "t2");
    }
    store().links.retain(|id, _| !id.starts_with("token-"));
  }

  /// A run with one task that works in `profile`, and what its browser hears.
  fn working(profile: &str) -> tokio::sync::mpsc::Receiver<engine::Request> {
    let (link, heard) = EngineLink::channel();
    let order = Order {
      prompt: "Count the orders".into(),
      start_url: None,
      autonomy: Autonomy::Ask,
      max_credits: None,
      headless: true,
      brief: Brief::default(),
    };
    let mut batch = Batch::new(format!("{profile}-run"), order, vec![profile.into()], 1, 0);
    // The history of the person's own runs is a file.
    batch.routine_id = Some("a routine".into());
    batch.tasks[0].task_id = Some(format!("{profile}-task"));
    batch.tasks[0].status = TaskStatus::Running;
    let mut store = store();
    store.links.insert(profile.into(), link);
    store.batches.push(batch);
    heard
  }

  fn ends(profile: &str, status: &str, credits: u64, result: Value) {
    let end = json!({
      "taskId": format!("{profile}-task"),
      "status": status,
      "creditsUsed": credits,
      "result": result,
    });
    on_engine_event(profile, "Wayfern.agentFinished", &end);
  }

  fn task_in(profile: &str) -> Task {
    let mut store = store();
    store.batch_mut(&format!("{profile}-run")).unwrap().tasks[0].clone()
  }

  fn forget(profile: &str) {
    let mut store = store();
    store.links.remove(profile);
    store
      .batches
      .retain(|batch| batch.id != format!("{profile}-run"));
  }

  #[tokio::test]
  async fn a_run_that_breaks_off_is_asked_once_for_its_result() {
    let _turn = LINKS.lock().await;
    for (profile, status, result, shown) in [
      (
        "asked-a",
        "done",
        json!("# Result\nThree orders."),
        "Three orders.",
      ),
      ("asked-b", "done", json!("Still no line."), "Still no line."),
      ("asked-c", "failed", Value::Null, "Now the second page."),
    ] {
      let mut heard = working(profile);
      ends(profile, "done", 5, json!("Now the second page."));
      let request = heard.recv().await.unwrap();
      assert_eq!(request.method, "Wayfern.agentMessage");
      assert_eq!(request.params["taskId"], format!("{profile}-task"));
      assert_eq!(request.params["text"], prompt::RESULT_MISSING);
      assert!(task_in(profile).status.is_active(), "it goes on");
      request.reply.send(Ok(json!({}))).unwrap();
      ends(profile, status, 9, result);
      let task = task_in(profile);
      assert_eq!(task.status, TaskStatus::Done, "{profile}");
      assert_eq!(task.result.as_deref(), Some(shown));
      assert_eq!(task.total_credits(), 9, "the cost of both");
      assert!(heard.try_recv().is_err(), "one message only");
      forget(profile);
    }
  }

  #[tokio::test]
  async fn a_run_ends_with_its_first_answer_when_nobody_can_ask() {
    let _turn = LINKS.lock().await;
    let mut heard = working("asked-d");
    ends("asked-d", "done", 5, json!("Now the second page."));
    let refused = Err(EngineError::Coded("AGENT_TASK_UNKNOWN".into()));
    heard.recv().await.unwrap().reply.send(refused).unwrap();
    while task_in("asked-d").status.is_active() {
      tokio::task::yield_now().await;
    }
    assert_eq!(
      task_in("asked-d").result.as_deref(),
      Some("Now the second page.")
    );
    forget("asked-d");

    let mut heard = working("asked-e");
    ends("asked-e", "done", 5, json!("Now the second page."));
    heard
      .recv()
      .await
      .unwrap()
      .reply
      .send(Ok(json!({})))
      .unwrap();
    store().links.remove("asked-e");
    on_link_closed("asked-e");
    let task = task_in("asked-e");
    assert_eq!(task.status, TaskStatus::Done, "the browser closed after it");
    forget("asked-e");
  }

  #[tokio::test]
  async fn a_run_with_a_result_or_a_stop_is_never_asked() {
    let _turn = LINKS.lock().await;
    for (status, result) in [
      ("done", json!("# Result\nThree orders.")),
      ("stopped", json!("Now the second page.")),
      ("failed", Value::Null),
    ] {
      let mut heard = working("asked-f");
      ends("asked-f", status, 5, result);
      assert!(task_in("asked-f").status.is_final());
      assert!(heard.try_recv().is_err());
      forget("asked-f");
    }
  }

  #[test]
  fn a_browser_reply_is_passed_on_whole_or_not_at_all() {
    assert_eq!(browser_reply(&json!({ "reply": "abc" })), Some("abc"));
    assert_eq!(browser_reply(&json!({})), None);
    assert_eq!(browser_reply(&json!({ "reply": "" })), None);
    let long = "a".repeat(MAX_REPLY_CHARS + 1);
    assert_eq!(browser_reply(&json!({ "reply": long })), None);
  }

  #[test]
  fn a_browser_gets_a_new_token_at_most_every_30_seconds() {
    let mut asked = HashMap::new();
    let start = std::time::Instant::now();
    assert!(takes_token_ask(&mut asked, "p1", start));
    assert!(!takes_token_ask(
      &mut asked,
      "p1",
      start + Duration::from_secs(29)
    ));
    assert!(takes_token_ask(
      &mut asked,
      "p2",
      start + Duration::from_secs(29)
    ));
    assert!(takes_token_ask(
      &mut asked,
      "p1",
      start + Duration::from_secs(30)
    ));
  }

  #[test]
  fn only_a_browser_with_its_own_token_is_renewed_alone() {
    let _turn = LINKS.blocking_lock();
    let (link, _rx) = EngineLink::channel();
    for id in ["own-old", "own-new", "shared"] {
      store().links.insert(id.into(), link.clone());
    }
    let now = crate::proxy_manager::now_secs();
    browser_tokens().insert("own-old".into(), now + 10);
    browser_tokens().insert("own-new".into(), now + 900);
    let stale: Vec<String> = stale_browser_links().into_iter().map(|l| l.0).collect();
    assert_eq!(stale, ["own-old"]);
    for id in ["own-old", "own-new", "shared"] {
      store().links.remove(id);
    }
    stale_browser_links();
    assert!(!browser_tokens().contains_key("own-new"));
  }

  #[test]
  fn a_start_carries_only_what_was_asked() {
    let order = Order {
      prompt: "Find the cheapest flight".into(),
      start_url: Some("https://example.com".into()),
      autonomy: Autonomy::Auto,
      max_credits: Some(300),
      headless: true,
      brief: Brief::default(),
    };
    let start = briefing::Start {
      prompt: "Task:\nFind the cheapest flight".into(),
      logins: Vec::new(),
    };
    assert_eq!(
      start_params("t1", &order, &start),
      json!({
        "taskId": "t1",
        "prompt": "Task:\nFind the cheapest flight",
        "autonomy": "auto",
        "startUrl": "https://example.com",
        "maxCredits": 300,
      })
    );
    let bare = Order {
      start_url: None,
      max_credits: None,
      autonomy: Autonomy::Ask,
      ..order
    };
    let params = start_params("t2", &bare, &start);
    assert!(params.get("startUrl").is_none() && params.get("maxCredits").is_none());
    assert!(params.get("logins").is_none(), "no logins, no field");
    assert_eq!(params["autonomy"], "ask");
    let signed = briefing::Start {
      prompt: "p".into(),
      logins: vec![logins::Login {
        origin: "https://example.com".into(),
        username: Some("alice".into()),
        password: Some("pw".into()),
        totp: None,
      }],
    };
    let params = start_params("t3", &bare, &signed);
    assert_eq!(params["logins"][0]["username"], "alice");
    assert!(
      !params["prompt"].as_str().unwrap().contains("pw"),
      "a secret never goes in the prompt"
    );
  }

  #[test]
  fn an_answer_gives_its_facts_and_its_data_and_shows_the_rest() {
    let columns = vec![output::Column {
      name: "Orders".into(),
      kind: output::ColumnKind::Number,
      count: false,
    }];
    let finished = EngineEvent::Finished {
      partial: None,
      status: TaskStatus::Done,
      result: Some(
        "I have every value now.\n\n# Result\nThree orders.\n```json\n{\"Orders\": 3}\n```\n```memory\nUses the EU store\n```".into(),
      ),
      error: None,
      credits_used: 5,
      data: None,
    };
    let (event, facts) = take_facts(finished);
    assert_eq!(facts, vec!["Uses the EU store".to_string()]);
    let EngineEvent::Finished { result, data, .. } = take_answer(event.clone(), &columns) else {
      panic!("finished");
    };
    assert_eq!(result.as_deref(), Some("Three orders."));
    assert_eq!(data.unwrap().value, json!({ "Orders": 3 }));
    let EngineEvent::Finished { data, .. } = take_answer(event, &[]) else {
      panic!("finished");
    };
    assert!(data.is_none(), "no columns, no data");
  }

  #[test]
  fn an_answer_that_is_not_complete_keeps_its_object_too() {
    let columns = vec![output::Column {
      name: "Orders".into(),
      kind: output::ColumnKind::Number,
      count: false,
    }];
    let ended = EngineEvent::Finished {
      partial: Some(model::Partial::default()),
      status: TaskStatus::Failed,
      result: Some("Notes\n```json\n{\"Orders\": 3}\n```\n\n# Result\nThree orders.".into()),
      error: None,
      credits_used: 5,
      data: None,
    };
    let (event, _) = take_facts(ended);
    let read = |columns: &[output::Column]| match take_answer(event.clone(), columns) {
      EngineEvent::Finished {
        result,
        data,
        partial,
        ..
      } => (result, data.map(|data| data.value), partial.is_some()),
      _ => panic!("finished"),
    };
    let shown = Some("Three orders.".to_string());
    assert_eq!(
      read(&columns),
      (shown.clone(), Some(json!({ "Orders": 3 })), true)
    );
    // A chat asks for no columns and still shows only the result.
    assert_eq!(read(&[]), (shown, None, true));

    let table = "| Shop | Orders |\n| --- | --- |\n| A | 3 |";
    let early = EngineEvent::Finished {
      partial: Some(model::Partial::default()),
      status: TaskStatus::Failed,
      result: Some(format!("{table}\n\n# Result\nThree orders.")),
      error: None,
      credits_used: 5,
      data: None,
    };
    let EngineEvent::Finished { result, .. } = take_answer(early, &[]) else {
      panic!("finished");
    };
    assert_eq!(result, Some(format!("Three orders.\n\n{table}")));
  }

  #[test]
  fn a_steer_needs_words_and_a_bound() {
    assert!(checked_steer(None)
      .unwrap_err()
      .contains("AGENT_NOTE_EMPTY"));
    assert!(checked_steer(Some("   ".into()))
      .unwrap_err()
      .contains("AGENT_NOTE_EMPTY"));
    assert!(checked_steer(Some("x".repeat(MAX_STEER_CHARS + 1)))
      .unwrap_err()
      .contains("AGENT_TEXT_TOO_LONG"));
    assert_eq!(
      checked_steer(Some(" Use the second card ".into())).unwrap(),
      "Use the second card"
    );
  }

  #[test]
  fn a_batch_needs_profiles() {
    assert!(checked_profiles(vec![" ".into()])
      .unwrap_err()
      .contains("AGENT_NO_PROFILES"));
    assert!(
      checked_profiles((0..=batch::MAX_PROFILES).map(|i| i.to_string()).collect())
        .unwrap_err()
        .contains("AGENT_TOO_MANY_PROFILES")
    );
    assert_eq!(
      checked_profiles(vec![" a ".into()]).unwrap(),
      vec!["a".to_string()]
    );
  }

  #[test]
  fn the_window_sees_the_last_step_and_the_totals() {
    let mut batch = Batch::new(
      "b".into(),
      Order {
        prompt: "p".into(),
        start_url: None,
        autonomy: Autonomy::Ask,
        max_credits: None,
        headless: false,
        brief: Brief::default(),
      },
      vec!["p1".into(), "p2".into()],
      2,
      0,
    );
    batch.tasks[0].task_id = Some("t1".into());
    batch.tasks[0].status = TaskStatus::Running;
    for index in 0..3 {
      batch.tasks[0].apply(
        EngineEvent::Step(Step {
          point: None,
          index: Some(index),
          kind: "act".into(),
          text: format!("step {index}"),
          url: None,
          tool: None,
          at: 0,
        }),
        0,
      );
    }
    let view = BatchView::from(&batch);
    assert_eq!(view.tasks[0].step_count, 3);
    assert_eq!(view.tasks[0].last_step.as_ref().unwrap().text, "step 2");
    assert_eq!(view.tally.active, 1);
    assert_eq!(view.tally.queued, 1);
    let wire = serde_json::to_value(&view).unwrap();
    assert_eq!(wire["tasks"][0]["status"], "running");
    assert!(
      wire["tasks"][0].get("steps").is_none(),
      "steps travel on their own"
    );
  }

  #[test]
  fn an_error_code_is_read_back_for_the_log() {
    assert_eq!(error_code(r#"{"code":"AGENT_BUSY"}"#), "AGENT_BUSY");
    assert_eq!(error_code("plain words"), "UNKNOWN");
  }
}
