use serde_json::json;

use super::*;
use crate::auth::{Guard, TeamRole};
use crate::memory_store::MemoryStore;
use crate::sync::SyncService;
use crate::test_service::{body, member, owner, scoped, service};

fn group(store: &MemoryStore, profile: &str, group: &str) {
  store.insert(
    &scoped(&format!("profiles/{profile}/metadata.json")),
    b"{}".to_vec(),
    vec![("group-id".to_string(), group.to_string())],
    None,
  );
}

fn seeded() -> Arc<MemoryStore> {
  let store = Arc::new(MemoryStore::default());
  group(&store, "p1", "g1");
  group(&store, "p2", "__ungrouped__");
  for key in [
    "profiles/p1/manifest.json",
    "profiles/p1/files/Cookies",
    "profiles/p2/manifest.json",
    "groups/g1.json",
    "groups/g2.json",
    "proxies/x.json",
  ] {
    store.set(&scoped(key), "1");
  }
  store
}

fn subscribe(
  sync: &Arc<SyncService>,
  ctx: UserContext,
  since: Option<&str>,
) -> mpsc::Receiver<Bytes> {
  let state = Arc::new(AppState {
    guard: Guard::new(None, None, None, None),
    sync: sync.clone(),
    internal_key: None,
    account_url: None,
  });
  spawn(
    state,
    Subscriber {
      ctx,
      authorization: None,
      since: since.map(str::to_string),
    },
  )
}

/// Every event sent within a second, with its id.
async fn events(rx: &mut mpsc::Receiver<Bytes>) -> Vec<(String, Value)> {
  let mut text = String::new();
  while let Ok(Some(chunk)) = tokio::time::timeout(Duration::from_secs(1), rx.recv()).await {
    text.push_str(std::str::from_utf8(&chunk).unwrap());
  }
  text
    .split("\n\n")
    .filter_map(|event| {
      let (id, data) = event.trim().strip_prefix("id: ")?.split_once("\ndata: ")?;
      Some((id.to_string(), serde_json::from_str(data).unwrap()))
    })
    .collect()
}

fn keys(events: &[(String, Value)]) -> Vec<&str> {
  events
    .iter()
    .map(|(_, event)| {
      event["key"]
        .as_str()
        .unwrap_or(event["type"].as_str().unwrap())
    })
    .collect()
}

async fn delete(sync: &Arc<SyncService>, key: &str) {
  sync
    .delete(&body(json!({ "key": key })), &owner())
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_older_app_gets_every_key_and_then_what_changes() {
  let store = seeded();
  let sync = service(store.clone());
  let mut rx = subscribe(&sync, owner(), None);
  assert_eq!(rx.recv().await.unwrap(), Bytes::from_static(b"\n"));
  let first = events(&mut rx).await;
  assert_eq!(
    keys(&first),
    [
      "groups/g1.json",
      "groups/g2.json",
      "profiles/p1/manifest.json",
      "profiles/p1/metadata.json",
      "profiles/p2/manifest.json",
      "profiles/p2/metadata.json",
      "proxies/x.json",
    ]
  );
  assert!(first.iter().all(|(_, e)| e["type"] == "change"));
  assert_eq!(first[5].1["groupId"], "__ungrouped__");
  assert!(first[4].1.get("groupId").is_none());

  delete(&sync, "proxies/x.json").await;
  let live = events(&mut rx).await;
  assert_eq!(live.len(), 1);
  assert_eq!(
    live[0].1,
    json!({ "type": "delete", "key": "proxies/x.json" })
  );
  tokio::time::sleep(PING_INTERVAL).await;
  let ping = events(&mut rx).await;
  assert_eq!(ping[0], (live[0].0.clone(), json!({ "type": "ping" })));
}

#[tokio::test(start_paused = true)]
async fn a_cursor_resumes_and_an_unknown_one_asks_for_a_resync() {
  let store = seeded();
  let sync = service(store.clone());
  let state = sync.state(&body(json!({})), &owner()).await.unwrap();
  assert_eq!(state["full"], true);
  assert_eq!(state["objects"].as_array().unwrap().len(), 7);
  assert_eq!(state["deleted"], json!([]));
  let cursor = state["cursor"].as_str().unwrap();

  delete(&sync, "proxies/x.json").await;
  delete(&sync, "groups/g1.json").await;
  let mut rx = subscribe(&sync, owner(), Some(cursor));
  let missed = events(&mut rx).await;
  assert_eq!(keys(&missed), ["proxies/x.json", "groups/g1.json"]);
  let mut again = subscribe(&sync, owner(), Some(&missed[0].0));
  assert_eq!(keys(&events(&mut again).await), ["groups/g1.json"]);

  let since = sync
    .state(&body(json!({ "since": cursor })), &owner())
    .await
    .unwrap();
  assert_eq!(
    since,
    json!({
      "cursor": missed[1].0, "full": false, "objects": [],
      "deleted": ["proxies/x.json", "groups/g1.json"],
    })
  );

  for unknown in ["", "x", "0123456789abcdef.1"] {
    let full = sync
      .state(&body(json!({ "since": unknown })), &owner())
      .await
      .unwrap();
    assert_eq!(full["full"], true);
    let mut rx = subscribe(&sync, owner(), Some(unknown));
    let first = events(&mut rx).await;
    assert_eq!(first, [(missed[1].0.clone(), json!({ "type": "resync" }))]);
  }
  delete(&sync, "groups/g2.json").await;
  assert_eq!(keys(&events(&mut rx).await), ["groups/g2.json"]);
}

#[tokio::test(start_paused = true)]
async fn a_limited_member_hears_only_of_its_groups() {
  let store = seeded();
  let sync = service(store.clone());
  let limited = member(TeamRole::Member, Some(&["g1"]));
  let expected = [
    "groups/g1.json",
    "profiles/p1/manifest.json",
    "profiles/p1/metadata.json",
    "proxies/x.json",
  ];
  let state = sync.state(&body(json!({})), &limited).await.unwrap();
  let listed: Vec<&str> = state["objects"]
    .as_array()
    .unwrap()
    .iter()
    .map(|o| o["key"].as_str().unwrap())
    .collect();
  assert_eq!(listed, expected);
  let mut rx = subscribe(&sync, limited.clone(), None);
  assert_eq!(keys(&events(&mut rx).await), expected);

  // A profile moves into the group, and one outside it changes.
  store.set(&scoped("profiles/p3/manifest.json"), "1");
  group(&store, "p3", "g2");
  group(&store, "p2", "g1");
  let mut writes = sync.index().writes();
  for key in [
    "profiles/p2/metadata.json",
    "profiles/p3/manifest.json",
    "profiles/p3/metadata.json",
  ] {
    writes.add(&scoped(key));
  }
  writes.record().await;
  assert_eq!(keys(&events(&mut rx).await), ["profiles/p2/metadata.json"]);

  // Deletes of its own profiles arrive.
  sync
    .delete_prefix(&body(json!({ "prefix": "profiles/" })), &owner())
    .await
    .unwrap();
  let mut gone: Vec<String> = keys(&events(&mut rx).await)
    .into_iter()
    .map(str::to_string)
    .collect();
  gone.sort();
  assert_eq!(
    gone,
    [
      "profiles/p1/manifest.json",
      "profiles/p1/metadata.json",
      "profiles/p2/manifest.json",
      "profiles/p2/metadata.json",
    ]
  );

  // Other groups see another part of the namespace: the cursor is not theirs.
  let other = member(TeamRole::Member, Some(&["g1", "g2"]));
  let since = json!({ "since": state["cursor"] });
  let again = sync.state(&body(since.clone()), &limited).await.unwrap();
  assert_eq!(again["full"], false);
  let again = sync.state(&body(since), &other).await.unwrap();
  assert_eq!(again["full"], true);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_stops_reading_is_cut_off() {
  let store = seeded();
  let sync = service(store.clone());
  let mut slow = subscribe(&sync, owner(), None);
  let mut good = subscribe(&sync, owner(), None);
  let first = events(&mut good).await;
  let last = first.last().unwrap().0.clone();
  let mut seen = 0;
  for i in 0..QUEUE + 5 {
    store.set(&scoped("proxies/x.json"), &format!("v{i}"));
    let mut writes = sync.index().writes();
    writes.add(&scoped("proxies/x.json"));
    writes.record().await;
    tokio::time::sleep(Duration::from_millis(1)).await;
    while good.try_recv().is_ok() {
      seen += 1;
    }
  }
  assert_eq!(seen, QUEUE + 5);
  let mut queued = 0;
  while let Some(chunk) = slow.recv().await {
    queued += chunk.len().min(1);
  }
  assert_eq!(queued, QUEUE, "its stream has ended");
  let mut back = subscribe(&sync, owner(), Some(&last));
  assert_eq!(keys(&events(&mut back).await), ["proxies/x.json"]);
}

#[tokio::test(start_paused = true)]
async fn a_replay_larger_than_the_queue_waits_for_its_reader() {
  let store = Arc::new(MemoryStore::default());
  for i in 0..40_000 {
    store.set(&scoped(&format!("tombstones/profiles/{i}.json")), "1");
  }
  let sync = service(store);
  let mut rx = subscribe(&sync, owner(), None);
  tokio::time::sleep(Duration::from_secs(20)).await;
  assert_eq!(rx.len(), QUEUE);
  assert_eq!(events(&mut rx).await.len(), 40_000);
  // Nobody reads the next one.
  let rx = subscribe(&sync, owner(), None);
  tokio::time::sleep(REPLAY_STALL * 2).await;
  assert!(rx.is_closed());
}

#[tokio::test(start_paused = true)]
async fn a_client_that_leaves_frees_the_index() {
  let sync = service(seeded());
  let mut rx = subscribe(&sync, owner(), None);
  events(&mut rx).await;
  drop(rx);
  tokio::time::sleep(Duration::from_secs(3600)).await;
  let mut writes = sync.index().writes();
  writes.add(&scoped("proxies/x.json"));
  writes.record().await;
  let state = sync.state(&body(json!({})), &owner()).await.unwrap();
  assert!(state["cursor"].as_str().unwrap().ends_with(".0"));
}
