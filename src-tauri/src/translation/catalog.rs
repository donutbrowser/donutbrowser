//! Which translation models exist, from the public list of Mozilla's server.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const RECORDS_URL: &str = "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/translations-models/records";
const ATTACHMENTS_URL: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";
const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Models after this major version can need a newer engine than `ENGINE`.
const MAX_MAJOR_VERSION: u32 = 2;
/// Every other language is translated through this one.
pub const PIVOT: &str = "en";

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteFile {
  /// The name on this device: one of `FILE_TYPES`.
  pub kind: String,
  pub location: String,
  pub sha256: String,
  pub size: u64,
}

/// The engine that `bergamot-translator.js` in the extension belongs to. The
/// two change together, so its hash is fixed here and not read from the list.
pub fn engine() -> RemoteFile {
  RemoteFile {
    kind: "engine.wasm".into(),
    location: "main-workspace/translations-wasm/05082c31-aee8-4249-9e01-c1865afd7520.wasm".into(),
    sha256: "a3a89d9ad0a4ed8f27bf3e403701b23f5709816f6376438503f2fa5b0182c2dc".into(),
    size: 4_960_506,
  }
}

/// The files of a model. A name from the server never becomes a path.
pub const FILE_TYPES: [&str; 5] = ["model", "lex", "vocab", "srcvocab", "trgvocab"];

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
  pub version: String,
  /// How the engine must multiply this model's numbers.
  pub precision: &'static str,
  pub files: Vec<RemoteFile>,
}

/// The newest model of each direction.
#[derive(Debug, Default)]
pub struct Catalog(BTreeMap<(String, String), Model>);

#[derive(Deserialize)]
struct Records {
  data: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
  from_lang: String,
  to_lang: String,
  version: String,
  file_type: String,
  name: String,
  #[serde(default, rename = "filter_expression")]
  filter: Option<String>,
  attachment: Attachment,
}

#[derive(Deserialize)]
struct Attachment {
  hash: String,
  size: u64,
  location: String,
}

/// `1.0` and `2.1` are released. `2.0a1` is not.
fn released_version(version: &str) -> Option<(u32, u32)> {
  let (major, minor) = version.split_once('.')?;
  Some((major.parse().ok()?, minor.parse().ok()?))
}

/// The list marks each record with the browsers it is for. These two marks
/// include a released desktop browser.
fn is_for_desktop(filter: Option<&str>) -> bool {
  matches!(
    filter.unwrap_or_default().trim(),
    "" | "env.appinfo.OS != 'Android' || env.channel != 'release'"
  )
}

pub fn is_language_code(code: &str) -> bool {
  (2..=12).contains(&code.len())
    && code
      .bytes()
      .all(|byte| byte.is_ascii_alphabetic() || byte == b'-')
}

impl Catalog {
  fn parse(bytes: &[u8]) -> Result<Self, String> {
    let records: Records = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut models: BTreeMap<(String, String), Model> = BTreeMap::new();
    // A record of a shape this version does not know is not an error.
    for record in records
      .data
      .into_iter()
      .filter_map(|value| serde_json::from_value::<Record>(value).ok())
    {
      let Some(version) = released_version(&record.version) else {
        continue;
      };
      if version.0 > MAX_MAJOR_VERSION
        || !is_for_desktop(record.filter.as_deref())
        || !FILE_TYPES.contains(&record.file_type.as_str())
        || !is_language_code(&record.from_lang)
        || !is_language_code(&record.to_lang)
      {
        continue;
      }
      let model = models
        .entry((record.from_lang, record.to_lang))
        .or_insert_with(|| Model {
          version: record.version.clone(),
          precision: "",
          files: Vec::new(),
        });
      let known = released_version(&model.version);
      if Some(version) < known {
        continue;
      }
      if Some(version) > known {
        model.version = record.version;
        model.files.clear();
      }
      if record.file_type == "model" {
        model.precision = if record.name.ends_with("intgemm8.bin") {
          "int8shiftAll"
        } else {
          "int8shiftAlphaAll"
        };
      }
      if model.files.iter().all(|file| file.kind != record.file_type) {
        model.files.push(RemoteFile {
          kind: record.file_type,
          location: record.attachment.location,
          sha256: record.attachment.hash,
          size: record.attachment.size,
        });
      }
    }
    models.retain(|_, model| {
      let has = |kind| model.files.iter().any(|file| file.kind == kind);
      has("model") && (has("vocab") || (has("srcvocab") && has("trgvocab")))
    });
    if models.is_empty() {
      return Err("the list has no usable model".into());
    }
    Ok(Self(models))
  }

  pub fn model(&self, from: &str, to: &str) -> Option<&Model> {
    self.0.get(&(from.to_string(), to.to_string()))
  }

  /// The languages a page can be translated to.
  pub fn languages(&self) -> Vec<String> {
    let mut languages: Vec<String> = self
      .0
      .keys()
      .filter(|(from, _)| from == PIVOT)
      .map(|(_, to)| to.clone())
      .collect();
    languages.push(PIVOT.to_string());
    languages.sort();
    languages
  }
}

/// The directions that lead from one language to the other.
pub fn route(from: &str, to: &str) -> Vec<(String, String)> {
  let step = |from: &str, to: &str| (from.to_string(), to.to_string());
  if from == PIVOT || to == PIVOT {
    vec![step(from, to)]
  } else {
    vec![step(from, PIVOT), step(PIVOT, to)]
  }
}

pub fn attachment_url(location: &str) -> String {
  #[cfg(feature = "e2e")]
  if let Some(base) = e2e_base_url() {
    return format!("{base}/{location}");
  }
  format!("{ATTACHMENTS_URL}{location}")
}

fn records_url() -> String {
  #[cfg(feature = "e2e")]
  if let Some(base) = e2e_base_url() {
    return format!("{base}/records");
  }
  RECORDS_URL.to_string()
}

#[cfg(feature = "e2e")]
fn e2e_base_url() -> Option<String> {
  std::env::var("DONUT_E2E_TRANSLATION_BASE_URL")
    .ok()
    .filter(|base| !base.is_empty())
}

fn cache_path() -> PathBuf {
  super::dir().join("catalog.json")
}

/// The list as last downloaded, however old.
pub fn cached() -> Option<Catalog> {
  Catalog::parse(&std::fs::read(cache_path()).ok()?).ok()
}

fn is_fresh() -> bool {
  std::fs::metadata(cache_path())
    .and_then(|metadata| metadata.modified())
    .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age < MAX_AGE))
}

/// The list, downloaded when the copy here is a day old. An old copy is used
/// when the server does not answer.
pub async fn current(client: &reqwest::Client) -> Result<Catalog, String> {
  if is_fresh() {
    if let Some(catalog) = cached() {
      return Ok(catalog);
    }
  }
  match download(client).await {
    Ok(catalog) => Ok(catalog),
    Err(e) => cached().ok_or(e),
  }
}

async fn download(client: &reqwest::Client) -> Result<Catalog, String> {
  let bytes = client
    .get(records_url())
    .send()
    .await
    .and_then(reqwest::Response::error_for_status)
    .map_err(|e| e.to_string())?
    .bytes()
    .await
    .map_err(|e| e.to_string())?;
  let catalog = Catalog::parse(&bytes)?;
  std::fs::create_dir_all(super::dir())
    .and_then(|()| super::write_file(&cache_path(), &bytes))
    .map_err(|e| e.to_string())?;
  Ok(catalog)
}

static REFRESHING: AtomicBool = AtomicBool::new(false);

/// Download the list unless this device has a fresh one.
pub fn refresh_in_background() {
  if is_fresh() || REFRESHING.swap(true, Ordering::AcqRel) {
    return;
  }
  tokio::spawn(async {
    static FAILURES: crate::log_streak::Streak =
      crate::log_streak::Streak::new("translation::catalog", "Translation model list download");
    match download(&super::models::CLIENT).await {
      Ok(_) => FAILURES.succeeded(),
      Err(e) => {
        FAILURES.failed(&e);
        // The settings page asks each second.
        tokio::time::sleep(Duration::from_secs(10)).await;
      }
    }
    REFRESHING.store(false, Ordering::Release);
  });
}

#[cfg(test)]
mod tests {
  use super::*;

  fn record(from: &str, to: &str, version: &str, kind: &str, bytes: &[u8]) -> serde_json::Value {
    serde_json::json!({
      "fromLang": from, "toLang": to, "version": version, "fileType": kind,
      "name": format!("{kind}.{from}{to}.intgemm.alphas.bin"), "filter_expression": "",
      "attachment": {
        "hash": super::super::models::sha256_hex(bytes),
        "size": bytes.len(),
        "location": format!("{from}{to}-{version}-{kind}"),
      },
    })
  }

  fn parse(records: Vec<serde_json::Value>) -> Result<Catalog, String> {
    Catalog::parse(&serde_json::to_vec(&serde_json::json!({ "data": records })).unwrap())
  }

  fn with(mut record: serde_json::Value, key: &str, value: &str) -> serde_json::Value {
    record[key] = value.into();
    record
  }

  #[test]
  fn the_newest_released_desktop_model_wins() {
    let mut records = Vec::new();
    for version in ["2.0", "1.0", "2.10", "2.9", "2.11a1", "3.0"] {
      records.push(record("de", "en", version, "model", b"m"));
      records.push(record("de", "en", version, "vocab", b"v"));
    }
    for kind in ["model", "vocab"] {
      records.push(with(
        record("de", "en", "2.12", kind, b"x"),
        "filter_expression",
        "env.appinfo.OS == 'Android' ",
      ));
    }
    let catalog = parse(records).unwrap();
    let model = catalog.model("de", "en").unwrap();
    assert_eq!(model.version, "2.10");
    assert_eq!(model.files.len(), 2);
    assert_eq!(model.precision, "int8shiftAlphaAll");
  }

  #[test]
  fn records_that_cannot_be_used_are_left_out() {
    let catalog = parse(vec![
      record("de", "en", "1.0", "model", b"m"),
      record("en", "fr", "1.0", "model", b"m"),
      record("en", "fr", "1.0", "vocab", b"v"),
      record("en", "fr", "1.0", "../../escape", b"v"),
      record("../x", "en", "1.0", "model", b"m"),
      serde_json::json!({ "another": "shape" }),
    ])
    .unwrap();
    assert!(catalog.model("de", "en").is_none(), "it has no vocabulary");
    assert_eq!(catalog.model("en", "fr").unwrap().files.len(), 2);
    assert_eq!(catalog.languages(), ["en", "fr"]);
    assert!(parse(vec![]).is_err());
  }

  #[test]
  fn two_languages_meet_in_english() {
    let step = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(route("de", "en"), [step("de", "en")]);
    assert_eq!(route("en", "ru"), [step("en", "ru")]);
    assert_eq!(route("de", "ru"), [step("de", "en"), step("en", "ru")]);
  }
}
