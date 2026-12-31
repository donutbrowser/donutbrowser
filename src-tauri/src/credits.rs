//! The account's credits: the balance, its use by day and what moved it.
//! Agent tasks, cloud browsers, Cookie Bot and scheduled recipes all spend
//! from one balance, which Donut cloud keeps. This client only reads it and
//! turns failures into codes the app translates.
//!
//! A cloud without these routes answers 404. That is `None`, not an error:
//! the app then shows the remote hours it always showed.

use crate::cloud_errors::{BackendFailure, FailureCodes};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const CREDIT_CODES: FailureCodes = FailureCodes {
  bad_request: "CLOUD_REQUEST_FAILED",
  forbidden: "CLOUD_REQUEST_FAILED",
  not_found: "CLOUD_REQUEST_FAILED",
  conflict: "CLOUD_REQUEST_FAILED",
};

/// Tells the window that the balance has moved.
const CHANGED_EVENT: &str = "credits-changed";
static READS: crate::log_streak::KeyedStreak =
  crate::log_streak::KeyedStreak::new(module_path!(), "Credit read");
const MAX_USAGE_DAYS: u32 = 90;
const MAX_CURSOR_CHARS: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MonthlyCredits {
  #[serde(default)]
  pub granted: f64,
  #[serde(default)]
  pub used: f64,
  #[serde(default)]
  pub left: f64,
  #[serde(default)]
  pub resets_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditRates {
  pub cloud_browser_hour: f64,
  /// Once for each profile that starts in the cloud. `None` for an older cloud.
  #[serde(default)]
  pub profile_start: Option<f64>,
  #[serde(default)]
  pub storage_gb_month: Option<f64>,
}

/// Automatic top-up, set on the website. Here it is only shown.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AutoTopUp {
  #[serde(default)]
  pub enabled: bool,
  #[serde(default)]
  pub below: f64,
  /// The pack it buys, for example `credits_2500`.
  #[serde(default)]
  pub pack: String,
  /// `CARD_DECLINED`, `CARD_NEEDS_APPROVAL` or `MONTHLY_MAX`.
  #[serde(default)]
  pub problem: Option<String>,
}

/// Credits that Donut gave. They are spent after the monthly ones and before
/// the bought ones.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GiftCredits {
  pub left: f64,
  pub ends_at: String,
}

/// The weekly credits of an account without a plan. Their week starts with the
/// first use and ends seven days later.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FreeCredits {
  /// The window names the states it knows, and shows another as `off`.
  #[serde(default)]
  pub state: String,
  /// What a week gives.
  #[serde(default)]
  pub weekly: f64,
  /// Left of the week's, outside the balance's own `left`. They pay for the
  /// agent only.
  #[serde(default)]
  pub left: f64,
  /// The end of the week, and `None` while no week runs.
  #[serde(default)]
  pub resets_at: Option<String>,
}

impl FreeCredits {
  /// Why this computer gets none now: a code, and the same for an agent that
  /// reads no translations. None when they are used up or can be used.
  pub fn refusal(&self) -> Option<(&'static str, &'static str)> {
    Some(match self.state.as_str() {
      "blocked" => (
        "FREE_CREDITS_BLOCKED",
        "Free credits are stopped on this computer, because more than one account asked for them.",
      ),
      "other_account" => (
        "FREE_CREDITS_OTHER_ACCOUNT",
        "Another account used the free credits on this computer.",
      ),
      "network_limit" => (
        "FREE_CREDITS_NETWORK_LIMIT",
        "Many free accounts use this network, so it gets no free credits now.",
      ),
      "update_browser" => (
        "FREE_CREDITS_UPDATE_BROWSER",
        "The browser must be updated to use free credits.",
      ),
      _ => return None,
    })
  }

  /// The refusal as an error that the window translates.
  pub fn refusal_error(&self) -> Option<String> {
    let (code, _) = self.refusal()?;
    Some(match &self.resets_at {
      Some(at) => serde_json::json!({ "code": code, "params": { "resetsAt": at } }).to_string(),
      None => crate::backend_error(code),
    })
  }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditBalance {
  #[serde(default)]
  pub plan: String,
  #[serde(default)]
  pub unlimited: bool,
  pub monthly: MonthlyCredits,
  /// The gift and the bought credits together, spent after the monthly ones.
  /// The bought ones do not expire.
  #[serde(default)]
  pub extra: f64,
  /// The part of `extra` that is a gift. `None` without one, or for a cloud
  /// without gifts.
  #[serde(default)]
  pub gift: Option<GiftCredits>,
  pub left: f64,
  #[serde(default)]
  pub rates: Option<CreditRates>,
  /// False for a team member who does not pay.
  #[serde(default)]
  pub can_buy: bool,
  /// `None` for a member who does not pay, or a cloud without it.
  #[serde(default)]
  pub auto_top_up: Option<AutoTopUp>,
  /// `None` for an account with a plan, or a cloud without them.
  #[serde(default)]
  pub free: Option<FreeCredits>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CreditSpend {
  pub agent: f64,
  pub cloud_browser: f64,
  pub cookie_bot: f64,
  pub recipes: f64,
  pub profile_starts: f64,
  pub storage: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditDay {
  pub date: String,
  #[serde(flatten)]
  pub spend: CreditSpend,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditMember {
  pub user_id: String,
  #[serde(default)]
  pub email: String,
  #[serde(default)]
  pub credits: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditUsage {
  /// Every day of the range, oldest first.
  pub days: Vec<CreditDay>,
  #[serde(default)]
  pub totals: CreditSpend,
  /// Only for the owner or an admin of a team.
  #[serde(default)]
  pub members: Option<Vec<CreditMember>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditEntry {
  pub id: String,
  pub at: String,
  /// A kind of spending, `purchase`, `grant` or `refund`. The window names
  /// the ones it knows.
  pub kind: String,
  pub credits: f64,
  #[serde(default)]
  pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditHistory {
  pub items: Vec<CreditEntry>,
  #[serde(default)]
  pub next: Option<String>,
}

fn url(tail: &str) -> String {
  format!("{}/api/credits{tail}", crate::cloud_auth::CLOUD_API_URL)
}

/// `None` when the cloud has no such route.
fn known<T>(action: &str, answer: Result<T, BackendFailure>) -> Result<Option<T>, String> {
  match answer {
    Ok(value) => {
      READS.succeeded(action);
      Ok(Some(value))
    }
    Err(e) if e.status == 404 => {
      log::debug!("Credit routes missing action={action}");
      Ok(None)
    }
    Err(e) => {
      // Signed out is a state, and the window asks again each time it returns.
      if e.code != crate::cloud_errors::NOT_SIGNED_IN {
        READS.failed(action, format!("{} status={}", e.code, e.status));
      }
      Err(e.to_error_json())
    }
  }
}

async fn read<T: DeserializeOwned>(action: &str, url: String) -> Result<Option<T>, String> {
  known(
    action,
    crate::cloud_api::call::<T>(reqwest::Method::GET, url, None, CREDIT_CODES).await,
  )
}

/// Say that something here may have spent credits, so the window reads the
/// balance again.
pub fn changed() {
  let _ = crate::events::emit_empty(CHANGED_EVENT);
}

/// The balance for the app's own API; `None` for a cloud without credits.
pub(crate) async fn balance() -> Result<Option<CreditBalance>, BackendFailure> {
  match crate::cloud_api::call(reqwest::Method::GET, url(""), None, CREDIT_CODES).await {
    Err(e) if e.status == 404 => Ok(None),
    answer => answer.map(Some),
  }
}

#[tauri::command]
pub async fn get_credits() -> Result<Option<CreditBalance>, String> {
  read("balance", url("")).await
}

/// What an answer without a token says about the credit routes. A cloud that
/// has them asks for a sign-in, an older one does not know the address.
fn offered(status: u16) -> Option<bool> {
  match status {
    404 => Some(false),
    200..=299 | 401 | 403 => Some(true),
    _ => None,
  }
}

/// Whether the cloud counts credits, for a window without an account. `None`
/// when the cloud cannot say it now.
#[tauri::command]
pub async fn are_credits_offered() -> Option<bool> {
  offered(crate::cloud_api::status_without_account(&url("")).await?)
}

#[tauri::command]
pub async fn get_credit_usage(days: u32) -> Result<Option<CreditUsage>, String> {
  let days = days.clamp(1, MAX_USAGE_DAYS);
  read("usage", url(&format!("/usage?days={days}"))).await
}

#[tauri::command]
pub async fn get_credit_history(before: Option<String>) -> Result<Option<CreditHistory>, String> {
  let query = before
    .filter(|cursor| !cursor.is_empty() && cursor.len() <= MAX_CURSOR_CHARS)
    .map(|cursor| format!("?before={}", urlencoding::encode(&cursor)))
    .unwrap_or_default();
  read("history", url(&format!("/history{query}"))).await
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn the_balance_reads_as_the_cloud_sends_it() {
    let sent = json!({
      "plan": "pro",
      "unlimited": false,
      "monthly": { "granted": 12000, "used": 1830.5, "left": 10169.5, "resetsAt": "2027-01-01T00:00:00Z" },
      "extra": 2500,
      "gift": { "left": 1500, "endsAt": "2027-12-31T10:00:00Z" },
      "left": 12669.5,
      "rates": { "cloudBrowserHour": 30 },
      "canBuy": true,
      "free": { "state": "active", "weekly": 100, "left": 87, "resetsAt": "2027-01-04T00:00:00Z" }
    });
    let balance: CreditBalance = serde_json::from_value(sent).unwrap();
    assert_eq!(balance.left, 12669.5);
    assert_eq!(balance.monthly.used, 1830.5);
    let shown = serde_json::to_value(&balance).unwrap();
    assert_eq!(shown["monthly"]["resetsAt"], "2027-01-01T00:00:00Z");
    assert_eq!(shown["rates"]["cloudBrowserHour"], 30.0);
    assert_eq!(shown["canBuy"], true);
    assert_eq!(shown["autoTopUp"], serde_json::Value::Null);
    assert_eq!(shown["free"]["resetsAt"], "2027-01-04T00:00:00Z");
    assert_eq!(shown["free"]["left"], 87.0);
    assert_eq!(
      shown["gift"],
      json!({ "left": 1500.0, "endsAt": "2027-12-31T10:00:00Z" })
    );
    let older: CreditBalance = serde_json::from_value(json!({ "monthly": {}, "left": 0 })).unwrap();
    assert_eq!(older.free, None);
    assert_eq!(older.gift, None);
    let waiting: FreeCredits = serde_json::from_value(
      json!({ "state": "available", "weekly": 100, "left": 100, "resetsAt": null }),
    )
    .unwrap();
    assert_eq!((waiting.left, waiting.resets_at), (100.0, None));
  }

  #[test]
  fn the_automatic_top_up_is_shown_without_the_card() {
    let top_up: AutoTopUp = serde_json::from_value(json!({
      "enabled": true, "below": 500, "pack": "credits_2500", "monthlyMaxCents": 10000,
      "spentThisMonthCents": 2500, "card": { "brand": "visa", "last4": "4242" }, "problem": "CARD_DECLINED"
    }))
    .unwrap();
    assert_eq!(top_up.below, 500.0);
    assert_eq!(top_up.problem.as_deref(), Some("CARD_DECLINED"));
    assert!(!serde_json::to_string(&top_up).unwrap().contains("4242"));
  }

  #[test]
  fn a_day_keeps_its_kinds_beside_its_date() {
    let usage: CreditUsage = serde_json::from_value(json!({
      "days": [{ "date": "2026-12-28", "agent": 120, "cloudBrowser": 60.5, "cookieBot": 10, "recipes": 0 }],
      "totals": { "agent": 120, "cloudBrowser": 60.5, "cookieBot": 10, "recipes": 0 },
      "members": null
    }))
    .unwrap();
    assert_eq!(usage.days[0].spend.cloud_browser, 60.5);
    assert!(usage.members.is_none());
    let shown = serde_json::to_value(&usage).unwrap();
    assert_eq!(shown["days"][0]["cookieBot"], 10.0);
    assert_eq!(shown["days"][0]["date"], "2026-12-28");
  }

  #[test]
  fn an_answer_without_a_token_tells_if_the_cloud_has_credits() {
    assert_eq!(offered(401), Some(true));
    assert_eq!(offered(404), Some(false));
    assert_eq!(offered(503), None);
  }

  #[test]
  fn a_cloud_without_the_routes_is_not_an_error() {
    let missing = crate::cloud_errors::classify(404, "Not Found", CREDIT_CODES);
    assert_eq!(known::<CreditBalance>("balance", Err(missing)), Ok(None));
    let down = crate::cloud_errors::classify(500, "", CREDIT_CODES);
    assert!(known::<CreditBalance>("balance", Err(down))
      .unwrap_err()
      .contains("CLOUD_REQUEST_FAILED"));
  }
}
