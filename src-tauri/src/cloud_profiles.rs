//! What it costs to keep profiles in Donut cloud: a price once for each
//! profile that starts, and storage by its size. Both are paid with credits.
//!
//! Only Donut cloud has a price. A server of the account's own, or one with a
//! shared token, is never asked and never shows one. A cloud without these
//! routes answers 404: that is `None`, and sync starts as before.

use crate::cloud_errors::{BackendFailure, FailureCodes};
use crate::sync::account_server::{self, SyncSource};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

const CODES: FailureCodes = FailureCodes {
  bad_request: "CLOUD_REQUEST_FAILED",
  forbidden: "CLOUD_PROFILES_NOT_ENTITLED",
  not_found: "CLOUD_REQUEST_FAILED",
  conflict: "CLOUD_REQUEST_FAILED",
};

/// Profiles in one request. The cloud takes no more.
const MAX_IDS: usize = 1_000;

/// Profiles this app started, by account and since it opened. A start of many
/// is one request, and the switch of each profile must not send another.
static STARTED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Price {
  pub start: f64,
  pub storage_gb_month: f64,
  #[serde(default)]
  pub restart_days: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Stored {
  pub count: u64,
  pub bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Storage {
  pub credits_this_month: f64,
  pub credits_a_month: f64,
  /// Storage that no credits were left for. The next monthly ones pay it.
  pub open: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudProfiles {
  pub price: Price,
  #[serde(default)]
  pub profiles: Stored,
  #[serde(default)]
  pub storage: Storage,
  #[serde(default)]
  pub can_start: bool,
  /// `PLAN`, `NO_CREDITS`, `STORAGE_OPEN` or `ROLE`.
  #[serde(default)]
  pub blocked: Option<String>,
  #[serde(default)]
  pub measured_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
  pub credits: f64,
  #[serde(default)]
  pub new: u64,
  #[serde(default)]
  pub free: u64,
  #[serde(default)]
  pub left: f64,
  #[serde(default)]
  pub enough: bool,
  #[serde(default)]
  pub blocked: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Started {
  #[serde(default)]
  pub started: u64,
  #[serde(default)]
  pub credits: f64,
  #[serde(default)]
  pub left: f64,
}

fn url(tail: &str) -> String {
  format!(
    "{}/api/cloud-profiles{tail}",
    crate::cloud_auth::CLOUD_API_URL
  )
}

/// Whether this device keeps its profiles in Donut cloud.
async fn has_price() -> bool {
  account_server::current().await == Some(SyncSource::Cloud)
}

fn known<T>(answer: Result<T, BackendFailure>) -> Result<Option<T>, String> {
  match answer {
    Ok(value) => Ok(Some(value)),
    Err(e) if e.status == 404 => Ok(None),
    Err(e) => Err(e.to_error_json()),
  }
}

async fn ask<T: DeserializeOwned>(tail: &str, ids: &[String]) -> Result<Option<T>, String> {
  known(
    crate::cloud_api::call(
      reqwest::Method::POST,
      url(tail),
      Some(serde_json::json!({ "profileIds": ids })),
      CODES,
    )
    .await,
  )
}

fn started() -> std::sync::MutexGuard<'static, HashSet<String>> {
  STARTED.lock().unwrap_or_else(|p| p.into_inner())
}

/// Another account pays for its own profiles.
pub(crate) fn forget_account() {
  started().clear();
}

/// Those that this app has not started yet, each once.
fn unstarted(ids: &[String], started: &HashSet<String>) -> Vec<String> {
  let mut seen = HashSet::new();
  ids
    .iter()
    .filter(|id| !started.contains(*id) && seen.insert(id.as_str()))
    .cloned()
    .collect()
}

/// Pay for the profiles before their sync goes on. `None` when nothing has a
/// price here. All start or none does, and a repeat costs nothing.
pub(crate) async fn start(ids: &[String]) -> Result<Option<Started>, String> {
  if !has_price().await {
    return Ok(None);
  }
  let ids = unstarted(ids, &started());
  let mut sum: Option<Started> = None;
  for part in ids.chunks(MAX_IDS) {
    let Some(answer) = ask::<Started>("/start", part).await? else {
      return Ok(None);
    };
    started().extend(part.iter().cloned());
    log::info!(
      "Cloud profiles started profiles={} credits={}",
      answer.started,
      answer.credits
    );
    let sum = sum.get_or_insert(Started {
      started: 0,
      credits: 0.0,
      left: 0.0,
    });
    sum.started += answer.started;
    sum.credits += answer.credits;
    sum.left = answer.left;
  }
  if sum.as_ref().is_some_and(|sum| sum.credits > 0.0) {
    crate::credits::changed();
  }
  Ok(sum)
}

/// The price of these profiles, or `None` when they have none.
pub(crate) async fn quote(ids: &[String]) -> Result<Option<Quote>, String> {
  if ids.is_empty() || !has_price().await {
    return Ok(None);
  }
  let mut sum: Option<Quote> = None;
  for part in ids.chunks(MAX_IDS) {
    let Some(answer) = ask::<Quote>("/quote", part).await? else {
      return Ok(None);
    };
    sum = Some(match sum {
      None => answer,
      Some(before) => Quote {
        credits: before.credits + answer.credits,
        new: before.new + answer.new,
        free: before.free + answer.free,
        left: answer.left,
        enough: before.credits + answer.credits <= answer.left,
        blocked: before.blocked.or(answer.blocked),
      },
    });
  }
  Ok(sum)
}

/// `None` for a sync server of one's own and for a cloud without prices.
#[tauri::command]
pub async fn get_cloud_profiles() -> Result<Option<CloudProfiles>, String> {
  if !has_price().await {
    return Ok(None);
  }
  known(crate::cloud_api::call(reqwest::Method::GET, url(""), None, CODES).await)
}

#[tauri::command]
pub async fn quote_cloud_profiles(profile_ids: Vec<String>) -> Result<Option<Quote>, String> {
  quote(&profile_ids).await
}

#[tauri::command]
pub async fn start_cloud_profiles(profile_ids: Vec<String>) -> Result<Option<Started>, String> {
  start(&profile_ids).await
}

/// The size of the profile's copy in the cloud, as the last sync left it.
#[tauri::command]
pub async fn get_cloud_profile_size(profile_id: String) -> Result<Option<u64>, String> {
  let id =
    uuid::Uuid::parse_str(&profile_id).map_err(|_| crate::backend_error("INVALID_PROFILE_ID"))?;
  tauri::async_runtime::spawn_blocking(move || crate::sync::stored_bytes(&id))
    .await
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn the_answers_read_as_the_cloud_sends_them() {
    let all: CloudProfiles = serde_json::from_value(json!({
      "price": { "start": 5, "storageGbMonth": 2, "restartDays": 30 },
      "profiles": { "count": 42, "bytes": 6_300_000_000_u64 },
      "storage": { "creditsThisMonth": 6.8, "creditsAMonth": 14, "open": 0 },
      "canStart": true, "blocked": null, "measuredAt": "2026-12-29T03:10:00.000Z"
    }))
    .unwrap();
    assert_eq!(all.profiles.bytes, 6_300_000_000);
    assert_eq!(all.storage.credits_a_month, 14.0);
    let shown = serde_json::to_value(&all).unwrap();
    assert_eq!(shown["price"]["storageGbMonth"], 2.0);
    assert_eq!(shown["canStart"], true);
    let blocked: CloudProfiles = serde_json::from_value(json!({
      "price": { "start": 5, "storageGbMonth": 2 }, "blocked": "PLAN"
    }))
    .unwrap();
    assert!(!blocked.can_start);
    assert_eq!(blocked.blocked.as_deref(), Some("PLAN"));
    let quote: Quote = serde_json::from_value(json!({
      "credits": 990, "new": 99, "free": 1, "left": 1240, "enough": true, "blocked": null
    }))
    .unwrap();
    assert_eq!((quote.credits, quote.new, quote.free), (990.0, 99, 1));
  }

  #[test]
  fn an_older_cloud_has_no_price_and_a_refusal_keeps_its_code() {
    let failed = |status, body| crate::cloud_errors::classify(status, body, CODES);
    assert_eq!(known::<Quote>(Err(failed(404, "Not Found"))), Ok(None));
    let refused = known::<Started>(Err(failed(
      402,
      r#"{"code":"NO_CREDITS","message":"No credits","params":{"needed":990,"left":120}}"#,
    )))
    .unwrap_err();
    let refused: serde_json::Value = serde_json::from_str(&refused).unwrap();
    assert_eq!(refused["code"], "NO_CREDITS");
    assert_eq!(refused["params"]["needed"], "990");
  }

  #[test]
  fn a_started_profile_is_not_sent_again() {
    let ids = ["a", "b", "a", "c"].map(String::from);
    let done = HashSet::from(["b".to_string()]);
    assert_eq!(unstarted(&ids, &done), ["a", "c"]);
  }
}
