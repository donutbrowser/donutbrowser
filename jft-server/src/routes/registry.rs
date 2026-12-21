//! The registry around profiles: groups, tags, templates and network
//! connection records (never their secrets).

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::Principal;
use crate::error::{ApiJson, ApiPath, AppError, AppResult};
use crate::quota::{QuotaKind, QuotaScope, ensure_room, lock_org};
use crate::rbac::Permission;
use crate::util::validate_name;

fn validate_external_id(id: &Option<String>) -> AppResult<()> {
  if let Some(id) = id
    && !((1..=128).contains(&id.len())
      && id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
  {
    return Err(AppError::validation(
      "external_id must be 1-128 letters, digits, '_' or '-'",
    ));
  }
  Ok(())
}

// --- groups -------------------------------------------------------------------

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Group {
  pub id: Uuid,
  pub org_id: Uuid,
  pub name: String,
  /// The desktop app's group id (what donut-sync sees as `group-id`).
  pub external_id: Option<String>,
  pub description: String,
  pub created_at: DateTime<Utc>,
  pub updated_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct GroupInput {
  pub name: String,
  pub external_id: Option<String>,
  pub description: Option<String>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/groups", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<Group>)))]
pub async fn list_groups(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<Group>>> {
  principal.require_org_permission(org_id, Permission::ProfilesView)?;
  let groups: Vec<Group> = sqlx::query_as(
    "SELECT id, org_id, name, external_id, description, created_at, updated_at FROM profile_groups \
     WHERE org_id = $1 AND ($2::uuid[] IS NULL OR id = ANY($2)) ORDER BY name",
  )
  .bind(org_id)
  .bind(&principal.allowed_groups)
  .fetch_all(&state.db)
  .await?;
  Ok(Json(groups))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/groups", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = GroupInput,
  responses((status = 201, body = Group), (status = 403, body = crate::error::ErrorBody), (status = 409, body = crate::error::ErrorBody)))]
pub async fn create_group(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<GroupInput>,
) -> AppResult<(StatusCode, Json<Group>)> {
  audit.action("group.create").org(org_id);
  principal.require_org_permission(org_id, Permission::GroupsManage)?;
  if principal.allowed_groups.is_some() {
    return Err(AppError::forbidden(
      "A member limited to some groups cannot create groups",
    ));
  }
  let name = validate_name("name", &body.name, 200)?;
  validate_external_id(&body.external_id)?;
  let group: Group = sqlx::query_as(
    "INSERT INTO profile_groups (id, org_id, name, external_id, description) VALUES ($1,$2,$3,$4,$5) \
     RETURNING id, org_id, name, external_id, description, created_at, updated_at",
  )
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(name)
  .bind(body.external_id)
  .bind(body.description.unwrap_or_default())
  .fetch_one(&state.db)
  .await?;
  audit.target("group", group.id);
  Ok((StatusCode::CREATED, Json(group)))
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/groups/{group_id}", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("group_id" = Uuid, Path)), request_body = GroupInput,
  responses((status = 200, body = Group), (status = 404, body = crate::error::ErrorBody)))]
pub async fn update_group(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, group_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<GroupInput>,
) -> AppResult<Json<Group>> {
  audit
    .action("group.update")
    .org(org_id)
    .target("group", group_id);
  principal.require_org_permission(org_id, Permission::GroupsManage)?;
  if !principal.can_reach_group(Some(group_id)) {
    return Err(AppError::not_found("group"));
  }
  let name = validate_name("name", &body.name, 200)?;
  validate_external_id(&body.external_id)?;
  let group: Option<Group> = sqlx::query_as(
    "UPDATE profile_groups SET name = $3, external_id = $4, description = $5, updated_at = now() \
     WHERE id = $1 AND org_id = $2 RETURNING id, org_id, name, external_id, description, created_at, updated_at",
  )
  .bind(group_id)
  .bind(org_id)
  .bind(name)
  .bind(body.external_id)
  .bind(body.description.unwrap_or_default())
  .fetch_optional(&state.db)
  .await?;
  group.map(Json).ok_or_else(|| AppError::not_found("group"))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/groups/{group_id}", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("group_id" = Uuid, Path)),
  responses((status = 204, description = "Deleted; its profiles become ungrouped"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn delete_group(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, group_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("group.delete")
    .org(org_id)
    .target("group", group_id);
  principal.require_org_permission(org_id, Permission::GroupsManage)?;
  if principal.allowed_groups.is_some() {
    return Err(AppError::forbidden(
      "A member limited to some groups cannot delete groups",
    ));
  }
  let done = sqlx::query("DELETE FROM profile_groups WHERE id = $1 AND org_id = $2")
    .bind(group_id)
    .bind(org_id)
    .execute(&state.db)
    .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("group"));
  }
  Ok(StatusCode::NO_CONTENT)
}

// --- tags ---------------------------------------------------------------------

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Tag {
  pub id: Uuid,
  pub org_id: Uuid,
  pub name: String,
  pub color: String,
  pub created_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct TagInput {
  pub name: String,
  pub color: Option<String>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/tags", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<Tag>)))]
pub async fn list_tags(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<Tag>>> {
  principal.require_org_permission(org_id, Permission::ProfilesView)?;
  Ok(Json(
    sqlx::query_as(
      "SELECT id, org_id, name, color, created_at FROM tags WHERE org_id = $1 ORDER BY name",
    )
    .bind(org_id)
    .fetch_all(&state.db)
    .await?,
  ))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/tags", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = TagInput,
  responses((status = 201, body = Tag), (status = 409, body = crate::error::ErrorBody)))]
pub async fn create_tag(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<TagInput>,
) -> AppResult<(StatusCode, Json<Tag>)> {
  audit.action("tag.create").org(org_id);
  principal.require_org_permission(org_id, Permission::ProfilesEdit)?;
  let name = validate_name("name", &body.name, 100)?;
  let tag: Tag = sqlx::query_as(
    "INSERT INTO tags (id, org_id, name, color) VALUES ($1,$2,$3,$4) RETURNING id, org_id, name, color, created_at",
  )
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(name)
  .bind(body.color.unwrap_or_default())
  .fetch_one(&state.db)
  .await?;
  audit.target("tag", tag.id);
  Ok((StatusCode::CREATED, Json(tag)))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/tags/{tag_id}", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("tag_id" = Uuid, Path)),
  responses((status = 204, description = "Deleted"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn delete_tag(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, tag_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit.action("tag.delete").org(org_id).target("tag", tag_id);
  principal.require_org_permission(org_id, Permission::ProfilesEdit)?;
  let done = sqlx::query("DELETE FROM tags WHERE id = $1 AND org_id = $2")
    .bind(tag_id)
    .bind(org_id)
    .execute(&state.db)
    .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("tag"));
  }
  Ok(StatusCode::NO_CONTENT)
}

// --- templates ----------------------------------------------------------------

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Template {
  pub id: Uuid,
  pub org_id: Uuid,
  pub name: String,
  pub browser: String,
  #[schema(value_type = Object)]
  pub config: Value,
  pub created_by: Option<Uuid>,
  pub created_at: DateTime<Utc>,
  pub updated_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct TemplateInput {
  pub name: String,
  pub browser: Option<String>,
  /// Profile settings to start from. Must not contain secrets.
  #[schema(value_type = Option<Object>)]
  pub config: Option<Value>,
}

fn check_template_config(config: &Value) -> AppResult<()> {
  if !config.is_object() {
    return Err(AppError::validation("config must be a JSON object"));
  }
  if config.to_string().len() > 64 * 1024 {
    return Err(AppError::validation("config must be at most 64 KiB"));
  }
  Ok(())
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/templates", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<Template>)))]
pub async fn list_templates(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<Template>>> {
  principal.require_org_permission(org_id, Permission::ProfilesView)?;
  Ok(Json(
    sqlx::query_as(
      "SELECT id, org_id, name, browser, config, created_by, created_at, updated_at FROM profile_templates \
       WHERE org_id = $1 ORDER BY name",
    )
    .bind(org_id)
    .fetch_all(&state.db)
    .await?,
  ))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/templates", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = TemplateInput,
  responses((status = 201, body = Template)))]
pub async fn create_template(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<TemplateInput>,
) -> AppResult<(StatusCode, Json<Template>)> {
  audit.action("template.create").org(org_id);
  principal.require_org_permission(org_id, Permission::ProfilesCreate)?;
  let name = validate_name("name", &body.name, 200)?;
  let config = body.config.unwrap_or_else(|| serde_json::json!({}));
  check_template_config(&config)?;
  let template: Template = sqlx::query_as(
    "INSERT INTO profile_templates (id, org_id, name, browser, config, created_by) VALUES ($1,$2,$3,$4,$5,$6) \
     RETURNING id, org_id, name, browser, config, created_by, created_at, updated_at",
  )
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(name)
  .bind(body.browser.unwrap_or_default())
  .bind(config)
  .bind(principal.user_id)
  .fetch_one(&state.db)
  .await?;
  audit.target("template", template.id);
  Ok((StatusCode::CREATED, Json(template)))
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/templates/{template_id}", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("template_id" = Uuid, Path)), request_body = TemplateInput,
  responses((status = 200, body = Template), (status = 404, body = crate::error::ErrorBody)))]
pub async fn update_template(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, template_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<TemplateInput>,
) -> AppResult<Json<Template>> {
  audit
    .action("template.update")
    .org(org_id)
    .target("template", template_id);
  principal.require_org_permission(org_id, Permission::ProfilesEdit)?;
  let name = validate_name("name", &body.name, 200)?;
  if let Some(config) = &body.config {
    check_template_config(config)?;
  }
  let template: Option<Template> = sqlx::query_as(
    "UPDATE profile_templates SET name = $3, browser = COALESCE($4, browser), config = COALESCE($5, config), \
     updated_at = now() WHERE id = $1 AND org_id = $2 \
     RETURNING id, org_id, name, browser, config, created_by, created_at, updated_at",
  )
  .bind(template_id)
  .bind(org_id)
  .bind(name)
  .bind(body.browser)
  .bind(body.config)
  .fetch_optional(&state.db)
  .await?;
  template
    .map(Json)
    .ok_or_else(|| AppError::not_found("template"))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/templates/{template_id}", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("template_id" = Uuid, Path)),
  responses((status = 204, description = "Deleted"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn delete_template(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, template_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("template.delete")
    .org(org_id)
    .target("template", template_id);
  principal.require_org_permission(org_id, Permission::ProfilesDelete)?;
  let done = sqlx::query("DELETE FROM profile_templates WHERE id = $1 AND org_id = $2")
    .bind(template_id)
    .bind(org_id)
    .execute(&state.db)
    .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("template"));
  }
  Ok(StatusCode::NO_CONTENT)
}

// --- network connections ------------------------------------------------------

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct NetworkConnection {
  pub id: Uuid,
  pub org_id: Uuid,
  pub name: String,
  /// http, https, socks4, socks5, wireguard or openvpn.
  pub kind: String,
  pub host: String,
  pub port: Option<i32>,
  pub username: Option<String>,
  /// Credentials exist on the devices; the server never stores them.
  pub has_credentials: bool,
  pub notes: String,
  pub created_by: Option<Uuid>,
  pub created_at: DateTime<Utc>,
  pub updated_at: DateTime<Utc>,
}

/// Unknown fields are refused, so a `password` or `private_key` sent by
/// mistake is rejected instead of silently dropped.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NetworkConnectionInput {
  pub name: String,
  pub kind: String,
  pub host: Option<String>,
  pub port: Option<i32>,
  pub username: Option<String>,
  pub has_credentials: Option<bool>,
  pub notes: Option<String>,
}

const NETWORK_KINDS: [&str; 6] = ["http", "https", "socks4", "socks5", "wireguard", "openvpn"];

fn check_network(body: &NetworkConnectionInput) -> AppResult<String> {
  let name = validate_name("name", &body.name, 200)?;
  if !NETWORK_KINDS.contains(&body.kind.as_str()) {
    return Err(AppError::validation(format!(
      "kind must be one of {}",
      NETWORK_KINDS.join(", ")
    )));
  }
  if let Some(port) = body.port
    && !(1..=65535).contains(&port)
  {
    return Err(AppError::validation("port must be 1-65535"));
  }
  if body
    .host
    .as_deref()
    .is_some_and(|h| h.len() > 255 || h.contains(char::is_whitespace))
  {
    return Err(AppError::validation("host is not valid"));
  }
  Ok(name)
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/network-connections", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<NetworkConnection>)))]
pub async fn list_network(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
) -> AppResult<Json<Vec<NetworkConnection>>> {
  principal.require_org_permission(org_id, Permission::ProfilesView)?;
  Ok(Json(
    sqlx::query_as(
      "SELECT id, org_id, name, kind, host, port, username, has_credentials, notes, created_by, created_at, updated_at \
       FROM network_connections WHERE org_id = $1 ORDER BY name",
    )
    .bind(org_id)
    .fetch_all(&state.db)
    .await?,
  ))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/network-connections", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path)), request_body = NetworkConnectionInput,
  responses((status = 201, body = NetworkConnection), (status = 403, description = "Missing permission or quota reached", body = crate::error::ErrorBody),
            (status = 422, description = "Invalid, or carries a secret field", body = crate::error::ErrorBody)))]
pub async fn create_network(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiJson(body): ApiJson<NetworkConnectionInput>,
) -> AppResult<(StatusCode, Json<NetworkConnection>)> {
  audit.action("network.create").org(org_id);
  principal.require_org_permission(org_id, Permission::NetworkManage)?;
  let name = check_network(&body)?;
  let mut tx = state.db.begin().await?;
  lock_org(&mut tx, org_id).await?;
  ensure_room(
    &mut tx,
    QuotaKind::NetworkConnections,
    &[
      (QuotaScope::Org, org_id),
      (QuotaScope::User, principal.user_id),
    ],
    1,
  )
  .await?;
  let connection: NetworkConnection = sqlx::query_as(
    "INSERT INTO network_connections (id, org_id, name, kind, host, port, username, has_credentials, notes, created_by) \
     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) \
     RETURNING id, org_id, name, kind, host, port, username, has_credentials, notes, created_by, created_at, updated_at",
  )
  .bind(Uuid::new_v4())
  .bind(org_id)
  .bind(name)
  .bind(&body.kind)
  .bind(body.host.unwrap_or_default())
  .bind(body.port)
  .bind(body.username)
  .bind(body.has_credentials.unwrap_or(false))
  .bind(body.notes.unwrap_or_default())
  .bind(principal.user_id)
  .fetch_one(&mut *tx)
  .await?;
  tx.commit().await?;
  audit.target("network_connection", connection.id);
  Ok((StatusCode::CREATED, Json(connection)))
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/network-connections/{connection_id}", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("connection_id" = Uuid, Path)), request_body = NetworkConnectionInput,
  responses((status = 200, body = NetworkConnection), (status = 404, body = crate::error::ErrorBody)))]
pub async fn update_network(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, connection_id)): ApiPath<(Uuid, Uuid)>,
  ApiJson(body): ApiJson<NetworkConnectionInput>,
) -> AppResult<Json<NetworkConnection>> {
  audit
    .action("network.update")
    .org(org_id)
    .target("network_connection", connection_id);
  principal.require_org_permission(org_id, Permission::NetworkManage)?;
  let name = check_network(&body)?;
  let connection: Option<NetworkConnection> = sqlx::query_as(
    "UPDATE network_connections SET name = $3, kind = $4, host = $5, port = $6, username = $7, \
     has_credentials = $8, notes = $9, updated_at = now() WHERE id = $1 AND org_id = $2 \
     RETURNING id, org_id, name, kind, host, port, username, has_credentials, notes, created_by, created_at, updated_at",
  )
  .bind(connection_id)
  .bind(org_id)
  .bind(name)
  .bind(&body.kind)
  .bind(body.host.unwrap_or_default())
  .bind(body.port)
  .bind(body.username)
  .bind(body.has_credentials.unwrap_or(false))
  .bind(body.notes.unwrap_or_default())
  .fetch_optional(&state.db)
  .await?;
  connection
    .map(Json)
    .ok_or_else(|| AppError::not_found("network connection"))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/network-connections/{connection_id}", tag = "registry", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), ("connection_id" = Uuid, Path)),
  responses((status = 204, description = "Deleted"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn delete_network(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath((org_id, connection_id)): ApiPath<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
  audit
    .action("network.delete")
    .org(org_id)
    .target("network_connection", connection_id);
  principal.require_org_permission(org_id, Permission::NetworkManage)?;
  let done = sqlx::query("DELETE FROM network_connections WHERE id = $1 AND org_id = $2")
    .bind(connection_id)
    .bind(org_id)
    .execute(&state.db)
    .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("network connection"));
  }
  Ok(StatusCode::NO_CONTENT)
}
