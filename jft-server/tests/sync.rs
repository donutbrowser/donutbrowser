//! Sync tokens and the donut-sync backend contract (team scope, profile usage).

mod common;

use common::{BACKEND_KEY, SYNC_PUBLIC_KEY, TestServer, error_code};
use jft_server::config::SyncNamespaceMode;
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use reqwest::StatusCode;
use serde_json::{Value, json};

fn decode(token: &str) -> Value {
  let key = DecodingKey::from_rsa_pem(SYNC_PUBLIC_KEY.as_bytes()).unwrap();
  let mut validation = Validation::new(Algorithm::RS256);
  validation.validate_aud = false;
  jsonwebtoken::decode::<Value>(token, &key, &validation)
    .unwrap()
    .claims
}

async fn team_scope(server: &TestServer, key: &str, user: &str) -> (StatusCode, String) {
  let response = server
    .http
    .post(format!("{}/api/auth/internal/team-scope", server.url))
    .header("x-internal-key", key)
    .json(&json!({ "userId": user }))
    .send()
    .await
    .unwrap();
  (response.status(), response.text().await.unwrap())
}

#[tokio::test]
async fn sync_tokens_match_donut_sync_jwt_mode() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  server.set_org_quota(&root, org, "profiles", 25).await;
  let (user, member) = server.member(org, &owner, "operator").await;

  let (status, body) = server
    .post("/api/v1/sync/token", &member, json!({ "ttl_seconds": 600 }))
    .await;
  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(body["mode"], "team-scope");
  assert_eq!(body["team_role"], "launcher");
  assert_eq!(body["namespace"], format!("users/{org}/"));
  assert_eq!(body["sync_url"], "https://sync.example.test");
  let claims = decode(body["token"].as_str().unwrap());
  assert_eq!(claims["scope"], "sync");
  assert_eq!(claims["sub"], user.to_string());
  // The token names the member's own namespace; donut-sync moves them into the
  // organization's after asking the team scope.
  assert_eq!(claims["prefix"], format!("users/{user}/"));
  assert_eq!(claims["profileLimit"], 25);
  let lifetime = claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap();
  assert_eq!(lifetime, 600);
  // TTL is capped.
  let (_, capped) = server
    .post(
      "/api/v1/sync/token",
      &member,
      json!({ "ttl_seconds": 999_999 }),
    )
    .await;
  let claims = decode(capped["token"].as_str().unwrap());
  assert_eq!(
    claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(),
    7200
  );
  let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM sync_tokens WHERE user_id = $1")
    .bind(user)
    .fetch_one(&server.db)
    .await
    .unwrap();
  assert_eq!(count, 2);

  // A super administrator has no organization namespace.
  assert_eq!(
    server.post("/api/v1/sync/token", &root, json!({})).await.0,
    StatusCode::FORBIDDEN
  );
}

#[tokio::test]
async fn team_scope_contract() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  server.set_org_quota(&root, org, "profiles", 40).await;
  let (_, me) = server.get("/api/v1/auth/me", &owner).await;
  let owner_id = me["id"].as_str().unwrap().to_string();
  let (admin, _) = server.member(org, &owner, "admin").await;
  let (manager, _) = server.member(org, &owner, "manager").await;
  let (operator, _) = server.member(org, &owner, "operator").await;
  let (reader, _) = server.member(org, &owner, "read_only").await;

  let (status, _) = team_scope(&server, "wrong-key", &owner_id).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);

  let scope = |text: String| serde_json::from_str::<Value>(&text).unwrap();
  let (status, text) = team_scope(&server, BACKEND_KEY, &owner_id).await;
  assert_eq!(status, StatusCode::OK);
  let owner_scope = scope(text);
  assert_eq!(owner_scope["ownerId"], org.to_string());
  assert_eq!(owner_scope["teamId"], org.to_string());
  assert_eq!(owner_scope["role"], "owner");
  assert_eq!(owner_scope["teamProfileLimit"], 40);
  assert_eq!(owner_scope["groupIds"], Value::Null);
  assert_eq!(
    scope(team_scope(&server, BACKEND_KEY, &admin.to_string()).await.1)["role"],
    "admin"
  );
  assert_eq!(
    scope(
      team_scope(&server, BACKEND_KEY, &manager.to_string())
        .await
        .1
    )["role"],
    "member"
  );
  assert_eq!(
    scope(
      team_scope(&server, BACKEND_KEY, &operator.to_string())
        .await
        .1
    )["role"],
    "launcher"
  );
  // Without profiles.launch nothing is reachable.
  let reader_scope = scope(
    team_scope(&server, BACKEND_KEY, &reader.to_string())
      .await
      .1,
  );
  assert_eq!(reader_scope["role"], "launcher");
  assert_eq!(reader_scope["groupIds"], json!([]));

  // Group limits are expressed with the desktop's group ids.
  let groups = format!("/api/v1/orgs/{org}/groups");
  let (_, g1) = server
    .post(
      &groups,
      &owner,
      json!({ "name": "one", "external_id": "desk-group-1" }),
    )
    .await;
  server
    .put(
      &format!("/api/v1/orgs/{org}/users/{manager}/groups"),
      &owner,
      json!({ "group_ids": [g1["id"]] }),
    )
    .await;
  assert_eq!(
    scope(
      team_scope(&server, BACKEND_KEY, &manager.to_string())
        .await
        .1
    )["groupIds"],
    json!(["desk-group-1"])
  );

  // Disabled, unknown and non-UUID users: an empty body, as donut-sync expects for "no team".
  server
    .patch(
      &format!("/api/v1/orgs/{org}/users/{operator}"),
      &owner,
      json!({ "is_active": false }),
    )
    .await;
  for user in [
    operator.to_string(),
    uuid::Uuid::new_v4().to_string(),
    "not-a-uuid".to_string(),
  ] {
    let (status, text) = team_scope(&server, BACKEND_KEY, &user).await;
    assert_eq!((status, text.as_str()), (StatusCode::OK, ""), "{user}");
  }

  // Profile usage reports land on the organization.
  let response = server
    .http
    .post(format!("{}/api/auth/internal/profile-usage", server.url))
    .header("x-internal-key", BACKEND_KEY)
    .json(&json!({ "userId": org.to_string(), "count": 17 }))
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::OK);
  let (_, organization) = server.get(&format!("/api/v1/orgs/{org}"), &owner).await;
  assert_eq!(organization["synced_profile_count"], 17);
}

#[tokio::test]
async fn internal_endpoints_are_off_without_a_backend_key() {
  let server = TestServer::start_with(|c| c.sync_backend_key = None).await;
  let (status, _) = team_scope(&server, "anything", "x").await;
  assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn token_mode_names_the_org_namespace_and_needs_edit_rights() {
  let server = TestServer::start_with(|c| c.sync_namespace_mode = SyncNamespaceMode::Token).await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (_, operator) = server.member(org, &owner, "operator").await;
  let (status, body) = server
    .post("/api/v1/sync/token", &operator, json!({}))
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(error_code(&body), "forbidden");
  let (status, body) = server.post("/api/v1/sync/token", &owner, json!({})).await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(body["mode"], "token");
  let claims = decode(body["token"].as_str().unwrap());
  assert_eq!(claims["prefix"], format!("users/{org}/"));
  assert_eq!(claims["profileLimit"], 0);
}

#[tokio::test]
async fn sync_tokens_are_off_without_a_signing_key() {
  let server = TestServer::start_with(|c| c.sync_private_key_pem = None).await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  assert_eq!(
    server.post("/api/v1/sync/token", &owner, json!({})).await.0,
    StatusCode::NOT_FOUND
  );
}
