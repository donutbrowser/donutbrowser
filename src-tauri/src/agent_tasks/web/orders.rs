//! The orders of allowed browsers: checked, taken at the server, done once,
//! and answered with a receipt. What an order asks for goes through the same
//! doors as a click in the window, with the team's rules, the person's pause
//! and their take-overs.

use super::{cloud, state};
use crate::agent_tasks::batch::{Autonomy, Order};
use crate::agent_tasks::briefing::Brief;
use crate::agent_tasks::options::{Effort, RunOptions};
use crate::agent_tasks::output::{self, Column};
use crate::agent_tasks::{chat, chat_sync, given, host, now_ms, store, BatchSpec};
use serde::Deserialize;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// The longest an order may count, with room for clocks that differ.
const LONGEST_MS: u64 = 25 * 60 * 60 * 1_000;
const CLOCKS_DIFFER_MS: u64 = 10 * 60 * 1_000;
/// Tasks that browsers may start in an hour, and that run or wait at one time.
const STARTS_AN_HOUR: usize = 60;
const OPEN_AT_ONCE: usize = 20;
const ASK_AGAIN: [Duration; 3] = [
  Duration::from_millis(500),
  Duration::from_secs(2),
  Duration::from_secs(5),
];

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Written {
  /// When the person wrote it, and until when it counts.
  pub at: u64,
  pub until: u64,
  #[serde(flatten)]
  pub act: Act,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(
  tag = "kind",
  rename_all = "camelCase",
  rename_all_fields = "camelCase"
)]
pub enum Act {
  /// A new task. The order's id is the id of its chat or run.
  Start {
    profile_ids: Vec<String>,
    text: String,
    #[serde(default)]
    columns: Vec<Column>,
    #[serde(default)]
    effort: Option<Effort>,
    #[serde(default)]
    start_url: Option<String>,
  },
  /// The next message of a chat, or a word to the task that runs in it.
  Message { id: String, text: String },
  /// `pause`, `resume` or `stop` a chat, a run, or one profile of a run.
  Control {
    id: String,
    #[serde(default)]
    profile_id: Option<String>,
    action: String,
  },
  /// The answer to a question of the agent, or a yes or no to a step.
  Answer {
    id: String,
    #[serde(default)]
    profile_id: Option<String>,
    approval_id: String,
    approve: bool,
    #[serde(default)]
    text: Option<String>,
  },
  /// A yes or no to a change that a chat wants to make in Donut.
  Change {
    id: String,
    call_id: String,
    approve: bool,
  },
  /// The failed profiles of a run again.
  Retry { id: String },
}

/// This process. A copy of the data folder has another claim, so an order that
/// both hear of runs in one of them.
static CLAIM: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());
/// One order at a time, in the order they came.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static STARTS: Mutex<VecDeque<u64>> = Mutex::new(VecDeque::new());

fn refused(code: &str) -> String {
  crate::backend_error(code)
}

/// The words of an order that is real, meant for this computer and not too
/// old. `Err` is the code that the browser sees.
fn checked(order: &cloud::Waiting, now: u64) -> Result<Written, &'static str> {
  let shared = state::shared_with(&order.browser_id).ok_or("WEB_NOT_ALLOWED")?;
  let words = shared
    .open(&order.id, &order.data)
    .ok_or("WEB_NOT_ALLOWED")?;
  let written: Written = serde_json::from_slice(&words).map_err(|_| "WEB_ORDER_UNKNOWN")?;
  let too_old = now > written.until;
  let odd = written.at > now + CLOCKS_DIFFER_MS || written.until > written.at + LONGEST_MS;
  if too_old || odd {
    return Err("WEB_ORDER_EXPIRED");
  }
  Ok(written)
}

/// An order came over the bridge, or waited while this computer was away.
pub async fn arrived(order: cloud::Waiting) {
  let _turn = TURN.lock().await;
  let Some(computer_id) = state::computer_id() else {
    return;
  };
  let written = checked(&order, now_ms());
  if !take(&order.id, &computer_id).await {
    return;
  }
  if !state::note_order(&order.id, &order.browser_id, now_ms()) {
    return;
  }
  let outcome = match written {
    Ok(written) => act(&order.id, written.act).await,
    Err(code) => Err(refused(code)),
  };
  match &outcome {
    Ok(()) => log::info!(
      "Account page order done order={} browser={}",
      order.id,
      order.browser_id
    ),
    Err(e) => log::warn!(
      "Account page order refused order={} browser={} err={}",
      order.id,
      order.browser_id,
      crate::agent_tasks::error_code(e)
    ),
  }
  state::receipt(&order.id, outcome.err(), now_ms());
  chat_sync::changed();
}

/// Ask the server for the order. The same claim may ask again after an answer
/// that got lost.
async fn take(order_id: &str, computer_id: &str) -> bool {
  for wait in ASK_AGAIN {
    match cloud::take(order_id, computer_id, &CLAIM).await {
      Ok(taken) => return taken,
      Err(e) => {
        log::debug!("Account page order not taken order={order_id} err=\"{e:?}\"");
        tokio::time::sleep(wait).await;
      }
    }
  }
  false
}

/// The bridge is open: take what waited for this computer.
pub fn bridge_opened() {
  tauri::async_runtime::spawn(async {
    let Some(computer_id) = state::computer_id() else {
      return;
    };
    match cloud::waiting(&computer_id).await {
      Ok(orders) => {
        for order in orders {
          arrived(order).await;
        }
      }
      // A server from before orders.
      Err(e) if e.status == 404 => {}
      Err(e) => log::warn!(
        "Account page orders not read code={} status={}",
        e.code,
        e.status
      ),
    }
  });
}

async fn act(order_id: &str, act: Act) -> Result<(), String> {
  crate::agent_tasks::ensure_entitled().await?;
  match act {
    Act::Start {
      profile_ids,
      text,
      columns,
      effort,
      start_url,
    } => start(order_id, profile_ids, &text, columns, effort, start_url).await,
    Act::Message { id, text } => {
      if chat::exists(&id) {
        let profile_id = chat::snapshot(&id).map(|chat| chat.profile_id);
        may_work_in(profile_id.as_slice())?;
        return chat::send_agent_chat_message(id, text).await.map(|_| ());
      }
      tell_run(&id, "steer", Some(text)).await
    }
    Act::Control {
      id,
      profile_id,
      action,
    } => {
      if !matches!(action.as_str(), "pause" | "resume" | "stop") {
        return Err(refused("AGENT_ACTION_INVALID"));
      }
      if chat::exists(&id) {
        return chat::control_agent_chat(id, action).await;
      }
      match profile_id {
        Some(profile_id) => {
          crate::agent_tasks::control_agent_task(id, profile_id, action, None).await
        }
        None if action == "stop" => crate::agent_tasks::stop_agent_batch(id).await,
        None => tell_run(&id, &action, None).await,
      }
    }
    Act::Answer {
      id,
      profile_id,
      approval_id,
      approve,
      text,
    } => match profile_id {
      Some(profile_id) if !chat::exists(&id) => {
        crate::agent_tasks::answer_agent_approval(id, profile_id, approval_id, approve, text).await
      }
      _ => chat::answer_agent_chat_approval(id, approval_id, approve, text).await,
    },
    Act::Change {
      id,
      call_id,
      approve,
    } => host::answer_as_asked(id, call_id, approve).await,
    Act::Retry { id } => crate::agent_tasks::retry_agent_batch(id).await.map(|_| ()),
  }
}

/// The same action on each profile of a run that it fits.
async fn tell_run(id: &str, action: &str, message: Option<String>) -> Result<(), String> {
  use crate::agent_tasks::model::TaskStatus;
  let fits = |status: TaskStatus| match action {
    "pause" => status == TaskStatus::Running,
    "resume" => status == TaskStatus::Paused,
    _ => status.is_active(),
  };
  let batch = crate::agent_tasks::kept(id).ok_or_else(|| refused("AGENT_BATCH_NOT_FOUND"))?;
  let mut outcome = Ok(());
  for task in batch
    .tasks
    .iter()
    .filter(|t| t.task_id.is_some() && fits(t.status))
  {
    let told = crate::agent_tasks::control_agent_task(
      id.to_string(),
      task.profile_id.clone(),
      action.to_string(),
      message.clone(),
    )
    .await;
    if outcome.is_ok() {
      outcome = told;
    }
  }
  outcome
}

/// The team's rules, the pause of all agents and the person at the computer.
fn may_work_in(profile_ids: &[String]) -> Result<(), String> {
  let asked = json!({ "profile_ids": profile_ids });
  if let Some(refusal) = crate::team_roles::tool_refusal("give_task", &asked) {
    return Err(refusal);
  }
  given::check_person(profile_ids).map_err(|refusal| refused(&refusal.code))
}

fn open_tasks() -> usize {
  let runs = store()
    .batches
    .iter()
    .filter(|batch| batch.from_account && !batch.elsewhere && !batch.is_finished())
    .count();
  let chats = chat::running()
    .iter()
    .filter(|(id, ..)| chat::snapshot(id).is_some_and(|chat| chat.from_account))
    .count();
  runs + chats
}

/// Count a start, or refuse it.
fn within_limits(now: u64) -> Result<(), String> {
  let mut starts = STARTS.lock().unwrap_or_else(|p| p.into_inner());
  while starts
    .front()
    .is_some_and(|at| now.saturating_sub(*at) > 60 * 60 * 1_000)
  {
    starts.pop_front();
  }
  if starts.len() >= STARTS_AN_HOUR || open_tasks() >= OPEN_AT_ONCE {
    return Err(refused("WEB_TASK_LIMIT"));
  }
  starts.push_back(now);
  Ok(())
}

async fn start(
  id: &str,
  profile_ids: Vec<String>,
  text: &str,
  columns: Vec<Column>,
  effort: Option<Effort>,
  start_url: Option<String>,
) -> Result<(), String> {
  // The page sent it twice under one id: the first one runs.
  if chat::exists(id) || crate::agent_tasks::kept(id).is_some() {
    return Ok(());
  }
  let profile_ids = crate::agent_tasks::checked_profiles(profile_ids)?;
  may_work_in(&profile_ids)?;
  given::check_browsers(&profile_ids).map_err(|refusal| refused(&refusal.code))?;
  given::check_credits()
    .await
    .map_err(|refusal| refused(&refusal.code))?;
  within_limits(now_ms())?;
  let options = RunOptions {
    effort: effort.unwrap_or_default(),
    ..RunOptions::default()
  };
  let columns = output::checked(Some(output::Output { columns }))?
    .map(|output| output.columns)
    .unwrap_or_default();
  if let ([profile_id], true) = (profile_ids.as_slice(), columns.is_empty()) {
    return chat::create_from_account(id, profile_id, text, options);
  }
  let (prompt, start_url) = crate::agent_tasks::cloud::checked_order(text, start_url.as_deref())?;
  crate::agent_tasks::start_batch(BatchSpec {
    page_id: Some(id.to_string()),
    ..BatchSpec::one_off(
      Order {
        prompt,
        start_url,
        // An order never carries "act without asking".
        autonomy: Autonomy::Ask,
        max_credits: None,
        headless: false,
        brief: Brief {
          options,
          columns,
          ..Brief::default()
        },
      },
      profile_ids,
      None,
    )
  })
  .map(|_| ())
}

/// The person ended the permission: what the browsers started stops.
pub async fn stop_all() {
  let runs: Vec<String> = store()
    .batches
    .iter()
    .filter(|batch| batch.from_account && !batch.elsewhere && !batch.is_finished())
    .map(|batch| batch.id.clone())
    .collect();
  for id in runs {
    let _ = crate::agent_tasks::stop_agent_batch(id).await;
  }
  for (id, ..) in chat::running() {
    if chat::snapshot(&id).is_some_and(|chat| chat.from_account) {
      let _ = chat::control_agent_chat(id, "stop".to_string()).await;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::super::seal::LinkKey;
  use super::*;

  const COMPUTER: &str = "11111111-1111-4111-8111-111111111111";
  const BROWSER: &str = "22222222-2222-4222-8222-222222222222";

  #[test]
  fn an_order_reads_as_the_website_writes_it() {
    let read = |json: &str| serde_json::from_str::<Written>(json).unwrap().act;
    assert_eq!(
      read(
        r#"{"kind":"start","at":1,"until":2,"profileIds":["a"],"text":"Read","columns":[{"name":"Price","type":"number"}],"effort":"fast"}"#
      ),
      Act::Start {
        profile_ids: vec!["a".into()],
        text: "Read".into(),
        columns: serde_json::from_str(r#"[{"name":"Price","type":"number"}]"#).unwrap(),
        effort: Some(Effort::Fast),
        start_url: None,
      }
    );
    assert_eq!(
      read(r#"{"kind":"control","at":1,"until":2,"id":"x","action":"stop"}"#),
      Act::Control {
        id: "x".into(),
        profile_id: None,
        action: "stop".into()
      }
    );
    assert_eq!(
      read(
        r#"{"kind":"answer","at":1,"until":2,"id":"x","profileId":"p","approvalId":"q","approve":true,"text":"482913"}"#
      ),
      Act::Answer {
        id: "x".into(),
        profile_id: Some("p".into()),
        approval_id: "q".into(),
        approve: true,
        text: Some("482913".into())
      }
    );
    assert!(serde_json::from_str::<Written>(r#"{"kind":"export","at":1,"until":2}"#).is_err());
  }

  #[test]
  #[serial_test::serial(web_state)]
  fn only_a_fresh_order_of_an_allowed_browser_counts() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    state::open("me", COMPUTER);
    let browser = LinkKey::mint();
    let computer_key = state::link().unwrap().key;
    let order = |id: &str, by: &LinkKey, at: u64, until: u64| {
      let words =
        json!({ "kind": "message", "at": at, "until": until, "id": "c", "text": "Go on" });
      let there = by.as_guest(COMPUTER, BROWSER, &computer_key).unwrap();
      cloud::Waiting {
        id: id.to_string(),
        browser_id: BROWSER.into(),
        data: there.seal(id, words.to_string().as_bytes()).unwrap(),
      }
    };
    let hour = 60 * 60 * 1_000;
    let now = now_ms();
    let good = order("o1", &browser, now, now + hour);
    assert_eq!(
      checked(&good, now),
      Err("WEB_NOT_ALLOWED"),
      "not allowed yet"
    );
    state::allow(
      "me",
      cloud::Browser {
        device_id: BROWSER.into(),
        link_key: browser.public(),
        label: None,
      },
      now,
    );
    assert!(checked(&good, now).is_ok());
    assert_eq!(checked(&good, now + 2 * hour), Err("WEB_ORDER_EXPIRED"));
    let renamed = cloud::Waiting {
      id: "o2".into(),
      ..good.clone()
    };
    assert_eq!(checked(&renamed, now), Err("WEB_NOT_ALLOWED"), "a replay");
    let forged = order("o3", &LinkKey::mint(), now, now + hour);
    assert_eq!(checked(&forged, now), Err("WEB_NOT_ALLOWED"));
    for (at, until) in [(now + hour, now + 2 * hour), (now, now + 48 * hour)] {
      let odd = order("o4", &browser, at, until);
      assert_eq!(checked(&odd, now), Err("WEB_ORDER_EXPIRED"));
    }
    state::forget(BROWSER);
    assert_eq!(checked(&good, now), Err("WEB_NOT_ALLOWED"));
    state::close();
  }

  #[test]
  fn a_script_cannot_start_tasks_without_end() {
    let now = 10_000_000;
    STARTS.lock().unwrap().clear();
    for _ in 0..STARTS_AN_HOUR {
      within_limits(now).unwrap();
    }
    assert!(within_limits(now + 1)
      .unwrap_err()
      .contains("WEB_TASK_LIMIT"));
    assert!(within_limits(now + 60 * 60 * 1_000 + 1).is_ok());
    STARTS.lock().unwrap().clear();
  }
}
