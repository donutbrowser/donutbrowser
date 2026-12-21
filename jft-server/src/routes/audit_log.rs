//! Reading the audit log. It is append-only: there is no endpoint that
//! changes or deletes entries.

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Postgres, QueryBuilder};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::auth::Principal;
use crate::error::{ApiPath, ApiQuery, AppError, AppResult};
use crate::rbac::Permission;
use crate::util::{Page, PageParams};

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct AuditEntry {
  pub id: i64,
  pub at: DateTime<Utc>,
  pub actor_user_id: Option<Uuid>,
  pub actor_api_key_id: Option<Uuid>,
  pub actor_label: Option<String>,
  pub org_id: Option<Uuid>,
  pub action: String,
  pub target_type: Option<String>,
  pub target_id: Option<String>,
  pub request_id: Option<String>,
  pub ip: Option<String>,
  pub method: Option<String>,
  pub path: Option<String>,
  pub status: Option<i32>,
  /// success, denied or failure.
  pub result: String,
  #[schema(value_type = Option<Object>)]
  pub details: Option<Value>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditParams {
  pub page: Option<u32>,
  pub per_page: Option<u32>,
  /// Exact action, or a prefix ending in `.` such as `profile.`.
  pub action: Option<String>,
  pub actor_user_id: Option<Uuid>,
  pub result: Option<String>,
  pub target_type: Option<String>,
  pub target_id: Option<String>,
  pub request_id: Option<String>,
  pub since: Option<DateTime<Utc>>,
  pub until: Option<DateTime<Utc>>,
  /// Super Administrators only, on /api/v1/audit: one organization.
  pub org_id: Option<Uuid>,
}

fn push_filters(query: &mut QueryBuilder<Postgres>, org: Option<Uuid>, params: &AuditParams) {
  query.push(" WHERE true");
  if let Some(org) = org {
    query.push(" AND org_id = ").push_bind(org);
  }
  if let Some(action) = &params.action {
    if action.ends_with('.') {
      query
        .push(" AND starts_with(action, ")
        .push_bind(action)
        .push(")");
    } else {
      query.push(" AND action = ").push_bind(action);
    }
  }
  if let Some(actor) = params.actor_user_id {
    query.push(" AND actor_user_id = ").push_bind(actor);
  }
  if let Some(result) = &params.result {
    query.push(" AND result = ").push_bind(result);
  }
  if let Some(kind) = &params.target_type {
    query.push(" AND target_type = ").push_bind(kind);
  }
  if let Some(target) = &params.target_id {
    query.push(" AND target_id = ").push_bind(target);
  }
  if let Some(request) = &params.request_id {
    query.push(" AND request_id = ").push_bind(request);
  }
  if let Some(since) = params.since {
    query.push(" AND at >= ").push_bind(since);
  }
  if let Some(until) = params.until {
    query.push(" AND at < ").push_bind(until);
  }
}

async fn query_audit(
  state: &AppState,
  org: Option<Uuid>,
  params: AuditParams,
) -> AppResult<Page<AuditEntry>> {
  let (limit, offset, page, per_page) = PageParams::resolve(params.page, params.per_page);
  let mut query = QueryBuilder::<Postgres>::new(
    "SELECT id, at, actor_user_id, actor_api_key_id, actor_label, org_id, action, target_type, target_id, \
     request_id, ip, method, path, status, result, details FROM audit_log",
  );
  push_filters(&mut query, org, &params);
  query
    .push(" ORDER BY at DESC, id DESC LIMIT ")
    .push_bind(limit)
    .push(" OFFSET ")
    .push_bind(offset);
  let items: Vec<AuditEntry> = query.build_query_as().fetch_all(&state.db).await?;
  let mut count = QueryBuilder::<Postgres>::new("SELECT count(*) FROM audit_log");
  push_filters(&mut count, org, &params);
  let (total,): (i64,) = count.build_query_as().fetch_one(&state.db).await?;
  Ok(Page {
    items,
    page,
    per_page,
    total,
  })
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/audit", tag = "audit", security(("bearer" = []), ("api_key" = [])),
  params(("org_id" = Uuid, Path), AuditParams),
  responses((status = 200, body = Page<AuditEntry>), (status = 403, body = crate::error::ErrorBody)))]
pub async fn org_audit(
  State(state): State<AppState>,
  principal: Principal,
  ApiPath(org_id): ApiPath<Uuid>,
  ApiQuery(params): ApiQuery<AuditParams>,
) -> AppResult<Json<Page<AuditEntry>>> {
  principal.require_org_permission(org_id, Permission::AuditView)?;
  Ok(Json(query_audit(&state, Some(org_id), params).await?))
}

#[utoipa::path(get, path = "/api/v1/audit", tag = "audit", security(("bearer" = []), ("api_key" = [])),
  params(AuditParams),
  responses((status = 200, description = "Every organization and server-level events", body = Page<AuditEntry>),
            (status = 403, body = crate::error::ErrorBody)))]
pub async fn server_audit(
  State(state): State<AppState>,
  principal: Principal,
  ApiQuery(params): ApiQuery<AuditParams>,
) -> AppResult<Json<Page<AuditEntry>>> {
  if !principal.is_super_admin() {
    return Err(AppError::forbidden(
      "Only a Super Administrator reads the server-wide log",
    ));
  }
  let org = params.org_id;
  Ok(Json(query_audit(&state, org, params).await?))
}
