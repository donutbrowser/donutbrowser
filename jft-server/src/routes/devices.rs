//! Devices: the desktop installations a user signs in from.

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::Principal;
use crate::error::{ApiJson, ApiPath, ApiQuery, AppError, AppResult};
use crate::middleware::ClientIp;
use crate::quota::{QuotaKind, QuotaScope, ensure_room, lock_org};
use crate::rbac::Permission;
use crate::util::validate_name;

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Device {
  pub id: Uuid,
  pub org_id: Uuid,
  pub user_id: Uuid,
  pub name: String,
  pub platform: String,
  pub app_version: String,
  pub last_seen_at: Option<DateTime<Utc>>,
  pub last_ip: Option<String>,
  pub revoked_at: Option<DateTime<Utc>>,
  pub created_at: DateTime<Utc>,
}

const DEVICE_COLUMNS: &str =
  "id, org_id, user_id, name, platform, app_version, last_seen_at, last_ip, revoked_at, created_at";

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DeviceListParams {
  /// Another user's devices (needs users.manage).
  pub user_id: Option<Uuid>,
  pub include_revoked: Option<bool>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/devices", tag = "devices", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), DeviceListParams), responses((status = 200, body = Vec<Device>)))]
pub async fn list_devices(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiQuery(params): ApiQuery<DeviceListParams>,
) -> AppResult<Json<Vec<Device>>> {
  principal.require_org(org_id)?;
  let manage = principal.has(Permission::UsersManage);
  let user_filter = match params.user_id {
    Some(user) if user != principal.user_id && !manage => {
      return Err(AppError::forbidden("Missing permission users.manage"));
    }
    Some(user) => Some(user),
    None if manage => None,
    None => Some(principal.user_id),
  };
  let _ = DEVICE_COLUMNS;
  let devices: Vec<Device> = sqlx::query_as(
    "SELECT id, org_id, user_id, name, platform, app_version, last_seen_at, last_ip, revoked_at, created_at \
     FROM devices WHERE org_id = $1 AND ($2::uuid IS NULL OR user_id = $2) AND ($3 OR revoked_at IS NULL) \
     ORDER BY created_at",
  )
  .bind(org_id)
  .bind(user_filter)
  .bind(params.include_revoked.unwrap_or(false))
  .fetch_all(&state.db)
  .await?;
  Ok(Json(devices))
}

#[derive(Deserialize, ToSchema)]
pub struct RegisterDevice {
  pub name: String,
  pub platform: Option<String>,
  pub app_version: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/devices", tag = "devices", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = RegisterDevice,
  responses((status = 201, body = Device), (status = 403, description = "Device quota reached", body = crate::error::ErrorBody)))]
pub async fn register_device(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  Extension(ip): Extension<ClientIp>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<RegisterDevice>,
) -> AppResult<(StatusCode, Json<Device>)> {
  audit.action("device.register").org(org_id);
  if principal.org_id != Some(org_id) {
    return Err(AppError::forbidden(
      "Devices are registered by members of the organization",
    ));
  }
  let name = validate_name("name", &body.name, 200)?;
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  ensure_room(
    &mut tx,
    QuotaKind::Devices,
    &[
      (QuotaScope::Org, org_id),
      (QuotaScope::User, principal.user_id),
    ],
    1,
  )
  .await?;
  let device: Device = sqlx::query_as(
    "INSERT INTO devices (id, org_id, user_id, name, platform, app_version, last_seen_at, last_ip) \
     VALUES ($1,$2,$3,$4,$5,$6, now(), $7) \
     RETURNING id, org_id, user_id, name, platform, app_version, last_seen_at, last_ip, revoked_at, created_at",
  )
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(principal.user_id)
  .bind(name)
  .bind(body.platform.unwrap_or_default())
  .bind(body.app_version.unwrap_or_default())
  .bind(ip.0.map(|i| i.to_string()))
  .fetch_one(&mut *tx)
  .await?;
  tx.commit().await?;
  audit.target("device", device.id);
  Ok((StatusCode::CREATED, Json(device)))
}

#[derive(Deserialize, ToSchema)]
pub struct Heartbeat {
  pub app_version: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/devices/{device_id}/heartbeat", tag = "devices", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("device_id" = Uuid, Path)), request_body = Heartbeat,
  responses((status = 200, body = Device), (status = 404, body = crate::error::ErrorBody)))]
pub async fn device_heartbeat(
  State(state): State<AppState>,
  Extension(ip): Extension<ClientIp>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, device_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<Heartbeat>,
) -> AppResult<Json<Device>> {
  audit
    .action("device.heartbeat")
    .org(org_id)
    .target("device", device_id);
  audit.skip_on_success();
  principal.require_org(org_id)?;
  let device: Option<Device> = sqlx::query_as(
    "UPDATE devices SET last_seen_at = now(), last_ip = $4, app_version = COALESCE($5, app_version) \
     WHERE id = $1 AND org_id = $2 AND user_id = $3 AND revoked_at IS NULL \
     RETURNING id, org_id, user_id, name, platform, app_version, last_seen_at, last_ip, revoked_at, created_at",
  )
  .bind(device_id)
  .bind(org_id)
  .bind(principal.user_id)
  .bind(ip.0.map(|i| i.to_string()))
  .bind(body.app_version)
  .fetch_optional(&state.db)
  .await?;
  device
    .map(Json)
    .ok_or_else(|| AppError::not_found("device"))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/devices/{device_id}", tag = "devices", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("device_id" = Uuid, Path)),
  responses((status = 204, description = "Revoked; its sessions end"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn revoke_device(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, device_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("device.revoke")
    .org(org_id)
    .target("device", device_id);
  principal.require_org(org_id)?;
  let owner: Option<(Uuid,)> = sqlx::query_as(
    "SELECT user_id FROM devices WHERE id = $1 AND org_id = $2 AND revoked_at IS NULL",
  )
  .bind(device_id)
  .bind(org_id)
  .fetch_optional(&state.db)
  .await?;
  let (owner,) = owner.ok_or_else(|| AppError::not_found("device"))?;
  if owner != principal.user_id {
    principal.require(Permission::UsersManage)?;
  }
  let mut tx = state.db.begin().await?;
  sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
    .bind(device_id)
    .execute(&mut *tx)
    .await?;
  sqlx::query(
    "UPDATE sessions SET revoked_at = now(), revoked_reason = 'device_revoked' WHERE device_id = $1 AND revoked_at IS NULL",
  )
  .bind(device_id)
  .execute(&mut *tx)
  .await?;
  sqlx::query(
    "UPDATE profile_launches SET stopped_at = now(), stop_reason = 'device_revoked' WHERE device_id = $1 AND stopped_at IS NULL",
  )
  .bind(device_id)
  .execute(&mut *tx)
  .await?;
  tx.commit().await?;
  Ok(StatusCode::NO_CONTENT)
}
