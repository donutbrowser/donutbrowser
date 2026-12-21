//! Organizations and their quotas.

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
use crate::auth::{Principal, password};
use crate::error::{ApiJson, ApiPath, ApiQuery, AppError, AppResult};
use crate::quota::{self, QuotaKind, QuotaScope, UsageLine, lock_org};
use crate::rbac::Permission;
use crate::util::{Page, PageParams, normalize_email, validate_name, validate_password};

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Organization {
  pub id: Uuid,
  pub name: String,
  pub slug: String,
  /// Profiles donut-sync last counted in the organization's namespace.
  pub synced_profile_count: Option<i32>,
  pub synced_profile_count_at: Option<DateTime<Utc>>,
  pub created_at: DateTime<Utc>,
  pub updated_at: DateTime<Utc>,
}

const ORG_COLUMNS: &str =
  "id, name, slug, synced_profile_count, synced_profile_count_at, created_at, updated_at";

#[derive(Deserialize, ToSchema)]
pub struct NewOwner {
  pub email: String,
  pub display_name: Option<String>,
  /// At least 12 characters. Omit for an account that signs in only through OIDC.
  pub password: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct CreateOrganization {
  pub name: String,
  /// Lowercase letters, digits and dashes.
  pub slug: String,
  /// Creates the Organization Owner account together with the organization.
  pub owner: Option<NewOwner>,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedOrganization {
  pub organization: Organization,
  pub owner_id: Option<Uuid>,
}

fn validate_slug(slug: &str) -> AppResult<String> {
  let slug = slug.trim().to_lowercase();
  let ok = (1..=63).contains(&slug.len())
    && slug
      .bytes()
      .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    && !slug.starts_with('-');
  if ok {
    Ok(slug)
  } else {
    Err(AppError::validation(
      "slug must be 1-63 lowercase letters, digits or dashes",
    ))
  }
}

#[utoipa::path(post, path = "/api/v1/orgs", tag = "organizations", security(("bearer" = [])),
  request_body = CreateOrganization,
  responses((status = 201, body = CreatedOrganization), (status = 403, body = crate::error::ErrorBody),
            (status = 409, body = crate::error::ErrorBody)))]
pub async fn create_org(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiJson(body): ApiJson<CreateOrganization>,
) -> AppResult<(StatusCode, Json<CreatedOrganization>)> {
  audit.action("org.create");
  principal.require_super_admin()?;
  let name = validate_name("name", &body.name, 200)?;
  let slug = validate_slug(&body.slug)?;
  let owner = match body.owner {
    Some(owner) => {
      let email = normalize_email(&owner.email)?;
      let hash = match owner.password {
        Some(pw) => {
          validate_password(&pw)?;
          Some(password::hash_async(pw).await?)
        }
        None => None,
      };
      Some((email, owner.display_name.unwrap_or_default(), hash))
    }
    None => None,
  };
  let id = Uuid::new_v4();
  let mut tx = state.db.begin().await?;
  let organization: Organization = sqlx::query_as(
    "INSERT INTO organizations (id, name, slug) VALUES ($1, $2, $3) \
     RETURNING id, name, slug, synced_profile_count, synced_profile_count_at, created_at, updated_at",
  )
  .bind(id)
  .bind(&name)
  .bind(&slug)
  .fetch_one(&mut *tx)
  .await?;
  let mut owner_id = None;
  if let Some((email, display_name, hash)) = owner {
    let user = Uuid::new_v4();
    sqlx::query(
      "INSERT INTO users (id, org_id, email, display_name, password_hash, builtin_role) VALUES ($1, $2, $3, $4, $5, 'org_owner')",
    )
    .bind(user)
    .bind(id)
    .bind(email)
    .bind(display_name)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    owner_id = Some(user);
  }
  tx.commit().await?;
  audit.org(id).target("organization", id);
  Ok((
    StatusCode::CREATED,
    Json(CreatedOrganization {
      organization,
      owner_id,
    }),
  ))
}

#[utoipa::path(get, path = "/api/v1/orgs", tag = "organizations", security(("bearer" = []), ("api_key" = [])),
  params(PageParams), responses((status = 200, body = Page<Organization>)))]
pub async fn list_orgs(
  State(state): State<AppState>,
  principal: Principal,
  ApiQuery(params): ApiQuery<PageParams>,
) -> AppResult<Json<Page<Organization>>> {
  let (limit, offset, page, per_page) = PageParams::resolve(params.page, params.per_page);
  let (items, total) = if principal.is_super_admin() {
    let items: Vec<Organization> = sqlx::query_as(
      "SELECT id, name, slug, synced_profile_count, synced_profile_count_at, created_at, updated_at \
       FROM organizations ORDER BY created_at LIMIT $1 OFFSET $2",
    )
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;
    let (total,): (i64,) = sqlx::query_as("SELECT count(*) FROM organizations")
      .fetch_one(&state.db)
      .await?;
    (items, total)
  } else {
    let items: Vec<Organization> = sqlx::query_as(
      "SELECT id, name, slug, synced_profile_count, synced_profile_count_at, created_at, updated_at \
       FROM organizations WHERE id = $1",
    )
    .bind(principal.org_id)
    .fetch_all(&state.db)
    .await?;
    let total = items.len() as i64;
    (items, total)
  };
  Ok(Json(Page {
    items,
    page,
    per_page,
    total,
  }))
}

pub async fn fetch_org(db: &sqlx::PgPool, org_id: Uuid) -> AppResult<Organization> {
  let _ = ORG_COLUMNS;
  sqlx::query_as(
    "SELECT id, name, slug, synced_profile_count, synced_profile_count_at, created_at, updated_at \
     FROM organizations WHERE id = $1",
  )
  .bind(org_id)
  .fetch_optional(db)
  .await?
  .ok_or_else(|| AppError::not_found("organization"))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}", tag = "organizations", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)),
  responses((status = 200, body = Organization), (status = 403, body = crate::error::ErrorBody)))]
pub async fn get_org(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Organization>> {
  principal.require_org(org_id)?;
  Ok(Json(fetch_org(&state.db, org_id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateOrganization {
  pub name: Option<String>,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}", tag = "organizations", security(("bearer" = [])),
  params(("org_id" = Uuid, Path)), request_body = UpdateOrganization,
  responses((status = 200, body = Organization), (status = 403, body = crate::error::ErrorBody)))]
pub async fn update_org(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<UpdateOrganization>,
) -> AppResult<Json<Organization>> {
  audit
    .action("org.update")
    .org(org_id)
    .target("organization", org_id);
  principal.require_org(org_id)?;
  if !(principal.is_super_admin() || principal.is_org_owner()) {
    return Err(AppError::forbidden(
      "Only the Organization Owner or a Super Administrator can rename it",
    ));
  }
  if let Some(name) = body.name {
    let name = validate_name("name", &name, 200)?;
    sqlx::query("UPDATE organizations SET name = $2, updated_at = now() WHERE id = $1")
      .bind(org_id)
      .bind(name)
      .execute(&state.db)
      .await?;
  }
  Ok(Json(fetch_org(&state.db, org_id).await?))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}", tag = "organizations", security(("bearer" = [])),
  params(("org_id" = Uuid, Path)),
  responses((status = 204, description = "Deleted with all its data"), (status = 403, body = crate::error::ErrorBody)))]
pub async fn delete_org(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<StatusCode> {
  audit
    .action("org.delete")
    .org(org_id)
    .target("organization", org_id);
  principal.require_super_admin()?;
  let mut tx = state.db.begin().await?;
  // Custom roles are referenced by users with ON DELETE RESTRICT; users go first.
  sqlx::query("DELETE FROM users WHERE org_id = $1")
    .bind(org_id)
    .execute(&mut *tx)
    .await?;
  let done = sqlx::query("DELETE FROM organizations WHERE id = $1")
    .bind(org_id)
    .execute(&mut *tx)
    .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("organization"));
  }
  tx.commit().await?;
  Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Quota {
  pub id: Uuid,
  pub org_id: Uuid,
  pub scope: String,
  pub scope_id: Uuid,
  pub kind: String,
  pub limit_value: i64,
  pub updated_by: Option<Uuid>,
  pub updated_at: DateTime<Utc>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/quotas", tag = "quotas", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<Quota>)))]
pub async fn list_quotas(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<Quota>>> {
  principal.require_org(org_id)?;
  let quotas: Vec<Quota> = sqlx::query_as(
    "SELECT id, org_id, scope, scope_id, kind, limit_value, updated_by, updated_at FROM quotas \
     WHERE org_id = $1 ORDER BY scope, kind",
  )
  .bind(org_id)
  .fetch_all(&state.db)
  .await?;
  Ok(Json(quotas))
}

#[derive(Deserialize, ToSchema)]
pub struct SetQuota {
  pub scope: QuotaScope,
  /// The user, group or device. Omit for the organization itself.
  pub scope_id: Option<Uuid>,
  pub kind: QuotaKind,
  pub limit: i64,
}

async fn assert_scope_member(
  conn: &mut sqlx::PgConnection,
  org_id: Uuid,
  scope: QuotaScope,
  scope_id: Uuid,
) -> AppResult<()> {
  let sql: &'static str = match scope {
    QuotaScope::Org => return Ok(()),
    QuotaScope::User => "SELECT 1::int FROM users WHERE id = $1 AND org_id = $2",
    QuotaScope::Group => "SELECT 1::int FROM profile_groups WHERE id = $1 AND org_id = $2",
    QuotaScope::Device => "SELECT 1::int FROM devices WHERE id = $1 AND org_id = $2",
  };
  let found: Option<(i32,)> = sqlx::query_as(sql)
    .bind(scope_id)
    .bind(org_id)
    .fetch_optional(&mut *conn)
    .await?;
  found
    .map(|_| ())
    .ok_or_else(|| AppError::NotFound(format!("{} not found in this organization", scope.as_str())))
}

#[utoipa::path(put, path = "/api/v1/orgs/{org_id}/quotas", tag = "quotas", security(("bearer" = [])),
  params(("org_id" = Uuid, Path)), request_body = SetQuota,
  responses((status = 200, body = Quota),
            (status = 403, description = "Organization limits are set only by a Super Administrator", body = crate::error::ErrorBody),
            (status = 422, description = "Above the organization limit, or kind not settable at this level", body = crate::error::ErrorBody)))]
pub async fn set_quota(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<SetQuota>,
) -> AppResult<Json<Quota>> {
  audit
    .action("quota.set")
    .org(org_id)
    .details(serde_json::json!({ "scope": body.scope, "scope_id": body.scope_id, "kind": body.kind, "limit": body.limit }));
  principal.require_org(org_id)?;
  if body.limit < 0 {
    return Err(AppError::validation("limit must be zero or more"));
  }
  if !body.kind.scopes().contains(&body.scope) {
    return Err(AppError::validation(format!(
      "{} cannot be limited at {} level",
      body.kind.as_str(),
      body.scope.as_str()
    )));
  }
  let scope_id = match body.scope {
    QuotaScope::Org => {
      principal.require_super_admin()?;
      org_id
    }
    _ => {
      principal.require(Permission::UsersManage)?;
      body
        .scope_id
        .ok_or_else(|| AppError::validation("scope_id is required below organization level"))?
    }
  };
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  assert_scope_member(&mut tx, org_id, body.scope, scope_id).await?;
  if body.scope != QuotaScope::Org
    && let Some(org_limit) = quota::limit_of(&mut tx, body.kind, QuotaScope::Org, org_id).await?
    && body.limit > org_limit
  {
    return Err(AppError::validation(format!(
      "{} limit {} is above the organization limit {org_limit}",
      body.kind.as_str(),
      body.limit
    )));
  }
  let quota: Quota = sqlx::query_as(
    "INSERT INTO quotas (id, org_id, scope, scope_id, kind, limit_value, updated_by) VALUES ($1,$2,$3,$4,$5,$6,$7) \
     ON CONFLICT (scope, scope_id, kind) DO UPDATE SET limit_value = EXCLUDED.limit_value, \
       updated_by = EXCLUDED.updated_by, updated_at = now() \
     RETURNING id, org_id, scope, scope_id, kind, limit_value, updated_by, updated_at",
  )
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(body.scope.as_str())
  .bind(scope_id)
  .bind(body.kind.as_str())
  .bind(body.limit)
  .bind(principal.user_id)
  .fetch_one(&mut *tx)
  .await?;
  tx.commit().await?;
  audit.target("quota", quota.id);
  Ok(Json(quota))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/quotas/{quota_id}", tag = "quotas", security(("bearer" = [])),
  params(("org_id" = Uuid, Path), ("quota_id" = Uuid, Path)),
  responses((status = 204, description = "Removed: no limit at that level"), (status = 403, body = crate::error::ErrorBody)))]
pub async fn delete_quota(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, quota_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("quota.delete")
    .org(org_id)
    .target("quota", quota_id);
  principal.require_org(org_id)?;
  let found: Option<(String,)> =
    sqlx::query_as("SELECT scope FROM quotas WHERE id = $1 AND org_id = $2")
      .bind(quota_id)
      .bind(org_id)
      .fetch_optional(&state.db)
      .await?;
  let (scope,) = found.ok_or_else(|| AppError::not_found("quota"))?;
  if scope == "org" {
    principal.require_super_admin()?;
  } else {
    principal.require(Permission::UsersManage)?;
  }
  sqlx::query("DELETE FROM quotas WHERE id = $1")
    .bind(quota_id)
    .execute(&state.db)
    .await?;
  Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/usage", tag = "quotas", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<UsageLine>)))]
pub async fn org_usage(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<UsageLine>>> {
  principal.require_org(org_id)?;
  fetch_org(&state.db, org_id).await?;
  Ok(Json(quota::org_usage(&state.db, org_id).await?))
}
