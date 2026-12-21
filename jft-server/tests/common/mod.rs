//! Each test gets its own database (created from JFT_TEST_DATABASE_URL, which
//! must point at a PostgreSQL server the tests may create databases on) and
//! its own server on a free port.

#![allow(dead_code)]

use std::path::PathBuf;
use std::time::Duration;

use jft_server::config::{Config, SyncNamespaceMode};
use jft_server::{AppState, db};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub const SYNC_PRIVATE_KEY: &str = include_str!("../fixtures/test-sync-private.pem");
pub const SYNC_PUBLIC_KEY: &str = include_str!("../fixtures/test-sync-public.pem");
pub const BACKEND_KEY: &str = "test-backend-key-0123456789abcdef";
pub const PASSWORD: &str = "correct horse battery staple";

pub fn admin_url() -> String {
  std::env::var("JFT_TEST_DATABASE_URL").expect(
    "JFT_TEST_DATABASE_URL must name a PostgreSQL database the tests can CREATE DATABASE from, \
     e.g. postgres://postgres@127.0.0.1:55432/postgres",
  )
}

fn with_database(url: &str, database: &str) -> String {
  let mut parsed = url::Url::parse(url).expect("JFT_TEST_DATABASE_URL is a URL");
  parsed.set_path(&format!("/{database}"));
  parsed.to_string()
}

pub fn test_config(database_url: String) -> Config {
  Config {
    listen_addr: "127.0.0.1:0".parse().unwrap(),
    listen_unix: None,
    database_url,
    database_max_connections: 20,
    auto_migrate: true,
    token_secret: b"test-token-secret-0123456789abcdef-test".to_vec(),
    access_token_ttl: Duration::from_secs(900),
    session_ttl: Duration::from_secs(3600),
    public_url: Some("https://jft.example.test".to_string()),
    source_url: "https://github.com/JFT-git/donutbrowser".to_string(),
    trust_proxy_headers: false,
    metrics_token: None,
    default_rate_limit_per_hour: 100_000,
    public_rate_limit_per_minute: 10_000,
    login_rate_limit_per_15min: 10_000,
    lease_ttl: Duration::from_secs(120),
    sync_private_key_pem: Some(SYNC_PRIVATE_KEY.to_string()),
    sync_token_ttl: Duration::from_secs(3600),
    sync_token_max_ttl: Duration::from_secs(7200),
    sync_public_url: Some("https://sync.example.test".to_string()),
    sync_backend_key: Some(BACKEND_KEY.to_string()),
    sync_namespace_mode: SyncNamespaceMode::TeamScope,
    oidc: None,
    backup_dir: std::env::temp_dir().join(format!("jft-test-backups-{}", Uuid::new_v4())),
    pg_dump_path: pg_tool("pg_dump"),
    pg_restore_path: pg_tool("pg_restore"),
  }
}

/// `JFT_TEST_PG_BIN/<tool>` when set, else the tool on PATH.
pub fn pg_tool(tool: &str) -> String {
  match std::env::var("JFT_TEST_PG_BIN") {
    Ok(dir) => PathBuf::from(dir).join(tool).to_string_lossy().to_string(),
    Err(_) => tool.to_string(),
  }
}

pub struct TestServer {
  pub url: String,
  pub http: reqwest::Client,
  pub db: PgPool,
  pub config: Config,
  shutdown: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for TestServer {
  fn drop(&mut self) {
    if let Some(tx) = self.shutdown.take() {
      let _ = tx.send(());
    }
  }
}

pub async fn fresh_database() -> (String, PgPool) {
  let admin = admin_url();
  let name = format!("jft_test_{}", Uuid::new_v4().simple());
  let admin_pool = PgPool::connect(&admin)
    .await
    .expect("connect to JFT_TEST_DATABASE_URL");
  sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
    .execute(&admin_pool)
    .await
    .expect("create test database");
  admin_pool.close().await;
  let url = with_database(&admin, &name);
  let pool = db::connect(&url, 20)
    .await
    .expect("connect to test database");
  (url, pool)
}

impl TestServer {
  pub async fn start() -> Self {
    Self::start_with(|_| {}).await
  }

  /// A server on a Unix socket: no TCP connects, which some hosts intercept
  /// or drop under load. The client address is then unknown.
  pub async fn start_with(adjust: impl FnOnce(&mut Config)) -> Self {
    let (url, pool) = fresh_database().await;
    db::migrate(&pool)
      .await
      .expect("migrations apply to an empty database");
    let mut config = test_config(url);
    adjust(&mut config);
    let state = AppState::new(config.clone(), pool.clone()).expect("state");
    let socket = PathBuf::from(format!("/tmp/jft-t-{}.sock", Uuid::new_v4().simple()));
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let path = socket.clone();
    tokio::spawn(async move {
      jft_server::serve_unix(listener, state, async {
        let _ = rx.await;
      })
      .await
      .unwrap();
      let _ = std::fs::remove_file(path);
    });
    let http = reqwest::Client::builder()
      .redirect(reqwest::redirect::Policy::none())
      .unix_socket(socket)
      .build()
      .unwrap();
    Self {
      url: "http://localhost".to_string(),
      http,
      db: pool,
      config,
      shutdown: Some(tx),
    }
  }

  /// A server on TCP (127.0.0.1); `adjust` also gets the server's own URL.
  /// For what a Unix socket cannot show: client addresses, redirects that a
  /// separate client follows.
  pub async fn start_at(adjust: impl FnOnce(&mut Config, &str)) -> Self {
    let (url, pool) = fresh_database().await;
    db::migrate(&pool)
      .await
      .expect("migrations apply to an empty database");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let mut config = test_config(url);
    adjust(&mut config, &format!("http://{address}"));
    let state = AppState::new(config.clone(), pool.clone()).expect("state");
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
      jft_server::serve(listener, state, async {
        let _ = rx.await;
      })
      .await
      .unwrap();
    });
    // HTTP/2 without TLS (h2c): concurrent requests share one connection, so a
    // burst of requests is not a burst of TCP connects.
    let http = reqwest::Client::builder()
      .redirect(reqwest::redirect::Policy::none())
      .http2_prior_knowledge()
      .build()
      .unwrap();
    Self {
      url: format!("http://{address}"),
      http,
      db: pool,
      config,
      shutdown: Some(tx),
    }
  }

  pub async fn call(
    &self,
    method: Method,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
  ) -> (StatusCode, Value) {
    let (status, _, body) = self.call_full(method, path, token, body).await;
    (status, body)
  }

  pub async fn call_full(
    &self,
    method: Method,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
  ) -> (StatusCode, reqwest::header::HeaderMap, Value) {
    let mut request = self.http.request(method, format!("{}{path}", self.url));
    if let Some(token) = token {
      request = request.bearer_auth(token);
    }
    if let Some(body) = body {
      request = request.json(&body);
    }
    let response = request.send().await.expect("request");
    let status = response.status();
    let headers = response.headers().clone();
    let text = response.text().await.unwrap_or_default();
    let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (status, headers, value)
  }

  pub async fn get(&self, path: &str, token: &str) -> (StatusCode, Value) {
    self.call(Method::GET, path, Some(token), None).await
  }

  pub async fn post(&self, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
    self.call(Method::POST, path, Some(token), Some(body)).await
  }

  pub async fn put(&self, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
    self.call(Method::PUT, path, Some(token), Some(body)).await
  }

  pub async fn patch(&self, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
    self
      .call(Method::PATCH, path, Some(token), Some(body))
      .await
  }

  pub async fn delete(&self, path: &str, token: &str) -> (StatusCode, Value) {
    self.call(Method::DELETE, path, Some(token), None).await
  }

  /// Inserts a Super Administrator directly (as `create-admin` does) and signs in.
  pub async fn super_admin(&self) -> String {
    let email = format!("root-{}@example.test", Uuid::new_v4().simple());
    let hash = jft_server::auth::password::hash(PASSWORD).unwrap();
    sqlx::query("INSERT INTO users (id, org_id, email, password_hash, builtin_role) VALUES ($1, NULL, $2, $3, 'super_admin')")
      .bind(Uuid::new_v4())
      .bind(&email)
      .bind(hash)
      .execute(&self.db)
      .await
      .unwrap();
    self.login(&email, PASSWORD).await
  }

  pub async fn login(&self, email: &str, password: &str) -> String {
    let (status, body) = self
      .call(
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({ "email": email, "password": password })),
      )
      .await;
    assert_eq!(status, StatusCode::OK, "login {email}: {body}");
    body["access_token"].as_str().unwrap().to_string()
  }

  /// A new organization with its owner signed in: (org id, owner token).
  pub async fn org_with_owner(&self, root: &str) -> (Uuid, String) {
    let slug = format!("org-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let owner = format!("owner-{slug}@example.test");
    let (status, body) = self
      .post(
        "/api/v1/orgs",
        root,
        json!({ "name": slug, "slug": slug, "owner": { "email": owner, "password": PASSWORD } }),
      )
      .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let org: Uuid = body["organization"]["id"]
      .as_str()
      .unwrap()
      .parse()
      .unwrap();
    (org, self.login(&owner, PASSWORD).await)
  }

  /// A member with a built-in role, signed in: (user id, token).
  pub async fn member(&self, org: Uuid, by: &str, role: &str) -> (Uuid, String) {
    let email = format!("{role}-{}@example.test", Uuid::new_v4().simple());
    let (status, body) = self
      .post(
        &format!("/api/v1/orgs/{org}/users"),
        by,
        json!({ "email": email, "password": PASSWORD, "role": role }),
      )
      .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id: Uuid = body["id"].as_str().unwrap().parse().unwrap();
    (id, self.login(&email, PASSWORD).await)
  }

  pub async fn set_org_quota(&self, root: &str, org: Uuid, kind: &str, limit: i64) {
    let (status, body) = self
      .put(
        &format!("/api/v1/orgs/{org}/quotas"),
        root,
        json!({ "scope": "org", "kind": kind, "limit": limit }),
      )
      .await;
    assert_eq!(status, StatusCode::OK, "{body}");
  }

  pub async fn create_profile(&self, org: Uuid, token: &str, name: &str) -> (StatusCode, Value) {
    self
      .post(
        &format!("/api/v1/orgs/{org}/profiles"),
        token,
        json!({ "name": name, "browser": "wayfern" }),
      )
      .await
  }
}

pub fn error_code(body: &Value) -> &str {
  body["error"]["code"].as_str().unwrap_or("")
}
