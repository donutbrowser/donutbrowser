use super::*;
use crate::auth::TeamRole;
use crate::memory_store::MemoryStore;
use crate::store::Store;
use crate::test_service::{body, member, owner, scoped, service};

fn live(path: &str) -> String {
  scoped(&format!("profiles/p1/{path}"))
}

fn seeded() -> Arc<MemoryStore> {
  let store = Arc::new(MemoryStore::default());
  store.set(&live("manifest.json"), "old");
  store.set(&live("files/Cookies"), "old cookies");
  store.set(&live("files/gone"), "x");
  store.set(&live("files/.objects/c1"), "new cookies");
  store.insert(
    &live("files/.objects/m1"),
    b"new".to_vec(),
    vec![("updated-at".to_string(), "42".to_string())],
    Some("text/plain".to_string()),
  );
  store
}

fn request() -> Value {
  json!({
    "profileRoot": "profiles/p1/",
    "manifestObject": "files/.objects/m1",
    "contentType": "application/json",
    "copies": [{ "from": "files/.objects/c1", "to": "files/Cookies" }],
    "deletes": ["files/gone"],
  })
}

fn with(name: &str, value: Value) -> Value {
  let mut out = request();
  out[name] = value;
  out
}

async fn etag(store: &MemoryStore) -> String {
  let head = store.head_object(&live("manifest.json")).await.unwrap();
  head.etag.unwrap()
}

#[tokio::test]
async fn a_profile_switches_to_its_new_files() {
  let store = seeded();
  let sync = service(store.clone());
  let space = sync.index().space(&owner().prefix).await.unwrap();
  let expected = etag(&store).await;
  let launcher = member(TeamRole::Launcher, None);
  let answer = sync
    .publish_profile(&body(with("expected", json!(expected))), &launcher)
    .await
    .unwrap();
  assert_eq!(answer["etag"], json!(etag(&store).await));
  assert!(answer["lastModified"].is_string());
  assert_eq!(
    (&answer["copied"], &answer["failed"]),
    (&json!(1), &json!(0))
  );
  let manifest = store.raw(&live("manifest.json")).unwrap();
  assert_eq!(manifest.body, b"new");
  assert_eq!(manifest.content_type.as_deref(), Some("application/json"));
  assert_eq!(store.get(&live("files/Cookies")).unwrap(), "new cookies");
  assert!(store.get(&live("files/gone")).is_none());
  assert!(store.get(&live("files/.objects/m1")).is_none());
  assert!(store.get(&live("files/.objects/c1")).is_some());
  let changes = space.all();
  assert_eq!(changes.seq, 1);
  assert_eq!(
    changes.items[0].entry.as_ref().unwrap().updated_at,
    Some(42)
  );
}

#[tokio::test]
async fn a_manifest_that_changed_is_not_replaced() {
  let store = seeded();
  let sync = service(store.clone());
  let current = etag(&store).await;
  for expected in [json!("\"other\""), json!(null)] {
    let error = sync
      .publish_profile(&body(with("expected", expected)), &owner())
      .await
      .unwrap_err();
    assert_eq!(error.status(), 409);
    assert_eq!(
      error.body(),
      json!({ "code": "MANIFEST_CHANGED", "etag": current })
    );
  }
  assert_eq!(store.get(&live("files/Cookies")).unwrap(), "old cookies");

  store.remove(&live("manifest.json"));
  let error = sync
    .publish_profile(&body(with("expected", json!(current))), &owner())
    .await
    .unwrap_err();
  assert_eq!(
    error.body(),
    json!({ "code": "MANIFEST_CHANGED", "etag": null })
  );
  sync
    .publish_profile(&body(with("expected", json!(null))), &owner())
    .await
    .unwrap();
}

#[tokio::test]
async fn of_two_devices_with_the_same_manifest_one_wins() {
  let store = seeded();
  store.set(&live("files/.objects/m2"), "newer");
  let sync = service(store.clone());
  let first = with("expected", json!(etag(&store).await));
  let mut second = first.clone();
  second["manifestObject"] = json!("files/.objects/m2");
  let (first, second, ctx) = (body(first), body(second), owner());
  let (a, b) = tokio::join!(
    sync.publish_profile(&first, &ctx),
    sync.publish_profile(&second, &ctx)
  );
  assert_eq!(
    [a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(),
    1,
    "{a:?} {b:?}"
  );
}

#[tokio::test]
async fn a_failed_copy_does_not_undo_the_switch() {
  let store = seeded();
  store.broken.lock().unwrap().insert(live("files/Cookies"));
  let sync = service(store.clone());
  let copies = json!([
    { "from": "files/.objects/c1", "to": "files/Cookies" },
    { "from": "files/.objects/none", "to": "files/None" },
    { "from": "files/.objects/c1", "to": "files/Copy" },
  ]);
  let answer = sync
    .publish_profile(&body(with("copies", copies)), &owner())
    .await
    .unwrap();
  assert_eq!(
    (&answer["copied"], &answer["failed"]),
    (&json!(1), &json!(2))
  );
  assert_eq!(store.get(&live("manifest.json")).unwrap(), "new");
}

#[tokio::test]
async fn paths_stay_inside_the_profiles_files() {
  let store = seeded();
  let sync = service(store.clone());
  let before = store.keys();
  for path in [
    "manifest.json",
    "files",
    "files/",
    "files//a",
    "files/a/",
    "files/../manifest.json",
    "files/./a",
    "/files/a",
    "../p2/files/a",
  ] {
    for bad in [
      with("manifestObject", json!(path)),
      with("copies", json!([{ "from": path, "to": "files/a" }])),
      with("copies", json!([{ "from": "files/a", "to": path }])),
      with("deletes", json!([path])),
    ] {
      let error = sync
        .publish_profile(&body(bad.clone()), &owner())
        .await
        .unwrap_err();
      assert_eq!(error.status(), 400, "{bad}");
    }
  }
  for bad in [
    with("profileRoot", json!("profiles/../")),
    with("profileRoot", json!("profiles/p1")),
    with("profileRoot", json!("proxies/p1/")),
    with("expected", json!(5)),
    with("deletes", json!(vec!["files/a"; MAX_DELETES + 1])),
    with("manifestObject", json!("files/.objects/none")),
  ] {
    let error = sync
      .publish_profile(&body(bad), &owner())
      .await
      .unwrap_err();
    assert_eq!(error.status(), 400);
  }
  let limited = member(TeamRole::Member, Some(&["g1"]));
  let error = sync
    .publish_profile(&body(request()), &limited)
    .await
    .unwrap_err();
  assert_eq!(error.code().as_deref(), Some("TEAM_GROUP_ACCESS_DENIED"));
  assert_eq!(store.keys(), before);
}
