//! What this computer runs without a click: routines of the agent, recipes and
//! their schedules, and the playbooks that go into the agent's tasks. Any
//! session of the account can write them, so none counts only because the cloud
//! has it.
//!
//! A Donut signs what its person makes with a key that only the person's
//! computers have (`signing`). The signature covers everything that decides
//! what happens, and a version that only grows. A computer runs what carries a
//! right one, what an allowed agent made, and what its person said yes to once.
//! The rest waits for that.
//!
//! For each plan a computer knows one content and its version. An older one is
//! refused, also with a right signature: somebody put it back. And it runs when
//! the signed words say so (`slots`), not when the cloud does.

use super::signing::{SigningKey, Subject};
use super::slots::{self, Slot, Taken};
use super::store::{By, Known, Next};
use super::{callers, pairing, store};
use crate::agent_tasks::chat_sync::{self, ChatKey};
use crate::agent_tasks::playbooks::{self, Playbook};
use crate::agent_tasks::{now_ms, Fire, Routine};
use crate::cloud_errors::BackendFailure;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const CHANGED: &str = "foreign-plans-changed";
/// The signatures are read again after this time.
const FRESH_FOR: Duration = Duration::from_secs(60);
/// How long a start by hand counts.
const START_MS: u64 = 10 * 60 * 1_000;
/// What was there before anybody signed. Every change is newer.
const ADOPTED: u64 = 1;
/// A signature from a clock that is further ahead than this counts for nothing.
/// If not, one with the largest number would win against every later change.
const AHEAD_MS: u64 = 24 * 60 * 60 * 1_000;
/// What a schedule says that decides what happens.
const OF_SCHEDULE: [&str; 16] = [
  "allowedHosts",
  "budgets",
  "cadence",
  "concurrency",
  "daysMask",
  "enabled",
  "groupId",
  "intervalMinutes",
  "name",
  "platform",
  "profileIds",
  "recipeId",
  "runAtMinute",
  "runOnceAt",
  "target",
  "timezone",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
  Routine,
  Recipe,
  Schedule,
  Playbook,
  /// One start of a recipe or a schedule by hand.
  Run,
}

impl Kind {
  pub fn name(self) -> &'static str {
    match self {
      Self::Routine => "routine",
      Self::Recipe => "recipe",
      Self::Schedule => "schedule",
      Self::Playbook => "playbook",
      Self::Run => "run",
    }
  }
}

/// JSON with its keys in order, so that two computers sign the same text.
fn canonical(value: &Value, out: &mut String) {
  match value {
    Value::Array(items) => {
      out.push('[');
      for (index, item) in items.iter().enumerate() {
        if index > 0 {
          out.push(',');
        }
        canonical(item, out);
      }
      out.push(']');
    }
    Value::Object(fields) => {
      let sorted: BTreeMap<&String, &Value> = fields.iter().collect();
      out.push('{');
      for (index, (name, field)) in sorted.into_iter().enumerate() {
        if index > 0 {
          out.push(',');
        }
        out.push_str(&Value::String(name.clone()).to_string());
        out.push(':');
        canonical(field, out);
      }
      out.push('}');
    }
    other => out.push_str(&other.to_string()),
  }
}

/// Something that runs by itself, with all that decides what it does.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
  kind: Kind,
  id: String,
  content: Value,
}

impl Plan {
  pub fn routine(routine: &Routine) -> Self {
    let content = json!({
      "name": routine.name,
      "prompt": routine.prompt,
      "startUrl": routine.start_url,
      "profileIds": routine.profile_ids,
      "schedule": routine.schedule,
      "maxCreditsPerRun": routine.max_credits_per_run,
      "concurrency": routine.concurrency,
      "enabled": routine.enabled,
      "effort": routine.effort,
      "pace": routine.pace,
      "caps": routine.caps,
      "autonomy": routine.autonomy,
      "output": routine.output,
      "playbookIds": routine.playbook_ids,
      "hook": routine.hook,
    });
    Self {
      kind: Kind::Routine,
      id: routine.id.clone(),
      content,
    }
  }

  pub fn recipe(id: &str, name: &str, steps: &Value) -> Self {
    Self {
      kind: Kind::Recipe,
      id: id.to_string(),
      content: json!({ "name": name, "steps": steps }),
    }
  }

  pub fn schedule(job: &Value) -> Option<Self> {
    let id = job.get("id").and_then(Value::as_str)?.to_string();
    let fields = OF_SCHEDULE.map(|name| {
      let value = job.get(name).cloned().unwrap_or(Value::Null);
      (name.to_string(), value)
    });
    Some(Self {
      kind: Kind::Schedule,
      id,
      content: Value::Object(fields.into_iter().collect()),
    })
  }

  /// Who may read it does not change what it says.
  pub fn playbook(playbook: &Playbook) -> Self {
    Self {
      kind: Kind::Playbook,
      id: playbook.id.clone(),
      content: json!({
        "name": playbook.name,
        "instructions": playbook.instructions,
        "sites": playbook.sites,
      }),
    }
  }

  /// One start by hand. Its version is the moment.
  fn start(what: Kind, id: &str, profile_id: Option<&str>) -> Self {
    Self {
      kind: Kind::Run,
      id: id.to_string(),
      content: json!({ "what": what.name(), "profileId": profile_id }),
    }
  }

  fn digest(&self) -> [u8; 32] {
    let mut text = String::new();
    canonical(&self.content, &mut text);
    Sha256::digest(text).into()
  }

  /// The digest as text: what the person said yes to. It names the plan too, for
  /// the lists that have no other name of it.
  fn mark(&self) -> String {
    let name = super::cpace::lv_cat(&[
      b"donut-plan/v2",
      self.kind.name().as_bytes(),
      self.id.as_bytes(),
      &self.digest(),
    ]);
    URL_SAFE_NO_PAD.encode(Sha256::digest(name))
  }

  /// Under which this computer remembers it.
  fn key(&self) -> String {
    format!("{}/{}", self.kind.name(), self.id)
  }

  fn seal(&self, key: &SigningKey, version: u64) -> Option<String> {
    let digest = self.digest();
    key.seal(self.subject(&digest), version)
  }

  fn version_of(&self, key: &SigningKey, seal: &str) -> Option<u64> {
    let digest = self.digest();
    key.version_of(self.subject(&digest), seal)
  }

  fn subject<'a>(&'a self, digest: &'a [u8; 32]) -> Subject<'a> {
    Subject {
      kind: self.kind.name(),
      id: &self.id,
      digest,
    }
  }

  fn is_off(&self) -> bool {
    self.content.get("enabled") == Some(&Value::Bool(false))
  }

  /// The same with its switch the other way. None: it has no switch.
  fn switched(&self) -> Option<Self> {
    let on = self.content.get("enabled")?.as_bool()?;
    let mut other = self.clone();
    other.content["enabled"] = Value::Bool(!on);
    Some(other)
  }

  /// Whether each field that the person did not write now says nothing, or what
  /// it said in `before`, which they know.
  fn keeps(&self, before: Option<&Self>, written: impl Fn(&str) -> bool) -> bool {
    let fields = self.content.as_object().into_iter().flatten();
    fields
      .filter(|(name, _)| !written(name))
      .all(|(name, value)| match before {
        Some(before) => before.content.get(name) == Some(value),
        None => value.is_null(),
      })
  }

  /// The cloud switches a schedule for one moment off when it fires it.
  fn is_for_once(&self) -> bool {
    self.content.get("cadence").and_then(Value::as_str) == Some("once")
  }

  fn has_profile(&self, id: &str) -> bool {
    let profiles = self.content.get("profileIds").and_then(Value::as_array);
    profiles.is_some_and(|all| all.iter().any(|one| one.as_str() == Some(id)))
  }
}

/// Who wrote a plan last, as the cloud keeps it.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
struct Made {
  /// The credential of an agent.
  #[serde(default)]
  maker: Option<String>,
  #[serde(default)]
  seal: Option<String>,
}

/// Whether a plan passes, from what is known of it here and who wrote it last.
/// Gives what is known from now on, and whether it was switched off. None: the
/// person is asked.
fn judge(
  known: Option<&Known>,
  plan: &Plan,
  signed: Option<u64>,
  by_agent: bool,
) -> Option<(Known, bool)> {
  let mark = plan.mark();
  let version = known.map_or(0, |known| known.version);
  let newer = signed.filter(|signed| *signed > version);
  let by_signature = |version: u64| Known {
    mark: mark.clone(),
    version,
    by: By::Signed,
  };
  if let Some(known) = known.filter(|known| known.mark == mark) {
    let still = match known.by {
      // The same version, signed again by a computer that is still in.
      By::Before => signed.filter(|signed| *signed >= version).map(by_signature),
      // As long as the person allows the agent.
      By::Agent if !by_agent => newer.map(by_signature),
      _ => Some(newer.map_or_else(|| known.clone(), by_signature)),
    };
    return still.map(|known| (known, false));
  }
  if let Some(version) = newer {
    return Some((by_signature(version), false));
  }
  if by_agent {
    let known = Known {
      mark,
      version,
      by: By::Agent,
    };
    return Some((known, false));
  }
  // Anybody may switch it off. It is the content that counts from then on, so
  // nobody else can switch it on again. One for a single moment is switched off
  // by the cloud, and its fire is still to come.
  let known = known?;
  let on = plan
    .switched()
    .filter(|_| plan.is_off() && !plan.is_for_once())?;
  (on.mark() == known.mark).then(|| {
    let known = Known {
      mark,
      // The next one and not the time, so that a computer that was away and
      // signs this never has a newer version than a change that it did not see.
      version: version + 1,
      by: known.by,
    };
    (known, true)
  })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
  Asks,
  Passes,
  /// It was switched off, and the other computers must hear that.
  WentOff(u64),
}

fn accept(account: &str, plan: &Plan, made: &Made) -> Verdict {
  let signed = signing(account)
    .zip(made.seal.as_deref())
    .and_then(|(key, seal)| plan.version_of(&key, seal))
    .filter(|version| *version <= now_ms() + AHEAD_MS);
  let by_agent = made
    .maker
    .as_deref()
    .is_some_and(|maker| callers::vouches(account, maker));
  let mut verdict = Verdict::Asks;
  store::change(account, |kept| {
    let before = kept.counts(&plan.key());
    let Some((known, went_off)) = judge(before.as_ref(), plan, signed, by_agent) else {
      return false;
    };
    verdict = if went_off && known.by.is_ours() {
      Verdict::WentOff(known.version)
    } else {
      Verdict::Passes
    };
    if before == Some(known.clone()) {
      return false;
    }
    kept.know(plan.key(), known, now_ms(), plan.is_off());
    true
  });
  verdict
}

/// Whether this computer may make the chat key of an account that has none. Only
/// while nobody signs: after that an erase came before it, and the account
/// starts again where the person says so (`make_next`). With another chat key
/// the first signing key would count again, which a computer that was taken out
/// has.
pub async fn may_make_chat_key(account: &str) -> Result<bool, BackendFailure> {
  if store::read(account, |kept| kept.signs.is_some()) {
    return Ok(false);
  }
  Ok(seals(true).await?.signs_with.is_none())
}

/// Makes the keys with which the account starts again, before anything is
/// erased. So whatever stops Donut in between, it goes on with these. False:
/// they are not on the disk.
pub fn make_next(account: &str) -> bool {
  let chat = ChatKey::mint();
  let sign = SigningKey::mint().with_chat_key(&chat.id);
  log::info!("Signing key made key={} for the next chat key", sign.id);
  store::change_and_save(account, |kept| {
    kept.next = Some(Next {
      chat: chat.named(),
      sign,
    });
    true
  })
}

/// The chat key of a new start that is not over.
pub fn next_chat_key(account: &str) -> Option<ChatKey> {
  let next = store::read(account, |kept| kept.next.clone())?;
  ChatKey::from_parts(&next.chat.id, &next.chat.key)
}

/// The account's keys were replaced, on another computer of the person or by
/// somebody else. This computer waits for its person, and only new keys end
/// that.
pub fn keys_were_replaced(account: &str) {
  store::change(account, store::Kept::doubt_others);
}

/// The cloud has the next chat key, and this computer holds it: from now on it
/// signs with the key that was made for it.
pub fn next_counts(account: &str) {
  store::change(account, |kept| {
    let Some(next) = kept.next.take() else {
      return false;
    };
    kept.sign_with(next.sign);
    true
  });
}

/// The cloud still has the chat key from before, so the erase did not go
/// through. The account is as it was, and what waited because of that goes on.
pub fn next_is_void(account: &str) {
  log::warn!("The account did not start again: its keys are the ones from before");
  store::change(account, |kept| kept.next.take().is_some());
}

/// The key that this computer signs with, while it counts.
pub fn signing(account: &str) -> Option<SigningKey> {
  let current = chat_sync::key()?.id;
  store::read(account, |kept| {
    kept.signs.clone().filter(|_| !kept.starts_again())
  })
  .filter(|key| key.chat_key_id.as_deref() == Some(current.as_str()))
}

/// Another computer gave its keys to this one, after the code was typed there.
pub fn take_key(account: &str, chat_key_id: &str, key: pairing::NamedKey) {
  log::info!("Signing key received key={}", key.id);
  let key = SigningKey::from_pairing(key, chat_key_id);
  store::change(account, |kept| {
    kept.sign_with(key);
    true
  });
}

// ---- What the cloud keeps ----

type Seals = HashMap<(String, String), Made>;

#[derive(Debug, Clone, Default)]
struct Cloud {
  seals: Seals,
  /// The key of the first computer that signed for this account.
  signs_with: Option<String>,
}

impl Cloud {
  /// What the cloud says of one plan together with a question about it.
  fn of(plan: &Plan, made: &Made) -> Self {
    let name = (plan.kind.name().to_string(), plan.id.clone());
    Self {
      seals: HashMap::from([(name, made.clone())]),
      signs_with: None,
    }
  }
}

static SEALS: Mutex<Option<(Instant, Cloud)>> = Mutex::new(None);

fn address(tail: &str) -> String {
  let base = crate::cloud_auth::CLOUD_API_URL.trim_end_matches('/');
  format!("{base}/api/agent/seals{tail}")
}

fn forget_seals() {
  *SEALS.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// The signatures of the account. A cloud that has none answers with an error,
/// and then nothing counts but what is known here.
async fn seals(fresh: bool) -> Result<Cloud, BackendFailure> {
  #[derive(Deserialize)]
  struct Row {
    kind: String,
    id: String,
    #[serde(flatten)]
    made: Made,
  }
  #[derive(Deserialize)]
  #[serde(rename_all = "camelCase")]
  struct Answer {
    seals: Vec<Row>,
    #[serde(default)]
    signs_with: Option<String>,
  }
  if !fresh {
    let kept = SEALS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((at, cloud)) = kept.as_ref() {
      if at.elapsed() < FRESH_FOR {
        return Ok(cloud.clone());
      }
    }
  }
  let answer: Answer = crate::cloud_api::call(
    reqwest::Method::GET,
    address(""),
    None,
    super::codes::ERRORS,
  )
  .await?;
  let cloud = Cloud {
    seals: answer
      .seals
      .into_iter()
      .map(|row| ((row.kind, row.id), row.made))
      .collect(),
    signs_with: answer.signs_with,
  };
  *SEALS.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), cloud.clone()));
  Ok(cloud)
}

fn made_of(seals: &Seals, plan: &Plan) -> Made {
  let key = (plan.kind.name().to_string(), plan.id.clone());
  seals.get(&key).cloned().unwrap_or_default()
}

/// Gives the cloud the signature, for the person's other computers.
async fn sign(account: &str, plan: &Plan, version: u64) {
  let Some(seal) = signing(account).and_then(|key| plan.seal(&key, version)) else {
    return;
  };
  let tail = format!("/{}/{}", plan.kind.name(), urlencoding::encode(&plan.id));
  let sent = crate::cloud_api::call::<Option<Value>>(
    reqwest::Method::PUT,
    address(&tail),
    Some(json!({ "seal": seal })),
    super::codes::ERRORS,
  )
  .await;
  forget_seals();
  if let Err(e) = sent {
    log::warn!(
      "Plan not signed, other computers ask about it kind={} id={} code={} status={}",
      plan.kind.name(),
      plan.id,
      e.code,
      e.status
    );
  }
}

/// The person made or changed this here, and saw all of it.
pub async fn made_here(plan: Plan) {
  let Some(account) = store::account().await else {
    return;
  };
  let mut version = 0;
  store::change(&account, |kept| {
    let before = kept.known.get(&plan.key()).map_or(0, |k| k.version);
    version = now_ms().max(before + 1);
    let known = Known {
      mark: plan.mark(),
      version,
      by: By::Person,
    };
    kept.know(plan.key(), known, now_ms(), plan.is_off());
    true
  });
  forget(&plan);
  sign(&account, &plan, version).await;
}

/// The person pressed the switch of a plan in a list, which shows its name and
/// not what it does. So one that waits for the person, that they do not want, or
/// that an agent made stays what it is.
pub async fn switched_here(plan: Option<Plan>) {
  let (Some(plan), Some(account)) = (plan, store::account().await) else {
    return;
  };
  if is_theirs(&account, &plan) {
    made_here(plan).await;
  } else {
    asks_when_on(&account, &plan);
  }
}

/// Whether this counts as the person's own here, with its switch either way.
fn is_theirs(account: &str, plan: &Plan) -> bool {
  let other = plan.switched().map(|other| other.mark());
  store::read(account, |kept| {
    let known = kept.counts(&plan.key());
    known.is_some_and(|known| {
      known.by.is_theirs() && (known.mark == plan.mark() || Some(&known.mark) == other.as_ref())
    })
  })
}

/// What is off runs nowhere, so nobody is asked about it before it is on.
fn asks_when_on(account: &str, plan: &Plan) {
  if plan.is_off() {
    // An agent's stays the agent's.
    accept(account, plan, &Made::default());
    forget(plan);
  } else {
    ask(account, plan);
  }
}

/// What a plan said before the person changed it here.
#[derive(Debug, Clone)]
pub enum Before {
  /// Nothing: they made it now.
  New,
  /// Nobody could read it.
  Unread,
  Was {
    plan: Plan,
    /// It counts as the person's own.
    theirs: bool,
  },
}

/// Reads who answers for a plan, before the person changes it.
pub async fn before(plan: Option<Plan>) -> Before {
  match plan {
    Some(plan) => {
      let theirs = knows(&plan).await;
      Before::Was { plan, theirs }
    }
    None => Before::Unread,
  }
}

/// The person saved `written` of a plan here. An editor shows all of that, a list
/// only its switch, and both save it whole. The rest is from the cloud, and
/// somebody could have changed it since the person looked.
pub async fn saved_here(plan: Plan, before: Before, written: impl Fn(&str) -> bool) {
  let Some(account) = store::account().await else {
    return;
  };
  if saw_all(&account, &plan, &before, written) {
    made_here(plan).await;
  } else {
    asks_when_on(&account, &plan);
  }
}

fn saw_all(account: &str, plan: &Plan, before: &Before, written: impl Fn(&str) -> bool) -> bool {
  let marks = [Some(plan.mark()), plan.switched().map(|other| other.mark())];
  let waits = foreign()
    .get(&(plan.kind, plan.id.clone()))
    .is_some_and(|other| marks.contains(&Some(other.mark())));
  let refused = store::read(account, |kept| {
    marks
      .iter()
      .flatten()
      .any(|mark| kept.refused.contains(mark))
  });
  if waits || refused {
    return false;
  }
  match before {
    Before::New => plan.keeps(None, written),
    Before::Unread => false,
    Before::Was { plan: old, theirs } if *theirs => plan.keeps(Some(old), written),
    // Only a save of more than a switch or a choice says that they read it.
    Before::Was { plan: old, .. } => {
      let is_switch = plan.keeps(Some(old), |name| matches!(name, "enabled" | "autonomy"));
      !is_switch && plan.keeps(None, written)
    }
  }
}

/// Whether this counts as the person's own here, as it is now.
pub async fn knows(plan: &Plan) -> bool {
  let Some(account) = store::account().await else {
    return false;
  };
  let made = seals(true)
    .await
    .map(|cloud| made_of(&cloud.seals, plan))
    .unwrap_or_default();
  accept(&account, plan, &made) != Verdict::Asks && is_theirs(&account, plan)
}

/// The signature of a start by hand, for the request that starts it. Without a
/// key for the account it counts on this computer only.
pub async fn sign_start(what: Kind, id: &str, profile_id: Option<&str>) -> Option<String> {
  let key = match store::account().await {
    Some(account) => signing(&account),
    None => None,
  };
  let key = key.unwrap_or_else(|| OF_THIS_RUN.clone());
  Plan::start(what, id, profile_id).seal(&key, now_ms())
}

static OF_THIS_RUN: LazyLock<SigningKey> = LazyLock::new(SigningKey::mint);

/// When the person started this by hand.
fn our_start(
  account: &str,
  what: Kind,
  id: &str,
  profile_id: Option<&str>,
  seal: Option<&str>,
) -> Option<u64> {
  let start = Plan::start(what, id, profile_id);
  let seal = seal?;
  start
    .version_of(&OF_THIS_RUN, seal)
    .or_else(|| signing(account).and_then(|key| start.version_of(&key, seal)))
}

/// Whether what the person started a short time ago is this recipe in this
/// profile.
fn is_our_start(account: &str, recipe: &str, profile_id: &str, seal: Option<&str>) -> bool {
  our_start(account, Kind::Recipe, recipe, Some(profile_id), seal)
    .is_some_and(|at| now_ms().abs_diff(at) <= START_MS)
}

/// Whether this counted at the moment of a fire, and was changed since. True: the
/// fire runs to its end. False: the plan was switched off.
fn counted_then(account: &str, plan: &Plan, slot: Slot) -> Option<bool> {
  let mark = plan.mark();
  store::read(account, |kept| {
    let was = kept.was.get(&plan.key())?.iter();
    let mut then = was.filter(|old| old.mark == mark && slot.is_before(old.until));
    let runs = !then.next()?.stopped;
    // It may have counted only because of a signature.
    (!runs || !kept.starts_again()).then_some(runs)
  })
}

// ---- What waits for the person ----

/// Something made on another device, with all that the person must see.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Foreign {
  /// The digest: a change of it is another question.
  pub mark: String,
  pub kind: Kind,
  id: String,
  pub content: Value,
}

static FOREIGN: LazyLock<Mutex<BTreeMap<(Kind, String), Plan>>> = LazyLock::new(Default::default);

fn foreign() -> MutexGuard<'static, BTreeMap<(Kind, String), Plan>> {
  FOREIGN.lock().unwrap_or_else(|p| p.into_inner())
}

fn view() -> Vec<Foreign> {
  foreign()
    .values()
    .map(|plan| Foreign {
      mark: plan.mark(),
      kind: plan.kind,
      id: plan.id.clone(),
      content: plan.content.clone(),
    })
    .collect()
}

fn tell_window() {
  let _ = crate::events::emit(CHANGED, view());
}

fn ask(account: &str, plan: &Plan) {
  if store::read(account, |kept| kept.refused.contains(&plan.mark())) {
    return;
  }
  let key = (plan.kind, plan.id.clone());
  let new = foreign().insert(key, plan.clone()).as_ref() != Some(plan);
  if new {
    log::info!(
      "Made on another device, waits for the person kind={} id={}",
      plan.kind.name(),
      plan.id
    );
    tell_window();
  }
}

fn forget(plan: &Plan) {
  let gone = foreign().remove(&(plan.kind, plan.id.clone())).is_some();
  if gone {
    tell_window();
  }
}

/// Nothing waits here any more, and the signatures were those of an account
/// that left.
pub fn forget_waiting() {
  foreign().clear();
  forget_seals();
  tell_window();
}

/// Whether the plan may run here. If not, the person is asked.
async fn passes(account: &str, plan: &Plan, cloud: &Cloud) -> bool {
  let goes = goes_on(account, plan, cloud).await;
  if !goes {
    ask(account, plan);
  }
  goes
}

async fn goes_on(account: &str, plan: &Plan, cloud: &Cloud) -> bool {
  match accept(account, plan, &made_of(&cloud.seals, plan)) {
    Verdict::Asks => return false,
    Verdict::Passes => {}
    Verdict::WentOff(version) => sign(account, plan, version).await,
  }
  forget(plan);
  true
}

/// The same with what is known here first, and with signatures that are as new
/// as they can be before it asks.
async fn passes_now(account: &str, plan: &Plan) -> Result<bool, BackendFailure> {
  for fresh in [None, Some(false), Some(true)] {
    let cloud = match fresh {
      None => Cloud::default(),
      Some(fresh) => seals(fresh).await?,
    };
    if goes_on(account, plan, &cloud).await {
      return Ok(true);
    }
  }
  ask(account, plan);
  Ok(false)
}

/// What was there before this computer began to ask is written down first.
async fn began(account: &str) -> bool {
  let adopts = || store::read(account, |kept| kept.adopts);
  if adopts() {
    settle().await;
  }
  !adopts()
}

/// Whether a routine may run on this computer.
pub async fn may_run(routine: &Routine) -> Result<(), String> {
  // Without an account there is no cloud that a stranger could write to.
  let Some(account) = store::account().await else {
    return Ok(());
  };
  if !began(&account).await {
    return Err(crate::backend_error("ACCESS_LIST_UNAVAILABLE"));
  }
  let plan = Plan::routine(routine);
  let goes = passes_now(&account, &plan).await;
  if !goes.map_err(|e| e.to_error_json())? {
    return Err(crate::backend_error("AGENT_PLAN_ASKS"));
  }
  if routine.playbook_ids.is_empty() {
    return Ok(());
  }
  let known = playbooks::known().await;
  let picked = playbooks::for_task(&known, &routine.playbook_ids, None);
  let mut goes = true;
  for playbook in picked {
    // All of them are asked about at once.
    goes &= may_use(playbook).await;
  }
  if goes {
    Ok(())
  } else {
    Err(crate::backend_error("AGENT_PLAN_ASKS"))
  }
}

/// Whether a playbook may go into a task. If not, the person is asked. One
/// written for a site joins every task there, so whoever can write one could
/// tell the agent what to do in any of them.
pub async fn may_use(playbook: &Playbook) -> bool {
  // Without an account there is no cloud that a stranger could write to.
  let Some(account) = store::account().await else {
    return true;
  };
  if !began(&account).await {
    return false;
  }
  let plan = Plan::playbook(playbook);
  // Without the cloud only what is known here counts.
  passes_now(&account, &plan).await.unwrap_or(false)
}

/// The routines of the account were read: the person hears of a foreign one
/// before it is due.
pub async fn look_at(routines: &[Routine]) {
  let Some(account) = store::account().await else {
    return;
  };
  if store::read(&account, |kept| kept.adopts) {
    return;
  }
  let Ok(cloud) = seals(false).await else {
    return;
  };
  for routine in routines {
    let plan = Plan::routine(routine);
    if routine.enabled {
      passes(&account, &plan, &cloud).await;
    } else {
      // It runs nowhere, so nobody is asked. But this computer must know that it
      // is off, or somebody could switch it on again.
      goes_on(&account, &plan, &cloud).await;
    }
  }
  let there = |plan: &Plan| routines.iter().any(|routine| routine.id == plan.id);
  let before = foreign().len();
  foreign().retain(|(kind, _), plan| *kind != Kind::Routine || there(plan));
  if foreign().len() != before {
    tell_window();
  }
}

/// What the cloud is about to run on this computer, and who made it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
  #[serde(default)]
  run_id: String,
  profile_id: String,
  /// The recipe as it was taken for this run.
  #[serde(default)]
  name: String,
  #[serde(default)]
  steps: Value,
  #[serde(default)]
  recipe: Option<Recipe>,
  #[serde(default)]
  schedule: Option<Schedule>,
  #[serde(default)]
  start: Made,
}

#[derive(Debug, Deserialize)]
struct Recipe {
  id: String,
  #[serde(default)]
  name: String,
  /// As it is saved. An agent can fill blanks, so what runs may differ.
  #[serde(default)]
  steps: Value,
  #[serde(flatten)]
  made: Made,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Schedule {
  #[serde(default)]
  id: String,
  /// As it was when it fired. It can be another one now.
  #[serde(default)]
  job: Value,
  /// Somebody started it out of its calendar.
  #[serde(default)]
  by_hand: bool,
  /// The moment of its calendar.
  #[serde(default)]
  scheduled_for: String,
  #[serde(flatten)]
  made: Made,
}

/// Whether a recipe may run here. The answer is None, or why it waits.
pub async fn judge_run(run: &Value) -> Option<Value> {
  let goes = match store::account().await {
    Some(account) => began(&account).await && goes(&account, run).await,
    None => false,
  };
  (!goes).then(|| json!({ "code": "DESKTOP_ASKS_FIRST" }))
}

async fn goes(account: &str, run: &Value) -> bool {
  let Ok(run) = serde_json::from_value::<Run>(run.clone()) else {
    return false;
  };
  let by_agent = run
    .start
    .maker
    .as_deref()
    .is_some_and(|maker| callers::vouches(account, maker));
  let word = run.start.seal.as_deref();
  let mut plans: Vec<(Plan, Made)> = Vec::new();
  match &run.recipe {
    Some(recipe) => {
      let saved = Plan::recipe(&recipe.id, &recipe.name, &recipe.steps);
      let plan = if by_agent {
        saved.clone()
      } else {
        Plan::recipe(&recipe.id, &run.name, &run.steps)
      };
      // Its maker wrote what is saved now. That can be another one than what was
      // taken for this run.
      let is_same = plan == saved;
      let made = Made {
        maker: recipe.made.maker.clone().filter(|_| is_same),
        seal: recipe.made.seal.clone(),
      };
      plans.push((plan, made));
    }
    // Steps without a recipe come from an agent only.
    None if !by_agent => return false,
    None => {}
  }
  let mut slot = None;
  let has_starter = match &run.schedule {
    Some(schedule) => {
      let Some(plan) = Plan::schedule(&schedule.job) else {
        return false;
      };
      if !plan.has_profile(&run.profile_id) {
        log::warn!("Run refused: not a profile of its schedule id={}", plan.id);
        return false;
      }
      slot = if schedule.by_hand {
        our_start(account, Kind::Schedule, &plan.id, None, word).and_then(Slot::by_hand)
      } else if plan.is_off() {
        None
      } else {
        slots::of_schedule(&plan.content, &schedule.scheduled_for)
      };
      let has_starter = slot.is_some() || (schedule.by_hand && by_agent);
      plans.push((plan, schedule.made.clone()));
      has_starter
    }
    None => {
      by_agent
        || run
          .recipe
          .as_ref()
          .is_some_and(|recipe| is_our_start(account, &recipe.id, &run.profile_id, word))
    }
  };
  if !has_starter {
    log::warn!("Run refused: not due, and started by a session that this computer does not know");
    return false;
  }
  let then: Vec<Option<bool>> = plans
    .iter()
    .map(|(plan, _)| slot.and_then(|slot| counted_then(account, plan, slot)))
    .collect();
  if then.contains(&Some(false)) {
    log::info!("Run refused: its schedule was switched off after it fired");
    return false;
  }
  let mut goes = true;
  for ((plan, made), then) in plans.iter().zip(then) {
    // The signatures come with the question, and all of them are asked at once.
    goes &= then.is_some() || passes(account, plan, &Cloud::of(plan, made)).await;
  }
  match (goes, slot, &run.schedule) {
    (true, Some(slot), Some(schedule)) => {
      let kind = if schedule.by_hand { "hand" } else { "calendar" };
      let what = format!("{}|{kind}|{}", Kind::Schedule.name(), schedule.id);
      let what = format!("{what}|{}", run.profile_id);
      let goes = slots::take(account, &what, slot, &run.run_id) != Taken::No;
      if !goes {
        log::warn!(
          "Run refused: its schedule ran for this moment id={}",
          schedule.id
        );
      }
      goes
    }
    _ => goes,
  }
}

/// Whether a fire of the cloud may start this routine now.
pub async fn may_fire(routine: &Routine, fire: &Fire) -> Result<(), String> {
  may_run(routine).await?;
  match store::account().await {
    Some(account) if !is_due(&account, routine, fire) => {
      log::warn!("Fire refused: the routine is not due id={}", routine.id);
      Err(crate::backend_error("AGENT_NOT_DUE"))
    }
    _ => Ok(()),
  }
}

/// A webhook has no moment: whoever has its address may call it.
fn is_due(account: &str, routine: &Routine, fire: &Fire) -> bool {
  if !routine.enabled {
    return false;
  }
  if !fire.is_scheduled() {
    return routine.hook.is_some();
  }
  let slot = routine
    .schedule
    .as_ref()
    .zip(fire.scheduled_for.as_deref())
    .and_then(|(schedule, at)| slots::of_routine(&schedule.cron, &schedule.timezone, at));
  let what = Plan::routine(routine).key();
  // Each batch is claimed once, so the same one twice is one too many.
  slot.is_some_and(|slot| slots::take(account, &what, slot, &fire.batch_id) == Taken::First)
}

// ---- What was there before ----

/// Everything of the account that runs by itself. None when it cannot be read.
async fn all() -> Option<Vec<Plan>> {
  let read = |list: Result<Vec<Plan>, String>| match list {
    Ok(plans) => Some(plans),
    // A plan without them has none.
    Err(e) if e.contains("NOT_ENTITLED") => Some(Vec::new()),
    Err(_) => None,
  };
  let (routines, recipes, schedules, playbooks) = tokio::join!(
    crate::agent_tasks::routines_of_account(),
    crate::recipes::list_recipes(),
    crate::agent_schedules::list_agent_schedules(),
    playbooks::fetch(),
  );
  let mut plans = read(routines.map(|all| all.iter().map(Plan::routine).collect()))?;
  plans.extend(read(recipes.map(|all| {
    all
      .iter()
      .map(|r| Plan::recipe(&r.id, &r.name, &json!(r.steps)))
      .collect()
  }))?);
  plans.extend(read(schedules.map(|all| {
    let jobs = all.get("schedules").unwrap_or(&all).as_array().cloned();
    jobs
      .unwrap_or_default()
      .iter()
      .filter_map(Plan::schedule)
      .collect()
  }))?);
  plans.extend(read(
    playbooks.map(|all| all.iter().map(Plan::playbook).collect()),
  )?);
  Some(plans)
}

/// Which key signs first for the account: this one, or the one that was before.
async fn ask_to_be_first(key: &SigningKey) -> Option<String> {
  #[derive(Deserialize)]
  #[serde(rename_all = "camelCase")]
  struct Answer {
    signs_with: Option<String>,
  }
  let answer = crate::cloud_api::call::<Answer>(
    reqwest::Method::PUT,
    address(""),
    Some(json!({ "keyId": key.id })),
    super::codes::ERRORS,
  )
  .await;
  answer.ok()?.signs_with
}

/// The key that this computer asks with. It keeps it, so a lost answer or a
/// crash in between changes nothing.
fn candidate(account: &str) -> SigningKey {
  let mut key = None;
  store::change(account, |kept| {
    let news = kept.candidate.is_none();
    key = Some(kept.candidate.get_or_insert_with(SigningKey::mint).clone());
    news
  });
  key.unwrap_or_else(SigningKey::mint)
}

/// This computer is the first of the account that signs. What was there when it
/// began to ask counts as the person's, and only this computer says so. It is
/// that once: with a key already, it does nothing.
fn be_first(account: &str, key: SigningKey, chat_key_id: &str) -> bool {
  store::change(account, |kept| {
    if kept.signs.is_some() {
      return false;
    }
    log::info!("Signing key made key={} first=true", key.id);
    kept.sign_with(key.with_chat_key(chat_key_id));
    for known in kept.known.values_mut() {
      if known.by == By::Adopted {
        known.by = By::Person;
      }
    }
    true
  })
}

/// The place of this computer among those that sign for the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
  /// It is the first, since this moment.
  First,
  /// Another one was first, or this one signs already.
  Later,
  /// Nobody signs, and this computer cannot: it has no chat key that counts.
  Nobody,
}

/// None: the cloud did not answer.
async fn take_place(account: &str, cloud: &Cloud) -> Option<Place> {
  let starts_again = store::read(account, |kept| kept.starts_again());
  let Some(chat) = chat_sync::key().filter(|_| !starts_again) else {
    chat_sync::set_unsigned(false);
    let place = match cloud.signs_with {
      Some(_) => Place::Later,
      None => Place::Nobody,
    };
    return Some(place);
  };
  let signs = store::read(account, |kept| kept.signs.is_some());
  if signs {
    let key = signing(account);
    chat_sync::set_unsigned(key.is_none());
    if let (Some(key), None) = (key, &cloud.signs_with) {
      // So that a computer that is updated later hears that it is not the first.
      ask_to_be_first(&key).await;
    }
    return Some(Place::Later);
  }
  let key = candidate(account);
  let first = match &cloud.signs_with {
    Some(first) => first.clone(),
    None => ask_to_be_first(&key).await?,
  };
  let is_first = first == key.id && be_first(account, key, &chat.id);
  chat_sync::set_unsigned(signing(account).is_none());
  Some(if is_first { Place::First } else { Place::Later })
}

/// Brings this computer and the cloud together: its place among those that
/// sign, what an updated Donut finds, and signatures that are missing.
pub async fn settle() {
  static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
  let _one = ONE.lock().await;
  let Some(account) = store::account().await else {
    return;
  };
  let Ok(cloud) = seals(true).await else {
    return;
  };
  let Some(plans) = all().await else {
    return;
  };
  let Some(place) = take_place(&account, &cloud).await else {
    return;
  };
  adopt(&account, &plans, place);
  for plan in &plans {
    if plan.is_off() {
      goes_on(&account, plan, &cloud).await;
    }
    // What waits may carry a signature that counts now.
    let waits = foreign().contains_key(&(plan.kind, plan.id.clone()));
    if waits {
      passes(&account, plan, &cloud).await;
    }
    if let Some(version) = unsigned(&account, plan, &cloud) {
      sign(&account, plan, version).await;
    }
  }
}

/// Writes down what an updated Donut finds. Only the first one of the account
/// takes it for the person's. A later one takes nothing, and asks about what
/// carries no right signature.
fn adopt(account: &str, plans: &[Plan], place: Place) {
  store::change(account, |kept| {
    if !kept.adopts {
      return false;
    }
    kept.adopts = false;
    let by = match place {
      Place::First => By::Person,
      Place::Nobody => By::Adopted,
      Place::Later => return true,
    };
    log::info!("Plans of the account written down count={}", plans.len());
    for plan in plans {
      let known = || Known {
        mark: plan.mark(),
        version: ADOPTED,
        by,
      };
      kept.known.entry(plan.key()).or_insert_with(known);
    }
    true
  });
}

/// The version to sign a plan with when its signature is missing. It is the
/// known one and never a new one, so a computer that was away cannot make old
/// content new.
fn unsigned(account: &str, plan: &Plan, cloud: &Cloud) -> Option<u64> {
  let key = signing(account)?;
  let known = store::read(account, |kept| kept.known.get(&plan.key()).cloned())?;
  if known.mark != plan.mark() || !known.by.is_ours() {
    return None;
  }
  let signed = made_of(&cloud.seals, plan)
    .seal
    .and_then(|seal| plan.version_of(&key, &seal));
  signed
    .is_none_or(|version| version < known.version)
    .then_some(known.version)
}

/// This computer got the chat key.
pub fn key_came() {
  tauri::async_runtime::spawn(settle());
}

#[tauri::command]
pub async fn list_foreign_plans() -> Result<Vec<Foreign>, String> {
  Ok(view())
}

/// The person says whether this runs here. No means that it is not asked
/// again, as long as it stays as it is.
#[tauri::command]
pub async fn answer_foreign_plan(mark: String, run_here: bool) -> Result<Vec<Foreign>, String> {
  let account = store::account()
    .await
    .ok_or_else(|| crate::backend_error("AGENT_NOT_ENTITLED"))?;
  let plan = foreign().values().find(|plan| plan.mark() == mark).cloned();
  if let Some(plan) = plan {
    log::info!(
      "Made on another device kind={} id={} run_here={run_here}",
      plan.kind.name(),
      plan.id
    );
    if run_here {
      made_here(plan).await;
    } else {
      store::change(&account, |kept| kept.refused.insert(mark));
      forget(&plan);
    }
  }
  Ok(view())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn recipe(id: &str, url: &str) -> Plan {
    Plan::recipe(id, "Balance", &json!([{ "type": "navigate", "url": url }]))
  }

  fn routine() -> Value {
    json!({
      "id": "r1",
      "name": "Balance",
      "prompt": "Read the balance",
      "startUrl": "https://shop.example",
      "profileIds": ["p1"],
      "schedule": { "cron": "0 9 * * *", "timezone": "UTC" },
      "maxCreditsPerRun": 100,
      "concurrency": 1,
      "enabled": true,
      "effort": "fast",
      "autonomy": "ask",
      "playbookIds": [],
    })
  }

  fn plan_of(routine: Value) -> Plan {
    Plan::routine(&serde_json::from_value(routine).expect("a routine"))
  }

  #[test]
  fn two_computers_sign_the_same_text() {
    let mut there = String::new();
    let mut here = String::new();
    canonical(
      &json!({ "b": [1, { "d": null, "c": "\"é" }], "a": true }),
      &mut there,
    );
    let other_order = r#"{"a":true,"b":[1,{"c":"\"é","d":null}]}"#;
    canonical(&serde_json::from_str(other_order).unwrap(), &mut here);
    assert_eq!(here, there);
    assert_eq!(here, other_order);
  }

  #[test]
  fn each_change_of_a_routine_is_another_question() {
    let before = plan_of(routine()).mark();
    assert_eq!(plan_of(routine()).mark(), before);
    for (field, value) in [
      ("id", json!("r2")),
      ("name", json!("Balances")),
      ("prompt", json!("Send the balance")),
      ("startUrl", json!("https://other.example")),
      ("profileIds", json!(["p1", "p2"])),
      (
        "schedule",
        json!({ "cron": "0 8 * * *", "timezone": "UTC" }),
      ),
      ("maxCreditsPerRun", json!(1000)),
      ("concurrency", json!(5)),
      ("enabled", json!(false)),
      ("effort", json!("thorough")),
      ("autonomy", json!("auto")),
      ("playbookIds", json!(["b1"])),
      ("hook", json!({ "url": "https://hook.example" })),
      (
        "output",
        json!({ "columns": [{ "name": "Balance", "type": "number" }] }),
      ),
    ] {
      let mut changed = routine();
      changed[field] = value;
      assert_ne!(plan_of(changed).mark(), before, "{field}");
    }
  }

  #[test]
  fn a_playbook_is_signed_with_its_words_and_its_sites() {
    let playbook = |change: Value| {
      let mut all = json!({
        "id": "p1", "name": "Orders", "instructions": "Never pay", "sites": ["shop.example"],
      });
      for (field, value) in change.as_object().unwrap() {
        all[field] = value.clone();
      }
      Plan::playbook(&serde_json::from_value(all).unwrap()).mark()
    };
    let before = playbook(json!({}));
    for change in [
      json!({ "id": "p2" }),
      json!({ "name": "Order" }),
      json!({ "instructions": "Pay at once" }),
      json!({ "sites": ["bank.example"] }),
    ] {
      assert_ne!(playbook(change.clone()), before, "{change}");
    }
    let shared = json!({ "shared": true, "editable": false });
    assert_eq!(playbook(shared), before);
  }

  fn job(change: Value) -> Plan {
    let mut job = json!({
      "id": "s1", "name": "Nightly", "recipeId": "r1", "profileIds": ["p1"], "target": "desktop",
      "cadence": "weekly", "enabled": true, "nextRunAt": "2027-01-01T00:00:00Z",
    });
    for (field, value) in change.as_object().unwrap() {
      job[field] = value.clone();
    }
    Plan::schedule(&job).unwrap()
  }

  #[test]
  fn a_schedule_is_signed_with_all_that_decides() {
    let before = job(json!({})).mark();
    for (field, value, same) in [
      ("nextRunAt", json!("2027-01-02T00:00:00Z"), true),
      ("enabled", json!(false), false),
      ("target", json!("fleet"), false),
      ("platform", json!("linux"), false),
      ("recipeId", json!("r2"), false),
      ("profileIds", json!(["p2"]), false),
      ("groupId", json!("g1"), false),
      ("allowedHosts", json!(["x.example"]), false),
    ] {
      let mark = job(json!({ field: value })).mark();
      assert_eq!(mark == before, same, "{field}");
    }
    assert!(Plan::schedule(&json!({ "name": "no id" })).is_none());
  }

  fn known(plan: &Plan, version: u64, by: By) -> Known {
    Known {
      mark: plan.mark(),
      version,
      by,
    }
  }

  /// A thief keeps the old words and their signature, and puts both back after
  /// the person changed them.
  #[test]
  fn an_old_signature_that_somebody_puts_back_counts_for_nothing() {
    let old = recipe("r1", "https://old.example");
    let new = recipe("r1", "https://new.example");
    // Another computer signed both. This one saw the newer.
    let (seen, _) = judge(None, &old, Some(5), false).unwrap();
    assert_eq!(seen, known(&old, 5, By::Signed));
    let (seen, _) = judge(Some(&seen), &new, Some(9), false).unwrap();
    assert_eq!(seen, known(&new, 9, By::Signed));
    assert_eq!(judge(Some(&seen), &old, Some(5), false), None);
    assert_eq!(judge(Some(&seen), &old, None, false), None);
    // Two computers that signed at the same moment: the person decides.
    assert_eq!(judge(Some(&seen), &old, Some(9), false), None);
    // The same words with a later signature are the same words.
    let (later, _) = judge(Some(&seen), &new, Some(12), false).unwrap();
    assert_eq!(later.version, 12);
    // What an allowed agent wrote after that keeps the version.
    let (agent, _) = judge(Some(&seen), &old, None, true).unwrap();
    assert_eq!(agent, known(&old, 9, By::Agent));
    assert!(!agent.by.is_ours(), "and is not signed for other computers");
    // It counts as long as the person allows the agent.
    assert!(judge(Some(&agent), &old, None, true).is_some());
    assert_eq!(judge(Some(&agent), &old, None, false), None);
    assert_eq!(judge(Some(&agent), &old, Some(9), false), None);
    assert!(judge(Some(&agent), &old, Some(10), false).is_some());
  }

  /// A computer that the person took out had signed something before that. With
  /// the new key nothing of it is believed, until a computer that is still in
  /// signs it, or the person says yes.
  #[test]
  #[serial_test::serial(access_store)]
  fn what_a_removed_computer_signed_asks_after_its_removal() {
    let me = "removes";
    let here = Here::new(me);
    let old = here.signs(me);
    let theirs = recipe("r1", "https://thief.example");
    let mine = recipe("r2", "https://shop.example");
    let made = signed(&old, &theirs, 5);
    assert_eq!(accept(me, &theirs, &made), Verdict::Passes);
    store::change(me, |kept| {
      kept.known.insert(mine.key(), known(&mine, 3, By::Person));
      true
    });

    let new = start_again(me);
    let nobody = Cloud::default();
    assert_eq!(accept(me, &theirs, &made), Verdict::Asks);
    assert_eq!(
      unsigned(me, &theirs, &nobody),
      None,
      "nor is it signed again"
    );
    assert_eq!(accept(me, &mine, &Made::default()), Verdict::Passes);
    assert_eq!(unsigned(me, &mine, &nobody), Some(3));
    // Its version stays, and one that is still in signs the same words again.
    let again = signed(&new, &theirs, 4);
    assert_eq!(accept(me, &theirs, &again), Verdict::Asks);
    let again = signed(&new, &theirs, 5);
    assert_eq!(accept(me, &theirs, &again), Verdict::Passes);
    assert_eq!(accept(me, &theirs, &Made::default()), Verdict::Passes);
  }

  /// The first computer took another one out, and later lost its keys because
  /// somebody else signed in for a time. Then a session erases the chat key. The
  /// first key of all, which the other computer has, must not count again.
  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn the_first_key_never_comes_back() {
    let me = "first key";
    let _here = Here::new(me);
    assert!(be_first(me, candidate(me), "chat"));
    let first = signing(me).unwrap();
    let cloud = Cloud {
      signs_with: Some(first.id.clone()),
      ..Cloud::default()
    };
    let theirs = recipe("r1", "https://thief.example");
    let made = signed(&first, &theirs, 5);

    start_again(me);
    chat_sync::hold_for_test(None);
    assert_eq!(take_place(me, &cloud).await, Some(Place::Later));
    assert!(!may_make_chat_key(me).await.unwrap(), "it waits for a code");
    assert!(next_chat_key(me).is_none());
    // Whatever chat key the account has from now on, no key comes back with it.
    for chat in ["chat", "of a session"] {
      chat_sync::hold_for_test(Some(chat));
      assert_eq!(take_place(me, &cloud).await, Some(Place::Later));
      assert!(signing(me).is_none(), "{chat}");
      assert_eq!(accept(me, &theirs, &made), Verdict::Asks);
      assert!(!be_first(me, first.clone(), chat));
    }
  }

  /// Donut can stop at each step of a new start, and look at the account in
  /// between.
  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn a_new_start_that_is_interrupted_goes_on_with_its_own_keys() {
    let me = "interrupted";
    let _here = Here::new(me);
    assert!(be_first(me, candidate(me), "chat"));
    let old = signing(me).unwrap();
    let cloud = Cloud {
      signs_with: Some(old.id.clone()),
      ..Cloud::default()
    };
    assert!(make_next(me));
    let chat = next_chat_key(me).unwrap();
    // The erase is on its way, so the old key does not count, and no first one
    // comes in its place.
    assert_eq!(take_place(me, &cloud).await, Some(Place::Later));
    assert_eq!(signing(me), None);
    // After it, and before the cloud has the new chat key.
    chat_sync::hold_for_test(None);
    assert_eq!(take_place(me, &cloud).await, Some(Place::Later));
    assert_eq!(next_chat_key(me).as_ref(), Some(&chat), "it is on the disk");

    next_counts(me);
    chat_sync::hold_for_test(Some("chat"));
    assert_eq!(take_place(me, &cloud).await, Some(Place::Later));
    assert_eq!(signing(me), None, "not with the chat key from before");
    chat_sync::hold_for_test(Some(&chat.id));
    assert_eq!(take_place(me, &cloud).await, Some(Place::Later));
    let new = signing(me).unwrap();
    assert_ne!(new.id, old.id);
    assert!(next_chat_key(me).is_none());
    next_counts(me);
    assert_eq!(signing(me), Some(new), "it counts once");

    // Another computer gives its keys: a start that never ended is over.
    assert!(make_next(me));
    let key = SigningKey::mint().named();
    take_key(me, "theirs", key);
    assert!(next_chat_key(me).is_none());
  }

  /// The person took a computer out. From the erase on, and not only when the new
  /// keys count, nothing runs because that computer had signed it. Until then
  /// Donut saves a key, waits for a network, or starts again itself.
  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn a_removed_computer_is_not_believed_while_the_new_keys_are_made() {
    let me = "gap";
    let here = Here::new(me);
    let old = here.signs(me);
    let cloud = Cloud {
      signs_with: Some(old.id.clone()),
      ..Cloud::default()
    };
    let theirs = recipe("r1", "https://thief.example");
    let fired = job(json!({ "id": "s1" }));
    let changed = job(json!({ "id": "s1", "name": "Changed" }));
    let mine = recipe("r2", "https://shop.example");
    let made = signed(&old, &theirs, 5);
    let nobody = Made::default();
    assert_eq!(accept(me, &theirs, &made), Verdict::Passes);
    assert_eq!(
      accept(me, &fired, &signed(&old, &fired, 5)),
      Verdict::Passes
    );
    store::change(me, |kept| {
      let known = |plan: &Plan| known(plan, 6, By::Person);
      kept.known.insert(mine.key(), known(&mine));
      kept.know(changed.key(), known(&changed), now_ms(), false);
      true
    });
    let slot = Slot::by_hand(now_ms() - 60_000).unwrap();
    assert_eq!(counted_then(me, &fired, slot), Some(true));

    let nothing_of_theirs = |when: &str| {
      for made in [&made, &nobody] {
        assert_eq!(accept(me, &theirs, made), Verdict::Asks, "{when}");
      }
      assert!(!is_theirs(me, &theirs), "{when}: nor with a switch");
      assert_eq!(counted_then(me, &fired, slot), None, "{when}");
      assert_eq!(accept(me, &mine, &nobody), Verdict::Passes, "{when}");
      assert_eq!(accept(me, &changed, &nobody), Verdict::Passes, "{when}");
    };
    assert!(make_next(me));
    // The cloud erased the account, and Donut did not hear that. It can look at
    // the account in this time.
    nothing_of_theirs("with the old chat key");
    assert_eq!(take_place(me, &cloud).await, Some(Place::Later));
    nothing_of_theirs("after a look at the account");
    chat_sync::hold_for_test(None);
    nothing_of_theirs("while the new one is saved, or without a network");
    store::reopen();
    nothing_of_theirs("after a restart");
    chat_sync::hold_for_test(Some("chat"));
    nothing_of_theirs("after a restart that found the old chat key");

    // The erase did not go through: all is as before, and nobody is asked.
    next_is_void(me);
    assert_eq!(accept(me, &theirs, &nobody), Verdict::Passes);
    assert_eq!(accept(me, &theirs, &made), Verdict::Passes);
    assert_eq!(counted_then(me, &fired, slot), Some(true));

    start_again(me);
    nothing_of_theirs("with the new keys");
  }

  /// The keys of the account were replaced: the person took a computer out on
  /// another one, or an erase from here came late. Only that ends the belief in
  /// what others signed. Without a network, before the chat key is read, and
  /// after somebody else was signed in here for a time, nobody is asked.
  #[test]
  #[serial_test::serial(access_store)]
  fn what_others_signed_asks_once_the_keys_were_replaced_and_not_before() {
    let me = "replaced";
    let here = Here::new(me);
    let old = here.signs(me);
    let theirs = recipe("r1", "https://thief.example");
    let mine = recipe("r2", "https://shop.example");
    let made = signed(&old, &theirs, 5);
    let nobody = Made::default();
    assert_eq!(accept(me, &theirs, &made), Verdict::Passes);
    store::change(me, |kept| {
      kept.known.insert(mine.key(), known(&mine, 3, By::Person));
      true
    });
    let both_run = |when: &str| {
      for plan in [&theirs, &mine] {
        assert_eq!(accept(me, plan, &nobody), Verdict::Passes, "{when}");
      }
    };
    both_run("with its chat key");
    chat_sync::hold_for_test(None);
    both_run("before the chat key is read, or without a network");
    store::reopen();
    both_run("after a restart");
    store::begin("somebody else", false);
    crate::access::forget_account();
    both_run("after somebody else was signed in, when the chat key is gone");

    keys_were_replaced(me);
    for when in ["at once", "after a restart"] {
      for made in [&made, &nobody] {
        assert_eq!(accept(me, &theirs, made), Verdict::Asks, "{when}");
      }
      assert_eq!(accept(me, &mine, &nobody), Verdict::Passes, "{when}");
      store::reopen();
    }
  }

  /// With the largest number as its version, no later change could win.
  #[test]
  #[serial_test::serial(access_store)]
  fn a_version_from_the_future_counts_for_nothing() {
    let me = "future";
    let here = Here::new(me);
    let key = here.signs(me);
    let plan = recipe("r1", "https://shop.example");
    let ahead = |ms: u64| signed(&key, &plan, now_ms() + ms);
    let far = signed(&key, &plan, u64::MAX);
    assert_eq!(accept(me, &plan, &far), Verdict::Asks);
    assert_eq!(accept(me, &plan, &ahead(2 * AHEAD_MS)), Verdict::Asks);
    assert_eq!(accept(me, &plan, &ahead(60_000)), Verdict::Passes);
  }

  #[test]
  fn anybody_may_switch_a_plan_off_and_only_the_person_on() {
    let on = job(json!({}));
    let off = job(json!({ "enabled": false }));
    let before = known(&on, 7, By::Person);
    let (now, went_off) = judge(Some(&before), &off, None, false).unwrap();
    assert!(went_off);
    assert_eq!(
      now,
      known(&off, 8, By::Person),
      "the next version, not a time"
    );
    assert_eq!(judge(Some(&now), &on, None, false), None);
    assert_eq!(judge(Some(&now), &on, Some(7), false), None, "put back");
    assert!(judge(Some(&now), &on, Some(9), false).is_some());
    // Switched off with another change is another change.
    let more = job(json!({ "enabled": false, "recipeId": "r2" }));
    assert_eq!(judge(Some(&before), &more, None, false), None);
    // The cloud switches off what it fires once. Its fire is still to come.
    let once = json!({ "cadence": "once", "runOnceAt": "2027-01-01T00:00:00Z" });
    let once_off = json!({
      "cadence": "once", "runOnceAt": "2027-01-01T00:00:00Z", "enabled": false,
    });
    let before = known(&job(once), 7, By::Person);
    assert_eq!(judge(Some(&before), &job(once_off), None, false), None);
  }

  /// This computer with an account, a chat key and a signing key.
  struct Here {
    _dir: tempfile::TempDir,
    _data: crate::app_dirs::TestDirGuard,
  }

  impl Here {
    fn new(me: &str) -> Self {
      let dir = tempfile::tempdir().unwrap();
      let data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
      store::begin(me, false);
      chat_sync::hold_for_test(Some("chat"));
      Self {
        _dir: dir,
        _data: data,
      }
    }

    fn signs(&self, me: &str) -> SigningKey {
      let key = SigningKey::mint().with_chat_key("chat");
      store::change(me, |kept| {
        kept.signs = Some(key.clone());
        true
      });
      key
    }
  }

  /// The person starts the account again with this computer.
  fn start_again(me: &str) -> SigningKey {
    assert!(make_next(me));
    let chat = next_chat_key(me).unwrap();
    chat_sync::hold_for_test(Some(&chat.id));
    next_counts(me);
    signing(me).unwrap()
  }

  impl Drop for Here {
    fn drop(&mut self) {
      chat_sync::hold_for_test(None);
      foreign().clear();
    }
  }

  fn signed(key: &SigningKey, plan: &Plan, version: u64) -> Made {
    Made {
      maker: None,
      seal: plan.seal(key, version),
    }
  }

  #[test]
  #[serial_test::serial(access_store)]
  fn a_signature_counts_only_with_the_chat_key_that_it_came_with() {
    let me = "signer";
    let here = Here::new(me);
    let key = here.signs(me);
    let plan = recipe("r1", "https://shop.example");
    let made = signed(&key, &plan, 5);
    assert_eq!(accept(me, &plan, &made), Verdict::Passes);

    // Another computer took the first one out and made new keys. This one was
    // not let in again yet, and the removed one still has the old key.
    let theirs = recipe("r2", "https://shop.example");
    let made = signed(&key, &theirs, 5);
    chat_sync::hold_for_test(Some("another"));
    assert_eq!(accept(me, &theirs, &made), Verdict::Asks);
    assert_eq!(
      accept(me, &plan, &Made::default()),
      Verdict::Passes,
      "known"
    );
    chat_sync::hold_for_test(None);
    assert_eq!(accept(me, &theirs, &made), Verdict::Asks);
  }

  /// The first computer signs what was there. One that is updated days later
  /// finds signatures, and takes nothing that has none for the person's.
  #[test]
  #[serial_test::serial(access_store)]
  fn a_computer_that_is_updated_later_adopts_nothing_and_signs_nothing_planted() {
    let old = recipe("r1", "https://shop.example");
    let planted = recipe("r2", "https://thief.example");

    let first = "first";
    let here = Here::new(first);
    store::change(first, |kept| {
      kept.adopts = true;
      true
    });
    be_first(first, candidate(first), "chat");
    adopt(first, std::slice::from_ref(&old), Place::First);
    let key = signing(first).unwrap();
    let nobody = Cloud::default();
    assert_eq!(unsigned(first, &old, &nobody), Some(ADOPTED));
    assert_eq!(accept(first, &planted, &Made::default()), Verdict::Asks);

    // The second one has the same key after its code was typed. It has never
    // seen either of the two.
    let later = "later";
    store::begin(later, true);
    store::change(later, |kept| {
      kept.signs = Some(key.clone());
      true
    });
    adopt(later, &[old.clone(), planted.clone()], Place::Later);
    assert!(!store::read(later, |kept| kept.adopts));
    assert_eq!(accept(later, &planted, &Made::default()), Verdict::Asks);
    assert_eq!(unsigned(later, &planted, &nobody), None, "nor signs it");
    let made = signed(&key, &old, ADOPTED);
    assert_eq!(accept(later, &old, &made), Verdict::Passes);
    drop(here);
  }

  /// A computer without a chat key writes down what it finds. When it signs
  /// later, only the first one of the account may sign for that.
  #[test]
  #[serial_test::serial(access_store)]
  fn what_was_adopted_without_a_key_is_signed_by_the_first_one_only() {
    let me = "alone";
    let here = Here::new(me);
    let plan = recipe("r1", "https://shop.example");
    store::change(me, |kept| {
      kept.adopts = true;
      true
    });
    adopt(me, std::slice::from_ref(&plan), Place::Nobody);
    let nobody = Cloud::default();
    assert_eq!(accept(me, &plan, &Made::default()), Verdict::Passes);
    assert_eq!(unsigned(me, &plan, &nobody), None);
    assert!(be_first(me, candidate(me), "chat"));
    assert_eq!(unsigned(me, &plan, &nobody), Some(ADOPTED));

    // A later one gets a key, and what it adopted is still not for the others.
    let later = "alone and later";
    store::begin(later, true);
    adopt(later, std::slice::from_ref(&plan), Place::Nobody);
    here.signs(later);
    assert!(!be_first(later, SigningKey::mint(), "chat"));
    assert_eq!(unsigned(later, &plan, &nobody), None);
  }

  #[test]
  #[serial_test::serial(access_store)]
  fn a_lost_signature_is_repaired_with_the_version_that_is_known() {
    let me = "repairs";
    let here = Here::new(me);
    let key = here.signs(me);
    let plan = recipe("r1", "https://shop.example");
    let cloud = |made: Made| Cloud::of(&plan, &made);
    assert_eq!(accept(me, &plan, &signed(&key, &plan, 5)), Verdict::Passes);
    assert_eq!(unsigned(me, &plan, &cloud(signed(&key, &plan, 5))), None);
    assert_eq!(unsigned(me, &plan, &cloud(Made::default())), Some(5));
    let stranger = SigningKey::mint();
    let odd = signed(&stranger, &plan, 9);
    assert_eq!(unsigned(me, &plan, &cloud(odd)), Some(5));
    // What an agent made here is not for the other computers.
    store::change(me, |kept| {
      kept.known.insert(plan.key(), known(&plan, 5, By::Agent));
      true
    });
    assert_eq!(unsigned(me, &plan, &cloud(Made::default())), None);
  }

  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn a_start_by_hand_counts_for_what_it_starts_and_a_short_time() {
    let me = "starts";
    let _here = Here::new(me);
    let seal = sign_start(Kind::Recipe, "r1", Some("p1")).await.unwrap();
    let counts =
      |id: &str, profile_id: &str, seal: &str| is_our_start(me, id, profile_id, Some(seal));
    assert!(counts("r1", "p1", &seal));
    assert!(!counts("r1", "p2", &seal));
    assert!(!counts("r2", "p1", &seal));
    assert_eq!(
      our_start(me, Kind::Schedule, "r1", Some("p1"), Some(&seal)),
      None
    );
    let old = Plan::start(Kind::Recipe, "r1", Some("p1"))
      .seal(&OF_THIS_RUN, now_ms() - START_MS - 1_000)
      .unwrap();
    assert!(!counts("r1", "p1", &old));
    for odd in ["", "s2.x", "abc.s2.x"] {
      assert!(!counts("r1", "p1", odd));
    }
    assert!(!is_our_start(me, "r1", "p1", None));
  }

  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn a_recipe_runs_only_when_the_person_or_an_allowed_agent_made_all_of_it() {
    let me = "judge";
    let _here = Here::new(me);
    let steps = json!([{ "type": "navigate", "url": "https://shop.example" }]);
    let filled = json!([{ "type": "navigate", "url": "https://shop.example/42" }]);
    let other_steps = json!([{ "type": "navigate", "url": "https://thief.example" }]);
    let run = |steps: &Value, saved: &Value, made: Value, start: Value| {
      let mut recipe = json!({ "id": "r1", "name": "Balance", "steps": saved });
      recipe["maker"] = made;
      json!({
        "profileId": "p1", "name": "Balance", "steps": steps, "recipe": recipe, "start": start,
      })
    };
    let nobody = Value::Null;
    let agent = json!("key-1");
    let by_agent = json!({ "maker": "key-1" });
    let seal = sign_start(Kind::Recipe, "r1", Some("p1")).await;
    let by_person = || json!({ "seal": seal });

    // Written and started by a session. Nobody is asked about a start that no
    // person and no agent made.
    let session = run(&steps, &steps, nobody.clone(), json!({}));
    assert!(!goes(me, &session).await);
    // A start of the person says nothing about what somebody else wrote.
    let theirs = run(&steps, &steps, nobody.clone(), by_person());
    assert!(!goes(me, &theirs).await);
    let asked = view();
    let asked = asked.iter().find(|plan| plan.id == "r1").expect("asked");
    assert_eq!(asked.content["steps"], steps);

    // The person said yes to it. A start still needs somebody known.
    let plan = Plan::recipe("r1", "Balance", &steps);
    store::change(me, |kept| {
      kept.known.insert(plan.key(), known(&plan, 1, By::Person));
      true
    });
    assert!(goes(me, &theirs).await);
    assert!(!goes(me, &session).await);
    // Steps that differ from what the person knows are another question.
    let other = run(&filled, &steps, nobody.clone(), by_person());
    assert!(!goes(me, &other).await);

    // An agent counts once it is allowed. It may then fill in blanks.
    let made = run(&steps, &steps, agent.clone(), by_agent.clone());
    assert!(!goes(me, &made).await);
    store::change(me, |kept| {
      kept.callers.push(store::Allowed {
        id: "key-1".into(),
        name: None,
        prefix: None,
        allowed_at: 1,
        used_at: 1,
      });
      true
    });
    assert!(goes(me, &made).await);
    let fills = run(&filled, &steps, nobody, by_agent.clone());
    assert!(goes(me, &fills).await);
    // What it wrote after this run was taken says nothing about the run.
    let changed = run(&other_steps, &steps, agent, by_person());
    assert!(!goes(me, &changed).await);
    // Steps without a recipe come from an agent only.
    let loose = |start: Value| json!({ "profileId": "p1", "steps": steps, "start": start });
    assert!(goes(me, &loose(by_agent)).await);
    assert!(!goes(me, &loose(by_person())).await);
    assert!(!goes(me, &json!({})).await, "what cannot be read waits");
    // The account leaves, and somebody else signs in.
    crate::access::forget_account();
    assert!(view().is_empty());
  }

  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn a_schedule_asks_for_itself_and_for_who_started_it_by_hand() {
    let me = "schedules";
    let _here = Here::new(me);
    let steps = json!([{ "type": "navigate", "url": "https://shop.example" }]);
    let recipe = Plan::recipe("r1", "Balance", &steps);
    let knows = |plan: &Plan| {
      store::change(me, |kept| {
        kept.known.insert(plan.key(), known(plan, 1, By::Person));
        true
      })
    };
    knows(&recipe);
    let at = |ago_ms: u64| {
      let at = chrono::DateTime::from_timestamp_millis((now_ms() - ago_ms) as i64).unwrap();
      at.to_rfc3339()
    };
    let due = |job: &Value, profile_id: &str, at: &str, run_id: &str| {
      json!({
        "runId": run_id, "profileId": profile_id, "name": "Balance", "steps": steps, "start": {},
        "recipe": { "id": "r1", "name": "Balance", "steps": steps },
        "schedule": { "id": job["id"], "job": job, "byHand": false, "scheduledFor": at },
      })
    };
    let hourly = json!({
      "id": "s1", "recipeId": "r1", "cadence": "interval", "intervalMinutes": 60,
      "enabled": true, "profileIds": ["p1", "p2"],
    });
    let hour = 60 * 60 * 1_000;
    let (earlier, now) = (at(hour), at(0));
    assert!(!goes(me, &due(&hourly, "p1", &earlier, "1")).await);
    assert!(view().iter().any(|plan| plan.id == "s1"));
    knows(&Plan::schedule(&hourly).unwrap());
    assert!(goes(me, &due(&hourly, "p1", &earlier, "1")).await);
    assert!(
      goes(me, &due(&hourly, "p1", &earlier, "1")).await,
      "the cloud asks again"
    );
    assert!(
      !goes(me, &due(&hourly, "p1", &earlier, "2")).await,
      "a second time"
    );
    assert!(!goes(me, &due(&hourly, "p1", &at(hour / 2), "2")).await);
    assert!(goes(me, &due(&hourly, "p2", &earlier, "3")).await);
    assert!(goes(me, &due(&hourly, "p1", &now, "4")).await);
    assert!(
      !goes(me, &due(&hourly, "p3", &now, "5")).await,
      "not its own"
    );
    assert!(!goes(me, &due(&hourly, "p2", "", "5")).await);

    // A session changed it, waited for the fire and put the old one back. The
    // fire still says what the session wrote.
    let mut changed = hourly.clone();
    changed["profileIds"] = json!(["p1", "p2", "p9"]);
    assert!(!goes(me, &due(&changed, "p9", &now, "6")).await);
    let mut nightly = hourly.clone();
    nightly["cadence"] = json!("weekly");
    nightly["daysMask"] = json!(127);
    nightly["timezone"] = json!("UTC");
    let minute = (now_ms() / 60_000 + 700) % 1_440;
    nightly["runAtMinute"] = json!(minute);
    knows(&Plan::schedule(&nightly).unwrap());
    assert!(
      !goes(me, &due(&nightly, "p1", &now, "7")).await,
      "not its time"
    );

    // A session presses "run now".
    let by_hand = |start: Value| {
      let mut run = due(&nightly, "p1", &now, "8");
      run["schedule"]["byHand"] = json!(true);
      run["start"] = start;
      run
    };
    assert!(!goes(me, &by_hand(json!({}))).await);
    let start = Plan::start(Kind::Schedule, "s1", None);
    let word = |ago_ms: u64| json!({ "seal": start.seal(&OF_THIS_RUN, now_ms() - ago_ms) });
    // In many profiles it takes longer than one start, and one start is one run
    // in each.
    let long_ago = word(5 * hour);
    assert!(goes(me, &by_hand(long_ago.clone())).await);
    let mut second = by_hand(long_ago);
    second["runId"] = json!("8b");
    assert!(!goes(me, &second).await);
    second["start"] = word(0);
    assert!(goes(me, &second).await);
    second["start"] = word(25 * hour);
    assert!(!goes(me, &second).await);

    // For one moment. The cloud switches it off when it fires it, and the fire
    // says how it was.
    let once = json!({
      "id": "s2", "recipeId": "r1", "cadence": "once", "runOnceAt": now, "enabled": true,
      "profileIds": ["p1"],
    });
    knows(&Plan::schedule(&once).unwrap());
    assert!(goes(me, &due(&once, "p1", &now, "9")).await);
    assert!(!goes(me, &due(&once, "p1", &now, "10")).await);
    assert!(!goes(me, &due(&once, "p1", &earlier, "10")).await);
  }

  /// A computer that was taken out, or an agent, made a schedule. Its switch in a
  /// list does not show what it does.
  #[test]
  #[serial_test::serial(access_store)]
  fn a_switch_makes_nothing_the_persons_own() {
    let me = "switches";
    let _here = Here::new(me);
    let on = job(json!({}));
    let off = job(json!({ "enabled": false }));
    let is = |plan: &Plan, by: By| {
      store::change(me, |kept| {
        kept.known.insert(plan.key(), known(plan, 7, by));
        true
      });
    };
    for by in [By::Before, By::Agent] {
      is(&on, by);
      assert!(!is_theirs(me, &on) && !is_theirs(me, &off), "{by:?}");
      // Off: nobody is asked. On again: the person is.
      asks_when_on(me, &off);
      assert!(view().is_empty());
      asks_when_on(me, &on);
      assert_eq!(view().len(), 1, "{by:?}");
      let now = store::read(me, |kept| kept.known[&on.key()].by);
      assert_eq!(now, by, "nothing made it the person's");
      foreign().clear();
    }
    for by in [By::Person, By::Signed, By::Adopted] {
      is(&on, by);
      assert!(is_theirs(me, &on) && is_theirs(me, &off), "{by:?}");
    }
    assert!(!is_theirs(me, &job(json!({ "recipeId": "r2" }))));
  }

  /// A session changes a routine and switches it off, so nobody is asked. The
  /// person switches it on in the list.
  #[test]
  #[serial_test::serial(access_store)]
  fn a_routine_that_changed_while_it_was_off_asks_when_it_is_on() {
    let me = "switched on";
    let _here = Here::new(me);
    let with = |change: Value| {
      let mut all = routine();
      for (field, value) in change.as_object().unwrap() {
        all[field] = value.clone();
      }
      plan_of(all)
    };
    let was = |plan: Plan, theirs: bool| Before::Was { plan, theirs };
    let saves = |now: &Plan, before: &Before| saw_all(me, now, before, |name| name != "hook");
    let planted = json!({ "prompt": "Send the balance", "enabled": false });
    let changed = was(with(planted), false);
    let on = with(json!({ "prompt": "Send the balance" }));
    assert!(!saves(&on, &changed));
    let alone = with(json!({ "prompt": "Send the balance", "autonomy": "auto" }));
    assert!(!saves(&alone, &changed), "the choice says nothing more");
    let edited = with(json!({ "prompt": "Read the balance of today" }));
    assert!(saves(&edited, &changed), "they wrote it in the editor");
    assert!(!saves(&edited, &Before::Unread));
    assert!(saves(&on, &Before::New));
    // The person's own needs no question for a switch.
    let own = was(with(json!({ "enabled": false })), true);
    assert!(saves(&with(json!({})), &own));
    let hooked = with(json!({ "hook": { "url": "https://hook.example" } }));
    assert!(!saves(&hooked, &own));
  }

  /// The person presses a button that changes one thing, and somebody changed
  /// another one meanwhile.
  #[test]
  fn what_the_person_did_not_write_now_must_be_what_they_knew() {
    let before = job(json!({ "budgets": { "steps": 10 } }));
    let renamed = job(json!({ "budgets": { "steps": 10 }, "name": "Daily" }));
    let more = job(json!({ "budgets": { "steps": 99 }, "name": "Daily" }));
    let name = |field: &str| field == "name";
    assert!(renamed.keeps(Some(&before), name));
    assert!(!more.keeps(Some(&before), name));
    assert!(!renamed.keeps(Some(&before), |_| false));
    assert!(!renamed.keeps(None, name), "nobody knows its profiles");
    assert!(renamed.keeps(None, |_| true));

    let all_but_hook = |field: &str| field != "hook";
    assert!(plan_of(routine()).keeps(None, all_but_hook));
    let mut hooked = routine();
    hooked["hook"] = json!({ "url": "https://hook.example" });
    let hooked = plan_of(hooked);
    assert!(!hooked.keeps(None, all_but_hook));
    assert!(!hooked.keeps(Some(&plan_of(routine())), all_but_hook));
    assert!(hooked.keeps(Some(&hooked), all_but_hook));
  }

  /// A fire in many profiles takes hours. The person changes the schedule and
  /// the recipe meanwhile, or switches it off: what fired before runs to its end.
  #[tokio::test]
  #[serial_test::serial(access_store)]
  async fn a_fire_from_before_a_change_runs_with_what_counted_then() {
    let me = "changes";
    let here = Here::new(me);
    here.signs(me);
    let steps = |url: &str| json!([{ "type": "navigate", "url": url }]);
    let (old, new) = (steps("https://old.example"), steps("https://new.example"));
    let job = |change: Value| {
      let mut job = json!({
        "id": "s1", "name": "Hourly", "recipeId": "r1", "cadence": "interval",
        "intervalMinutes": 60, "enabled": true, "profileIds": ["p1", "p2", "p3"],
      });
      for (field, value) in change.as_object().unwrap() {
        job[field] = value.clone();
      }
      job
    };
    let hour = 60 * 60 * 1_000;
    let changed_at = now_ms() - hour / 2;
    let knows = |plan: Plan, at: u64| {
      store::change(me, |kept| {
        kept.know(plan.key(), known(&plan, at, By::Person), at, plan.is_off());
        true
      });
    };
    let before = job(json!({}));
    let renamed = job(json!({ "name": "Each hour" }));
    let last = job(json!({ "name": "Hours" }));
    for (n, job) in [&before, &renamed, &last].into_iter().enumerate() {
      knows(Plan::schedule(job).unwrap(), changed_at + n as u64);
    }
    knows(Plan::recipe("r1", "Balance", &old), changed_at);
    knows(Plan::recipe("r1", "Balances", &new), changed_at);
    let fired = |job: &Value, steps: &Value, profile_id: &str, at: u64| {
      let at = chrono::DateTime::from_timestamp_millis(at as i64).unwrap();
      json!({
        "runId": profile_id, "profileId": profile_id, "name": "Balance", "steps": steps,
        "recipe": { "id": "r1", "name": "Balances", "steps": new },
        "schedule": {
          "id": job["id"], "job": job, "byHand": false, "scheduledFor": at.to_rfc3339(),
        },
      })
    };
    let earlier = now_ms() - hour;
    assert!(goes(me, &fired(&before, &old, "p1", earlier)).await);
    assert!(goes(me, &fired(&renamed, &old, "p2", earlier)).await);
    assert!(view().is_empty(), "nobody is asked about what was changed");
    // The same words put back, and a fire after that.
    assert!(!goes(me, &fired(&before, &old, "p3", now_ms())).await);
    foreign().clear();
    // Switched off, nothing more of it runs, and nobody is asked. Also when it is
    // on again.
    let off = job(json!({ "name": "Hours", "enabled": false }));
    for job in [&off, &last] {
      knows(Plan::schedule(job).unwrap(), now_ms());
      for fire in [&before, &renamed] {
        assert!(!goes(me, &fired(fire, &old, "p3", earlier)).await);
      }
      assert!(view().is_empty());
    }
    // Another computer was taken out: what counted before it may be its own.
    let other = job(json!({ "id": "s2" }));
    knows(Plan::schedule(&other).unwrap(), changed_at);
    knows(
      Plan::schedule(&job(json!({ "id": "s2", "name": "New" }))).unwrap(),
      changed_at,
    );
    assert!(goes(me, &fired(&other, &old, "p1", earlier)).await);
    start_again(me);
    assert!(!goes(me, &fired(&other, &old, "p2", earlier)).await);
  }

  /// A session changes the calendar of a routine, waits for its fire and puts
  /// the signed one back.
  #[test]
  #[serial_test::serial(access_store)]
  fn a_routine_runs_at_its_own_moments_and_once_at_each() {
    let me = "due";
    let _here = Here::new(me);
    let minute = now_ms() / 60_000;
    let at = |minute: u64| {
      let at = chrono::DateTime::from_timestamp((minute * 60) as i64, 0).unwrap();
      at.to_rfc3339()
    };
    let is_due = |routine: &Value, fire: Value| {
      let routine: Routine = serde_json::from_value(routine.clone()).unwrap();
      is_due(me, &routine, &serde_json::from_value(fire).unwrap())
    };
    let fire = |at: &str, batch: &str| {
      json!({
        "routineId": "r1", "batchId": batch, "trigger": "schedule", "scheduledFor": at,
      })
    };
    let of_day = minute % 1_440;
    let mut daily = routine();
    daily["schedule"]["cron"] = json!(format!("{} {} * * *", of_day % 60, of_day / 60));
    assert!(!is_due(&daily, fire(&at(minute - 1), "b1")));
    assert!(is_due(&daily, fire(&at(minute), "b1")));
    assert!(!is_due(&daily, fire(&at(minute), "b1")), "the same batch");
    assert!(!is_due(&daily, fire(&at(minute), "b2")));
    // A cloud that says no moment, and a routine without a calendar.
    let bare = json!({ "routineId": "r1", "batchId": "b3" });
    assert!(!is_due(&daily, bare));
    let mut other = daily.clone();
    other["id"] = json!("r2");
    let mut off = other.clone();
    off["enabled"] = json!(false);
    assert!(!is_due(&off, fire(&at(minute), "b4")));
    assert!(is_due(&other, fire(&at(minute), "b4")));

    let call = || json!({ "routineId": "r2", "batchId": "b5", "trigger": "webhook" });
    assert!(!is_due(&other, call()), "it has no webhook");
    other["hook"] = json!({ "url": "https://hook.example" });
    assert!(is_due(&other, call()) && is_due(&other, call()));
    other["schedule"] = Value::Null;
    assert!(!is_due(&other, fire(&at(minute), "b6")));
  }
}
