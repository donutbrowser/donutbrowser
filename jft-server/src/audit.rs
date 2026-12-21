//! The audit log. The request middleware writes one entry for every mutating
//! request, whatever its outcome; the auth extractor fills in the actor and
//! handlers name the action and its target.

use std::sync::{Arc, Mutex};

use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::middleware::ClientIp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditResult {
  Success,
  Denied,
  Failure,
}

impl AuditResult {
  pub fn from_status(status: u16) -> Self {
    match status {
      200..=399 => Self::Success,
      401 | 403 | 429 => Self::Denied,
      _ => Self::Failure,
    }
  }

  pub fn as_str(self) -> &'static str {
    match self {
      Self::Success => "success",
      Self::Denied => "denied",
      Self::Failure => "failure",
    }
  }
}

#[derive(Default, Debug)]
struct Entry {
  actor_user_id: Option<Uuid>,
  actor_api_key_id: Option<Uuid>,
  actor_label: Option<String>,
  org_id: Option<Uuid>,
  action: Option<String>,
  target_type: Option<String>,
  target_id: Option<String>,
  details: Option<Value>,
  skip_on_success: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Audit(Arc<Mutex<Entry>>);

impl Audit {
  fn with(&self, f: impl FnOnce(&mut Entry)) {
    if let Ok(mut entry) = self.0.lock() {
      f(&mut entry);
    }
  }

  pub fn actor(&self, user: Option<Uuid>, api_key: Option<Uuid>, label: &str, org: Option<Uuid>) {
    self.with(|e| {
      e.actor_user_id = user;
      e.actor_api_key_id = api_key;
      e.actor_label = Some(label.to_string());
      if e.org_id.is_none() {
        e.org_id = org;
      }
    });
  }

  pub fn action(&self, action: &str) -> &Self {
    self.with(|e| e.action = Some(action.to_string()));
    self
  }

  pub fn target(&self, kind: &str, id: impl ToString) -> &Self {
    self.with(|e| {
      e.target_type = Some(kind.to_string());
      e.target_id = Some(id.to_string());
    });
    self
  }

  pub fn org(&self, org: Uuid) -> &Self {
    self.with(|e| e.org_id = Some(org));
    self
  }

  pub fn details(&self, details: Value) -> &Self {
    self.with(|e| e.details = Some(details));
    self
  }

  pub fn has_action(&self) -> bool {
    self.0.lock().map(|e| e.action.is_some()).unwrap_or(false)
  }

  /// Leaves no entry for this request when it succeeds: liveness pings
  /// (heartbeats) would otherwise drown the log. Failures are still written.
  pub fn skip_on_success(&self) {
    self.with(|e| e.skip_on_success = true);
  }

  pub fn skips(&self, result: AuditResult) -> bool {
    result == AuditResult::Success && self.0.lock().map(|e| e.skip_on_success).unwrap_or(false)
  }

  #[allow(clippy::too_many_arguments)]
  pub async fn write(
    &self,
    db: &PgPool,
    default_action: &str,
    result: AuditResult,
    request_id: &str,
    ip: &ClientIp,
    method: &str,
    path: &str,
    status: u16,
  ) -> Result<(), sqlx::Error> {
    let entry = {
      let guard = self
        .0
        .lock()
        .map_err(|_| sqlx::Error::Protocol("audit lock poisoned".into()))?;
      Entry {
        actor_user_id: guard.actor_user_id,
        actor_api_key_id: guard.actor_api_key_id,
        actor_label: guard.actor_label.clone(),
        org_id: guard.org_id,
        action: guard.action.clone(),
        target_type: guard.target_type.clone(),
        target_id: guard.target_id.clone(),
        details: guard.details.clone(),
        skip_on_success: guard.skip_on_success,
      }
    };
    sqlx::query(
      "INSERT INTO audit_log (actor_user_id, actor_api_key_id, actor_label, org_id, action, \
       target_type, target_id, request_id, ip, method, path, status, result, details) \
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
    )
    .bind(entry.actor_user_id)
    .bind(entry.actor_api_key_id)
    .bind(entry.actor_label)
    .bind(entry.org_id)
    .bind(entry.action.unwrap_or_else(|| default_action.to_string()))
    .bind(entry.target_type)
    .bind(entry.target_id)
    .bind(request_id)
    .bind(ip.0.map(|ip| ip.to_string()))
    .bind(method)
    .bind(path)
    .bind(i32::from(status))
    .bind(result.as_str())
    .bind(entry.details)
    .execute(db)
    .await?;
    Ok(())
  }
}

/// An entry written outside a request (CLI tools).
pub async fn record_system(
  db: &PgPool,
  action: &str,
  target_type: &str,
  target_id: &str,
  result: AuditResult,
  details: Option<Value>,
) -> Result<(), sqlx::Error> {
  sqlx::query(
    "INSERT INTO audit_log (actor_label, action, target_type, target_id, result, details) \
     VALUES ('cli', $1, $2, $3, $4, $5)",
  )
  .bind(action)
  .bind(target_type)
  .bind(target_id)
  .bind(result.as_str())
  .bind(details)
  .execute(db)
  .await?;
  Ok(())
}
