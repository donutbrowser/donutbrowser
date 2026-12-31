//! Access for a computer that nobody sits at. Whoever has a shell on it, over
//! SSH for example, enters codes and answers questions through the local REST
//! API, as the window would.

use super::callers::{self, CallerView};
use super::codes::Who;
use super::{pairing, plans};
use crate::agent_tasks::{chat_sync, web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One that may use this computer, or that waits for its code.
#[derive(Debug, Serialize, ToSchema)]
pub struct AccessEntry {
  /// Give it to `DELETE /v1/access/{id}`.
  id: String,
  who: Who,
  name: String,
  /// Unix seconds: when it was let in, or since when it waits.
  since: u64,
  /// Unix seconds. Missing while it waits.
  used_at: Option<u64>,
}

/// What another device made and would run on this computer.
#[derive(Debug, Serialize, ToSchema)]
pub struct WaitingPlan {
  /// Stands for exactly this content. Give it to `POST /v1/access/plans/{id}`.
  id: String,
  /// `routine`, `recipe`, `schedule` or `playbook`.
  kind: String,
  /// All that decides what it does.
  #[schema(value_type = Object)]
  content: serde_json::Value,
}

/// How the synced tasks of the account stand on this computer.
#[derive(Debug, Serialize, ToSchema)]
pub struct SyncedTasks {
  /// `open`; `locked` when only another computer has them; `replaced` when
  /// another device erased them and this one still has its own; or `unsigned`
  /// when this one has them and cannot check yet what another computer made. In
  /// each but `open`, enter `code` on the other computer.
  state: &'static str,
  code: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Access {
  allowed: Vec<AccessEntry>,
  waiting: Vec<AccessEntry>,
  plans: Vec<WaitingPlan>,
  tasks: SyncedTasks,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EnterCode {
  /// The six digits that the account page or the other computer shows.
  pub code: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AnswerPlan {
  /// False: it is not asked again as long as it stays as it is.
  pub run_here: bool,
}

fn agent(caller: CallerView) -> AccessEntry {
  AccessEntry {
    id: caller.id,
    who: Who::Agent,
    name: caller.name,
    since: caller.at / 1_000,
    used_at: caller.used_at.map(|at| at / 1_000),
  }
}

fn browser(browser: web::BrowserView) -> AccessEntry {
  AccessEntry {
    id: browser.id,
    who: Who::Browser,
    name: browser.label.unwrap_or_else(|| "Browser".to_string()),
    since: browser.allowed_at / 1_000,
    used_at: Some(browser.used_at / 1_000),
  }
}

fn computer(computer: web::Computer) -> AccessEntry {
  AccessEntry {
    id: computer.id,
    who: Who::Computer,
    name: computer.name.unwrap_or_else(|| "Computer".to_string()),
    since: computer.seen_at / 1_000,
    used_at: Some(computer.seen_at / 1_000),
  }
}

pub async fn overview() -> Result<Access, String> {
  let agents = callers::get_mcp_access().await?;
  if chat_sync::waits_for_code() {
    // The code is there a moment after somebody looks for it.
    pairing::guest::look();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
  }
  let tasks = chat_sync::shown();
  Ok(Access {
    allowed: web::view()
      .browsers
      .into_iter()
      .map(browser)
      .chain(web::computers().into_iter().map(computer))
      .chain(agents.allowed.into_iter().map(agent))
      .collect(),
    waiting: agents.waiting.into_iter().map(agent).collect(),
    plans: plans::list_foreign_plans()
      .await?
      .into_iter()
      .map(|plan| WaitingPlan {
        id: plan.mark,
        kind: plan.kind.name().to_string(),
        content: plan.content,
      })
      .collect(),
    tasks: SyncedTasks {
      state: match (tasks.replaced, tasks.locked, tasks.unsigned) {
        (true, _, _) => "replaced",
        (_, true, _) => "locked",
        (_, _, true) => "unsigned",
        _ => "open",
      },
      code: tasks.code,
    },
  })
}

/// Takes the permission back. False when nobody here has this id. A computer has
/// the keys of the account, so this one makes new ones, and all the others have
/// to be let in again.
pub async fn remove(id: &str) -> Result<bool, String> {
  if web::view().browsers.iter().any(|browser| browser.id == id) {
    web::forget_web_browser(id.to_string()).await?;
    return Ok(true);
  }
  if web::computers().iter().any(|computer| computer.id == id) {
    start_again().await?;
    return Ok(true);
  }
  let had = callers::get_mcp_access()
    .await?
    .allowed
    .iter()
    .any(|agent| agent.id == id);
  if had {
    callers::forget_mcp_access(id.to_string()).await?;
  }
  Ok(had)
}

/// False when nothing with this id waits.
pub async fn answer(id: &str, run_here: bool) -> Result<bool, String> {
  let waits = plans::list_foreign_plans().await?;
  if !waits.iter().any(|plan| plan.mark == id) {
    return Ok(false);
  }
  plans::answer_foreign_plan(id.to_string(), run_here).await?;
  Ok(true)
}

pub async fn start_again() -> Result<(), String> {
  chat_sync::erase_synced_agent_chats().await
}
