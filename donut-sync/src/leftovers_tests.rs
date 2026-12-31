use std::sync::atomic::Ordering;

use super::*;
use crate::memory_store::MemoryStore;

const NOW: i64 = 1_800_000_000_000;

/// Writes `keys` `days` days before `NOW`, one second apart.
fn at(store: &MemoryStore, days: i64, keys: &[&str]) {
  store.clock.store(NOW - days * DAY_MS, Ordering::SeqCst);
  for key in keys {
    store.set(key, "12345");
  }
}

fn filled() -> MemoryStore {
  let store = MemoryStore::default();
  at(
    &store,
    30,
    &[
      "users/a/snapshots/profiles/late/s1/files/x",
      "users/a/snapshots/profiles/again/s1/files/x",
      "users/a/snapshots/profiles/kept/s1/files/x",
      "users/a/profiles/kept/manifest.json",
      "users/b/snapshots/profiles/plan/s1/files/x",
    ],
  );
  at(
    &store,
    10,
    &[
      "users/a/tombstones/profiles/late.json",
      "users/a/profiles/late/files/x",
      "users/a/profiles/late/files/y",
      "users/a/tombstones/profiles/clean.json",
      "users/a/tombstones/profiles/settings.json",
      "users/a/profiles/settings/metadata.json",
      "users/a/tombstones/profiles/again.json",
      "users/b/tombstones/profiles/plan",
      "users/b/tombstones/profiles/back",
      "teams/t/tombstones/profiles/own.json",
      "teams/t/profiles/own/files/x",
    ],
  );
  at(
    &store,
    5,
    &[
      "users/a/profiles/again/manifest.json",
      "users/a/profiles/again/metadata.json",
      "users/b/profiles/back/manifest.json",
      "users/a/tombstones/profiles/writing.json",
    ],
  );
  at(
    &store,
    0,
    &[
      "users/a/tombstones/profiles/today.json",
      "users/a/profiles/today/files/x",
      "users/a/profiles/writing/files/x",
    ],
  );
  store
}

const LEFTOVERS: [&str; 6] = [
  "teams/t/profiles/own/files/x",
  "users/a/profiles/late/files/x",
  "users/a/profiles/late/files/y",
  "users/a/profiles/settings/metadata.json",
  "users/a/snapshots/profiles/late/s1/files/x",
  "users/b/snapshots/profiles/plan/s1/files/x",
];

#[tokio::test]
async fn the_list_removes_nothing() {
  let store = filled();
  let before = store.keys();
  let report = remove_leftovers(&store, false, NOW + 60_000).await.unwrap();
  assert_eq!(store.keys(), before);
  let mut found: Vec<(String, Kind, u64, u64)> = report
    .found
    .iter()
    .map(|f| {
      let id = f.root.id.clone();
      (id, f.kind, f.files.objects, f.restore_points.objects)
    })
    .collect();
  found.sort_by(|a, b| a.0.cmp(&b.0));
  assert_eq!(
    found,
    [
      ("late".to_string(), Kind::ByPerson, 2, 1),
      ("own".to_string(), Kind::ByPerson, 1, 0),
      ("plan".to_string(), Kind::PlanEnded, 0, 1),
      ("settings".to_string(), Kind::ByPerson, 1, 0),
    ]
  );
  assert_eq!((report.stored_again, report.recent), (2, 2));
  let text = summary(&report, false);
  assert!(
    text
      .contains("deleted profiles=3 files=4 bytes=20 restore_point_files=1 restore_point_bytes=5"),
    "{text}"
  );
  assert!(text.contains("Nothing was removed."), "{text}");
}

#[tokio::test]
async fn a_removal_takes_what_the_list_shows_and_nothing_else() {
  let store = filled();
  let mut kept = store.keys();
  kept.retain(|key| !LEFTOVERS.contains(&key.as_str()));
  let report = remove_leftovers(&store, true, NOW + 60_000).await.unwrap();
  assert_eq!(report.found.len(), 4);
  assert_eq!(store.keys(), kept);
  let again = remove_leftovers(&store, true, NOW + 60_000).await.unwrap();
  assert!(again.found.is_empty());
}

/// Encryption at rest rewrites an object later than its device wrote it.
#[tokio::test]
async fn a_rewrite_does_not_look_like_a_profile_stored_again() {
  let store = MemoryStore::default();
  at(&store, 10, &["users/a/tombstones/profiles/p.json"]);
  let deleted = store.clock.load(Ordering::SeqCst);
  store.clock.store(NOW - 5 * DAY_MS, Ordering::SeqCst);
  store.insert(
    "users/a/profiles/p/manifest.json",
    b"x".to_vec(),
    vec![(
      crate::original_times::ORIGINAL_MTIME.to_string(),
      (deleted - 1000).to_string(),
    )],
    None,
  );
  let store = crate::served_store(Arc::new(store), None);
  let report = remove_leftovers(store.as_ref(), false, NOW).await.unwrap();
  assert_eq!(report.found.len(), 1);
}
