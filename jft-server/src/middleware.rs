//! Per-request plumbing: request id, client address, metrics and the audit
//! entry every mutating request leaves.

use std::net::{IpAddr, SocketAddr};
use std::time::Instant;

use axum::extract::{ConnectInfo, MatchedPath, Request, State};
use axum::http::{HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;
use tracing::Instrument;

use crate::AppState;
use crate::audit::{Audit, AuditResult};

tokio::task_local! {
  static REQUEST_ID: String;
}

pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// The id of the request this task is serving.
pub fn current_request_id() -> Option<String> {
  REQUEST_ID.try_with(Clone::clone).ok()
}

#[derive(Clone, Debug)]
pub struct ClientIp(pub Option<IpAddr>);

impl ClientIp {
  pub fn label(&self) -> String {
    self
      .0
      .map_or_else(|| "unknown".to_string(), |ip| ip.to_string())
  }
}

fn incoming_request_id(request: &Request) -> Option<String> {
  let value = request.headers().get(REQUEST_ID_HEADER)?.to_str().ok()?;
  (!value.is_empty()
    && value.len() <= 128
    && value
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':')))
  .then(|| value.to_string())
}

fn client_ip(state: &AppState, request: &Request) -> Option<IpAddr> {
  if state.config.trust_proxy_headers {
    // The reverse proxy appends the address it saw; the last entry is the one
    // it vouches for.
    if let Some(ip) = request
      .headers()
      .get("x-forwarded-for")
      .and_then(|v| v.to_str().ok())
      .and_then(|v| v.rsplit(',').next())
      .and_then(|v| v.trim().parse::<IpAddr>().ok())
    {
      return Some(ip);
    }
  }
  request
    .extensions()
    .get::<ConnectInfo<SocketAddr>>()
    .map(|ConnectInfo(addr)| addr.ip())
}

fn audited_path(path: &str) -> bool {
  !path.starts_with("/api/auth/internal/") && path != "/metrics"
}

pub async fn observe(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
  let started = Instant::now();
  let request_id =
    incoming_request_id(&request).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
  let ip = ClientIp(client_ip(&state, &request));
  let method = request.method().clone();
  let path = request.uri().path().to_string();
  let route = request
    .extensions()
    .get::<MatchedPath>()
    .map_or_else(|| "unmatched".to_string(), |p| p.as_str().to_string());
  let audit = Audit::default();
  request.extensions_mut().insert(ip.clone());
  request.extensions_mut().insert(audit.clone());

  let span =
    tracing::info_span!("request", request_id = %request_id, method = %method, route = %route);
  let mut response = REQUEST_ID
    .scope(
      request_id.clone(),
      next.run(request).instrument(span.clone()),
    )
    .await;

  let status = response.status();
  let elapsed = started.elapsed();
  state
    .metrics
    .observe_request(method.as_str(), &route, status.as_u16(), elapsed);
  if let Ok(value) = HeaderValue::from_str(&request_id) {
    response.headers_mut().insert(REQUEST_ID_HEADER, value);
  }

  let mutating = matches!(
    method,
    Method::POST | Method::PUT | Method::PATCH | Method::DELETE
  );
  let result = AuditResult::from_status(status.as_u16());
  if audited_path(&path) && (mutating || audit.has_action()) && !audit.skips(result) {
    let default_action = format!("{} {}", method, route);
    if let Err(error) = audit
      .write(
        &state.db,
        &default_action,
        result,
        &request_id,
        &ip,
        method.as_str(),
        &path,
        status.as_u16(),
      )
      .await
    {
      state.metrics.audit_write_failures.inc();
      tracing::error!(error = %error, request_id = %request_id, "Audit entry not written");
    }
  }

  if status.is_server_error() {
    tracing::warn!(parent: &span, status = status.as_u16(), elapsed_ms = elapsed.as_millis() as u64, "Request failed");
  } else {
    tracing::debug!(parent: &span, status = status.as_u16(), elapsed_ms = elapsed.as_millis() as u64, "Request served");
  }
  response
}
