//! The local test web server built-in scenarios run against.
//!
//! It listens on 127.0.0.1 at a random port and answers only to
//! `127.0.0.1:<port>` and `localhost:<port>` (two hosts, two sites, which
//! is what the SameSite and Domain checks need). Its pages set cookies with
//! every attribute combination, show a consent banner, sign a test user in
//! and out, and echo the NAMES of the cookies a request carried, never their
//! values. Every cookie it sets is named `jft_ct_*` and holds a random value.

use super::allowlist::Entry;
use super::scenario::{Placeholders, TEST_COOKIE_PREFIX};
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Form, Router};
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

pub const TEST_USER_NAME: &str = "jft-tester";
pub const AUTH_COOKIE: &str = "jft_ct_auth";
pub const BLOCKED_REDIRECT_TARGET: &str = "http://cookie-bot-blocked.invalid/landing";

struct ServerState {
  port: u16,
  password: String,
  sessions: Mutex<HashSet<String>>,
}

pub struct TestServer {
  port: u16,
  password: String,
  shutdown: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

fn random_token() -> String {
  let token = uuid::Uuid::new_v4().simple().to_string();
  #[cfg(test)]
  ISSUED
    .lock()
    .unwrap_or_else(|p| p.into_inner())
    .push(token.clone());
  token
}

/// Every random value the test servers of this test process issued (cookie
/// values, the password), so tests can check none of them leaks.
#[cfg(test)]
static ISSUED: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[cfg(test)]
pub fn issued_values() -> Vec<String> {
  ISSUED.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

impl TestServer {
  /// Start a server on the current runtime.
  pub async fn start() -> Result<TestServer, String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
      .await
      .map_err(|e| crate::backend_error_with_detail("SESSION_TEST_SERVER_FAILED", e))?;
    let port = listener
      .local_addr()
      .map_err(|e| crate::backend_error_with_detail("SESSION_TEST_SERVER_FAILED", e))?
      .port();
    let state = Arc::new(ServerState {
      port,
      password: random_token(),
      sessions: Mutex::new(HashSet::new()),
    });
    let password = state.password.clone();
    let app = router(state);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
      let served = axum::serve(listener, app)
        .with_graceful_shutdown(async {
          let _ = stopped.await;
        })
        .await;
      if let Err(e) = served {
        log::warn!("Session test server stopped port={port} err=\"{e}\"");
      }
    });
    Ok(TestServer {
      port,
      password,
      shutdown: Mutex::new(Some(stop)),
    })
  }

  pub fn port(&self) -> u16 {
    self.port
  }

  pub fn base_url(&self) -> String {
    format!("http://127.0.0.1:{}", self.port)
  }

  pub fn alt_url(&self) -> String {
    format!("http://localhost:{}", self.port)
  }

  pub fn placeholders(&self) -> Placeholders {
    Placeholders {
      server: self.base_url(),
      server_alt: self.alt_url(),
      test_user: TEST_USER_NAME.to_string(),
      test_password: self.password.clone(),
    }
  }

  /// The server's two hosts, on its port only.
  pub fn implicit_entries(&self) -> Vec<Entry> {
    ["127.0.0.1", "localhost"]
      .into_iter()
      .filter_map(|host| Entry::implicit(host, self.port))
      .collect()
  }

  pub fn stop(&self) {
    if let Some(stop) = self
      .shutdown
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .take()
    {
      let _ = stop.send(());
    }
  }
}

impl Drop for TestServer {
  fn drop(&mut self) {
    self.stop();
  }
}

static SHARED: tokio::sync::OnceCell<TestServer> = tokio::sync::OnceCell::const_new();

/// The app's one test server, started on first use and kept for the app's
/// lifetime.
pub async fn shared() -> Result<&'static TestServer, String> {
  SHARED
    .get_or_try_init(|| async {
      let started = std::time::Instant::now();
      // Spawned on the app's runtime so it outlives the command that asked.
      let server = tauri::async_runtime::spawn(TestServer::start())
        .await
        .map_err(|e| crate::backend_error_with_detail("SESSION_TEST_SERVER_FAILED", e))??;
      log::info!(
        "Session test server started port={} elapsed_ms={}",
        server.port(),
        started.elapsed().as_millis()
      );
      Ok(server)
    })
    .await
}

fn router(state: Arc<ServerState>) -> Router {
  Router::new()
    .route("/", get(index))
    .route("/cookies/set", get(set_cookie))
    .route("/cookies/matrix", get(matrix))
    .route("/cookies/samesite", get(same_site))
    .route("/echo", get(echo))
    .route("/scoped/echo", get(echo))
    .route("/echo.json", get(echo_json))
    .route("/cross/fetch", get(cross_fetch))
    .route("/cross/link", get(cross_link))
    .route("/consent", get(consent))
    .route("/consent/accept", get(consent_accept))
    .route("/consent/reject", get(consent_reject))
    .route("/login", get(login_page).post(login))
    .route("/account", get(account))
    .route("/logout", get(logout))
    .route("/redirect/in", get(redirect_in))
    .route("/redirect/out", get(redirect_out))
    .layer(axum::middleware::from_fn_with_state(
      state.clone(),
      only_own_hosts,
    ))
    .with_state(state)
}

/// Requests for any other Host (a page that rebinds a name to 127.0.0.1)
/// get nothing.
async fn only_own_hosts(
  State(state): State<Arc<ServerState>>,
  request: Request,
  next: Next,
) -> Response {
  let host = request
    .headers()
    .get(header::HOST)
    .and_then(|v| v.to_str().ok())
    .unwrap_or_default();
  let ours = [
    format!("127.0.0.1:{}", state.port),
    format!("localhost:{}", state.port),
  ];
  if ours.iter().any(|own| own == host) {
    next.run(request).await
  } else {
    StatusCode::MISDIRECTED_REQUEST.into_response()
  }
}

fn escape(text: &str) -> String {
  text
    .replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;")
    .replace('"', "&quot;")
    .replace('\'', "&#39;")
}

fn page(title: &str, body: &str, cookies: &[String]) -> Response {
  let html = format!(
    "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title></head><body>{body}</body></html>",
    escape(title)
  );
  let mut response = (StatusCode::OK, html).into_response();
  let headers = response.headers_mut();
  headers.insert(
    header::CONTENT_TYPE,
    HeaderValue::from_static("text/html; charset=utf-8"),
  );
  headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
  for cookie in cookies {
    if let Ok(value) = HeaderValue::from_str(cookie) {
      headers.append(header::SET_COOKIE, value);
    }
  }
  response
}

fn redirect(to: &str, cookies: &[String]) -> Response {
  let mut response = StatusCode::SEE_OTHER.into_response();
  let headers = response.headers_mut();
  if let Ok(location) = HeaderValue::from_str(to) {
    headers.insert(header::LOCATION, location);
  }
  headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
  for cookie in cookies {
    if let Ok(value) = HeaderValue::from_str(cookie) {
      headers.append(header::SET_COOKIE, value);
    }
  }
  response
}

fn bad_request() -> Response {
  (StatusCode::BAD_REQUEST, "bad request").into_response()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lifetime {
  Session,
  MaxAge(i64),
  ExpiresIn(i64),
}

#[derive(Debug, Clone)]
struct CookieSpec {
  name: String,
  lifetime: Lifetime,
  secure: bool,
  http_only: bool,
  same_site: Option<&'static str>,
  domain: Option<String>,
  path: Option<String>,
}

impl CookieSpec {
  fn named(name: &str) -> Self {
    Self {
      name: name.to_string(),
      lifetime: Lifetime::Session,
      secure: false,
      http_only: false,
      same_site: None,
      domain: None,
      path: Some("/".into()),
    }
  }

  fn header(&self) -> String {
    let mut parts = vec![format!("{}={}", self.name, random_token())];
    match self.lifetime {
      Lifetime::Session => {}
      Lifetime::MaxAge(secs) => parts.push(format!("Max-Age={secs}")),
      Lifetime::ExpiresIn(secs) => {
        let at = chrono::Utc::now() + chrono::Duration::seconds(secs);
        parts.push(format!(
          "Expires={}",
          at.format("%a, %d %b %Y %H:%M:%S GMT")
        ));
      }
    }
    if let Some(path) = &self.path {
      parts.push(format!("Path={path}"));
    }
    if let Some(domain) = &self.domain {
      parts.push(format!("Domain={domain}"));
    }
    if self.secure {
      parts.push("Secure".into());
    }
    if self.http_only {
      parts.push("HttpOnly".into());
    }
    if let Some(same_site) = self.same_site {
      parts.push(format!("SameSite={same_site}"));
    }
    parts.join("; ")
  }
}

/// A removal of `name` at `/`.
fn expired(name: &str) -> String {
  CookieSpec {
    lifetime: Lifetime::MaxAge(0),
    ..CookieSpec::named(name)
  }
  .header()
}

/// The names of the cookies a request carried.
fn cookie_names(headers: &HeaderMap) -> Vec<String> {
  let mut names: Vec<String> = headers
    .get_all(header::COOKIE)
    .iter()
    .filter_map(|v| v.to_str().ok())
    .flat_map(|v| v.split(';'))
    .filter_map(|pair| {
      let name = pair.split('=').next()?.trim();
      (!name.is_empty()).then(|| name.to_string())
    })
    .collect();
  names.sort();
  names.dedup();
  names
}

fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
  headers
    .get_all(header::COOKIE)
    .iter()
    .filter_map(|v| v.to_str().ok())
    .flat_map(|v| v.split(';'))
    .find_map(|pair| {
      let (key, value) = pair.trim().split_once('=')?;
      (key == name).then_some(value)
    })
}

async fn index() -> Response {
  page(
    "Cookie Bot test server",
    "<h1>Cookie Bot test server</h1><ul>\
     <li><a href=\"/cookies/matrix\">/cookies/matrix</a></li>\
     <li><a href=\"/cookies/samesite\">/cookies/samesite</a></li>\
     <li><a href=\"/echo\">/echo</a></li>\
     <li><a href=\"/consent\">/consent</a></li>\
     <li><a href=\"/login\">/login</a></li>\
     <li><a href=\"/account\">/account</a></li></ul>",
    &[],
  )
}

#[derive(Debug, Deserialize)]
struct SetParams {
  name: String,
  max_age: Option<i64>,
  /// `past` or `future` (an hour from now).
  expires: Option<String>,
  secure: Option<u8>,
  httponly: Option<u8>,
  samesite: Option<String>,
  domain: Option<String>,
  path: Option<String>,
}

fn safe_attribute(value: &str) -> bool {
  !value.is_empty()
    && value.len() <= 200
    && value
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/'))
}

fn spec_from(params: &SetParams) -> Option<CookieSpec> {
  if !params.name.starts_with(TEST_COOKIE_PREFIX)
    || !super::scenario::valid_cookie_name(&params.name)
  {
    return None;
  }
  let lifetime = match (params.max_age, params.expires.as_deref()) {
    (Some(secs), _) => Lifetime::MaxAge(secs.clamp(-1, 400 * 24 * 3600)),
    (None, Some("past")) => Lifetime::ExpiresIn(-3600),
    (None, Some("future")) => Lifetime::ExpiresIn(3600),
    (None, Some(_)) => return None,
    (None, None) => Lifetime::Session,
  };
  let same_site = match params.samesite.as_deref() {
    None => None,
    Some("strict") => Some("Strict"),
    Some("lax") => Some("Lax"),
    Some("none") => Some("None"),
    Some(_) => return None,
  };
  for value in [&params.domain, &params.path].into_iter().flatten() {
    if !safe_attribute(value) {
      return None;
    }
  }
  if params.path.as_deref().is_some_and(|p| !p.starts_with('/')) {
    return None;
  }
  Some(CookieSpec {
    name: params.name.clone(),
    lifetime,
    secure: params.secure == Some(1),
    http_only: params.httponly == Some(1),
    same_site,
    domain: params.domain.clone(),
    path: Some(params.path.clone().unwrap_or_else(|| "/".into())),
  })
}

async fn set_cookie(Query(params): Query<SetParams>) -> Response {
  let Some(spec) = spec_from(&params) else {
    return bad_request();
  };
  page(
    "cookie set",
    &format!(
      "<p id=\"set\" data-cookie-name=\"{0}\">{0}</p>",
      escape(&spec.name)
    ),
    &[spec.header()],
  )
}

/// Every combination of lifetime (session, Max-Age, Expires), Secure,
/// HttpOnly and SameSite (unset, Strict, Lax, None). SameSite=None without
/// Secure is in the set on purpose: browsers refuse it.
fn matrix_specs() -> Vec<CookieSpec> {
  let mut specs = Vec::new();
  for (life_name, lifetime) in [
    ("sess", Lifetime::Session),
    ("ma", Lifetime::MaxAge(3600)),
    ("exp", Lifetime::ExpiresIn(3600)),
  ] {
    for secure in [true, false] {
      for http_only in [true, false] {
        for (ss_name, same_site) in [
          ("unset", None),
          ("strict", Some("Strict")),
          ("lax", Some("Lax")),
          ("none", Some("None")),
        ] {
          let name = format!(
            "{TEST_COOKIE_PREFIX}m_{life_name}_{}_{}_{ss_name}",
            if secure { "s" } else { "n" },
            if http_only { "h" } else { "n" },
          );
          specs.push(CookieSpec {
            lifetime,
            secure,
            http_only,
            same_site,
            ..CookieSpec::named(&name)
          });
        }
      }
    }
  }
  specs
}

async fn matrix() -> Response {
  let specs = matrix_specs();
  let list: String = specs
    .iter()
    .map(|spec| format!("<li data-cookie-name=\"{0}\">{0}</li>", escape(&spec.name)))
    .collect();
  let headers: Vec<String> = specs.iter().map(CookieSpec::header).collect();
  page(
    "cookie matrix",
    &format!("<ul id=\"matrix\">{list}</ul>"),
    &headers,
  )
}

async fn same_site() -> Response {
  let specs = [
    ("jft_ct_ss_strict", Some("Strict"), false),
    ("jft_ct_ss_lax", Some("Lax"), false),
    ("jft_ct_ss_none", Some("None"), true),
    ("jft_ct_ss_default", None, false),
  ]
  .map(|(name, same_site, secure)| CookieSpec {
    lifetime: Lifetime::MaxAge(600),
    same_site,
    secure,
    ..CookieSpec::named(name)
  });
  let headers: Vec<String> = specs.iter().map(CookieSpec::header).collect();
  page("samesite", "<p id=\"samesite\">set</p>", &headers)
}

fn names_list(names: &[String]) -> String {
  names
    .iter()
    .map(|name| format!("<li data-cookie-name=\"{0}\">{0}</li>", escape(name)))
    .collect()
}

async fn echo(headers: HeaderMap) -> Response {
  page(
    "echo",
    &format!(
      "<ul id=\"echo\">{}</ul>",
      names_list(&cookie_names(&headers))
    ),
    &[],
  )
}

async fn echo_json(State(state): State<Arc<ServerState>>, headers: HeaderMap) -> Response {
  let body = serde_json::json!({ "names": cookie_names(&headers) }).to_string();
  let mut response = (StatusCode::OK, body).into_response();
  let out = response.headers_mut();
  out.insert(
    header::CONTENT_TYPE,
    HeaderValue::from_static("application/json"),
  );
  out.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
  // Only the server's other host may read it, with credentials.
  if let Ok(origin) = HeaderValue::from_str(&format!("http://localhost:{}", state.port)) {
    out.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    out.insert(
      header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
      HeaderValue::from_static("true"),
    );
  }
  response
}

/// A page (meant to be opened on `localhost`) that asks the `127.0.0.1`
/// host for its cookie names: a cross-site request with credentials.
async fn cross_fetch(State(state): State<Arc<ServerState>>) -> Response {
  page(
    "cross-site fetch",
    &format!(
      "<ul id=\"received\"></ul><script>\
       fetch('http://127.0.0.1:{}/echo.json', {{ credentials: 'include' }})\
       .then((r) => r.json())\
       .then((d) => {{ const list = document.getElementById('received');\
         for (const n of d.names) {{ const li = document.createElement('li');\
           li.dataset.cookieName = n; li.textContent = n; list.appendChild(li); }}\
         const done = document.createElement('p'); done.id = 'fetch-done';\
         done.dataset.ok = '1'; document.body.appendChild(done); }})\
       .catch(() => {{ const done = document.createElement('p'); done.id = 'fetch-done';\
         done.dataset.ok = '0'; document.body.appendChild(done); }});\
       </script>",
      state.port
    ),
    &[],
  )
}

async fn cross_link(State(state): State<Arc<ServerState>>) -> Response {
  page(
    "cross-site link",
    &format!(
      "<a id=\"cross-link\" href=\"http://127.0.0.1:{}/echo\">echo</a>",
      state.port
    ),
    &[],
  )
}

async fn consent(headers: HeaderMap) -> Response {
  let body = if cookie_value(&headers, "jft_ct_consent").is_some() {
    "<p id=\"consent-state\">choice saved</p>".to_string()
  } else {
    "<div id=\"consent-banner\" role=\"dialog\"><p>This site uses cookies.</p>\
     <a id=\"consent-accept\" href=\"/consent/accept\">Accept</a> \
     <a id=\"consent-reject\" href=\"/consent/reject\">Reject</a></div>"
      .to_string()
  };
  page("consent", &body, &[])
}

fn day_cookie(name: &str) -> String {
  CookieSpec {
    lifetime: Lifetime::MaxAge(86_400),
    same_site: Some("Lax"),
    ..CookieSpec::named(name)
  }
  .header()
}

async fn consent_accept() -> Response {
  redirect(
    "/consent",
    &[day_cookie("jft_ct_consent"), day_cookie("jft_ct_analytics")],
  )
}

async fn consent_reject() -> Response {
  redirect(
    "/consent",
    &[day_cookie("jft_ct_consent"), expired("jft_ct_analytics")],
  )
}

async fn login_page() -> Response {
  page(
    "sign in",
    "<form id=\"login\" method=\"post\" action=\"/login\">\
     <input id=\"username\" name=\"username\" autocomplete=\"username\">\
     <input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"current-password\">\
     <button id=\"login-submit\" type=\"submit\">Sign in</button></form>",
    &[],
  )
}

#[derive(Deserialize)]
struct LoginForm {
  username: String,
  password: String,
}

async fn login(State(state): State<Arc<ServerState>>, Form(form): Form<LoginForm>) -> Response {
  let user_ok = form.username == TEST_USER_NAME;
  let password_ok: bool =
    subtle::ConstantTimeEq::ct_eq(form.password.as_bytes(), state.password.as_bytes()).into();
  if !(user_ok && password_ok) {
    let mut response = page(
      "sign in",
      "<p id=\"login-error\">Wrong user name or password.</p><a href=\"/login\">Try again</a>",
      &[],
    );
    *response.status_mut() = StatusCode::UNAUTHORIZED;
    return response;
  }
  let token = random_token();
  state
    .sessions
    .lock()
    .unwrap_or_else(|p| p.into_inner())
    .insert(token.clone());
  let cookie = format!("{AUTH_COOKIE}={token}; Max-Age=3600; Path=/; HttpOnly; SameSite=Lax");
  redirect("/account", &[cookie])
}

fn signed_in(state: &ServerState, headers: &HeaderMap) -> Option<String> {
  let token = cookie_value(headers, AUTH_COOKIE)?;
  state
    .sessions
    .lock()
    .unwrap_or_else(|p| p.into_inner())
    .contains(token)
    .then(|| token.to_string())
}

async fn account(State(state): State<Arc<ServerState>>, headers: HeaderMap) -> Response {
  let body = if signed_in(&state, &headers).is_some() {
    format!(
      "<div id=\"auth-state\" data-auth=\"in\">Signed in as {TEST_USER_NAME}</div>\
       <a id=\"logout\" href=\"/logout\">Sign out</a>"
    )
  } else {
    "<div id=\"auth-state\" data-auth=\"out\">Signed out</div><a id=\"login-link\" href=\"/login\">Sign in</a>"
      .to_string()
  };
  page("account", &body, &[])
}

async fn logout(State(state): State<Arc<ServerState>>, headers: HeaderMap) -> Response {
  if let Some(token) = signed_in(&state, &headers) {
    state
      .sessions
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .remove(&token);
  }
  let cookie = format!("{AUTH_COOKIE}=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax");
  redirect("/account", &[cookie])
}

async fn redirect_in() -> Response {
  redirect("/echo", &[])
}

async fn redirect_out() -> Response {
  redirect(BLOCKED_REDIRECT_TARGET, &[])
}

#[cfg(test)]
mod tests {
  use super::*;

  fn client() -> reqwest::Client {
    reqwest::Client::builder()
      .no_proxy()
      .redirect(reqwest::redirect::Policy::none())
      .build()
      .unwrap()
  }

  fn set_cookies(response: &reqwest::Response) -> Vec<String> {
    response
      .headers()
      .get_all(header::SET_COOKIE)
      .iter()
      .map(|v| v.to_str().unwrap().to_string())
      .collect()
  }

  #[test]
  fn the_matrix_covers_every_combination_once() {
    let specs = matrix_specs();
    assert_eq!(specs.len(), 3 * 2 * 2 * 4);
    let names: HashSet<_> = specs.iter().map(|s| s.name.clone()).collect();
    assert_eq!(names.len(), specs.len());
    let header = specs
      .iter()
      .find(|s| s.name == "jft_ct_m_exp_s_h_strict")
      .unwrap()
      .header();
    assert!(
      header.contains("; Expires=")
        && header.ends_with("GMT; Path=/; Secure; HttpOnly; SameSite=Strict"),
      "{header}"
    );
    let session = specs
      .iter()
      .find(|s| s.name == "jft_ct_m_sess_n_n_unset")
      .unwrap()
      .header();
    assert!(
      !session.contains("Max-Age") && !session.contains("Expires") && !session.contains("SameSite")
    );
  }

  #[test]
  fn set_parameters_cannot_inject_attributes_or_foreign_names() {
    let base = SetParams {
      name: "jft_ct_x".into(),
      max_age: None,
      expires: None,
      secure: None,
      httponly: None,
      samesite: None,
      domain: None,
      path: None,
    };
    assert!(spec_from(&base).is_some());
    assert!(spec_from(&SetParams {
      name: "session".into(),
      ..base_clone(&base)
    })
    .is_none());
    assert!(spec_from(&SetParams {
      name: "jft_ct_x=1; Domain".into(),
      ..base_clone(&base)
    })
    .is_none());
    assert!(spec_from(&SetParams {
      path: Some("/a; Secure".into()),
      ..base_clone(&base)
    })
    .is_none());
    assert!(spec_from(&SetParams {
      path: Some("scoped".into()),
      ..base_clone(&base)
    })
    .is_none());
    assert!(spec_from(&SetParams {
      domain: Some("a.example;x".into()),
      ..base_clone(&base)
    })
    .is_none());
    assert!(spec_from(&SetParams {
      samesite: Some("weird".into()),
      ..base_clone(&base)
    })
    .is_none());
    let full = spec_from(&SetParams {
      max_age: Some(60),
      secure: Some(1),
      httponly: Some(1),
      samesite: Some("none".into()),
      domain: Some("example.org".into()),
      path: Some("/scoped".into()),
      ..base_clone(&base)
    })
    .unwrap()
    .header();
    assert!(full.starts_with("jft_ct_x="));
    assert!(
      full.ends_with(
        "; Max-Age=60; Path=/scoped; Domain=example.org; Secure; HttpOnly; SameSite=None"
      ),
      "{full}"
    );
  }

  fn base_clone(p: &SetParams) -> SetParams {
    SetParams {
      name: p.name.clone(),
      max_age: p.max_age,
      expires: p.expires.clone(),
      secure: p.secure,
      httponly: p.httponly,
      samesite: p.samesite.clone(),
      domain: p.domain.clone(),
      path: p.path.clone(),
    }
  }

  #[tokio::test]
  async fn the_server_echoes_names_only_and_signs_the_test_user_in_and_out() {
    let server = TestServer::start().await.unwrap();
    let base = server.base_url();
    let http = client();

    let set = http
      .get(format!(
        "{base}/cookies/set?name=jft_ct_a&max_age=60&httponly=1"
      ))
      .send()
      .await
      .unwrap();
    assert_eq!(set.status(), 200);
    let cookie = set_cookies(&set).remove(0);
    let value = cookie
      .split(';')
      .next()
      .unwrap()
      .split('=')
      .nth(1)
      .unwrap()
      .to_string();
    assert_eq!(value.len(), 32);

    let echo = http
      .get(format!("{base}/echo"))
      .header(header::COOKIE, format!("jft_ct_a={value}; other=topsecret"))
      .send()
      .await
      .unwrap()
      .text()
      .await
      .unwrap();
    assert!(echo.contains("data-cookie-name=\"jft_ct_a\""), "{echo}");
    assert!(echo.contains("data-cookie-name=\"other\""), "{echo}");
    assert!(
      !echo.contains(&value) && !echo.contains("topsecret"),
      "{echo}"
    );

    let json = http
      .get(format!("{base}/echo.json"))
      .header(header::COOKIE, "x=<script>")
      .send()
      .await
      .unwrap();
    assert_eq!(
      json.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
      format!("http://localhost:{}", server.port()).as_str()
    );
    assert_eq!(json.text().await.unwrap(), r#"{"names":["x"]}"#);

    let rejected = http
      .post(format!("{base}/login"))
      .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
      .body(format!("username={TEST_USER_NAME}&password=wrong"))
      .send()
      .await
      .unwrap();
    assert_eq!(rejected.status(), 401);
    assert!(set_cookies(&rejected).is_empty());

    let password = server.placeholders().test_password;
    let signed = http
      .post(format!("{base}/login"))
      .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
      .body(format!(
        "username={TEST_USER_NAME}&password={}",
        urlencoding::encode(&password)
      ))
      .send()
      .await
      .unwrap();
    assert_eq!(signed.status(), 303);
    let auth = set_cookies(&signed).remove(0);
    assert!(
      auth.contains("HttpOnly") && auth.contains("SameSite=Lax"),
      "{auth}"
    );
    let pair = auth.split(';').next().unwrap().to_string();
    let account = http
      .get(format!("{base}/account"))
      .header(header::COOKIE, &pair)
      .send()
      .await
      .unwrap()
      .text()
      .await
      .unwrap();
    assert!(account.contains("data-auth=\"in\""), "{account}");
    let out = http
      .get(format!("{base}/logout"))
      .header(header::COOKIE, &pair)
      .send()
      .await
      .unwrap();
    assert!(set_cookies(&out)[0].contains("Max-Age=0"));
    // The old cookie no longer signs anyone in.
    let after = http
      .get(format!("{base}/account"))
      .header(header::COOKIE, &pair)
      .send()
      .await
      .unwrap()
      .text()
      .await
      .unwrap();
    assert!(after.contains("data-auth=\"out\""), "{after}");

    let out = http
      .get(format!("{base}/redirect/out"))
      .send()
      .await
      .unwrap();
    assert_eq!(out.headers()[header::LOCATION], BLOCKED_REDIRECT_TARGET);
    let consent = http
      .get(format!("{base}/consent"))
      .send()
      .await
      .unwrap()
      .text()
      .await
      .unwrap();
    assert!(consent.contains("consent-banner"));
    let rejected = http
      .get(format!("{base}/consent/reject"))
      .send()
      .await
      .unwrap();
    let cookies = set_cookies(&rejected);
    assert!(cookies.iter().any(|c| c.starts_with("jft_ct_consent=")));
    assert!(cookies
      .iter()
      .any(|c| c.starts_with("jft_ct_analytics=") && c.contains("Max-Age=0")));
    server.stop();
  }

  #[tokio::test]
  async fn other_hosts_get_nothing() {
    let server = TestServer::start().await.unwrap();
    let http = client();
    let refused = http
      .get(format!("{}/echo", server.base_url()))
      .header(header::HOST, "rebound.example")
      .send()
      .await
      .unwrap();
    assert_eq!(refused.status(), StatusCode::MISDIRECTED_REQUEST.as_u16());
    let alt = http
      .get(format!("{}/echo", server.base_url()))
      .header(header::HOST, format!("localhost:{}", server.port()))
      .send()
      .await
      .unwrap();
    assert_eq!(alt.status(), 200);
    assert_eq!(server.implicit_entries().len(), 2);
  }
}
