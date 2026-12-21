//! Enterprise mode: this device signed in to the organisation's JFT Server.
//!
//! - `POST /api/v1/auth/login` gives a 15-minute access token and a rotating
//!   refresh token. The refresh token is sealed on disk (`vault.rs`); the
//!   access token lives in memory only.
//! - `POST /api/v1/sync/token` gives a short-lived RS256 token and the
//!   organisation's sync server URL; the sync engine asks for the current one
//!   on every request (`SyncCredential::Enterprise`).
//! - The server enforces roles and quotas; this module only carries tokens.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::deployment::DeploymentMode;
use crate::settings_manager::SettingsManager;

const REFRESH_FILE: &str = "jft_enterprise_refresh.dat";
const SESSION_FILE: &str = "jft_enterprise_session.json";
const REFRESH_MAGIC: &[u8; 6] = b"JFTENT";
/// A token closer than this to its end is renewed before use.
const RENEW_MARGIN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct EnterpriseSession {
  pub server_url: String,
  pub email: String,
  pub org_id: Option<String>,
  pub role: Option<String>,
  pub permissions: Vec<String>,
  pub device_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnterpriseStatus {
  pub signed_in: bool,
  pub session: Option<EnterpriseSession>,
}

struct Cached {
  token: String,
  valid_until: Instant,
}

struct SyncCached {
  token: String,
  sync_url: String,
  read_only: bool,
  valid_until: Instant,
}

static ACCESS: Mutex<Option<Cached>> = Mutex::new(None);
static SYNC: Mutex<Option<SyncCached>> = Mutex::new(None);
/// One refresh at a time: the refresh token rotates, so two concurrent
/// refreshes would make the server see a reused token and end the session.
static REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn error(code: &str) -> String {
  serde_json::json!({ "code": code }).to_string()
}

fn settings_path(name: &str) -> std::path::PathBuf {
  crate::app_dirs::settings_dir().join(name)
}

fn server_url() -> Result<String, String> {
  let settings = SettingsManager::instance()
    .load_settings()
    .map_err(|_| error("SETTINGS_SAVE_FAILED"))?;
  if settings.deployment_mode != DeploymentMode::Enterprise {
    return Err(error("ENTERPRISE_NOT_CONFIGURED"));
  }
  settings
    .enterprise_server_url
    .ok_or_else(|| error("ENTERPRISE_NOT_CONFIGURED"))
}

fn is_loopback(url: &str) -> bool {
  url::Url::parse(url)
    .ok()
    .and_then(|u| u.host_str().map(str::to_string))
    .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "[::1]" || h == "::1")
}

fn client(base: &str) -> reqwest::Client {
  let mut builder = reqwest::Client::builder()
    .timeout(Duration::from_secs(20))
    .user_agent(format!("JFTBrowser/{}", env!("CARGO_PKG_VERSION")));
  if is_loopback(base) {
    builder = builder.no_proxy();
  }
  builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

/// The server's error JSON is `{ "error": { "code", "message", "request_id" } }`.
fn server_code(body: &str) -> Option<String> {
  serde_json::from_str::<serde_json::Value>(body)
    .ok()?
    .pointer("/error/code")?
    .as_str()
    .map(str::to_string)
}

/// Maps a refused login to the app's error code.
pub fn login_error(status: u16, body: &str) -> String {
  let code = server_code(body).unwrap_or_default();
  match (status, code.as_str()) {
    (401, "totp_required") => error("ENTERPRISE_TOTP_REQUIRED"),
    (401, "invalid_totp") => error("ENTERPRISE_INVALID_TOTP"),
    (401 | 403, "account_disabled") => error("ENTERPRISE_ACCOUNT_DISABLED"),
    (401, _) => error("ENTERPRISE_INVALID_CREDENTIALS"),
    (429, _) => error("ENTERPRISE_RATE_LIMITED"),
    _ => error("ENTERPRISE_SERVER_ERROR"),
  }
}

#[derive(Deserialize)]
struct TokenPair {
  access_token: String,
  expires_in: u64,
  refresh_token: String,
}

fn remember_access(pair: &TokenPair) -> Result<(), String> {
  crate::vault::seal(
    &settings_path(REFRESH_FILE),
    REFRESH_MAGIC,
    &pair.refresh_token,
  )?;
  *ACCESS.lock().unwrap_or_else(|p| p.into_inner()) = Some(Cached {
    token: pair.access_token.clone(),
    valid_until: Instant::now() + Duration::from_secs(pair.expires_in),
  });
  Ok(())
}

fn load_session() -> Option<EnterpriseSession> {
  let text = std::fs::read_to_string(settings_path(SESSION_FILE)).ok()?;
  serde_json::from_str(&text).ok()
}

fn save_session(session: &EnterpriseSession) -> Result<(), String> {
  let json = serde_json::to_vec_pretty(session).map_err(|e| e.to_string())?;
  crate::app_dirs::write_owner_only(&settings_path(SESSION_FILE), &json).map_err(|e| e.to_string())
}

fn forget_everything() {
  let _ = std::fs::remove_file(settings_path(REFRESH_FILE));
  let _ = std::fs::remove_file(settings_path(SESSION_FILE));
  *ACCESS.lock().unwrap_or_else(|p| p.into_inner()) = None;
  *SYNC.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

pub fn is_signed_in() -> bool {
  server_url().is_ok() && load_session().is_some() && settings_path(REFRESH_FILE).is_file()
}

async fn access_token() -> Result<String, String> {
  let fresh = |cached: &Option<Cached>| {
    cached
      .as_ref()
      .filter(|c| c.valid_until > Instant::now() + RENEW_MARGIN)
      .map(|c| c.token.clone())
  };
  if let Some(token) = fresh(&ACCESS.lock().unwrap_or_else(|p| p.into_inner())) {
    return Ok(token);
  }
  let _serial = REFRESH_LOCK.lock().await;
  if let Some(token) = fresh(&ACCESS.lock().unwrap_or_else(|p| p.into_inner())) {
    return Ok(token);
  }
  let base = server_url()?;
  let refresh = crate::vault::open(&settings_path(REFRESH_FILE), REFRESH_MAGIC)?
    .ok_or_else(|| error("ENTERPRISE_SIGNED_OUT"))?;
  let response = client(&base)
    .post(format!("{base}/api/v1/auth/refresh"))
    .json(&serde_json::json!({ "refresh_token": refresh }))
    .send()
    .await
    .map_err(|_| error("ENTERPRISE_SERVER_UNREACHABLE"))?;
  let status = response.status().as_u16();
  if status == 401 {
    log::warn!("Enterprise session ended by the server status=401");
    forget_everything();
    return Err(error("ENTERPRISE_SIGNED_OUT"));
  }
  if !response.status().is_success() {
    return Err(error("ENTERPRISE_SERVER_ERROR"));
  }
  let pair: TokenPair = response
    .json()
    .await
    .map_err(|_| error("ENTERPRISE_SERVER_ERROR"))?;
  remember_access(&pair)?;
  Ok(pair.access_token)
}

/// The organisation's sync server and a current token for it.
pub async fn sync_credential() -> Result<(String, String, bool), String> {
  {
    let cached = SYNC.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(c) = cached
      .as_ref()
      .filter(|c| c.valid_until > Instant::now() + RENEW_MARGIN)
    {
      return Ok((c.sync_url.clone(), c.token.clone(), c.read_only));
    }
  }
  let base = server_url()?;
  let access = access_token().await?;
  let device_id = load_session().and_then(|s| s.device_id);
  let response = client(&base)
    .post(format!("{base}/api/v1/sync/token"))
    .bearer_auth(access)
    .json(&serde_json::json!({ "device_id": device_id }))
    .send()
    .await
    .map_err(|_| error("ENTERPRISE_SERVER_UNREACHABLE"))?;
  match response.status().as_u16() {
    200 => {}
    403 => return Err(error("ENTERPRISE_SYNC_FORBIDDEN")),
    _ => return Err(error("ENTERPRISE_SERVER_ERROR")),
  }
  let body: serde_json::Value = response
    .json()
    .await
    .map_err(|_| error("ENTERPRISE_SERVER_ERROR"))?;
  let token = body["token"].as_str().unwrap_or_default().to_string();
  let sync_url = body["sync_url"].as_str().unwrap_or_default().to_string();
  if token.is_empty() || sync_url.is_empty() {
    return Err(error("ENTERPRISE_SERVER_ERROR"));
  }
  let read_only = body["team_role"].as_str() == Some("launcher");
  let ttl = body["expires_at"]
    .as_str()
    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
    .map(|t| (t.timestamp() - chrono::Utc::now().timestamp()).max(0) as u64)
    .unwrap_or(300);
  *SYNC.lock().unwrap_or_else(|p| p.into_inner()) = Some(SyncCached {
    token: token.clone(),
    sync_url: sync_url.clone(),
    read_only,
    valid_until: Instant::now() + Duration::from_secs(ttl),
  });
  log::info!("Enterprise sync token issued read_only={read_only} ttl_s={ttl}");
  Ok((sync_url, token, read_only))
}

/// Forgets a sync token the sync server refused.
pub fn discard_sync_token(token: &str) {
  let mut cached = SYNC.lock().unwrap_or_else(|p| p.into_inner());
  if cached.as_ref().is_some_and(|c| c.token == token) {
    *cached = None;
  }
}

async fn fetch_me(base: &str, access: &str) -> Result<serde_json::Value, String> {
  let response = client(base)
    .get(format!("{base}/api/v1/auth/me"))
    .bearer_auth(access)
    .send()
    .await
    .map_err(|_| error("ENTERPRISE_SERVER_UNREACHABLE"))?;
  if !response.status().is_success() {
    return Err(error("ENTERPRISE_SERVER_ERROR"));
  }
  response
    .json()
    .await
    .map_err(|_| error("ENTERPRISE_SERVER_ERROR"))
}

async fn register_device(base: &str, access: &str, org_id: &str) -> Option<String> {
  let name = sysinfo::System::host_name().unwrap_or_else(|_| "JFT Browser".to_string());
  let response = client(base)
    .post(format!("{base}/api/v1/orgs/{org_id}/devices"))
    .bearer_auth(access)
    .json(&serde_json::json!({
      "name": name,
      "platform": std::env::consts::OS,
      "app_version": env!("CARGO_PKG_VERSION"),
    }))
    .send()
    .await
    .ok()?;
  if !response.status().is_success() {
    log::warn!(
      "Enterprise device registration refused status={}",
      response.status().as_u16()
    );
    return None;
  }
  let body: serde_json::Value = response.json().await.ok()?;
  body["id"].as_str().map(str::to_string)
}

fn session_from_me(base: &str, email: &str, me: &serde_json::Value) -> EnterpriseSession {
  let text = |path: &str| {
    me.pointer(path)
      .and_then(|v| v.as_str())
      .map(str::to_string)
  };
  EnterpriseSession {
    server_url: base.to_string(),
    email: text("/email").unwrap_or_else(|| email.to_string()),
    org_id: text("/org_id").or_else(|| text("/organization/id")),
    role: text("/role").or_else(|| text("/role/name")),
    permissions: me
      .pointer("/permissions")
      .and_then(|p| p.as_array())
      .map(|items| {
        items
          .iter()
          .filter_map(|v| v.as_str().map(str::to_string))
          .collect()
      })
      .unwrap_or_default(),
    device_id: None,
  }
}

#[tauri::command]
pub async fn enterprise_login(
  email: String,
  password: String,
  totp_code: Option<String>,
) -> Result<EnterpriseStatus, String> {
  let base = server_url()?;
  let device_id = load_session().and_then(|s| s.device_id);
  let response = client(&base)
    .post(format!("{base}/api/v1/auth/login"))
    .json(&serde_json::json!({
      "email": email.trim(),
      "password": password,
      "totp_code": totp_code.filter(|c| !c.trim().is_empty()),
      "device_id": device_id,
    }))
    .send()
    .await
    .map_err(|_| error("ENTERPRISE_SERVER_UNREACHABLE"))?;
  let status = response.status().as_u16();
  if status != 200 {
    let body = response.text().await.unwrap_or_default();
    log::info!("Enterprise sign-in refused status={status}");
    return Err(login_error(status, &body));
  }
  let pair: TokenPair = response
    .json()
    .await
    .map_err(|_| error("ENTERPRISE_SERVER_ERROR"))?;
  remember_access(&pair)?;
  let me = fetch_me(&base, &pair.access_token).await?;
  let mut session = session_from_me(&base, &email, &me);
  session.device_id = match (&device_id, &session.org_id) {
    (Some(id), _) => Some(id.clone()),
    (None, Some(org)) => register_device(&base, &pair.access_token, org).await,
    (None, None) => None,
  };
  save_session(&session)?;
  *SYNC.lock().unwrap_or_else(|p| p.into_inner()) = None;
  log::info!(
    "Enterprise signed in role={} device_registered={}",
    session.role.as_deref().unwrap_or("-"),
    session.device_id.is_some()
  );
  Ok(EnterpriseStatus {
    signed_in: true,
    session: Some(session),
  })
}

#[tauri::command]
pub async fn enterprise_logout() -> Result<EnterpriseStatus, String> {
  if let (Ok(base), Ok(access)) = (server_url(), access_token().await) {
    let _ = client(&base)
      .post(format!("{base}/api/v1/auth/logout"))
      .bearer_auth(access)
      .send()
      .await;
  }
  forget_everything();
  log::info!("Enterprise signed out");
  Ok(EnterpriseStatus {
    signed_in: false,
    session: None,
  })
}

#[tauri::command]
pub async fn enterprise_status() -> Result<EnterpriseStatus, String> {
  let signed_in = is_signed_in();
  Ok(EnterpriseStatus {
    signed_in,
    session: if signed_in { load_session() } else { None },
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn login_refusals_map_to_translated_codes() {
    let body =
      |code: &str| format!(r#"{{"error":{{"code":"{code}","message":"x","request_id":"r"}}}}"#);
    assert!(login_error(401, &body("totp_required")).contains("ENTERPRISE_TOTP_REQUIRED"));
    assert!(login_error(401, &body("invalid_totp")).contains("ENTERPRISE_INVALID_TOTP"));
    assert!(
      login_error(401, &body("invalid_credentials")).contains("ENTERPRISE_INVALID_CREDENTIALS")
    );
    assert!(login_error(401, &body("account_disabled")).contains("ENTERPRISE_ACCOUNT_DISABLED"));
    assert!(login_error(429, "").contains("ENTERPRISE_RATE_LIMITED"));
    assert!(login_error(500, "not json").contains("ENTERPRISE_SERVER_ERROR"));
  }

  #[test]
  fn loopback_servers_skip_the_system_proxy() {
    assert!(is_loopback("http://127.0.0.1:8080"));
    assert!(is_loopback("http://localhost:3000"));
    assert!(!is_loopback("https://jft.example.com"));
  }

  #[test]
  fn session_reads_the_me_shape() {
    let me = serde_json::json!({
      "email": "op@example.org", "org_id": "o1", "role": "operator",
      "permissions": ["profiles.view", "profiles.launch"]
    });
    let s = session_from_me("https://jft.example", "fallback@example.org", &me);
    assert_eq!(s.email, "op@example.org");
    assert_eq!(s.org_id.as_deref(), Some("o1"));
    assert_eq!(s.role.as_deref(), Some("operator"));
    assert_eq!(s.permissions.len(), 2);
  }

  #[test]
  fn a_refused_sync_token_is_forgotten_only_if_it_is_the_cached_one() {
    *SYNC.lock().unwrap() = Some(SyncCached {
      token: "a".into(),
      sync_url: "https://s".into(),
      read_only: false,
      valid_until: Instant::now() + Duration::from_secs(600),
    });
    discard_sync_token("b");
    assert!(SYNC.lock().unwrap().is_some());
    discard_sync_token("a");
    assert!(SYNC.lock().unwrap().is_none());
  }

  /// Runs against a real JFT Server: set `JFT_ENTERPRISE_TEST_URL`,
  /// `JFT_ENTERPRISE_TEST_EMAIL` and `JFT_ENTERPRISE_TEST_PASSWORD` for a
  /// user of an organisation, then
  /// `cargo test --lib enterprise::tests::real_server -- --ignored`.
  #[tokio::test]
  #[ignore]
  async fn real_server_sign_in_sync_token_refresh_and_sign_out() {
    let url = std::env::var("JFT_ENTERPRISE_TEST_URL").expect("JFT_ENTERPRISE_TEST_URL");
    let email = std::env::var("JFT_ENTERPRISE_TEST_EMAIL").expect("JFT_ENTERPRISE_TEST_EMAIL");
    let password =
      std::env::var("JFT_ENTERPRISE_TEST_PASSWORD").expect("JFT_ENTERPRISE_TEST_PASSWORD");
    let tmp = tempfile::tempdir().unwrap();
    let _guard = crate::app_dirs::set_test_data_dir(tmp.path().to_path_buf());

    let not_yet = enterprise_login(email.clone(), password.clone(), None)
      .await
      .unwrap_err();
    assert!(not_yet.contains("ENTERPRISE_NOT_CONFIGURED"), "{not_yet}");
    crate::deployment::set_deployment_mode(DeploymentMode::Enterprise, Some(url), None)
      .await
      .unwrap();

    let wrong = enterprise_login(email.clone(), "wrong-password-1".into(), None)
      .await
      .unwrap_err();
    assert!(wrong.contains("ENTERPRISE_INVALID_CREDENTIALS"), "{wrong}");

    let status = enterprise_login(email.clone(), password, None)
      .await
      .unwrap();
    assert!(status.signed_in && is_signed_in());
    let session = status.session.unwrap();
    assert_eq!(session.email, email);
    assert!(session.org_id.is_some());
    assert!(session.device_id.is_some(), "the device is registered");
    let on_disk = std::fs::read(settings_path(REFRESH_FILE)).unwrap();
    assert!(
      !String::from_utf8_lossy(&on_disk).contains("jftr_"),
      "the refresh token is sealed on disk"
    );

    let (sync_url, token, _) = sync_credential().await.unwrap();
    assert!(!sync_url.is_empty());
    assert_eq!(token.split('.').count(), 3, "an RS256 JWT for donut-sync");

    // The access token and the sync token are dropped: the next call goes
    // through the sealed, rotating refresh token.
    *ACCESS.lock().unwrap() = None;
    *SYNC.lock().unwrap() = None;
    let (_, again, _) = sync_credential().await.unwrap();
    assert_eq!(again.split('.').count(), 3);

    enterprise_logout().await.unwrap();
    assert!(!is_signed_in());
    assert!(!settings_path(REFRESH_FILE).exists());
  }
}
