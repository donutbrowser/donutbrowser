//! The numbers on the admin panel's dashboard, counted from the database in
//! one request. Each section is filled only when the caller holds the
//! permission that would let them read the same data elsewhere; otherwise it is
//! `null`, so a client can tell "no access" from zero.

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::auth::Principal;
use crate::error::{ApiQuery, AppError, AppResult};
use crate::quota::{QuotaKind, QuotaScope};
use crate::rbac::Permission;
use crate::routes::backups::backup_tools;
use crate::routes::orgs::fetch_org;

/// A device counts as connected when it was seen this recently (sign-in,
/// heartbeat).
pub const CONNECTED_WINDOW_SECS: i64 = 15 * 60;

#[derive(Serialize, ToSchema)]
pub struct UserCounts {
  /// Accounts, enabled or not.
  pub total: i64,
  /// Accounts that are not disabled.
  pub enabled: i64,
  /// Distinct accounts that used a session or an API key in the last 24 hours.
  pub active_24h: i64,
}

#[derive(Serialize, ToSchema)]
pub struct ProfileCounts {
  pub total: i64,
  /// Profiles with a live launch lease.
  pub running: i64,
}

#[derive(Serialize, ToSchema)]
pub struct DeviceCounts {
  /// Devices that are not revoked.
  pub registered: i64,
  /// Not revoked and seen within `connected_window_secs`.
  pub connected: i64,
  pub connected_window_secs: i64,
}

#[derive(Serialize, ToSchema)]
pub struct StorageUsage {
  /// Sum of the profiles' `storage_bytes` as the clients report them.
  pub profile_bytes: i64,
  /// The organization's `storage_bytes` quota; `null`: no limit or server scope.
  pub limit_bytes: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct TaskCounts {
  /// Task runs with a live lease.
  pub running: i64,
  /// Finished as `failed` in the last 24 hours.
  pub failed_24h: i64,
  /// Lost their lease (no heartbeat) in the last 24 hours.
  pub expired_24h: i64,
}

#[derive(Serialize, ToSchema)]
pub struct SyncHealth {
  /// The server can issue donut-sync tokens (JFT_SYNC_JWT_PRIVATE_KEY is set).
  pub tokens_enabled: bool,
  /// Sync tokens issued in the last 24 hours.
  pub tokens_issued_24h: i64,
  /// Sync token requests refused or failed in the last 24 hours (from the audit log).
  pub token_errors_24h: i64,
  /// When donut-sync last reported a profile count (its backend contract);
  /// `null`: never.
  pub last_usage_report_at: Option<DateTime<Utc>>,
}

#[derive(Serialize, ToSchema)]
pub struct BackupStatus {
  pub count: i64,
  pub total_bytes: i64,
  pub latest_at: Option<DateTime<Utc>>,
  pub latest_size_bytes: Option<i64>,
  /// Set when the backup directory could not be read.
  pub error: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Dashboard {
  /// `server`: every organization (a Super Administrator without `org_id`);
  /// `org`: one organization.
  pub scope: &'static str,
  pub org_id: Option<Uuid>,
  pub generated_at: DateTime<Utc>,
  /// Server scope only.
  pub organizations: Option<i64>,
  /// Needs users.manage or audit.view.
  pub users: Option<UserCounts>,
  /// Needs profiles.view; a member limited to groups counts only those groups.
  pub profiles: Option<ProfileCounts>,
  /// Needs users.manage.
  pub devices: Option<DeviceCounts>,
  /// Needs profiles.view.
  pub storage: Option<StorageUsage>,
  /// Needs tasks.manage or profiles.view.
  pub tasks: Option<TaskCounts>,
  /// Needs audit.view.
  pub sync: Option<SyncHealth>,
  /// Super Administrator only (backups.create).
  pub backups: Option<BackupStatus>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DashboardParams {
  /// One organization. Members may name only their own (the default for
  /// them); a Super Administrator without it gets the whole server.
  pub org_id: Option<Uuid>,
}

async fn count(
  db: &sqlx::PgPool,
  sql: &'static str,
  org: Option<Uuid>,
  groups: Option<&Vec<Uuid>>,
) -> AppResult<i64> {
  let (value,): (i64,) = sqlx::query_as(sql)
    .bind(org)
    .bind(groups)
    .fetch_one(db)
    .await?;
  Ok(value)
}

#[utoipa::path(get, path = "/api/v1/dashboard", tag = "dashboard", security(("bearer" = []), ("api_key" = [])),
  params(DashboardParams),
  responses((status = 200, description = "Counts; a section is null when the caller may not read it", body = Dashboard),
            (status = 403, body = crate::error::ErrorBody), (status = 404, body = crate::error::ErrorBody)))]
pub async fn dashboard(
  State(state): State<AppState>,
  principal: Principal,
  ApiQuery(params): ApiQuery<DashboardParams>,
) -> AppResult<Json<Dashboard>> {
  let org = match (params.org_id, principal.org_id) {
    (Some(org), _) => {
      principal.require_org(org)?;
      fetch_org(&state.db, org).await?;
      Some(org)
    }
    (None, Some(own)) => Some(own),
    (None, None) if principal.is_super_admin() => None,
    (None, None) => return Err(AppError::forbidden("Not a member of an organization")),
  };
  let db = &state.db;
  let groups = principal.allowed_groups.as_ref();

  let organizations = match org {
    None => {
      let (total,): (i64,) = sqlx::query_as("SELECT count(*) FROM organizations")
        .fetch_one(db)
        .await?;
      Some(total)
    }
    Some(_) => None,
  };

  let users = if principal.has(Permission::UsersManage) || principal.has(Permission::AuditView) {
    let (total, enabled): (i64, i64) = sqlx::query_as(
      "SELECT count(*), count(*) FILTER (WHERE is_active) FROM users WHERE $1::uuid IS NULL OR org_id = $1",
    )
    .bind(org)
    .fetch_one(db)
    .await?;
    let (active_24h,): (i64,) = sqlx::query_as(
      "SELECT count(DISTINCT u.id) FROM users u WHERE ($1::uuid IS NULL OR u.org_id = $1) AND ( \
         EXISTS (SELECT 1 FROM sessions s WHERE s.user_id = u.id AND s.last_used_at > now() - interval '24 hours') \
         OR EXISTS (SELECT 1 FROM api_keys k WHERE k.user_id = u.id AND k.last_used_at > now() - interval '24 hours'))",
    )
    .bind(org)
    .fetch_one(db)
    .await?;
    Some(UserCounts {
      total,
      enabled,
      active_24h,
    })
  } else {
    None
  };

  let (profiles, storage) = if principal.has(Permission::ProfilesView) {
    let (total, bytes): (i64, i64) = sqlx::query_as(
      "SELECT count(*), COALESCE(sum(storage_bytes), 0)::bigint FROM profiles \
       WHERE ($1::uuid IS NULL OR org_id = $1) AND ($2::uuid[] IS NULL OR group_id = ANY($2))",
    )
    .bind(org)
    .bind(groups)
    .fetch_one(db)
    .await?;
    let running = count(
      db,
      "SELECT count(*) FROM profile_launches WHERE stopped_at IS NULL AND expires_at > now() \
       AND ($1::uuid IS NULL OR org_id = $1) AND ($2::uuid[] IS NULL OR group_id = ANY($2))",
      org,
      groups,
    )
    .await?;
    let limit_bytes = match org {
      Some(org) => {
        let mut conn = db.acquire().await?;
        crate::quota::limit_of(&mut conn, QuotaKind::StorageBytes, QuotaScope::Org, org).await?
      }
      None => None,
    };
    (
      Some(ProfileCounts { total, running }),
      Some(StorageUsage {
        profile_bytes: bytes,
        limit_bytes,
      }),
    )
  } else {
    (None, None)
  };

  let devices = if principal.has(Permission::UsersManage) {
    let (registered, connected): (i64, i64) = sqlx::query_as(
      "SELECT count(*) FILTER (WHERE revoked_at IS NULL), \
       count(*) FILTER (WHERE revoked_at IS NULL AND last_seen_at > now() - make_interval(secs => $2)) \
       FROM devices WHERE $1::uuid IS NULL OR org_id = $1",
    )
    .bind(org)
    .bind(CONNECTED_WINDOW_SECS as f64)
    .fetch_one(db)
    .await?;
    Some(DeviceCounts {
      registered,
      connected,
      connected_window_secs: CONNECTED_WINDOW_SECS,
    })
  } else {
    None
  };

  let tasks = if principal.has(Permission::TasksManage) || principal.has(Permission::ProfilesView) {
    let (running, failed_24h, expired_24h): (i64, i64, i64) = sqlx::query_as(
      "SELECT count(*) FILTER (WHERE finished_at IS NULL AND expires_at > now()), \
       count(*) FILTER (WHERE status = 'failed' AND finished_at > now() - interval '24 hours'), \
       count(*) FILTER (WHERE status = 'expired' AND finished_at > now() - interval '24 hours') \
       FROM task_runs WHERE $1::uuid IS NULL OR org_id = $1",
    )
    .bind(org)
    .fetch_one(db)
    .await?;
    Some(TaskCounts {
      running,
      failed_24h,
      expired_24h,
    })
  } else {
    None
  };

  let sync = if principal.has(Permission::AuditView) {
    let (tokens_issued_24h, token_errors_24h): (i64, i64) = sqlx::query_as(
      "SELECT count(*) FILTER (WHERE result = 'success'), count(*) FILTER (WHERE result <> 'success') \
       FROM audit_log WHERE action = 'sync.token_issue' AND at > now() - interval '24 hours' \
       AND ($1::uuid IS NULL OR org_id = $1)",
    )
    .bind(org)
    .fetch_one(db)
    .await?;
    let (last_usage_report_at,): (Option<DateTime<Utc>>,) = sqlx::query_as(
      "SELECT max(synced_profile_count_at) FROM organizations WHERE $1::uuid IS NULL OR id = $1",
    )
    .bind(org)
    .fetch_one(db)
    .await?;
    Some(SyncHealth {
      tokens_enabled: state.sync_signer.is_some(),
      tokens_issued_24h,
      token_errors_24h,
      last_usage_report_at,
    })
  } else {
    None
  };

  let backups = if principal.is_super_admin() && principal.has(Permission::BackupsCreate) {
    Some(match backup_tools(&state).list().await {
      Ok(list) => BackupStatus {
        count: list.len() as i64,
        total_bytes: list.iter().map(|m| m.size_bytes as i64).sum(),
        latest_at: list.first().map(|m| m.created_at),
        latest_size_bytes: list.first().map(|m| m.size_bytes as i64),
        error: None,
      },
      Err(error) => {
        tracing::warn!(error = %format!("{error:#}"), "Backup directory unreadable");
        BackupStatus {
          count: 0,
          total_bytes: 0,
          latest_at: None,
          latest_size_bytes: None,
          error: Some("the backup directory could not be read".to_string()),
        }
      }
    })
  } else {
    None
  };

  Ok(Json(Dashboard {
    scope: if org.is_some() { "org" } else { "server" },
    org_id: org,
    generated_at: Utc::now(),
    organizations,
    users,
    profiles,
    devices,
    storage,
    tasks,
    sync,
    backups,
  }))
}
