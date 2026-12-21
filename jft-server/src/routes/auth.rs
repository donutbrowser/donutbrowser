//! Sign-in, sessions, TOTP and OIDC.

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::tokens::new_refresh_token;
use crate::auth::{Principal, RoleRef, password, totp};
use crate::error::{ApiJson, ApiPath, ApiQuery, AppError, AppResult};
use crate::middleware::ClientIp;
use crate::ratelimit::now_secs;
use crate::routes::limit_ip;
use crate::util::{normalize_email, random_bytes, random_token, sha256_hex, validate_password};

const LOCK_AFTER_FAILURES: i32 = 10;
const LOCK_MINUTES: i64 = 15;

#[derive(Serialize, ToSchema)]
pub struct TokenResponse {
  pub access_token: String,
  pub token_type: &'static str,
  /// Seconds until the access token expires.
  pub expires_in: u64,
  pub refresh_token: String,
  pub session_id: Uuid,
  pub session_expires_at: DateTime<Utc>,
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
  headers
    .get(header::USER_AGENT)
    .and_then(|v| v.to_str().ok())
    .map(|v| v.chars().take(300).collect())
}

pub async fn start_session(
  state: &AppState,
  user_id: Uuid,
  device_id: Option<Uuid>,
  method: &str,
  user_agent: Option<String>,
  ip: &ClientIp,
) -> AppResult<TokenResponse> {
  let session_id = Uuid::new_v4();
  let (refresh_token, refresh_hash) = new_refresh_token();
  let mut ttl =
    chrono::Duration::from_std(state.config.session_ttl).map_err(anyhow::Error::from)?;
  // The organization's policy can only shorten a session.
  if let Some(hours) = crate::routes::policies::max_session_hours(&state.db, user_id).await? {
    ttl = ttl.min(chrono::Duration::hours(i64::from(hours)));
  }
  let expires_at = Utc::now() + ttl;
  sqlx::query(
    "INSERT INTO sessions (id, user_id, device_id, refresh_hash, auth_method, user_agent, ip, expires_at) \
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
  )
  .bind(session_id)
  .bind(user_id)
  .bind(device_id)
  .bind(&refresh_hash)
  .bind(method)
  .bind(user_agent)
  .bind(ip.0.map(|i| i.to_string()))
  .bind(expires_at)
  .execute(&state.db)
  .await?;
  let ttl = state.config.access_token_ttl.as_secs();
  let (access_token, _) = state.access.issue(user_id, session_id, ttl)?;
  Ok(TokenResponse {
    access_token,
    token_type: "Bearer",
    expires_in: ttl,
    refresh_token,
    session_id,
    session_expires_at: expires_at,
  })
}

#[derive(Deserialize, ToSchema)]
pub struct LoginRequest {
  pub email: String,
  pub password: String,
  /// Required when the account has TOTP enabled.
  pub totp_code: Option<String>,
  /// Binds the session to a registered device of this user.
  pub device_id: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct LoginRow {
  id: Uuid,
  email: String,
  org_id: Option<Uuid>,
  password_hash: Option<String>,
  is_active: bool,
  totp_enabled: bool,
  totp_secret: Option<String>,
  totp_last_step: Option<i64>,
  locked_until: Option<DateTime<Utc>>,
}

async fn note_failure(state: &AppState, user_id: Uuid) -> AppResult<()> {
  sqlx::query(
    "UPDATE users SET failed_logins = CASE WHEN failed_logins + 1 >= $2 THEN 0 ELSE failed_logins + 1 END, \
       locked_until = CASE WHEN failed_logins + 1 >= $2 THEN now() + make_interval(mins => $3) ELSE locked_until END \
     WHERE id = $1",
  )
  .bind(user_id)
  .bind(LOCK_AFTER_FAILURES)
  .bind(LOCK_MINUTES as i32)
  .execute(&state.db)
  .await?;
  Ok(())
}

fn invalid_credentials() -> AppError {
  AppError::Unauthorized {
    code: "invalid_credentials",
    message: "Wrong email or password".to_string(),
  }
}

#[utoipa::path(post, path = "/api/v1/auth/login", tag = "auth", request_body = LoginRequest,
  responses((status = 200, body = TokenResponse),
            (status = 401, description = "Wrong credentials, `totp_required` or `invalid_totp`", body = crate::error::ErrorBody),
            (status = 429, description = "Too many attempts", body = crate::error::ErrorBody)))]
pub async fn login(
  State(state): State<AppState>,
  Extension(ip): Extension<ClientIp>,
  Extension(audit): Extension<Audit>,
  headers: HeaderMap,
  ApiJson(body): ApiJson<LoginRequest>,
) -> AppResult<Json<TokenResponse>> {
  audit.action("auth.login");
  limit_ip(
    &state,
    &ip,
    "login",
    state.config.login_rate_limit_per_15min,
    900,
  )?;
  let email = normalize_email(&body.email).map_err(|_| invalid_credentials())?;
  let row: Option<LoginRow> = sqlx::query_as(
    "SELECT id, email, org_id, password_hash, is_active, totp_enabled, totp_secret, totp_last_step, locked_until \
     FROM users WHERE lower(email) = $1",
  )
  .bind(&email)
  .fetch_optional(&state.db)
  .await?;
  let Some(user) = row else {
    let _ = password::verify_async(body.password, password::dummy_hash().to_string()).await;
    state.metrics.login("failure");
    audit.details(serde_json::json!({ "email": email }));
    return Err(invalid_credentials());
  };
  audit.actor(Some(user.id), None, &user.email, user.org_id);
  audit.target("user", user.id);
  if let Some(until) = user.locked_until
    && until > Utc::now()
  {
    state.metrics.login("locked");
    return Err(AppError::RateLimited {
      retry_after_secs: (until - Utc::now()).num_seconds().max(1) as u64,
    });
  }
  let Some(stored) = user.password_hash.clone() else {
    let _ = password::verify_async(body.password, password::dummy_hash().to_string()).await;
    return Err(invalid_credentials());
  };
  if !password::verify_async(body.password, stored).await {
    note_failure(&state, user.id).await?;
    state.metrics.login("failure");
    return Err(invalid_credentials());
  }
  if !user.is_active {
    return Err(AppError::Unauthorized {
      code: "account_disabled",
      message: "This account is disabled".to_string(),
    });
  }
  let mut method = "password";
  if user.totp_enabled {
    let Some(code) = body.totp_code.as_deref() else {
      return Err(AppError::Unauthorized {
        code: "totp_required",
        message: "Enter the code from your authenticator app".to_string(),
      });
    };
    let secret = user
      .totp_secret
      .as_deref()
      .and_then(totp::base32_decode)
      .ok_or_else(|| anyhow::anyhow!("stored TOTP secret is unreadable"))?;
    let Some(step) = totp::verify(&secret, code, now_secs(), user.totp_last_step) else {
      note_failure(&state, user.id).await?;
      state.metrics.login("failure");
      return Err(AppError::Unauthorized {
        code: "invalid_totp",
        message: "The authenticator code is wrong or was already used".to_string(),
      });
    };
    // Accept each code once, even across concurrent requests.
    let updated = sqlx::query(
      "UPDATE users SET totp_last_step = $2 WHERE id = $1 AND (totp_last_step IS NULL OR totp_last_step < $2)",
    )
    .bind(user.id)
    .bind(step as i64)
    .execute(&state.db)
    .await?;
    if updated.rows_affected() == 0 {
      return Err(AppError::Unauthorized {
        code: "invalid_totp",
        message: "The authenticator code is wrong or was already used".to_string(),
      });
    }
    method = "password+totp";
  }
  if let Some(device_id) = body.device_id {
    let owned: Option<(Uuid,)> = sqlx::query_as(
      "SELECT id FROM devices WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(device_id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await?;
    if owned.is_none() {
      return Err(AppError::forbidden(
        "This device is not registered to the account or was revoked",
      ));
    }
  }
  sqlx::query(
    "UPDATE users SET failed_logins = 0, locked_until = NULL, last_login_at = now() WHERE id = $1",
  )
  .bind(user.id)
  .execute(&state.db)
  .await?;
  if let Some(device_id) = body.device_id {
    sqlx::query("UPDATE devices SET last_seen_at = now(), last_ip = $2 WHERE id = $1")
      .bind(device_id)
      .bind(ip.0.map(|i| i.to_string()))
      .execute(&state.db)
      .await?;
  }
  state.metrics.login("success");
  let tokens = start_session(
    &state,
    user.id,
    body.device_id,
    method,
    user_agent(&headers),
    &ip,
  )
  .await?;
  audit.details(serde_json::json!({ "session_id": tokens.session_id, "method": method }));
  Ok(Json(tokens))
}

#[derive(Deserialize, ToSchema)]
pub struct RefreshRequest {
  pub refresh_token: String,
}

#[derive(sqlx::FromRow)]
struct RefreshRow {
  id: Uuid,
  user_id: Uuid,
  expires_at: DateTime<Utc>,
  is_active: bool,
}

#[utoipa::path(post, path = "/api/v1/auth/refresh", tag = "auth", request_body = RefreshRequest,
  responses((status = 200, description = "New access and refresh token; the old refresh token stops working", body = TokenResponse),
            (status = 401, body = crate::error::ErrorBody)))]
pub async fn refresh(
  State(state): State<AppState>,
  Extension(ip): Extension<ClientIp>,
  Extension(audit): Extension<Audit>,
  ApiJson(body): ApiJson<RefreshRequest>,
) -> AppResult<Json<TokenResponse>> {
  audit.action("auth.refresh");
  limit_ip(
    &state,
    &ip,
    "refresh",
    state.config.public_rate_limit_per_minute,
    60,
  )?;
  let presented = sha256_hex(body.refresh_token.as_bytes());
  let (next_token, next_hash) = new_refresh_token();
  let rotated: Option<RefreshRow> = sqlx::query_as(
    "UPDATE sessions s SET previous_refresh_hash = s.refresh_hash, refresh_hash = $2, last_used_at = now() \
     FROM users u WHERE u.id = s.user_id AND s.refresh_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > now() \
     RETURNING s.id, s.user_id, s.expires_at, u.is_active",
  )
  .bind(&presented)
  .bind(&next_hash)
  .fetch_optional(&state.db)
  .await?;
  let Some(session) = rotated else {
    // A refresh token that was already rotated is being replayed: whoever holds
    // it is not the legitimate client, so the whole session ends.
    let reused: Option<(Uuid, Uuid)> = sqlx::query_as(
      "UPDATE sessions SET revoked_at = now(), revoked_reason = 'refresh_token_reuse' \
       WHERE previous_refresh_hash = $1 AND revoked_at IS NULL RETURNING id, user_id",
    )
    .bind(&presented)
    .fetch_optional(&state.db)
    .await?;
    if let Some((session_id, user_id)) = reused {
      audit.actor(Some(user_id), None, "refresh token replay", None);
      audit.target("session", session_id);
      tracing::warn!(session = %session_id, "Refresh token replayed; session revoked");
    }
    return Err(AppError::unauthorized("Invalid or expired refresh token"));
  };
  audit.actor(Some(session.user_id), None, "session refresh", None);
  audit.target("session", session.id);
  if !session.is_active {
    return Err(AppError::unauthorized("Account disabled"));
  }
  let ttl = state.config.access_token_ttl.as_secs();
  let (access_token, _) = state.access.issue(session.user_id, session.id, ttl)?;
  Ok(Json(TokenResponse {
    access_token,
    token_type: "Bearer",
    expires_in: ttl,
    refresh_token: next_token,
    session_id: session.id,
    session_expires_at: session.expires_at,
  }))
}

#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "auth", security(("bearer" = [])),
  responses((status = 204, description = "This session is revoked")))]
pub async fn logout(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
) -> AppResult<StatusCode> {
  let session = principal.require_session()?;
  audit.action("auth.logout").target("session", session);
  sqlx::query("UPDATE sessions SET revoked_at = now(), revoked_reason = 'logout' WHERE id = $1 AND revoked_at IS NULL")
    .bind(session)
    .execute(&state.db)
    .await?;
  Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct Me {
  pub id: Uuid,
  pub email: String,
  pub display_name: String,
  pub org_id: Option<Uuid>,
  pub role: String,
  pub permissions: Vec<String>,
  pub totp_enabled: bool,
  pub allowed_group_ids: Option<Vec<Uuid>>,
  pub via_api_key: bool,
}

#[utoipa::path(get, path = "/api/v1/auth/me", tag = "auth", security(("bearer" = []), ("api_key" = [])),
  responses((status = 200, body = Me), (status = 401, body = crate::error::ErrorBody)))]
pub async fn me(State(state): State<AppState>, principal: Principal) -> AppResult<Json<Me>> {
  let (display_name, totp_enabled): (String, bool) =
    sqlx::query_as("SELECT display_name, totp_enabled FROM users WHERE id = $1")
      .bind(principal.user_id)
      .fetch_one(&state.db)
      .await?;
  Ok(Json(Me {
    id: principal.user_id,
    email: principal.email.clone(),
    display_name,
    org_id: principal.org_id,
    role: principal.role.label(),
    permissions: principal.permissions.names(),
    totp_enabled,
    allowed_group_ids: principal.allowed_groups.clone(),
    via_api_key: principal.api_key_id.is_some(),
  }))
}

#[derive(Deserialize, ToSchema)]
pub struct ChangePasswordRequest {
  pub current_password: String,
  pub new_password: String,
}

#[utoipa::path(post, path = "/api/v1/auth/password", tag = "auth", security(("bearer" = [])), request_body = ChangePasswordRequest,
  responses((status = 204, description = "Changed; every other session is revoked"), (status = 401, body = crate::error::ErrorBody)))]
pub async fn change_password(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiJson(body): ApiJson<ChangePasswordRequest>,
) -> AppResult<StatusCode> {
  let session = principal.require_session()?;
  audit
    .action("auth.password_change")
    .target("user", principal.user_id);
  validate_password(&body.new_password)?;
  let (stored,): (Option<String>,) =
    sqlx::query_as("SELECT password_hash FROM users WHERE id = $1")
      .bind(principal.user_id)
      .fetch_one(&state.db)
      .await?;
  let ok = match stored {
    Some(stored) => password::verify_async(body.current_password, stored).await,
    None => false,
  };
  if !ok {
    return Err(invalid_credentials());
  }
  let hash = password::hash_async(body.new_password).await?;
  let mut tx = state.db.begin().await?;
  sqlx::query("UPDATE users SET password_hash = $2, updated_at = now() WHERE id = $1")
    .bind(principal.user_id)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
  sqlx::query(
    "UPDATE sessions SET revoked_at = now(), revoked_reason = 'password_changed' \
     WHERE user_id = $1 AND id <> $2 AND revoked_at IS NULL",
  )
  .bind(principal.user_id)
  .bind(session)
  .execute(&mut *tx)
  .await?;
  tx.commit().await?;
  Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct TotpEnrollment {
  /// Base32 secret for manual entry.
  pub secret: String,
  /// `otpauth://` URI for a QR code.
  pub otpauth_url: String,
}

#[utoipa::path(post, path = "/api/v1/auth/totp/enroll", tag = "auth", security(("bearer" = [])),
  responses((status = 200, description = "Secret to confirm with /totp/verify", body = TotpEnrollment),
            (status = 409, description = "TOTP already enabled", body = crate::error::ErrorBody)))]
pub async fn totp_enroll(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
) -> AppResult<Json<TotpEnrollment>> {
  principal.require_session()?;
  audit
    .action("auth.totp_enroll")
    .target("user", principal.user_id);
  let secret = totp::base32_encode(&random_bytes::<20>());
  let updated = sqlx::query(
    "UPDATE users SET totp_secret = $2, totp_last_step = NULL, updated_at = now() WHERE id = $1 AND NOT totp_enabled",
  )
  .bind(principal.user_id)
  .bind(&secret)
  .execute(&state.db)
  .await?;
  if updated.rows_affected() == 0 {
    return Err(AppError::conflict(
      "TOTP is already enabled; disable it first",
    ));
  }
  Ok(Json(TotpEnrollment {
    otpauth_url: totp::otpauth_url("JFT Browser", &principal.email, &secret),
    secret,
  }))
}

#[derive(Deserialize, ToSchema)]
pub struct TotpCode {
  pub code: String,
}

#[utoipa::path(post, path = "/api/v1/auth/totp/verify", tag = "auth", security(("bearer" = [])), request_body = TotpCode,
  responses((status = 204, description = "TOTP enabled"), (status = 422, body = crate::error::ErrorBody)))]
pub async fn totp_verify(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiJson(body): ApiJson<TotpCode>,
) -> AppResult<StatusCode> {
  principal.require_session()?;
  audit
    .action("auth.totp_enable")
    .target("user", principal.user_id);
  let (secret, enabled): (Option<String>, bool) =
    sqlx::query_as("SELECT totp_secret, totp_enabled FROM users WHERE id = $1")
      .bind(principal.user_id)
      .fetch_one(&state.db)
      .await?;
  if enabled {
    return Err(AppError::conflict("TOTP is already enabled"));
  }
  let secret = secret
    .as_deref()
    .and_then(totp::base32_decode)
    .ok_or_else(|| AppError::validation("Start with /auth/totp/enroll"))?;
  let step = totp::verify(&secret, &body.code, now_secs(), None)
    .ok_or_else(|| AppError::validation("The code does not match"))?;
  sqlx::query(
    "UPDATE users SET totp_enabled = true, totp_last_step = $2, updated_at = now() WHERE id = $1",
  )
  .bind(principal.user_id)
  .bind(step as i64)
  .execute(&state.db)
  .await?;
  Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct TotpDisableRequest {
  pub password: String,
  pub code: String,
}

#[utoipa::path(post, path = "/api/v1/auth/totp/disable", tag = "auth", security(("bearer" = [])), request_body = TotpDisableRequest,
  responses((status = 204, description = "TOTP disabled"), (status = 401, body = crate::error::ErrorBody)))]
pub async fn totp_disable(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiJson(body): ApiJson<TotpDisableRequest>,
) -> AppResult<StatusCode> {
  principal.require_session()?;
  audit
    .action("auth.totp_disable")
    .target("user", principal.user_id);
  let (stored, secret, enabled, last): (Option<String>, Option<String>, bool, Option<i64>) =
    sqlx::query_as(
      "SELECT password_hash, totp_secret, totp_enabled, totp_last_step FROM users WHERE id = $1",
    )
    .bind(principal.user_id)
    .fetch_one(&state.db)
    .await?;
  if !enabled {
    return Err(AppError::conflict("TOTP is not enabled"));
  }
  let password_ok = match stored {
    Some(stored) => password::verify_async(body.password, stored).await,
    None => false,
  };
  let code_ok = secret
    .as_deref()
    .and_then(totp::base32_decode)
    .and_then(|s| totp::verify(&s, &body.code, now_secs(), last))
    .is_some();
  if !password_ok || !code_ok {
    return Err(AppError::Unauthorized {
      code: "invalid_credentials",
      message: "Password or code is wrong".to_string(),
    });
  }
  sqlx::query(
    "UPDATE users SET totp_enabled = false, totp_secret = NULL, totp_last_step = NULL, updated_at = now() WHERE id = $1",
  )
  .bind(principal.user_id)
  .execute(&state.db)
  .await?;
  Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct SessionInfo {
  pub id: Uuid,
  pub device_id: Option<Uuid>,
  pub auth_method: String,
  pub user_agent: Option<String>,
  pub ip: Option<String>,
  pub created_at: DateTime<Utc>,
  pub last_used_at: DateTime<Utc>,
  pub expires_at: DateTime<Utc>,
  #[sqlx(default)]
  pub current: bool,
}

pub async fn list_sessions_of(
  db: &sqlx::PgPool,
  user_id: Uuid,
  current: Option<Uuid>,
) -> AppResult<Vec<SessionInfo>> {
  let mut sessions: Vec<SessionInfo> = sqlx::query_as(
    "SELECT id, device_id, auth_method, user_agent, ip, created_at, last_used_at, expires_at FROM sessions \
     WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now() ORDER BY last_used_at DESC",
  )
  .bind(user_id)
  .fetch_all(db)
  .await?;
  for session in &mut sessions {
    session.current = Some(session.id) == current;
  }
  Ok(sessions)
}

#[utoipa::path(get, path = "/api/v1/auth/sessions", tag = "auth", security(("bearer" = [])),
  responses((status = 200, body = Vec<SessionInfo>)))]
pub async fn my_sessions(
  State(state): State<AppState>,
  principal: Principal,
) -> AppResult<Json<Vec<SessionInfo>>> {
  Ok(Json(
    list_sessions_of(&state.db, principal.user_id, principal.session_id).await?,
  ))
}

#[utoipa::path(delete, path = "/api/v1/auth/sessions/{session_id}", tag = "auth", security(("bearer" = [])),
  params(("session_id" = Uuid, Path)),
  responses((status = 204, description = "Revoked"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn revoke_my_session(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(session_id): ApiPath<Uuid>,
) -> AppResult<StatusCode> {
  principal.require_session()?;
  audit
    .action("auth.session_revoke")
    .target("session", session_id);
  let done = sqlx::query(
    "UPDATE sessions SET revoked_at = now(), revoked_reason = 'revoked_by_user' \
     WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
  )
  .bind(session_id)
  .bind(principal.user_id)
  .execute(&state.db)
  .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("session"));
  }
  Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OidcLoginParams {
  /// `json` answers with the URL instead of redirecting.
  pub format: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct OidcStart {
  pub authorization_url: String,
}

#[utoipa::path(get, path = "/api/v1/auth/oidc/login", tag = "auth", params(OidcLoginParams),
  responses((status = 303, description = "Redirect to the identity provider"),
            (status = 200, description = "With format=json", body = OidcStart),
            (status = 404, description = "OIDC is not configured", body = crate::error::ErrorBody)))]
pub async fn oidc_login(
  State(state): State<AppState>,
  Extension(ip): Extension<ClientIp>,
  ApiQuery(params): ApiQuery<OidcLoginParams>,
) -> AppResult<Response> {
  let client = state
    .oidc
    .as_ref()
    .ok_or_else(|| AppError::NotFound("OIDC sign-in is not configured".to_string()))?;
  limit_ip(
    &state,
    &ip,
    "oidc",
    state.config.public_rate_limit_per_minute,
    60,
  )?;
  let oidc_state = random_token::<32>();
  let nonce = random_token::<32>();
  let verifier = random_token::<48>();
  sqlx::query(
    "INSERT INTO oidc_states (state, code_verifier, nonce, expires_at) VALUES ($1, $2, $3, now() + interval '10 minutes')",
  )
  .bind(&oidc_state)
  .bind(&verifier)
  .bind(&nonce)
  .execute(&state.db)
  .await?;
  let url = client
    .authorization_url(&oidc_state, &nonce, &verifier)
    .await
    .map_err(|e| AppError::Unavailable(format!("identity provider unavailable: {e}")))?;
  if params.format.as_deref() == Some("json") {
    return Ok(
      Json(OidcStart {
        authorization_url: url,
      })
      .into_response(),
    );
  }
  Ok(Redirect::to(&url).into_response())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OidcCallbackParams {
  pub code: Option<String>,
  pub state: Option<String>,
  pub error: Option<String>,
  pub error_description: Option<String>,
}

#[utoipa::path(get, path = "/api/v1/auth/oidc/callback", tag = "auth", params(OidcCallbackParams),
  responses((status = 200, body = TokenResponse),
            (status = 400, body = crate::error::ErrorBody),
            (status = 403, description = "No account is linked to this identity", body = crate::error::ErrorBody)))]
pub async fn oidc_callback(
  State(state): State<AppState>,
  Extension(ip): Extension<ClientIp>,
  Extension(audit): Extension<Audit>,
  headers: HeaderMap,
  ApiQuery(params): ApiQuery<OidcCallbackParams>,
) -> AppResult<Json<TokenResponse>> {
  audit.action("auth.oidc_login");
  let client = state
    .oidc
    .as_ref()
    .ok_or_else(|| AppError::NotFound("OIDC sign-in is not configured".to_string()))?;
  limit_ip(
    &state,
    &ip,
    "oidc",
    state.config.public_rate_limit_per_minute,
    60,
  )?;
  if let Some(error) = params.error {
    return Err(AppError::BadRequest(format!(
      "identity provider error: {error} {}",
      params.error_description.unwrap_or_default()
    )));
  }
  let (Some(code), Some(oidc_state)) = (params.code, params.state) else {
    return Err(AppError::BadRequest(
      "code and state are required".to_string(),
    ));
  };
  let stored: Option<(String, String)> = sqlx::query_as(
    "DELETE FROM oidc_states WHERE state = $1 AND expires_at > now() RETURNING code_verifier, nonce",
  )
  .bind(&oidc_state)
  .fetch_optional(&state.db)
  .await?;
  let (verifier, nonce) =
    stored.ok_or_else(|| AppError::BadRequest("unknown or expired sign-in state".to_string()))?;
  let claims = client
    .exchange(&code, &verifier, &nonce)
    .await
    .map_err(|e| {
      tracing::warn!(error = %e, "OIDC code exchange failed");
      AppError::Unauthorized {
        code: "oidc_failed",
        message: "The identity provider did not confirm the sign-in".to_string(),
      }
    })?;
  let subject = format!("{}|{}", claims.iss, claims.sub);
  let mut user: Option<(Uuid, String, Option<Uuid>, bool)> =
    sqlx::query_as("SELECT id, email, org_id, is_active FROM users WHERE oidc_subject = $1")
      .bind(&subject)
      .fetch_optional(&state.db)
      .await?;
  if user.is_none()
    && client.config.link_by_email
    && claims.email_verified == Some(true)
    && let Some(email) = claims
      .email
      .as_deref()
      .and_then(|e| normalize_email(e).ok())
  {
    user = sqlx::query_as(
      "UPDATE users SET oidc_subject = $2, updated_at = now() WHERE lower(email) = $1 AND oidc_subject IS NULL \
       RETURNING id, email, org_id, is_active",
    )
    .bind(&email)
    .bind(&subject)
    .fetch_optional(&state.db)
    .await?;
  }
  let Some((user_id, email, org_id, active)) = user else {
    audit.details(serde_json::json!({ "subject": subject }));
    return Err(AppError::forbidden(
      "No account is linked to this identity; an administrator must create it first",
    ));
  };
  audit.actor(Some(user_id), None, &email, org_id);
  audit.target("user", user_id);
  if !active {
    return Err(AppError::Unauthorized {
      code: "account_disabled",
      message: "This account is disabled".to_string(),
    });
  }
  sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
    .bind(user_id)
    .execute(&state.db)
    .await?;
  state.metrics.login("success");
  Ok(Json(
    start_session(&state, user_id, None, "oidc", user_agent(&headers), &ip).await?,
  ))
}

/// Used by the user routes: revoke every live session of a user.
pub async fn revoke_all_sessions(
  conn: &mut sqlx::PgConnection,
  user_id: Uuid,
  reason: &str,
) -> Result<u64, sqlx::Error> {
  Ok(
    sqlx::query(
      "UPDATE sessions SET revoked_at = now(), revoked_reason = $2 WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .bind(reason)
    .execute(conn)
    .await?
    .rows_affected(),
  )
}

pub fn role_label(role: &RoleRef) -> String {
  role.label()
}
