//! Users of an organization, roles and group access.
//!
//! Nobody can grant what they do not hold: a role given to a user, and a
//! custom role defined or changed, must carry only permissions the actor has,
//! and an actor can manage only users whose current permissions are within
//! their own.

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
use crate::auth::{Principal, load_user, password};
use crate::error::{ApiJson, ApiPath, ApiQuery, AppError, AppResult};
use crate::quota::{QuotaKind, QuotaScope, ensure_room, lock_org};
use crate::rbac::{BuiltinRole, PermSet, Permission, RoleInfo};
use crate::routes::auth::{SessionInfo, list_sessions_of, revoke_all_sessions};
use crate::util::{Page, normalize_email, validate_name, validate_password};

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct User {
  pub id: Uuid,
  pub org_id: Option<Uuid>,
  pub email: String,
  pub display_name: String,
  pub builtin_role: Option<String>,
  pub custom_role_id: Option<Uuid>,
  pub is_active: bool,
  pub totp_enabled: bool,
  pub group_restricted: bool,
  pub allowed_group_ids: Option<Vec<Uuid>>,
  pub has_password: bool,
  pub oidc_linked: bool,
  pub last_login_at: Option<DateTime<Utc>>,
  pub created_at: DateTime<Utc>,
}

macro_rules! user_select {
  ($tail:literal) => {
    concat!(
      "SELECT u.id, u.org_id, u.email, u.display_name, u.builtin_role, u.custom_role_id, u.is_active, \
       u.totp_enabled, u.group_restricted, \
       CASE WHEN u.group_restricted THEN ARRAY(SELECT g.group_id FROM user_group_access g WHERE g.user_id = u.id) END AS allowed_group_ids, \
       (u.password_hash IS NOT NULL) AS has_password, (u.oidc_subject IS NOT NULL) AS oidc_linked, \
       u.last_login_at, u.created_at FROM users u ",
      $tail
    )
  };
}

async fn fetch_user(db: &sqlx::PgPool, org_id: Uuid, user_id: Uuid) -> AppResult<User> {
  sqlx::query_as(user_select!("WHERE u.id = $1 AND u.org_id = $2"))
    .bind(user_id)
    .bind(org_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::not_found("user"))
}

/// The role a request names, as stored, with its permissions.
struct ResolvedRole {
  builtin: Option<String>,
  custom: Option<Uuid>,
  permissions: PermSet,
  is_owner: bool,
}

async fn resolve_role(
  db: &sqlx::PgPool,
  org_id: Uuid,
  role: Option<&str>,
  custom_role_id: Option<Uuid>,
) -> AppResult<ResolvedRole> {
  match (role, custom_role_id) {
    (Some(key), None) => {
      let role = BuiltinRole::parse(key)
        .ok_or_else(|| AppError::validation(format!("unknown role {key}")))?;
      if role == BuiltinRole::SuperAdmin {
        return Err(AppError::validation(
          "Super Administrators are server-wide; create them with `jft-server create-admin`",
        ));
      }
      Ok(ResolvedRole {
        builtin: Some(role.key().to_string()),
        custom: None,
        permissions: role.permissions(),
        is_owner: role == BuiltinRole::OrgOwner,
      })
    }
    (None, Some(id)) => {
      let found: Option<(Vec<String>,)> =
        sqlx::query_as("SELECT permissions FROM roles WHERE id = $1 AND org_id = $2")
          .bind(id)
          .bind(org_id)
          .fetch_optional(db)
          .await?;
      let (permissions,) = found.ok_or_else(|| AppError::not_found("role"))?;
      Ok(ResolvedRole {
        builtin: None,
        custom: Some(id),
        permissions: PermSet::from_stored(&permissions).without_server_scoped(),
        is_owner: false,
      })
    }
    _ => Err(AppError::validation(
      "give exactly one of role or custom_role_id",
    )),
  }
}

fn ensure_grantable(principal: &Principal, permissions: PermSet) -> AppResult<()> {
  if permissions.is_subset_of(principal.permissions) {
    Ok(())
  } else {
    let missing: Vec<String> = permissions
      .iter()
      .filter(|p| !principal.has(*p))
      .map(|p| p.as_str().to_string())
      .collect();
    Err(AppError::forbidden(format!(
      "You cannot grant permissions you do not hold: {}",
      missing.join(", ")
    )))
  }
}

/// The actor may manage this user: same organization, not more powerful.
async fn ensure_manageable(
  state: &AppState,
  principal: &Principal,
  org_id: Uuid,
  user_id: Uuid,
) -> AppResult<User> {
  principal.require_org_permission(org_id, Permission::UsersManage)?;
  let user = fetch_user(&state.db, org_id, user_id).await?;
  let target = load_user(&state.db, user_id)
    .await?
    .ok_or_else(|| AppError::not_found("user"))?;
  if !principal.is_super_admin() {
    ensure_grantable(principal, target.permissions())
      .map_err(|_| AppError::forbidden("This user holds permissions you do not have"))?;
  }
  Ok(user)
}

async fn other_active_owners(db: &sqlx::PgPool, org_id: Uuid, except: Uuid) -> AppResult<i64> {
  let (count,): (i64,) = sqlx::query_as(
    "SELECT count(*) FROM users WHERE org_id = $1 AND builtin_role = 'org_owner' AND is_active AND id <> $2",
  )
  .bind(org_id)
  .bind(except)
  .fetch_one(db)
  .await?;
  Ok(count)
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UserListParams {
  pub page: Option<u32>,
  pub per_page: Option<u32>,
  /// Matches email or display name.
  pub q: Option<String>,
  pub active: Option<bool>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/users", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), UserListParams),
  responses((status = 200, body = Page<User>), (status = 403, body = crate::error::ErrorBody)))]
pub async fn list_users(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiQuery(params): ApiQuery<UserListParams>,
) -> AppResult<Json<Page<User>>> {
  principal.require_org(org_id)?;
  if !(principal.has(Permission::UsersManage) || principal.has(Permission::AuditView)) {
    return Err(AppError::forbidden(
      "Missing permission users.manage or audit.view",
    ));
  }
  let (limit, offset, page, per_page) =
    crate::util::PageParams::resolve(params.page, params.per_page);
  let pattern = params.q.map(|q| format!("%{}%", q.replace(['%', '_'], "")));
  let items: Vec<User> = sqlx::query_as(user_select!(
    "WHERE u.org_id = $1 AND ($2::text IS NULL OR u.email ILIKE $2 OR u.display_name ILIKE $2) \
     AND ($3::bool IS NULL OR u.is_active = $3) ORDER BY u.created_at LIMIT $4 OFFSET $5"
  ))
  .bind(org_id)
  .bind(&pattern)
  .bind(params.active)
  .bind(limit)
  .bind(offset)
  .fetch_all(&state.db)
  .await?;
  let (total,): (i64,) = sqlx::query_as(
    "SELECT count(*) FROM users u WHERE u.org_id = $1 AND ($2::text IS NULL OR u.email ILIKE $2 OR u.display_name ILIKE $2) \
     AND ($3::bool IS NULL OR u.is_active = $3)",
  )
  .bind(org_id)
  .bind(&pattern)
  .bind(params.active)
  .fetch_one(&state.db)
  .await?;
  Ok(Json(Page {
    items,
    page,
    per_page,
    total,
  }))
}

#[derive(Deserialize, ToSchema)]
pub struct CreateUser {
  pub email: String,
  pub display_name: Option<String>,
  /// At least 12 characters. Omit for an account that signs in only through OIDC.
  pub password: Option<String>,
  /// A built-in role key: org_owner, admin, manager, operator, auditor, read_only.
  pub role: Option<String>,
  pub custom_role_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/users", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = CreateUser,
  responses((status = 201, body = User), (status = 403, description = "Missing permission, escalation or quota", body = crate::error::ErrorBody),
            (status = 409, body = crate::error::ErrorBody)))]
pub async fn create_user(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<CreateUser>,
) -> AppResult<(StatusCode, Json<User>)> {
  audit.action("user.create").org(org_id);
  principal.require_org_permission(org_id, Permission::UsersManage)?;
  let email = normalize_email(&body.email)?;
  let role = resolve_role(&state.db, org_id, body.role.as_deref(), body.custom_role_id).await?;
  ensure_grantable(&principal, role.permissions)?;
  let hash = match body.password {
    Some(pw) => {
      validate_password(&pw)?;
      Some(password::hash_async(pw).await?)
    }
    None => None,
  };
  let id = Uuid::new_v4();
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  ensure_room(&mut tx, QuotaKind::Users, &[(QuotaScope::Org, org_id)], 1).await?;
  sqlx::query(
    "INSERT INTO users (id, org_id, email, display_name, password_hash, builtin_role, custom_role_id) \
     VALUES ($1, $2, $3, $4, $5, $6, $7)",
  )
  .bind(id)
  .bind(org_id)
  .bind(&email)
  .bind(body.display_name.unwrap_or_default())
  .bind(hash)
  .bind(&role.builtin)
  .bind(role.custom)
  .execute(&mut *tx)
  .await?;
  tx.commit().await?;
  audit.target("user", id).details(
    serde_json::json!({ "email": email, "role": role.builtin, "custom_role_id": role.custom }),
  );
  Ok((
    StatusCode::CREATED,
    Json(fetch_user(&state.db, org_id, id).await?),
  ))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/users/{user_id}", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("user_id" = Uuid, Path)),
  responses((status = 200, body = User), (status = 404, body = crate::error::ErrorBody)))]
pub async fn get_user(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath((org_id, user_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<Json<User>> {
  principal.require_org(org_id)?;
  if user_id != principal.user_id
    && !(principal.has(Permission::UsersManage) || principal.has(Permission::AuditView))
  {
    return Err(AppError::forbidden(
      "Missing permission users.manage or audit.view",
    ));
  }
  Ok(Json(fetch_user(&state.db, org_id, user_id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateUser {
  pub display_name: Option<String>,
  pub role: Option<String>,
  pub custom_role_id: Option<Uuid>,
  pub is_active: Option<bool>,
  /// Sets a new password and signs the user out everywhere.
  pub password: Option<String>,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/users/{user_id}", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("user_id" = Uuid, Path)), request_body = UpdateUser,
  responses((status = 200, body = User), (status = 403, body = crate::error::ErrorBody)))]
pub async fn update_user(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, user_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<UpdateUser>,
) -> AppResult<Json<User>> {
  audit
    .action("user.update")
    .org(org_id)
    .target("user", user_id);
  let current = ensure_manageable(&state, &principal, org_id, user_id).await?;
  let changes_role = body.role.is_some() || body.custom_role_id.is_some();
  if user_id == principal.user_id && (changes_role || body.is_active.is_some()) {
    return Err(AppError::forbidden(
      "You cannot change your own role or status",
    ));
  }
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  if changes_role {
    let role = resolve_role(&state.db, org_id, body.role.as_deref(), body.custom_role_id).await?;
    ensure_grantable(&principal, role.permissions)?;
    if current.builtin_role.as_deref() == Some("org_owner")
      && !role.is_owner
      && other_active_owners(&state.db, org_id, user_id).await? == 0
    {
      return Err(AppError::conflict(
        "An organization keeps at least one active owner",
      ));
    }
    sqlx::query(
      "UPDATE users SET builtin_role = $2, custom_role_id = $3, updated_at = now() WHERE id = $1",
    )
    .bind(user_id)
    .bind(&role.builtin)
    .bind(role.custom)
    .execute(&mut *tx)
    .await?;
  }
  if let Some(name) = body.display_name {
    sqlx::query("UPDATE users SET display_name = $2, updated_at = now() WHERE id = $1")
      .bind(user_id)
      .bind(name.trim())
      .execute(&mut *tx)
      .await?;
  }
  if let Some(active) = body.is_active {
    if active && !current.is_active {
      ensure_room(&mut tx, QuotaKind::Users, &[(QuotaScope::Org, org_id)], 1).await?;
    }
    if !active
      && current.builtin_role.as_deref() == Some("org_owner")
      && other_active_owners(&state.db, org_id, user_id).await? == 0
    {
      return Err(AppError::conflict(
        "An organization keeps at least one active owner",
      ));
    }
    sqlx::query("UPDATE users SET is_active = $2, updated_at = now() WHERE id = $1")
      .bind(user_id)
      .bind(active)
      .execute(&mut *tx)
      .await?;
    if !active {
      revoke_all_sessions(&mut tx, user_id, "account_disabled").await?;
    }
  }
  if let Some(pw) = body.password {
    validate_password(&pw)?;
    let hash = password::hash_async(pw).await?;
    sqlx::query("UPDATE users SET password_hash = $2, failed_logins = 0, locked_until = NULL, updated_at = now() WHERE id = $1")
      .bind(user_id)
      .bind(hash)
      .execute(&mut *tx)
      .await?;
    revoke_all_sessions(&mut tx, user_id, "password_reset_by_admin").await?;
  }
  tx.commit().await?;
  Ok(Json(fetch_user(&state.db, org_id, user_id).await?))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/users/{user_id}", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("user_id" = Uuid, Path)),
  responses((status = 204, description = "Deleted"), (status = 403, body = crate::error::ErrorBody)))]
pub async fn delete_user(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, user_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("user.delete")
    .org(org_id)
    .target("user", user_id);
  let current = ensure_manageable(&state, &principal, org_id, user_id).await?;
  if user_id == principal.user_id {
    return Err(AppError::forbidden("You cannot delete your own account"));
  }
  if current.builtin_role.as_deref() == Some("org_owner")
    && other_active_owners(&state.db, org_id, user_id).await? == 0
  {
    return Err(AppError::conflict(
      "An organization keeps at least one active owner",
    ));
  }
  sqlx::query("DELETE FROM users WHERE id = $1")
    .bind(user_id)
    .execute(&state.db)
    .await?;
  Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/users/{user_id}/sessions", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("user_id" = Uuid, Path)),
  responses((status = 200, body = Vec<SessionInfo>)))]
pub async fn user_sessions(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath((org_id, user_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<Json<Vec<SessionInfo>>> {
  ensure_manageable(&state, &principal, org_id, user_id).await?;
  Ok(Json(list_sessions_of(&state.db, user_id, None).await?))
}

#[derive(Serialize, ToSchema)]
pub struct Revoked {
  pub revoked_sessions: u64,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/users/{user_id}/revoke-sessions", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("user_id" = Uuid, Path)),
  responses((status = 200, description = "Every session ends now; access tokens stop working on their next request", body = Revoked)))]
pub async fn revoke_user_sessions(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, user_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<Json<Revoked>> {
  audit
    .action("user.revoke_sessions")
    .org(org_id)
    .target("user", user_id);
  ensure_manageable(&state, &principal, org_id, user_id).await?;
  let mut conn = state.db.acquire().await?;
  let revoked_sessions = revoke_all_sessions(&mut conn, user_id, "revoked_by_admin").await?;
  Ok(Json(Revoked { revoked_sessions }))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/users/{user_id}/reset-totp", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("user_id" = Uuid, Path)),
  responses((status = 204, description = "TOTP removed; the user can enroll again")))]
pub async fn reset_user_totp(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, user_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("user.reset_totp")
    .org(org_id)
    .target("user", user_id);
  ensure_manageable(&state, &principal, org_id, user_id).await?;
  sqlx::query(
    "UPDATE users SET totp_enabled = false, totp_secret = NULL, totp_last_step = NULL, updated_at = now() WHERE id = $1",
  )
  .bind(user_id)
  .execute(&state.db)
  .await?;
  Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct GroupAccess {
  /// `null`: every group. A list: only these groups.
  pub group_ids: Option<Vec<Uuid>>,
}

#[utoipa::path(put, path = "/api/v1/orgs/{org_id}/users/{user_id}/groups", tag = "users", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("user_id" = Uuid, Path)), request_body = GroupAccess,
  responses((status = 200, body = User)))]
pub async fn set_user_groups(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, user_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<GroupAccess>,
) -> AppResult<Json<User>> {
  audit
    .action("user.set_groups")
    .org(org_id)
    .target("user", user_id)
    .details(serde_json::json!({ "group_ids": body.group_ids }));
  ensure_manageable(&state, &principal, org_id, user_id).await?;
  let mut tx = state.db.begin().await?;
  sqlx::query("DELETE FROM user_group_access WHERE user_id = $1")
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
  match &body.group_ids {
    None => {
      sqlx::query("UPDATE users SET group_restricted = false, updated_at = now() WHERE id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    }
    Some(groups) => {
      let (found,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM profile_groups WHERE org_id = $1 AND id = ANY($2)")
          .bind(org_id)
          .bind(groups)
          .fetch_one(&mut *tx)
          .await?;
      let mut unique = groups.clone();
      unique.sort();
      unique.dedup();
      if found != unique.len() as i64 {
        return Err(AppError::NotFound(
          "a group is not in this organization".to_string(),
        ));
      }
      sqlx::query(
        "INSERT INTO user_group_access (user_id, group_id) SELECT $1, unnest($2::uuid[])",
      )
      .bind(user_id)
      .bind(&unique)
      .execute(&mut *tx)
      .await?;
      sqlx::query("UPDATE users SET group_restricted = true, updated_at = now() WHERE id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    }
  }
  tx.commit().await?;
  Ok(Json(fetch_user(&state.db, org_id, user_id).await?))
}

#[utoipa::path(get, path = "/api/v1/roles", tag = "roles", security(("bearer" = []), ("api_key" = [])),
  responses((status = 200, description = "Built-in roles", body = Vec<RoleInfo>)))]
pub async fn builtin_roles(_principal: Principal) -> Json<Vec<RoleInfo>> {
  Json(
    BuiltinRole::ALL
      .into_iter()
      .map(BuiltinRole::info)
      .collect(),
  )
}

#[utoipa::path(get, path = "/api/v1/permissions", tag = "roles", security(("bearer" = []), ("api_key" = [])),
  responses((status = 200, body = Vec<String>)))]
pub async fn permissions(_principal: Principal) -> Json<Vec<String>> {
  Json(
    Permission::ALL
      .iter()
      .map(|p| p.as_str().to_string())
      .collect(),
  )
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct CustomRole {
  pub id: Uuid,
  pub org_id: Uuid,
  pub name: String,
  pub description: String,
  pub permissions: Vec<String>,
  pub created_at: DateTime<Utc>,
  pub updated_at: DateTime<Utc>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/roles", tag = "roles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<CustomRole>)))]
pub async fn list_roles(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<CustomRole>>> {
  principal.require_org(org_id)?;
  Ok(Json(
    sqlx::query_as(
      "SELECT id, org_id, name, description, permissions, created_at, updated_at FROM roles WHERE org_id = $1 ORDER BY name",
    )
    .bind(org_id)
    .fetch_all(&state.db)
    .await?,
  ))
}

#[derive(Deserialize, ToSchema)]
pub struct RoleInput {
  pub name: String,
  pub description: Option<String>,
  pub permissions: Vec<String>,
}

fn parse_role_permissions(principal: &Principal, names: &[String]) -> AppResult<PermSet> {
  let set = PermSet::parse_names(names).map_err(AppError::validation)?;
  if set.iter().any(Permission::is_server_scoped) {
    return Err(AppError::validation(
      "server.manage, backups.create and backups.restore act on the whole server and cannot be in an organization role",
    ));
  }
  ensure_grantable(principal, set)?;
  Ok(set)
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/roles", tag = "roles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = RoleInput,
  responses((status = 201, body = CustomRole), (status = 403, description = "Missing roles.manage or escalation", body = crate::error::ErrorBody)))]
pub async fn create_role(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<RoleInput>,
) -> AppResult<(StatusCode, Json<CustomRole>)> {
  audit
    .action("role.create")
    .org(org_id)
    .details(serde_json::json!({ "name": body.name, "permissions": body.permissions }));
  principal.require_org_permission(org_id, Permission::RolesManage)?;
  let name = validate_name("name", &body.name, 100)?;
  let set = parse_role_permissions(&principal, &body.permissions)?;
  let role: CustomRole = sqlx::query_as(
    "INSERT INTO roles (id, org_id, name, description, permissions, created_by) VALUES ($1,$2,$3,$4,$5,$6) \
     RETURNING id, org_id, name, description, permissions, created_at, updated_at",
  )
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(name)
  .bind(body.description.unwrap_or_default())
  .bind(set.names())
  .bind(principal.user_id)
  .fetch_one(&state.db)
  .await?;
  audit.target("role", role.id);
  Ok((StatusCode::CREATED, Json(role)))
}

async fn editable_role(
  state: &AppState,
  principal: &Principal,
  org_id: Uuid,
  role_id: Uuid,
) -> AppResult<()> {
  principal.require_org_permission(org_id, Permission::RolesManage)?;
  let found: Option<(Vec<String>,)> =
    sqlx::query_as("SELECT permissions FROM roles WHERE id = $1 AND org_id = $2")
      .bind(role_id)
      .bind(org_id)
      .fetch_optional(&state.db)
      .await?;
  let (current,) = found.ok_or_else(|| AppError::not_found("role"))?;
  ensure_grantable(principal, PermSet::from_stored(&current))
    .map_err(|_| AppError::forbidden("This role holds permissions you do not have"))
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/roles/{role_id}", tag = "roles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("role_id" = Uuid, Path)), request_body = RoleInput,
  responses((status = 200, body = CustomRole), (status = 403, body = crate::error::ErrorBody)))]
pub async fn update_role(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, role_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<RoleInput>,
) -> AppResult<Json<CustomRole>> {
  audit
    .action("role.update")
    .org(org_id)
    .target("role", role_id)
    .details(serde_json::json!({ "name": body.name, "permissions": body.permissions }));
  editable_role(&state, &principal, org_id, role_id).await?;
  let name = validate_name("name", &body.name, 100)?;
  let set = parse_role_permissions(&principal, &body.permissions)?;
  let role: CustomRole = sqlx::query_as(
    "UPDATE roles SET name = $3, description = $4, permissions = $5, updated_at = now() WHERE id = $1 AND org_id = $2 \
     RETURNING id, org_id, name, description, permissions, created_at, updated_at",
  )
  .bind(role_id)
  .bind(org_id)
  .bind(name)
  .bind(body.description.unwrap_or_default())
  .bind(set.names())
  .fetch_one(&state.db)
  .await?;
  Ok(Json(role))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/roles/{role_id}", tag = "roles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("role_id" = Uuid, Path)),
  responses((status = 204, description = "Deleted"), (status = 409, description = "Still assigned to users", body = crate::error::ErrorBody)))]
pub async fn delete_role(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, role_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("role.delete")
    .org(org_id)
    .target("role", role_id);
  editable_role(&state, &principal, org_id, role_id).await?;
  sqlx::query("DELETE FROM roles WHERE id = $1 AND org_id = $2")
    .bind(role_id)
    .bind(org_id)
    .execute(&state.db)
    .await?;
  Ok(StatusCode::NO_CONTENT)
}
