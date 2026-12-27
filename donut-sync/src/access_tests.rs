use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::auth::TeamRole;
use crate::memory_store::MemoryStore;
use crate::test_service::{body, member, scoped, service};

const ORIGIN: &str = "http://sync.test";

/// `p1` and `teams/t1/profiles/p1` in group g1, `p2` in g2, `old` without a
/// group id, and one of each shared item.
async fn filled() -> Arc<SyncService> {
  let store = Arc::new(MemoryStore::default());
  let service = service(store.clone());
  let groups = [("p1", "g1"), ("p2", "g2"), ("teams", "g1")];
  for (name, group) in groups {
    let root = match name {
      "teams" => "teams/t1/profiles/p1/".to_string(),
      id => format!("profiles/{id}/"),
    };
    let group = [("group-id".to_string(), group.to_string())];
    put(&service, &format!("{root}metadata.json"), &group).await;
    for path in ["manifest.json", "files/Default/Cookies"] {
      put(&service, &format!("{root}{path}"), &[]).await;
    }
  }
  for key in [
    "profiles/old/metadata.json",
    "groups/g1.json",
    "groups/g2.json",
    "proxies/x.json",
  ] {
    put(&service, key, &[]).await;
  }
  service
}

async fn put(service: &SyncService, key: &str, metadata: &[(String, String)]) {
  service
    .store()
    .put_object(&scoped(key), b"{}".to_vec(), "application/json", metadata)
    .await
    .unwrap();
}

fn with_rules(rules: Value) -> UserContext {
  UserContext {
    rules: Rules::parse(Some(&rules)),
    ..member(TeamRole::Member, None)
  }
}

fn right_of(result: Result<Value, ApiError>) -> String {
  let error = result.expect_err("the request was not refused");
  assert_eq!(error.status(), 403, "{}", error.describe());
  assert_eq!(error.code().as_deref(), Some("TEAM_RIGHT_DENIED"));
  error.body()["right"].as_str().unwrap().to_string()
}

async fn upload(
  service: &SyncService,
  ctx: &UserContext,
  key: &str,
  group: Option<&str>,
) -> Result<Value, ApiError> {
  let metadata = group.map(|group| json!({ "group-id": group }));
  service
    .presign_upload(
      &body(json!({ "key": key, "metadata": metadata })),
      ctx,
      ORIGIN,
    )
    .await
}

async fn erase(service: &SyncService, ctx: &UserContext, root: &str) -> Result<Value, ApiError> {
  service
    .delete_prefix(
      &body(json!({
        "prefix": root,
        "tombstoneKey": format!("tombstones/{}.json", root.trim_end_matches('/')),
      })),
      ctx,
    )
    .await
}

async fn keys_listed(service: &SyncService, ctx: &UserContext) -> Vec<String> {
  let listed = service
    .list(&body(json!({ "prefix": "" })), ctx)
    .await
    .unwrap();
  listed["objects"]
    .as_array()
    .unwrap()
    .iter()
    .map(|object| object["key"].as_str().unwrap().to_string())
    .collect()
}

#[tokio::test]
async fn a_profile_a_member_may_not_see_is_not_listed_or_served() {
  let service = filled().await;
  let ctx = with_rules(json!([
    { "scope": "team", "deny": ["see"] },
    { "scope": "profile", "id": "p2", "allow": ["see"] },
  ]));
  let listed = keys_listed(&service, &ctx).await;
  assert_eq!(
    listed,
    [
      "profiles/p2/files/Default/Cookies",
      "profiles/p2/manifest.json",
      "profiles/p2/metadata.json",
      "proxies/x.json",
    ]
  );
  let state = service.state(&body(json!({})), &ctx).await.unwrap();
  let known: Vec<&str> = state["objects"]
    .as_array()
    .unwrap()
    .iter()
    .map(|object| object["key"].as_str().unwrap())
    .collect();
  assert!(known.contains(&"profiles/p2/manifest.json"), "{known:?}");
  assert!(!known.iter().any(|key| key.contains("/p1/")), "{known:?}");
  for key in ["profiles/p1/metadata.json", "groups/g1.json"] {
    let request = body(json!({ "key": key }));
    assert_eq!(right_of(service.stat(&request, &ctx).await), "see");
    let served = service.presign_download(&request, &ctx, ORIGIN).await;
    assert_eq!(right_of(served), "see");
  }
  // A device asks whether a profile is there before it adds it.
  let new = service
    .stat(&body(json!({ "key": "profiles/new/metadata.json" })), &ctx)
    .await
    .unwrap();
  assert_eq!(new["exists"], json!(false));
}

#[tokio::test]
async fn a_member_who_may_not_start_a_profile_gets_no_files_and_no_lease() {
  let service = filled().await;
  let ctx = with_rules(json!([{ "scope": "group", "id": "g1", "deny": ["start"] }]));
  let file = |id: &str| body(json!({ "key": format!("profiles/{id}/files/Default/Cookies") }));
  let served = service.presign_download(&file("p1"), &ctx, ORIGIN).await;
  assert_eq!(right_of(served), "start");
  service
    .presign_download(&file("p2"), &ctx, ORIGIN)
    .await
    .unwrap();
  service
    .stat(&body(json!({ "key": "profiles/p1/manifest.json" })), &ctx)
    .await
    .unwrap();
  let lease = |id: &str| {
    body(json!({ "profileRoot": format!("profiles/{id}/"), "deviceId": "d", "ttlSeconds": 120 }))
  };
  assert_eq!(
    right_of(service.acquire_lease(&lease("p1"), &ctx).await),
    "start"
  );
  service.acquire_lease(&lease("p2"), &ctx).await.unwrap();
  for key in ["profiles/p1/manifest.json", "profiles/p1/files/a"] {
    assert_eq!(right_of(upload(&service, &ctx, key, None).await), "start");
  }
}

#[tokio::test]
async fn settings_need_edit_and_a_new_profile_needs_create() {
  let service = filled().await;
  let ctx = with_rules(json!([
    { "scope": "team", "deny": ["edit", "create"] },
    { "scope": "group", "id": "g2", "allow": ["edit", "create"] },
  ]));
  let p1 = "profiles/p1/metadata.json";
  assert_eq!(
    right_of(upload(&service, &ctx, p1, Some("g1")).await),
    "edit"
  );
  let p2 = "profiles/p2/metadata.json";
  upload(&service, &ctx, p2, Some("g2")).await.unwrap();
  // Without the group's id nobody could tell which rules apply after it.
  assert_eq!(right_of(upload(&service, &ctx, p2, None).await), "edit");
  let new = "profiles/new/metadata.json";
  assert_eq!(
    right_of(upload(&service, &ctx, new, Some("g1")).await),
    "create"
  );
  upload(&service, &ctx, new, Some("g2")).await.unwrap();
  // The session's files are not settings.
  upload(&service, &ctx, "profiles/p1/files/a", None)
    .await
    .unwrap();
  for (key, right) in [("proxies/x.json", "edit"), ("proxies/y.json", "create")] {
    assert_eq!(right_of(upload(&service, &ctx, key, None).await), right);
  }
  upload(&service, &ctx, "groups/g2.json", None)
    .await
    .unwrap();
  let restore_point = body(json!({ "profileRoot": "profiles/p1/" }));
  assert_eq!(
    right_of(service.create_snapshot(&restore_point, &ctx).await),
    "edit"
  );
}

#[tokio::test]
async fn a_move_to_another_group_is_no_way_to_a_right() {
  let service = filled().await;
  let ctx = with_rules(json!([{ "scope": "group", "id": "g1", "deny": ["delete"] }]));
  let p1 = "profiles/p1/metadata.json";
  assert_eq!(
    right_of(upload(&service, &ctx, p1, Some("g2")).await),
    "edit"
  );
  upload(&service, &ctx, "profiles/p2/metadata.json", Some("g1"))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_delete_needs_the_right_however_it_is_asked_for() {
  let service = filled().await;
  let ctx = with_rules(json!([{ "scope": "group", "id": "g1", "deny": ["delete"] }]));
  assert_eq!(
    right_of(erase(&service, &ctx, "profiles/p1/").await),
    "delete"
  );
  let one = |key: &str| body(json!({ "key": key }));
  for key in [
    "profiles/p1/manifest.json",
    "profiles/p1/metadata.json",
    "groups/g1.json",
  ] {
    assert_eq!(
      right_of(service.delete(&one(key), &ctx).await),
      "delete",
      "{key}"
    );
  }
  for prefix in ["", "profiles/", "profiles/p", "teams/"] {
    let all = service
      .delete_prefix(&body(json!({ "prefix": prefix })), &ctx)
      .await;
    assert_eq!(right_of(all), "delete", "{prefix:?}");
  }
  // A tombstone deletes the profile on every device.
  let marked = upload(&service, &ctx, "tombstones/profiles/p1.json", None).await;
  assert_eq!(right_of(marked), "delete");
  let beside = service
    .delete_prefix(
      &body(json!({ "prefix": "profiles/p2/", "tombstoneKey": "tombstones/profiles/p1.json" })),
      &ctx,
    )
    .await;
  assert_eq!(right_of(beside), "delete");

  // The app deletes a profile under both roots, whichever holds it.
  erase(&service, &ctx, "profiles/p2/").await.unwrap();
  let team = service
    .delete_prefix(
      &body(json!({
        "prefix": "teams/t1/profiles/p2/",
        "tombstoneKey": "teams/t1/tombstones/profiles/p2.json",
      })),
      &ctx,
    )
    .await
    .unwrap();
  assert_eq!(team["deletedCount"], json!(0));
  assert_eq!(team["tombstoneCreated"], json!(false));
}

#[tokio::test]
async fn a_profile_added_a_moment_ago_is_not_taken_for_a_missing_one() {
  let service = filled().await;
  let ctx = with_rules(json!([{ "scope": "group", "id": "g1", "deny": ["delete"] }]));
  let request = body(json!({ "key": "profiles/late/metadata.json" }));
  service.stat(&request, &ctx).await.unwrap();
  let group = [("group-id".to_string(), "g1".to_string())];
  put(&service, "profiles/late/metadata.json", &group).await;
  assert_eq!(
    right_of(erase(&service, &ctx, "profiles/late/").await),
    "delete"
  );
}

#[tokio::test]
async fn a_profile_whose_group_is_unknown_gets_the_strictest_rule() {
  let service = filled().await;
  let ctx = with_rules(json!([{ "scope": "group", "id": "g1", "deny": ["delete"] }]));
  assert_eq!(
    right_of(erase(&service, &ctx, "profiles/old/").await),
    "delete"
  );
}

#[tokio::test]
async fn rules_and_groups_hold_together() {
  let service = filled().await;
  let ctx = UserContext {
    group_ids: Some(vec!["g1".to_string()]),
    ..with_rules(json!([{ "scope": "profile", "id": "p2", "allow": ["see", "edit"] }]))
  };
  let error = service
    .stat(&body(json!({ "key": "profiles/p2/metadata.json" })), &ctx)
    .await
    .unwrap_err();
  assert_eq!(error.code().as_deref(), Some("TEAM_GROUP_ACCESS_DENIED"));
}

#[tokio::test]
async fn the_backend_asks_by_profile_id() {
  let service = filled().await;
  let ctx = with_rules(json!([
    { "scope": "group", "id": "g1", "deny": ["start"] },
  ]));
  let may = async |ctx: &UserContext, id: &str| {
    service
      .may(ctx, Some("t1"), id, Right::Start)
      .await
      .unwrap()
  };
  assert!(!may(&ctx, "p1").await);
  assert!(may(&ctx, "p2").await);
  assert!(!may(&ctx, "elsewhere").await, "its group is not known");
  assert!(may(&member(TeamRole::Member, None), "p1").await);
}

#[test]
fn a_cursor_is_unknown_after_the_rules_change() {
  let cursor = |rules| crate::sync::state::cursor(&with_rules(rules), "i", 1);
  assert_eq!(cursor(json!([])), "i.1");
  let one = cursor(json!([{ "scope": "team", "deny": ["see"] }]));
  assert_ne!(one, "i.1");
  assert_ne!(one, cursor(json!([{ "scope": "team", "deny": ["start"] }])));
}
