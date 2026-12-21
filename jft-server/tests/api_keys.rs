//! API keys: scope, expiry, revocation, last use, and per-key/user rate limits.

mod common;

use common::{TestServer, error_code};
use reqwest::{Method, StatusCode};
use serde_json::json;

#[tokio::test]
async fn keys_are_scoped_shown_once_and_revocable() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let profiles = format!("/api/v1/orgs/{org}/profiles");

  let (status, created) = server
    .post(
      "/api/v1/api-keys",
      &owner,
      json!({ "name": "ci", "permissions": ["profiles.view"], "expires_in_days": 30 }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED, "{created}");
  let key = created["key"].as_str().unwrap().to_string();
  assert!(key.starts_with("jft_"));
  let key_id = created["api_key"]["id"].as_str().unwrap().to_string();

  // Only the hash is stored.
  let (stored,): (String,) = sqlx::query_as("SELECT secret_hash FROM api_keys WHERE id = $1::uuid")
    .bind(&key_id)
    .fetch_one(&server.db)
    .await
    .unwrap();
  assert_ne!(stored, key);
  assert_eq!(stored, jft_server::util::sha256_hex(key.as_bytes()));
  let (_, listed) = server.get("/api/v1/api-keys", &owner).await;
  assert!(
    listed.to_string().find(&key).is_none(),
    "the key is never listed"
  );

  // Within scope: allowed, by bearer or X-API-Key.
  assert_eq!(server.get(&profiles, &key).await.0, StatusCode::OK);
  let response = server
    .http
    .get(format!("{}{profiles}", server.url))
    .header("X-API-Key", &key)
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::OK);
  // Outside scope: refused, though the owner holds the permission.
  let (status, body) = server.create_profile(org, &key, "nope").await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert!(
    body["error"]["message"]
      .as_str()
      .unwrap()
      .contains("profiles.create")
  );
  // A key cannot mint keys or change account security.
  let (status, _) = server
    .post(
      "/api/v1/api-keys",
      &key,
      json!({ "name": "x", "permissions": [] }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  let (status, _) = server
    .post("/api/v1/auth/totp/enroll", &key, json!({}))
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);

  // Last use is recorded.
  tokio::time::sleep(std::time::Duration::from_millis(300)).await;
  let (_, listed) = server.get("/api/v1/api-keys", &owner).await;
  assert!(listed[0]["last_used_at"].is_string());

  // Revoked: refused.
  assert_eq!(
    server
      .delete(&format!("/api/v1/api-keys/{key_id}"), &owner)
      .await
      .0,
    StatusCode::NO_CONTENT
  );
  let (status, body) = server.get(&profiles, &key).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(error_code(&body), "unauthorized");

  // A tampered key is refused.
  let mut forged = key.clone();
  forged.pop();
  forged.push('A');
  assert_eq!(
    server.get(&profiles, &forged).await.0,
    StatusCode::UNAUTHORIZED
  );
}

#[tokio::test]
async fn keys_cannot_exceed_their_owner_and_expire() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (operator_id, operator) = server.member(org, &owner, "operator").await;
  let (status, _) = server
    .post(
      "/api/v1/api-keys",
      &operator,
      json!({ "name": "x", "permissions": ["profiles.create"] }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  let (status, _) = server
    .post("/api/v1/api-keys", &operator, json!({ "name": "x", "permissions": ["profiles.view"], "expires_at": "2001-01-01T00:00:00Z" }))
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

  let (_, created) = server
    .post(
      "/api/v1/api-keys",
      &operator,
      json!({ "name": "short", "permissions": ["profiles.view", "profiles.launch"] }),
    )
    .await;
  let key = created["key"].as_str().unwrap().to_string();
  let profiles = format!("/api/v1/orgs/{org}/profiles");
  assert_eq!(server.get(&profiles, &key).await.0, StatusCode::OK);

  // The owner losing a permission takes it from the key at once.
  let (status, _) = server
    .patch(
      &format!("/api/v1/orgs/{org}/users/{operator_id}"),
      &owner,
      json!({ "role": "auditor" }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  let (_, me) = server.get("/api/v1/auth/me", &key).await;
  assert_eq!(me["permissions"], json!(["profiles.view"]));

  // Expired: refused.
  sqlx::query("UPDATE api_keys SET expires_at = now() - interval '1 second' WHERE id = $1::uuid")
    .bind(created["api_key"]["id"].as_str().unwrap())
    .execute(&server.db)
    .await
    .unwrap();
  assert_eq!(
    server.get(&profiles, &key).await.0,
    StatusCode::UNAUTHORIZED
  );

  // An administrator can revoke the organization's keys.
  let (_, created) = server
    .post(
      "/api/v1/api-keys",
      &operator,
      json!({ "name": "other", "permissions": ["profiles.view"] }),
    )
    .await;
  let other = created["key"].as_str().unwrap().to_string();
  let (_, org_keys) = server
    .get(&format!("/api/v1/orgs/{org}/api-keys"), &owner)
    .await;
  assert_eq!(org_keys.as_array().unwrap().len(), 2);
  let id = created["api_key"]["id"].as_str().unwrap();
  assert_eq!(
    server
      .delete(&format!("/api/v1/orgs/{org}/api-keys/{id}"), &owner)
      .await
      .0,
    StatusCode::NO_CONTENT
  );
  assert_eq!(
    server.get(&profiles, &other).await.0,
    StatusCode::UNAUTHORIZED
  );
}

#[tokio::test]
async fn hourly_request_quota_answers_429_with_retry_after() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (user, member) = server.member(org, &owner, "read_only").await;
  let (status, _) = server
    .put(
      &format!("/api/v1/orgs/{org}/quotas"),
      &owner,
      json!({ "scope": "user", "scope_id": user, "kind": "api_requests_per_hour", "limit": 3 }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  for _ in 0..3 {
    assert_eq!(
      server.get("/api/v1/auth/me", &member).await.0,
      StatusCode::OK
    );
  }
  let (status, headers, body) = server
    .call_full(Method::GET, "/api/v1/auth/me", Some(&member), None)
    .await;
  assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
  assert_eq!(error_code(&body), "rate_limited");
  let retry: u64 = headers["retry-after"].to_str().unwrap().parse().unwrap();
  assert!((1..=3600).contains(&retry));
  // Others are not affected.
  assert_eq!(
    server.get("/api/v1/auth/me", &owner).await.0,
    StatusCode::OK
  );

  // Organization-wide limit (set by the super administrator) covers every member.
  server
    .set_org_quota(&root, org, "api_requests_per_hour", 2)
    .await;
  let (status, _) = server.get("/api/v1/auth/me", &owner).await;
  assert_eq!(status, StatusCode::OK);
  let (status, _) = server.get("/api/v1/auth/me", &owner).await;
  assert_eq!(status, StatusCode::OK);
  let (status, _) = server.get("/api/v1/auth/me", &owner).await;
  assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn default_limit_applies_per_key() {
  let server = TestServer::start_with(|c| c.default_rate_limit_per_hour = 5).await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  let (_, created) = server
    .post(
      "/api/v1/api-keys",
      &owner,
      json!({ "name": "k", "permissions": ["profiles.view"] }),
    )
    .await;
  let key = created["key"].as_str().unwrap().to_string();
  let mut statuses = vec![];
  for _ in 0..6 {
    statuses.push(server.get("/api/v1/auth/me", &key).await.0);
  }
  // The owner's two calls above plus the key's calls share the user's budget of 5.
  assert!(
    statuses.contains(&StatusCode::TOO_MANY_REQUESTS),
    "{statuses:?}"
  );
}
