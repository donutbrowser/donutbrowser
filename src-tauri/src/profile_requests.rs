//! Asking a team member for the profile they run, and answering such an ask.
//! The cloud decides who may ask and keeps the profile for the asker; this
//! module shows what it says and stops the holder's browser, only when the
//! holder said yes.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::cloud_auth::{AuthorizedError, CLOUD_API_URL, CLOUD_AUTH};
use crate::profile::BrowserProfile;
use crate::team_lock::PROFILE_LOCK;

pub const REQUEST_CHANGED_EVENT: &str = "profile-request-changed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestRole {
  Asker,
  Holder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestStatus {
  Open,
  /// The holder said yes; their browser stops and saves.
  Granted,
  /// The profile is kept for the asker until `reserved_until`.
  Ready,
  Declined,
  #[serde(other)]
  Ended,
}

impl RequestStatus {
  fn is_live(self) -> bool {
    matches!(self, Self::Open | Self::Granted | Self::Ready)
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRequest {
  pub id: String,
  pub profile_id: String,
  pub role: RequestRole,
  pub status: RequestStatus,
  pub reason: Option<String>,
  pub holder_email: String,
  pub requester_email: String,
  pub created_at: String,
  pub expires_at: String,
  pub reserved_until: Option<String>,
}

/// The asks that have not ended, by id.
static LIVE: LazyLock<RwLock<HashMap<String, ProfileRequest>>> = LazyLock::new(Default::default);

/// An ask to this account is for the device that runs the profile.
async fn is_for_this_device(request: &ProfileRequest) -> bool {
  request.role == RequestRole::Asker
    || PROFILE_LOCK.holds(&request.profile_id).await
    || crate::browser_runner::browser_is_running_for(&request.profile_id)
}

/// `request` is the one that changed, or null when the whole list did.
fn emit(request: Option<&ProfileRequest>) {
  let _ = crate::events::emit(
    REQUEST_CHANGED_EVENT,
    serde_json::json!({ "request": request }),
  );
}

/// Every live ask, from the stream's `state` frame.
pub(crate) async fn show_all(requests: Vec<ProfileRequest>) {
  let next: HashMap<String, ProfileRequest> =
    requests.into_iter().map(|r| (r.id.clone(), r)).collect();
  let mut live = LIVE.write().await;
  if *live == next {
    return;
  }
  *live = next;
  drop(live);
  emit(None);
}

/// One ask is new or changed.
pub(crate) async fn show(request: ProfileRequest) {
  let known = {
    let mut live = LIVE.write().await;
    let known = if request.status.is_live() {
      live.insert(request.id.clone(), request.clone())
    } else {
      live.remove(&request.id)
    };
    if known.as_ref() == Some(&request) {
      return;
    }
    known
  };
  // The end of an ask this device showed closes it, also once the lock that
  // made it this device's is gone.
  if known.is_some() || is_for_this_device(&request).await {
    emit(Some(&request));
  }
}

pub(crate) async fn clear() {
  show_all(Vec::new()).await;
}

/// The refusals of the cloud that the window has words for.
const REFUSALS: [&str; 9] = [
  "PROFILE_REQUEST_TEAM_ONLY",
  "PROFILE_NOT_LOCKED",
  "PROFILE_REQUEST_OWN_LOCK",
  "PROFILE_REQUEST_REMOTE",
  "PROFILE_RESERVED",
  "PROFILE_SAVING",
  "PROFILE_REQUEST_LIMIT",
  "PROFILE_REQUEST_ENDED",
  "PROFILE_REQUEST_NOT_FOUND",
];

fn refusal(status: u16, body: &str) -> String {
  let code = serde_json::from_str::<serde_json::Value>(body)
    .ok()
    .and_then(|value| value["code"].as_str().map(str::to_string));
  match REFUSALS
    .iter()
    .find(|known| code.as_deref() == Some(**known))
  {
    Some(known) => crate::backend_error(known),
    None => {
      log::warn!("Profile request refused status={status}");
      crate::backend_error("PROFILE_REQUEST_FAILED")
    }
  }
}

async fn call(method: reqwest::Method, path: &str) -> Result<ProfileRequest, String> {
  let url = format!("{CLOUD_API_URL}/api/profile-locks/{path}");
  let response = CLOUD_AUTH
    .authorized_request(|client, token| client.request(method.clone(), &url).bearer_auth(token))
    .await
    .map_err(|e| match e {
      AuthorizedError::RateLimited(_) => crate::backend_error("PROFILE_REQUEST_LIMIT"),
      e => {
        log::warn!("Profile request not sent err=\"{e}\"");
        crate::backend_error("PROFILE_REQUEST_FAILED")
      }
    })?;
  let status = response.status().as_u16();
  let body = response.text().await.unwrap_or_default();
  if !(200..300).contains(&status) {
    return Err(refusal(status, &body));
  }
  let request: ProfileRequest = serde_json::from_str(&body).map_err(|e| {
    log::warn!("Profile request answer unparsable err=\"{e}\"");
    crate::backend_error("PROFILE_REQUEST_FAILED")
  })?;
  show(request.clone()).await;
  Ok(request)
}

/// The live ask `id`; an ask that ended meanwhile cannot be answered.
async fn live(id: &str) -> Result<ProfileRequest, String> {
  LIVE
    .read()
    .await
    .get(id)
    .cloned()
    .ok_or_else(|| crate::backend_error("PROFILE_REQUEST_ENDED"))
}

fn stored_profile(profile_id: &str) -> Result<BrowserProfile, String> {
  crate::profile::ProfileManager::instance()
    .list_profiles()
    .map_err(|e| crate::wrap_backend_error(e, "Failed to list profiles"))?
    .into_iter()
    .find(|p| p.id.to_string() == profile_id)
    .ok_or_else(|| crate::backend_error("PROFILE_NOT_FOUND"))
}

/// The asks this device shows: its own, and those for profiles it runs.
#[tauri::command]
pub async fn get_profile_requests() -> Result<Vec<ProfileRequest>, String> {
  let all: Vec<ProfileRequest> = LIVE.read().await.values().cloned().collect();
  let mut shown = Vec::with_capacity(all.len());
  for request in all {
    if is_for_this_device(&request).await {
      shown.push(request);
    }
  }
  shown.sort_by(|a, b| a.created_at.cmp(&b.created_at));
  Ok(shown)
}

/// Ask the member who runs the profile for it.
#[tauri::command]
pub async fn request_profile(profile_id: String) -> Result<ProfileRequest, String> {
  let request = call(
    reqwest::Method::POST,
    &format!("{}/requests", urlencoding::encode(&profile_id)),
  )
  .await?;
  log::info!("Profile asked for profile={profile_id}");
  Ok(request)
}

#[tauri::command]
pub async fn cancel_profile_request(request_id: String) -> Result<(), String> {
  let request = live(&request_id).await?;
  call(
    reqwest::Method::DELETE,
    &format!("{}/requests/{}", request.profile_id, request.id),
  )
  .await
  .map(|_| ())
}

/// The holder's answer. A yes first makes the cloud keep the profile for the
/// asker, then stops the browser the usual way: its session uploads, and the
/// lock goes when that is done. A browser that does not stop takes the yes
/// back.
#[tauri::command]
pub async fn answer_profile_request(
  app_handle: tauri::AppHandle,
  request_id: String,
  hand_over: bool,
) -> Result<(), String> {
  let request = live(&request_id).await?;
  let path = format!("{}/requests/{}", request.profile_id, request.id);
  if !hand_over {
    return call(reqwest::Method::POST, &format!("{path}/decline"))
      .await
      .map(|_| ());
  }
  let profile = stored_profile(&request.profile_id)?;
  call(reqwest::Method::POST, &format!("{path}/grant")).await?;
  log::info!("Profile handed over profile={}", request.profile_id);
  if !crate::browser_runner::browser_is_running_for(&request.profile_id) {
    // It stopped by itself: its upload, if any, gives the lock back.
    crate::team_lock::release_team_lock_if_needed(&profile).await;
    return Ok(());
  }
  if let Err(e) = crate::browser_runner::kill_browser_profile(app_handle, profile).await {
    log::warn!(
      "Handed-over browser not stopped profile={} err=\"{e}\"",
      request.profile_id
    );
    if let Err(e) = call(reqwest::Method::POST, &format!("{path}/decline")).await {
      log::warn!(
        "Hand-over not taken back profile={} err=\"{e}\"",
        request.profile_id
      );
    }
    return Err(e);
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_refusal_keeps_the_codes_the_window_knows_and_no_other_text() {
    let code = |status, body: &str| {
      serde_json::from_str::<serde_json::Value>(&refusal(status, body)).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_string()
    };
    for known in REFUSALS {
      assert_eq!(code(409, &format!(r#"{{"code":"{known}"}}"#)), known);
    }
    assert_eq!(
      code(409, r#"{"code":"SOMETHING_NEW"}"#),
      "PROFILE_REQUEST_FAILED"
    );
    assert_eq!(code(502, "<html>"), "PROFILE_REQUEST_FAILED");
  }

  #[test]
  fn the_window_has_words_for_each_refusal() {
    let errors = include_str!("../../src/lib/backend-errors.ts");
    for code in REFUSALS.iter().chain(&[
      "PROFILE_REQUEST_FAILED",
      "PROFILE_SAVING_BY_MEMBER",
      "PROFILE_RESERVED_FOR_MEMBER",
    ]) {
      assert!(errors.contains(&format!("case \"{code}\":")), "{code}");
    }
  }

  #[test]
  fn an_unknown_status_counts_as_ended() {
    let status: RequestStatus = serde_json::from_str("\"somethingnew\"").unwrap();
    assert_eq!(status, RequestStatus::Ended);
    assert!(!status.is_live());
    assert!(RequestStatus::Granted.is_live());
    assert!(!RequestStatus::Declined.is_live());
  }

  #[test]
  fn a_browser_stops_only_after_the_holder_said_yes() {
    let source = include_str!("profile_requests.rs");
    let runtime = &source[..source.find("#[cfg(test)]").unwrap()];
    assert_eq!(runtime.matches("kill_browser_profile(").count(), 1);
    let answer = runtime
      .split("pub async fn answer_profile_request(")
      .nth(1)
      .unwrap();
    let refused = answer.find("if !hand_over").unwrap();
    let granted = answer.find("/grant").unwrap();
    let stopped = answer.find("kill_browser_profile(").unwrap();
    assert!(refused < granted && granted < stopped);
  }
}
