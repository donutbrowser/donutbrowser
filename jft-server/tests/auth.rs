//! Sign-in, TOTP, refresh rotation, revocation and sign-in limits.

mod common;

use common::{PASSWORD, TestServer, error_code};
use jft_server::auth::totp;
use reqwest::{Method, StatusCode};
use serde_json::json;

fn now() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .unwrap()
    .as_secs()
}

async fn login_raw(
  server: &TestServer,
  email: &str,
  password: &str,
  code: Option<&str>,
) -> (StatusCode, serde_json::Value) {
  server
    .call(
      Method::POST,
      "/api/v1/auth/login",
      None,
      Some(json!({ "email": email, "password": password, "totp_code": code })),
    )
    .await
}

#[tokio::test]
async fn login_me_and_wrong_password() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (status, me) = server.get("/api/v1/auth/me", &owner).await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(me["role"], "org_owner");
  assert_eq!(me["org_id"], org.to_string());
  assert!(
    me["permissions"]
      .as_array()
      .unwrap()
      .iter()
      .any(|p| p == "users.manage")
  );
  assert!(
    !me["permissions"]
      .as_array()
      .unwrap()
      .iter()
      .any(|p| p == "server.manage")
  );

  let email = me["email"].as_str().unwrap().to_string();
  let (status, body) = login_raw(&server, &email, "wrong password!!", None).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(error_code(&body), "invalid_credentials");
  let (status, body) = login_raw(&server, "nobody@example.test", PASSWORD, None).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(error_code(&body), "invalid_credentials");
  assert!(body["error"]["request_id"].is_string());

  let (status, _) = server
    .call(Method::GET, "/api/v1/auth/me", None, None)
    .await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  let (status, _) = server
    .call(
      Method::GET,
      "/api/v1/auth/me",
      Some("garbage.token.here"),
      None,
    )
    .await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn totp_enroll_verify_login_and_replay() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  let (_, me) = server.get("/api/v1/auth/me", &owner).await;
  let email = me["email"].as_str().unwrap().to_string();

  let (status, enrollment) = server
    .post("/api/v1/auth/totp/enroll", &owner, json!({}))
    .await;
  assert_eq!(status, StatusCode::OK, "{enrollment}");
  assert!(
    enrollment["otpauth_url"]
      .as_str()
      .unwrap()
      .starts_with("otpauth://totp/")
  );
  let secret = totp::base32_decode(enrollment["secret"].as_str().unwrap()).unwrap();

  let (status, _) = server
    .post(
      "/api/v1/auth/totp/verify",
      &owner,
      json!({ "code": "000000" }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
  let code = totp::code_at_step(&secret, totp::current_step(now()), 6);
  let (status, body) = server
    .post("/api/v1/auth/totp/verify", &owner, json!({ "code": code }))
    .await;
  assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

  let (status, body) = login_raw(&server, &email, PASSWORD, None).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(error_code(&body), "totp_required");
  // The code used to enable TOTP is spent.
  let (status, body) = login_raw(&server, &email, PASSWORD, Some(&code)).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(error_code(&body), "invalid_totp");
  // The next step's code is accepted once.
  let next = totp::code_at_step(&secret, totp::current_step(now()) + 1, 6);
  let (status, body) = login_raw(&server, &email, PASSWORD, Some(&next)).await;
  assert_eq!(status, StatusCode::OK, "{body}");
  let token = body["access_token"].as_str().unwrap().to_string();
  let (_, sessions) = server.get("/api/v1/auth/sessions", &token).await;
  assert!(
    sessions
      .as_array()
      .unwrap()
      .iter()
      .any(|s| s["auth_method"] == "password+totp" && s["current"] == true)
  );
  let (status, body) = login_raw(&server, &email, PASSWORD, Some(&next)).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(error_code(&body), "invalid_totp");

  // Disabling needs the password and a fresh code.
  let (status, _) = server
    .post(
      "/api/v1/auth/totp/disable",
      &token,
      json!({ "password": "nope", "code": next }),
    )
    .await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn refresh_rotates_and_reuse_revokes_the_session() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  let (_, me) = server.get("/api/v1/auth/me", &owner).await;
  let (_, tokens) = login_raw(&server, me["email"].as_str().unwrap(), PASSWORD, None).await;
  let first_refresh = tokens["refresh_token"].as_str().unwrap().to_string();

  let (status, rotated) = server
    .call(
      Method::POST,
      "/api/v1/auth/refresh",
      None,
      Some(json!({ "refresh_token": first_refresh })),
    )
    .await;
  assert_eq!(status, StatusCode::OK, "{rotated}");
  assert_ne!(rotated["refresh_token"], first_refresh.as_str());
  let access = rotated["access_token"].as_str().unwrap().to_string();
  assert_eq!(
    server.get("/api/v1/auth/me", &access).await.0,
    StatusCode::OK
  );

  // Replaying the old refresh token ends the session for everyone holding it.
  let (status, _) = server
    .call(
      Method::POST,
      "/api/v1/auth/refresh",
      None,
      Some(json!({ "refresh_token": first_refresh })),
    )
    .await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(
    server.get("/api/v1/auth/me", &access).await.0,
    StatusCode::UNAUTHORIZED
  );
  let (status, _) = server
    .call(
      Method::POST,
      "/api/v1/auth/refresh",
      None,
      Some(json!({ "refresh_token": rotated["refresh_token"] })),
    )
    .await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_and_admin_forced_revocation() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (user, member) = server.member(org, &owner, "manager").await;
  assert_eq!(
    server.get("/api/v1/auth/me", &member).await.0,
    StatusCode::OK
  );

  let (status, body) = server
    .post(
      &format!("/api/v1/orgs/{org}/users/{user}/revoke-sessions"),
      &owner,
      json!({}),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(body["revoked_sessions"], 1);
  assert_eq!(
    server.get("/api/v1/auth/me", &member).await.0,
    StatusCode::UNAUTHORIZED
  );

  // Disabling a user ends their sessions and blocks sign-in.
  let (_, member_again) = server.member(org, &owner, "operator").await;
  let (_, me) = server.get("/api/v1/auth/me", &member_again).await;
  let id = me["id"].as_str().unwrap();
  let (status, _) = server
    .patch(
      &format!("/api/v1/orgs/{org}/users/{id}"),
      &owner,
      json!({ "is_active": false }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(
    server.get("/api/v1/auth/me", &member_again).await.0,
    StatusCode::UNAUTHORIZED
  );
  let (status, body) = login_raw(&server, me["email"].as_str().unwrap(), PASSWORD, None).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(error_code(&body), "account_disabled");

  let (status, _) = server.post("/api/v1/auth/logout", &owner, json!({})).await;
  assert_eq!(status, StatusCode::NO_CONTENT);
  assert_eq!(
    server.get("/api/v1/auth/me", &owner).await.0,
    StatusCode::UNAUTHORIZED
  );
}

#[tokio::test]
async fn password_change_revokes_other_sessions() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  let (_, me) = server.get("/api/v1/auth/me", &owner).await;
  let email = me["email"].as_str().unwrap().to_string();
  let other = server.login(&email, PASSWORD).await;
  let (status, _) = server
    .post(
      "/api/v1/auth/password",
      &owner,
      json!({ "current_password": PASSWORD, "new_password": "short" }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
  let (status, _) = server
    .post(
      "/api/v1/auth/password",
      &owner,
      json!({ "current_password": PASSWORD, "new_password": "a much better passphrase" }),
    )
    .await;
  assert_eq!(status, StatusCode::NO_CONTENT);
  assert_eq!(
    server.get("/api/v1/auth/me", &owner).await.0,
    StatusCode::OK
  );
  assert_eq!(
    server.get("/api/v1/auth/me", &other).await.0,
    StatusCode::UNAUTHORIZED
  );
  server.login(&email, "a much better passphrase").await;
}

#[tokio::test]
async fn sign_in_is_rate_limited_per_address_and_locks_after_failures() {
  let server = TestServer::start_with(|c| c.login_rate_limit_per_15min = 3).await;
  for _ in 0..3 {
    let (status, _) = login_raw(&server, "x@example.test", "wrong password!!", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
  }
  let (status, headers, body) = server
    .call_full(
      Method::POST,
      "/api/v1/auth/login",
      None,
      Some(json!({ "email": "x@example.test", "password": "whatever-whatever" })),
    )
    .await;
  assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
  assert_eq!(error_code(&body), "rate_limited");
  let retry: u64 = headers["retry-after"].to_str().unwrap().parse().unwrap();
  assert!((1..=900).contains(&retry));

  // Account lock: ten wrong passwords lock the account for 15 minutes.
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  let (_, me) = server.get("/api/v1/auth/me", &owner).await;
  let email = me["email"].as_str().unwrap().to_string();
  for _ in 0..10 {
    assert_eq!(
      login_raw(&server, &email, "wrong password!!", None).await.0,
      StatusCode::UNAUTHORIZED
    );
  }
  let (status, body) = login_raw(&server, &email, PASSWORD, None).await;
  assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
}

#[tokio::test]
async fn no_public_sign_up_and_super_admin_only_creates_orgs() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  let (status, body) = server
    .post(
      "/api/v1/orgs",
      &owner,
      json!({ "name": "x", "slug": "x-org" }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  let (status, _) = server
    .call(
      Method::POST,
      "/api/v1/orgs",
      None,
      Some(json!({ "name": "x", "slug": "x-org" })),
    )
    .await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  // There is no registration route.
  let (status, body) = server
    .call(
      Method::POST,
      "/api/v1/auth/register",
      None,
      Some(json!({ "email": "a@b.test" })),
    )
    .await;
  assert_eq!(status, StatusCode::NOT_FOUND);
  assert_eq!(error_code(&body), "not_found");
}
