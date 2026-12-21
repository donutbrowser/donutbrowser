//! Who is calling: an access token (bound to a live session) or an API key.
//! Every check that decides what a caller may do is made here and in the
//! handlers, on the server.

pub mod oidc;
pub mod password;
pub mod tokens;
pub mod totp;

use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::error::{AppError, AppResult};
use crate::middleware::ClientIp;
use crate::ratelimit::now_secs;
use crate::rbac::{BuiltinRole, PermSet, Permission};
use crate::util::{constant_time_eq, sha256_hex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoleRef {
  Builtin(BuiltinRole),
  Custom { id: Uuid, name: String },
}

impl RoleRef {
  pub fn label(&self) -> String {
    match self {
      Self::Builtin(role) => role.key().to_string(),
      Self::Custom { name, .. } => format!("custom:{name}"),
    }
  }
}

#[derive(Clone, Debug)]
pub struct Principal {
  pub user_id: Uuid,
  pub email: String,
  pub org_id: Option<Uuid>,
  pub role: RoleRef,
  pub permissions: PermSet,
  pub session_id: Option<Uuid>,
  pub api_key_id: Option<Uuid>,
  /// `None`: every group. `Some`: only these profile groups.
  pub allowed_groups: Option<Vec<Uuid>>,
}

/// The columns every authentication path reads about a user.
macro_rules! user_auth_columns {
  () => {
    "u.id, u.email, u.org_id, u.builtin_role, u.custom_role_id, r.name AS custom_role_name, \
     r.permissions AS custom_permissions, u.is_active, \
     CASE WHEN u.group_restricted THEN ARRAY(SELECT g.group_id FROM user_group_access g WHERE g.user_id = u.id) END AS allowed_groups, \
     (SELECT q.limit_value FROM quotas q WHERE q.scope = 'user' AND q.scope_id = u.id AND q.kind = 'api_requests_per_hour') AS user_rph, \
     (SELECT q.limit_value FROM quotas q WHERE q.scope = 'org' AND q.scope_id = u.org_id AND q.kind = 'api_requests_per_hour') AS org_rph"
  };
}

#[derive(sqlx::FromRow, Debug)]
pub struct UserAuthRow {
  pub id: Uuid,
  pub email: String,
  pub org_id: Option<Uuid>,
  pub builtin_role: Option<String>,
  pub custom_role_id: Option<Uuid>,
  pub custom_role_name: Option<String>,
  pub custom_permissions: Option<Vec<String>>,
  pub is_active: bool,
  pub allowed_groups: Option<Vec<Uuid>>,
  pub user_rph: Option<i64>,
  pub org_rph: Option<i64>,
}

impl UserAuthRow {
  pub fn role(&self) -> RoleRef {
    match (&self.builtin_role, self.custom_role_id) {
      (Some(key), _) => RoleRef::Builtin(BuiltinRole::parse(key).unwrap_or(BuiltinRole::ReadOnly)),
      (None, Some(id)) => RoleRef::Custom {
        id,
        name: self.custom_role_name.clone().unwrap_or_default(),
      },
      (None, None) => RoleRef::Builtin(BuiltinRole::ReadOnly),
    }
  }

  pub fn permissions(&self) -> PermSet {
    match self.role() {
      RoleRef::Builtin(role) => role.permissions(),
      // Organization roles never carry server-wide permissions, whatever is stored.
      RoleRef::Custom { .. } => {
        PermSet::from_stored(self.custom_permissions.as_deref().unwrap_or_default())
          .without_server_scoped()
      }
    }
  }

  pub fn into_principal(
    self,
    session_id: Option<Uuid>,
    api_key: Option<(Uuid, PermSet)>,
  ) -> Principal {
    let mut permissions = self.permissions();
    let api_key_id = api_key.map(|(id, key_permissions)| {
      // A key can never do more than its owner can do now.
      permissions = permissions.intersect(key_permissions);
      id
    });
    Principal {
      user_id: self.id,
      email: self.email.clone(),
      org_id: self.org_id,
      role: self.role(),
      permissions,
      session_id,
      api_key_id,
      allowed_groups: self.allowed_groups.clone(),
    }
  }
}

impl Principal {
  pub fn is_super_admin(&self) -> bool {
    self.role == RoleRef::Builtin(BuiltinRole::SuperAdmin)
  }

  pub fn is_org_owner(&self) -> bool {
    self.role == RoleRef::Builtin(BuiltinRole::OrgOwner)
  }

  pub fn label(&self) -> String {
    match self.api_key_id {
      Some(key) => format!("{} (api key {key})", self.email),
      None => self.email.clone(),
    }
  }

  pub fn has(&self, permission: Permission) -> bool {
    self.permissions.contains(permission)
  }

  pub fn require(&self, permission: Permission) -> AppResult<()> {
    if self.has(permission) {
      Ok(())
    } else {
      Err(AppError::forbidden(format!(
        "Missing permission {}",
        permission.as_str()
      )))
    }
  }

  /// The caller may act in this organization.
  pub fn require_org(&self, org_id: Uuid) -> AppResult<()> {
    if self.is_super_admin() || self.org_id == Some(org_id) {
      Ok(())
    } else {
      Err(AppError::forbidden("Not a member of this organization"))
    }
  }

  pub fn require_org_permission(&self, org_id: Uuid, permission: Permission) -> AppResult<()> {
    self.require_org(org_id)?;
    self.require(permission)
  }

  pub fn require_super_admin(&self) -> AppResult<()> {
    if self.is_super_admin() {
      Ok(())
    } else {
      Err(AppError::forbidden(
        "Only a Super Administrator can do this",
      ))
    }
  }

  /// Account security operations need a signed-in session, not an API key.
  pub fn require_session(&self) -> AppResult<Uuid> {
    self.session_id.ok_or_else(|| {
      AppError::forbidden("This operation needs a signed-in session, not an API key")
    })
  }

  pub fn can_reach_group(&self, group: Option<Uuid>) -> bool {
    match (&self.allowed_groups, group) {
      (None, _) => true,
      (Some(allowed), Some(group)) => allowed.contains(&group),
      (Some(_), None) => false,
    }
  }
}

fn credential(parts: &Parts) -> Option<String> {
  if let Some(value) = parts
    .headers
    .get(header::AUTHORIZATION)
    .and_then(|v| v.to_str().ok())
    && let Some(token) = value
      .strip_prefix("Bearer ")
      .or_else(|| value.strip_prefix("bearer "))
  {
    return Some(token.trim().to_string());
  }
  parts
    .headers
    .get("x-api-key")
    .and_then(|v| v.to_str().ok())
    .map(|v| v.trim().to_string())
}

#[derive(sqlx::FromRow)]
struct SessionAuthRow {
  #[sqlx(flatten)]
  user: UserAuthRow,
  session_live: bool,
  last_used_at: DateTime<Utc>,
}

async fn from_access_token(
  state: &AppState,
  token: &str,
) -> AppResult<(Principal, Option<i64>, Option<i64>)> {
  let claims = state
    .access
    .verify(token)
    .ok_or_else(|| AppError::unauthorized("Invalid or expired access token"))?;
  let row: Option<SessionAuthRow> = sqlx::query_as(concat!(
    "SELECT ",
    user_auth_columns!(),
    ", (s.revoked_at IS NULL AND s.expires_at > now()) AS session_live, s.last_used_at \
     FROM sessions s JOIN users u ON u.id = s.user_id LEFT JOIN roles r ON r.id = u.custom_role_id \
     WHERE s.id = $1 AND s.user_id = $2"
  ))
  .bind(claims.sid)
  .bind(claims.sub)
  .fetch_optional(&state.db)
  .await?;
  let Some(row) = row.filter(|r| r.session_live && r.user.is_active) else {
    return Err(AppError::unauthorized(
      "Session revoked, expired or account disabled",
    ));
  };
  if Utc::now() - row.last_used_at > chrono::Duration::seconds(60) {
    let db = state.db.clone();
    let session = claims.sid;
    tokio::spawn(async move {
      let _ = sqlx::query("UPDATE sessions SET last_used_at = now() WHERE id = $1")
        .bind(session)
        .execute(&db)
        .await;
    });
  }
  let (user_rph, org_rph) = (row.user.user_rph, row.user.org_rph);
  Ok((
    row.user.into_principal(Some(claims.sid), None),
    user_rph,
    org_rph,
  ))
}

#[derive(sqlx::FromRow)]
struct ApiKeyAuthRow {
  #[sqlx(flatten)]
  user: UserAuthRow,
  key_id: Uuid,
  secret_hash: String,
  key_permissions: Vec<String>,
  key_live: bool,
  key_last_used_at: Option<DateTime<Utc>>,
}

async fn from_api_key(
  state: &AppState,
  key: &str,
  prefix: &str,
  ip: Option<&ClientIp>,
) -> AppResult<(Principal, Option<i64>, Option<i64>)> {
  let row: Option<ApiKeyAuthRow> = sqlx::query_as(concat!(
    "SELECT ",
    user_auth_columns!(),
    ", k.id AS key_id, k.secret_hash, k.permissions AS key_permissions, \
     (k.revoked_at IS NULL AND (k.expires_at IS NULL OR k.expires_at > now())) AS key_live, \
     k.last_used_at AS key_last_used_at \
     FROM api_keys k JOIN users u ON u.id = k.user_id LEFT JOIN roles r ON r.id = u.custom_role_id \
     WHERE k.prefix = $1"
  ))
  .bind(prefix)
  .fetch_optional(&state.db)
  .await?;
  let Some(row) = row.filter(|r| constant_time_eq(&r.secret_hash, &sha256_hex(key.as_bytes())))
  else {
    return Err(AppError::unauthorized("Invalid API key"));
  };
  if !row.key_live || !row.user.is_active {
    return Err(AppError::unauthorized(
      "API key revoked or expired, or account disabled",
    ));
  }
  if row
    .key_last_used_at
    .is_none_or(|at| Utc::now() - at > chrono::Duration::seconds(60))
  {
    let db = state.db.clone();
    let key_id = row.key_id;
    let ip = ip.map(ClientIp::label);
    tokio::spawn(async move {
      let _ =
        sqlx::query("UPDATE api_keys SET last_used_at = now(), last_used_ip = $2 WHERE id = $1")
          .bind(key_id)
          .bind(ip)
          .execute(&db)
          .await;
    });
  }
  let key_permissions = PermSet::from_stored(&row.key_permissions);
  let (user_rph, org_rph) = (row.user.user_rph, row.user.org_rph);
  Ok((
    row
      .user
      .into_principal(None, Some((row.key_id, key_permissions))),
    user_rph,
    org_rph,
  ))
}

impl AppState {
  /// Counts the request against the caller's hourly limits.
  fn rate_limit(
    &self,
    principal: &Principal,
    user_rph: Option<i64>,
    org_rph: Option<i64>,
  ) -> AppResult<()> {
    let now = now_secs();
    let default = self.config.default_rate_limit_per_hour;
    let limit_of = |quota: Option<i64>| quota.map_or(default, |q| q.max(0) as u64);
    let mut checks = vec![(format!("u:{}", principal.user_id), limit_of(user_rph))];
    if let Some(key) = principal.api_key_id {
      checks.push((format!("k:{key}"), default));
    }
    if let (Some(org), Some(limit)) = (principal.org_id, org_rph) {
      checks.push((format!("o:{org}"), limit.max(0) as u64));
    }
    for (key, limit) in checks {
      if let Err(retry_after_secs) = self.limiter.hit(&key, limit, 3600, now) {
        return Err(AppError::RateLimited { retry_after_secs });
      }
    }
    Ok(())
  }
}

impl FromRequestParts<AppState> for Principal {
  type Rejection = AppError;

  async fn from_request_parts(
    parts: &mut Parts,
    state: &AppState,
  ) -> Result<Self, Self::Rejection> {
    let token =
      credential(parts).ok_or_else(|| AppError::unauthorized("Missing bearer token or API key"))?;
    let (principal, user_rph, org_rph) = match tokens::api_key_prefix(&token) {
      Some(prefix) => {
        from_api_key(state, &token, prefix, parts.extensions.get::<ClientIp>()).await?
      }
      None => from_access_token(state, &token).await?,
    };
    if let Some(audit) = parts.extensions.get::<Audit>() {
      audit.actor(
        Some(principal.user_id),
        principal.api_key_id,
        &principal.label(),
        principal.org_id,
      );
    }
    state.rate_limit(&principal, user_rph, org_rph)?;
    Ok(principal)
  }
}

/// Loads a user for sign-in and for the donut-sync team scope.
pub async fn load_user(
  db: &sqlx::PgPool,
  user_id: Uuid,
) -> Result<Option<UserAuthRow>, sqlx::Error> {
  sqlx::query_as(concat!(
    "SELECT ",
    user_auth_columns!(),
    " FROM users u LEFT JOIN roles r ON r.id = u.custom_role_id WHERE u.id = $1"
  ))
  .bind(user_id)
  .fetch_optional(db)
  .await
}
