//! What a session test run records. Cookie values have no field anywhere in
//! here: a cookie is kept as its name and attributes only, so no report,
//! export or log can carry a value by accident.

use serde::{Deserialize, Serialize};

pub fn now_ms() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|d| d.as_millis() as u64)
    .unwrap_or(0)
}

/// A refused input: which field, and a reason code the UI translates
/// (`sessionTests.reasons.<reason>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
  pub field: String,
  pub reason: &'static str,
}

impl Invalid {
  pub fn new(field: impl Into<String>, reason: &'static str) -> Self {
    Self {
      field: field.into(),
      reason,
    }
  }

  pub fn to_error(&self) -> String {
    serde_json::json!({
      "code": "SESSION_TEST_INVALID",
      "params": { "field": self.field, "reason": self.reason }
    })
    .to_string()
  }
}

pub fn not_found(kind: &str) -> String {
  serde_json::json!({ "code": "SESSION_TEST_NOT_FOUND", "params": { "kind": kind } }).to_string()
}

pub fn storage_failed(detail: impl std::fmt::Display) -> String {
  crate::backend_error_with_detail("SESSION_TEST_STORAGE_FAILED", detail)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SameSite {
  Strict,
  Lax,
  None,
  /// No SameSite attribute: Chromium then treats the cookie as Lax.
  Unspecified,
}

impl SameSite {
  pub fn from_cdp(value: Option<&str>) -> Self {
    match value {
      Some("Strict") => SameSite::Strict,
      Some("Lax") => SameSite::Lax,
      Some("None") => SameSite::None,
      _ => SameSite::Unspecified,
    }
  }

  pub fn as_str(self) -> &'static str {
    match self {
      SameSite::Strict => "strict",
      SameSite::Lax => "lax",
      SameSite::None => "none",
      SameSite::Unspecified => "unspecified",
    }
  }
}

/// A cookie as a check saw it: name and attributes, never the value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservedCookie {
  pub name: String,
  pub domain: String,
  pub path: String,
  pub secure: bool,
  pub http_only: bool,
  pub same_site: SameSite,
  pub session: bool,
  pub host_only: bool,
  /// Seconds from the check until the cookie expires; `None` for a session
  /// cookie.
  #[serde(default)]
  pub expires_in_secs: Option<i64>,
  /// Whether the page's script can read it (`document.cookie`), when the
  /// check asked.
  #[serde(default)]
  pub js_visible: Option<bool>,
}

impl ObservedCookie {
  /// Build from one entry of CDP `Storage.getCookies`. The `value` field of
  /// the entry is never read.
  pub fn from_cdp(cookie: &serde_json::Value, now_secs: f64) -> Option<Self> {
    let name = cookie.get("name")?.as_str()?.to_string();
    let domain = cookie
      .get("domain")
      .and_then(|v| v.as_str())
      .unwrap_or_default()
      .to_string();
    let session = cookie
      .get("session")
      .and_then(|v| v.as_bool())
      .unwrap_or(false);
    let expires = cookie.get("expires").and_then(|v| v.as_f64());
    Some(ObservedCookie {
      name,
      host_only: !domain.starts_with('.'),
      domain,
      path: cookie
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("/")
        .to_string(),
      secure: cookie
        .get("secure")
        .and_then(|v| v.as_bool())
        .unwrap_or(false),
      http_only: cookie
        .get("httpOnly")
        .and_then(|v| v.as_bool())
        .unwrap_or(false),
      same_site: SameSite::from_cdp(cookie.get("sameSite").and_then(|v| v.as_str())),
      session,
      expires_in_secs: match (session, expires) {
        (false, Some(at)) if at > 0.0 => Some((at - now_secs).round() as i64),
        _ => None,
      },
      js_visible: None,
    })
  }

  /// The domain without the leading dot a domain cookie carries.
  pub fn bare_domain(&self) -> &str {
    self.domain.trim_start_matches('.')
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
  Passed,
  Failed,
  /// A technical failure (browser, connection), not a failed check.
  Error,
  Skipped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepResult {
  pub index: usize,
  /// The step type, as in the scenario JSON.
  pub kind: String,
  /// What the step acted on: a selector, a cookie name, or a URL without its
  /// query and fragment. Never a filled-in value.
  pub label: String,
  pub status: StepStatus,
  pub duration_ms: u64,
  /// Why it failed, as a reason code (`cookie_missing`, `attribute:secure`).
  #[serde(default)]
  pub reason: Option<String>,
  #[serde(default)]
  pub observed: Vec<ObservedCookie>,
}

/// A request the allowlist refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Violation {
  pub host: String,
  pub scheme: String,
  #[serde(default)]
  pub port: Option<u16>,
  pub reason: super::allowlist::BlockReason,
  /// The request was a redirect hop.
  pub redirect: bool,
  pub resource_type: String,
  /// The step that was running, if any.
  #[serde(default)]
  pub step: Option<usize>,
  pub at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
  Queued,
  Running,
  Paused,
  Passed,
  Failed,
  Error,
  Stopped,
  TimedOut,
}

impl RunStatus {
  pub fn is_finished(self) -> bool {
    !matches!(
      self,
      RunStatus::Queued | RunStatus::Running | RunStatus::Paused
    )
  }

  pub fn as_str(self) -> &'static str {
    match self {
      RunStatus::Queued => "queued",
      RunStatus::Running => "running",
      RunStatus::Paused => "paused",
      RunStatus::Passed => "passed",
      RunStatus::Failed => "failed",
      RunStatus::Error => "error",
      RunStatus::Stopped => "stopped",
      RunStatus::TimedOut => "timed_out",
    }
  }
}

/// One profile's part of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileRun {
  pub profile_id: String,
  pub status: RunStatus,
  pub attempts: u32,
  #[serde(default)]
  pub started_at: Option<u64>,
  #[serde(default)]
  pub finished_at: Option<u64>,
  #[serde(default)]
  pub steps: Vec<StepResult>,
  #[serde(default)]
  pub violations: Vec<Violation>,
  /// A technical failure, as a backend error code JSON.
  #[serde(default)]
  pub error: Option<String>,
}

impl ProfileRun {
  pub fn queued(profile_id: &str) -> Self {
    Self {
      profile_id: profile_id.to_string(),
      status: RunStatus::Queued,
      attempts: 0,
      started_at: None,
      finished_at: None,
      steps: Vec::new(),
      violations: Vec::new(),
      error: None,
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
  Manual,
  Schedule,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRun {
  pub id: String,
  pub task_id: String,
  pub task_name: String,
  pub scenario_id: String,
  pub scenario_name: String,
  pub trigger: Trigger,
  pub status: RunStatus,
  pub queued_at: u64,
  #[serde(default)]
  pub started_at: Option<u64>,
  #[serde(default)]
  pub finished_at: Option<u64>,
  #[serde(default)]
  pub profiles: Vec<ProfileRun>,
}

impl SessionRun {
  pub fn duration_ms(&self) -> Option<u64> {
    Some(self.finished_at?.saturating_sub(self.started_at?))
  }

  pub fn check_counts(&self) -> (usize, usize) {
    self
      .profiles
      .iter()
      .flat_map(|p| p.steps.iter())
      .fold((0, 0), |(passed, failed), step| match step.status {
        StepStatus::Passed => (passed + 1, failed),
        StepStatus::Failed | StepStatus::Error => (passed, failed + 1),
        StepStatus::Skipped => (passed, failed),
      })
  }

  pub fn violation_count(&self) -> usize {
    self.profiles.iter().map(|p| p.violations.len()).sum()
  }

  /// The run's status from its profiles once all of them are done.
  pub fn settle(&mut self) {
    let statuses: Vec<RunStatus> = self.profiles.iter().map(|p| p.status).collect();
    self.status = if statuses.contains(&RunStatus::Stopped) {
      RunStatus::Stopped
    } else if statuses.contains(&RunStatus::TimedOut) {
      RunStatus::TimedOut
    } else if statuses.contains(&RunStatus::Error) {
      RunStatus::Error
    } else if statuses.contains(&RunStatus::Failed) {
      RunStatus::Failed
    } else {
      RunStatus::Passed
    };
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_cdp_cookie_keeps_its_attributes_and_drops_its_value() {
    let cdp = serde_json::json!({
      "name": "sid",
      "value": "s3cr3t-value",
      "domain": ".example.com",
      "path": "/app",
      "expires": 1_000_100.4,
      "size": 18,
      "httpOnly": true,
      "secure": true,
      "session": false,
      "sameSite": "Lax",
    });
    let cookie = ObservedCookie::from_cdp(&cdp, 1_000_000.0).unwrap();
    assert_eq!(cookie.name, "sid");
    assert_eq!(cookie.bare_domain(), "example.com");
    assert!(!cookie.host_only);
    assert_eq!(cookie.path, "/app");
    assert!(cookie.secure && cookie.http_only && !cookie.session);
    assert_eq!(cookie.same_site, SameSite::Lax);
    assert_eq!(cookie.expires_in_secs, Some(100));
    let json = serde_json::to_string(&cookie).unwrap();
    assert!(!json.contains("s3cr3t-value"), "{json}");

    let session = ObservedCookie::from_cdp(
      &serde_json::json!({ "name": "s", "value": "v", "domain": "127.0.0.1", "expires": -1, "session": true }),
      0.0,
    )
    .unwrap();
    assert!(session.session && session.host_only);
    assert_eq!(session.expires_in_secs, None);
    assert_eq!(session.same_site, SameSite::Unspecified);
  }

  #[test]
  fn a_run_settles_on_its_worst_profile() {
    let mut run = SessionRun {
      id: "r".into(),
      task_id: "t".into(),
      task_name: "n".into(),
      scenario_id: "s".into(),
      scenario_name: "s".into(),
      trigger: Trigger::Manual,
      status: RunStatus::Running,
      queued_at: 0,
      started_at: Some(10),
      finished_at: Some(40),
      profiles: vec![ProfileRun::queued("a"), ProfileRun::queued("b")],
    };
    run.profiles[0].status = RunStatus::Passed;
    run.profiles[1].status = RunStatus::Failed;
    run.settle();
    assert_eq!(run.status, RunStatus::Failed);
    run.profiles[0].status = RunStatus::Error;
    run.settle();
    assert_eq!(run.status, RunStatus::Error);
    run.profiles[1].status = RunStatus::Stopped;
    run.settle();
    assert_eq!(run.status, RunStatus::Stopped);
    assert_eq!(run.duration_ms(), Some(30));
  }
}
