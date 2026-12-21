//! Role checks: each built-in role is refused what it does not hold, custom
//! roles cannot escalate, and organizations are isolated.

mod common;

use common::{PASSWORD, TestServer, error_code};
use reqwest::StatusCode;
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn each_builtin_role_is_denied_what_it_lacks() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (status, profile) = server.create_profile(org, &owner, "seed").await;
  assert_eq!(status, StatusCode::CREATED);
  let profile = profile["id"].as_str().unwrap().to_string();

  let (_, admin) = server.member(org, &owner, "admin").await;
  let (_, manager) = server.member(org, &owner, "manager").await;
  let (_, operator) = server.member(org, &owner, "operator").await;
  let (_, auditor) = server.member(org, &owner, "auditor").await;
  let (_, read_only) = server.member(org, &owner, "read_only").await;

  let profiles = format!("/api/v1/orgs/{org}/profiles");
  let one = format!("{profiles}/{profile}");
  let users = format!("/api/v1/orgs/{org}/users");
  let roles = format!("/api/v1/orgs/{org}/roles");
  let audit = format!("/api/v1/orgs/{org}/audit");

  // Read Only: view only.
  assert_eq!(server.get(&profiles, &read_only).await.0, StatusCode::OK);
  assert_eq!(
    server.create_profile(org, &read_only, "x").await.0,
    StatusCode::FORBIDDEN
  );
  assert_eq!(
    server
      .patch(&one, &read_only, json!({ "name": "y" }))
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  assert_eq!(
    server
      .post(&format!("{one}/launch"), &read_only, json!({}))
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  assert_eq!(
    server.get(&audit, &read_only).await.0,
    StatusCode::FORBIDDEN
  );

  // Auditor: reads the log, changes nothing.
  assert_eq!(server.get(&audit, &auditor).await.0, StatusCode::OK);
  assert_eq!(server.delete(&one, &auditor).await.0, StatusCode::FORBIDDEN);
  let (status, body) = server
    .post(
      &users,
      &auditor,
      json!({ "email": "z@example.test", "password": PASSWORD, "role": "read_only" }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(error_code(&body), "forbidden");

  // Operator: runs profiles, cannot create, edit or delete them.
  assert_eq!(
    server.create_profile(org, &operator, "x").await.0,
    StatusCode::FORBIDDEN
  );
  assert_eq!(
    server.delete(&one, &operator).await.0,
    StatusCode::FORBIDDEN
  );
  assert_eq!(
    server.get(&format!("{one}/export"), &operator).await.0,
    StatusCode::FORBIDDEN
  );
  let (status, launch) = server
    .post(&format!("{one}/launch"), &operator, json!({}))
    .await;
  assert_eq!(status, StatusCode::CREATED, "{launch}");
  assert_eq!(
    server
      .post(&format!("{one}/stop"), &operator, json!({}))
      .await
      .0,
    StatusCode::OK
  );
  assert_eq!(
    server
      .post(
        &format!("/api/v1/orgs/{org}/groups"),
        &operator,
        json!({ "name": "g" })
      )
      .await
      .0,
    StatusCode::FORBIDDEN
  );

  // Manager: profiles, groups and network, but not users, roles or the log.
  assert_eq!(
    server.create_profile(org, &manager, "m").await.0,
    StatusCode::CREATED
  );
  assert_eq!(
    server.get(&format!("{one}/export"), &manager).await.0,
    StatusCode::OK
  );
  assert_eq!(
    server
      .post(
        &format!("/api/v1/orgs/{org}/network-connections"),
        &manager,
        json!({ "name": "p", "kind": "socks5", "host": "10.0.0.1", "port": 1080 })
      )
      .await
      .0,
    StatusCode::CREATED
  );
  assert_eq!(
    server
      .post(
        &users,
        &manager,
        json!({ "email": "m2@example.test", "password": PASSWORD, "role": "read_only" })
      )
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  assert_eq!(server.get(&audit, &manager).await.0, StatusCode::FORBIDDEN);
  assert_eq!(
    server
      .post(&roles, &manager, json!({ "name": "r", "permissions": [] }))
      .await
      .0,
    StatusCode::FORBIDDEN
  );

  // Administrator: manages users, but not roles, and cannot hand out the owner role.
  assert_eq!(
    server
      .post(
        &users,
        &admin,
        json!({ "email": "op@example.test", "password": PASSWORD, "role": "operator" })
      )
      .await
      .0,
    StatusCode::CREATED
  );
  assert_eq!(
    server
      .post(&roles, &admin, json!({ "name": "r", "permissions": [] }))
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  let (status, body) = server
    .post(
      &users,
      &admin,
      json!({ "email": "own2@example.test", "password": PASSWORD, "role": "org_owner" }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert!(
    body["error"]["message"]
      .as_str()
      .unwrap()
      .contains("roles.manage")
  );

  // Nobody in an organization reaches server-wide operations.
  for token in [&owner, &admin] {
    assert_eq!(
      server.get("/api/v1/backups", token).await.0,
      StatusCode::FORBIDDEN
    );
    assert_eq!(
      server.get("/api/v1/audit", token).await.0,
      StatusCode::FORBIDDEN
    );
    assert_eq!(
      server
        .put(
          &format!("/api/v1/orgs/{org}/quotas"),
          token,
          json!({ "scope": "org", "kind": "profiles", "limit": 999 })
        )
        .await
        .0,
      StatusCode::FORBIDDEN
    );
  }
}

#[tokio::test]
async fn custom_roles_cannot_escalate() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let roles = format!("/api/v1/orgs/{org}/roles");

  // Server-wide permissions never belong in an organization role.
  let (status, body) = server
    .post(
      &roles,
      &owner,
      json!({ "name": "srv", "permissions": ["server.manage"] }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
  let (status, _) = server
    .post(
      &roles,
      &owner,
      json!({ "name": "bad", "permissions": ["profiles.fly"] }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

  // A delegated administrator: may manage users and roles, cannot delete profiles.
  let (status, delegate_role) = server
    .post(
      &roles,
      &owner,
      json!({ "name": "delegate", "permissions": ["users.manage", "roles.manage", "profiles.view", "profiles.create"] }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED, "{delegate_role}");
  let email = format!("delegate-{}@example.test", Uuid::new_v4().simple());
  let (status, delegate) = server
    .post(
      &format!("/api/v1/orgs/{org}/users"),
      &owner,
      json!({ "email": email, "password": PASSWORD, "custom_role_id": delegate_role["id"] }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED, "{delegate}");
  let delegate_token = server.login(&email, PASSWORD).await;
  let (_, me) = server.get("/api/v1/auth/me", &delegate_token).await;
  assert_eq!(me["role"], "custom:delegate");

  // It cannot define a role with more than it holds...
  let (status, body) = server
    .post(
      &roles,
      &delegate_token,
      json!({ "name": "wider", "permissions": ["profiles.view", "profiles.delete"] }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert!(
    body["error"]["message"]
      .as_str()
      .unwrap()
      .contains("profiles.delete")
  );
  // ...nor widen its own role...
  let (status, _) = server
    .patch(
      &format!("{roles}/{}", delegate_role["id"].as_str().unwrap()),
      &delegate_token,
      json!({ "name": "delegate", "permissions": ["users.manage", "roles.manage", "profiles.view", "profiles.create", "profiles.delete"] }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  // ...nor give a built-in role that holds more...
  let (status, _) = server
    .post(
      &format!("/api/v1/orgs/{org}/users"),
      &delegate_token,
      json!({ "email": "mgr@example.test", "password": PASSWORD, "role": "manager" }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  // ...nor manage someone who holds more.
  let (manager_id, _) = server.member(org, &owner, "manager").await;
  let (status, _) = server
    .patch(
      &format!("/api/v1/orgs/{org}/users/{manager_id}"),
      &delegate_token,
      json!({ "role": "read_only" }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  // ...nor change its own role.
  let my_id = me["id"].as_str().unwrap();
  let (status, _) = server
    .patch(
      &format!("/api/v1/orgs/{org}/users/{my_id}"),
      &delegate_token,
      json!({ "role": "read_only" }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);

  // Within its own permissions it works.
  let (status, narrow) = server
    .post(
      &roles,
      &delegate_token,
      json!({ "name": "viewer", "permissions": ["profiles.view"] }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  let (status, _) = server
    .post(
      &format!("/api/v1/orgs/{org}/users"),
      &delegate_token,
      json!({ "email": "viewer@example.test", "password": PASSWORD, "custom_role_id": narrow["id"] }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  // A role still assigned cannot be deleted.
  let (status, _) = server
    .delete(
      &format!("{roles}/{}", narrow["id"].as_str().unwrap()),
      &delegate_token,
    )
    .await;
  assert_eq!(status, StatusCode::CONFLICT);

  // Permissions are read live: narrowing the role takes effect on the next request.
  let (status, _) = server
    .patch(
      &format!("{roles}/{}", delegate_role["id"].as_str().unwrap()),
      &owner,
      json!({ "name": "delegate", "permissions": ["profiles.view"] }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(
    server.create_profile(org, &delegate_token, "p").await.0,
    StatusCode::FORBIDDEN
  );
}

#[tokio::test]
async fn organizations_are_isolated() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org_a, owner_a) = server.org_with_owner(&root).await;
  let (org_b, owner_b) = server.org_with_owner(&root).await;
  let (_, profile) = server.create_profile(org_a, &owner_a, "secret").await;
  let profile = profile["id"].as_str().unwrap();
  assert_eq!(
    server
      .get(&format!("/api/v1/orgs/{org_a}/profiles"), &owner_b)
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  assert_eq!(
    server
      .get(
        &format!("/api/v1/orgs/{org_a}/profiles/{profile}"),
        &owner_b
      )
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  // Asking through one's own organization does not reach another's records.
  assert_eq!(
    server
      .get(
        &format!("/api/v1/orgs/{org_b}/profiles/{profile}"),
        &owner_b
      )
      .await
      .0,
    StatusCode::NOT_FOUND
  );
  let (_, list) = server.get("/api/v1/orgs", &owner_b).await;
  assert_eq!(list["total"], 1);
  let (_, list) = server.get("/api/v1/orgs", &root).await;
  assert_eq!(list["total"], 2);
  // The super administrator reaches both, and can create without being a member.
  assert_eq!(
    server
      .get(&format!("/api/v1/orgs/{org_a}/profiles/{profile}"), &root)
      .await
      .0,
    StatusCode::OK
  );
  let (status, created) = server.create_profile(org_b, &root, "by-root").await;
  assert_eq!(status, StatusCode::CREATED, "{created}");
  assert_eq!(created["owner_id"], serde_json::Value::Null);
}

#[tokio::test]
async fn group_limited_members_see_only_their_groups() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let groups = format!("/api/v1/orgs/{org}/groups");
  let (_, g1) = server
    .post(
      &groups,
      &owner,
      json!({ "name": "one", "external_id": "g1" }),
    )
    .await;
  let (_, g2) = server
    .post(
      &groups,
      &owner,
      json!({ "name": "two", "external_id": "g2" }),
    )
    .await;
  let profiles = format!("/api/v1/orgs/{org}/profiles");
  let (_, p1) = server
    .post(
      &profiles,
      &owner,
      json!({ "name": "in-one", "group_id": g1["id"] }),
    )
    .await;
  let (_, p2) = server
    .post(
      &profiles,
      &owner,
      json!({ "name": "in-two", "group_id": g2["id"] }),
    )
    .await;
  let (manager, manager_token) = server.member(org, &owner, "manager").await;
  let (status, _) = server
    .put(
      &format!("/api/v1/orgs/{org}/users/{manager}/groups"),
      &owner,
      json!({ "group_ids": [g1["id"]] }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);

  let (_, list) = server.get(&profiles, &manager_token).await;
  assert_eq!(list["total"], 1);
  assert_eq!(list["items"][0]["id"], p1["id"]);
  let p2_path = format!("{profiles}/{}", p2["id"].as_str().unwrap());
  assert_eq!(
    server.get(&p2_path, &manager_token).await.0,
    StatusCode::NOT_FOUND
  );
  assert_eq!(
    server
      .post(&format!("{p2_path}/launch"), &manager_token, json!({}))
      .await
      .0,
    StatusCode::NOT_FOUND
  );
  let (status, _) = server
    .post(&profiles, &manager_token, json!({ "name": "nogroup" }))
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  let (status, _) = server
    .post(
      &profiles,
      &manager_token,
      json!({ "name": "ok", "group_id": g1["id"] }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  let (_, visible) = server.get(&groups, &manager_token).await;
  assert_eq!(visible.as_array().unwrap().len(), 1);
}
