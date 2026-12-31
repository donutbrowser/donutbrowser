use super::*;
use crate::at_rest::Keyring;
use crate::memory_store::MemoryStore;
use crate::sealer::Sealer;
use crate::test_service::{body, owner, scoped, service};

const ORIGIN: &str = "https://sync.test";
const MARK: &str = "tombstones/profiles/p1.json";
const HOUR_MS: i64 = 3600 * 1000;

fn stored() -> Arc<MemoryStore> {
  let store = Arc::new(MemoryStore::versioned());
  for key in [
    "profiles/p1/files/Cookies",
    "profiles/p1/manifest.json",
    "profiles/p1/metadata.json",
    "profiles/p10/manifest.json",
    "snapshots/profiles/p1/s1/files/Cookies",
    "snapshots/profiles/p1/s1/snapshot.json",
    "snapshots/profiles/p10/s1/snapshot.json",
  ] {
    store.set(&scoped(key), "{}");
  }
  store
}

async fn erase(sync: &SyncService, root: &str) -> Result<Value, ApiError> {
  let request = json!({
    "prefix": root,
    "tombstoneKey": format!("tombstones/{}.json", root.trim_end_matches('/')),
  });
  sync.delete_prefix(&body(request), &owner()).await
}

async fn presign(sync: &SyncService, key: &str) -> Result<Value, ApiError> {
  sync
    .presign_upload(&body(json!({ "key": key })), &owner(), ORIGIN)
    .await
}

/// The keys under p1: its files and its restore points.
fn left(store: &MemoryStore) -> Vec<String> {
  store
    .keys()
    .into_iter()
    .filter(|key| ProfileRoot::of_key(key).is_some_and(|root| root.id == "p1"))
    .collect()
}

fn code(outcome: Result<Value, ApiError>) -> String {
  let error = outcome.unwrap_err();
  assert_eq!(error.status(), GONE);
  error.code().unwrap()
}

#[tokio::test]
async fn a_deletion_takes_the_restore_points_and_leaves_a_mark() {
  let store = stored();
  let sync = service(store.clone());
  let space = sync.index().space(&owner().prefix).await.unwrap();
  assert!(space.has_profile("p1"));
  let answer = erase(&sync, "profiles/p1/").await.unwrap();
  assert_eq!(
    answer,
    json!({ "deletedCount": 3, "tombstoneCreated": true })
  );
  assert!(left(&store).is_empty(), "{:?}", left(&store));
  assert!(store.get(&scoped(MARK)).unwrap().contains("deleted_at"));
  assert!(!space.has_profile("p1"));
  // Another profile whose id begins the same way.
  assert!(store.get(&scoped("profiles/p10/manifest.json")).is_some());
  let other = scoped("snapshots/profiles/p10/s1/snapshot.json");
  assert!(store.get(&other).is_some());
}

/// The files of a first upload can arrive after the deletion.
#[tokio::test]
async fn a_profile_with_nothing_stored_yet_is_marked_too() {
  let store = Arc::new(MemoryStore::default());
  let sync = service(store.clone());
  let answer = erase(&sync, "profiles/p1/").await.unwrap();
  assert_eq!(
    answer,
    json!({ "deletedCount": 0, "tombstoneCreated": true })
  );
  assert!(store.get(&scoped(MARK)).is_some());
}

#[tokio::test]
async fn every_write_of_a_deleted_profile_is_refused() {
  let store = stored();
  let sync = service(store.clone());
  erase(&sync, "profiles/p1/").await.unwrap();
  for key in ["profiles/p1/files/a", "profiles/p1/metadata.json"] {
    assert_eq!(code(presign(&sync, key).await), "PROFILE_DELETED");
  }
  let batch = body(json!({ "items": [
    { "key": "profiles/p10/files/a" },
    { "key": "profiles/p1/files/a" },
  ] }));
  let batch = sync.presign_upload_batch(&batch, &owner(), ORIGIN).await;
  assert_eq!(code(batch), "PROFILE_DELETED");
  let publish = body(json!({
    "profileRoot": "profiles/p1/",
    "manifestObject": "files/.objects/m1",
  }));
  let publish = sync.publish_profile(&publish, &owner()).await;
  assert_eq!(code(publish), "PROFILE_DELETED");
  let point = body(json!({ "profileRoot": "profiles/p1/", "id": "20260101T000000Z-abcd" }));
  let created = sync.create_snapshot(&point, &owner()).await;
  assert_eq!(code(created), "PROFILE_DELETED");
  let restored = sync.restore_snapshot_files(&point, &owner()).await;
  assert_eq!(code(restored), "PROFILE_DELETED");
  presign(&sync, "profiles/p10/files/a").await.unwrap();
  assert!(left(&store).is_empty());
}

#[tokio::test]
async fn a_profile_is_stored_again_once_its_mark_is_gone() {
  let store = stored();
  let sync = service(store.clone());
  erase(&sync, "profiles/p1/").await.unwrap();
  let answer = sync
    .delete(&body(json!({ "key": MARK })), &owner())
    .await
    .unwrap();
  assert_eq!(answer["deleted"], json!(true));
  presign(&sync, "profiles/p1/metadata.json").await.unwrap();
  store.set(&scoped("profiles/p1/metadata.json"), "{}");
  store.set(&scoped("profiles/p1/manifest.json"), "{}");
  // The records of the deletion are still there and take nothing.
  let report = sync.clear_due(time::now_ms() + 48 * HOUR_MS).await.unwrap();
  assert_eq!((report.records, report.removed), (2, 0));
  assert_eq!(left(&store).len(), 2);
}

/// Without the mark gone, every write that follows would be refused.
#[tokio::test]
async fn a_mark_that_stays_is_an_error() {
  let store = stored();
  let sync = service(store.clone());
  store.broken.lock().unwrap().insert(scoped(MARK));
  let outcome = sync.delete(&body(json!({ "key": MARK })), &owner()).await;
  assert_eq!(outcome.unwrap_err().status(), 500);
}

#[tokio::test]
async fn a_write_under_way_during_a_deletion_is_taken_back() {
  let store = stored();
  let sync = service(store.clone());
  let key = scoped("profiles/p1/files/late");
  // Allowed before the deletion, stored after it.
  sync.refuse_deleted([key.as_str()]).await.unwrap();
  erase(&sync, "profiles/p1/").await.unwrap();
  store.set(&key, "late");
  let refused = sync.keep_deleted([key.as_str()]).await.unwrap_err();
  assert_eq!(refused.status(), GONE);
  assert!(left(&store).is_empty());
}

#[tokio::test]
async fn an_answer_read_before_a_deletion_is_not_kept() {
  let marks = Marks::default();
  let seen = marks.known("m").unwrap_err();
  marks.set("m", true);
  marks.learn("m", false, seen);
  assert_eq!(marks.known("m"), Ok(true));
  marks.forget("m");
  let seen = marks.known("m").unwrap_err();
  marks.learn("m", false, seen);
  assert_eq!(marks.known("m"), Ok(false));
}

/// A device got a direct storage URL, the profile was deleted, and the upload
/// arrived. The sealer then rewrites the file, which gives it a new time.
#[tokio::test]
async fn a_late_direct_upload_is_removed_within_a_day() {
  let store = stored();
  let sync = service(store.clone());
  let key = scoped("profiles/p1/files/late");
  presign(&sync, "profiles/p1/files/late").await.unwrap();
  let keyring =
    Arc::new(Keyring::parse("k1:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap());
  let now = time::now_ms();
  crate::sealer::note_direct_uploads(store.as_ref(), std::slice::from_ref(&key), now)
    .await
    .unwrap();
  erase(&sync, "profiles/p1/").await.unwrap();
  store.set(&key, "plain");
  let sealer = Sealer::new(store.clone(), keyring).await.unwrap();
  let pass = sealer.pending_pass(now + HOUR_MS).await.unwrap();
  assert_eq!(pass.sealed, 1);
  assert_eq!(left(&store), std::slice::from_ref(&key));

  let early = sync.clear_due(now + HOUR_MS).await.unwrap();
  assert_eq!(early, PassReport::default());
  let first = sync.clear_due(now + 2 * HOUR_MS).await.unwrap();
  assert_eq!((first.records, first.removed), (1, 1));
  assert!(left(&store).is_empty());

  // An upload that such a URL started and that took hours.
  store.set(&key, "plain");
  let last = sync.clear_due(now + 24 * HOUR_MS).await.unwrap();
  assert_eq!((last.records, last.removed), (1, 1));
  assert!(left(&store).is_empty());
  let after = sync.clear_due(now + 48 * HOUR_MS).await.unwrap();
  assert_eq!(after, PassReport::default());
  assert!(!store.keys().iter().any(|key| key.starts_with(DUE)));
}

#[tokio::test]
async fn a_record_that_failed_is_tried_again() {
  let store = stored();
  let sync = service(store.clone());
  erase(&sync, "profiles/p1/").await.unwrap();
  let key = scoped("profiles/p1/files/late");
  store.set(&key, "plain");
  let mark = scoped(MARK);
  store.broken.lock().unwrap().insert(mark.clone());
  let later = time::now_ms() + 2 * HOUR_MS;
  assert_eq!(sync.clear_due(later).await.unwrap().failed, 1);
  assert_eq!(left(&store), [key]);
  store.broken.lock().unwrap().remove(&mark);
  assert_eq!(sync.clear_due(later).await.unwrap().removed, 1);
}

#[tokio::test]
async fn an_account_goes_with_everything_it_stored() {
  let store = stored();
  let lease = format!("{LEASE_ROOT}users/owner/profiles/p1/lease.json");
  for key in [
    "users/owner/proxies/x.json",
    "users/owner/tombstones/groups/g.json",
    "users/owner2/proxies/x.json",
    lease.as_str(),
  ] {
    store.set(key, "{}");
  }
  let sync = service(store.clone());
  let space = sync.index().space(&owner().prefix).await.unwrap();
  assert!(space.has_profile("p1"));
  let answer = sync.delete_account("owner").await.unwrap();
  assert_eq!(answer, json!({ "deletedObjects": 10 }));
  let rest = || -> Vec<String> {
    let mut keys = store.keys();
    keys.retain(|key| !key.starts_with(DUE));
    keys
  };
  assert_eq!(rest(), ["users/owner2/proxies/x.json"]);
  let space = sync.index().space(&owner().prefix).await.unwrap();
  assert!(!space.has_profile("p1"));

  // A device that was still signed in.
  store.set("users/owner/proxies/x.json", "{}");
  let report = sync.clear_due(time::now_ms() + 2 * HOUR_MS).await.unwrap();
  assert_eq!(report.removed, 1);
  assert_eq!(rest(), ["users/owner2/proxies/x.json"]);
}

#[tokio::test]
async fn only_the_namespace_of_one_account_is_ever_cleared() {
  let store = stored();
  let sync = service(store.clone());
  let before = store.keys();
  for space in [
    "",
    "users/",
    "users//",
    "users/a",
    "users/a/b/",
    "profiles/p1/",
  ] {
    assert!(sync.remove_space(space).await.is_err(), "{space:?}");
  }
  assert_eq!(store.keys(), before);
}
