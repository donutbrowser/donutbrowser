//! Batches of small files and the profile switch end to end, with a plain
//! store and with one sealed at rest.

mod common;

use common::{SYNC_TOKEN, Server, fresh_bucket, http, post};
use donut_sync::frames::{Frame, FrameReader, FrameWriter};
use serde_json::{Value, json};

const KEY: &str = "k1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

/// A server with an empty bucket, with or without sealing.
async fn server(name: &str, sealed: bool) -> Server {
  let key = sealed.then_some(KEY);
  Server::start(&fresh_bucket(name).await, &[("SYNC_AT_REST_KEY", key)]).await
}

async fn call(server: &Server, route: &str, body: Value) -> (u16, Value) {
  let url = format!("{}/v1/objects/{route}", server.url);
  post(&http(), &url, Some(SYNC_TOKEN), body).await
}

fn encode(zstd: bool, items: &[(Value, &[u8])]) -> Vec<u8> {
  let mut writer = FrameWriter::new(zstd).unwrap();
  let mut out = Vec::new();
  for (header, bytes) in items {
    out.extend_from_slice(&writer.frame(header, bytes).unwrap());
  }
  out.extend_from_slice(&writer.finish().unwrap());
  out
}

fn upload(server: &Server, zstd: bool, body: Vec<u8>) -> reqwest::RequestBuilder {
  let request = http()
    .post(format!("{}/v1/objects/upload-batch", server.url))
    .bearer_auth(SYNC_TOKEN)
    .header("content-type", "application/x-donut-frames")
    .body(body);
  match zstd {
    true => request.header("content-encoding", "zstd"),
    false => request,
  }
}

async fn store(server: &Server, zstd: bool, items: &[(&str, &str)]) -> Value {
  let items: Vec<(Value, &[u8])> = items
    .iter()
    .map(|(key, text)| {
      let metadata = json!({ "updated-at": "17" });
      let header = json!({ "key": key, "size": text.len(), "metadata": metadata });
      (header, text.as_bytes())
    })
    .collect();
  let response = upload(server, zstd, encode(zstd, &items))
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), 200);
  let answer: Value = response.json().await.unwrap();
  for item in answer["items"].as_array().unwrap() {
    assert_eq!(item["ok"], true, "{item}");
    assert!(item["etag"].is_string());
  }
  answer
}

async fn fetch(server: &Server, zstd: bool, keys: &[&str]) -> Vec<Frame> {
  let response = http()
    .post(format!("{}/v1/objects/download-batch", server.url))
    .bearer_auth(SYNC_TOKEN)
    .json(&json!({ "keys": keys, "zstd": zstd }))
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), 200);
  assert_eq!(
    response.headers()["content-type"],
    "application/x-donut-frames"
  );
  assert_eq!(
    response
      .headers()
      .get("x-donut-encoding")
      .map(|v| v.to_str().unwrap()),
    zstd.then_some("zstd")
  );
  assert!(response.headers().get("content-encoding").is_none());
  let body = response.bytes().await.unwrap();
  let mut reader = FrameReader::new(zstd).unwrap();
  let mut rest: &[u8] = &body;
  while !rest.is_empty() || reader.holds_more() {
    rest = reader.push(rest).unwrap();
  }
  let mut frames = reader.finish().unwrap();
  assert_eq!(frames.pop().unwrap().header["end"], true);
  frames.sort_by_key(|frame| frame.header["key"].to_string());
  frames
}

#[tokio::test]
async fn files_go_up_and_come_down_in_batches() {
  for sealed in [false, true] {
    let server = server("batches", sealed).await;
    for zstd in [false, true] {
      let big = "x".repeat(700_000);
      store(
        &server,
        zstd,
        &[
          ("profiles/p/files/a", "hello"),
          ("profiles/p/files/b", ""),
          ("profiles/p/files/c", &big),
        ],
      )
      .await;
      let keys = [
        "profiles/p/files/a",
        "profiles/p/files/b",
        "profiles/p/files/c",
        "profiles/p/files/none",
      ];
      let read = fetch(&server, zstd, &keys).await;
      assert_eq!(read.len(), 4);
      assert_eq!(read[0].bytes, b"hello");
      assert_eq!(read[1].bytes, b"");
      assert_eq!(read[2].bytes, big.as_bytes());
      assert_eq!(read[3].header["missing"], true);
    }
    let (status, answer) = call(
      &server,
      "delete-batch",
      json!({ "keys": ["profiles/p/files/a", "profiles/p/files/b"] }),
    )
    .await;
    assert_eq!((status, answer), (200, json!({ "deleted": 2 })));
    let left = fetch(&server, true, &["profiles/p/files/a"]).await;
    assert_eq!(left[0].header["missing"], true);
  }
}

#[tokio::test]
async fn a_batch_that_is_not_whole_or_too_large_stores_nothing() {
  let server = Server::start(&fresh_bucket("batch-limits").await, &[]).await;
  let header = json!({ "key": "proxies/x.json", "size": 5 });
  let whole = encode(true, &[(header.clone(), b"hello")]);
  let status = async |request: reqwest::RequestBuilder| {
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["statusCode"], status);
    status
  };
  let cut = whole[..whole.len() - 4].to_vec();
  assert_eq!(status(upload(&server, true, cut)).await, 400);
  // Plain bytes that say they are zstd, and the other way round.
  let plain = encode(false, &[(header, b"hello")]);
  assert_eq!(status(upload(&server, true, plain.clone())).await, 400);
  assert_eq!(status(upload(&server, false, whole.clone())).await, 413);
  let unknown = upload(&server, false, plain.clone()).header("content-encoding", "gzip");
  assert_eq!(status(unknown).await, 415);
  let mib = vec![0; 1024 * 1024];
  let many: Vec<(Value, &[u8])> = (0..33)
    .map(|i| {
      (
        json!({ "key": format!("k{i}"), "size": mib.len() }),
        &mib[..],
      )
    })
    .collect();
  assert_eq!(
    status(upload(&server, false, encode(false, &many))).await,
    413
  );
  assert_eq!(
    status(upload(&server, true, encode(true, &many))).await,
    413
  );
  let (_, listed) = call(&server, "list", json!({ "prefix": "" })).await;
  assert_eq!(listed["objects"], json!([]));

  let response = http()
    .post(format!("{}/v1/objects/upload-batch", server.url))
    .header("content-type", "application/x-donut-frames")
    .body(plain)
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), 401);
}

#[tokio::test]
async fn a_profile_is_published_in_one_switch() {
  for sealed in [false, true] {
    let server = server("publish", sealed).await;
    let (_, start) = call(&server, "state", json!({})).await;
    assert_eq!(
      (&start["full"], &start["objects"]),
      (&json!(true), &json!([]))
    );
    store(
      &server,
      true,
      &[
        ("profiles/p/files/.objects/m1", "manifest 1"),
        ("profiles/p/files/.objects/c1", "cookies"),
        ("profiles/p/files/old", "x"),
      ],
    )
    .await;
    let publish = json!({
      "profileRoot": "profiles/p/",
      "manifestObject": "files/.objects/m1",
      "contentType": "application/json",
      "expected": null,
      "copies": [{ "from": "files/.objects/c1", "to": "files/profile/Default/Cookies" }],
      "deletes": ["files/old"],
    });
    let (status, answer) = call(&server, "publish-profile", publish.clone()).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
      (&answer["copied"], &answer["failed"]),
      (&json!(1), &json!(0))
    );
    let read = fetch(
      &server,
      false,
      &[
        "profiles/p/files/.objects/m1",
        "profiles/p/files/old",
        "profiles/p/files/profile/Default/Cookies",
        "profiles/p/manifest.json",
      ],
    )
    .await;
    assert_eq!(read[0].header["missing"], true);
    assert_eq!(read[1].header["missing"], true);
    assert_eq!(read[2].bytes, b"cookies");
    assert_eq!(read[3].bytes, b"manifest 1");

    let (_, state) = call(&server, "state", json!({ "since": start["cursor"] })).await;
    assert_eq!(state["full"], false);
    let objects = state["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0]["key"], "profiles/p/manifest.json");
    assert_eq!(objects[0]["etag"], answer["etag"]);
    assert_eq!(objects[0]["updatedAt"], 17);
    assert_eq!(objects[0]["size"], 10);

    // The ETag a download names is the one to expect.
    let (_, url) = call(
      &server,
      "presign-download",
      json!({ "key": "profiles/p/manifest.json" }),
    )
    .await;
    let download = http().get(url["url"].as_str().unwrap()).send().await;
    let etag = download.unwrap().headers()["etag"]
      .to_str()
      .unwrap()
      .to_string();
    assert_eq!(answer["etag"], json!(etag));
    let (status, refused) = call(&server, "publish-profile", publish.clone()).await;
    assert_eq!(status, 409);
    assert_eq!(refused, json!({ "code": "MANIFEST_CHANGED", "etag": etag }));
    store(
      &server,
      false,
      &[("profiles/p/files/.objects/m1", "manifest 2")],
    )
    .await;
    let mut next = publish;
    next["expected"] = json!(etag);
    let (status, answer) = call(&server, "publish-profile", next).await;
    assert_eq!(status, 200, "{answer}");

    let (_, lease) = post(
      &http(),
      &format!("{}/v1/locks/acquire", server.url),
      Some(SYNC_TOKEN),
      json!({ "profileRoot": "profiles/p/", "deviceId": "d" }),
    )
    .await;
    assert_eq!(
      lease["profile"],
      json!({ "manifestEtag": answer["etag"], "metadataUpdatedAt": null })
    );
  }
}

/// Uploads through the server are in the index when they answer.
#[tokio::test]
async fn a_transfer_is_a_change_at_once() {
  let bucket = fresh_bucket("transfer-change").await;
  let server = Server::start(&bucket, &[("SYNC_AT_REST_KEY", Some(KEY))]).await;
  let (_, start) = call(&server, "state", json!({})).await;
  let client = http();
  let transfer = async |key: &str| {
    let (_, presign) = call(&server, "presign-upload", json!({ "key": key })).await;
    presign["transfer"]["url"].as_str().unwrap().to_string()
  };
  let sent = client
    .put(transfer("proxies/whole.json").await)
    .body("{}")
    .send()
    .await
    .unwrap();
  assert_eq!(sent.status(), 200);

  let url = transfer("proxies/parts.json").await;
  let started: Value = client
    .post(&url)
    .header("x-donut-upload-length", 5)
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
  let upload = started["upload"].as_str().unwrap();
  let part = client
    .put(format!("{url}&upload={upload}&part=1"))
    .body("hello")
    .send()
    .await
    .unwrap();
  let etag = part.headers()["etag"].to_str().unwrap().to_string();
  let joined = client
    .post(format!("{url}&upload={upload}&op=complete"))
    .json(&json!({ "parts": [etag] }))
    .send()
    .await
    .unwrap();
  assert_eq!(joined.status(), 200);

  let (_, state) = call(&server, "state", json!({ "since": start["cursor"] })).await;
  let sizes: Vec<(&str, u64)> = state["objects"]
    .as_array()
    .unwrap()
    .iter()
    .map(|o| (o["key"].as_str().unwrap(), o["size"].as_u64().unwrap()))
    .collect();
  assert_eq!(
    sizes,
    [("proxies/whole.json", 2), ("proxies/parts.json", 5)]
  );
}
