//! donut-sync integration, without changing donut-sync.
//!
//! 1. `POST /api/v1/sync/token` issues an RS256 JWT that donut-sync accepts in
//!    its `SYNC_JWT_PUBLIC_KEY` mode: `scope: "sync"`, `sub`, `prefix`
//!    (`users/{id}/`), `profileLimit`, `exp`.
//! 2. With donut-sync's `BACKEND_INTERNAL_URL` pointing here and
//!    `BACKEND_INTERNAL_KEY` = `JFT_SYNC_BACKEND_KEY`, donut-sync asks
//!    `POST /api/auth/internal/team-scope` on every request (30 s cache), and
//!    this server answers with the organization's namespace, the member's
//!    team role, group limits and the organization's profile limit. A disabled,
//!    deleted or moved user loses the organization's data within that cache
//!    time even though their token has not expired.
//! 3. `POST /api/auth/internal/profile-usage` records the profile count
//!    donut-sync reports for a namespace.

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::tokens::{ISSUER, SyncClaims};
use crate::auth::{Principal, RoleRef, load_user};
use crate::config::SyncNamespaceMode;
use crate::error::{ApiJson, AppError, AppResult};
use crate::quota::{QuotaKind, QuotaScope};
use crate::rbac::{BuiltinRole, PermSet, Permission};
use crate::util::constant_time_eq;

/// The donut-sync namespace of an organization: `users/{org_id}/`.
pub fn org_namespace(org_id: Uuid) -> String {
  format!("users/{org_id}/")
}

/// donut-sync's team roles: owner, admin, member, launcher. A launcher runs
/// profiles and syncs what a session changes, never settings.
pub fn team_role(role: &RoleRef, permissions: PermSet) -> &'static str {
  if *role == RoleRef::Builtin(BuiltinRole::OrgOwner) {
    "owner"
  } else if permissions.contains(Permission::UsersManage) {
    "admin"
  } else if permissions.contains(Permission::ProfilesEdit)
    || permissions.contains(Permission::ProfilesCreate)
  {
    "member"
  } else {
    "launcher"
  }
}

async fn org_profile_limit(db: &sqlx::PgPool, org_id: Uuid) -> AppResult<i64> {
  let mut conn = db.acquire().await?;
  Ok(
    crate::quota::limit_of(&mut conn, QuotaKind::Profiles, QuotaScope::Org, org_id)
      .await?
      .unwrap_or(0),
  )
}

#[derive(Deserialize, ToSchema, Default)]
pub struct SyncTokenRequest {
  /// Token lifetime; defaults to JFT_SYNC_TOKEN_TTL_SECS, capped by JFT_SYNC_TOKEN_MAX_TTL_SECS.
  pub ttl_seconds: Option<u64>,
  pub device_id: Option<Uuid>,
}

#[derive(Serialize, ToSchema)]
pub struct SyncToken {
  /// Bearer token for donut-sync. Put it in the app's self-hosted sync settings.
  pub token: String,
  pub expires_at: DateTime<Utc>,
  /// The donut-sync address (JFT_SYNC_PUBLIC_URL), when configured.
  pub sync_url: Option<String>,
  /// Where this member's data lives in the bucket.
  pub namespace: String,
  /// team-scope or token.
  pub mode: &'static str,
  pub team_role: &'static str,
}

#[utoipa::path(post, path = "/api/v1/sync/token", tag = "sync", security(("bearer" = []), ("api_key" = [])),
  request_body = SyncTokenRequest,
  responses((status = 200, body = SyncToken),
            (status = 403, description = "No organization, or missing profiles.view", body = crate::error::ErrorBody),
            (status = 404, description = "Sync tokens are not configured (JFT_SYNC_JWT_PRIVATE_KEY)", body = crate::error::ErrorBody)))]
pub async fn issue_token(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  body: Option<ApiJson<SyncTokenRequest>>,
) -> AppResult<Json<SyncToken>> {
  audit.action("sync.token_issue");
  let signer = state.sync_signer.as_ref().ok_or_else(|| {
    AppError::NotFound("sync tokens are not configured on this server".to_string())
  })?;
  let org_id = principal.org_id.ok_or_else(|| {
    AppError::forbidden("Sync belongs to an organization; Super Administrators have none")
  })?;
  principal.require(Permission::ProfilesView)?;
  crate::routes::policies::load(&state.db, org_id)
    .await?
    .require_sync()?;
  let body = body.map(|ApiJson(b)| b).unwrap_or_default();
  let ttl = body
    .ttl_seconds
    .unwrap_or(state.config.sync_token_ttl.as_secs())
    .clamp(60, state.config.sync_token_max_ttl.as_secs());
  if let Some(device) = body.device_id {
    let found: Option<(i32,)> = sqlx::query_as(
      "SELECT 1::int FROM devices WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(device)
    .bind(principal.user_id)
    .fetch_optional(&state.db)
    .await?;
    if found.is_none() {
      return Err(AppError::forbidden(
        "The device is not yours or was revoked",
      ));
    }
  }
  let role = team_role(&principal.role, principal.permissions);
  let (prefix, mode) = match state.config.sync_namespace_mode {
    // donut-sync moves the member into the organization's namespace after
    // asking /api/auth/internal/team-scope; the token itself names only the
    // member's own (empty) namespace, so a revoked member reaches nothing.
    SyncNamespaceMode::TeamScope => (format!("users/{}/", principal.user_id), "team-scope"),
    SyncNamespaceMode::Token => {
      // The token alone carries no role; only members who may change profiles get one.
      if !(principal.has(Permission::ProfilesEdit) && principal.has(Permission::ProfilesCreate)) {
        return Err(AppError::forbidden(
          "In token mode donut-sync cannot restrict roles; this member needs profiles.create and profiles.edit",
        ));
      }
      (org_namespace(org_id), "token")
    }
  };
  let now = Utc::now();
  let jti = Uuid::new_v4();
  let claims = SyncClaims {
    sub: principal.user_id.to_string(),
    scope: "sync".to_string(),
    prefix,
    profile_limit: org_profile_limit(&state.db, org_id).await?,
    iat: now.timestamp() as u64,
    nbf: now.timestamp() as u64,
    exp: now.timestamp() as u64 + ttl,
    iss: ISSUER.to_string(),
    jti,
    org: Some(org_id),
    device: body.device_id,
  };
  let token = signer.sign(&claims)?;
  let expires_at = now + chrono::Duration::seconds(ttl as i64);
  sqlx::query(
    "INSERT INTO sync_tokens (jti, user_id, org_id, device_id, expires_at) VALUES ($1,$2,$3,$4,$5)",
  )
  .bind(jti)
  .bind(principal.user_id)
  .bind(org_id)
  .bind(body.device_id)
  .bind(expires_at)
  .execute(&state.db)
  .await?;
  audit
    .org(org_id)
    .target("sync_token", jti)
    .details(serde_json::json!({ "ttl_seconds": ttl, "mode": mode, "team_role": role }));
  Ok(Json(SyncToken {
    token,
    expires_at,
    sync_url: state.config.sync_public_url.clone(),
    namespace: org_namespace(org_id),
    mode,
    team_role: role,
  }))
}

fn internal_key_ok(state: &AppState, headers: &HeaderMap) -> bool {
  let (Some(expected), Some(given)) = (
    state.config.sync_backend_key.as_deref(),
    headers.get("x-internal-key").and_then(|v| v.to_str().ok()),
  ) else {
    return false;
  };
  constant_time_eq(given, expected)
}

#[derive(Deserialize)]
pub struct TeamScopeRequest {
  #[serde(rename = "userId")]
  pub user_id: String,
}

/// donut-sync's team-scope contract: an empty 200 body means "no team" (the
/// member stays in their own namespace); otherwise a JSON object.
pub async fn team_scope(
  State(state): State<AppState>,
  headers: HeaderMap,
  body: axum::body::Bytes,
) -> Response {
  if state.config.sync_backend_key.is_none() {
    return crate::routes::ops::not_found().await;
  }
  if !internal_key_ok(&state, &headers) {
    return AppError::unauthorized("invalid internal key").into_response();
  }
  let Ok(request) = serde_json::from_slice::<TeamScopeRequest>(&body) else {
    return AppError::BadRequest("expected {\"userId\": ...}".to_string()).into_response();
  };
  match resolve_team_scope(&state, &request.user_id).await {
    Ok(Some(scope)) => Json(scope).into_response(),
    Ok(None) => StatusCode::OK.into_response(),
    Err(error) => error.into_response(),
  }
}

pub async fn resolve_team_scope(
  state: &AppState,
  user: &str,
) -> AppResult<Option<serde_json::Value>> {
  let Ok(user_id) = Uuid::parse_str(user) else {
    return Ok(None);
  };
  let Some(user) = load_user(&state.db, user_id).await? else {
    return Ok(None);
  };
  let Some(org_id) = user.org_id.filter(|_| user.is_active) else {
    return Ok(None);
  };
  let permissions = user.permissions();
  if !permissions.contains(Permission::ProfilesView) {
    return Ok(None);
  }
  let role = team_role(&user.role(), permissions);
  // Without profiles.launch a member may open nothing: no group is reachable.
  let group_ids = if !permissions.contains(Permission::ProfilesLaunch) {
    Some(vec![])
  } else {
    match &user.allowed_groups {
      None => None,
      Some(groups) => {
        let external: Vec<(String,)> = sqlx::query_as(
          "SELECT external_id FROM profile_groups WHERE id = ANY($1) AND external_id IS NOT NULL ORDER BY external_id",
        )
        .bind(groups)
        .fetch_all(&state.db)
        .await?;
        Some(external.into_iter().map(|(id,)| id).collect())
      }
    }
  };
  let limit = org_profile_limit(&state.db, org_id).await?;
  Ok(Some(serde_json::json!({
    "ownerId": org_id.to_string(),
    "teamId": org_id.to_string(),
    "role": role,
    "groupIds": group_ids,
    "teamProfileLimit": limit,
  })))
}

#[derive(Deserialize)]
pub struct ProfileUsage {
  #[serde(rename = "userId")]
  pub user_id: String,
  pub count: i64,
}

pub async fn profile_usage(
  State(state): State<AppState>,
  headers: HeaderMap,
  body: axum::body::Bytes,
) -> Response {
  if state.config.sync_backend_key.is_none() {
    return crate::routes::ops::not_found().await;
  }
  if !internal_key_ok(&state, &headers) {
    return AppError::unauthorized("invalid internal key").into_response();
  }
  let Ok(report) = serde_json::from_slice::<ProfileUsage>(&body) else {
    return AppError::BadRequest("expected {\"userId\": ..., \"count\": ...}".to_string())
      .into_response();
  };
  if let Ok(org_id) = Uuid::parse_str(&report.user_id) {
    let result = sqlx::query(
      "UPDATE organizations SET synced_profile_count = $2, synced_profile_count_at = now() WHERE id = $1",
    )
    .bind(org_id)
    .bind(report.count.clamp(0, i64::from(i32::MAX)) as i32)
    .execute(&state.db)
    .await;
    if let Err(error) = result {
      return AppError::from(error).into_response();
    }
  }
  Json(serde_json::json!({})).into_response()
}
