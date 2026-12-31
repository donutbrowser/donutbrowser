//! The account's credits for the REST API and the MCP server, in their
//! snake_case, and the credits beside the hours they always had.

use crate::cloud_errors::BackendFailure;
use crate::cookie_bot::{CookieBotUsage, RemoteHoursQuota};
use crate::credits::CreditBalance;
use crate::remote_session::RemoteSessionState;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// The credits of the paid month.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct MonthCredits {
  pub granted: f64,
  pub used: f64,
  pub left: f64,
  /// RFC 3339. In the past while a renewal is not paid.
  pub resets_at: Option<String>,
}

/// Credits that Donut gave. They are spent after the monthly ones and before
/// the bought ones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GiftCredits {
  pub left: f64,
  /// RFC 3339. What is left then is gone.
  pub ends_at: String,
}

/// The weekly credits of an account without a plan. They pay for the agent on
/// this computer only, and `left` of the balance does not count them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WeekCredits {
  pub weekly: f64,
  pub left: f64,
  /// RFC 3339. The week starts with the first use, so it is null until then.
  pub resets_at: Option<String>,
  pub state: String,
}

/// The account's credits. An amount has at most one decimal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Credits {
  pub plan: String,
  pub unlimited: bool,
  /// The monthly credits, the gift and the bought ones. They pay for everything.
  pub left: f64,
  pub monthly: MonthCredits,
  /// The gift and the bought credits together. The bought ones do not expire.
  pub extra: f64,
  /// The part of `extra` that is a gift.
  pub gift: Option<GiftCredits>,
  pub free: Option<WeekCredits>,
  /// What an hour of cloud browser costs.
  pub cloud_browser_hour: f64,
}

/// An hour of cloud browser when the cloud does not say.
const CLOUD_BROWSER_HOUR: f64 = 30.0;

fn one_decimal(amount: f64) -> f64 {
  (amount * 10.0).round() / 10.0
}

impl From<CreditBalance> for Credits {
  fn from(balance: CreditBalance) -> Self {
    Self {
      plan: balance.plan,
      unlimited: balance.unlimited,
      left: one_decimal(balance.left),
      monthly: MonthCredits {
        granted: one_decimal(balance.monthly.granted),
        used: one_decimal(balance.monthly.used),
        left: one_decimal(balance.monthly.left),
        resets_at: balance.monthly.resets_at,
      },
      extra: one_decimal(balance.extra),
      gift: balance.gift.map(|gift| GiftCredits {
        left: one_decimal(gift.left),
        ends_at: gift.ends_at,
      }),
      free: balance.free.map(|free| WeekCredits {
        weekly: one_decimal(free.weekly),
        left: one_decimal(free.left),
        resets_at: free.resets_at,
        state: free.state,
      }),
      cloud_browser_hour: balance
        .rates
        .map_or(CLOUD_BROWSER_HOUR, |rates| rates.cloud_browser_hour),
    }
  }
}

/// The rate of the last read, and whose it was: listing sessions every second
/// does not read the balance every second.
static RATE: Mutex<Option<f64>> = Mutex::new(None);

/// The account's credits, or `None` for a cloud without them.
pub async fn read() -> Result<Option<Credits>, BackendFailure> {
  let credits = crate::credits::balance().await?.map(Credits::from);
  if let Ok(mut rate) = RATE.lock() {
    *rate = credits.as_ref().map(|credits| credits.cloud_browser_hour);
  }
  Ok(credits)
}

/// What an hour costs; `None` when the cloud has no credits or does not answer.
async fn rate() -> Option<f64> {
  if let Some(known) = RATE.lock().ok().and_then(|rate| *rate) {
    return Some(known);
  }
  read()
    .await
    .ok()
    .flatten()
    .map(|credits| credits.cloud_browser_hour)
}

fn hours_cost(hours: f64, rate: f64) -> f64 {
  one_decimal(hours * rate)
}

/// Started minutes, at the price of an hour.
fn seconds_cost(seconds: u64, rate: f64) -> f64 {
  one_decimal(seconds.div_ceil(60) as f64 * rate / 60.0)
}

/// The hours, with the credits beside them. A failed read of the credits does
/// not fail the hours.
pub async fn remote_hours() -> Result<RemoteHoursQuota, crate::cookie_bot::CookieBotError> {
  let (quota, credits) = tokio::join!(crate::cookie_bot::remote_hours_quota(), read());
  let mut quota = quota?;
  quota.credits = credits.ok().flatten();
  Ok(quota)
}

fn price_usage(usage: &mut CookieBotUsage, rate: f64) {
  usage.credits_used = Some(hours_cost(usage.used_hours, rate));
  for member in &mut usage.members {
    member.credits_used = Some(hours_cost(member.used_hours, rate));
  }
  for profile in &mut usage.profiles {
    profile.credits_used = Some(hours_cost(profile.bot_hours, rate));
  }
}

pub async fn cookie_bot_usage(
  period: Option<&str>,
) -> Result<CookieBotUsage, crate::cookie_bot::CookieBotError> {
  let mut usage = crate::cookie_bot::team_usage(period).await?;
  if let Some(rate) = rate().await {
    price_usage(&mut usage, rate);
  }
  Ok(usage)
}

/// The sessions with what each cost so far.
pub async fn priced(mut sessions: Vec<RemoteSessionState>) -> Vec<RemoteSessionState> {
  if sessions.iter().all(|s| s.billed_seconds.is_none()) {
    return sessions;
  }
  let Some(rate) = rate().await else {
    return sessions;
  };
  for session in &mut sessions {
    session.credits_used = session
      .billed_seconds
      .map(|seconds| seconds_cost(seconds, rate));
  }
  sessions
}

pub async fn priced_one(session: RemoteSessionState) -> RemoteSessionState {
  let mut priced = priced(vec![session]).await;
  priced.remove(0)
}

/// What a finished session of `seconds` cost.
pub async fn session_cost(seconds: u64) -> Option<f64> {
  rate().await.map(|rate| seconds_cost(seconds, rate))
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn the_credits_read_as_the_api_says_them() {
    let balance: CreditBalance = serde_json::from_value(json!({
      "plan": "pro",
      "unlimited": false,
      "monthly": { "granted": 9166.67, "used": 6410, "left": 2756.67, "resetsAt": "2027-01-15T00:19:45.000Z" },
      "extra": 3500,
      "gift": { "left": 1000.04, "endsAt": "2027-12-31T10:00:00.000Z" },
      "left": 6256.67,
      "rates": { "cloudBrowserHour": 30 },
      "canBuy": true,
      "autoTopUp": { "enabled": true, "card": { "last4": "4242" } },
      "free": null
    }))
    .unwrap();
    assert_eq!(
      serde_json::to_value(Credits::from(balance)).unwrap(),
      json!({
        "plan": "pro",
        "unlimited": false,
        "left": 6256.7,
        "monthly": { "granted": 9166.7, "used": 6410.0, "left": 2756.7, "resets_at": "2027-01-15T00:19:45.000Z" },
        "extra": 3500.0,
        "gift": { "left": 1000.0, "ends_at": "2027-12-31T10:00:00.000Z" },
        "free": null,
        "cloud_browser_hour": 30.0
      })
    );
    let free: CreditBalance = serde_json::from_value(json!({
      "monthly": {},
      "left": 0,
      "free": { "weekly": 100, "left": 63.6, "resetsAt": "2027-01-04T00:00:00.000Z", "state": "active" }
    }))
    .unwrap();
    let free = Credits::from(free);
    assert_eq!(free.free.unwrap().left, 63.6);
    assert_eq!(free.cloud_browser_hour, CLOUD_BROWSER_HOUR);
    assert_eq!(free.gift, None);
  }

  #[test]
  fn a_session_costs_its_started_minutes() {
    assert_eq!(seconds_cost(0, 30.0), 0.0);
    assert_eq!(seconds_cost(1, 30.0), 0.5);
    assert_eq!(seconds_cost(60, 30.0), 0.5);
    assert_eq!(seconds_cost(1830, 30.0), 15.5);
  }

  #[test]
  fn usage_has_the_credits_of_each_hour_count() {
    let mut usage: CookieBotUsage = serde_json::from_value(json!({
      "period": "2026-12",
      "used_hours": 12.5,
      "members": [{ "user_id": "u", "email": "u@example.com", "used_hours": 2.51 }],
      "profiles": [{ "profile_id": "p", "bot_hours": 0.5 }]
    }))
    .unwrap();
    assert_eq!(usage.credits_used, None);
    price_usage(&mut usage, 30.0);
    assert_eq!(usage.credits_used, Some(375.0));
    assert_eq!(usage.members[0].credits_used, Some(75.3));
    assert_eq!(usage.profiles[0].credits_used, Some(15.0));
  }
}
