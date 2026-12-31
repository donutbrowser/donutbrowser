//! Client for the cloud agent routes: credits, the agent token, routines and
//! their runs. Storage, schedules and the plan checks live in the cloud; this
//! side checks the shape before sending and turns failures into codes.

use super::batch::Autonomy;
use super::options::{Caps, Effort, Pace, RunOptions};
use super::output::Output;
use super::token::AgentToken;
use crate::cloud_errors::{BackendFailure, FailureCodes};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const AGENT_CODES: FailureCodes = FailureCodes {
  bad_request: "AGENT_ROUTINE_INVALID",
  forbidden: "AGENT_NOT_ENTITLED",
  not_found: "AGENT_ROUTINE_NOT_FOUND",
  conflict: "AGENT_ROUTINE_INVALID",
};

pub const MAX_PROMPT_CHARS: usize = 8_000;
const MAX_NAME_CHARS: usize = 120;
const MAX_ID_CHARS: usize = 128;
/// The most profiles the cloud keeps on one routine.
pub const MAX_ROUTINE_PROFILES: usize = 200;

/// Credits as a whole number. A part of a credit counts as one, so work that
/// cost something never reads as free.
pub(super) fn whole_credits(credits: f64) -> u64 {
  if credits > 0.0 {
    credits.round().max(1.0) as u64
  } else {
    0
  }
}

/// The cloud may send a balance with a decimal.
fn rounded<'de, D: serde::Deserializer<'de>>(value: D) -> Result<i64, D::Error> {
  Ok(f64::deserialize(value)?.round() as i64)
}

fn whole_option<'de, D: serde::Deserializer<'de>>(value: D) -> Result<Option<u64>, D::Error> {
  Ok(Option::<f64>::deserialize(value)?.map(whole_credits))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Credits {
  #[serde(default, deserialize_with = "rounded")]
  pub allowance: i64,
  #[serde(default, deserialize_with = "rounded")]
  pub used: i64,
  #[serde(default, deserialize_with = "rounded")]
  pub extra: i64,
  #[serde(default, deserialize_with = "rounded")]
  pub balance: i64,
  #[serde(default)]
  pub period_end: Option<String>,
  #[serde(default)]
  pub plan: Option<String>,
  /// Enterprise and service accounts.
  #[serde(default)]
  pub unlimited: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RoutineSchedule {
  pub cron: String,
  pub timezone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
  pub id: String,
  #[serde(default)]
  pub name: String,
  #[serde(default)]
  pub prompt: String,
  #[serde(default)]
  pub start_url: Option<String>,
  #[serde(default)]
  pub profile_ids: Vec<String>,
  #[serde(default)]
  pub schedule: Option<RoutineSchedule>,
  #[serde(default, deserialize_with = "whole_option")]
  pub max_credits_per_run: Option<u64>,
  #[serde(default)]
  pub concurrency: Option<usize>,
  #[serde(default = "enabled_by_default")]
  pub enabled: bool,
  #[serde(default)]
  pub effort: Option<Effort>,
  #[serde(default)]
  pub pace: Option<Pace>,
  #[serde(default)]
  pub caps: Option<Caps>,
  /// Whether the agent asks before it acts. None when nobody chose yet: the
  /// routine is older than the choice, and it asks.
  #[serde(default)]
  pub autonomy: Option<Autonomy>,
  /// The columns each run reports, or none.
  #[serde(default)]
  pub output: Option<Output>,
  #[serde(default)]
  pub playbook_ids: Vec<String>,
  /// The webhook that fires the routine, with the `agentIntegrations` flag.
  #[serde(default)]
  pub hook: Option<super::integrations::Hook>,
  /// The next scheduled fire, as the cloud keeps it. None when the routine
  /// has no schedule, is off, or was paused because its plan lapsed.
  #[serde(default)]
  pub next_run_at: Option<String>,
  #[serde(default)]
  pub created_at: Option<String>,
  #[serde(default)]
  pub updated_at: Option<String>,
}

fn enabled_by_default() -> bool {
  true
}

impl Routine {
  pub fn options(&self) -> RunOptions {
    RunOptions {
      effort: self.effort.unwrap_or_default(),
      pace: self.pace.unwrap_or_default(),
      caps: self.caps,
    }
    .checked()
  }

  pub fn columns(&self) -> Vec<super::output::Column> {
    self
      .output
      .as_ref()
      .map(|output| output.columns.clone())
      .unwrap_or_default()
  }
}

/// A routine as the app sends it.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoutineDraft {
  pub name: String,
  pub prompt: String,
  #[serde(default)]
  pub start_url: Option<String>,
  #[serde(default)]
  pub profile_ids: Vec<String>,
  #[serde(default)]
  pub schedule: Option<RoutineSchedule>,
  #[serde(default)]
  pub max_credits_per_run: Option<u64>,
  #[serde(default)]
  pub concurrency: Option<usize>,
  #[serde(default = "enabled_by_default")]
  pub enabled: bool,
  #[serde(default)]
  pub effort: Option<Effort>,
  #[serde(default)]
  pub pace: Option<Pace>,
  #[serde(default)]
  pub caps: Option<Caps>,
  /// Left out when nobody chose, so the cloud keeps what it has.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub autonomy: Option<Autonomy>,
  #[serde(default)]
  pub output: Option<Output>,
  #[serde(default)]
  pub playbook_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoutineRun {
  #[serde(alias = "id")]
  pub run_id: String,
  #[serde(default)]
  pub batch_id: Option<String>,
  #[serde(default)]
  pub profile_id: Option<String>,
  #[serde(default)]
  pub status: String,
  #[serde(default)]
  pub summary: Option<String>,
  #[serde(default, deserialize_with = "whole_option")]
  pub credits_used: Option<u64>,
  #[serde(default)]
  pub error: Option<String>,
  #[serde(default)]
  pub created_at: Option<String>,
  #[serde(default)]
  pub finished_at: Option<String>,
  /// What the run found, by the routine's columns.
  /// A list is an array of objects.
  #[serde(default)]
  pub data: Option<Value>,
  /// The list had more rows than these.
  #[serde(default)]
  pub data_more: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Listed<T> {
  Routines { routines: Vec<T> },
  Runs { runs: Vec<T> },
  Bare(Vec<T>),
}

impl<T> Listed<T> {
  fn into_vec(self) -> Vec<T> {
    match self {
      Self::Routines { routines } => routines,
      Self::Runs { runs } => runs,
      Self::Bare(items) => items,
    }
  }
}

/// A fire this desktop claimed: the cloud made its batch. `trigger` says
/// what fired it, and `input` is the webhook's body or the event's words.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fire {
  pub routine_id: String,
  pub batch_id: String,
  #[serde(default)]
  pub trigger: Option<String>,
  /// The moment of the calendar that it is for. None for a webhook.
  #[serde(default)]
  pub scheduled_for: Option<String>,
  #[serde(default)]
  pub input: Option<String>,
  /// Whether this run asks first, as the routine had it when it was claimed.
  #[serde(default)]
  pub autonomy: Option<Autonomy>,
}

impl Fire {
  pub fn trigger(&self) -> &str {
    self.trigger.as_deref().unwrap_or("schedule")
  }

  pub fn is_scheduled(&self) -> bool {
    self.trigger() == "schedule"
  }
}

#[derive(Debug, Deserialize)]
struct Fires {
  #[serde(default)]
  fires: Vec<Fire>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StartedRun {
  pub run_id: String,
  pub profile_id: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StartedBatch {
  pub batch_id: String,
  #[serde(default)]
  pub runs: Vec<StartedRun>,
}

pub(super) fn base() -> String {
  format!("{}/api/agent", crate::cloud_auth::CLOUD_API_URL)
}

pub(super) fn segment(id: &str, missing: &str) -> Result<String, String> {
  let id = id.trim();
  if id.is_empty() || id.len() > MAX_ID_CHARS {
    return Err(crate::backend_error(missing));
  }
  Ok(urlencoding::encode(id).into_owned())
}

/// The cloud's own refusal codes, as the codes the app translates.
fn app_code(code: &str) -> &str {
  match code {
    "ROUTINE_NOT_FOUND" => "AGENT_ROUTINE_NOT_FOUND",
    "ROUTINE_LIMIT" => "AGENT_ROUTINE_LIMIT",
    "ROUTINE_FIELD_INVALID" => "AGENT_ROUTINE_INVALID",
    "FIELD_INVALID" => "AGENT_FIELD_INVALID",
    "HOOK_NOT_FOUND" => "AGENT_HOOK_NOT_FOUND",
    "HOOK_BUSY" => "AGENT_HOOK_BUSY",
    "ROUTINE_DISABLED" => "AGENT_ROUTINE_DISABLED",
    "ACTION_CAP" => "AGENT_ACTION_CAP",
    "SCHEDULE_INVALID" => "AGENT_SCHEDULE_INVALID",
    "SCHEDULE_TOO_OFTEN" => "AGENT_SCHEDULE_TOO_OFTEN",
    "AGENT_NOT_ENABLED" => "AGENT_NOT_ENTITLED",
    "RUN_NOT_FOUND" | "RUN_FINISHED" => "AGENT_TASK_NOT_FOUND",
    "PLAYBOOK_NOT_FOUND" => "AGENT_PLAYBOOK_NOT_FOUND",
    "PLAYBOOK_LIMIT" => "AGENT_PLAYBOOK_LIMIT",
    "PLAYBOOK_READ_ONLY" => "AGENT_PLAYBOOK_READ_ONLY",
    "SUBSCRIPTION_NOT_FOUND" => "AGENT_SUBSCRIPTION_NOT_FOUND",
    "SUBSCRIPTION_LIMIT" => "AGENT_SUBSCRIPTION_LIMIT",
    "SUBSCRIPTION_URL_INVALID" => "AGENT_SUBSCRIPTION_URL_INVALID",
    "AGENT_INTEGRATIONS_NOT_ENABLED" | "INTEGRATIONS_NOT_ENABLED" => {
      "AGENT_INTEGRATIONS_NOT_ENTITLED"
    }
    other => other,
  }
}

fn failure(action: &str, mut err: BackendFailure) -> String {
  log::warn!(
    "Agent cloud request failed action={action} code={} status={} field={}",
    err.code,
    err.status,
    err.params.get("field").map_or("-", String::as_str)
  );
  err.code = app_code(&err.code).to_string();
  err.params.remove("field");
  err.to_error_json()
}

pub(super) async fn call<T: DeserializeOwned>(
  action: &str,
  method: reqwest::Method,
  url: String,
  body: Option<Value>,
) -> Result<T, String> {
  call_with(action, method, url, body, AGENT_CODES).await
}

/// `call` with the codes a route's statuses mean.
pub(super) async fn call_with<T: DeserializeOwned>(
  action: &str,
  method: reqwest::Method,
  url: String,
  body: Option<Value>,
  codes: FailureCodes,
) -> Result<T, String> {
  crate::cloud_api::call(method, url, body, codes)
    .await
    .map_err(|e| failure(action, e))
}

pub fn is_web_url(url: &str) -> bool {
  url::Url::parse(url)
    .is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some())
}

/// Checks shared by a task and a routine. Returns the trimmed prompt and URL.
pub fn checked_order(
  prompt: &str,
  start_url: Option<&str>,
) -> Result<(String, Option<String>), String> {
  let prompt = prompt.trim();
  if prompt.is_empty() {
    return Err(crate::backend_error("AGENT_PROMPT_EMPTY"));
  }
  if prompt.chars().count() > MAX_PROMPT_CHARS {
    return Err(
      json!({ "code": "AGENT_TEXT_TOO_LONG", "params": { "max": MAX_PROMPT_CHARS.to_string() } })
        .to_string(),
    );
  }
  let start_url = start_url.map(str::trim).filter(|url| !url.is_empty());
  if let Some(url) = start_url {
    if !is_web_url(url) {
      return Err(crate::backend_error("AGENT_START_URL_INVALID"));
    }
  }
  Ok((prompt.to_string(), start_url.map(str::to_string)))
}

pub fn checked_draft(draft: RoutineDraft) -> Result<RoutineDraft, String> {
  let name = draft.name.trim().to_string();
  if name.is_empty() {
    return Err(crate::backend_error("NAME_CANNOT_BE_EMPTY"));
  }
  if name.chars().count() > MAX_NAME_CHARS {
    return Err(crate::backend_error("AGENT_ROUTINE_INVALID"));
  }
  let (prompt, start_url) = checked_order(&draft.prompt, draft.start_url.as_deref())?;
  let mut profile_ids: Vec<String> = Vec::with_capacity(draft.profile_ids.len());
  for id in &draft.profile_ids {
    let id = id.trim();
    if id.is_empty() || id.len() > MAX_ID_CHARS {
      return Err(crate::backend_error("AGENT_ROUTINE_INVALID"));
    }
    if !profile_ids.iter().any(|seen| seen == id) {
      profile_ids.push(id.to_string());
    }
  }
  if profile_ids.is_empty() {
    return Err(crate::backend_error("AGENT_NO_PROFILES"));
  }
  if profile_ids.len() > MAX_ROUTINE_PROFILES {
    return Err(super::too_many_profiles(MAX_ROUTINE_PROFILES));
  }
  if let Some(schedule) = &draft.schedule {
    if schedule.cron.split_whitespace().count() != 5 || schedule.timezone.trim().is_empty() {
      return Err(crate::backend_error("AGENT_SCHEDULE_INVALID"));
    }
  }
  if draft.max_credits_per_run == Some(0) {
    return Err(crate::backend_error("AGENT_ROUTINE_INVALID"));
  }
  let mut playbook_ids: Vec<String> = Vec::new();
  for id in &draft.playbook_ids {
    let id = id.trim();
    if id.is_empty() || id.len() > MAX_ID_CHARS {
      return Err(crate::backend_error("AGENT_ROUTINE_INVALID"));
    }
    if !playbook_ids.iter().any(|seen| seen == id) {
      playbook_ids.push(id.to_string());
    }
  }
  if playbook_ids.len() > super::playbooks::MAX_PICKED {
    return Err(crate::backend_error("AGENT_ROUTINE_INVALID"));
  }
  let output = super::output::checked(draft.output.clone())?.map(|mut output| {
    for column in &mut output.columns {
      column.count = false;
    }
    output
  });
  Ok(RoutineDraft {
    name,
    prompt,
    start_url,
    profile_ids,
    concurrency: draft
      .concurrency
      .map(|n| n.clamp(1, super::batch::MAX_CONCURRENCY)),
    caps: draft.caps.and_then(Caps::checked),
    output,
    playbook_ids,
    ..draft
  })
}

pub async fn credits() -> Result<Credits, String> {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return Ok(super::mock::credits());
  }
  call(
    "credits",
    reqwest::Method::GET,
    format!("{}/credits", base()),
    None,
  )
  .await
}

/// The free credits of the account, when no other credits are left.
pub async fn free_credits() -> Option<crate::credits::FreeCredits> {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return super::mock::free_credits();
  }
  let balance = crate::credits::get_credits().await.ok().flatten()?;
  (balance.left <= 0.0 && !balance.unlimited)
    .then_some(balance.free)
    .flatten()
}

pub async fn mint_token() -> Result<AgentToken, String> {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return Ok(super::mock::token());
  }
  let body: Value = call(
    "token",
    reqwest::Method::POST,
    format!("{}/token", base()),
    Some(json!({})),
  )
  .await?;
  super::token::decode(&body).ok_or_else(|| crate::backend_error("CLOUD_REQUEST_FAILED"))
}

/// The token of one browser: Donut passes on what the browser replied.
pub async fn mint_browser_token(reply: Option<&str>) -> Result<AgentToken, String> {
  let body: Value = call(
    "browser_token",
    reqwest::Method::POST,
    format!("{}/token", base()),
    Some(json!({ "reply": reply })),
  )
  .await?;
  super::token::decode(&body).ok_or_else(|| crate::backend_error("CLOUD_REQUEST_FAILED"))
}

pub async fn list_routines() -> Result<Vec<Routine>, String> {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return Ok(super::mock::routines());
  }
  let listed: Listed<Routine> = call(
    "list",
    reqwest::Method::GET,
    format!("{}/routines", base()),
    None,
  )
  .await?;
  Ok(listed.into_vec())
}

pub async fn get_routine(id: &str) -> Result<Routine, String> {
  let id = segment(id, "AGENT_ROUTINE_NOT_FOUND")?;
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return super::mock::routine(&id);
  }
  call(
    "get",
    reqwest::Method::GET,
    format!("{}/routines/{id}", base()),
    None,
  )
  .await
}

pub async fn create_routine(draft: RoutineDraft) -> Result<Routine, String> {
  let draft = checked_draft(draft)?;
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return Ok(super::mock::save_routine(None, draft));
  }
  call(
    "create",
    reqwest::Method::POST,
    format!("{}/routines", base()),
    Some(serde_json::to_value(draft).unwrap_or(Value::Null)),
  )
  .await
}

pub async fn update_routine(id: &str, draft: RoutineDraft) -> Result<Routine, String> {
  let id = segment(id, "AGENT_ROUTINE_NOT_FOUND")?;
  let draft = checked_draft(draft)?;
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    super::mock::routine(&id)?;
    return Ok(super::mock::save_routine(Some(id), draft));
  }
  call(
    "update",
    reqwest::Method::PATCH,
    format!("{}/routines/{id}", base()),
    Some(serde_json::to_value(draft).unwrap_or(Value::Null)),
  )
  .await
}

pub async fn delete_routine(id: &str) -> Result<(), String> {
  let id = segment(id, "AGENT_ROUTINE_NOT_FOUND")?;
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return super::mock::delete_routine(&id);
  }
  call::<Option<Value>>(
    "delete",
    reqwest::Method::DELETE,
    format!("{}/routines/{id}", base()),
    None,
  )
  .await
  .map(|_| ())
}

/// Claim the due fires of this account's routines, to run them here.
pub async fn claim_fires() -> Result<Vec<Fire>, String> {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return Ok(super::mock::claim_fires());
  }
  let claimed: Fires = call(
    "claim_fires",
    reqwest::Method::POST,
    format!("{}/fires", base()),
    Some(json!({})),
  )
  .await?;
  Ok(claimed.fires)
}

pub async fn list_runs(routine_id: &str) -> Result<Vec<RoutineRun>, String> {
  let id = segment(routine_id, "AGENT_ROUTINE_NOT_FOUND")?;
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return Ok(super::mock::runs(&id));
  }
  let listed: Listed<RoutineRun> = call(
    "runs",
    reqwest::Method::GET,
    format!("{}/routines/{id}/runs", base()),
    None,
  )
  .await?;
  Ok(listed.into_vec())
}

/// Tell the cloud a batch of a routine starts. A scheduled fire already has
/// its batch id; it is sent back so the runs join it.
pub async fn start_runs(
  routine_id: &str,
  profile_ids: &[String],
  batch_id: Option<&str>,
) -> Result<StartedBatch, String> {
  let id = segment(routine_id, "AGENT_ROUTINE_NOT_FOUND")?;
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return Ok(super::mock::start_runs(&id, profile_ids, batch_id));
  }
  let mut body = json!({ "profileIds": profile_ids });
  if let Some(batch_id) = batch_id {
    body["batchId"] = Value::from(batch_id);
  }
  call(
    "start_runs",
    reqwest::Method::POST,
    format!("{}/routines/{id}/runs", base()),
    Some(body),
  )
  .await
}

/// A run report, its texts cut to what the cloud takes.
pub fn run_patch(
  status: &str,
  summary: Option<&str>,
  credits_used: u64,
  error: Option<&str>,
  data: Option<&Value>,
  data_more: bool,
) -> Value {
  const MAX_SUMMARY_CHARS: usize = 10_000;
  const MAX_ERROR_CHARS: usize = 2_000;
  let cut = |text: &str, max: usize| text.chars().take(max).collect::<String>();
  let mut body = json!({ "status": status, "creditsUsed": credits_used });
  if let Some(summary) = summary {
    body["summary"] = Value::from(cut(summary, MAX_SUMMARY_CHARS));
  }
  if let Some(error) = error {
    body["error"] = Value::from(cut(error, MAX_ERROR_CHARS));
  }
  if let Some(data) = data.filter(|data| data.is_object() || data.is_array()) {
    body["data"] = data.clone();
    if data_more {
      body["dataMore"] = Value::from(true);
    }
  }
  body
}

/// The report for a cloud that takes one object and no list: its first row.
pub fn without_list(patch: &Value) -> Option<Value> {
  let rows = patch["data"].as_array()?;
  let mut patch = patch.clone();
  let fields = patch.as_object_mut()?;
  fields.remove("dataMore");
  match rows.first() {
    Some(row) => fields.insert("data".into(), row.clone()),
    None => fields.remove("data"),
  };
  Some(patch)
}

/// Send one run report. The caller retries and logs a failure.
pub async fn report_run(run_id: &str, patch: Value) -> Result<(), BackendFailure> {
  let Ok(id) = segment(run_id, "AGENT_RUN_NOT_FOUND") else {
    return Ok(());
  };
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    super::mock::report_run(&id, patch);
    return Ok(());
  }
  crate::cloud_api::call::<Option<Value>>(
    reqwest::Method::PATCH,
    format!("{}/runs/{id}", base()),
    Some(patch),
    AGENT_CODES,
  )
  .await
  .map(|_| ())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn draft() -> RoutineDraft {
    RoutineDraft {
      name: "  Morning check ".into(),
      prompt: " Read the inbox ".into(),
      start_url: Some(" https://mail.example.com ".into()),
      profile_ids: vec!["p1".into()],
      schedule: None,
      max_credits_per_run: Some(500),
      concurrency: Some(80),
      enabled: true,
      effort: None,
      pace: None,
      caps: None,
      autonomy: None,
      output: None,
      playbook_ids: Vec::new(),
    }
  }

  #[test]
  fn credits_with_a_decimal_read_as_whole_ones() {
    assert_eq!(whole_credits(0.0), 0);
    assert_eq!(whole_credits(0.3), 1, "a part of a credit is not free");
    assert_eq!(whole_credits(12.4), 12);
    let credits: Credits =
      serde_json::from_value(json!({ "allowance": 3500, "used": 12.4, "balance": 3487.6 }))
        .unwrap();
    assert_eq!((credits.used, credits.balance), (12, 3488));
    let run: RoutineRun =
      serde_json::from_value(json!({ "runId": "r1", "creditsUsed": 0.4 })).unwrap();
    assert_eq!(run.credits_used, Some(1));
  }

  #[test]
  fn a_routine_is_trimmed_and_bounded_before_it_is_sent() {
    let checked = checked_draft(draft()).unwrap();
    assert_eq!(checked.name, "Morning check");
    assert_eq!(checked.prompt, "Read the inbox");
    assert_eq!(
      checked.start_url.as_deref(),
      Some("https://mail.example.com")
    );
    assert_eq!(
      checked.concurrency,
      Some(super::super::batch::MAX_CONCURRENCY)
    );
  }

  #[test]
  fn a_routine_the_cloud_would_refuse_is_refused_here() {
    let cases: [(RoutineDraft, &str); 6] = [
      (
        RoutineDraft {
          name: " ".into(),
          ..draft()
        },
        "NAME_CANNOT_BE_EMPTY",
      ),
      (
        RoutineDraft {
          prompt: "".into(),
          ..draft()
        },
        "AGENT_PROMPT_EMPTY",
      ),
      (
        RoutineDraft {
          prompt: "x".repeat(MAX_PROMPT_CHARS + 1),
          ..draft()
        },
        "AGENT_TEXT_TOO_LONG",
      ),
      (
        RoutineDraft {
          start_url: Some("file:///etc/passwd".into()),
          ..draft()
        },
        "AGENT_START_URL_INVALID",
      ),
      (
        RoutineDraft {
          schedule: Some(RoutineSchedule {
            cron: "daily".into(),
            timezone: "UTC".into(),
          }),
          ..draft()
        },
        "AGENT_SCHEDULE_INVALID",
      ),
      (
        RoutineDraft {
          max_credits_per_run: Some(0),
          ..draft()
        },
        "AGENT_ROUTINE_INVALID",
      ),
    ];
    for (draft, code) in cases {
      assert!(checked_draft(draft).unwrap_err().contains(code), "{code}");
    }
    let scheduled = RoutineDraft {
      schedule: Some(RoutineSchedule {
        cron: "0 9 * * 1-5".into(),
        timezone: "Europe/Tirane".into(),
      }),
      ..draft()
    };
    assert!(checked_draft(scheduled).is_ok());
  }

  #[test]
  fn lists_and_runs_decode_from_the_cloud_shapes() {
    let bare: Listed<Routine> =
      serde_json::from_str(r#"[{"id":"r1","name":"A","prompt":"p","profileIds":["x"]}]"#).unwrap();
    let routines = bare.into_vec();
    assert!(
      routines[0].enabled,
      "a routine is on unless the cloud says otherwise"
    );
    let runs: Listed<RoutineRun> = serde_json::from_str(
      r#"{"runs":[{"id":"run1","profileId":"p","status":"done","creditsUsed":12}]}"#,
    )
    .unwrap();
    assert_eq!(runs.into_vec()[0].run_id, "run1");
    let started: StartedBatch =
      serde_json::from_str(r#"{"batchId":"b","runs":[{"runId":"r","profileId":"p"}]}"#).unwrap();
    assert_eq!(started.runs[0].run_id, "r");
    let credits: Credits = serde_json::from_str(r#"{"allowance":50000,"used":2500,"extra":0,"balance":47500,"periodEnd":"2026-12-01T00:00:00Z","plan":"solo"}"#).unwrap();
    assert_eq!(credits.balance, 47500);
    assert!(!credits.unlimited);
    let free: Credits = serde_json::from_str(
      r#"{"allowance":0,"used":0,"extra":0,"balance":0,"periodEnd":null,"plan":"free","unlimited":false}"#,
    )
    .unwrap();
    assert_eq!(free.allowance, 0);
    assert_eq!(free.plan.as_deref(), Some("free"));
    let fires: Fires =
      serde_json::from_str(r#"{"fires":[{"routineId":"r","batchId":"b"},{"routineId":"r","batchId":"c","trigger":"webhook","input":"order 42"}]}"#).unwrap();
    assert_eq!(fires.fires[0].batch_id, "b");
    assert!(fires.fires[0].is_scheduled() && !fires.fires[1].is_scheduled());
    assert_eq!(fires.fires[0].input, None);
    assert_eq!(fires.fires[1].trigger.as_deref(), Some("webhook"));
    assert_eq!(fires.fires[1].input.as_deref(), Some("order 42"));
    let routine: Routine = serde_json::from_str(
      r#"{"id":"r","effort":"thorough","caps":{"actionsPerDay":300},"output":{"columns":[{"name":"Orders","type":"number"}]},"playbookIds":["pb"],"hook":{"url":"https://api.donutbrowser.com/hooks/agent/s"}}"#,
    )
    .unwrap();
    let options = routine.options();
    assert_eq!(options.effort, Effort::Thorough);
    assert_eq!(options.pace, Pace::Human, "null is the default");
    assert_eq!(options.caps.unwrap().actions_per_day, Some(300));
    assert_eq!(routine.columns()[0].name, "Orders");
    assert!(routine.hook.is_some());
    let routine: Routine =
      serde_json::from_str(r#"{"id":"r","nextRunAt":"2026-11-19T09:00:00.000Z"}"#).unwrap();
    assert_eq!(
      routine.next_run_at.as_deref(),
      Some("2026-11-19T09:00:00.000Z")
    );
  }

  #[test]
  fn a_run_report_carries_only_what_is_known() {
    let patch = run_patch("done", Some("Ordered"), 40, None, None, false);
    assert_eq!(
      patch,
      json!({"status": "done", "summary": "Ordered", "creditsUsed": 40})
    );
    assert!(
      run_patch("failed", None, 0, Some("AGENT_BUSY"), None, false)
        .get("summary")
        .is_none()
    );
    let data = json!({ "Orders": 3 });
    assert_eq!(
      run_patch("done", None, 1, None, Some(&data), false)["data"],
      data
    );
    let list = json!([{ "Orders": 1 }, { "Orders": 2 }]);
    let patch = run_patch("done", None, 1, None, Some(&list), true);
    assert_eq!((&patch["data"], &patch["dataMore"]), (&list, &json!(true)));
    let older = without_list(&patch).unwrap();
    assert_eq!(older["data"], json!({ "Orders": 1 }));
    assert!(older.get("dataMore").is_none());
    assert!(
      without_list(&older).is_none(),
      "one object needs no other way"
    );
  }
}
