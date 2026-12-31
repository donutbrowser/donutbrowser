use http_body_util::Full;

use super::*;
use crate::auth::TeamRole;
use crate::memory_store::MemoryStore;
use crate::store::Store;
use crate::test_service::{body, member, owner, scoped, service};

fn frames(items: Value) -> Vec<Frame> {
  items
    .as_array()
    .unwrap()
    .iter()
    .map(|header| Frame {
      header: header.as_object().unwrap().clone(),
      bytes: b"x".to_vec(),
    })
    .collect()
}

async fn upload(
  sync: &Arc<SyncService>,
  ctx: &UserContext,
  items: Value,
) -> Result<Value, ApiError> {
  let uploads = sync.check_uploads(ctx, frames(items)).await?;
  sync.write_uploads(ctx, uploads).await
}

async fn download(sync: &Arc<SyncService>, request: Value) -> Vec<Frame> {
  let ctx = owner();
  let request = body(request);
  let zstd = request.optional_field("zstd").truthy();
  let keys = sync.check_downloads(&ctx, &request).await.unwrap();
  let slot = sync.slots.acquire(&ctx.prefix, SLOT_WAIT).await.unwrap();
  let mut reader = FrameReader::new(zstd).unwrap();
  let mut chunks = Box::pin(sync.downloads(keys, zstd, slot).unwrap());
  while let Some(chunk) = chunks.next().await {
    let chunk = chunk.unwrap();
    let mut rest: &[u8] = &chunk;
    while !rest.is_empty() || reader.holds_more() {
      rest = reader.push(rest).unwrap();
    }
  }
  reader.finish().unwrap()
}

#[tokio::test]
async fn a_batch_is_stored_and_recorded_with_its_metadata() {
  let store = Arc::new(MemoryStore::default());
  let sync = service(store.clone());
  let space = sync.index().space(&owner().prefix).await.unwrap();
  let failing = scoped("profiles/p1/files/bad");
  store.broken.lock().unwrap().insert(failing);
  let answer = upload(
    &sync,
    &owner(),
    json!([
      { "key": "profiles/p1/files/a", "size": 1 },
      { "key": "profiles/p1/files/bad", "size": 1 },
      { "key": "proxies/x.json", "size": 1, "contentType": "application/json",
        "metadata": { "updated-at": "17", "other": "no" } },
    ]),
  )
  .await
  .unwrap();
  let items = answer["items"].as_array().unwrap();
  let keys: Vec<&str> = items.iter().map(|i| i["key"].as_str().unwrap()).collect();
  assert_eq!(
    keys,
    [
      "profiles/p1/files/a",
      "profiles/p1/files/bad",
      "proxies/x.json"
    ]
  );
  assert_eq!(items[0]["ok"], true);
  assert_eq!(
    (&items[1]["ok"], &items[1]["status"]),
    (&json!(false), &json!(500))
  );
  let stored = store.raw(&scoped("proxies/x.json")).unwrap();
  assert_eq!(
    stored.metadata,
    [("updated-at".to_string(), "17".to_string())]
  );
  assert_eq!(stored.content_type.as_deref(), Some("application/json"));
  let head = store.head_object(&scoped("proxies/x.json")).await.unwrap();
  assert_eq!(items[2]["etag"], json!(head.etag));
  assert_eq!(space.all().seq, 1, "only the tracked key is a change");
}

#[tokio::test]
async fn one_refused_item_refuses_the_batch() {
  let store = Arc::new(MemoryStore::default());
  store.insert(
    &scoped("profiles/p2/metadata.json"),
    b"{}".to_vec(),
    vec![("group-id".to_string(), "g2".to_string())],
    None,
  );
  let sync = service(store.clone());
  let before = store.keys();
  let good = json!({ "key": "profiles/p1/files/a", "size": 1 });
  let launcher = member(TeamRole::Launcher, None);
  let limited = member(TeamRole::Member, Some(&["g1"]));
  let one_profile = UserContext {
    profile_limit: 1.0,
    ..owner()
  };
  for (ctx, item, status, code) in [
    (
      &launcher,
      json!({ "key": "proxies/x.json", "size": 1 }),
      403,
      Some("TEAM_ROLE_READ_ONLY"),
    ),
    (
      &limited,
      json!({ "key": "profiles/p2/files/a", "size": 1 }),
      403,
      Some("TEAM_GROUP_ACCESS_DENIED"),
    ),
    (
      &one_profile,
      json!({ "key": "profiles/p1/files/b", "size": 1 }),
      403,
      None,
    ),
    (&owner(), json!({ "size": 1 }), 400, None),
    (
      &owner(),
      json!({ "key": "profiles/p1/files/a", "size": 1, "expected": null }),
      400,
      None,
    ),
  ] {
    let ctx: &UserContext = ctx;
    let first = match ctx.group_ids {
      Some(_) => json!({ "key": "proxies/shared.json", "size": 1 }),
      None => good.clone(),
    };
    let error = upload(&sync, ctx, json!([first, item])).await.unwrap_err();
    assert_eq!(error.status(), status, "{item} {}", error.describe());
    assert_eq!(error.code().as_deref(), code, "{item}");
    assert_eq!(store.keys(), before, "{item}: nothing is written");
  }

  upload(
    &sync,
    &launcher,
    json!([good, { "key": "profiles/p1/manifest.json", "size": 1 }]),
  )
  .await
  .unwrap();
  assert_eq!(store.keys().len(), before.len() + 2);
}

#[tokio::test]
async fn files_with_the_same_content_may_share_a_key() {
  let store = Arc::new(MemoryStore::default());
  let sync = service(store.clone());
  let twin = json!({ "key": "profiles/p1/files/.objects/h", "size": 1 });
  let other = json!({ "key": "profiles/p1/files/a", "size": 1 });
  let answer = upload(&sync, &owner(), json!([twin, other, twin, twin]))
    .await
    .unwrap();
  let items = answer["items"].as_array().unwrap();
  assert_eq!(items.len(), 4);
  assert!(items.iter().all(|item| item["ok"] == true), "{answer}");
  assert_eq!((&items[2], &items[3]), (&items[0], &items[0]));
  assert_eq!(store.keys().len(), 2);

  let mut differ = frames(json!([twin, twin]));
  differ[1].bytes = b"y".to_vec();
  let error = sync.check_uploads(&owner(), differ).await.err().unwrap();
  assert_eq!(error.status(), 400);
}

#[tokio::test]
async fn a_body_is_read_within_its_limits() {
  let read = async |bytes: Vec<u8>, zstd: bool, memory: &Memory| match read_frames(
    &mut Full::new(Bytes::from(bytes)),
    zstd,
    memory,
  )
  .await
  {
    Ok((frames, held)) => Ok((frames.len(), held.map_or(0, |held| held.num_permits()))),
    Err(ReadError::Refused(e)) => Err(e.status()),
    Err(ReadError::Busy) => Err(503),
  };
  let batch = |zstd: bool, count: usize, size: usize| {
    let mut writer = FrameWriter::new(zstd).unwrap();
    let mut out = Vec::new();
    for i in 0..count {
      let header = json!({ "key": format!("k{i}"), "size": size });
      out.extend_from_slice(&writer.frame(&header, &vec![0; size]).unwrap());
    }
    out.extend_from_slice(&writer.finish().unwrap());
    out
  };
  let memory = Memory::default();
  for zstd in [false, true] {
    let (count, held) = read(batch(zstd, 3, MAX_ITEM), zstd, &memory).await.unwrap();
    assert_eq!((count, held), (3, 4 * 1024), "what is held is reserved");
    let whole = batch(zstd, 2, 1000);
    let cut = whole[..whole.len() - 1].to_vec();
    assert_eq!(read(cut, zstd, &memory).await, Err(400));
    assert_eq!(
      read(batch(zstd, 33, MAX_ITEM), zstd, &memory).await,
      Err(413)
    );
    assert_eq!(read(batch(zstd, 501, 0), zstd, &memory).await, Err(413));
    assert_eq!(
      read(batch(zstd, 1, MAX_ITEM + 1), zstd, &memory).await,
      Err(413)
    );
  }
  assert_eq!(memory.0.available_permits(), MEMORY / MEMORY_UNIT);
}

#[tokio::test(start_paused = true)]
async fn a_batch_waits_for_memory_and_then_gives_up() {
  let memory = Memory(Arc::new(Semaphore::new(1024)));
  let held = memory.reserve(MEMORY_STEP).await.unwrap();
  let mut writer = FrameWriter::new(false).unwrap();
  let bytes = writer
    .frame(&json!({ "key": "k", "size": 1 }), b"x")
    .unwrap();
  let mut stuck = Full::new(bytes.clone());
  assert!(matches!(
    read_frames(&mut stuck, false, &memory).await,
    Err(ReadError::Busy)
  ));
  drop(held);
  assert!(
    read_frames(&mut Full::new(bytes), false, &memory)
      .await
      .is_ok()
  );
}

#[tokio::test(start_paused = true)]
async fn a_body_that_stops_is_dropped() {
  let mut stalled = StreamBody::new(futures_util::stream::pending::<
    Result<BodyFrame<Bytes>, std::io::Error>,
  >());
  let read = read_frames(&mut stalled, false, &Memory::default()).await;
  assert!(matches!(read, Err(ReadError::Refused(_))));
}

#[tokio::test]
async fn a_download_names_what_it_has_and_what_it_lacks() {
  let store = Arc::new(MemoryStore::default());
  let sync = service(store.clone());
  store.set(&scoped("profiles/p/files/a"), "hello");
  store.set(&scoped("profiles/p/files/empty"), "");
  store.set(&scoped("profiles/p/files/broken"), "x");
  store.set(&scoped("profiles/p/files/big"), &"x".repeat(MAX_ITEM + 1));
  store
    .broken
    .lock()
    .unwrap()
    .insert(scoped("profiles/p/files/broken"));
  for zstd in [false, true] {
    let mut read = download(
      &sync,
      json!({ "zstd": zstd, "keys": [
        "profiles/p/files/a", "profiles/p/files/empty", "profiles/p/files/none",
        "profiles/p/files/broken", "profiles/p/files/big",
      ] }),
    )
    .await;
    assert_eq!(
      Value::Object(read.pop().unwrap().header),
      json!({ "end": true, "size": 0 })
    );
    let item = |name: &str| {
      let key = format!("profiles/p/files/{name}");
      read
        .iter()
        .find(|frame| frame.header["key"] == json!(key))
        .unwrap()
    };
    assert_eq!(item("a").bytes, b"hello");
    assert_eq!(item("empty").header.len(), 2);
    assert_eq!(item("none").header["missing"], true);
    assert_eq!(item("big").header["tooLarge"], true);
    assert!(item("broken").header["error"].is_string());
    assert_eq!(read.len(), 5);
  }
}

#[tokio::test]
async fn a_download_never_passes_the_body_limit() {
  let store = Arc::new(MemoryStore::default());
  let sync = service(store.clone());
  let keys: Vec<String> = (0..40).map(|i| format!("profiles/p/files/{i}")).collect();
  for key in &keys {
    store.set(&scoped(key), &"x".repeat(MAX_ITEM));
  }
  // The reader refuses a body over the limit.
  let read = download(&sync, json!({ "keys": keys })).await;
  let whole = read.iter().filter(|f| !f.bytes.is_empty()).count();
  let left_out = read
    .iter()
    .filter(|f| f.header.contains_key("tooLarge"))
    .count();
  assert_eq!((whole, left_out), (31, 9));
}

#[tokio::test]
async fn downloads_check_every_key_first() {
  let store = Arc::new(MemoryStore::default());
  let sync = service(store.clone());
  store.insert(
    &scoped("profiles/p2/metadata.json"),
    b"{}".to_vec(),
    vec![("group-id".to_string(), "g2".to_string())],
    None,
  );
  let limited = member(TeamRole::Member, Some(&["g1"]));
  let request = body(json!({ "keys": ["proxies/a.json", "profiles/p2/files/a"] }));
  let refused = sync.check_downloads(&limited, &request).await.unwrap_err();
  assert_eq!(refused.code().as_deref(), Some("TEAM_GROUP_ACCESS_DENIED"));
  for (keys, status) in [(json!(vec!["k"; 501]), 413), (json!([1]), 400)] {
    let request = body(json!({ "keys": keys }));
    let refused = sync.check_downloads(&owner(), &request).await.unwrap_err();
    assert_eq!(refused.status(), status);
  }
}

#[tokio::test]
async fn a_checked_item_never_replaces_another_device_s_change() {
  let store = Arc::new(MemoryStore::default());
  let sync = service(store.clone());
  let key = "profiles/p/metadata.json";
  let put = async |expected: Value, content: &str| {
    let mut item = json!({ "key": key });
    if expected != json!("unchecked") {
      item["expected"] = expected;
    }
    let mut frames = frames(json!([item]));
    frames[0].bytes = content.as_bytes().to_vec();
    let uploads = sync.check_uploads(&owner(), frames).await.unwrap();
    sync.write_uploads(&owner(), uploads).await.unwrap()["items"][0].clone()
  };
  let first = put(Value::Null, "one").await;
  assert_eq!(first["ok"], true, "{first}");
  let late = put(Value::Null, "two").await;
  assert_eq!((&late["ok"], &late["status"]), (&json!(false), &json!(412)));

  let etag = first["etag"].clone();
  assert!(etag.is_string(), "{first}");
  let second = put(etag.clone(), "two").await;
  assert_eq!(second["ok"], true, "{second}");
  assert_eq!(put(etag, "three").await["status"], 412, "an old version");
  assert_eq!(put(json!("unchecked"), "four").await["ok"], true);

  // Two at once from the same version: one of them is told.
  let current = put(json!("unchecked"), "base").await["etag"].clone();
  let (a, b) = tokio::join!(put(current.clone(), "a"), put(current, "b"));
  let stored = [a, b].iter().filter(|item| item["ok"] == true).count();
  assert_eq!(stored, 1);
}
