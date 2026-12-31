use std::sync::Arc;

use super::*;
use crate::memory_store::MemoryStore;
use crate::test_service::{body, scoped, service};

fn seeded() -> Arc<MemoryStore> {
  let store = Arc::new(MemoryStore::default());
  for (key, size) in [
    ("profiles/p1/manifest.json", 10),
    ("profiles/p1/metadata.json", 5),
    ("profiles/p1/files/Default/Cookies", 100),
    ("profiles/p1/files/.objects/c1", 100),
    ("snapshots/profiles/p1/s1/snapshot.json", 1),
    ("snapshots/profiles/p1/s1/files/Default/Cookies", 80),
    ("snapshots/profiles/p1/s1/files/.objects/c0", 80),
    ("profiles/p2/manifest.json", 7),
    // Not a whole profile yet.
    ("profiles/p3/metadata.json", 7),
    ("proxies/x.json", 7),
    // Restore points of a profile that is gone.
    ("snapshots/profiles/p4/s1/files/a", 7),
  ] {
    store.set(&scoped(key), &"x".repeat(size));
  }
  store.set("users/other/profiles/p5/manifest.json", "x");
  store
}

#[tokio::test]
async fn each_file_counts_once_and_restore_points_count() {
  let sync = service(seeded());
  let answer = sync
    .stored_profiles("owner", Some(&HashMap::new()))
    .await
    .unwrap();
  let sizes: Vec<_> = answer["profiles"]
    .as_array()
    .unwrap()
    .iter()
    .map(|p| {
      (
        p["id"].as_str().unwrap(),
        p["bytes"].as_u64().unwrap(),
        p["storedBytes"].as_u64().unwrap(),
      )
    })
    .collect();
  assert_eq!(sizes, [("p1", 196, 376), ("p2", 7, 7)]);
}

#[tokio::test]
async fn a_profile_that_did_not_change_is_not_measured_again() {
  let store = seeded();
  let sync = service(store.clone());
  let first = sync
    .stored_profiles("owner", Some(&HashMap::new()))
    .await
    .unwrap();
  let known = known_manifests(&body(json!({ "known": first["profiles"] }))).unwrap();
  let again = sync.stored_profiles("owner", Some(&known)).await.unwrap();
  for profile in again["profiles"].as_array().unwrap() {
    assert!(profile["etag"].is_string());
    assert!(profile["bytes"].is_null());
  }
  let plain = sync.stored_profiles("owner", None).await.unwrap();
  assert_eq!(plain, again);
}

#[test]
fn a_wrong_list_of_known_profiles_is_refused() {
  assert!(known_manifests(&body(json!({}))).unwrap().is_empty());
  for bad in [json!(5), json!([5]), json!([{ "id": "p1" }]), json!({})] {
    let error = known_manifests(&body(json!({ "known": bad }))).unwrap_err();
    assert_eq!(error.status(), 400);
  }
}
