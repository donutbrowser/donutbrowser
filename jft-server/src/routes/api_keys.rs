//! API keys: shown once, stored as SHA-256, scoped to a subset of the owner's
//! permissions (and never more than the owner holds at the time of use).

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::Principal;
use crate::auth::tokens::new_api_key;
use crate::error::{ApiJson, ApiPath, AppError, AppResult};
use crate::rbac::{PermSet, Permission};
use crate::routes::policies;
use crate::util::validate_name;

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct ApiKeyInfo {
  pub id: Uuid,
  pub org_id: Option<Uuid>,
  pub user_id: Uuid,
  pub name: String,
  /// Public part of the key, for recognizing it (`jft_<prefix>_...`).
  pub prefix: String,
  pub permissions: Vec<String>,
  pub expires_at: Option<DateTime<Utc>>,
  pub revoked_at: Option<DateTime<Utc>>,
  pub last_used_at: Option<DateTime<Utc>>,
  pub last_used_ip: Option<String>,
  pub created_at: DateTime<Utc>,
}

macro_rules! key_columns {
  () => {
    "id, org_id, user_id, name, prefix, permissions, expires_at, revoked_at, last_used_at, last_used_ip, created_at"
  };
}

#[derive(Deserialize, ToSchema)]
pub struct CreateApiKey {
  pub name: String,
  /// Permission names; each must be one the caller holds.
  pub permissions: Vec<String>,
  pub expires_at: Option<DateTime<Utc>>,
  /// Alternative to expires_at.
  pub expires_in_days: Option<u32>,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedApiKey {
  /// The key itself. It is not stored and cannot be shown again.
  pub key: String,
  pub api_key: ApiKeyInfo,
}

#[utoipa::path(post, path = "/api/v1/api-keys", tag = "api-keys", security(("bearer" = [])),
  request_body = CreateApiKey,
  responses((status = 201, body = CreatedApiKey), (status = 403, description = "A permission you do not hold, or called with an API key", body = crate::error::ErrorBody)))]
pub async fn create_key(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiJson(body): ApiJson<CreateApiKey>,
) -> AppResult<(StatusCode, Json<CreatedApiKey>)> {
  audit.action("api_key.create");
  principal.require_session()?;
  if let Some(org_id) = principal.org_id {
    policies::load(&state.db, org_id)
      .await?
      .require_api_keys()?;
  }
  let name = validate_name("name", &body.name, 200)?;
  let permissions = PermSet::parse_names(&body.permissions).map_err(AppError::validation)?;
  if !permissions.is_subset_of(principal.permissions) {
    return Err(AppError::forbidden(
      "An API key cannot carry permissions you do not hold",
    ));
  }
  let expires_at = match (body.expires_at, body.expires_in_days) {
    (Some(_), Some(_)) => {
      return Err(AppError::validation(
        "give expires_at or expires_in_days, not both",
      ));
    }
    (Some(at), None) if at <= Utc::now() => {
      return Err(AppError::validation("expires_at is in the past"));
    }
    (Some(at), None) => Some(at),
    (None, Some(days)) if days == 0 || days > 3650 => {
      return Err(AppError::validation("expires_in_days must be 1-3650"));
    }
    (None, Some(days)) => Some(Utc::now() + chrono::Duration::days(i64::from(days))),
    (None, None) => None,
  };
  let (key, prefix, hash) = new_api_key();
  let info: ApiKeyInfo = sqlx::query_as(concat!(
    "INSERT INTO api_keys (id, org_id, user_id, name, prefix, secret_hash, permissions, expires_at) \
     VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING ",
    key_columns!()
  ))
  .bind(Uuid::new_v4())
  .bind(principal.org_id)
  .bind(principal.user_id)
  .bind(name)
  .bind(prefix)
  .bind(hash)
  .bind(permissions.names())
  .bind(expires_at)
  .fetch_one(&state.db)
  .await?;
  audit
    .target("api_key", info.id)
    .details(serde_json::json!({ "permissions": info.permissions, "expires_at": info.expires_at }));
  Ok((
    StatusCode::CREATED,
    Json(CreatedApiKey { key, api_key: info }),
  ))
}

#[utoipa::path(get, path = "/api/v1/api-keys", tag = "api-keys", security(("bearer" = []), ("api_key" = [])),
  responses((status = 200, body = Vec<ApiKeyInfo>)))]
pub async fn list_my_keys(
  State(state): State<AppState>,
  principal: Principal,
) -> AppResult<Json<Vec<ApiKeyInfo>>> {
  Ok(Json(
    sqlx::query_as(concat!(
      "SELECT ",
      key_columns!(),
      " FROM api_keys WHERE user_id = $1 ORDER BY created_at DESC"
    ))
    .bind(principal.user_id)
    .fetch_all(&state.db)
    .await?,
  ))
}

#[utoipa::path(delete, path = "/api/v1/api-keys/{key_id}", tag = "api-keys", security(("bearer" = []), ("api_key" = [])),
  params(("key_id" = Uuid, Path)),
  responses((status = 204, description = "Revoked"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn revoke_my_key(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(key_id): ApiPath<Uuid>,
) -> AppResult<StatusCode> {
  audit.action("api_key.revoke").target("api_key", key_id);
  let done = sqlx::query(
    "UPDATE api_keys SET revoked_at = now() WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
  )
  .bind(key_id)
  .bind(principal.user_id)
  .execute(&state.db)
  .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("api key"));
  }
  Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/api-keys", tag = "api-keys", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<ApiKeyInfo>)))]
pub async fn list_org_keys(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<ApiKeyInfo>>> {
  principal.require_org_permission(org_id, Permission::UsersManage)?;
  Ok(Json(
    sqlx::query_as(concat!(
      "SELECT ",
      key_columns!(),
      " FROM api_keys WHERE org_id = $1 ORDER BY created_at DESC"
    ))
    .bind(org_id)
    .fetch_all(&state.db)
    .await?,
  ))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/api-keys/{key_id}", tag = "api-keys", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("key_id" = Uuid, Path)),
  responses((status = 204, description = "Revoked"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn revoke_org_key(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, key_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("api_key.revoke")
    .org(org_id)
    .target("api_key", key_id);
  principal.require_org_permission(org_id, Permission::UsersManage)?;
  let done = sqlx::query(
    "UPDATE api_keys SET revoked_at = now() WHERE id = $1 AND org_id = $2 AND revoked_at IS NULL",
  )
  .bind(key_id)
  .bind(org_id)
  .execute(&state.db)
  .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("api key"));
  }
  Ok(StatusCode::NO_CONTENT)
}
