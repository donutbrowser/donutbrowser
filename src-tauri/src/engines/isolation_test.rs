//! End to end with a real Chromium snapshot: download it from the bucket,
//! verify it against the bucket's metadata, unpack and record it, then run
//! two profiles at once and check that one cannot see the other's cookies or
//! Local Storage, and that a profile keeps its own across a restart.
//!
//! It downloads about 200 MB, so it only runs when asked:
//!
//! ```text
//! cargo test --lib engines::isolation_test -- --ignored --nocapture
//! ```
//!
//! `JFT_CHROMIUM_PLATFORM=Mac` takes another bucket platform (the Intel macOS
//! build, which an Apple silicon Mac runs under Rosetta 2).
//! `JFT_CHROMIUM_WORKDIR=<dir>` keeps the download there between runs; a kept
//! archive is verified again before it is used. `JFT_CHROMIUM_REVISION=<n>`
//! takes that revision instead of the newest.

use super::chromium::{self, LaunchPlan};
use super::install;
use super::snapshots::{self, SnapshotClient, SnapshotObject};
use crate::wayfern_manager::WayfernManager;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn download(object: &SnapshotObject, to: &Path) {
  use futures_util::StreamExt;
  let response = reqwest::Client::new()
    .get(&object.media_link)
    .send()
    .await
    .expect("download request")
    .error_for_status()
    .expect("download status");
  let mut file = tokio::fs::File::create(to).await.expect("archive file");
  let mut stream = response.bytes_stream();
  while let Some(chunk) = stream.next().await {
    file
      .write_all(&chunk.expect("download chunk"))
      .await
      .expect("archive write");
  }
  file.flush().await.expect("archive flush");
}

/// Serves `/set`, which sets a persistent cookie in its response and a Local
/// Storage item from its script, and `/read`, which sets nothing.
async fn serve_pages() -> u16 {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let port = listener.local_addr().unwrap().port();
  tokio::spawn(async move {
    loop {
      let Ok((mut socket, _)) = listener.accept().await else {
        return;
      };
      tokio::spawn(async move {
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
          match socket.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => request.extend_from_slice(&buffer[..read]),
          }
        }
        let text = String::from_utf8_lossy(&request);
        let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
        let (headers, body) = if path.starts_with("/set") {
          (
            "Set-Cookie: jft_session=A; Max-Age=86400; Path=/\r\n",
            "<!doctype html><title>set</title><script>localStorage.setItem('jft_local','A')</script>",
          )
        } else {
          ("", "<!doctype html><title>read</title>")
        };
        let response = format!(
          "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
          body.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.shutdown().await;
      });
    }
  });
  port
}

async fn devtools_json(port: u16, path: &str) -> Value {
  reqwest::Client::builder()
    .no_proxy()
    .build()
    .unwrap()
    .get(format!("http://127.0.0.1:{port}{path}"))
    .send()
    .await
    .expect("devtools request")
    .json()
    .await
    .expect("devtools json")
}

async fn page_socket(port: u16) -> String {
  for _ in 0..50 {
    let targets = devtools_json(port, "/json/list").await;
    if let Some(url) = targets.as_array().and_then(|targets| {
      targets
        .iter()
        .find(|t| t["type"] == "page")
        .and_then(|t| t["webSocketDebuggerUrl"].as_str())
    }) {
      return url.to_string();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
  }
  panic!("no page target on port {port}");
}

async fn cdp(ws: &str, method: &str, params: Value) -> Value {
  WayfernManager::instance()
    .send_cdp_command(ws, method, params)
    .await
    .unwrap_or_else(|e| panic!("{method}: {e}"))
}

async fn evaluate(ws: &str, expression: &str) -> Value {
  cdp(
    ws,
    "Runtime.evaluate",
    json!({ "expression": expression, "returnByValue": true }),
  )
  .await["result"]["value"]
    .clone()
}

async fn open(ws: &str, url: &str) {
  cdp(ws, "Page.navigate", json!({ "url": url })).await;
  for _ in 0..100 {
    let state = evaluate(ws, "document.readyState + ' ' + location.href").await;
    if state.as_str() == Some(&format!("complete {url}")) {
      return;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
  }
  panic!("{url} did not load");
}

/// What a profile sees of the test site: its cookie string, its Local
/// Storage item, and the cookie names in the whole browser's jar.
async fn seen(port: u16, read_url: &str) -> (String, Value, Vec<String>) {
  let page = page_socket(port).await;
  open(&page, read_url).await;
  let cookie = evaluate(&page, "document.cookie").await;
  let local = evaluate(&page, "localStorage.getItem('jft_local')").await;
  let browser = devtools_json(port, "/json/version").await["webSocketDebuggerUrl"]
    .as_str()
    .expect("browser socket")
    .to_string();
  let jar = cdp(&browser, "Storage.getCookies", json!({})).await;
  let names = jar["cookies"]
    .as_array()
    .map(|cookies| {
      cookies
        .iter()
        .filter_map(|c| c["name"].as_str().map(str::to_string))
        .collect()
    })
    .unwrap_or_default();
  (
    cookie.as_str().unwrap_or_default().to_string(),
    local,
    names,
  )
}

/// A browser the test started, killed if the test fails before it stops it.
struct Running(Option<chromium::StartedChromium>);

impl Running {
  fn pid(&self) -> u32 {
    self.0.as_ref().map_or(0, |started| started.pid)
  }
  fn port(&self) -> u16 {
    self.0.as_ref().map_or(0, |started| started.port)
  }
}

impl Drop for Running {
  fn drop(&mut self) {
    let Some(started) = self.0.take() else {
      return;
    };
    // Killed outright: a browser stuck in startup can ignore SIGTERM.
    #[cfg(unix)]
    let _ = nix::sys::signal::kill(
      nix::unistd::Pid::from_raw(started.pid as i32),
      nix::sys::signal::Signal::SIGKILL,
    );
    #[cfg(windows)]
    crate::wayfern_manager::kill_browser_process(started.pid);
  }
}

async fn start_profile(executable: &Path, dir: &Path, extra: &[&str]) -> Running {
  let port = WayfernManager::find_free_port().await.unwrap();
  let user_data_dir = dir.to_string_lossy().to_string();
  let plan = LaunchPlan {
    user_data_dir: &user_data_dir,
    debugging_port: port,
    proxy: None,
    headless: true,
    ephemeral: false,
    extensions: &[],
    pages: &[],
  };
  Running(Some(
    chromium::start_with(executable, &plan, extra)
      .await
      .unwrap_or_else(|e| panic!("Chromium did not start: {e}")),
  ))
}

async fn stop(mut running: Running) {
  let started = running.0.take().expect("a running browser");
  let outcome = WayfernManager::instance()
    .stop_browser_process(started.pid, Some(started.port))
    .await;
  println!("stopped pid={} how={outcome}", started.pid);
  assert!(!crate::proxy_storage::is_process_running(started.pid));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "downloads a Chromium snapshot (~200 MB) and runs it"]
async fn two_chromium_profiles_share_no_cookies_or_local_storage() {
  let platform = match std::env::var("JFT_CHROMIUM_PLATFORM") {
    Ok(folder) => snapshots::platform_by_folder(&folder).expect("known bucket platform"),
    Err(_) => snapshots::host_platform().expect("this machine has snapshot builds"),
  };
  let scratch = tempfile::tempdir().unwrap();
  let work = std::env::var("JFT_CHROMIUM_WORKDIR")
    .map(PathBuf::from)
    .unwrap_or_else(|_| scratch.path().to_path_buf());
  std::fs::create_dir_all(&work).unwrap();

  // `JFT_CHROMIUM_REVISION` pins one revision, so a rerun reuses its archive
  // (and, for an emulated build, Rosetta 2's translation of it).
  let client = SnapshotClient::new();
  let object = match std::env::var("JFT_CHROMIUM_REVISION") {
    Ok(revision) => client
      .object(
        &platform,
        snapshots::parse_revision(&revision).expect("a revision number"),
      )
      .await
      .expect("snapshot metadata")
      .expect("the revision has a browser archive"),
    Err(_) => client.latest(&platform).await.expect("latest snapshot"),
  };
  println!(
    "snapshot {} size={} md5={} crc32c={} generation={}",
    object.name, object.size, object.md5_base64, object.crc32c_base64, object.generation
  );
  let archive = work.join(format!(
    "{}-{}-{}",
    platform.folder, object.revision, platform.archive
  ));
  let reused = archive.exists();
  if !reused {
    let started = std::time::Instant::now();
    download(&object, &archive).await;
    println!("downloaded in {} s", started.elapsed().as_secs());
  }
  let digests = snapshots::digest_file(&archive).unwrap();
  if let Err(mismatch) = snapshots::verify_digests(&object, &digests) {
    let _ = std::fs::remove_file(&archive);
    panic!("archive failed verification (reused={reused}): {mismatch:?}");
  }
  println!(
    "verified size, md5 and crc32c; sha256={}",
    digests.sha256_hex
  );

  let install_dir = work.join(format!("install-{}-{}", platform.folder, object.revision));
  let _ = std::fs::remove_dir_all(&install_dir);
  crate::extraction::Extractor::instance()
    .extract_zip(&archive, &install_dir, None)
    .await
    .expect("archive unpacks");
  let record = install::record_snapshot_install(
    &install_dir,
    &object.revision.to_string(),
    platform.folder,
    &object,
    &digests,
  )
  .expect("install record");
  println!(
    "installed {} browser_version={:?} signature={:?} files_sha256={}",
    record.executable, record.browser_version, record.signature, record.files_sha256
  );
  assert_eq!(install::read_record(&install_dir), Some(record.clone()));
  assert_eq!(
    install::tree_digest(&install_dir).unwrap(),
    record.files_sha256
  );
  let executable = install::chromium_executable_in(&install_dir).expect("executable");

  let site = serve_pages().await;
  let set_url = format!("http://127.0.0.1:{site}/set");
  let read_url = format!("http://127.0.0.1:{site}/read");
  let profiles = tempfile::tempdir().unwrap();
  let dir_a = profiles.path().join("a").join("profile");
  let dir_b = profiles.path().join("b").join("profile");
  std::fs::create_dir_all(&dir_a).unwrap();
  std::fs::create_dir_all(&dir_b).unwrap();

  // An Intel build on Apple silicon runs under Rosetta 2, where Chromium's
  // GPU process crashes (a Rosetta assertion) and no page ever commits.
  let emulated = snapshots::host_platform() != Some(platform);
  let extra: &[&str] = if emulated { &["--disable-gpu"] } else { &[] };
  if emulated {
    println!("emulated build: starting with {extra:?}");
  }
  let a = start_profile(&executable, &dir_a, extra).await;
  let b = start_profile(&executable, &dir_b, extra).await;
  println!(
    "profile A pid={} port={}, profile B pid={} port={}",
    a.pid(),
    a.port(),
    b.pid(),
    b.port()
  );
  assert_ne!(a.pid(), b.pid());

  let page_a = page_socket(a.port()).await;
  open(&page_a, &set_url).await;
  let (cookie_a, local_a, jar_a) = seen(a.port(), &read_url).await;
  println!("A sees cookie={cookie_a:?} local={local_a} jar={jar_a:?}");
  assert_eq!(cookie_a, "jft_session=A");
  assert_eq!(local_a, json!("A"));
  assert!(jar_a.contains(&"jft_session".to_string()));

  let (cookie_b, local_b, jar_b) = seen(b.port(), &read_url).await;
  println!("B sees cookie={cookie_b:?} local={local_b} jar={jar_b:?}");
  assert_eq!(cookie_b, "", "profile B sees profile A's cookie");
  assert_eq!(
    local_b,
    Value::Null,
    "profile B sees profile A's Local Storage"
  );
  assert!(!jar_b.contains(&"jft_session".to_string()));

  stop(a).await;
  stop(b).await;

  // A profile keeps its own data on disk across a restart.
  let again = start_profile(&executable, &dir_a, extra).await;
  let (cookie_again, local_again, _) = seen(again.port(), &read_url).await;
  println!("A after restart sees cookie={cookie_again:?} local={local_again}");
  assert_eq!(cookie_again, "jft_session=A");
  assert_eq!(local_again, json!("A"));
  stop(again).await;

  if std::env::var("JFT_CHROMIUM_WORKDIR").is_err() {
    let _ = std::fs::remove_dir_all(&install_dir);
  }
}
