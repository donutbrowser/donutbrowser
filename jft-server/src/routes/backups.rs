//! Database backups over the API. The same operations exist on the command
//! line (`jft-server backup ...`), which is what scripts and cron use.

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::Principal;
use crate::backup::{BackupManifest, BackupTools};
use crate::error::{ApiJson, ApiPath, AppError, AppResult};
use crate::rbac::Permission;

pub(crate) fn backup_tools(state: &AppState) -> BackupTools<'_> {
  BackupTools {
    database_url: &state.config.database_url,
    dir: &state.config.backup_dir,
    pg_dump: &state.config.pg_dump_path,
    pg_restore: &state.config.pg_restore_path,
  }
}

/// Backups hold every organization, so the permission must be held at server level.
fn require_server(principal: &Principal, permission: Permission) -> AppResult<()> {
  principal.require_super_admin()?;
  principal.require(permission)
}

#[utoipa::path(get, path = "/api/v1/backups", tag = "backups", security(("bearer" = [])),
  responses((status = 200, body = Vec<BackupManifest>), (status = 403, body = crate::error::ErrorBody)))]
pub async fn list_backups(
  State(state): State<AppState>,
  principal: Principal,
) -> AppResult<Json<Vec<BackupManifest>>> {
  require_server(&principal, Permission::BackupsCreate)?;
  Ok(Json(backup_tools(&state).list().await?))
}

#[utoipa::path(post, path = "/api/v1/backups", tag = "backups", security(("bearer" = [])),
  responses((status = 201, body = BackupManifest), (status = 403, body = crate::error::ErrorBody),
            (status = 500, description = "pg_dump failed", body = crate::error::ErrorBody)))]
pub async fn create_backup(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
) -> AppResult<(StatusCode, Json<BackupManifest>)> {
  audit.action("backup.create");
  require_server(&principal, Permission::BackupsCreate)?;
  let manifest = backup_tools(&state)
    .create(Some(principal.email.clone()))
    .await?;
  audit
    .target("backup", manifest.id)
    .details(serde_json::json!({
      "file": manifest.file_name, "size_bytes": manifest.size_bytes, "sha256": manifest.sha256
    }));
  Ok((StatusCode::CREATED, Json(manifest)))
}

#[derive(Deserialize, ToSchema)]
pub struct RestoreRequest {
  /// Must repeat the backup id: a restore replaces every table.
  pub confirm: Uuid,
}

#[derive(Serialize, ToSchema)]
pub struct RestoreResult {
  pub restored: Uuid,
  pub note: &'static str,
}

#[utoipa::path(post, path = "/api/v1/backups/{backup_id}/restore", tag = "backups", security(("bearer" = [])),
  params(("backup_id" = Uuid, Path)), request_body = RestoreRequest,
  responses((status = 200, body = RestoreResult), (status = 403, body = crate::error::ErrorBody),
            (status = 404, body = crate::error::ErrorBody), (status = 409, description = "The dump does not match its manifest", body = crate::error::ErrorBody),
            (status = 422, body = crate::error::ErrorBody)))]
pub async fn restore_backup(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(backup_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<RestoreRequest>,
) -> AppResult<Json<RestoreResult>> {
  audit.action("backup.restore").target("backup", backup_id);
  require_server(&principal, Permission::BackupsRestore)?;
  principal.require_session()?;
  if body.confirm != backup_id {
    return Err(AppError::validation("confirm must equal the backup id"));
  }
  let tools = backup_tools(&state);
  let manifest = tools
    .get(backup_id)
    .await?
    .ok_or_else(|| AppError::not_found("backup"))?;
  if !tools.verify(&manifest).await? {
    return Err(AppError::conflict(
      "The backup file does not match its manifest (size or SHA-256 differs); nothing was restored",
    ));
  }
  tools.restore(&manifest).await?;
  // A backup older than this build gets the newer migrations.
  crate::db::migrate(&state.db).await?;
  Ok(Json(RestoreResult {
    restored: backup_id,
    note: "Database restored. Sessions and API keys are those of the backup time; sign in again if yours is gone.",
  }))
}
