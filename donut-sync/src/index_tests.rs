use std::sync::atomic::Ordering;

use super::*;
use crate::memory_store::MemoryStore;
use crate::test_service::{PREFIX, scoped};

fn index_on(store: &Arc<MemoryStore>) -> Arc<Index> {
  Arc::new(Index::new(store.clone(), Arc::default()))
}

fn put(store: &MemoryStore, key: &str, body: &str, updated_at: &str) {
  store.insert(
    &scoped(key),
    body.as_bytes().to_vec(),
    vec![("updated-at".to_string(), updated_at.to_string())],
    None,
  );
}

fn seeded() -> Arc<MemoryStore> {
  let store = Arc::new(MemoryStore::default());
  for key in [
    "profiles/p1/manifest.json",
    "profiles/p1/metadata.json",
    "profiles/p2/metadata.json",
    "proxies/a.json",
    "extensions/e.json",
    "teams/t1/profiles/p3/manifest.json",
    "teams/t1/vpns/v.json",
  ] {
    put(&store, key, "1", "7");
  }
  for key in [
    "profiles/p1/files/Default/Cookies",
    "extensions/e/file/x.crx",
    "tombstones/profiles/p9.json",
    ".donut-sync-manifest",
    "other/x.json",
  ] {
    store.set(&scoped(key), "1");
  }
  store
}

fn keys(changes: &Changes) -> Vec<String> {
  changes.items.iter().map(|c| c.key.to_string()).collect()
}

async fn wrote(index: &Arc<Index>, key: &str) {
  let mut writes = index.writes();
  writes.add(&scoped(key));
  writes.record().await;
}

#[test]
fn tracked_keys_are_the_ones_devices_react_to() {
  for key in [
    "profiles/p/manifest.json",
    "profiles/p/metadata.json",
    "teams/t/profiles/p/manifest.json",
    "templates/x.json",
    "teams/t/statuses/x.json",
    "tombstones/anything/at/all",
    "teams/t/tombstones/x",
  ] {
    assert!(is_tracked(key), "{key}");
  }
  for key in [
    "profiles/p/files/manifest.json",
    "profiles/manifest.json",
    "profiles//manifest.json",
    "extensions/e/file/x.json",
    "proxies/.json",
    "proxies/x.txt",
    "tombstones/",
    "teams//proxies/x.json",
    "users/u/proxies/x.json",
    "snapshots/profiles/p/1/manifest.json",
    ".donut-sync-manifest",
  ] {
    assert!(!is_tracked(key), "{key}");
  }
}

#[tokio::test(start_paused = true)]
async fn an_index_holds_the_tracked_keys_without_listing_files() {
  let store = seeded();
  for i in 0..5000 {
    store.set(&scoped(&format!("profiles/p1/files/{i}")), "x");
  }
  let index = index_on(&store);
  let (a, b) = tokio::join!(index.space(PREFIX), index.space(PREFIX));
  assert!(Arc::ptr_eq(&a.unwrap(), &b.unwrap()), "one build is shared");
  let calls = store.calls.load(Ordering::SeqCst);
  assert!(calls < 40, "{calls} calls");

  let space = index.space(PREFIX).await.unwrap();
  assert_eq!(store.calls.load(Ordering::SeqCst), calls, "built once");
  let all = space.all();
  assert_eq!(
    keys(&all),
    [
      "extensions/e.json",
      "profiles/p1/manifest.json",
      "profiles/p1/metadata.json",
      "profiles/p2/metadata.json",
      "proxies/a.json",
      "teams/t1/profiles/p3/manifest.json",
      "teams/t1/vpns/v.json",
      "tombstones/profiles/p9.json",
    ]
  );
  let entry = all.items[0].entry.as_ref().unwrap();
  assert_eq!((entry.size, entry.updated_at), (1, Some(7)));
  assert!(entry.etag.is_some());
}

#[tokio::test(start_paused = true)]
async fn writes_are_recorded_once_and_replayed_from_a_cursor() {
  let store = seeded();
  let index = index_on(&store);
  let space = index.space(PREFIX).await.unwrap();
  let start = space.all();

  wrote(&index, "proxies/a.json").await;
  assert_eq!(space.all().seq, start.seq, "nothing changed");

  put(&store, "proxies/a.json", "2", "8");
  wrote(&index, "proxies/a.json").await;
  put(&store, "groups/g.json", "1", "8");
  wrote(&index, "groups/g.json").await;
  put(&store, "proxies/a.json", "3", "9");
  wrote(&index, "proxies/a.json").await;
  store.remove(&scoped("extensions/e.json"));
  wrote(&index, "extensions/e.json").await;

  let changes = space.since(&start.instance, start.seq).unwrap();
  assert_eq!(
    keys(&changes),
    ["groups/g.json", "proxies/a.json", "extensions/e.json"],
    "each key once, at its last change"
  );
  assert_eq!(changes.items[1].entry.as_ref().unwrap().updated_at, Some(9));
  assert_eq!(changes.items[2].entry, None);
  // Any event's position is one to go on from.
  let later = space.since(&start.instance, changes.items[1].seq).unwrap();
  assert_eq!(keys(&later), ["extensions/e.json"]);
  assert!(
    space
      .since(&start.instance, changes.seq)
      .unwrap()
      .items
      .is_empty()
  );
  assert!(space.since(&start.instance, changes.seq + 1).is_none());
  assert!(space.since("other", 0).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_cursor_older_than_the_log_is_unknown() {
  let mut built = Built::new(BTreeMap::new());
  for i in 0..LOG_KEPT as i64 + 1 {
    let entry = Entry {
      etag: None,
      last_modified_ms: Some(i),
      size: 0,
      updated_at: None,
      group_id: None,
    };
    built.record(&format!("proxies/{}.json", i % 3), Some(entry));
  }
  assert_eq!(built.log.len(), LOG_KEPT);
  assert!(built.after(0).is_none());
  assert_eq!(built.after(1).unwrap().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_write_during_a_build_is_read_after_it() {
  let store = seeded();
  *store.head_delay.lock().unwrap() = Duration::from_secs(5);
  let index = index_on(&store);
  let building = {
    let index = index.clone();
    tokio::spawn(async move { index.space(PREFIX).await.unwrap() })
  };
  // Every HEAD of the build has looked, and none has answered.
  tokio::time::sleep(Duration::from_secs(1)).await;
  put(&store, "proxies/a.json", "2", "99");
  put(&store, "groups/new.json", "1", "99");
  wrote(&index, "proxies/a.json").await;
  wrote(&index, "groups/new.json").await;
  let all = building.await.unwrap().all();
  for key in ["proxies/a.json", "groups/new.json"] {
    let change = all.items.iter().find(|c| &*c.key == key).unwrap();
    assert_eq!(change.entry.as_ref().unwrap().updated_at, Some(99), "{key}");
  }
}

#[tokio::test(start_paused = true)]
async fn an_old_answer_never_replaces_a_newer_one() {
  let store = seeded();
  let index = index_on(&store);
  let space = index.space(PREFIX).await.unwrap();
  *store.head_delay.lock().unwrap() = Duration::from_secs(5);
  let slow = {
    let index = index.clone();
    tokio::spawn(async move { wrote(&index, "proxies/a.json").await })
  };
  tokio::time::sleep(Duration::from_secs(1)).await;
  *store.head_delay.lock().unwrap() = Duration::ZERO;
  put(&store, "proxies/a.json", "2", "99");
  wrote(&index, "proxies/a.json").await;
  let seq = space.all().seq;
  slow.await.unwrap();
  assert_eq!(space.all().seq, seq);
  assert_eq!(
    space.entry("proxies/a.json").unwrap().unwrap().updated_at,
    Some(99)
  );
  assert!(space.inner.lock().unwrap().reading.is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_unused_index_is_dropped_and_a_listened_one_is_kept() {
  let store = seeded();
  let index = index_on(&store);
  let before = index.space(PREFIX).await.unwrap().all();
  tokio::time::sleep(IDLE + MAINTAIN_EVERY * 2).await;
  assert!(index.spaces.lock().unwrap().is_empty());
  let mut subscription = index.subscribe(PREFIX).await.unwrap();
  assert!(
    subscription.space().since(&before.instance, 0).is_none(),
    "a cursor of the dropped index is unknown"
  );
  tokio::time::sleep(IDLE * 3).await;
  assert_eq!(index.spaces.lock().unwrap().len(), 1);

  // Another namespace takes its place when there is no room for both.
  let small = Arc::new(Index {
    max_spaces: 1,
    ..Index::new(store.clone(), Arc::default())
  });
  subscription = small.subscribe(PREFIX).await.unwrap();
  small.space("users/other/").await.unwrap();
  assert!(!subscription.changed(0).await);
}

#[tokio::test(start_paused = true)]
async fn a_direct_write_is_seen_by_its_watcher() {
  let store = seeded();
  let index = index_on(&store);
  let watch = |key: &str| index.watch([scoped(key)]);
  watch("proxies/a.json");
  assert!(
    index.spaces.lock().unwrap().is_empty(),
    "no index, no watcher"
  );

  let mut subscription = index.subscribe(PREFIX).await.unwrap();
  watch("proxies/a.json");
  watch("profiles/p1/files/x");
  let watchers = |space: &Space| space.inner.lock().unwrap().watchers.len();
  assert_eq!(watchers(subscription.space()), 1);
  tokio::time::sleep(Duration::from_secs(9)).await;
  put(&store, "proxies/a.json", "2", "8");
  let written = Instant::now();
  assert!(subscription.changed(0).await);
  assert_eq!(
    written.elapsed(),
    Duration::from_secs(6),
    "seen at 15 s after the URL"
  );
  tokio::time::sleep(Duration::from_millis(1)).await;
  assert_eq!(watchers(subscription.space()), 0);

  // A second URL for a watched key: the first one's write does not end it.
  watch("proxies/a.json");
  put(&store, "proxies/a.json", "3", "9");
  watch("proxies/a.json");
  tokio::time::sleep(Duration::from_millis(500)).await;
  put(&store, "proxies/a.json", "4", "10");
  tokio::time::sleep(Duration::from_secs(1)).await;
  let entry = subscription.space().entry("proxies/a.json");
  assert_eq!(entry.unwrap().unwrap().updated_at, Some(10));

  // Nothing written: the watcher gives up.
  watch("vpns/none.json");
  let calls = store.calls.load(Ordering::SeqCst);
  tokio::time::sleep(Duration::from_secs(601)).await;
  assert_eq!(watchers(subscription.space()), 0);
  assert_eq!(store.calls.load(Ordering::SeqCst) - calls, 15);
}

#[tokio::test(start_paused = true)]
async fn a_listened_namespace_is_listed_again() {
  let store = seeded();
  let index = index_on(&store);
  let mut subscription = index.subscribe(PREFIX).await.unwrap();
  let instance = subscription.space().all().instance;
  put(&store, "profiles/p1/manifest.json", "2", "8");
  store.remove(&scoped("proxies/a.json"));
  store.remove(&scoped("tombstones/profiles/p9.json"));
  store.set(&scoped("tombstones/profiles/p8.json"), "1");
  let started = Instant::now();
  assert!(subscription.changed(0).await);
  assert!(started.elapsed() <= RESCAN_EVERY + MAINTAIN_EVERY);
  tokio::time::sleep(Duration::from_secs(1)).await;
  let mut found = keys(&subscription.space().since(&instance, 0).unwrap());
  found.sort();
  assert_eq!(
    found,
    [
      "profiles/p1/manifest.json",
      "proxies/a.json",
      "tombstones/profiles/p8.json",
      "tombstones/profiles/p9.json",
    ]
  );
}

#[tokio::test(start_paused = true)]
async fn a_storage_failure_fails_the_build_and_delays_a_change() {
  let store = seeded();
  let broken = scoped("proxies/a.json");
  store.broken.lock().unwrap().insert(broken.clone());
  let index = index_on(&store);
  let (a, b) = tokio::join!(index.space(PREFIX), index.space(PREFIX));
  assert!(a.is_err() && b.is_err());
  assert!(store.calls.load(Ordering::SeqCst) < 40, "one build failed");
  store.broken.lock().unwrap().clear();
  let mut subscription = index.subscribe(PREFIX).await.unwrap();

  store.broken.lock().unwrap().insert(broken);
  put(&store, "proxies/a.json", "2", "8");
  wrote(&index, "proxies/a.json").await;
  assert_eq!(subscription.space().all().seq, 0);
  store.broken.lock().unwrap().clear();
  assert!(subscription.changed(0).await, "read again a little later");
}

#[tokio::test(start_paused = true)]
async fn a_write_whose_caller_left_is_watched() {
  let store = seeded();
  let index = index_on(&store);
  let mut subscription = index.subscribe(PREFIX).await.unwrap();
  let mut writes = index.writes();
  writes.add(&scoped("proxies/a.json"));
  drop(writes);
  put(&store, "proxies/a.json", "2", "8");
  assert!(subscription.changed(0).await);
}

#[tokio::test(start_paused = true)]
async fn the_shared_token_and_an_account_have_their_own_indexes() {
  let store = seeded();
  store.set("proxies/root.json", "1");
  let index = index_on(&store);
  let root = index.space("").await.unwrap();
  let account = index.space(PREFIX).await.unwrap();
  assert_eq!(keys(&root.all()), ["proxies/root.json"]);
  put(&store, "proxies/a.json", "2", "8");
  wrote(&index, "proxies/a.json").await;
  assert_eq!((root.all().seq, account.all().seq), (0, 1));
}

#[tokio::test]
async fn a_missing_manifest_does_not_bring_an_old_group_back() {
  let store = Arc::new(MemoryStore::default());
  let metadata = "profiles/p1/metadata.json";
  let key = scoped(metadata);
  let grouped = |group: &str| {
    let group = vec![("group-id".to_string(), group.to_string())];
    store.insert(&key, b"1".to_vec(), group, None);
  };
  grouped("g1");
  let index = index_on(&store);
  let space = index.space(PREFIX).await.unwrap();
  assert_eq!(index.groups.get(&key), Some(Group::from_id(Some("g1"))));

  index.watch([&key]);
  grouped("g2");
  assert!(index.read_key(&space, "profiles/p1/manifest.json").await);
  assert_eq!(index.groups.get(&key), None, "the next check asks storage");

  // A profile that is deleted keeps its group for those who hear of it.
  assert!(index.read_key(&space, metadata).await);
  store.delete_object(&key).await.unwrap();
  wrote(&index, metadata).await;
  assert_eq!(index.groups.get(&key), Some(Group::from_id(Some("g2"))));
}
