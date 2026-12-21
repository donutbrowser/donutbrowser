//! Chromium snapshot builds from the public `chromium-browser-snapshots`
//! Cloud Storage bucket, which the Chromium project fills from its continuous
//! builders. Each revision folder holds the browser as one ZIP archive.
//!
//! The bucket publishes no checksum files and no signatures. What it does have
//! is the object metadata Cloud Storage keeps for every object: its size, its
//! MD5 and its CRC32C, computed by Cloud Storage when the object was written.
//! The download is pinned to the object generation that metadata describes,
//! and both digests are checked over the downloaded bytes. That proves the
//! file is the object Google stores, unchanged in transit; it says nothing
//! about who built it beyond "the Chromium bucket". The SHA-256 of the archive
//! is computed here and kept in the install record.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

pub const BUCKET: &str = "chromium-browser-snapshots";
const STORAGE_HOST: &str = "storage.googleapis.com";

/// One build platform of the bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SnapshotPlatform {
  /// The bucket folder that holds this platform's revisions.
  pub folder: &'static str,
  /// The browser archive in each revision folder.
  pub archive: &'static str,
}

/// The bucket folders this app installs from, by the OS and CPU names of
/// `browser_version_manager::host_platform`. Linux on ARM and Windows on ARM
/// have no browser archive in the bucket.
const PLATFORMS: [(&str, &str, SnapshotPlatform); 4] = [
  (
    "macos",
    "arm64",
    SnapshotPlatform {
      folder: "Mac_Arm",
      archive: "chrome-mac.zip",
    },
  ),
  (
    "macos",
    "x64",
    SnapshotPlatform {
      folder: "Mac",
      archive: "chrome-mac.zip",
    },
  ),
  (
    "linux",
    "x64",
    SnapshotPlatform {
      folder: "Linux_x64",
      archive: "chrome-linux.zip",
    },
  ),
  (
    "windows",
    "x64",
    SnapshotPlatform {
      folder: "Win_x64",
      archive: "chrome-win.zip",
    },
  ),
];

/// The bucket platform for an OS and CPU, or `None` when the bucket has no
/// browser for it.
pub fn platform_for(os: &str, arch: &str) -> Option<SnapshotPlatform> {
  PLATFORMS
    .iter()
    .find(|(o, a, _)| *o == os && *a == arch)
    .map(|(_, _, platform)| *platform)
}

/// The bucket platform with this folder name, as an install record keeps it.
pub fn platform_by_folder(folder: &str) -> Option<SnapshotPlatform> {
  PLATFORMS
    .iter()
    .find(|(_, _, platform)| platform.folder == folder)
    .map(|(_, _, platform)| *platform)
}

/// The bucket platform of this machine. An Intel build of the app running
/// under Rosetta 2 still takes the Apple silicon browser: Chromium's own x64
/// build is not maintained under Rosetta, and its GPU process crashes there.
pub fn host_platform() -> Option<SnapshotPlatform> {
  let (os, arch) = crate::browser_version_manager::host_platform();
  if os == "macos" && arch == "x64" && running_under_rosetta() {
    return platform_for("macos", "arm64");
  }
  platform_for(&os, &arch)
}

/// Whether this process is an x86_64 binary translated by Rosetta 2.
#[cfg(target_os = "macos")]
fn running_under_rosetta() -> bool {
  let mut translated: libc::c_int = 0;
  let mut size = std::mem::size_of::<libc::c_int>();
  // SAFETY: the name is a NUL-terminated literal and the output buffer is a
  // c_int whose size is passed alongside it.
  let found = unsafe {
    libc::sysctlbyname(
      c"sysctl.proc_translated".as_ptr(),
      (&mut translated as *mut libc::c_int).cast(),
      &mut size,
      std::ptr::null_mut(),
      0,
    )
  };
  found == 0 && translated == 1
}

#[cfg(not(target_os = "macos"))]
fn running_under_rosetta() -> bool {
  false
}

/// A revision number as the bucket names its folders: decimal digits only,
/// with surrounding whitespace (LAST_CHANGE ends with none, but a proxy may
/// add a newline) ignored. Zero and absurd lengths are refused.
pub fn parse_revision(text: &str) -> Option<u64> {
  let text = text.trim();
  if text.is_empty() || text.len() > 12 || !text.bytes().all(|b| b.is_ascii_digit()) {
    return None;
  }
  text.parse::<u64>().ok().filter(|revision| *revision > 0)
}

/// Whether a stored Chromium version names a snapshot revision. Exactly the
/// digits, nothing around them, so it is also safe as a folder name.
pub fn is_revision_version(version: &str) -> bool {
  version == version.trim() && parse_revision(version).is_some()
}

pub fn last_change_url(platform: &SnapshotPlatform) -> String {
  format!(
    "https://{STORAGE_HOST}/{BUCKET}/{}/LAST_CHANGE",
    platform.folder
  )
}

pub fn object_name(platform: &SnapshotPlatform, revision: u64) -> String {
  format!("{}/{revision}/{}", platform.folder, platform.archive)
}

/// The JSON API resource of one object; it answers with the object's metadata.
pub fn object_metadata_url(name: &str) -> String {
  format!(
    "https://{STORAGE_HOST}/storage/v1/b/{BUCKET}/o/{}",
    urlencoding::encode(name)
  )
}

/// The JSON API listing of every browser archive whose revision starts with
/// `revision_prefix`.
pub fn listing_url(platform: &SnapshotPlatform, revision_prefix: &str) -> String {
  format!(
    "https://{STORAGE_HOST}/storage/v1/b/{BUCKET}/o?prefix={}&matchGlob={}&fields=items(name)",
    urlencoding::encode(&format!("{}/{revision_prefix}", platform.folder)),
    urlencoding::encode(&format!("**/{}", platform.archive)),
  )
}

/// The metadata of one browser archive, as the install trusts it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotObject {
  pub name: String,
  pub revision: u64,
  pub size: u64,
  /// Base64 of the 16-byte MD5, exactly as Cloud Storage publishes it.
  pub md5_base64: String,
  /// Base64 of the big-endian CRC32C, exactly as Cloud Storage publishes it.
  pub crc32c_base64: String,
  pub generation: String,
  /// The download URL of exactly this generation of the object.
  pub media_link: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawObject {
  name: String,
  size: String,
  md5_hash: Option<String>,
  crc32c: Option<String>,
  generation: String,
  media_link: String,
}

/// Why an object's metadata cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub enum MetadataError {
  /// Not the JSON of an object.
  Malformed(String),
  /// The answer describes another object than the one asked for.
  WrongObject { expected: String, actual: String },
  /// A digest the verification needs is absent or not a digest.
  MissingDigest(&'static str),
  /// The download link leaves Cloud Storage.
  UntrustedLink,
}

impl std::fmt::Display for MetadataError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      MetadataError::Malformed(e) => write!(f, "object metadata is malformed: {e}"),
      MetadataError::WrongObject { expected, actual } => {
        write!(f, "metadata names {actual}, expected {expected}")
      }
      MetadataError::MissingDigest(which) => write!(f, "object metadata has no usable {which}"),
      MetadataError::UntrustedLink => write!(f, "the download link is not on Cloud Storage"),
    }
  }
}

fn decoded_len(value: &str) -> Option<usize> {
  base64::engine::general_purpose::STANDARD
    .decode(value)
    .ok()
    .map(|bytes| bytes.len())
}

/// Read the JSON API answer for `expected_name` at `revision`.
pub fn parse_object(
  json: &str,
  expected_name: &str,
  revision: u64,
) -> Result<SnapshotObject, MetadataError> {
  let raw: RawObject =
    serde_json::from_str(json).map_err(|e| MetadataError::Malformed(e.to_string()))?;
  if raw.name != expected_name {
    return Err(MetadataError::WrongObject {
      expected: expected_name.to_string(),
      actual: raw.name,
    });
  }
  let size = raw
    .size
    .parse::<u64>()
    .map_err(|e| MetadataError::Malformed(format!("size: {e}")))?;
  let md5_base64 = raw
    .md5_hash
    .filter(|value| decoded_len(value) == Some(16))
    .ok_or(MetadataError::MissingDigest("md5Hash"))?;
  let crc32c_base64 = raw
    .crc32c
    .filter(|value| decoded_len(value) == Some(4))
    .ok_or(MetadataError::MissingDigest("crc32c"))?;
  let link = url::Url::parse(&raw.media_link).map_err(|_| MetadataError::UntrustedLink)?;
  if link.scheme() != "https" || link.host_str() != Some(STORAGE_HOST) {
    return Err(MetadataError::UntrustedLink);
  }
  if raw.generation.is_empty() || !raw.generation.bytes().all(|b| b.is_ascii_digit()) {
    return Err(MetadataError::Malformed("generation".to_string()));
  }
  Ok(SnapshotObject {
    name: raw.name,
    revision,
    size,
    md5_base64,
    crc32c_base64,
    generation: raw.generation,
    media_link: raw.media_link,
  })
}

/// The newest revision at or below `at_most` among listed archive names of
/// `platform`. A name of another platform, of another archive, or whose
/// revision has a different number of digits (the listing is by text prefix,
/// so `Mac/177880/...` shows up next to `Mac/1778801/...`) is ignored.
pub fn nearest_revision(
  names: &[String],
  platform: &SnapshotPlatform,
  at_most: u64,
) -> Option<u64> {
  let digits = at_most.to_string().len();
  names
    .iter()
    .filter_map(|name| {
      let rest = name.strip_prefix(platform.folder)?.strip_prefix('/')?;
      let (revision, archive) = rest.split_once('/')?;
      (archive == platform.archive && revision.len() == digits)
        .then(|| parse_revision(revision))
        .flatten()
    })
    .filter(|revision| *revision <= at_most)
    .max()
}

/// The three digests of a downloaded archive, computed in one read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveDigests {
  pub size: u64,
  pub md5_base64: String,
  pub crc32c_base64: String,
  pub sha256_hex: String,
}

pub fn digest_reader(mut reader: impl Read) -> std::io::Result<ArchiveDigests> {
  use md5::Digest as _;
  let mut md5 = md5::Md5::new();
  let mut sha256 = sha2::Sha256::new();
  let mut crc: u32 = 0;
  let mut size: u64 = 0;
  let mut buffer = vec![0u8; 1 << 20];
  loop {
    let read = reader.read(&mut buffer)?;
    if read == 0 {
      break;
    }
    let chunk = &buffer[..read];
    md5.update(chunk);
    sha2::Digest::update(&mut sha256, chunk);
    crc = crc32c::crc32c_append(crc, chunk);
    size += read as u64;
  }
  let engine = base64::engine::general_purpose::STANDARD;
  Ok(ArchiveDigests {
    size,
    md5_base64: engine.encode(md5.finalize()),
    crc32c_base64: engine.encode(crc.to_be_bytes()),
    sha256_hex: sha2::Digest::finalize(sha256)
      .iter()
      .map(|byte| format!("{byte:02x}"))
      .collect(),
  })
}

pub fn digest_file(path: &Path) -> std::io::Result<ArchiveDigests> {
  digest_reader(std::io::BufReader::new(std::fs::File::open(path)?))
}

/// The first digest that does not match, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityMismatch {
  pub field: &'static str,
  pub expected: String,
  pub actual: String,
}

/// Check a downloaded archive against the metadata it was downloaded for:
/// size first (cheap and the most telling), then MD5, then CRC32C.
pub fn verify_digests(
  expected: &SnapshotObject,
  actual: &ArchiveDigests,
) -> Result<(), IntegrityMismatch> {
  if expected.size != actual.size {
    return Err(IntegrityMismatch {
      field: "size",
      expected: expected.size.to_string(),
      actual: actual.size.to_string(),
    });
  }
  if expected.md5_base64 != actual.md5_base64 {
    return Err(IntegrityMismatch {
      field: "md5",
      expected: expected.md5_base64.clone(),
      actual: actual.md5_base64.clone(),
    });
  }
  if expected.crc32c_base64 != actual.crc32c_base64 {
    return Err(IntegrityMismatch {
      field: "crc32c",
      expected: expected.crc32c_base64.clone(),
      actual: actual.crc32c_base64.clone(),
    });
  }
  Ok(())
}

/// Reads the bucket. Requests go through the system proxy like every other
/// download of the app.
pub struct SnapshotClient {
  client: reqwest::Client,
}

impl Default for SnapshotClient {
  fn default() -> Self {
    Self::new()
  }
}

impl SnapshotClient {
  pub fn new() -> Self {
    Self {
      client: reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new()),
    }
  }

  async fn get_text(&self, url: &str) -> Result<Option<String>, String> {
    let response = self
      .client
      .get(url)
      .send()
      .await
      .map_err(|e| crate::log_redaction::text(&e.to_string()))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
      return Ok(None);
    }
    if !response.status().is_success() {
      return Err(format!("HTTP {}", response.status().as_u16()));
    }
    response.text().await.map(Some).map_err(|e| e.to_string())
  }

  /// The revision the bucket names as the platform's newest.
  pub async fn last_change(&self, platform: &SnapshotPlatform) -> Result<u64, String> {
    let text = self
      .get_text(&last_change_url(platform))
      .await?
      .ok_or("LAST_CHANGE is missing")?;
    parse_revision(&text).ok_or_else(|| "LAST_CHANGE is not a revision".to_string())
  }

  /// The archive of one revision, or `None` when that revision has none.
  pub async fn object(
    &self,
    platform: &SnapshotPlatform,
    revision: u64,
  ) -> Result<Option<SnapshotObject>, String> {
    let name = object_name(platform, revision);
    let Some(json) = self.get_text(&object_metadata_url(&name)).await? else {
      return Ok(None);
    };
    parse_object(&json, &name, revision)
      .map(Some)
      .map_err(|e| e.to_string())
  }

  /// The newest revision that has a browser archive. LAST_CHANGE can name a
  /// revision whose build failed; then the nearest older revision with an
  /// archive in the same hundred is taken.
  pub async fn latest(&self, platform: &SnapshotPlatform) -> Result<SnapshotObject, String> {
    let last = self.last_change(platform).await?;
    if let Some(object) = self.object(platform, last).await? {
      return Ok(object);
    }
    let text = last.to_string();
    let prefix = &text[..text.len().saturating_sub(2)];
    #[derive(Deserialize)]
    struct Listing {
      #[serde(default)]
      items: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
      name: String,
    }
    let listing: Listing = self
      .get_text(&listing_url(platform, prefix))
      .await?
      .map(|json| serde_json::from_str(&json).map_err(|e| e.to_string()))
      .transpose()?
      .unwrap_or(Listing { items: Vec::new() });
    let names: Vec<String> = listing.items.into_iter().map(|item| item.name).collect();
    let revision = nearest_revision(&names, platform, last)
      .ok_or_else(|| format!("no browser archive near revision {last}"))?;
    self
      .object(platform, revision)
      .await?
      .ok_or_else(|| format!("revision {revision} has no browser archive"))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const MAC_ARM: SnapshotPlatform = SnapshotPlatform {
    folder: "Mac_Arm",
    archive: "chrome-mac.zip",
  };

  #[test]
  fn every_platform_maps_to_its_bucket_folder_and_archive() {
    assert_eq!(platform_for("macos", "arm64"), Some(MAC_ARM));
    let intel = platform_for("macos", "x64").unwrap();
    assert_eq!((intel.folder, intel.archive), ("Mac", "chrome-mac.zip"));
    let linux = platform_for("linux", "x64").unwrap();
    assert_eq!(
      (linux.folder, linux.archive),
      ("Linux_x64", "chrome-linux.zip")
    );
    let windows = platform_for("windows", "x64").unwrap();
    assert_eq!(
      (windows.folder, windows.archive),
      ("Win_x64", "chrome-win.zip")
    );
    assert_eq!(platform_for("linux", "arm64"), None);
    assert_eq!(platform_for("windows", "arm64"), None);
    assert_eq!(platform_for("plan9", "x64"), None);
    assert_eq!(platform_by_folder("Mac"), Some(intel));
    assert_eq!(platform_by_folder("Mac_Arm"), Some(MAC_ARM));
    assert_eq!(platform_by_folder("Android"), None);
  }

  #[cfg(target_os = "macos")]
  #[test]
  fn an_intel_build_under_rosetta_takes_the_apple_silicon_browser() {
    let translated = running_under_rosetta();
    println!("arch={} translated={translated}", std::env::consts::ARCH);
    let expected = if cfg!(target_arch = "aarch64") || translated {
      "Mac_Arm"
    } else {
      "Mac"
    };
    assert_eq!(host_platform().map(|p| p.folder), Some(expected));
    if cfg!(target_arch = "aarch64") {
      assert!(!translated);
    }
  }

  #[test]
  fn urls_name_the_bucket_objects() {
    assert_eq!(
      last_change_url(&MAC_ARM),
      "https://storage.googleapis.com/chromium-browser-snapshots/Mac_Arm/LAST_CHANGE"
    );
    assert_eq!(
      object_name(&MAC_ARM, 1778897),
      "Mac_Arm/1778897/chrome-mac.zip"
    );
    assert_eq!(
      object_metadata_url("Mac_Arm/1778897/chrome-mac.zip"),
      "https://storage.googleapis.com/storage/v1/b/chromium-browser-snapshots/o/Mac_Arm%2F1778897%2Fchrome-mac.zip"
    );
    let listing = listing_url(&MAC_ARM, "17788");
    assert!(listing.contains("prefix=Mac_Arm%2F17788"));
    assert!(listing.contains("matchGlob=%2A%2A%2Fchrome-mac.zip"));
  }

  #[test]
  fn revisions_are_plain_positive_numbers() {
    assert_eq!(parse_revision("1778897"), Some(1778897));
    assert_eq!(parse_revision("1778897\n"), Some(1778897));
    assert_eq!(parse_revision(""), None);
    assert_eq!(parse_revision("0"), None);
    assert_eq!(parse_revision("17788a7"), None);
    assert_eq!(parse_revision("-1"), None);
    assert_eq!(parse_revision("1234567890123"), None);
    assert!(is_revision_version("1778897"));
    assert!(!is_revision_version(" 1778897"));
    assert!(!is_revision_version("162.0.8231.0"));
    assert!(!is_revision_version("local-0123456789ab"));
    assert!(!is_revision_version("../1"));
  }

  fn object_json(name: &str, md5: Option<&str>, crc: Option<&str>, link: &str) -> String {
    let mut object = serde_json::json!({
      "kind": "storage#object",
      "name": name,
      "bucket": BUCKET,
      "generation": "1797845052237488",
      "size": "189987552",
      "mediaLink": link,
    });
    if let Some(md5) = md5 {
      object["md5Hash"] = md5.into();
    }
    if let Some(crc) = crc {
      object["crc32c"] = crc.into();
    }
    object.to_string()
  }

  const LINK: &str = "https://storage.googleapis.com/download/storage/v1/b/chromium-browser-snapshots/o/Mac_Arm%2F1778897%2Fchrome-mac.zip?generation=1797845052237488&alt=media";

  #[test]
  fn object_metadata_is_read_with_both_digests() {
    let name = "Mac_Arm/1778897/chrome-mac.zip";
    let json = object_json(
      name,
      Some("hk7bqQT4H0EGncQ9IEXEgA=="),
      Some("SMGUhw=="),
      LINK,
    );
    let object = parse_object(&json, name, 1778897).unwrap();
    assert_eq!(object.size, 189987552);
    assert_eq!(object.md5_base64, "hk7bqQT4H0EGncQ9IEXEgA==");
    assert_eq!(object.crc32c_base64, "SMGUhw==");
    assert_eq!(object.generation, "1797845052237488");
    assert_eq!(object.media_link, LINK);
  }

  #[test]
  fn object_metadata_without_a_usable_digest_or_from_elsewhere_is_refused() {
    let name = "Mac_Arm/1778897/chrome-mac.zip";
    assert_eq!(
      parse_object(&object_json(name, None, Some("SMGUhw=="), LINK), name, 1),
      Err(MetadataError::MissingDigest("md5Hash"))
    );
    assert_eq!(
      parse_object(
        &object_json(name, Some("hk7bqQT4H0EGncQ9IEXEgA=="), None, LINK),
        name,
        1
      ),
      Err(MetadataError::MissingDigest("crc32c"))
    );
    // A digest of the wrong length is no digest.
    assert_eq!(
      parse_object(
        &object_json(name, Some("aGVsbG8="), Some("SMGUhw=="), LINK),
        name,
        1
      ),
      Err(MetadataError::MissingDigest("md5Hash"))
    );
    assert_eq!(
      parse_object(
        &object_json(
          name,
          Some("hk7bqQT4H0EGncQ9IEXEgA=="),
          Some("SMGUhw=="),
          "https://example.com/chrome-mac.zip"
        ),
        name,
        1
      ),
      Err(MetadataError::UntrustedLink)
    );
    assert_eq!(
      parse_object(
        &object_json(
          name,
          Some("hk7bqQT4H0EGncQ9IEXEgA=="),
          Some("SMGUhw=="),
          "http://storage.googleapis.com/x"
        ),
        name,
        1
      ),
      Err(MetadataError::UntrustedLink)
    );
    assert!(matches!(
      parse_object(
        &object_json(
          "Mac/1/chrome-mac.zip",
          Some("hk7bqQT4H0EGncQ9IEXEgA=="),
          Some("SMGUhw=="),
          LINK
        ),
        name,
        1
      ),
      Err(MetadataError::WrongObject { .. })
    ));
    assert!(matches!(
      parse_object("<html>", name, 1),
      Err(MetadataError::Malformed(_))
    ));
  }

  #[test]
  fn the_nearest_older_revision_with_an_archive_is_found() {
    let names: Vec<String> = [
      "Mac_Arm/177880/chrome-mac.zip",
      "Mac_Arm/1778801/chrome-mac.zip",
      "Mac_Arm/1778850/chrome-mac.zip",
      "Mac_Arm/1778899/chrome-mac.zip",
      "Mac_Arm/1778860/content-shell.zip",
      "Mac/1778870/chrome-mac.zip",
    ]
    .iter()
    .map(|name| name.to_string())
    .collect();
    assert_eq!(nearest_revision(&names, &MAC_ARM, 1778897), Some(1778850));
    assert_eq!(nearest_revision(&names, &MAC_ARM, 1778899), Some(1778899));
    assert_eq!(nearest_revision(&names, &MAC_ARM, 1778800), None);
    assert_eq!(nearest_revision(&[], &MAC_ARM, 1778897), None);
  }

  #[test]
  fn digests_match_known_values() {
    let digests = digest_reader(&b"The quick brown fox jumps over the lazy dog"[..]).unwrap();
    assert_eq!(digests.size, 43);
    // MD5 9e107d9d372bb6826bd81d3542a419d6
    assert_eq!(digests.md5_base64, "nhB9nTcrtoJr2B01QqQZ1g==");
    // CRC32C 0x22620404
    assert_eq!(digests.crc32c_base64, "ImIEBA==");
    assert_eq!(
      digests.sha256_hex,
      "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
    );
    // The CRC32C check value of the Castagnoli polynomial.
    let check = digest_reader(&b"123456789"[..]).unwrap();
    assert_eq!(
      base64::engine::general_purpose::STANDARD
        .decode(&check.crc32c_base64)
        .unwrap(),
      0xE306_9283u32.to_be_bytes()
    );
  }

  fn expected_for(data: &[u8]) -> SnapshotObject {
    let digests = digest_reader(data).unwrap();
    SnapshotObject {
      name: "Mac_Arm/1/chrome-mac.zip".to_string(),
      revision: 1,
      size: digests.size,
      md5_base64: digests.md5_base64,
      crc32c_base64: digests.crc32c_base64,
      generation: "1".to_string(),
      media_link: LINK.to_string(),
    }
  }

  #[test]
  fn verification_names_the_first_digest_that_differs() {
    let data = b"archive bytes".to_vec();
    let expected = expected_for(&data);
    assert_eq!(
      verify_digests(&expected, &digest_reader(&data[..]).unwrap()),
      Ok(())
    );

    // Same length, one byte flipped: size passes, MD5 catches it.
    let mut flipped = data.clone();
    flipped[0] ^= 1;
    let mismatch = verify_digests(&expected, &digest_reader(&flipped[..]).unwrap()).unwrap_err();
    assert_eq!(mismatch.field, "md5");

    let truncated = &data[..data.len() - 1];
    let mismatch = verify_digests(&expected, &digest_reader(truncated).unwrap()).unwrap_err();
    assert_eq!(mismatch.field, "size");

    // A metadata record whose CRC32C alone is wrong is caught by CRC32C.
    let mut wrong_crc = expected.clone();
    wrong_crc.crc32c_base64 = "AAAAAA==".to_string();
    let mismatch = verify_digests(&wrong_crc, &digest_reader(&data[..]).unwrap()).unwrap_err();
    assert_eq!(mismatch.field, "crc32c");
  }

  #[test]
  fn a_file_is_digested_like_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.zip");
    std::fs::write(&path, b"123456789").unwrap();
    assert_eq!(
      digest_file(&path).unwrap(),
      digest_reader(&b"123456789"[..]).unwrap()
    );
  }
}
