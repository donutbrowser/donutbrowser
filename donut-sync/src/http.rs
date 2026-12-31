//! Requests in, answers out, in the order the original server handled them:
//! body parsing first (for every request), then CORS, then the route.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::http::request::Parts;
use hyper::{Method, Request, Response, StatusCode, header};
use serde_json::{Map, Value, json};

use crate::auth::{AuthError, Guard, UserContext, safe_equal};
use crate::error::{ApiError, message_body};
use crate::jsval::Body;
use crate::log;
use crate::subscribe::Subscriber;
use crate::sync::SyncService;
use crate::team_rights::Right;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub type ResBody = UnsyncBoxBody<Bytes, BoxError>;

/// The JSON body limit (`50mb` in body-parser terms).
pub const BODY_LIMIT: usize = 50 * 1024 * 1024;

pub struct AppState {
  pub guard: Guard,
  pub sync: Arc<SyncService>,
  pub internal_key: Option<String>,
  /// The normalized `SYNC_PUBLIC_URL`, for `/readyz`.
  pub account_url: Option<String>,
}

pub fn full(bytes: impl Into<Bytes>) -> ResBody {
  Full::new(bytes.into())
    .map_err(|never| match never {})
    .boxed_unsync()
}

pub(crate) fn json_response(status: u16, body: &Value) -> Response<ResBody> {
  let text = body.to_string();
  Response::builder()
    .status(status)
    .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
    .header(header::CONTENT_LENGTH, text.len())
    .body(full(text))
    .expect("static response parts are valid")
}

pub(crate) fn error_response(error: ApiError) -> Response<ResBody> {
  if let ApiError::Internal(message) = &error {
    log::error("ExceptionsHandler", message);
  }
  json_response(error.status(), &error.body())
}

/// body-parser's own refusals: `{"statusCode", "message"}`.
fn parser_error(status: u16, message: &str) -> Response<ResBody> {
  json_response(status, &json!({ "statusCode": status, "message": message }))
}

fn latin1(bytes: &[u8]) -> String {
  bytes.iter().map(|&b| b as char).collect()
}

fn header_value(parts: &Parts, name: impl header::AsHeaderName) -> Option<String> {
  parts.headers.get(name).map(|v| latin1(v.as_bytes()))
}

/// Reads and discards what is left of a refused body, as Node did, so the
/// client finishes sending and reads the answer instead of a reset
/// connection. Bounded, so a client cannot keep the server reading.
pub async fn drain(mut body: Incoming) {
  const MAX: usize = 128 * 1024 * 1024;
  let mut read = 0usize;
  let _ = tokio::time::timeout(Duration::from_secs(30), async {
    while let Some(Ok(frame)) = body.frame().await {
      read += frame.data_ref().map_or(0, |data| data.len());
      if read > MAX {
        break;
      }
    }
  })
  .await;
}

/// The JSON body, read the way Express's JSON parser read it: only for
/// `application/json`, at most 50 MiB, an object or an array at the top.
/// `Err` is the parser's own answer (sent without CORS headers, as before).
async fn read_json_body(parts: &Parts, body: Incoming) -> Result<Body, Box<Response<ResBody>>> {
  let has_body = parts.headers.contains_key(header::TRANSFER_ENCODING)
    || header_value(parts, header::CONTENT_LENGTH).is_some_and(|v| v.trim().parse::<u64>().is_ok());
  let content_type = header_value(parts, header::CONTENT_TYPE).unwrap_or_default();
  let mut params = content_type.split(';');
  let media_type = params.next().unwrap_or("").trim().to_ascii_lowercase();
  if media_type != "application/json" || !has_body {
    // Not JSON: the routes see no body, as before.
    drain(body).await;
    return Ok(Body(None));
  }
  let charset = params.find_map(|param| {
    let (name, value) = param.split_once('=')?;
    (name.trim().eq_ignore_ascii_case("charset"))
      .then(|| value.trim().trim_matches('"').to_ascii_lowercase())
  });
  if let Some(charset) = charset.filter(|c| !c.starts_with("utf-")) {
    return Err(Box::new(parser_error(
      415,
      &format!("unsupported charset \"{}\"", charset.to_ascii_uppercase()),
    )));
  }
  if let Some(encoding) = header_value(parts, header::CONTENT_ENCODING)
    .map(|e| e.trim().to_ascii_lowercase())
    .filter(|e| e != "identity")
  {
    return Err(Box::new(parser_error(
      415,
      &format!("unsupported content encoding \"{encoding}\""),
    )));
  }
  let declared =
    header_value(parts, header::CONTENT_LENGTH).and_then(|v| v.trim().parse::<u64>().ok());
  if declared.is_some_and(|length| length > BODY_LIMIT as u64) {
    drain(body).await;
    return Err(Box::new(parser_error(413, "request entity too large")));
  }
  let mut body = body;
  let mut bytes = Vec::new();
  while let Some(frame) = body.frame().await {
    let Ok(frame) = frame else {
      return Err(Box::new(parser_error(400, "request aborted")));
    };
    if let Ok(data) = frame.into_data() {
      bytes.extend_from_slice(&data);
      if bytes.len() > BODY_LIMIT {
        drain(body).await;
        return Err(Box::new(parser_error(413, "request entity too large")));
      }
    }
  }
  if bytes.is_empty() {
    return Ok(Body(Some(Value::Object(Map::new()))));
  }
  let text = String::from_utf8_lossy(&bytes);
  let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
  let first = text
    .trim_start_matches([' ', '\t', '\n', '\r'])
    .chars()
    .next();
  if !matches!(first, Some('{' | '[')) {
    let token = first.map(String::from).unwrap_or_default();
    let snippet: String = text.chars().take(32).collect();
    let snippet = if text.chars().nth(32).is_some() {
      format!("{snippet}...")
    } else {
      snippet
    };
    return Err(Box::new(json_response(
      400,
      &message_body(
        400,
        &format!("Unexpected token '{token}', \"{snippet}\" is not valid JSON"),
      ),
    )));
  }
  serde_json::from_str::<Value>(text)
    .map(|value| Body(Some(value)))
    .map_err(|e| Box::new(json_response(400, &message_body(400, &e.to_string()))))
}

fn with_cors(mut response: Response<ResBody>) -> Response<ResBody> {
  response.headers_mut().insert(
    header::ACCESS_CONTROL_ALLOW_ORIGIN,
    header::HeaderValue::from_static("*"),
  );
  response
}

fn preflight() -> Response<ResBody> {
  Response::builder()
    .status(StatusCode::NO_CONTENT)
    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
    .header(
      header::ACCESS_CONTROL_ALLOW_METHODS,
      "GET,POST,PUT,DELETE,OPTIONS",
    )
    .header(
      header::ACCESS_CONTROL_ALLOW_HEADERS,
      "Content-Type,Authorization",
    )
    .header(header::CONTENT_LENGTH, "0")
    .body(full(Bytes::new()))
    .expect("static response parts are valid")
}

pub async fn handle(
  state: Arc<AppState>,
  request: Request<Incoming>,
) -> Result<Response<ResBody>, Infallible> {
  let (parts, body) = request.into_parts();
  // A transfer's body is the object, streamed: it must not be read as JSON.
  if let Some(signer) = state.sync.transfer()
    && route_path(parts.uri.path()) == crate::transfer::PATH
  {
    let response = crate::transfer::serve(&state.sync, signer, &parts, body).await;
    return Ok(with_cors(response));
  }
  // So is a batch of files.
  if parts.method == Method::POST && route_path(parts.uri.path()) == UPLOAD_BATCH {
    let response = match authenticate(&state, &parts).await {
      Ok(ctx) => crate::sync::batches::serve_upload(&state.sync, ctx, &parts, body).await,
      Err(response) => {
        drain(body).await;
        *response
      }
    };
    return Ok(with_cors(response));
  }
  let body = match read_json_body(&parts, body).await {
    Ok(body) => body,
    Err(response) => return Ok(*response),
  };
  if parts.method == Method::OPTIONS {
    return Ok(preflight());
  }
  Ok(with_cors(route(&state, &parts, body).await))
}

const UPLOAD_BATCH: &str = "/v1/objects/upload-batch";

/// Routes match without regard to case and with an optional trailing slash.
fn route_path(path: &str) -> String {
  let trimmed = if path.len() > 1 {
    path.strip_suffix('/').unwrap_or(path)
  } else {
    path
  };
  trimmed.to_ascii_lowercase()
}

async fn route(state: &Arc<AppState>, parts: &Parts, body: Body) -> Response<ResBody> {
  let method = if parts.method == Method::HEAD {
    Method::GET
  } else {
    parts.method.clone()
  };
  let path = route_path(parts.uri.path());
  match (&method, path.as_str()) {
    (&Method::GET, "/") => Response::builder()
      .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
      .header(header::CONTENT_LENGTH, "18")
      .body(full("Donut Sync Service"))
      .expect("static response parts are valid"),
    (&Method::GET, "/health") => json_response(200, &json!({ "status": "ok" })),
    (&Method::GET, "/readyz") => readiness(state).await,
    (&Method::GET, "/v1/objects/subscribe") => match authenticate(state, parts).await {
      Ok(ctx) => subscribe(state, ctx, parts),
      Err(response) => *response,
    },
    (&Method::POST, "/v1/objects/download-batch") => match authenticate(state, parts).await {
      Ok(ctx) => crate::sync::batches::serve_download(&state.sync, &ctx, &body).await,
      Err(response) => *response,
    },
    (&Method::POST, "/v1/internal/cleanup-excess-profiles") => {
      match cleanup_excess_profiles(state, parts, &body).await {
        Ok(value) => json_response(200, &value),
        Err(error) => error_response(error),
      }
    }
    (&Method::POST, "/v1/internal/delete-account") => {
      match delete_account(state, parts, &body).await {
        Ok(value) => json_response(200, &value),
        Err(error) => error_response(error),
      }
    }
    (&Method::POST, "/v1/internal/stored-profiles") => {
      match stored_profiles(state, parts, &body).await {
        Ok(value) => json_response(200, &value),
        Err(error) => error_response(error),
      }
    }
    (&Method::POST, "/v1/internal/team-right") => match team_right(state, parts, &body).await {
      Ok(value) => json_response(200, &value),
      Err(error) => error_response(error),
    },
    (&Method::POST, lease_route) if lease_route.starts_with("/v1/locks/") => {
      let name = &lease_route["/v1/locks/".len()..];
      if !LEASE_ROUTES.contains(&name) {
        return not_found(parts);
      }
      let ctx = match authenticate(state, parts).await {
        Ok(ctx) => ctx,
        Err(response) => return *response,
      };
      let sync = &state.sync;
      let result = match name {
        "acquire" => sync.acquire_lease(&body, &ctx).await,
        "renew" => sync.renew_lease(&body, &ctx).await,
        "release" => sync.release_lease(&body, &ctx).await,
        _ => sync.lease_status(&body, &ctx).await,
      };
      match result {
        Ok(value) => json_response(200, &value),
        Err(error) => error_response(error),
      }
    }
    (&Method::POST, object_route) if object_route.starts_with("/v1/objects/") => {
      let name = &object_route["/v1/objects/".len()..];
      if !OBJECT_ROUTES.contains(&name) {
        return not_found(parts);
      }
      let ctx = match authenticate(state, parts).await {
        Ok(ctx) => ctx,
        Err(response) => return *response,
      };
      match object_route_call(&state.sync, name, &body, &ctx, &origin(state, parts)).await {
        Ok(value) => json_response(200, &value),
        Err(error) => error_response(error),
      }
    }
    _ => not_found(parts),
  }
}

const OBJECT_ROUTES: [&str; 14] = [
  "stat",
  "state",
  "presign-upload",
  "presign-download",
  "delete",
  "list",
  "presign-upload-batch",
  "presign-download-batch",
  "delete-prefix",
  "publish-profile",
  "snapshots/list",
  "snapshots/create",
  "snapshots/delete",
  "snapshots/restore-files",
];

/// Profile leases (`crate::sync::locks`).
const LEASE_ROUTES: [&str; 4] = ["acquire", "renew", "release", "status"];

/// Headers a proxy in front of this server adds.
const PROXY_HEADERS: [&str; 7] = [
  "x-forwarded-proto",
  "x-forwarded-for",
  "x-forwarded-host",
  "forwarded",
  "x-real-ip",
  "cf-connecting-ip",
  "cf-visitor",
];

/// A host only a private network reaches: loopback, a private or link-local
/// address, `localhost`, `.local`, or a single label such as a container name.
fn private_host(host: &str) -> bool {
  let name = match host.strip_prefix('[') {
    Some(rest) => rest.split(']').next().unwrap_or(rest),
    None if host.matches(':').count() == 1 => host.split(':').next().unwrap_or(host),
    None => host,
  };
  match name.parse::<std::net::IpAddr>() {
    Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
    Ok(std::net::IpAddr::V6(ip)) => {
      ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
    }
    Err(_) => {
      let name = name.to_ascii_lowercase();
      name == "localhost"
        || name.ends_with(".localhost")
        || name.ends_with(".local")
        || !name.contains('.')
    }
  }
}

/// The scheme devices use for `host`. This server speaks plain http, so a
/// request with no proxy headers came straight to it. Behind a proxy it is
/// https: the proxy's own `X-Forwarded-Proto` says http when the proxy
/// reaches this server over plain http, while devices use https. Plain http
/// stays for private hosts.
fn scheme_for(host: &str, proxied: bool, forwarded_proto: Option<&str>) -> &'static str {
  if forwarded_proto == Some("https") {
    return "https";
  }
  if !proxied || private_host(host) {
    "http"
  } else {
    "https"
  }
}

/// How devices reach this server, for the transfer URLs of a sealed store:
/// `SYNC_PUBLIC_URL`, or the address this request came to.
fn origin(state: &AppState, parts: &Parts) -> String {
  if let Some(url) = &state.account_url {
    return url.clone();
  }
  let first = |name: &str| {
    header_value(parts, name)
      .and_then(|v| v.split(',').next().map(|s| s.trim().to_string()))
      .filter(|v| !v.is_empty())
  };
  let host = first("x-forwarded-host")
    .or_else(|| first("host"))
    .unwrap_or_else(|| "localhost".to_string());
  let proxied = PROXY_HEADERS
    .iter()
    .any(|name| parts.headers.contains_key(*name));
  let forwarded_proto = first("x-forwarded-proto").map(|p| p.to_ascii_lowercase());
  format!(
    "{}://{host}",
    scheme_for(&host, proxied, forwarded_proto.as_deref())
  )
}

async fn object_route_call(
  sync: &Arc<SyncService>,
  name: &str,
  body: &Body,
  ctx: &UserContext,
  origin: &str,
) -> Result<Value, ApiError> {
  match name {
    "stat" => sync.stat(body, ctx).await,
    "state" => sync.state(body, ctx).await,
    "presign-upload" => sync.presign_upload(body, ctx, origin).await,
    "presign-download" => sync.presign_download(body, ctx, origin).await,
    "delete" => sync.delete(body, ctx).await,
    "list" => sync.list(body, ctx).await,
    "presign-upload-batch" => sync.presign_upload_batch(body, ctx, origin).await,
    "presign-download-batch" => sync.presign_download_batch(body, ctx, origin).await,
    "delete-prefix" => sync.delete_prefix(body, ctx).await,
    "publish-profile" => sync.publish_profile(body, ctx).await,
    "snapshots/list" => sync.list_snapshots(body, ctx).await,
    "snapshots/create" => sync.create_snapshot(body, ctx).await,
    "snapshots/delete" => sync.delete_snapshot(body, ctx).await,
    "snapshots/restore-files" => sync.restore_snapshot_files(body, ctx).await,
    _ => unreachable!("routes are checked against OBJECT_ROUTES"),
  }
}

fn not_found(parts: &Parts) -> Response<ResBody> {
  let url = parts.uri.path_and_query().map_or_else(
    || parts.uri.path().to_string(),
    |pq| pq.as_str().to_string(),
  );
  json_response(
    404,
    &message_body(404, &format!("Cannot {} {url}", parts.method)),
  )
}

async fn authenticate(
  state: &AppState,
  parts: &Parts,
) -> Result<UserContext, Box<Response<ResBody>>> {
  let authorization = header_value(parts, header::AUTHORIZATION);
  state
    .guard
    .authenticate(authorization.as_deref())
    .await
    .map_err(|error| {
      Box::new(match error {
        AuthError::Unauthorized(message) => error_response(ApiError::unauthorized(message)),
        AuthError::Unavailable(message) => error_response(ApiError::with_message(503, message)),
      })
    })
}

async fn readiness(state: &AppState) -> Response<ResBody> {
  let ready = state.sync.check_s3_connectivity().await;
  let mut body = Map::new();
  body.insert(
    "status".to_string(),
    Value::String(if ready { "ready" } else { "not ready" }.to_string()),
  );
  body.insert("s3".to_string(), Value::Bool(ready));
  // The host clients are handed in presigned URLs, to compare against a
  // failing client's network (self-hosted only), and the address Donut
  // accounts sign in with.
  if let Some(endpoint) = state.sync.diagnostic_storage_endpoint() {
    body.insert(
      "storageEndpoint".to_string(),
      Value::String(endpoint.to_string()),
    );
  }
  if let Some(url) = &state.account_url {
    body.insert("accountUrl".to_string(), Value::String(url.clone()));
  }
  json_response(if ready { 200 } else { 503 }, &Value::Object(body))
}

fn subscribe(state: &Arc<AppState>, ctx: UserContext, parts: &Parts) -> Response<ResBody> {
  let query = parts.uri.query().unwrap_or("").as_bytes();
  let since = url::form_urlencoded::parse(query)
    .find(|(name, _)| name == "since")
    .map(|(_, value)| value.into_owned());
  let subscriber = Subscriber {
    ctx,
    authorization: header_value(parts, header::AUTHORIZATION),
    since,
  };
  let rx = crate::subscribe::spawn(state.clone(), subscriber);
  let stream = futures_util::stream::unfold(rx, |mut rx| async move {
    rx.recv()
      .await
      .map(|bytes| (Ok::<_, BoxError>(Frame::data(bytes)), rx))
  });
  Response::builder()
    .header(header::CONTENT_TYPE, "text/event-stream")
    .header(header::CONNECTION, "keep-alive")
    .header(
      header::CACHE_CONTROL,
      "private, no-cache, no-store, must-revalidate, max-age=0, no-transform",
    )
    .header(header::PRAGMA, "no-cache")
    .header(header::EXPIRES, "0")
    .header("x-accel-buffering", "no")
    .body(StreamBody::new(stream).boxed_unsync())
    .expect("static response parts are valid")
}

/// The routes of the backend are guarded by `INTERNAL_KEY`.
fn assert_internal(state: &AppState, parts: &Parts) -> Result<(), ApiError> {
  let key = header_value(parts, "x-internal-key").unwrap_or_default();
  let authorized = state
    .internal_key
    .as_deref()
    .is_some_and(|expected| !key.is_empty() && safe_equal(&key, expected));
  if authorized {
    Ok(())
  } else {
    Err(ApiError::unauthorized("Invalid internal key"))
  }
}

/// A plain id of the backend's: no empty value, no slashes or dots.
fn plain_id<'a>(body: &'a Body, name: &str) -> Result<&'a str, ApiError> {
  body
    .optional_field(name)
    .as_str()
    .filter(|id| crate::auth::group_id_valid(id))
    .ok_or_else(|| ApiError::bad_request(&format!("Invalid {name}")))
}

/// Whether a member may use a right on a profile. The backend has the
/// member's rules, and only this server knows which group a profile is in.
async fn team_right(state: &AppState, parts: &Parts, body: &Body) -> Result<Value, ApiError> {
  assert_internal(state, parts)?;
  let right = body
    .optional_field("right")
    .as_str()
    .and_then(Right::named)
    .ok_or_else(|| ApiError::bad_request("Invalid right"))?;
  let (user_id, profile_id) = (plain_id(body, "userId")?, plain_id(body, "profileId")?);
  let member = state.guard.member(user_id).await.map_err(|e| {
    log::warn("AuthGuard", &format!("Team scope unknown: {e}"));
    ApiError::with_message(503, "The Donut account service could not be reached")
  })?;
  let allowed = state
    .sync
    .may(
      &member.context,
      member.team_id.as_deref(),
      profile_id,
      right,
    )
    .await?;
  Ok(json!({ "allowed": allowed }))
}

/// What the profiles of an account store.
async fn stored_profiles(state: &AppState, parts: &Parts, body: &Body) -> Result<Value, ApiError> {
  assert_internal(state, parts)?;
  let known = crate::sync::stored::known_manifests(body)?;
  let known = crate::sync::stored::wants_sizes(body).then_some(&known);
  state
    .sync
    .stored_profiles(plain_id(body, "userId")?, known)
    .await
}

/// The backend's trim of an account's profiles to its plan, after a
/// downgrade.
async fn cleanup_excess_profiles(
  state: &AppState,
  parts: &Parts,
  body: &Body,
) -> Result<Value, ApiError> {
  assert_internal(state, parts)?;
  // The id becomes part of a destructive delete prefix.
  let user_id = plain_id(body, "userId")?.to_string();
  let max_profiles = body
    .optional_field("maxProfiles")
    .as_number()
    .filter(|n| n.is_finite() && n.fract() == 0.0 && *n >= 0.0)
    .ok_or_else(|| ApiError::bad_request("Invalid maxProfiles"))?;
  let sync = state.sync.clone();
  to_the_end(async move {
    sync
      .cleanup_excess_profiles(&user_id, max_profiles as usize)
      .await
  })
  .await
}

/// Everything an account stored, once the backend deletes the account.
async fn delete_account(state: &AppState, parts: &Parts, body: &Body) -> Result<Value, ApiError> {
  assert_internal(state, parts)?;
  let user_id = plain_id(body, "userId")?.to_string();
  let sync = state.sync.clone();
  to_the_end(async move { sync.delete_account(&user_id).await }).await
}

/// Runs a deletion that goes on when its caller stops waiting for it.
async fn to_the_end(
  work: impl Future<Output = Result<Value, ApiError>> + Send + 'static,
) -> Result<Value, ApiError> {
  tokio::spawn(work)
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))?
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn transfer_urls_use_https_behind_a_proxy_and_http_on_private_hosts() {
    // Cloudflare in flexible mode, or Traefik reached over http: https.
    assert_eq!(
      scheme_for("sync.donutbrowser.com", true, Some("http")),
      "https"
    );
    assert_eq!(scheme_for("sync.donutbrowser.com", true, None), "https");
    assert_eq!(
      scheme_for("sync.donutbrowser.com", true, Some("https")),
      "https"
    );
    // Straight to this server: plain http.
    assert_eq!(scheme_for("203.0.113.5:3929", false, None), "http");
    assert_eq!(scheme_for("sync.example.com:3929", false, None), "http");
    // Private hosts keep http, unless the proxy says https.
    for host in [
      "localhost:3929",
      "127.0.0.1:3929",
      "192.168.1.20",
      "10.0.0.4:3929",
      "[::1]:3929",
      "[fd00::1]:3929",
      "nas.local",
      "donut-sync:3929",
    ] {
      assert_eq!(scheme_for(host, true, Some("http")), "http", "{host}");
      assert_eq!(scheme_for(host, true, Some("https")), "https", "{host}");
    }
    assert_eq!(scheme_for("8.8.8.8", true, None), "https");
  }

  #[test]
  fn route_paths_ignore_case_and_one_trailing_slash() {
    assert_eq!(route_path("/HEALTH/"), "/health");
    assert_eq!(route_path("/"), "/");
    assert_eq!(route_path("/v1/Objects/Stat"), "/v1/objects/stat");
    assert_eq!(route_path("/health//"), "/health/");
  }
}
