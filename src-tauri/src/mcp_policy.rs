//! Limits the relay sends with its greeting. Every field is optional: a feature
//! whose policy has not arrived answers that it is unavailable.

use serde::Deserialize;
use std::sync::RwLock;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BridgePolicy {
  /// How long one relayed call may take before its caller gives up.
  pub call_budget_ms: Option<u64>,
  pub transfer: Option<TransferPolicy>,
  pub secrets: Option<SecretPolicy>,
  pub redact: Option<RedactPolicy>,
  pub jobs: Option<JobPolicy>,
  pub scratch: Option<ScratchPolicy>,
  /// Input newer than this means the person is at the profile now.
  pub human_active_seconds: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TransferPolicy {
  pub ttl_seconds: u64,
  pub max_bytes: u64,
  pub max_open: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SecretPolicy {
  pub ttl_seconds: u64,
  pub max_per_session: usize,
  pub max_bytes: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct RedactPolicy {
  pub patterns: Vec<RedactPattern>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct RedactPattern {
  pub name: String,
  pub regex: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScratchPolicy {
  /// A temporary cloud browser is stopped and deleted after this long.
  pub ttl_seconds: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobPolicy {
  pub ttl_seconds: u64,
  pub max_running: usize,
  pub max_seconds: u64,
}

static POLICY: RwLock<Option<BridgePolicy>> = RwLock::new(None);

/// Keeps the policy of the latest greeting. A greeting without one leaves the
/// last known policy in place.
pub fn set_from_greeting(greeting: &serde_json::Value) {
  let Some(value) = greeting.get("policy") else {
    return;
  };
  match serde_json::from_value::<BridgePolicy>(value.clone()) {
    Ok(policy) => {
      *POLICY
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(policy);
    }
    Err(e) => log::warn!("Remote control policy not read err=\"{e}\""),
  }
}

pub fn current() -> BridgePolicy {
  POLICY
    .read()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .clone()
    .unwrap_or_default()
}

/// How long a call may wait for something before it must answer, leaving the
/// rest of the relay's budget for the answer itself.
pub fn call_budget() -> Option<std::time::Duration> {
  current()
    .call_budget_ms
    .map(std::time::Duration::from_millis)
}

#[cfg(test)]
pub fn set_for_test(policy: Option<BridgePolicy>) {
  *POLICY
    .write()
    .unwrap_or_else(std::sync::PoisonError::into_inner) = policy;
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_greeting_policy_is_read_and_unknown_fields_are_ignored() {
    let greeting = serde_json::json!({
      "t": "hello",
      "policy": {
        "callBudgetMs": 75000,
        "transfer": { "ttlSeconds": 600, "maxBytes": 95000000, "maxOpen": 32 },
        "secrets": { "ttlSeconds": 3600, "maxPerSession": 64, "maxBytes": 65536 },
        "redact": { "patterns": [{ "name": "email", "regex": "x" }] },
        "jobs": { "ttlSeconds": 900, "maxRunning": 4, "maxSeconds": 600 },
        "humanActiveSeconds": 60,
        "later": true
      }
    });
    let policy: BridgePolicy = serde_json::from_value(greeting["policy"].clone()).unwrap();
    assert_eq!(policy.call_budget_ms, Some(75_000));
    assert_eq!(policy.transfer.unwrap().max_open, 32);
    assert_eq!(policy.redact.unwrap().patterns[0].name, "email");
    assert_eq!(policy.human_active_seconds, Some(60));

    let partial: BridgePolicy = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(partial, BridgePolicy::default());
  }
}
