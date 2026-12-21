//! Profile metadata, launches (leases that count toward the concurrent quota)
//! and task runs (leases that count toward the parallel task quota).

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::Principal;
use crate::error::{ApiJson, ApiPath, ApiQuery, AppError, AppResult};
use crate::quota::{QuotaKind, QuotaScope, ensure_room, lock_org};
use crate::rbac::Permission;
use crate::routes::policies;
use crate::util::{Page, PageParams, validate_name};

fn double_option<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
  d: D,
) -> Result<Option<Option<T>>, D::Error> {
  Ok(Some(Option::deserialize(d)?))
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Profile {
  pub id: Uuid,
  pub org_id: Uuid,
  pub name: String,
  pub browser: String,
  /// The desktop app's profile id.
  pub external_id: Option<String>,
  pub group_id: Option<Uuid>,
  pub template_id: Option<Uuid>,
  pub network_connection_id: Option<Uuid>,
  pub notes: String,
  pub storage_bytes: i64,
  pub owner_id: Option<Uuid>,
  pub created_by: Option<Uuid>,
  pub created_at: DateTime<Utc>,
  pub updated_at: DateTime<Utc>,
  pub tags: Vec<String>,
  pub running: bool,
}

macro_rules! profile_select {
  () => {
    "SELECT p.id, p.org_id, p.name, p.browser, p.external_id, p.group_id, p.template_id, p.network_connection_id, \
     p.notes, p.storage_bytes, p.owner_id, p.created_by, p.created_at, p.updated_at, \
     ARRAY(SELECT t.name FROM profile_tags pt JOIN tags t ON t.id = pt.tag_id WHERE pt.profile_id = p.id ORDER BY t.name) AS tags, \
     EXISTS(SELECT 1 FROM profile_launches l WHERE l.profile_id = p.id AND l.stopped_at IS NULL AND l.expires_at > now()) AS running \
     FROM profiles p "
  };
}

async fn fetch_profile(
  conn: &mut PgConnection,
  org_id: Uuid,
  profile_id: Uuid,
) -> AppResult<Profile> {
  sqlx::query_as(concat!(
    profile_select!(),
    "WHERE p.id = $1 AND p.org_id = $2"
  ))
  .bind(profile_id)
  .bind(org_id)
  .fetch_optional(conn)
  .await?
  .ok_or_else(|| AppError::not_found("profile"))
}

/// A profile the caller may see: in the organization and in a reachable group.
async fn reachable_profile(
  conn: &mut PgConnection,
  principal: &Principal,
  org_id: Uuid,
  profile_id: Uuid,
) -> AppResult<Profile> {
  let profile = fetch_profile(conn, org_id, profile_id).await?;
  if !principal.can_reach_group(profile.group_id) {
    return Err(AppError::not_found("profile"));
  }
  Ok(profile)
}

async fn assert_in_org(
  conn: &mut PgConnection,
  sql: &'static str,
  id: Option<Uuid>,
  org_id: Uuid,
  what: &str,
) -> AppResult<()> {
  let Some(id) = id else { return Ok(()) };
  let found: Option<(i32,)> = sqlx::query_as(sql)
    .bind(id)
    .bind(org_id)
    .fetch_optional(&mut *conn)
    .await?;
  found
    .map(|_| ())
    .ok_or_else(|| AppError::NotFound(format!("{what} not found in this organization")))
}

async fn set_tags(
  conn: &mut PgConnection,
  org_id: Uuid,
  profile_id: Uuid,
  tags: &[String],
) -> AppResult<()> {
  let mut names = Vec::with_capacity(tags.len());
  for tag in tags {
    names.push(validate_name("tag", tag, 100)?);
  }
  names.sort();
  names.dedup();
  if names.len() > 50 {
    return Err(AppError::validation("at most 50 tags per profile"));
  }
  sqlx::query("DELETE FROM profile_tags WHERE profile_id = $1")
    .bind(profile_id)
    .execute(&mut *conn)
    .await?;
  if names.is_empty() {
    return Ok(());
  }
  sqlx::query(
    "INSERT INTO tags (id, org_id, name) SELECT gen_random_uuid(), $1, n FROM unnest($2::text[]) AS n \
     ON CONFLICT (org_id, name) DO NOTHING",
  )
  .bind(org_id)
  .bind(&names)
  .execute(&mut *conn)
  .await?;
  sqlx::query(
    "INSERT INTO profile_tags (profile_id, tag_id) SELECT $1, id FROM tags WHERE org_id = $2 AND name = ANY($3)",
  )
  .bind(profile_id)
  .bind(org_id)
  .bind(&names)
  .execute(&mut *conn)
  .await?;
  Ok(())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProfileListParams {
  pub page: Option<u32>,
  pub per_page: Option<u32>,
  /// Name contains (case-insensitive).
  pub q: Option<String>,
  pub group_id: Option<Uuid>,
  /// Only profiles in no group.
  pub ungrouped: Option<bool>,
  pub tag: Option<String>,
  pub browser: Option<String>,
  pub owner_id: Option<Uuid>,
  pub running: Option<bool>,
  /// name, created_at (default), updated_at or storage_bytes.
  pub sort: Option<String>,
  /// asc or desc (default).
  pub order: Option<String>,
}

fn push_filters(
  query: &mut QueryBuilder<Postgres>,
  org_id: Uuid,
  principal: &Principal,
  params: &ProfileListParams,
) {
  query.push(" WHERE p.org_id = ").push_bind(org_id);
  if let Some(allowed) = &principal.allowed_groups {
    query
      .push(" AND p.group_id = ANY(")
      .push_bind(allowed)
      .push(")");
  }
  if let Some(q) = &params.q {
    query
      .push(" AND p.name ILIKE ")
      .push_bind(format!("%{}%", q.replace(['%', '_'], "")));
  }
  if let Some(group) = params.group_id {
    query.push(" AND p.group_id = ").push_bind(group);
  }
  if params.ungrouped == Some(true) {
    query.push(" AND p.group_id IS NULL");
  }
  if let Some(tag) = &params.tag {
    query
      .push(" AND EXISTS (SELECT 1 FROM profile_tags pt JOIN tags t ON t.id = pt.tag_id WHERE pt.profile_id = p.id AND t.name = ")
      .push_bind(tag)
      .push(")");
  }
  if let Some(browser) = &params.browser {
    query.push(" AND p.browser = ").push_bind(browser);
  }
  if let Some(owner) = params.owner_id {
    query.push(" AND p.owner_id = ").push_bind(owner);
  }
  if let Some(running) = params.running {
    query.push(if running { " AND " } else { " AND NOT " }).push(
      "EXISTS(SELECT 1 FROM profile_launches l WHERE l.profile_id = p.id AND l.stopped_at IS NULL AND l.expires_at > now())",
    );
  }
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/profiles", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ProfileListParams),
  responses((status = 200, body = Page<Profile>), (status = 403, body = crate::error::ErrorBody)))]
pub async fn list_profiles(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiQuery(params): ApiQuery<ProfileListParams>,
) -> AppResult<Json<Page<Profile>>> {
  principal.require_org_permission(org_id, Permission::ProfilesView)?;
  let (limit, offset, page, per_page) = PageParams::resolve(params.page, params.per_page);
  let sort = match params.sort.as_deref() {
    None | Some("created_at") => "p.created_at",
    Some("name") => "p.name",
    Some("updated_at") => "p.updated_at",
    Some("storage_bytes") => "p.storage_bytes",
    Some(other) => return Err(AppError::validation(format!("cannot sort by {other}"))),
  };
  let order = match params.order.as_deref() {
    None | Some("desc") => "DESC",
    Some("asc") => "ASC",
    Some(other) => {
      return Err(AppError::validation(format!(
        "order must be asc or desc, not {other}"
      )));
    }
  };

  let mut query = QueryBuilder::<Postgres>::new(profile_select!());
  push_filters(&mut query, org_id, &principal, &params);
  // `sort` and `order` come from the fixed lists above, never from the request text.
  query
    .push(format!(" ORDER BY {sort} {order}, p.id {order} LIMIT "))
    .push_bind(limit)
    .push(" OFFSET ")
    .push_bind(offset);
  let items: Vec<Profile> = query.build_query_as().fetch_all(&state.db).await?;

  let mut count = QueryBuilder::<Postgres>::new("SELECT count(*) FROM profiles p");
  push_filters(&mut count, org_id, &principal, &params);
  let (total,): (i64,) = count.build_query_as().fetch_one(&state.db).await?;
  Ok(Json(Page {
    items,
    page,
    per_page,
    total,
  }))
}

#[derive(Deserialize, ToSchema)]
pub struct CreateProfile {
  pub name: String,
  pub browser: Option<String>,
  pub external_id: Option<String>,
  pub group_id: Option<Uuid>,
  pub template_id: Option<Uuid>,
  pub network_connection_id: Option<Uuid>,
  pub notes: Option<String>,
  pub storage_bytes: Option<i64>,
  /// Tag names; unknown tags are created.
  pub tags: Option<Vec<String>>,
  /// Defaults to the caller. Another user needs users.manage.
  pub owner_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/profiles", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = CreateProfile,
  responses((status = 201, body = Profile),
            (status = 403, description = "Missing permission or `quota_exceeded`", body = crate::error::ErrorBody),
            (status = 409, body = crate::error::ErrorBody)))]
pub async fn create_profile(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<CreateProfile>,
) -> AppResult<(StatusCode, Json<Profile>)> {
  audit.action("profile.create").org(org_id);
  principal.require_org_permission(org_id, Permission::ProfilesCreate)?;
  let name = validate_name("name", &body.name, 200)?;
  let storage = body.storage_bytes.unwrap_or(0);
  if storage < 0 {
    return Err(AppError::validation("storage_bytes must be zero or more"));
  }
  if !principal.can_reach_group(body.group_id) {
    return Err(AppError::forbidden(
      "You can create profiles only in your groups",
    ));
  }
  // A Super Administrator belongs to no organization: their profiles have no
  // owner unless they name one.
  let owner = body
    .owner_id
    .or(principal.org_id.map(|_| principal.user_id));
  if owner.is_some_and(|o| o != principal.user_id) {
    principal.require(Permission::UsersManage)?;
  }
  let browser = body.browser.unwrap_or_default();
  let id = Uuid::new_v4();
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  policies::load(&mut *tx, org_id)
    .await?
    .check_browser(&browser)?;
  assert_in_org(
    &mut tx,
    "SELECT 1::int FROM profile_groups WHERE id = $1 AND org_id = $2",
    body.group_id,
    org_id,
    "group",
  )
  .await?;
  assert_in_org(
    &mut tx,
    "SELECT 1::int FROM profile_templates WHERE id = $1 AND org_id = $2",
    body.template_id,
    org_id,
    "template",
  )
  .await?;
  assert_in_org(
    &mut tx,
    "SELECT 1::int FROM network_connections WHERE id = $1 AND org_id = $2",
    body.network_connection_id,
    org_id,
    "network connection",
  )
  .await?;
  assert_in_org(
    &mut tx,
    "SELECT 1::int FROM users WHERE id = $1 AND org_id = $2",
    owner,
    org_id,
    "owner",
  )
  .await?;
  let mut scopes = vec![(QuotaScope::Org, org_id)];
  if let Some(owner) = owner {
    scopes.push((QuotaScope::User, owner));
  }
  if let Some(group) = body.group_id {
    scopes.push((QuotaScope::Group, group));
  }
  ensure_room(&mut tx, QuotaKind::Profiles, &scopes, 1).await?;
  ensure_room(&mut tx, QuotaKind::StorageBytes, &scopes, storage).await?;
  sqlx::query(
    "INSERT INTO profiles (id, org_id, name, browser, external_id, group_id, template_id, network_connection_id, \
     notes, storage_bytes, owner_id, created_by) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
  )
  .bind(id)
  .bind(org_id)
  .bind(name)
  .bind(browser)
  .bind(body.external_id)
  .bind(body.group_id)
  .bind(body.template_id)
  .bind(body.network_connection_id)
  .bind(body.notes.unwrap_or_default())
  .bind(storage)
  .bind(owner)
  .bind(principal.user_id)
  .execute(&mut *tx)
  .await?;
  if let Some(tags) = &body.tags {
    set_tags(&mut tx, org_id, id, tags).await?;
  }
  let profile = fetch_profile(&mut tx, org_id, id).await?;
  tx.commit().await?;
  audit.target("profile", id);
  Ok((StatusCode::CREATED, Json(profile)))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/profiles/{profile_id}", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("profile_id" = Uuid, Path)),
  responses((status = 200, body = Profile), (status = 404, body = crate::error::ErrorBody)))]
pub async fn get_profile(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath((org_id, profile_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<Json<Profile>> {
  principal.require_org_permission(org_id, Permission::ProfilesView)?;
  let mut conn = state.db.acquire().await?;
  Ok(Json(
    reachable_profile(&mut conn, &principal, org_id, profile_id).await?,
  ))
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateProfile {
  pub name: Option<String>,
  pub browser: Option<String>,
  #[serde(default, deserialize_with = "double_option")]
  pub external_id: Option<Option<String>>,
  /// `null` moves the profile out of its group.
  #[serde(default, deserialize_with = "double_option")]
  pub group_id: Option<Option<Uuid>>,
  #[serde(default, deserialize_with = "double_option")]
  pub template_id: Option<Option<Uuid>>,
  #[serde(default, deserialize_with = "double_option")]
  pub network_connection_id: Option<Option<Uuid>>,
  pub notes: Option<String>,
  pub storage_bytes: Option<i64>,
  /// Replaces the tags.
  pub tags: Option<Vec<String>>,
  pub owner_id: Option<Uuid>,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/profiles/{profile_id}", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("profile_id" = Uuid, Path)), request_body = UpdateProfile,
  responses((status = 200, body = Profile), (status = 403, body = crate::error::ErrorBody), (status = 404, body = crate::error::ErrorBody)))]
pub async fn update_profile(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, profile_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<UpdateProfile>,
) -> AppResult<Json<Profile>> {
  audit
    .action("profile.update")
    .org(org_id)
    .target("profile", profile_id);
  principal.require_org_permission(org_id, Permission::ProfilesEdit)?;
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  let current = reachable_profile(&mut tx, &principal, org_id, profile_id).await?;
  if let Some(browser) = body.browser.as_deref()
    && browser != current.browser
  {
    policies::load(&mut *tx, org_id)
      .await?
      .check_browser(browser)?;
  }

  let group = body.group_id.unwrap_or(current.group_id);
  if !principal.can_reach_group(group) {
    return Err(AppError::forbidden(
      "You can move profiles only into your groups",
    ));
  }
  let owner = body.owner_id.or(current.owner_id);
  if body.owner_id.is_some() && body.owner_id != current.owner_id {
    principal.require(Permission::UsersManage)?;
    assert_in_org(
      &mut tx,
      "SELECT 1::int FROM users WHERE id = $1 AND org_id = $2",
      body.owner_id,
      org_id,
      "owner",
    )
    .await?;
  }
  let template = body.template_id.unwrap_or(current.template_id);
  let network = body
    .network_connection_id
    .unwrap_or(current.network_connection_id);
  assert_in_org(
    &mut tx,
    "SELECT 1::int FROM profile_groups WHERE id = $1 AND org_id = $2",
    group,
    org_id,
    "group",
  )
  .await?;
  assert_in_org(
    &mut tx,
    "SELECT 1::int FROM profile_templates WHERE id = $1 AND org_id = $2",
    template,
    org_id,
    "template",
  )
  .await?;
  assert_in_org(
    &mut tx,
    "SELECT 1::int FROM network_connections WHERE id = $1 AND org_id = $2",
    network,
    org_id,
    "network connection",
  )
  .await?;

  let storage = body.storage_bytes.unwrap_or(current.storage_bytes);
  if storage < 0 {
    return Err(AppError::validation("storage_bytes must be zero or more"));
  }
  // A profile that moves counts once more where it arrives; growth counts everywhere.
  let mut arriving = vec![];
  if owner != current.owner_id
    && let Some(owner) = owner
  {
    arriving.push((QuotaScope::User, owner));
  }
  if group != current.group_id
    && let Some(group) = group
  {
    arriving.push((QuotaScope::Group, group));
  }
  ensure_room(&mut tx, QuotaKind::Profiles, &arriving, 1).await?;
  ensure_room(&mut tx, QuotaKind::StorageBytes, &arriving, storage).await?;
  let mut staying = vec![(QuotaScope::Org, org_id)];
  if owner == current.owner_id
    && let Some(owner) = owner
  {
    staying.push((QuotaScope::User, owner));
  }
  if group == current.group_id
    && let Some(group) = group
  {
    staying.push((QuotaScope::Group, group));
  }
  ensure_room(
    &mut tx,
    QuotaKind::StorageBytes,
    &staying,
    storage - current.storage_bytes,
  )
  .await?;

  let name = match body.name {
    Some(name) => validate_name("name", &name, 200)?,
    None => current.name.clone(),
  };
  sqlx::query(
    "UPDATE profiles SET name = $2, browser = $3, external_id = $4, group_id = $5, template_id = $6, \
     network_connection_id = $7, notes = $8, storage_bytes = $9, owner_id = $10, updated_at = now() WHERE id = $1",
  )
  .bind(profile_id)
  .bind(name)
  .bind(body.browser.unwrap_or(current.browser))
  .bind(body.external_id.unwrap_or(current.external_id))
  .bind(group)
  .bind(template)
  .bind(network)
  .bind(body.notes.unwrap_or(current.notes))
  .bind(storage)
  .bind(owner)
  .execute(&mut *tx)
  .await?;
  if let Some(tags) = &body.tags {
    set_tags(&mut tx, org_id, profile_id, tags).await?;
  }
  sqlx::query(
    "UPDATE profile_launches SET group_id = $2 WHERE profile_id = $1 AND stopped_at IS NULL",
  )
  .bind(profile_id)
  .bind(group)
  .execute(&mut *tx)
  .await?;
  let profile = fetch_profile(&mut tx, org_id, profile_id).await?;
  tx.commit().await?;
  Ok(Json(profile))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/profiles/{profile_id}", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("profile_id" = Uuid, Path)),
  responses((status = 204, description = "Deleted"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn delete_profile(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, profile_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("profile.delete")
    .org(org_id)
    .target("profile", profile_id);
  principal.require_org_permission(org_id, Permission::ProfilesDelete)?;
  let mut tx = state.db.begin().await?;
  reachable_profile(&mut tx, &principal, org_id, profile_id).await?;
  sqlx::query("DELETE FROM profiles WHERE id = $1")
    .bind(profile_id)
    .execute(&mut *tx)
    .await?;
  tx.commit().await?;
  Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct ProfileExport {
  pub format: &'static str,
  pub exported_at: DateTime<Utc>,
  pub profile: Profile,
  pub group: Option<crate::routes::registry::Group>,
  pub template: Option<crate::routes::registry::Template>,
  pub network_connection: Option<crate::routes::registry::NetworkConnection>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/profiles/{profile_id}/export", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("profile_id" = Uuid, Path)),
  responses((status = 200, description = "The profile's registry record with what it refers to", body = ProfileExport)))]
pub async fn export_profile(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, profile_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<Json<ProfileExport>> {
  audit
    .action("profile.export")
    .org(org_id)
    .target("profile", profile_id);
  principal.require_org_permission(org_id, Permission::ProfilesExport)?;
  let mut conn = state.db.acquire().await?;
  policies::load(&mut *conn, org_id)
    .await?
    .require_profile_export()?;
  let profile = reachable_profile(&mut conn, &principal, org_id, profile_id).await?;
  let group = sqlx::query_as(
    "SELECT id, org_id, name, external_id, description, created_at, updated_at FROM profile_groups WHERE id = $1",
  )
  .bind(profile.group_id)
  .fetch_optional(&mut *conn)
  .await?;
  let template = sqlx::query_as(
    "SELECT id, org_id, name, browser, config, created_by, created_at, updated_at FROM profile_templates WHERE id = $1",
  )
  .bind(profile.template_id)
  .fetch_optional(&mut *conn)
  .await?;
  let network_connection = sqlx::query_as(
    "SELECT id, org_id, name, kind, host, port, username, has_credentials, notes, created_by, created_at, updated_at \
     FROM network_connections WHERE id = $1",
  )
  .bind(profile.network_connection_id)
  .fetch_optional(&mut *conn)
  .await?;
  Ok(Json(ProfileExport {
    format: "jft-profile-export/1",
    exported_at: Utc::now(),
    profile,
    group,
    template,
    network_connection,
  }))
}

// --- launches -----------------------------------------------------------------

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Launch {
  pub id: Uuid,
  pub org_id: Uuid,
  pub profile_id: Uuid,
  pub user_id: Option<Uuid>,
  pub device_id: Option<Uuid>,
  pub group_id: Option<Uuid>,
  pub started_at: DateTime<Utc>,
  pub heartbeat_at: DateTime<Utc>,
  pub expires_at: DateTime<Utc>,
  pub stopped_at: Option<DateTime<Utc>>,
  pub stop_reason: Option<String>,
}

macro_rules! launch_columns {
  () => {
    "id, org_id, profile_id, user_id, device_id, group_id, started_at, heartbeat_at, expires_at, stopped_at, stop_reason"
  };
}

#[derive(Deserialize, ToSchema, Default)]
pub struct LaunchRequest {
  pub device_id: Option<Uuid>,
}

async fn assert_own_device(
  conn: &mut PgConnection,
  principal: &Principal,
  device: Option<Uuid>,
) -> AppResult<()> {
  let Some(device) = device else { return Ok(()) };
  let found: Option<(i32,)> = sqlx::query_as(
    "SELECT 1::int FROM devices WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
  )
  .bind(device)
  .bind(principal.user_id)
  .fetch_optional(&mut *conn)
  .await?;
  found
    .map(|_| ())
    .ok_or_else(|| AppError::forbidden("The device is not yours or was revoked"))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/profiles/{profile_id}/launch", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("profile_id" = Uuid, Path)), request_body = LaunchRequest,
  responses((status = 201, description = "Lease granted; renew it with /heartbeat before expires_at", body = Launch),
            (status = 403, description = "Missing permission or concurrent quota reached", body = crate::error::ErrorBody),
            (status = 409, description = "Already running", body = crate::error::ErrorBody)))]
pub async fn launch_profile(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, profile_id)): ApiPath<(Uuid, Uuid)>,
  body: Option<ApiJson<LaunchRequest>>,
) -> AppResult<(StatusCode, Json<Launch>)> {
  audit
    .action("profile.launch")
    .org(org_id)
    .target("profile", profile_id);
  principal.require_org_permission(org_id, Permission::ProfilesLaunch)?;
  let body = body.map(|ApiJson(b)| b).unwrap_or_default();
  let ttl = state.config.lease_ttl.as_secs() as i32;
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  sqlx::query(
    "UPDATE profile_launches SET stopped_at = now(), stop_reason = 'expired' \
     WHERE org_id = $1 AND stopped_at IS NULL AND expires_at <= now()",
  )
  .bind(org_id)
  .execute(&mut *tx)
  .await?;
  let profile = reachable_profile(&mut tx, &principal, org_id, profile_id).await?;
  assert_own_device(&mut tx, &principal, body.device_id).await?;
  let running: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
    "SELECT id, user_id FROM profile_launches WHERE profile_id = $1 AND stopped_at IS NULL",
  )
  .bind(profile_id)
  .fetch_optional(&mut *tx)
  .await?;
  if let Some((launch, user)) = running {
    return Err(AppError::conflict(format!(
      "The profile is already running (launch {launch}, user {})",
      user.map_or_else(|| "unknown".to_string(), |u| u.to_string())
    )));
  }
  let mut scopes = vec![
    (QuotaScope::Org, org_id),
    (QuotaScope::User, principal.user_id),
  ];
  if let Some(group) = profile.group_id {
    scopes.push((QuotaScope::Group, group));
  }
  if let Some(device) = body.device_id {
    scopes.push((QuotaScope::Device, device));
  }
  ensure_room(&mut tx, QuotaKind::ConcurrentProfiles, &scopes, 1).await?;
  let launch: Launch = sqlx::query_as(concat!(
    "INSERT INTO profile_launches (id, org_id, profile_id, user_id, device_id, group_id, expires_at) \
     VALUES ($1,$2,$3,$4,$5,$6, now() + make_interval(secs => $7)) RETURNING ",
    launch_columns!()
  ))
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(profile_id)
  .bind(principal.user_id)
  .bind(body.device_id)
  .bind(profile.group_id)
  .bind(f64::from(ttl))
  .fetch_one(&mut *tx)
  .await?;
  tx.commit().await?;
  audit.details(serde_json::json!({ "launch_id": launch.id, "device_id": body.device_id }));
  Ok((StatusCode::CREATED, Json(launch)))
}

#[derive(Deserialize, ToSchema)]
pub struct LaunchRef {
  pub launch_id: Uuid,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/profiles/{profile_id}/heartbeat", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("profile_id" = Uuid, Path)), request_body = LaunchRef,
  responses((status = 200, body = Launch), (status = 404, description = "No live lease (stopped or expired)", body = crate::error::ErrorBody)))]
pub async fn heartbeat_profile(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, profile_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<LaunchRef>,
) -> AppResult<Json<Launch>> {
  audit
    .action("profile.heartbeat")
    .org(org_id)
    .target("profile", profile_id);
  audit.skip_on_success();
  principal.require_org_permission(org_id, Permission::ProfilesLaunch)?;
  let ttl = state.config.lease_ttl.as_secs() as f64;
  let launch: Option<Launch> = sqlx::query_as(concat!(
    "UPDATE profile_launches SET heartbeat_at = now(), expires_at = now() + make_interval(secs => $5) \
     WHERE id = $1 AND profile_id = $2 AND org_id = $3 AND user_id = $4 AND stopped_at IS NULL AND expires_at > now() \
     RETURNING ",
    launch_columns!()
  ))
  .bind(body.launch_id)
  .bind(profile_id)
  .bind(org_id)
  .bind(principal.user_id)
  .bind(ttl)
  .fetch_optional(&state.db)
  .await?;
  launch
    .map(Json)
    .ok_or_else(|| AppError::NotFound("no live lease for this launch; launch again".to_string()))
}

#[derive(Deserialize, ToSchema, Default)]
pub struct StopRequest {
  /// Defaults to the profile's running launch.
  pub launch_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/profiles/{profile_id}/stop", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("profile_id" = Uuid, Path)), request_body = StopRequest,
  responses((status = 200, body = Launch), (status = 403, body = crate::error::ErrorBody), (status = 404, body = crate::error::ErrorBody)))]
pub async fn stop_profile(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, profile_id)): ApiPath<(Uuid, Uuid)>,
  body: Option<ApiJson<StopRequest>>,
) -> AppResult<Json<Launch>> {
  audit
    .action("profile.stop")
    .org(org_id)
    .target("profile", profile_id);
  principal.require_org(org_id)?;
  let body = body.map(|ApiJson(b)| b).unwrap_or_default();
  let mut conn = state.db.acquire().await?;
  reachable_profile(&mut conn, &principal, org_id, profile_id).await?;
  let running: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
    "SELECT id, user_id FROM profile_launches WHERE profile_id = $1 AND org_id = $2 AND stopped_at IS NULL \
     AND ($3::uuid IS NULL OR id = $3)",
  )
  .bind(profile_id)
  .bind(org_id)
  .bind(body.launch_id)
  .fetch_optional(&mut *conn)
  .await?;
  let (launch_id, owner) =
    running.ok_or_else(|| AppError::NotFound("the profile is not running".to_string()))?;
  // Stopping your own launch needs profiles.launch; stopping anyone's needs profiles.stop.
  if owner == Some(principal.user_id) {
    if !(principal.has(Permission::ProfilesLaunch) || principal.has(Permission::ProfilesStop)) {
      return Err(AppError::forbidden("Missing permission profiles.stop"));
    }
  } else {
    principal.require(Permission::ProfilesStop)?;
  }
  let launch: Launch = sqlx::query_as(concat!(
    "UPDATE profile_launches SET stopped_at = now(), stop_reason = $2 WHERE id = $1 RETURNING ",
    launch_columns!()
  ))
  .bind(launch_id)
  .bind(if owner == Some(principal.user_id) {
    "stopped"
  } else {
    "stopped_by_other"
  })
  .fetch_one(&mut *conn)
  .await?;
  Ok(Json(launch))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/launches", tag = "profiles", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, description = "Live leases", body = Vec<Launch>)))]
pub async fn list_launches(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<Launch>>> {
  principal.require_org_permission(org_id, Permission::ProfilesView)?;
  let launches: Vec<Launch> = sqlx::query_as(concat!(
    "SELECT ",
    launch_columns!(),
    " FROM profile_launches WHERE org_id = $1 AND stopped_at IS NULL AND expires_at > now() \
     AND ($2::uuid[] IS NULL OR group_id = ANY($2)) ORDER BY started_at"
  ))
  .bind(org_id)
  .bind(&principal.allowed_groups)
  .fetch_all(&state.db)
  .await?;
  Ok(Json(launches))
}

// --- task runs ----------------------------------------------------------------

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct TaskRun {
  pub id: Uuid,
  pub org_id: Uuid,
  pub user_id: Option<Uuid>,
  pub device_id: Option<Uuid>,
  pub name: String,
  pub started_at: DateTime<Utc>,
  pub heartbeat_at: DateTime<Utc>,
  pub expires_at: DateTime<Utc>,
  pub finished_at: Option<DateTime<Utc>>,
  pub status: String,
}

macro_rules! task_columns {
  () => {
    "id, org_id, user_id, device_id, name, started_at, heartbeat_at, expires_at, finished_at, status"
  };
}

#[derive(Deserialize, ToSchema)]
pub struct StartTask {
  pub name: String,
  pub device_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/tasks", tag = "tasks", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = StartTask,
  responses((status = 201, body = TaskRun), (status = 403, description = "Missing permission or parallel task quota reached", body = crate::error::ErrorBody)))]
pub async fn start_task(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<StartTask>,
) -> AppResult<(StatusCode, Json<TaskRun>)> {
  audit.action("task.start").org(org_id);
  principal.require_org_permission(org_id, Permission::TasksManage)?;
  let name = validate_name("name", &body.name, 200)?;
  let ttl = state.config.lease_ttl.as_secs() as f64;
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  sqlx::query(
    "UPDATE task_runs SET finished_at = now(), status = 'expired' WHERE org_id = $1 AND finished_at IS NULL AND expires_at <= now()",
  )
  .bind(org_id)
  .execute(&mut *tx)
  .await?;
  assert_own_device(&mut tx, &principal, body.device_id).await?;
  let mut scopes = vec![
    (QuotaScope::Org, org_id),
    (QuotaScope::User, principal.user_id),
  ];
  if let Some(device) = body.device_id {
    scopes.push((QuotaScope::Device, device));
  }
  ensure_room(&mut tx, QuotaKind::ParallelTasks, &scopes, 1).await?;
  let task: TaskRun = sqlx::query_as(concat!(
    "INSERT INTO task_runs (id, org_id, user_id, device_id, name, expires_at) \
     VALUES ($1,$2,$3,$4,$5, now() + make_interval(secs => $6)) RETURNING ",
    task_columns!()
  ))
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(principal.user_id)
  .bind(body.device_id)
  .bind(name)
  .bind(ttl)
  .fetch_one(&mut *tx)
  .await?;
  tx.commit().await?;
  audit.target("task", task.id);
  Ok((StatusCode::CREATED, Json(task)))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/tasks/{task_id}/heartbeat", tag = "tasks", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("task_id" = Uuid, Path)),
  responses((status = 200, body = TaskRun), (status = 404, body = crate::error::ErrorBody)))]
pub async fn heartbeat_task(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, task_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<Json<TaskRun>> {
  audit
    .action("task.heartbeat")
    .org(org_id)
    .target("task", task_id);
  audit.skip_on_success();
  principal.require_org_permission(org_id, Permission::TasksManage)?;
  let ttl = state.config.lease_ttl.as_secs() as f64;
  let task: Option<TaskRun> = sqlx::query_as(concat!(
    "UPDATE task_runs SET heartbeat_at = now(), expires_at = now() + make_interval(secs => $4) \
     WHERE id = $1 AND org_id = $2 AND user_id = $3 AND finished_at IS NULL AND expires_at > now() RETURNING ",
    task_columns!()
  ))
  .bind(task_id)
  .bind(org_id)
  .bind(principal.user_id)
  .bind(ttl)
  .fetch_optional(&state.db)
  .await?;
  task
    .map(Json)
    .ok_or_else(|| AppError::NotFound("no live task run".to_string()))
}

#[derive(Deserialize, ToSchema)]
pub struct FinishTask {
  /// succeeded, failed or cancelled.
  pub status: String,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/tasks/{task_id}/finish", tag = "tasks", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("task_id" = Uuid, Path)), request_body = FinishTask,
  responses((status = 200, body = TaskRun), (status = 404, body = crate::error::ErrorBody)))]
pub async fn finish_task(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, task_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<FinishTask>,
) -> AppResult<Json<TaskRun>> {
  audit
    .action("task.finish")
    .org(org_id)
    .target("task", task_id);
  principal.require_org_permission(org_id, Permission::TasksManage)?;
  if !matches!(body.status.as_str(), "succeeded" | "failed" | "cancelled") {
    return Err(AppError::validation(
      "status must be succeeded, failed or cancelled",
    ));
  }
  let task: Option<TaskRun> = sqlx::query_as(concat!(
    "UPDATE task_runs SET finished_at = now(), status = $3 WHERE id = $1 AND org_id = $2 AND finished_at IS NULL RETURNING ",
    task_columns!()
  ))
  .bind(task_id)
  .bind(org_id)
  .bind(&body.status)
  .fetch_optional(&state.db)
  .await?;
  task
    .map(Json)
    .ok_or_else(|| AppError::not_found("running task"))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TaskListParams {
  /// Only running tasks (default true).
  pub active: Option<bool>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/tasks", tag = "tasks", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), TaskListParams), responses((status = 200, body = Vec<TaskRun>)))]
pub async fn list_tasks(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiQuery(params): ApiQuery<TaskListParams>,
) -> AppResult<Json<Vec<TaskRun>>> {
  principal.require_org(org_id)?;
  if !(principal.has(Permission::TasksManage) || principal.has(Permission::ProfilesView)) {
    return Err(AppError::forbidden("Missing permission tasks.manage"));
  }
  let tasks: Vec<TaskRun> = sqlx::query_as(concat!(
    "SELECT ",
    task_columns!(),
    " FROM task_runs WHERE org_id = $1 AND (NOT $2 OR (finished_at IS NULL AND expires_at > now())) \
     ORDER BY started_at DESC LIMIT 500"
  ))
  .bind(org_id)
  .bind(params.active.unwrap_or(true))
  .fetch_all(&state.db)
  .await?;
  Ok(Json(tasks))
}
