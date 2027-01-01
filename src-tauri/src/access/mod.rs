//! What may act on this computer without its person at the keyboard, and who
//! let it in.
//!
//! A session of the website is not enough: whoever has one can make an MCP
//! credential, allow an app, write a routine or schedule a recipe. So a new
//! credential waits until the person typed its code here (`callers`), and what
//! this computer runs by itself carries the signature of one of the person's
//! computers, or waits for one click (`plans`). A browser of the account page
//! and another computer that wants the synced tasks have a code as well, and
//! all codes go into one field (`codes`).
//!
//! A program on this computer that wants the local API asks with a link, and
//! gets the token when the person allows it (`api_request`).
//!
//! Donut cloud says who calls (`caller` in an `rpc` frame). A call without that
//! is a stranger's. The check has no switch, so a cloud cannot turn it off.

pub mod api_request;
pub mod callers;
pub mod codes;
mod cpace;
pub mod local;
pub mod pairing;
pub mod plans;
mod signing;
mod slots;
mod store;

pub use callers::Caller;

use serde_json::{json, Value};

/// Whoever gives keys away, takes them or makes new ones does it alone. If not,
/// a code that is typed while the person takes a computer out could still let
/// somebody in with the old ones.
pub static KEYS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A question about access, asked by the cloud before work of its own.
pub const METHOD: &str = "donut/access";

/// What a name on the screen can have. Whoever asks for something chose it.
const MAX_NAME: usize = 40;

/// Characters that nobody sees, and those that turn the text around them.
fn is_hidden(c: char) -> bool {
  matches!(c,
    '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
    | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// A name for the screen: on one line, not too long, and all of it to be seen.
fn on_one_line(name: &str) -> String {
  let clean: String = name
    .chars()
    .filter(|c| !is_hidden(*c))
    .map(|c| if c.is_control() { ' ' } else { c })
    .collect();
  let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
  if clean.chars().count() <= MAX_NAME {
    return clean;
  }
  let short: String = clean.chars().take(MAX_NAME - 1).collect();
  format!("{}…", short.trim_end())
}

/// Called once at startup, before anybody signs in.
pub async fn start() {
  // What an updated Donut finds was there before anybody was asked.
  if let Some(account) = store::account().await {
    store::begin(&account, true);
  }
}

/// Somebody signed in on this computer. It knows nothing of the account yet.
pub async fn signed_in() {
  if let Some(account) = store::account().await {
    store::begin(&account, false);
  }
  crate::agent_tasks::chat_sync::poll_soon();
}

/// The account left this computer. What waited here for its person has names
/// and whole tasks in it, and the next account must not see them. What was
/// allowed stays with the account, for when it comes back.
pub fn forget_account() {
  callers::forget_waiting();
  plans::forget_waiting();
  codes::forget_told();
}

/// The bridge was accepted.
pub fn greeted() {
  tauri::async_runtime::spawn(async {
    callers::report().await;
    plans::settle().await;
  });
}

/// What anybody may send: to connect and to list the tools opens nothing.
fn is_harmless(method: &str) -> bool {
  matches!(method, "initialize" | "ping" | "tools/list") || method.starts_with("notifications/")
}

/// The answer to a message that has to wait for the person, or None when it
/// may go on. `request` is one JSON-RPC message.
pub async fn hold(caller: Option<Caller>, request: &Value) -> Option<Value> {
  // The cloud names every caller, so one without a name is a stranger.
  let caller = caller.unwrap_or(Caller::STRANGER);
  let method = request.get("method").and_then(Value::as_str);
  if method.is_some_and(is_harmless) {
    return None;
  }
  let params = request.get("params");
  let id = request.get("id").cloned().unwrap_or(Value::Null);
  let answer = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
  if method == Some(METHOD) {
    // What is about to run is a question of the cloud only: the words of
    // anybody else would stand on the person's screen.
    let plan = params
      .and_then(|params| params.get("plan"))
      .filter(|_| caller == Caller::Cloud);
    let wait = match plan {
      Some(plan) => plans::judge_run(plan).await,
      None => callers::wait(&caller, "").await,
    };
    return Some(answer(
      wait.map_or_else(|| json!({}), |wait| json!({ "wait": wait })),
    ));
  }
  let tool = params
    .and_then(|params| params.get("name"))
    .and_then(Value::as_str)
    .unwrap_or_default();
  callers::wait(&caller, tool).await.map(answer)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn a_stranger_may_connect_and_nothing_else() {
    let send = |method: &str| {
      let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": method,
        "params": { "name": "list_profiles", "routineId": "r1", "plan": {} },
      });
      async move { hold(Some(Caller::STRANGER), &request).await }
    };
    for open in [
      "initialize",
      "ping",
      "tools/list",
      "notifications/cancelled",
    ] {
      assert_eq!(send(open).await, None, "{open}");
    }
    for closed in ["tools/call", "resources/read", "agent/runRoutine", ""] {
      let answer = send(closed).await.expect(closed);
      assert_eq!(answer["result"]["isError"], false, "{closed}");
      assert_eq!(answer["id"], 1);
    }
    // It asks about itself, and puts nothing before the person.
    let asked = send(METHOD).await.unwrap();
    assert!(asked["result"]["wait"]["content"].is_array());
    assert!(plans::list_foreign_plans().await.unwrap().is_empty());
  }

  #[tokio::test]
  async fn a_message_without_a_caller_is_from_a_stranger() {
    let call = json!({ "id": 1, "method": "tools/call", "params": { "name": "list_profiles" } });
    assert!(hold(None, &call).await.is_some());
    assert!(hold(Some(Caller::Cloud), &call).await.is_none());
  }
}
