//! Organization policies: rules an organization sets for its members. Each one
//! is enforced where its action happens (profile export, profile browsers, API
//! key creation, sync tokens, session lifetime), not only shown.

use axum::Extension;
use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::Principal;
use crate::error::{ApiJson, ApiPath, AppError, AppResult};
use crate::rbac::Permission;
use crate::routes::orgs::fetch_org;
use crate::util::validate_name;

#[derive(Serialize, ToSchema, sqlx::FromRow, Clone, Debug)]
pub struct OrgPolicies {
  pub org_id: Uuid,
  /// Profiles can be exported (`GET .../profiles/{id}/export`).
  pub allow_profile_export: bool,
  /// Members can create API keys.
  pub allow_api_keys: bool,
  /// Members can get donut-sync tokens.
  pub allow_sync: bool,
  /// Browsers a profile may name; `null`: any browser.
  pub allowed_browsers: Option<Vec<String>>,
  /// Lifetime of a member's new session, in hours; `null`: the server's session lifetime.
  pub max_session_hours: Option<i32>,
  pub updated_by: Option<Uuid>,
  /// `null` while the organization runs on the defaults.
  pub updated_at: Option<DateTime<Utc>>,
}

impl OrgPolicies {
  pub fn defaults(org_id: Uuid) -> Self {
    Self {
      org_id,
      allow_profile_export: true,
      allow_api_keys: true,
      allow_sync: true,
      allowed_browsers: None,
      max_session_hours: None,
      updated_by: None,
      updated_at: None,
    }
  }

  /// A profile may name this browser.
  pub fn check_browser(&self, browser: &str) -> AppResult<()> {
    match &self.allowed_browsers {
      Some(allowed) if !allowed.iter().any(|b| b == browser) => Err(AppError::validation(format!(
        "browser '{browser}' is not allowed by the organization's policy (allowed: {})",
        allowed.join(", ")
      ))),
      _ => Ok(()),
    }
  }

  pub fn require_profile_export(&self) -> AppResult<()> {
    if self.allow_profile_export {
      Ok(())
    } else {
      Err(AppError::forbidden(
        "Profile export is disabled by the organization's policy",
      ))
    }
  }

  pub fn require_api_keys(&self) -> AppResult<()> {
    if self.allow_api_keys {
      Ok(())
    } else {
      Err(AppError::forbidden(
        "API keys are disabled by the organization's policy",
      ))
    }
  }

  pub fn require_sync(&self) -> AppResult<()> {
    if self.allow_sync {
      Ok(())
    } else {
      Err(AppError::forbidden(
        "Sync is disabled by the organization's policy",
      ))
    }
  }
}

/// The organization's policies, or the defaults when none were set.
pub async fn load<'e, E: sqlx::PgExecutor<'e>>(
  executor: E,
  org_id: Uuid,
) -> Result<OrgPolicies, sqlx::Error> {
  let row: Option<OrgPolicies> = sqlx::query_as(
    "SELECT org_id, allow_profile_export, allow_api_keys, allow_sync, allowed_browsers, \
     max_session_hours, updated_by, updated_at FROM org_policies WHERE org_id = $1",
  )
  .bind(org_id)
  .fetch_optional(executor)
  .await?;
  Ok(row.unwrap_or_else(|| OrgPolicies::defaults(org_id)))
}

/// The session lifetime cap for a user's organization, in hours, if any.
pub async fn max_session_hours(
  db: &sqlx::PgPool,
  user_id: Uuid,
) -> Result<Option<i32>, sqlx::Error> {
  let row: Option<(Option<i32>,)> = sqlx::query_as(
    "SELECT p.max_session_hours FROM users u JOIN org_policies p ON p.org_id = u.org_id WHERE u.id = $1",
  )
  .bind(user_id)
  .fetch_optional(db)
  .await?;
  Ok(row.and_then(|(hours,)| hours))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/policies", tag = "policies", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)),
  responses((status = 200, description = "The policies every member is held to", body = OrgPolicies),
            (status = 403, body = crate::error::ErrorBody), (status = 404, body = crate::error::ErrorBody)))]
pub async fn get_policies(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<OrgPolicies>> {
  principal.require_org(org_id)?;
  fetch_org(&state.db, org_id).await?;
  Ok(Json(load(&state.db, org_id).await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PoliciesInput {
  pub allow_profile_export: bool,
  pub allow_api_keys: bool,
  pub allow_sync: bool,
  /// `null`: any browser; otherwise 1 to 50 browser names.
  pub allowed_browsers: Option<Vec<String>>,
  /// 1 to 8760 hours; `null`: the server's session lifetime.
  pub max_session_hours: Option<i32>,
}

fn validate_browsers(browsers: Option<Vec<String>>) -> AppResult<Option<Vec<String>>> {
  let Some(browsers) = browsers else {
    return Ok(None);
  };
  let mut names = Vec::with_capacity(browsers.len());
  for browser in &browsers {
    names.push(validate_name("browser", browser, 64)?);
  }
  names.sort();
  names.dedup();
  if names.is_empty() || names.len() > 50 {
    return Err(AppError::validation(
      "allowed_browsers is null (any browser) or 1 to 50 names",
    ));
  }
  Ok(Some(names))
}

#[utoipa::path(put, path = "/api/v1/orgs/{org_id}/policies", tag = "policies", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = PoliciesInput,
  responses((status = 200, body = OrgPolicies),
            (status = 403, description = "Missing policies.manage", body = crate::error::ErrorBody),
            (status = 422, body = crate::error::ErrorBody)))]
pub async fn set_policies(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<PoliciesInput>,
) -> AppResult<Json<OrgPolicies>> {
  audit
    .action("policy.update")
    .org(org_id)
    .target("organization", org_id);
  principal.require_org_permission(org_id, Permission::PoliciesManage)?;
  fetch_org(&state.db, org_id).await?;
  let browsers = validate_browsers(body.allowed_browsers)?;
  if body
    .max_session_hours
    .is_some_and(|h| !(1..=8760).contains(&h))
  {
    return Err(AppError::validation(
      "max_session_hours must be 1 to 8760, or null",
    ));
  }
  let policies: OrgPolicies = sqlx::query_as(
    "INSERT INTO org_policies (org_id, allow_profile_export, allow_api_keys, allow_sync, allowed_browsers, \
       max_session_hours, updated_by) VALUES ($1,$2,$3,$4,$5,$6,$7) \
     ON CONFLICT (org_id) DO UPDATE SET allow_profile_export = EXCLUDED.allow_profile_export, \
       allow_api_keys = EXCLUDED.allow_api_keys, allow_sync = EXCLUDED.allow_sync, \
       allowed_browsers = EXCLUDED.allowed_browsers, max_session_hours = EXCLUDED.max_session_hours, \
       updated_by = EXCLUDED.updated_by, updated_at = now() \
     RETURNING org_id, allow_profile_export, allow_api_keys, allow_sync, allowed_browsers, \
       max_session_hours, updated_by, updated_at",
  )
  .bind(org_id)
  .bind(body.allow_profile_export)
  .bind(body.allow_api_keys)
  .bind(body.allow_sync)
  .bind(&browsers)
  .bind(body.max_session_hours)
  .bind(principal.user_id)
  .fetch_one(&state.db)
  .await?;
  audit.details(serde_json::json!({
    "allow_profile_export": policies.allow_profile_export,
    "allow_api_keys": policies.allow_api_keys,
    "allow_sync": policies.allow_sync,
    "allowed_browsers": policies.allowed_browsers,
    "max_session_hours": policies.max_session_hours,
  }));
  Ok(Json(policies))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn browser_list_restricts_only_when_set() {
    let mut policies = OrgPolicies::defaults(Uuid::nil());
    assert!(policies.check_browser("anything").is_ok());
    policies.allowed_browsers = Some(vec!["chromium".into(), "wayfern".into()]);
    assert!(policies.check_browser("chromium").is_ok());
    assert!(policies.check_browser("camoufox").is_err());
    assert!(policies.check_browser("").is_err());
  }

  #[test]
  fn browser_names_are_trimmed_deduplicated_and_bounded() {
    assert_eq!(validate_browsers(None).unwrap(), None);
    assert_eq!(
      validate_browsers(Some(vec![
        " wayfern ".into(),
        "chromium".into(),
        "wayfern".into()
      ]))
      .unwrap(),
      Some(vec!["chromium".to_string(), "wayfern".to_string()])
    );
    assert!(validate_browsers(Some(vec![])).is_err());
    assert!(validate_browsers(Some(vec!["  ".into()])).is_err());
  }
}
