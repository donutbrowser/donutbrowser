//! Liveness, readiness, version (with the source link AGPL §13 asks for) and
//! Prometheus metrics.

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;

use crate::AppState;
use crate::error::{AppError, AppResult, error_response};
use crate::util::constant_time_eq;

#[derive(Serialize, ToSchema)]
pub struct Health {
  pub status: &'static str,
}

#[utoipa::path(get, path = "/api/v1/health", tag = "ops",
  responses((status = 200, description = "The process is up", body = Health)))]
pub async fn health() -> Json<Health> {
  Json(Health { status: "ok" })
}

#[derive(Serialize, ToSchema)]
pub struct Ready {
  pub status: &'static str,
  pub database: &'static str,
  pub migrations: i64,
}

#[utoipa::path(get, path = "/api/v1/ready", tag = "ops",
  responses((status = 200, description = "Database reachable and migrated", body = Ready),
            (status = 503, description = "Database unreachable", body = crate::error::ErrorBody)))]
pub async fn ready(State(state): State<AppState>) -> AppResult<Json<Ready>> {
  let migrations: Result<(i64,), _> =
    sqlx::query_as("SELECT count(*) FROM _sqlx_migrations WHERE success")
      .fetch_one(&state.db)
      .await;
  match migrations {
    Ok((count,)) if count >= crate::db::MIGRATOR.iter().count() as i64 => Ok(Json(Ready {
      status: "ready",
      database: "ok",
      migrations: count,
    })),
    Ok(_) => Err(AppError::Unavailable(
      "database migrations are not applied".to_string(),
    )),
    Err(error) => {
      tracing::warn!(error = %error, "Readiness check failed");
      Err(AppError::Unavailable("database unreachable".to_string()))
    }
  }
}

#[derive(Serialize, ToSchema)]
pub struct Version {
  pub name: &'static str,
  pub version: &'static str,
  pub commit: Option<&'static str>,
  pub license: &'static str,
  /// Where to get the source code of this server (AGPL-3.0 §13).
  pub source_url: String,
}

#[utoipa::path(get, path = "/api/v1/version", tag = "ops",
  responses((status = 200, body = Version)))]
pub async fn version(State(state): State<AppState>) -> Json<Version> {
  Json(Version {
    name: "jft-server",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("JFT_GIT_COMMIT"),
    license: "AGPL-3.0",
    source_url: state.config.source_url.clone(),
  })
}

/// Prometheus text format. With `JFT_METRICS_TOKEN` set it needs that bearer token.
pub async fn metrics(State(state): State<AppState>, headers: HeaderMap) -> Response {
  if let Some(expected) = &state.config.metrics_token {
    let given = headers
      .get(header::AUTHORIZATION)
      .and_then(|v| v.to_str().ok())
      .and_then(|v| v.strip_prefix("Bearer "))
      .unwrap_or("");
    if !constant_time_eq(given, expected) {
      return AppError::unauthorized("metrics token required").into_response();
    }
  }
  match state.metrics.render(&state.db).await {
    Ok(body) => (
      [(
        header::CONTENT_TYPE,
        "text/plain; version=0.0.4; charset=utf-8",
      )],
      body,
    )
      .into_response(),
    Err(error) => AppError::Internal(error).into_response(),
  }
}

pub async fn not_found() -> Response {
  error_response(
    StatusCode::NOT_FOUND,
    "not_found",
    "No such endpoint".to_string(),
    None,
  )
}

pub async fn method_not_allowed() -> Response {
  error_response(
    StatusCode::METHOD_NOT_ALLOWED,
    "method_not_allowed",
    "Method not allowed on this endpoint".to_string(),
    None,
  )
}
