//! Quotas at organization, user, group and device level.
//!
//! Every write that consumes a quota runs in a transaction that first locks
//! the organization row (`SELECT ... FOR UPDATE`), so concurrent requests of
//! one organization are serialized: the count read and the row inserted
//! belong to the same snapshot, and a limit of 50 means 50, also under load.

use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::{AppError, AppResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum QuotaKind {
  Profiles,
  Users,
  Devices,
  ConcurrentProfiles,
  NetworkConnections,
  StorageBytes,
  ApiRequestsPerHour,
  ParallelTasks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum QuotaScope {
  Org,
  User,
  Group,
  Device,
}

impl QuotaKind {
  pub const ALL: [QuotaKind; 8] = [
    Self::Profiles,
    Self::Users,
    Self::Devices,
    Self::ConcurrentProfiles,
    Self::NetworkConnections,
    Self::StorageBytes,
    Self::ApiRequestsPerHour,
    Self::ParallelTasks,
  ];

  pub fn as_str(self) -> &'static str {
    match self {
      Self::Profiles => "profiles",
      Self::Users => "users",
      Self::Devices => "devices",
      Self::ConcurrentProfiles => "concurrent_profiles",
      Self::NetworkConnections => "network_connections",
      Self::StorageBytes => "storage_bytes",
      Self::ApiRequestsPerHour => "api_requests_per_hour",
      Self::ParallelTasks => "parallel_tasks",
    }
  }

  pub fn parse(value: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|k| k.as_str() == value)
  }

  /// The levels at which this quota can be set.
  pub fn scopes(self) -> &'static [QuotaScope] {
    use QuotaScope::*;
    match self {
      Self::Profiles | Self::StorageBytes => &[Org, User, Group],
      Self::Users => &[Org],
      Self::Devices | Self::NetworkConnections | Self::ApiRequestsPerHour => &[Org, User],
      Self::ConcurrentProfiles => &[Org, User, Group, Device],
      Self::ParallelTasks => &[Org, User, Device],
    }
  }
}

impl QuotaScope {
  pub fn as_str(self) -> &'static str {
    match self {
      Self::Org => "org",
      Self::User => "user",
      Self::Group => "group",
      Self::Device => "device",
    }
  }

  pub fn parse(value: &str) -> Option<Self> {
    [Self::Org, Self::User, Self::Group, Self::Device]
      .into_iter()
      .find(|s| s.as_str() == value)
  }
}

/// Locks the organization row for the rest of the transaction.
pub async fn lock_org(conn: &mut PgConnection, org_id: Uuid) -> AppResult<()> {
  let found: Option<(Uuid,)> =
    sqlx::query_as("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
      .bind(org_id)
      .fetch_optional(&mut *conn)
      .await?;
  found
    .map(|_| ())
    .ok_or_else(|| AppError::not_found("organization"))
}

pub async fn limit_of(
  conn: &mut PgConnection,
  kind: QuotaKind,
  scope: QuotaScope,
  scope_id: Uuid,
) -> AppResult<Option<i64>> {
  let row: Option<(i64,)> = sqlx::query_as(
    "SELECT limit_value FROM quotas WHERE scope = $1 AND scope_id = $2 AND kind = $3",
  )
  .bind(scope.as_str())
  .bind(scope_id)
  .bind(kind.as_str())
  .fetch_optional(&mut *conn)
  .await?;
  Ok(row.map(|(v,)| v))
}

/// What is in use now. Each statement is a fixed string: nothing from the
/// request is spliced into SQL.
pub async fn usage(
  conn: &mut PgConnection,
  kind: QuotaKind,
  scope: QuotaScope,
  id: Uuid,
) -> AppResult<i64> {
  use QuotaKind as K;
  use QuotaScope as S;
  let sql: &'static str = match (kind, scope) {
    (K::Profiles, S::Org) => "SELECT count(*) FROM profiles WHERE org_id = $1",
    (K::Profiles, S::User) => "SELECT count(*) FROM profiles WHERE owner_id = $1",
    (K::Profiles, S::Group) => "SELECT count(*) FROM profiles WHERE group_id = $1",
    (K::Users, S::Org) => "SELECT count(*) FROM users WHERE org_id = $1 AND is_active",
    (K::Devices, S::Org) => "SELECT count(*) FROM devices WHERE org_id = $1 AND revoked_at IS NULL",
    (K::Devices, S::User) => {
      "SELECT count(*) FROM devices WHERE user_id = $1 AND revoked_at IS NULL"
    }
    (K::ConcurrentProfiles, S::Org) => {
      "SELECT count(*) FROM profile_launches WHERE org_id = $1 AND stopped_at IS NULL AND expires_at > now()"
    }
    (K::ConcurrentProfiles, S::User) => {
      "SELECT count(*) FROM profile_launches WHERE user_id = $1 AND stopped_at IS NULL AND expires_at > now()"
    }
    (K::ConcurrentProfiles, S::Group) => {
      "SELECT count(*) FROM profile_launches WHERE group_id = $1 AND stopped_at IS NULL AND expires_at > now()"
    }
    (K::ConcurrentProfiles, S::Device) => {
      "SELECT count(*) FROM profile_launches WHERE device_id = $1 AND stopped_at IS NULL AND expires_at > now()"
    }
    (K::NetworkConnections, S::Org) => "SELECT count(*) FROM network_connections WHERE org_id = $1",
    (K::NetworkConnections, S::User) => {
      "SELECT count(*) FROM network_connections WHERE created_by = $1"
    }
    (K::StorageBytes, S::Org) => {
      "SELECT COALESCE(sum(storage_bytes), 0)::bigint FROM profiles WHERE org_id = $1"
    }
    (K::StorageBytes, S::User) => {
      "SELECT COALESCE(sum(storage_bytes), 0)::bigint FROM profiles WHERE owner_id = $1"
    }
    (K::StorageBytes, S::Group) => {
      "SELECT COALESCE(sum(storage_bytes), 0)::bigint FROM profiles WHERE group_id = $1"
    }
    (K::ParallelTasks, S::Org) => {
      "SELECT count(*) FROM task_runs WHERE org_id = $1 AND finished_at IS NULL AND expires_at > now()"
    }
    (K::ParallelTasks, S::User) => {
      "SELECT count(*) FROM task_runs WHERE user_id = $1 AND finished_at IS NULL AND expires_at > now()"
    }
    (K::ParallelTasks, S::Device) => {
      "SELECT count(*) FROM task_runs WHERE device_id = $1 AND finished_at IS NULL AND expires_at > now()"
    }
    // Requests per hour are counted by the rate limiter, not in the database.
    _ => return Ok(0),
  };
  let (value,): (i64,) = sqlx::query_as(sql).bind(id).fetch_one(&mut *conn).await?;
  Ok(value)
}

/// Refuses when adding `amount` would exceed any limit set on the given
/// scopes. Call after [`lock_org`] in the same transaction.
pub async fn ensure_room(
  conn: &mut PgConnection,
  kind: QuotaKind,
  scopes: &[(QuotaScope, Uuid)],
  amount: i64,
) -> AppResult<()> {
  if amount <= 0 {
    return Ok(());
  }
  for &(scope, id) in scopes {
    let Some(limit) = limit_of(conn, kind, scope, id).await? else {
      continue;
    };
    let used = usage(conn, kind, scope, id).await?;
    if used + amount > limit {
      return Err(AppError::QuotaExceeded {
        kind: kind.as_str(),
        scope: scope.as_str(),
        limit,
        usage: used,
      });
    }
  }
  Ok(())
}

#[derive(Serialize, ToSchema)]
pub struct UsageLine {
  pub kind: QuotaKind,
  pub limit: Option<i64>,
  pub usage: i64,
}

/// Organization-level usage of every quota kind.
pub async fn org_usage(db: &PgPool, org_id: Uuid) -> AppResult<Vec<UsageLine>> {
  let mut conn = db.acquire().await?;
  let mut lines = Vec::new();
  for kind in QuotaKind::ALL {
    lines.push(UsageLine {
      kind,
      limit: limit_of(&mut conn, kind, QuotaScope::Org, org_id).await?,
      usage: usage(&mut conn, kind, QuotaScope::Org, org_id).await?,
    });
  }
  Ok(lines)
}
