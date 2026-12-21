//! One error shape for every response: `{ "error": { "code", "message", "request_id" } }`.

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::middleware::current_request_id;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
  #[error("{0}")]
  BadRequest(String),
  #[error("{0}")]
  Validation(String),
  #[error("{message}")]
  Unauthorized { code: &'static str, message: String },
  #[error("{0}")]
  Forbidden(String),
  #[error("{0}")]
  NotFound(String),
  #[error("{0}")]
  Conflict(String),
  #[error("quota exceeded")]
  QuotaExceeded {
    kind: &'static str,
    scope: &'static str,
    limit: i64,
    usage: i64,
  },
  #[error("rate limit exceeded")]
  RateLimited { retry_after_secs: u64 },
  #[error("{0}")]
  Unavailable(String),
  #[error(transparent)]
  Internal(#[from] anyhow::Error),
}

#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
  pub error: ErrorDetail,
}

#[derive(Serialize, ToSchema)]
pub struct ErrorDetail {
  /// Stable machine-readable code, e.g. `forbidden`, `quota_exceeded`.
  pub code: String,
  pub message: String,
  pub request_id: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  #[schema(value_type = Option<Object>)]
  pub details: Option<Value>,
}

impl AppError {
  pub fn unauthorized(message: impl Into<String>) -> Self {
    Self::Unauthorized {
      code: "unauthorized",
      message: message.into(),
    }
  }

  pub fn forbidden(message: impl Into<String>) -> Self {
    Self::Forbidden(message.into())
  }

  pub fn not_found(what: &str) -> Self {
    Self::NotFound(format!("{what} not found"))
  }

  pub fn validation(message: impl Into<String>) -> Self {
    Self::Validation(message.into())
  }

  pub fn conflict(message: impl Into<String>) -> Self {
    Self::Conflict(message.into())
  }

  pub fn status(&self) -> StatusCode {
    match self {
      Self::BadRequest(_) => StatusCode::BAD_REQUEST,
      Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
      Self::Unauthorized { .. } => StatusCode::UNAUTHORIZED,
      Self::Forbidden(_) | Self::QuotaExceeded { .. } => StatusCode::FORBIDDEN,
      Self::NotFound(_) => StatusCode::NOT_FOUND,
      Self::Conflict(_) => StatusCode::CONFLICT,
      Self::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
      Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
      Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
  }

  pub fn code(&self) -> &'static str {
    match self {
      Self::BadRequest(_) => "bad_request",
      Self::Validation(_) => "validation_failed",
      Self::Unauthorized { code, .. } => code,
      Self::Forbidden(_) => "forbidden",
      Self::NotFound(_) => "not_found",
      Self::Conflict(_) => "conflict",
      Self::QuotaExceeded { .. } => "quota_exceeded",
      Self::RateLimited { .. } => "rate_limited",
      Self::Unavailable(_) => "unavailable",
      Self::Internal(_) => "internal_error",
    }
  }
}

pub fn error_response(
  status: StatusCode,
  code: &str,
  message: String,
  details: Option<Value>,
) -> Response {
  let body = ErrorBody {
    error: ErrorDetail {
      code: code.to_string(),
      message,
      request_id: current_request_id(),
      details,
    },
  };
  (status, Json(body)).into_response()
}

impl IntoResponse for AppError {
  fn into_response(self) -> Response {
    let status = self.status();
    let code = self.code();
    let (message, details) = match &self {
      Self::Internal(error) => {
        tracing::error!(error = %format!("{error:#}"), "Request failed");
        ("Internal server error".to_string(), None)
      }
      Self::QuotaExceeded {
        kind,
        scope,
        limit,
        usage,
      } => (
        format!("Quota exceeded: {kind} at {scope} level (limit {limit}, in use {usage})"),
        Some(serde_json::json!({ "kind": kind, "scope": scope, "limit": limit, "usage": usage })),
      ),
      Self::RateLimited { retry_after_secs } => (
        format!("Too many requests; retry in {retry_after_secs} s"),
        Some(serde_json::json!({ "retry_after": retry_after_secs })),
      ),
      other => (other.to_string(), None),
    };
    let mut response = error_response(status, code, message, details);
    if let Self::RateLimited { retry_after_secs } = self
      && let Ok(value) = HeaderValue::from_str(&retry_after_secs.max(1).to_string())
    {
      response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    if status == StatusCode::UNAUTHORIZED {
      response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Bearer realm=\"jft-server\""),
      );
    }
    response
  }
}

impl From<sqlx::Error> for AppError {
  fn from(error: sqlx::Error) -> Self {
    if let sqlx::Error::Database(db) = &error {
      match db.code().as_deref() {
        Some("23505") => {
          return Self::Conflict(format!(
            "Already exists ({})",
            db.constraint().unwrap_or("unique constraint")
          ));
        }
        Some("23503") => {
          return Self::Conflict(format!(
            "Referenced by or refers to another record ({})",
            db.constraint().unwrap_or("foreign key")
          ));
        }
        Some("23514") => {
          return Self::Validation(format!(
            "Value rejected by check {}",
            db.constraint().unwrap_or("constraint")
          ));
        }
        _ => {}
      }
    }
    if matches!(error, sqlx::Error::PoolTimedOut) {
      return Self::Unavailable("Database is busy, try again".to_string());
    }
    Self::Internal(anyhow::Error::new(error))
  }
}

impl From<JsonRejection> for AppError {
  fn from(rejection: JsonRejection) -> Self {
    match rejection {
      JsonRejection::JsonDataError(e) => Self::Validation(e.body_text()),
      other => Self::BadRequest(other.body_text()),
    }
  }
}

impl From<PathRejection> for AppError {
  fn from(rejection: PathRejection) -> Self {
    Self::BadRequest(rejection.body_text())
  }
}

impl From<QueryRejection> for AppError {
  fn from(rejection: QueryRejection) -> Self {
    Self::BadRequest(rejection.body_text())
  }
}

pub type AppResult<T> = Result<T, AppError>;

/// `Json` whose rejections use the unified error shape.
#[derive(axum::extract::FromRequest)]
#[from_request(via(axum::Json), rejection(AppError))]
pub struct ApiJson<T>(pub T);

/// An optional body: absent when the request has no JSON content type.
impl<T, S> axum::extract::OptionalFromRequest<S> for ApiJson<T>
where
  T: serde::de::DeserializeOwned,
  S: Send + Sync,
{
  type Rejection = AppError;

  async fn from_request(
    request: axum::extract::Request,
    state: &S,
  ) -> Result<Option<Self>, AppError> {
    let has_body = request
      .headers()
      .get(axum::http::header::CONTENT_LENGTH)
      .and_then(|v| v.to_str().ok())
      .is_none_or(|v| v != "0");
    if !has_body {
      return Ok(None);
    }
    <axum::Json<T> as axum::extract::OptionalFromRequest<S>>::from_request(request, state)
      .await
      .map(|value| value.map(|axum::Json(inner)| ApiJson(inner)))
      .map_err(AppError::from)
  }
}

/// `Path` whose rejections use the unified error shape.
#[derive(axum::extract::FromRequestParts)]
#[from_request(via(axum::extract::Path), rejection(AppError))]
pub struct ApiPath<T>(pub T);

/// `Query` whose rejections use the unified error shape.
#[derive(axum::extract::FromRequestParts)]
#[from_request(via(axum::extract::Query), rejection(AppError))]
pub struct ApiQuery<T>(pub T);
