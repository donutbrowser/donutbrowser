//! What the web admin panel reads beyond the resource endpoints: the dashboard
//! counts, organization policies (and their enforcement), the server status,
//! the JSON metrics snapshot and the effective settings.

mod common;

use common::{PASSWORD, TestServer, error_code};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use uuid::Uuid;

#[tokio::test]
async fn dashboard_counts_follow_scope_and_permissions() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (other_org, other_owner) = server.org_with_owner(&root).await;
  server
    .set_org_quota(&root, org, "storage_bytes", 10_000)
    .await;
  let (_, operator) = server.member(org, &owner, "operator").await;
  let (_, read_only) = server.member(org, &owner, "read_only").await;
  let (disabled, _) = server.member(org, &owner, "auditor").await;
  assert_eq!(
    server
      .patch(
        &format!("/api/v1/orgs/{org}/users/{disabled}"),
        &owner,
        json!({ "is_active": false }),
      )
      .await
      .0,
    StatusCode::OK
  );

  let mut profiles = vec![];
  for (name, bytes) in [("a", 100), ("b", 250)] {
    let (status, body) = server
      .post(
        &format!("/api/v1/orgs/{org}/profiles"),
        &owner,
        json!({ "name": name, "storage_bytes": bytes }),
      )
      .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    profiles.push(body["id"].as_str().unwrap().to_string());
  }
  server.create_profile(other_org, &other_owner, "x").await;
  let (status, _) = server
    .post(
      &format!("/api/v1/orgs/{org}/profiles/{}/launch", profiles[0]),
      &operator,
      json!({}),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  let (status, _) = server
    .post(
      &format!("/api/v1/orgs/{org}/devices"),
      &operator,
      json!({ "name": "laptop" }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  let (status, task) = server
    .post(
      &format!("/api/v1/orgs/{org}/tasks"),
      &operator,
      json!({ "name": "warm-up" }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  server
    .post(
      &format!(
        "/api/v1/orgs/{org}/tasks/{}/finish",
        task["id"].as_str().unwrap()
      ),
      &operator,
      json!({ "status": "failed" }),
    )
    .await;
  // One sync token issued, one refused (a super administrator has no organization).
  server
    .post("/api/v1/sync/token", &operator, json!({}))
    .await;

  // The owner sees their organization.
  let (status, body) = server.get("/api/v1/dashboard", &owner).await;
  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(body["scope"], "org");
  assert_eq!(body["org_id"], org.to_string());
  assert!(body["organizations"].is_null());
  // Owner, operator, read-only, disabled auditor.
  assert_eq!(body["users"]["total"], 4);
  assert_eq!(body["users"]["enabled"], 3);
  // Each of them signed in today (the auditor before being disabled).
  assert_eq!(body["users"]["active_24h"], 4);
  assert_eq!(body["profiles"]["total"], 2);
  assert_eq!(body["profiles"]["running"], 1);
  assert_eq!(body["storage"]["profile_bytes"], 350);
  assert_eq!(body["storage"]["limit_bytes"], 10_000);
  assert_eq!(body["devices"]["registered"], 1);
  assert_eq!(body["devices"]["connected"], 1);
  assert_eq!(body["devices"]["connected_window_secs"], 900);
  assert_eq!(body["tasks"]["running"], 0);
  assert_eq!(body["tasks"]["failed_24h"], 1);
  assert_eq!(body["sync"]["tokens_enabled"], true);
  assert_eq!(body["sync"]["tokens_issued_24h"], 1);
  assert_eq!(body["sync"]["token_errors_24h"], 0);
  // Backups are server-wide: not for an organization owner.
  assert!(body["backups"].is_null());

  // Read Only: profiles and storage only; the rest is null, not zero.
  let (_, limited) = server.get("/api/v1/dashboard", &read_only).await;
  assert_eq!(limited["profiles"]["total"], 2);
  for section in ["users", "devices", "sync", "backups", "organizations"] {
    assert!(limited[section].is_null(), "{section}: {limited}");
  }
  // Members cannot look at another organization.
  let (status, body) = server
    .get(&format!("/api/v1/dashboard?org_id={other_org}"), &owner)
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(error_code(&body), "forbidden");

  // The super administrator: the whole server, or one organization.
  let (status, all) = server.get("/api/v1/dashboard", &root).await;
  assert_eq!(status, StatusCode::OK, "{all}");
  assert_eq!(all["scope"], "server");
  assert_eq!(all["organizations"], 2);
  assert_eq!(all["profiles"]["total"], 3);
  // Two owners, three members and the super administrator.
  assert_eq!(all["users"]["total"], 6);
  assert_eq!(all["backups"]["count"], 0);
  assert!(all["storage"]["limit_bytes"].is_null());
  let (_, one) = server
    .get(&format!("/api/v1/dashboard?org_id={org}"), &root)
    .await;
  assert_eq!(one["scope"], "org");
  assert_eq!(one["profiles"]["total"], 2);
  let (status, _) = server
    .get(
      &format!("/api/v1/dashboard?org_id={}", Uuid::new_v4()),
      &root,
    )
    .await;
  assert_eq!(status, StatusCode::NOT_FOUND);
  let (_, after_refusal) = {
    server.post("/api/v1/sync/token", &root, json!({})).await;
    server.get("/api/v1/dashboard", &root).await
  };
  assert_eq!(after_refusal["sync"]["token_errors_24h"], 1);

  // Without a token there is nothing.
  let (status, _) = server
    .call(Method::GET, "/api/v1/dashboard", None, None)
    .await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn dashboard_counts_only_the_groups_a_member_reaches() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (status, group) = server
    .post(
      &format!("/api/v1/orgs/{org}/groups"),
      &owner,
      json!({ "name": "team-a" }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  let group = group["id"].as_str().unwrap().to_string();
  server
    .post(
      &format!("/api/v1/orgs/{org}/profiles"),
      &owner,
      json!({ "name": "in", "group_id": group, "storage_bytes": 7 }),
    )
    .await;
  server
    .post(
      &format!("/api/v1/orgs/{org}/profiles"),
      &owner,
      json!({ "name": "out", "storage_bytes": 5 }),
    )
    .await;
  let (member_id, _) = server.member(org, &owner, "read_only").await;
  server
    .put(
      &format!("/api/v1/orgs/{org}/users/{member_id}/groups"),
      &owner,
      json!({ "group_ids": [group] }),
    )
    .await;
  // Group limits are read when signing in, so sign in again.
  let (_, member) = {
    let (_, user) = server
      .get(&format!("/api/v1/orgs/{org}/users/{member_id}"), &owner)
      .await;
    (
      (),
      server
        .login(user["email"].as_str().unwrap(), PASSWORD)
        .await,
    )
  };
  let (_, body) = server.get("/api/v1/dashboard", &member).await;
  assert_eq!(body["profiles"]["total"], 1);
  assert_eq!(body["storage"]["profile_bytes"], 7);
}

#[tokio::test]
async fn policies_are_enforced_and_audited() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (admin_id, admin) = server.member(org, &owner, "admin").await;
  let (_, manager) = server.member(org, &owner, "manager").await;
  let policies = format!("/api/v1/orgs/{org}/policies");

  // Defaults: everything allowed, never set.
  let (status, body) = server.get(&policies, &manager).await;
  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(body["allow_profile_export"], true);
  assert_eq!(body["allow_api_keys"], true);
  assert_eq!(body["allow_sync"], true);
  assert!(body["allowed_browsers"].is_null());
  assert!(body["updated_at"].is_null());

  let strict = json!({
    "allow_profile_export": false, "allow_api_keys": false, "allow_sync": false,
    "allowed_browsers": ["wayfern", " chromium "], "max_session_hours": 2
  });
  // A manager lacks policies.manage; an administrator holds it.
  let (status, _) = server.put(&policies, &manager, strict.clone()).await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  let (status, body) = server.put(&policies, &admin, strict.clone()).await;
  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(body["allowed_browsers"], json!(["chromium", "wayfern"]));
  assert_eq!(body["updated_by"], admin_id.to_string());
  assert!(body["updated_at"].is_string());
  for bad in [
    json!({ "allow_profile_export": true, "allow_api_keys": true, "allow_sync": true, "allowed_browsers": [], "max_session_hours": null }),
    json!({ "allow_profile_export": true, "allow_api_keys": true, "allow_sync": true, "allowed_browsers": null, "max_session_hours": 0 }),
    json!({ "allow_profile_export": true, "allow_api_keys": true, "allow_sync": true, "allowed_browsers": null, "max_session_hours": null, "unknown": 1 }),
  ] {
    let (status, body) = server.put(&policies, &owner, bad).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
  }

  // Browsers.
  let profiles = format!("/api/v1/orgs/{org}/profiles");
  let (status, body) = server
    .post(
      &profiles,
      &manager,
      json!({ "name": "p", "browser": "camoufox" }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
  let (status, profile) = server
    .post(
      &profiles,
      &manager,
      json!({ "name": "p", "browser": "chromium" }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED, "{profile}");
  let profile = profile["id"].as_str().unwrap().to_string();
  let (status, _) = server
    .patch(
      &format!("{profiles}/{profile}"),
      &manager,
      json!({ "browser": "firefox" }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
  // Other edits still work.
  let (status, _) = server
    .patch(
      &format!("{profiles}/{profile}"),
      &manager,
      json!({ "notes": "ok" }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);

  // Export, API keys, sync tokens.
  let (status, body) = server
    .get(&format!("{profiles}/{profile}/export"), &manager)
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert!(
    body["error"]["message"]
      .as_str()
      .unwrap()
      .contains("policy")
  );
  let (status, _) = server
    .post(
      "/api/v1/api-keys",
      &manager,
      json!({ "name": "k", "permissions": ["profiles.view"] }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  let (status, _) = server.post("/api/v1/sync/token", &manager, json!({})).await;
  assert_eq!(status, StatusCode::FORBIDDEN);

  // Back to permissive: everything works again.
  let open = json!({
    "allow_profile_export": true, "allow_api_keys": true, "allow_sync": true,
    "allowed_browsers": null, "max_session_hours": null
  });
  assert_eq!(server.put(&policies, &owner, open).await.0, StatusCode::OK);
  assert_eq!(
    server
      .get(&format!("{profiles}/{profile}/export"), &manager)
      .await
      .0,
    StatusCode::OK
  );
  assert_eq!(
    server
      .post("/api/v1/sync/token", &manager, json!({}))
      .await
      .0,
    StatusCode::OK
  );

  // Every change is in the audit log, with what was set.
  let (_, log) = server
    .get(
      &format!("/api/v1/orgs/{org}/audit?action=policy.update&result=success"),
      &owner,
    )
    .await;
  assert_eq!(log["total"], 2);
  let (_, denied) = server
    .get(
      &format!("/api/v1/orgs/{org}/audit?action=policy.update&result=denied"),
      &owner,
    )
    .await;
  assert_eq!(denied["total"], 1);
  let last = &log["items"][0];
  assert_eq!(last["details"]["allow_sync"], true);
  assert_eq!(last["target_type"], "organization");
}

async fn sign_in(server: &TestServer, email: &str) -> Value {
  let (status, body) = server
    .call(
      Method::POST,
      "/api/v1/auth/login",
      None,
      Some(json!({ "email": email, "password": PASSWORD })),
    )
    .await;
  assert_eq!(status, StatusCode::OK, "{body}");
  body
}

#[tokio::test]
async fn session_lifetime_policy_shortens_new_sessions() {
  let server = TestServer::start_with(|config| {
    config.session_ttl = std::time::Duration::from_secs(30 * 24 * 3600);
  })
  .await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (_, me) = server.get("/api/v1/auth/me", &owner).await;
  let email = me["email"].as_str().unwrap().to_string();
  let session_left = |login: &Value| {
    let expires: chrono::DateTime<chrono::Utc> = login["session_expires_at"]
      .as_str()
      .unwrap()
      .parse()
      .unwrap();
    expires - chrono::Utc::now()
  };
  assert!(session_left(&sign_in(&server, &email).await) > chrono::Duration::days(29));
  server
    .put(
      &format!("/api/v1/orgs/{org}/policies"),
      &owner,
      json!({ "allow_profile_export": true, "allow_api_keys": true, "allow_sync": true,
              "allowed_browsers": null, "max_session_hours": 8 }),
    )
    .await;
  let left = session_left(&sign_in(&server, &email).await);
  assert!(left <= chrono::Duration::hours(8), "{left}");
  assert!(left > chrono::Duration::hours(7));
  // A Super Administrator belongs to no organization: no cap.
  let (_, root_me) = server.get("/api/v1/auth/me", &root).await;
  assert!(
    session_left(&sign_in(&server, root_me["email"].as_str().unwrap()).await)
      > chrono::Duration::days(29)
  );
}

#[tokio::test]
async fn system_views_are_for_super_administrators_and_hold_no_secrets() {
  // A stand-in for donut-sync's readiness endpoint.
  let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let probe_url = format!("http://{}", probe.local_addr().unwrap());
  tokio::spawn(async move {
    let app = axum::Router::new().route("/readyz", axum::routing::get(|| async { "ready" }));
    axum::serve(probe, app).await.unwrap();
  });
  let server = TestServer::start_with(|config| {
    config.sync_public_url = Some(probe_url.clone());
    config.metrics_token = Some("metrics-secret-value-123".to_string());
  })
  .await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  server.get("/api/v1/orgs", &root).await;
  server
    .call(
      Method::POST,
      "/api/v1/auth/login",
      None,
      Some(json!({ "email": "nobody@example.test", "password": "wrong-password" })),
    )
    .await;

  for path in [
    "/api/v1/system/status",
    "/api/v1/system/metrics",
    "/api/v1/system/settings",
  ] {
    let (status, body) = server.get(path, &owner).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    assert_eq!(error_code(&body), "forbidden");
  }

  let (status, body) = server.get("/api/v1/system/status", &root).await;
  assert_eq!(status, StatusCode::OK, "{body}");
  let component = |name: &str| {
    body["components"]
      .as_array()
      .unwrap()
      .iter()
      .find(|c| c["name"] == name)
      .cloned()
      .unwrap_or_else(|| panic!("no component {name}: {body}"))
  };
  assert_eq!(component("database")["status"], "ok");
  assert_eq!(component("migrations")["status"], "ok");
  assert_eq!(component("sync_tokens")["status"], "ok");
  assert_eq!(component("donut_sync")["status"], "ok");
  assert_eq!(component("oidc")["status"], "disabled");
  assert!(body["uptime_secs"].as_i64().unwrap() >= 0);

  let (status, metrics) = server.get("/api/v1/system/metrics", &root).await;
  assert_eq!(status, StatusCode::OK, "{metrics}");
  assert!(metrics["requests_total"].as_u64().unwrap() >= 5);
  // Two owner sign-ins and the super administrator's; one failure.
  assert!(metrics["logins"]["success"].as_u64().unwrap() >= 2);
  assert_eq!(metrics["logins"]["failure"], 1);
  assert!(metrics["client_errors_total"].as_u64().unwrap() >= 4);
  assert_eq!(metrics["db_pool"]["max"], 20);
  assert!(metrics["latency"]["count"].as_u64().unwrap() >= 5);
  assert!(metrics["latency"]["p95_upper_ms"].is_number());
  let routes = metrics["routes"].as_array().unwrap();
  assert!(
    routes
      .iter()
      .any(|r| r["route"] == "/api/v1/auth/login" && r["method"] == "POST")
  );

  let (status, settings) = server.get("/api/v1/system/settings", &root).await;
  assert_eq!(status, StatusCode::OK, "{settings}");
  assert_eq!(settings["sync"]["namespace_mode"], "team-scope");
  assert_eq!(settings["sync"]["backend_key_set"], true);
  assert_eq!(settings["metrics_token_set"], true);
  assert_eq!(settings["access_token_ttl_secs"], 900);
  assert!(settings["oidc"].is_null());
  let text = settings.to_string();
  for secret in [
    "metrics-secret-value-123",
    common::BACKEND_KEY,
    "test-token-secret",
    "PRIVATE KEY",
  ] {
    assert!(!text.contains(secret), "settings leak {secret}");
  }
}

#[tokio::test]
async fn unreachable_donut_sync_degrades_the_status() {
  // Bound and dropped: nothing listens there.
  let port = {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
  };
  let server = TestServer::start_with(|config| {
    config.sync_public_url = Some(format!("http://127.0.0.1:{port}"));
  })
  .await;
  let root = server.super_admin().await;
  let (_, body) = server.get("/api/v1/system/status", &root).await;
  assert_eq!(body["overall"], "degraded");
  let sync = body["components"]
    .as_array()
    .unwrap()
    .iter()
    .find(|c| c["name"] == "donut_sync")
    .unwrap();
  assert_eq!(sync["status"], "down");
  assert_eq!(sync["detail"], "connection failed");
}

#[tokio::test]
async fn new_endpoints_and_permission_are_published() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (_, spec) = server
    .call(Method::GET, "/api/v1/openapi.json", None, None)
    .await;
  let paths = spec["paths"].as_object().unwrap();
  for path in [
    "/api/v1/dashboard",
    "/api/v1/orgs/{org_id}/policies",
    "/api/v1/system/status",
    "/api/v1/system/metrics",
    "/api/v1/system/settings",
  ] {
    assert!(paths.contains_key(path), "OpenAPI lacks {path}");
  }
  assert!(paths["/api/v1/orgs/{org_id}/policies"]["put"].is_object());
  let (_, permissions) = server.get("/api/v1/permissions", &root).await;
  assert!(
    permissions
      .as_array()
      .unwrap()
      .contains(&json!("policies.manage"))
  );
  let (_, roles) = server.get("/api/v1/roles", &root).await;
  let holds = |key: &str| {
    roles
      .as_array()
      .unwrap()
      .iter()
      .find(|r| r["key"] == key)
      .unwrap()["permissions"]
      .as_array()
      .unwrap()
      .contains(&json!("policies.manage"))
  };
  assert!(holds("org_owner"));
  assert!(holds("admin"));
  assert!(!holds("manager"));
}
