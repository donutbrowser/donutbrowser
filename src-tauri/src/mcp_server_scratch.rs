//! Temporary cloud browsers for an agent: a profile made for the MCP session,
//! run in a cloud session, and deleted for good when the session is stopped,
//! when its time is up, or when the MCP session ends. They use remote hours
//! like any cloud session.

use super::{McpError, McpServer};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long the first upload of a new profile may take.
const SYNC_WAIT: Duration = Duration::from_secs(180);
/// How long a cloud browser may take to come up.
const LIVE_WAIT: Duration = Duration::from_secs(600);
const POLL: Duration = Duration::from_secs(3);
/// How often a live one is checked for its end.
const WATCH_POLL: Duration = Duration::from_secs(30);
const PROFILES_FILE: &str = "scratch_profiles.json";

#[derive(Clone, Debug, PartialEq)]
enum Stage {
  Creating,
  Syncing,
  Starting,
  Live,
  Failed(String),
  Closed,
}

impl Stage {
  fn name(&self) -> &'static str {
    match self {
      Self::Creating => "creating",
      Self::Syncing => "syncing",
      Self::Starting => "starting",
      Self::Live => "live",
      Self::Failed(_) => "failed",
      Self::Closed => "closed",
    }
  }

  fn settled(&self) -> bool {
    matches!(self, Self::Live | Self::Failed(_) | Self::Closed)
  }
}

struct Scratch {
  /// The session it was opened in. It closes with that session.
  session: String,
  /// Who may use it by its id.
  holder: String,
  stage: Stage,
  profile_id: Option<String>,
  remote_session: Option<String>,
  opened: Instant,
}

static SCRATCH: Mutex<Option<HashMap<String, Scratch>>> = Mutex::new(None);
static FILE_LOCK: Mutex<()> = Mutex::new(());

fn with_scratch<T>(f: impl FnOnce(&mut HashMap<String, Scratch>) -> T) -> T {
  let mut guard = SCRATCH
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  f(guard.get_or_insert_with(HashMap::new))
}

fn set_stage(id: &str, stage: Stage) {
  with_scratch(|all| {
    if let Some(scratch) = all.get_mut(id) {
      scratch.stage = stage;
    }
  });
}

fn failed(code: &str) -> McpError {
  McpError {
    code: -32000,
    message: crate::backend_error(code),
    data: Some(json!({ "code": code })),
  }
}

/// The profiles made for scratch browsers, on disk, so a crash does not
/// leave them behind.
fn profiles_file() -> std::path::PathBuf {
  crate::app_dirs::data_dir().join(PROFILES_FILE)
}

fn remember_profile(profile_id: &str, keep: bool) {
  let _guard = FILE_LOCK
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let mut ids: Vec<String> = std::fs::read(profiles_file())
    .ok()
    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    .unwrap_or_default();
  ids.retain(|id| id != profile_id);
  if keep {
    ids.push(profile_id.to_string());
  }
  let path = profiles_file();
  let tmp = path.with_extension("json.tmp");
  let saved = std::fs::write(&tmp, serde_json::to_vec(&ids).unwrap_or_default())
    .and_then(|()| std::fs::rename(&tmp, &path));
  if let Err(e) = saved {
    log::warn!("Scratch profile list not saved err=\"{e}\"");
  }
}

fn snapshot(id: &str) -> Option<Value> {
  with_scratch(|all| {
    let scratch = all.get(id)?;
    let mut answer = json!({
      "scratch_id": id,
      "state": scratch.stage.name(),
      "profile_id": scratch.profile_id,
      "session_id": scratch.remote_session,
      "age_seconds": scratch.opened.elapsed().as_secs(),
    });
    if let Stage::Failed(code) = &scratch.stage {
      answer["error"] = json!(code);
    }
    Some(answer)
  })
}

/// The live browser `holder` names, or without an id the newest one of
/// `session`: agents that share a credential never get each other's page.
fn live_profile_of(session: &str, holder: &str, id: Option<&str>) -> Option<(String, String)> {
  with_scratch(|all| {
    all
      .iter()
      .filter(|(scratch_id, scratch)| match id {
        Some(wanted) => scratch.holder == holder && wanted == scratch_id.as_str(),
        None => scratch.session == session,
      })
      .filter(|(_, scratch)| !matches!(scratch.stage, Stage::Failed(_) | Stage::Closed))
      .max_by_key(|(_, scratch)| scratch.opened)
      .map(|(scratch_id, scratch)| {
        (
          scratch_id.clone(),
          scratch.profile_id.clone().unwrap_or_default(),
        )
      })
  })
}

/// The `create_profile` arguments of a scratch browser's profile.
fn create_request(id: &str, os: Option<&str>, proxy_id: Option<&str>) -> Value {
  let mut create = json!({
    "name": format!("Agent browser {}", &id[8..14]),
    "browser": "wayfern",
  });
  if let Some(os) = os {
    create["os"] = json!(os);
  }
  if let Some(proxy_id) = proxy_id {
    create["proxy_id"] = json!(proxy_id);
  }
  create
}

/// The refusal for a scratch browser that failed or was closed: what went
/// wrong, never a hint to wait for it.
fn ended(state: &Value) -> McpError {
  let id = state["scratch_id"].as_str().unwrap_or_default();
  let message = match state["error"].as_str() {
    Some(error) => format!(
      "The temporary cloud browser {id} failed: {error}. Call fetch_page without scratch_id, or open_scratch_browser, to start a new one."
    ),
    None => format!(
      "The temporary cloud browser {id} is closed. Call fetch_page without scratch_id, or open_scratch_browser, to start a new one."
    ),
  };
  McpError {
    code: -32000,
    message,
    data: Some(json!({ "code": "SCRATCH_FAILED", "scratch_id": id, "error": state["error"] })),
  }
}

/// A scratch browser of `holder` that failed or was closed, as `snapshot`
/// answers it.
fn ended_of(holder: &str, id: &str) -> Option<Value> {
  let owned = with_scratch(|all| {
    all.get(id).is_some_and(|scratch| {
      scratch.holder == holder && matches!(scratch.stage, Stage::Failed(_) | Stage::Closed)
    })
  });
  owned.then(|| snapshot(id)).flatten()
}

impl McpServer {
  /// Opens a scratch browser for `holder` and waits up to `budget` for it.
  pub(super) async fn open_scratch(
    &'static self,
    session: &str,
    holder: &str,
    os: Option<&str>,
    proxy_id: Option<&str>,
    budget: Duration,
  ) -> Result<Value, McpError> {
    let id = format!(
      "scratch_{}",
      &uuid::Uuid::new_v4().simple().to_string()[..12]
    );
    with_scratch(|all| {
      all.insert(
        id.clone(),
        Scratch {
          session: session.to_string(),
          holder: holder.to_string(),
          stage: Stage::Creating,
          profile_id: None,
          remote_session: None,
          opened: Instant::now(),
        },
      )
    });
    let create = create_request(&id, os, proxy_id);
    let task_id = id.clone();
    tokio::spawn(async move {
      if let Err(code) = self.bring_up_scratch(&task_id, &create).await {
        log::warn!("Scratch browser failed scratch={task_id} code={code}");
        set_stage(&task_id, Stage::Failed(code));
        self.close_scratch(&task_id).await;
      }
    });
    self.await_scratch(&id, budget).await
  }

  async fn bring_up_scratch(&'static self, id: &str, create: &Value) -> Result<(), String> {
    let created = self
      .handle_create_profile(create)
      .await
      .map_err(|e| e.message)?;
    let profile_id = created
      .pointer("/structuredContent/id")
      .and_then(Value::as_str)
      .ok_or("SCRATCH_CREATE_FAILED")?
      .to_string();
    remember_profile(&profile_id, true);
    with_scratch(|all| {
      if let Some(scratch) = all.get_mut(id) {
        scratch.profile_id = Some(profile_id.clone());
        scratch.stage = Stage::Syncing;
      }
    });
    let app = self.app().await.map_err(|e| e.message)?;
    crate::sync::set_profile_sync_mode(app.clone(), profile_id.clone(), "Regular".to_string())
      .await?;
    let deadline = Instant::now() + SYNC_WAIT;
    let profile = loop {
      let profile = self
        .get_wayfern_profile(&profile_id)
        .map_err(|e| e.message)?;
      let in_progress = match crate::sync::get_global_scheduler() {
        Some(scheduler) => scheduler.is_profile_sync_in_progress(&profile_id).await,
        None => false,
      };
      if profile.last_sync.is_some() && !in_progress {
        break profile;
      }
      if Instant::now() >= deadline {
        return Err(
          crate::sync::scheduler::last_failure("profile", &profile_id)
            .and_then(|failure| serde_json::from_str::<Value>(&failure).ok())
            .and_then(|failure| failure["code"].as_str().map(str::to_string))
            .unwrap_or_else(|| "SCRATCH_SYNC_TIMEOUT".to_string()),
        );
      }
      tokio::time::sleep(POLL).await;
    };
    set_stage(id, Stage::Starting);
    let started = crate::remote_session::start_remote_session(app, &profile, None)
      .await
      .map_err(|e| e.to_error_json())?;
    with_scratch(|all| {
      if let Some(scratch) = all.get_mut(id) {
        scratch.remote_session = Some(started.session_id.clone());
      }
    });
    let deadline = Instant::now() + LIVE_WAIT;
    loop {
      let state = crate::remote_session::get_remote_session(&started.session_id)
        .await
        .map_err(|e| e.to_error_json())?;
      if state.state == "live" && state.cdp_ready {
        break;
      }
      if matches!(state.state.as_str(), "closed" | "error") || Instant::now() >= deadline {
        return Err("SCRATCH_START_FAILED".to_string());
      }
      tokio::time::sleep(POLL).await;
    }
    set_stage(id, Stage::Live);
    log::info!("Scratch browser live scratch={id} profile={profile_id}");
    self.watch_scratch(id, &started.session_id).await;
    Ok(())
  }

  /// Until the cloud session ends or the time is up, then cleans up.
  async fn watch_scratch(&'static self, id: &str, session_id: &str) {
    let ttl = crate::mcp_policy::current()
      .scratch
      .map(|policy| Duration::from_secs(policy.ttl_seconds));
    loop {
      tokio::time::sleep(WATCH_POLL).await;
      let opened = with_scratch(|all| all.get(id).map(|scratch| scratch.opened));
      let Some(opened) = opened else {
        return;
      };
      let ended = match crate::remote_session::get_remote_session(session_id).await {
        Ok(state) => matches!(state.state.as_str(), "closed" | "error"),
        Err(_) => false,
      };
      if ended || ttl.is_some_and(|ttl| opened.elapsed() >= ttl) {
        self.close_scratch(id).await;
        return;
      }
    }
  }

  /// The state of `id` once it settles, or as it is at the end of `budget`.
  async fn await_scratch(&self, id: &str, budget: Duration) -> Result<Value, McpError> {
    let deadline = Instant::now() + budget;
    loop {
      let settled = with_scratch(|all| all.get(id).map(|scratch| scratch.stage.settled()));
      match settled {
        None => return Err(failed("SCRATCH_NOT_FOUND")),
        Some(true) => break,
        Some(false) if Instant::now() + POLL >= deadline => break,
        Some(false) => tokio::time::sleep(POLL).await,
      }
    }
    snapshot(id).ok_or_else(|| failed("SCRATCH_NOT_FOUND"))
  }

  /// Stops the cloud session and deletes the profile for good.
  async fn close_scratch(&self, id: &str) {
    let (profile_id, session_id) = with_scratch(|all| {
      all
        .get_mut(id)
        .map(|scratch| {
          if !matches!(scratch.stage, Stage::Failed(_)) {
            scratch.stage = Stage::Closed;
          }
          (scratch.profile_id.clone(), scratch.remote_session.take())
        })
        .unwrap_or_default()
    });
    if let Some(session_id) = session_id {
      if let Err(e) = crate::remote_session::end_remote_session(&session_id).await {
        log::warn!(
          "Scratch session not stopped scratch={id} err=\"{}\"",
          e.to_error_json()
        );
      }
    }
    if let Some(profile_id) = profile_id {
      self.delete_scratch_profile(&profile_id).await;
    }
    log::info!("Scratch browser closed scratch={id}");
  }

  async fn delete_scratch_profile(&self, profile_id: &str) {
    let Ok(app) = self.app().await else {
      return;
    };
    match crate::profile::ProfileManager::instance().delete_profile_permanently(&app, profile_id) {
      Ok(()) => remember_profile(profile_id, false),
      Err(e) => log::warn!("Scratch profile not deleted profile={profile_id} err=\"{e}\""),
    }
  }

  /// Closes every scratch browser of an ended MCP session.
  pub(super) fn scratch_session_ended(&'static self, session: &str) {
    let ids: Vec<String> = with_scratch(|all| {
      all
        .iter()
        .filter(|(_, scratch)| scratch.session == session)
        .map(|(id, _)| id.clone())
        .collect()
    });
    if ids.is_empty() {
      return;
    }
    tokio::spawn(async move {
      for id in ids {
        self.close_scratch(&id).await;
        with_scratch(|all| all.remove(&id));
      }
    });
  }

  /// Deletes scratch profiles an earlier run left.
  pub(crate) async fn sweep_scratch_profiles(&self) {
    let ids: Vec<String> = std::fs::read(profiles_file())
      .ok()
      .and_then(|bytes| serde_json::from_slice(&bytes).ok())
      .unwrap_or_default();
    for profile_id in ids {
      self.delete_scratch_profile(&profile_id).await;
    }
  }

  pub(super) async fn handle_scratch_tool(
    &'static self,
    session: &str,
    holder: &str,
    name: &str,
    arguments: &Value,
  ) -> Result<Value, McpError> {
    let budget = crate::mcp_policy::call_budget().unwrap_or(Duration::ZERO);
    match name {
      "open_scratch_browser" => {
        let answer = self
          .open_scratch(
            session,
            holder,
            arguments.get("os").and_then(Value::as_str),
            arguments.get("proxy_id").and_then(Value::as_str),
            budget,
          )
          .await?;
        Self::json_content(&answer)
      }
      "get_scratch_browser" => {
        let id = Self::require_str(arguments, "scratch_id")?;
        let wait = arguments.get("wait").and_then(Value::as_bool) == Some(true);
        let answer = self
          .await_scratch(id, if wait { budget } else { Duration::ZERO })
          .await?;
        Self::json_content(&answer)
      }
      "close_scratch_browser" => {
        let id = Self::require_str(arguments, "scratch_id")?;
        let owned = with_scratch(|all| all.get(id).is_some_and(|scratch| scratch.holder == holder));
        if !owned {
          return Err(failed("SCRATCH_NOT_FOUND"));
        }
        self.close_scratch(id).await;
        with_scratch(|all| all.remove(id));
        Self::json_content(&json!({ "closed": id }))
      }
      "fetch_page" => {
        self
          .handle_fetch_page(session, holder, arguments, budget)
          .await
      }
      _ => Err(failed("SCRATCH_NOT_FOUND")),
    }
  }

  async fn handle_fetch_page(
    &'static self,
    session: &str,
    holder: &str,
    arguments: &Value,
    budget: Duration,
  ) -> Result<Value, McpError> {
    let url = Self::require_navigable_url(arguments, "url")?.to_string();
    let format = arguments
      .get("format")
      .and_then(Value::as_str)
      .unwrap_or("text");
    if !matches!(format, "text" | "html" | "json") {
      return Err(failed("FETCH_PAGE_BAD_FORMAT"));
    }
    let started = Instant::now();
    let wanted = arguments.get("scratch_id").and_then(Value::as_str);
    let (scratch_id, profile_id) = match live_profile_of(session, holder, wanted) {
      Some(found) => found,
      None if wanted.is_some() => {
        return Err(
          wanted
            .and_then(|id| ended_of(holder, id))
            .map_or_else(|| failed("SCRATCH_NOT_FOUND"), |state| ended(&state)),
        )
      }
      None => {
        let opened = self
          .open_scratch(
            session,
            holder,
            arguments.get("os").and_then(Value::as_str),
            arguments.get("proxy_id").and_then(Value::as_str),
            budget,
          )
          .await?;
        let id = opened["scratch_id"]
          .as_str()
          .unwrap_or_default()
          .to_string();
        (
          id,
          opened["profile_id"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        )
      }
    };
    let remaining = budget.saturating_sub(started.elapsed());
    let state = self.await_scratch(&scratch_id, remaining).await?;
    if matches!(state["state"].as_str(), Some("failed" | "closed")) {
      return Err(ended(&state));
    }
    if state["state"] != "live" {
      return Self::json_content(&json!({
        "status": state["state"],
        "scratch_id": scratch_id,
        "error": state.get("error"),
        "hint": "The cloud browser is still starting: call fetch_page again with this scratch_id",
      }));
    }
    let profile = self.get_wayfern_profile(&profile_id)?;
    let target = crate::cdp_target::remote_target(&profile)
      .await
      .ok()
      .flatten()
      .ok_or_else(|| failed("SCRATCH_NOT_LIVE"))?;
    let request = super::fetch_page::Request {
      url,
      method: arguments
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_uppercase),
      headers: arguments
        .get("headers")
        .and_then(Value::as_object)
        .map(|headers| {
          headers
            .iter()
            .filter_map(|(name, value)| {
              value
                .as_str()
                .map(|value| (name.clone(), value.to_string()))
            })
            .collect()
        })
        .unwrap_or_default(),
      body: arguments
        .get("body")
        .and_then(Value::as_str)
        .map(str::to_string),
      format: format.to_string(),
    };
    let max_chars = arguments
      .get("max_chars")
      .and_then(Value::as_u64)
      .unwrap_or(20_000)
      .clamp(100, 500_000) as usize;
    let mut page = super::fetch_page::run(&target, &request)
      .await
      .map_err(|e| failed(&e))?;
    if let Some(Value::String(text)) = page.get_mut("content") {
      let total = text.chars().count();
      if total > max_chars {
        *text = text.chars().take(max_chars).collect();
        page["truncated"] = json!({ "shown": max_chars, "total": total });
      }
    }
    page["scratch_id"] = json!(scratch_id);
    Self::json_content(&page)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn forget(owner: &str) {
    with_scratch(|all| all.retain(|_, scratch| scratch.holder != owner));
  }

  #[tokio::test]
  async fn a_scratch_browser_asks_for_a_profile_create_profile_accepts() {
    let owner = "scratch-test-create";
    let opened = McpServer::instance()
      .open_scratch(owner, owner, None, None, Duration::from_secs(20))
      .await
      .unwrap();
    forget(owner);
    // A unit test has no app and no browser, so it cannot come up; but its
    // profile request gets past create_profile's own argument checks.
    assert_eq!(opened["state"], "failed");
    let error = opened["error"].as_str().unwrap_or_default();
    assert!(!error.starts_with("Missing "), "{error}");
  }

  #[tokio::test]
  async fn fetch_page_answers_why_its_scratch_browser_failed() {
    let owner = "scratch-test-fetch";
    let id = "scratch_failedfetch1";
    with_scratch(|all| {
      all.insert(
        id.to_string(),
        Scratch {
          session: "scratch-test-first-call".to_string(),
          holder: owner.to_string(),
          stage: Stage::Failed("SCRATCH_SYNC_TIMEOUT".to_string()),
          profile_id: None,
          remote_session: None,
          opened: Instant::now(),
        },
      )
    });
    let args = json!({ "url": "https://example.com/", "scratch_id": id });
    let server = McpServer::instance();
    let refused = server
      .handle_scratch_tool("scratch-test-next-call", owner, "fetch_page", &args)
      .await
      .unwrap_err();
    let other = server
      .handle_scratch_tool(
        "scratch-test-first-call",
        "scratch-test-other",
        "fetch_page",
        &args,
      )
      .await
      .unwrap_err();
    forget(owner);
    assert_eq!(refused.data.unwrap()["code"], "SCRATCH_FAILED");
    assert!(
      refused.message.contains("SCRATCH_SYNC_TIMEOUT"),
      "{}",
      refused.message
    );
    assert_eq!(
      other.data.unwrap()["code"],
      "SCRATCH_NOT_FOUND",
      "another credential's scratch browser stays unknown"
    );
  }
}
