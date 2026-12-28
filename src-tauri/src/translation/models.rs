//! The engine and models on this device, and their downloads.

use super::catalog::{self, Catalog, RemoteFile, FILE_TYPES, PIVOT};
use super::extension;
use futures_util::{StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

/// Donut's own connection. A profile's route never carries a model.
pub(super) static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
  reqwest::Client::builder()
    .connect_timeout(Duration::from_secs(15))
    .read_timeout(Duration::from_secs(30))
    .build()
    .expect("Failed to create HTTP client")
});

/// What the engine needs to know about a model, beside its files.
#[derive(Debug, Serialize, Deserialize)]
struct Meta {
  version: String,
  precision: String,
  files: Vec<String>,
}

const META: &str = "meta.json";

/// A model as the extension finds it: `models/<dir>/<file>`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InstalledModel {
  pub dir: String,
  pub files: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct InstalledLanguage {
  pub code: String,
  pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Download {
  /// The language the person asked for.
  pub language: String,
  pub received: u64,
  /// Zero until the size is known.
  pub total: u64,
  pub failed: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Need {
  Ready { models: Vec<InstalledModel> },
  Downloading { received: u64, total: u64 },
  Unsupported,
  DownloadFailed,
}

#[derive(Debug, PartialEq)]
enum Failure {
  Unsupported,
  Failed(String),
}

#[derive(Default)]
struct Job {
  received: AtomicU64,
  total: AtomicU64,
  failure: Mutex<Option<Failure>>,
}

type Jobs = BTreeMap<(String, String), Arc<Job>>;
static JOBS: Mutex<Jobs> = Mutex::new(Jobs::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn models_dir() -> PathBuf {
  extension::dir().join("models")
}

fn dir_name(from: &str, to: &str) -> String {
  format!("{from}_{to}")
}

fn engine_path() -> PathBuf {
  extension::dir().join(catalog::engine().kind)
}

fn installed_model(dir: &str) -> Option<InstalledModel> {
  let path = models_dir().join(dir);
  let meta: Meta = serde_json::from_slice(&std::fs::read(path.join(META)).ok()?).ok()?;
  meta
    .files
    .iter()
    .all(|file| FILE_TYPES.contains(&file.as_str()) && path.join(file).is_file())
    .then(|| InstalledModel {
      dir: dir.to_string(),
      files: meta.files,
    })
}

/// The models from one language to the other, when all are here.
fn installed_route(from: &str, to: &str) -> Option<Vec<InstalledModel>> {
  if !engine_path().is_file() {
    return None;
  }
  catalog::route(from, to)
    .iter()
    .map(|(from, to)| installed_model(&dir_name(from, to)))
    .collect()
}

/// The models for a page. Starts the download of what is not here. A failure
/// is told once, and the next request tries again.
pub fn need(from: &str, to: &str) -> Need {
  if from == to || !catalog::is_language_code(from) || !catalog::is_language_code(to) {
    return Need::Unsupported;
  }
  if let Some(models) = installed_route(from, to) {
    return Need::Ready { models };
  }
  let key = (from.to_string(), to.to_string());
  let mut jobs = lock(&JOBS);
  let failure = jobs.get(&key).and_then(|job| lock(&job.failure).take());
  if let Some(failure) = failure {
    jobs.remove(&key);
    return match failure {
      Failure::Unsupported => Need::Unsupported,
      Failure::Failed(_) => Need::DownloadFailed,
    };
  }
  let job = jobs
    .entry(key.clone())
    .or_insert_with(|| spawn(key))
    .clone();
  Need::Downloading {
    received: job.received.load(Ordering::Relaxed),
    total: job.total.load(Ordering::Relaxed),
  }
}

/// Download a language from the settings page: pages in it can then be
/// translated to `target` without a wait.
pub fn start(language: &str, target: &str) {
  let (from, to) = if language == target {
    if language == PIVOT {
      return;
    }
    (PIVOT, language)
  } else {
    (language, target)
  };
  if installed_route(from, to).is_some() {
    return;
  }
  let key = (from.to_string(), to.to_string());
  let mut jobs = lock(&JOBS);
  let running = jobs
    .get(&key)
    .is_some_and(|job| lock(&job.failure).is_none());
  if !running {
    jobs.insert(key.clone(), spawn(key));
  }
}

pub fn downloads() -> Vec<Download> {
  lock(&JOBS)
    .iter()
    .map(|((from, to), job)| Download {
      language: if from == PIVOT { to } else { from }.clone(),
      received: job.received.load(Ordering::Relaxed),
      total: job.total.load(Ordering::Relaxed),
      failed: lock(&job.failure).is_some(),
    })
    .collect()
}

fn spawn(key: (String, String)) -> Arc<Job> {
  let job = Arc::new(Job::default());
  let running = job.clone();
  tokio::spawn(async move {
    let started = Instant::now();
    let pair = dir_name(&key.0, &key.1);
    match download_route(&key.0, &key.1, &running).await {
      Ok(()) => {
        log::info!(
          "Translation models downloaded pair={pair} bytes={} elapsed_ms={}",
          running.received.load(Ordering::Relaxed),
          started.elapsed().as_millis()
        );
        lock(&JOBS).remove(&key);
      }
      Err(failure) => {
        match &failure {
          Failure::Unsupported => log::debug!("No translation model pair={pair}"),
          Failure::Failed(e) => {
            log::error!("Translation model download failed pair={pair} err=\"{e}\"");
          }
        }
        *lock(&running.failure) = Some(failure);
      }
    }
  });
  job
}

async fn download_route(from: &str, to: &str, job: &Job) -> Result<(), Failure> {
  let catalog = catalog::current(&CLIENT).await.map_err(Failure::Failed)?;
  let route = catalog::route(from, to);
  if route
    .iter()
    .any(|(from, to)| catalog.model(from, to).is_none())
  {
    return Err(Failure::Unsupported);
  }
  // Downloads go beside their final place and move there when they are whole,
  // so a browser never reads half a model.
  let staging = tempfile::Builder::new()
    .prefix("download-")
    .tempdir_in(super::dir())
    .map_err(|e| Failure::Failed(e.to_string()))?;
  install(&catalog, &route, staging.path(), job)
    .await
    .map_err(Failure::Failed)
}

async fn install(
  catalog: &Catalog,
  route: &[(String, String)],
  staging: &Path,
  job: &Job,
) -> Result<(), String> {
  let mut files: Vec<(RemoteFile, PathBuf)> = Vec::new();
  let mut finished: Vec<(PathBuf, PathBuf)> = Vec::new();
  if !engine_path().is_file() {
    let engine = catalog::engine();
    let path = staging.join(&engine.kind);
    finished.push((path.clone(), engine_path()));
    files.push((engine, path));
  }
  for (from, to) in route {
    let dir = dir_name(from, to);
    let Some(model) = catalog
      .model(from, to)
      .filter(|_| installed_model(&dir).is_none())
    else {
      continue;
    };
    let path = staging.join(&dir);
    std::fs::create_dir(&path).map_err(|e| e.to_string())?;
    let meta = Meta {
      version: model.version.clone(),
      precision: model.precision.to_string(),
      files: model.files.iter().map(|file| file.kind.clone()).collect(),
    };
    let meta = serde_json::to_vec(&meta).map_err(|e| e.to_string())?;
    std::fs::write(path.join(META), meta).map_err(|e| e.to_string())?;
    for file in &model.files {
      files.push((file.clone(), path.join(&file.kind)));
    }
    finished.push((path, models_dir().join(&dir)));
  }

  let total = files.iter().map(|(file, _)| file.size).sum();
  job.total.store(total, Ordering::Relaxed);
  futures_util::stream::iter(files)
    .map(|(file, path)| async move {
      let url = catalog::attachment_url(&file.location);
      fetch(&url, &file, &path, &job.received).await
    })
    .buffer_unordered(4)
    .try_collect::<Vec<()>>()
    .await?;

  std::fs::create_dir_all(models_dir()).map_err(|e| e.to_string())?;
  for (from, to) in finished {
    // A worker of another profile can have put the same files there first.
    if to.is_dir() && to.join(META).is_file() {
      continue;
    }
    std::fs::rename(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
  }
  Ok(())
}

async fn fetch(
  url: &str,
  file: &RemoteFile,
  path: &Path,
  received: &AtomicU64,
) -> Result<(), String> {
  let name = &file.location;
  let failed = |e: &dyn std::fmt::Display| format!("{name}: {e}");
  let response = CLIENT
    .get(url)
    .send()
    .await
    .and_then(reqwest::Response::error_for_status)
    .map_err(|e| failed(&e))?;
  let mut out = tokio::fs::File::create(path)
    .await
    .map_err(|e| failed(&e))?;
  let mut hash = Sha256::new();
  let mut size = 0u64;
  let mut body = response.bytes_stream();
  while let Some(chunk) = body.next().await {
    let chunk = chunk.map_err(|e| failed(&e))?;
    size += chunk.len() as u64;
    if size > file.size {
      return Err(failed(&"larger than the list says"));
    }
    hash.update(&chunk);
    out.write_all(&chunk).await.map_err(|e| failed(&e))?;
    received.fetch_add(chunk.len() as u64, Ordering::Relaxed);
  }
  out.flush().await.map_err(|e| failed(&e))?;
  if hex(&hash.finalize()) != file.sha256 {
    return Err(failed(&"the content does not match its hash"));
  }
  Ok(())
}

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
  hex(&Sha256::digest(bytes))
}

/// The directions on the disk, with the language each one is kept for.
fn installed_dirs() -> Vec<(String, PathBuf)> {
  std::fs::read_dir(models_dir())
    .into_iter()
    .flatten()
    .flatten()
    .filter_map(|entry| {
      let name = entry.file_name().into_string().ok()?;
      installed_model(&name)?;
      let (from, to) = name.split_once('_')?;
      let language = if from == PIVOT { to } else { from };
      Some((language.to_string(), entry.path()))
    })
    .collect()
}

pub fn installed_languages() -> Vec<InstalledLanguage> {
  let mut languages: BTreeMap<String, u64> = BTreeMap::new();
  for (language, path) in installed_dirs() {
    let bytes: u64 = std::fs::read_dir(path)
      .into_iter()
      .flatten()
      .flatten()
      .filter_map(|file| Some(file.metadata().ok()?.len()))
      .sum();
    *languages.entry(language).or_default() += bytes;
  }
  languages
    .into_iter()
    .map(|(code, bytes)| InstalledLanguage { code, bytes })
    .collect()
}

pub fn remove_language(language: &str) -> std::io::Result<()> {
  for (_, path) in installed_dirs()
    .into_iter()
    .filter(|(code, _)| code == language)
  {
    // Without this file the model does not count, so a removal that stops
    // half way leaves no broken model.
    std::fs::remove_file(path.join(META))?;
    std::fs::remove_dir_all(path)?;
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn put_model(dir: &str, bytes: usize) {
    let path = models_dir().join(dir);
    std::fs::create_dir_all(&path).unwrap();
    let meta = r#"{"version":"1.0","precision":"int8shiftAll","files":["model","vocab"]}"#;
    std::fs::write(path.join(META), meta).unwrap();
    std::fs::write(path.join("model"), vec![0; bytes]).unwrap();
    std::fs::write(path.join("vocab"), b"v").unwrap();
  }

  fn data_dir() -> (tempfile::TempDir, crate::app_dirs::TestDirGuard) {
    let root = tempfile::tempdir().unwrap();
    let guard = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
    (root, guard)
  }

  #[test]
  fn a_route_is_ready_only_with_the_engine_and_every_model() {
    let _dir = data_dir();
    put_model("de_en", 10);
    assert_eq!(installed_route("de", "en"), None, "the engine is missing");
    std::fs::write(engine_path(), b"wasm").unwrap();
    assert!(matches!(need("de", "en"), Need::Ready { models } if models.len() == 1));
    assert_eq!(installed_route("de", "ru"), None);
    put_model("en_ru", 10);
    let dirs: Vec<_> = installed_route("de", "ru")
      .unwrap()
      .into_iter()
      .map(|model| model.dir)
      .collect();
    assert_eq!(dirs, ["de_en", "en_ru"]);
    std::fs::remove_file(models_dir().join("en_ru/vocab")).unwrap();
    assert_eq!(installed_route("de", "ru"), None);
  }

  #[test]
  fn a_language_owns_both_of_its_directions() {
    let _dir = data_dir();
    put_model("de_en", 10);
    put_model("en_de", 20);
    put_model("en_ru", 5);
    let codes: Vec<_> = installed_languages()
      .into_iter()
      .map(|language| language.code)
      .collect();
    assert_eq!(codes, ["de", "ru"]);
    assert!(installed_languages()[0].bytes > 30);
    remove_language("../..").unwrap();
    remove_language("de").unwrap();
    let left = installed_languages();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].code, "ru");
  }

  #[test]
  fn a_name_that_is_not_a_language_is_refused() {
    let _dir = data_dir();
    for (from, to) in [("../de", "en"), ("de", "de"), ("", "en"), ("de", "e/n")] {
      assert_eq!(need(from, to), Need::Unsupported);
    }
    assert!(downloads().is_empty());
  }

  #[tokio::test]
  async fn a_file_that_is_not_the_listed_one_is_refused() {
    let _dir = data_dir();
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::path("/good"))
      .respond_with(wiremock::ResponseTemplate::new(200).set_body_bytes(b"good"))
      .mount(&server)
      .await;
    let url = format!("{}/good", server.uri());
    let target = tempfile::tempdir().unwrap();
    let received = AtomicU64::new(0);
    let file = |sha: &str, size| RemoteFile {
      kind: "model".into(),
      location: "good".into(),
      sha256: sha.into(),
      size,
    };
    let path = target.path().join("model");
    let good = sha256_hex(b"good");
    fetch(&url, &file(&good, 4), &path, &received)
      .await
      .unwrap();
    assert_eq!(received.load(Ordering::Relaxed), 4);
    let error = fetch(&url, &file(&sha256_hex(b"other"), 4), &path, &received).await;
    assert!(error.unwrap_err().contains("hash"));
    let error = fetch(&url, &file(&good, 3), &path, &received).await;
    assert!(error.unwrap_err().contains("larger"));
  }
}
