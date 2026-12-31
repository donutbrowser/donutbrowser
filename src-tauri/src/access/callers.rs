//! MCP credentials and connected apps on this computer. Each new one waits at
//! its first call. The account page shows its code beside its name, and the
//! person types it here. The credential that this Donut made for itself needs
//! none.

use super::store::{self, Allowed};
use crate::agent_tasks::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, Semaphore};

const CHANGED: &str = "mcp-access-changed";
/// The last use of a credential is written at most this often.
const USED_EVERY_MS: u64 = 60 * 60 * 1_000;
/// What a name on the screen can have. It comes from whoever made the
/// credential.
const MAX_NAME: usize = 40;
/// The person hears of the same credential at most this often.
const TELL_EVERY: Duration = Duration::from_secs(10 * 60);
/// An agent that calls again while it waits is held for so long, so that it
/// does not ask without end, and goes on at once when the code is there.
const HOLD: Duration = Duration::from_secs(20);
/// Held calls at once. The others are answered: they must not fill the bridge.
const MOST_HELD: usize = 2;
const MOST_WAITING: usize = 50;
const PAGE: &str = "https://donutbrowser.com/account/connections/";

static HELD: Semaphore = Semaphore::const_new(MOST_HELD);
static LET_IN: Notify = Notify::const_new();
static WAITING: LazyLock<Mutex<HashMap<String, Waiting>>> = LazyLock::new(Default::default);

/// Who sent a relayed message, as Donut cloud says it.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(
  tag = "kind",
  rename_all = "camelCase",
  rename_all_fields = "camelCase"
)]
pub enum Caller {
  /// A `dmk_` credential or a connected app.
  Credential {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    prefix: Option<String>,
  },
  /// A key of a service account. Only an admin makes one.
  Service { id: String },
  /// A session of the account, and what its browser sealed for this computer.
  Account {
    #[serde(default)]
    browser_id: Option<String>,
    #[serde(default)]
    proof: Option<String>,
  },
  /// The cloud's own work. It asks about each piece before it starts.
  Cloud,
}

impl Caller {
  /// A session without a proof. It waits.
  pub const STRANGER: Self = Self::Account {
    browser_id: None,
    proof: None,
  };

  /// The credential that stays the same over the sessions of one client. An
  /// account's browser and the cloud have none.
  pub fn credential(&self) -> Option<&str> {
    match self {
      Self::Credential { id, .. } | Self::Service { id } => Some(id),
      Self::Account { .. } | Self::Cloud => None,
    }
  }

  /// The `caller` of a frame. A kind of a newer cloud reads as a stranger.
  pub fn of(frame: &Value) -> Option<Self> {
    let caller = frame.get("caller")?;
    Some(serde_json::from_value(caller.clone()).unwrap_or(Self::STRANGER))
  }
}

struct Waiting {
  name: Option<String>,
  prefix: Option<String>,
  since: u64,
  told: Option<Instant>,
}

fn waiting() -> MutexGuard<'static, HashMap<String, Waiting>> {
  WAITING.lock().unwrap_or_else(|p| p.into_inner())
}

/// The code of a credential. The account page makes the same from its id
/// (`lib/access-code.ts`), and both check `code-vector.json`.
pub fn code(id: &str) -> String {
  let hash = Sha256::digest(format!("donut-mcp/v1 code|{id}"));
  let mut first = [0u8; 8];
  first.copy_from_slice(&hash[..8]);
  let (kind, digits) = (super::codes::OF_CREDENTIAL, super::codes::DIGITS - 1);
  let number = u64::from_be_bytes(first) % 10u64.pow(digits as u32);
  format!("{kind}{number:0digits$}")
}

/// A name for the screen, on one line, not too long, and without a code in it.
fn shown(name: Option<&str>, prefix: Option<&str>, id: &str) -> String {
  let clean: String = name
    .unwrap_or_default()
    .chars()
    .map(|c| if c.is_control() { ' ' } else { c })
    .collect();
  let clean = super::codes::without_digits(&clean);
  let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
  if clean.is_empty() {
    return prefix.map_or_else(|| id.chars().take(12).collect(), str::to_string);
  }
  if clean.chars().count() <= MAX_NAME {
    return clean;
  }
  let short: String = clean.chars().take(MAX_NAME - 1).collect();
  format!("{}…", short.trim_end())
}

/// The credential this Donut made for the clients it set up.
fn own_id() -> Option<String> {
  crate::settings_manager::SettingsManager::instance()
    .load_settings()
    .ok()?
    .mcp_remote_key_id
}

async fn is_allowed(account: &str, id: &str, now: u64) -> bool {
  let known = store::change(account, |kept| {
    let Some(caller) = kept.callers.iter_mut().find(|caller| caller.id == id) else {
      return false;
    };
    if now.saturating_sub(caller.used_at) > USED_EVERY_MS {
      caller.used_at = now;
      return true;
    }
    false
  });
  known
    || store::read(account, |kept| kept.callers.iter().any(|c| c.id == id))
    || own_id().as_deref() == Some(id)
}

/// What a caller gets that has to wait for the person: the result of the tool
/// it called. None when it may go on.
pub async fn wait(caller: &Caller, tool: &str) -> Option<Value> {
  let (id, name, prefix) = match caller {
    Caller::Service { .. } | Caller::Cloud => return None,
    Caller::Account { browser_id, proof } => {
      let known = browser_id
        .as_deref()
        .zip(proof.as_deref())
        .is_some_and(|(browser, proof)| crate::agent_tasks::web::proves(browser, proof));
      return (!known).then(|| result(tool, &session_text()));
    }
    Caller::Credential { id, name, prefix } => (id, name.as_deref(), prefix.as_deref()),
  };
  let Some(account) = store::account().await else {
    // The bridge of a session that just ended.
    return Some(result(tool, &session_text()));
  };
  if is_allowed(&account, id, now_ms()).await {
    return None;
  }
  let goes = match note_waiting(&account, id, name, prefix).await {
    Noted::Allowed => true,
    Noted::New => false,
    Noted::Again => let_in_soon(&account, id).await,
  };
  (!goes).then(|| result(tool, &credential_text(name, prefix, id)))
}

/// What the list of those that wait says of a credential that calls.
#[derive(Debug, PartialEq, Eq)]
enum Noted {
  New,
  /// It was there, or the list is full.
  Again,
  /// The person typed its code while it was written down.
  Allowed,
}

/// Puts a credential on the list of those that wait.
async fn note_waiting(account: &str, id: &str, name: Option<&str>, prefix: Option<&str>) -> Noted {
  let (again, tell) = {
    let mut waiting = waiting();
    let again = waiting.contains_key(id);
    if !again && waiting.len() >= MOST_WAITING {
      return Noted::Again;
    }
    let entry = waiting.entry(id.to_string()).or_insert_with(|| Waiting {
      name: name.map(str::to_string),
      prefix: prefix.map(str::to_string),
      since: now_ms(),
      told: None,
    });
    let tell = entry.told.is_none_or(|at| at.elapsed() > TELL_EVERY);
    if tell {
      entry.told = Some(Instant::now());
    }
    (again, tell)
  };
  // `allow` takes from the list what it finds there. When it came before this
  // line, nobody would take this one away.
  if is_allowed(account, id, now_ms()).await {
    waiting().remove(id);
    return Noted::Allowed;
  }
  if tell {
    log::info!("MCP credential waits for its code credential={id}");
    super::codes::wanted(super::codes::Who::Agent, Some(shown(name, prefix, id)));
  }
  if again {
    return Noted::Again;
  }
  changed().await;
  Noted::New
}

/// Holds a call that came again. True when the person typed the code meanwhile.
async fn let_in_soon(account: &str, id: &str) -> bool {
  let Ok(_held) = HELD.try_acquire() else {
    return false;
  };
  let end = Instant::now() + HOLD;
  loop {
    let news = LET_IN.notified();
    if is_allowed(account, id, now_ms()).await {
      return true;
    }
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() || tokio::time::timeout(left, news).await.is_err() {
      return false;
    }
  }
}

/// The words are for the person, by way of an agent that never saw them.
fn credential_text(name: Option<&str>, prefix: Option<&str>, id: &str) -> String {
  let name = shown(name, prefix, id);
  let computer = crate::sync::lease::device_name();
  format!(
    "Nothing was done yet. This is not an error: Donut waits for its person, because \"{name}\" is \
     new on the computer \"{computer}\".\n\n\
     Tell the person:\n\
     1. Open {PAGE} and find \"{name}\". Its 6-digit code is there.\n\
     2. In Donut on \"{computer}\", open Integrations, then Remote MCP, press \"Enter code\" and type \
     it.\n\n\
     Then make this call again. It is necessary once for each computer."
  )
}

fn session_text() -> String {
  let computer = crate::sync::lease::device_name();
  format!(
    "Nothing was done yet. This is not an error: Donut on the computer \"{computer}\" does not know \
     this browser.\n\n\
     Tell the person: open {PAGE}, press \"Show the code\", and type it in Donut on \
     \"{computer}\": Integrations, Remote MCP, \"Enter code\". Then make this call again."
  )
}

/// Not an error for the client: nothing went wrong, and the agent has words
/// for the person.
fn result(tool: &str, text: &str) -> Value {
  let mut result = json!({
    "content": [{ "type": "text", "text": text }],
    "isError": false,
    "_meta": { "donutbrowser.com/access": "waiting" },
  });
  // A client checks the answer of this tool against the shape that it lists.
  if tool == "list_profiles" {
    result["structuredContent"] = json!({
      "profiles": [],
      "total": 0,
      "next_cursor": null,
      "hidden": { "count": 0, "reason": text },
    });
  }
  result
}

// ---- The person's side ----

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CallerView {
  pub id: String,
  pub name: String,
  prefix: Option<String>,
  /// When it was let in, or since when it waits.
  pub at: u64,
  pub used_at: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccessView {
  pub allowed: Vec<CallerView>,
  pub waiting: Vec<CallerView>,
}

async fn view() -> AccessView {
  let Some(account) = store::account().await else {
    return AccessView::default();
  };
  let own = own_id();
  let allowed = store::read(&account, |kept| {
    let others = kept.callers.iter().filter(|c| own.as_ref() != Some(&c.id));
    others
      .map(|caller| CallerView {
        id: caller.id.clone(),
        name: shown(caller.name.as_deref(), caller.prefix.as_deref(), &caller.id),
        prefix: caller.prefix.clone(),
        at: caller.allowed_at,
        used_at: Some(caller.used_at),
      })
      .collect()
  });
  let mut waiting: Vec<CallerView> = waiting()
    .iter()
    .map(|(id, entry)| CallerView {
      id: id.clone(),
      name: shown(entry.name.as_deref(), entry.prefix.as_deref(), id),
      prefix: entry.prefix.clone(),
      at: entry.since,
      used_at: None,
    })
    .collect();
  waiting.sort_by_key(|caller| caller.at);
  AccessView { allowed, waiting }
}

/// Tells the window, and the account page by way of the cloud.
async fn changed() {
  let _ = crate::events::emit(CHANGED, view().await);
  report().await;
}

pub fn forget_waiting() {
  waiting().clear();
  let _ = crate::events::emit(CHANGED, AccessView::default());
}

/// Says which credentials this computer takes, so the account page shows the
/// code of the others.
pub async fn report() {
  let Some(account) = store::account().await else {
    return;
  };
  let mut allowed: Vec<String> = store::read(&account, |kept| {
    kept.callers.iter().map(|c| c.id.clone()).collect()
  });
  allowed.extend(own_id());
  let waiting: Vec<String> = waiting().keys().cloned().collect();
  crate::mcp_remote::send_json(&json!({ "t": "access", "allowed": allowed, "waiting": waiting }))
    .await;
}

/// A credential of the account, as the cloud lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
  pub id: String,
  pub name: Option<String>,
  pub prefix: Option<String>,
}

/// The credentials and connected apps that are not revoked.
pub async fn live() -> Result<Vec<Live>, crate::cloud_errors::BackendFailure> {
  #[derive(Deserialize)]
  #[serde(rename_all = "camelCase")]
  struct Key {
    id: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    token_prefix: Option<String>,
    #[serde(default)]
    revoked_at: Option<String>,
  }
  #[derive(Deserialize)]
  struct Keys {
    keys: Vec<Key>,
  }
  #[derive(Deserialize)]
  #[serde(rename_all = "camelCase")]
  struct Grant {
    id: String,
    #[serde(default)]
    client_name: Option<String>,
  }
  #[derive(Deserialize)]
  struct Grants {
    grants: Vec<Grant>,
  }
  let base = crate::cloud_auth::CLOUD_API_URL.trim_end_matches('/');
  let get = reqwest::Method::GET;
  let (keys, grants) = tokio::join!(
    crate::cloud_api::call::<Keys>(
      get.clone(),
      format!("{base}/api/mcp/keys"),
      None,
      super::codes::ERRORS
    ),
    crate::cloud_api::call::<Grants>(
      get,
      format!("{base}/api/oauth/grants"),
      None,
      super::codes::ERRORS
    ),
  );
  let keys = keys?
    .keys
    .into_iter()
    .filter(|key| key.revoked_at.is_none());
  let grants = grants?.grants.into_iter();
  Ok(
    keys
      .map(|key| Live {
        id: key.id,
        name: key.label,
        prefix: key.token_prefix,
      })
      .chain(grants.map(|grant| Live {
        // As the cloud names an app in `caller`.
        id: format!("oauth:{}", grant.id),
        name: grant.client_name,
        prefix: None,
      }))
      .collect(),
  )
}

/// The person typed the code of this credential.
pub async fn allow(account: &str, live: Live) -> String {
  let now = now_ms();
  let name = shown(live.name.as_deref(), live.prefix.as_deref(), &live.id);
  log::info!("MCP credential allowed credential={}", live.id);
  let id = live.id.clone();
  store::change(account, |kept| {
    kept.callers.retain(|caller| caller.id != live.id);
    kept.callers.push(Allowed {
      id: live.id,
      name: live.name,
      prefix: live.prefix,
      allowed_at: now,
      used_at: now,
    });
    true
  });
  // After that, because a call looks in the other order (`note_waiting`).
  waiting().remove(&id);
  LET_IN.notify_waiters();
  changed().await;
  name
}

/// A credential that somebody revoked opens nothing, so it leaves the list.
async fn drop_revoked(account: &str) {
  let Ok(live) = live().await else {
    return;
  };
  let is_live = |id: &String| live.iter().any(|one| one.id == *id);
  waiting().retain(|id, _| is_live(id));
  let gone = store::change(account, |kept| {
    let before = kept.callers.len();
    kept.callers.retain(|caller| is_live(&caller.id));
    kept.callers.len() != before
  });
  if gone {
    report().await;
  }
}

/// A key that this Donut made is known here from its first call.
pub async fn made_here() {
  changed().await;
}

/// Whether the credential may act here: what an allowed agent made may run.
pub fn vouches(account: &str, id: &str) -> bool {
  id.starts_with("service:")
    || store::read(account, |kept| kept.callers.iter().any(|c| c.id == id))
    || own_id().as_deref() == Some(id)
}

#[tauri::command]
pub async fn get_mcp_access() -> Result<AccessView, String> {
  if let Some(account) = store::account().await {
    drop_revoked(&account).await;
  }
  Ok(view().await)
}

/// The id as it was kept, when there was one.
fn take_back(account: &str, id: &str) -> Option<String> {
  let mut taken = None;
  store::change(account, |kept| {
    let place = kept.callers.iter().position(|caller| caller.id == id);
    taken = place.map(|place| kept.callers.remove(place).id);
    taken.is_some()
  });
  taken
}

/// The person takes the permission back. The credential waits again.
#[tauri::command]
pub async fn forget_mcp_access(id: String) -> Result<AccessView, String> {
  if let Some(account) = store::account().await {
    if let Some(id) = take_back(&account, &id) {
      log::info!("MCP credential removed credential={id}");
    }
    changed().await;
  }
  Ok(view().await)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_code_is_the_one_that_the_account_page_shows() {
    let vector: Value = serde_json::from_str(include_str!("code-vector.json")).unwrap();
    for one in vector.as_array().unwrap() {
      assert_eq!(
        code(one["id"].as_str().unwrap()),
        one["code"].as_str().unwrap()
      );
    }
  }

  /// An agent calls in the moment when the person types its code: it looks before
  /// that, and writes itself on the list after it.
  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn a_call_in_the_moment_of_its_code_goes_on_and_is_not_on_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let me = "moment";
    store::begin(me, false);
    let on_the_list = |id: &str| waiting().contains_key(id);
    let named = |id: &str| Live {
      id: id.to_string(),
      name: Some("Claude Code".into()),
      prefix: None,
    };
    let note = |id: &'static str| note_waiting(me, id, Some("Claude Code"), None);

    assert_eq!(note("moment-1").await, Noted::New);
    assert_eq!(note("moment-1").await, Noted::Again);
    allow(me, named("moment-1")).await;
    assert!(!on_the_list("moment-1"));
    assert_eq!(note("moment-1").await, Noted::Allowed);
    assert!(!on_the_list("moment-1"));
    // The same for one that never called before.
    allow(me, named("moment-2")).await;
    assert_eq!(note("moment-2").await, Noted::Allowed);
    assert!(!on_the_list("moment-2"));

    // The second look opens nothing to one that the person took out, to one that
    // they never let in, or on the account of somebody else.
    take_back(me, "moment-1");
    assert_eq!(note("moment-1").await, Noted::New);
    assert_eq!(note("moment-1").await, Noted::Again);
    assert_eq!(note("moment-3").await, Noted::New);
    store::begin("somebody else", false);
    let there = note_waiting("somebody else", "moment-2", None, None).await;
    assert_eq!(there, Noted::New);
    for id in ["moment-1", "moment-2", "moment-3"] {
      assert!(waiting().remove(id).is_some(), "{id} waits");
    }
  }

  /// The person takes an agent out while it calls. Whichever look of the call comes
  /// after that says no, and the agent waits for its code as a new one does.
  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn an_agent_waits_again_from_the_moment_it_is_taken_out() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let (me, id) = ("taken out", "taken-out-1");
    store::begin(me, false);
    let let_in = || async {
      let live = Live {
        id: id.to_string(),
        name: Some("Claude Code".into()),
        prefix: None,
      };
      allow(me, live).await;
    };
    let note = || note_waiting(me, id, Some("Claude Code"), None);

    let_in().await;
    assert!(is_allowed(me, id, now_ms()).await);
    assert!(vouches(me, id));
    take_back(me, id);
    // Writing down when it was last used must not bring it back.
    let use_is_due = now_ms() + 2 * USED_EVERY_MS;
    assert!(!is_allowed(me, id, use_is_due).await);
    assert!(!vouches(me, id));
    assert_eq!(note().await, Noted::New);
    assert!(waiting().contains_key(id));

    // Let in and taken out between the two looks of one call.
    waiting().remove(id);
    assert!(!is_allowed(me, id, now_ms()).await);
    let_in().await;
    take_back(me, id);
    assert_eq!(note().await, Noted::New);
    assert_eq!(note().await, Noted::Again);

    // A held call wakes at the news that somebody got in, and looks for itself.
    let held = tokio::time::timeout(Duration::from_millis(200), let_in_soon(me, id));
    let (held, ()) = tokio::join!(held, async { LET_IN.notify_waiters() });
    assert_ne!(held, Ok(true));
    assert!(waiting().remove(id).is_some());
  }

  #[test]
  fn a_name_from_outside_stays_one_short_line() {
    assert_eq!(shown(Some("  Claude\n\tCode "), None, "id"), "Claude Code");
    assert_eq!(
      shown(Some(" \u{7} "), Some("dmk_7Qx2ab12"), "id"),
      "dmk_7Qx2ab12"
    );
    assert_eq!(shown(None, None, "oauth:6f1c-long-id"), "oauth:6f1c-l");
    let long = shown(Some(&"word ".repeat(40)), None, "id");
    assert!(long.chars().count() <= MAX_NAME && long.ends_with('…'));
  }

  #[test]
  fn a_caller_reads_as_the_cloud_sends_it_and_a_new_kind_waits() {
    let of = |caller: Value| Caller::of(&json!({ "t": "rpc", "caller": caller }));
    assert_eq!(Caller::of(&json!({ "t": "rpc" })), None, "an older cloud");
    assert_eq!(
      of(json!({ "kind": "credential", "id": "k1", "name": "Claude Code", "prefix": "dmk_x" })),
      Some(Caller::Credential {
        id: "k1".into(),
        name: Some("Claude Code".into()),
        prefix: Some("dmk_x".into()),
      })
    );
    assert_eq!(of(json!({ "kind": "cloud" })), Some(Caller::Cloud));
    assert_eq!(
      of(json!({ "kind": "account", "browserId": "b", "proof": "v1.a.b" })),
      Some(Caller::Account {
        browser_id: Some("b".into()),
        proof: Some("v1.a.b".into()),
      })
    );
    assert_eq!(
      of(json!({ "kind": "something-new", "id": "x" })),
      Some(Caller::Account {
        browser_id: None,
        proof: None,
      })
    );
  }

  #[test]
  fn the_answer_tells_the_person_what_to_do_and_is_no_error() {
    let text = credential_text(Some("Claude Code"), Some("dmk_7Qx2ab12"), "k1");
    for part in ["not an error", "Claude Code", PAGE, "Integrations", "again"] {
      assert!(text.contains(part), "{part}");
    }
    assert!(
      !text.contains(&code("k1")),
      "the code is on the account page only"
    );
    let answer = result("navigate", &text);
    assert_eq!(answer["isError"], false);
    assert!(answer.get("structuredContent").is_none());

    // The shape that a client checks the first call of most agents against.
    let schema = crate::mcp_views::output_schema_for("list_profiles").unwrap();
    let listed = result("list_profiles", &text);
    for key in schema["required"].as_array().unwrap() {
      assert!(listed["structuredContent"]
        .get(key.as_str().unwrap())
        .is_some());
    }
    assert_eq!(listed["structuredContent"]["hidden"]["reason"], text);
  }
}
