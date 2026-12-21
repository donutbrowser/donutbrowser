//! Chromium installs on disk: the record each install keeps beside its files,
//! where the executable is, what signature it carries, and a Chromium already
//! on the machine registered by path.

use super::snapshots::{ArchiveDigests, SnapshotObject};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// The install record, in the version folder next to the unpacked browser.
pub const RECORD_FILE: &str = "engine-install.json";

const LOCAL_PREFIX: &str = "local-";
const LOCAL_ID_HEX: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallSource {
  /// Downloaded from the snapshot bucket and verified against its metadata.
  Snapshot,
  /// A Chromium the user already has, used where it is.
  Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureStatus {
  /// `codesign --verify` passed and the signature names a signing authority.
  Signed,
  /// An ad-hoc signature: it covers the code, but names no one. Chromium
  /// snapshots are built this way, so their origin is not signature-verified.
  Adhoc,
  Unsigned,
  /// Signed, and the signature does not verify.
  Invalid,
  /// No signature check on this platform, or the tool was not available.
  NotChecked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureCheck {
  pub status: SignatureStatus,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub authority: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub team_id: Option<String>,
  /// What the tool said, for the info view.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub detail: Option<String>,
}

/// Where a snapshot install came from and what was checked on the way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotProvenance {
  pub platform: String,
  pub revision: u64,
  pub object: String,
  pub generation: String,
  pub url: String,
  pub archive_size: u64,
  /// As Cloud Storage publishes them, and as they matched the download.
  pub archive_md5: String,
  pub archive_crc32c: String,
  /// Computed here over the downloaded archive.
  pub archive_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallRecord {
  pub engine: String,
  pub version: String,
  pub source: InstallSource,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub snapshot: Option<SnapshotProvenance>,
  /// A local install: the absolute path of its executable. A snapshot: the
  /// executable's path inside the version folder.
  pub executable: String,
  /// A snapshot: SHA-256 over every unpacked file (see `tree_digest`). A
  /// local install: SHA-256 of its executable file.
  pub files_sha256: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub browser_version: Option<String>,
  pub signature: SignatureCheck,
  pub installed_at: u64,
}

pub fn read_record(install_dir: &Path) -> Option<InstallRecord> {
  let text = std::fs::read_to_string(install_dir.join(RECORD_FILE)).ok()?;
  serde_json::from_str(&text).ok()
}

pub fn write_record(install_dir: &Path, record: &InstallRecord) -> std::io::Result<()> {
  let json = serde_json::to_vec_pretty(record).map_err(std::io::Error::other)?;
  let temporary = install_dir.join(format!("{RECORD_FILE}.tmp"));
  std::fs::write(&temporary, json)?;
  std::fs::rename(&temporary, install_dir.join(RECORD_FILE))
}

/// A registered local Chromium: `local-` and 12 lowercase hex digits.
pub fn is_local_version(version: &str) -> bool {
  version.strip_prefix(LOCAL_PREFIX).is_some_and(|id| {
    id.len() == LOCAL_ID_HEX && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
  })
}

/// A Chromium version this app can hold: a snapshot revision or a local id.
/// Both are safe as a folder name.
pub fn is_valid_version(version: &str) -> bool {
  super::snapshots::is_revision_version(version) || is_local_version(version)
}

/// The id of a local Chromium, stable for its path.
pub fn local_version_id(executable: &Path) -> String {
  use sha2::Digest as _;
  let digest = sha2::Sha256::digest(executable.to_string_lossy().as_bytes());
  let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
  format!("{LOCAL_PREFIX}{}", &hex[..LOCAL_ID_HEX])
}

/// The folder a snapshot archive unpacks into, which extraction may or may
/// not have taken away.
fn archive_folder() -> &'static str {
  if cfg!(target_os = "macos") {
    "chrome-mac"
  } else if cfg!(target_os = "windows") {
    "chrome-win"
  } else {
    "chrome-linux"
  }
}

fn snapshot_executable_in(install_dir: &Path) -> Option<PathBuf> {
  [
    install_dir.to_path_buf(),
    install_dir.join(archive_folder()),
  ]
  .into_iter()
  .find_map(|base| {
    #[cfg(target_os = "macos")]
    let executable = base
      .join("Chromium.app")
      .join("Contents")
      .join("MacOS")
      .join("Chromium");
    #[cfg(target_os = "windows")]
    let executable = base.join("chrome.exe");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let executable = base.join("chrome");
    #[cfg(target_os = "windows")]
    let whole = executable.is_file() && crate::browser::has_sibling_dll(&executable);
    #[cfg(not(target_os = "windows"))]
    let whole = executable.is_file();
    whole.then_some(executable)
  })
}

/// The executable of the Chromium install in `install_dir`.
pub fn chromium_executable_in(install_dir: &Path) -> Result<PathBuf, String> {
  if let Some(record) = read_record(install_dir) {
    if record.source == InstallSource::Local {
      let executable = PathBuf::from(&record.executable);
      return if executable.is_file() {
        Ok(executable)
      } else {
        Err(format!(
          "the registered Chromium is gone: {}",
          executable.display()
        ))
      };
    }
  }
  snapshot_executable_in(install_dir)
    .ok_or_else(|| format!("no Chromium executable in {}", install_dir.display()))
}

/// The browser behind `--version` output: its product name and version
/// (`Chromium 162.0.8231.0` -> `("Chromium", "162.0.8231.0")`).
pub fn parse_version_output(output: &str) -> Option<(String, String)> {
  let line = output
    .lines()
    .map(str::trim)
    .find(|line| !line.is_empty())?;
  let words: Vec<&str> = line.split_whitespace().collect();
  let index = words.iter().position(|word| {
    let parts: Vec<&str> = word.split('.').collect();
    parts.len() >= 2
      && parts
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
  })?;
  let product = words[..index].join(" ");
  (!product.is_empty()).then(|| (product, words[index].to_string()))
}

/// Whether a product name is open-source Chromium, and not Google Chrome or
/// Chrome for Testing, whose binaries are not open-source licensed.
pub fn is_chromium_product(product: &str) -> bool {
  let product = product.trim().to_ascii_lowercase();
  product == "chromium" || product.starts_with("chromium ")
}

/// Run `executable --version` and read what it prints. Windows builds of
/// Chromium print nothing (they are GUI programs); there the version is the
/// name of the folder beside the executable that holds its resources.
pub fn detect_browser_version(executable: &Path) -> Option<(String, String)> {
  if cfg!(target_os = "windows") {
    let dir = executable.parent()?;
    let version = std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
      let name = entry.file_name().to_string_lossy().to_string();
      (entry.path().is_dir() && parse_version_output(&format!("x {name}")).is_some())
        .then_some(name)
    })?;
    return Some(("Chromium".to_string(), version));
  }
  let mut child = std::process::Command::new(executable)
    .arg("--version")
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null())
    .spawn()
    .ok()?;
  // An Intel build's first start under Rosetta 2 is translated first, which
  // takes far longer than the answer itself.
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
  loop {
    match child.try_wait() {
      Ok(Some(_)) => break,
      Ok(None) if std::time::Instant::now() < deadline => {
        std::thread::sleep(std::time::Duration::from_millis(50));
      }
      _ => {
        let _ = child.kill();
        let _ = child.wait();
        return None;
      }
    }
  }
  let mut output = String::new();
  std::io::Read::read_to_string(&mut child.stdout.take()?, &mut output).ok()?;
  parse_version_output(&output)
}

/// What `codesign` said, as a signature status. `verify_ok` and
/// `verify_output` are from `codesign --verify --strict`, `display_output`
/// from `codesign -dvv` (both write to stderr).
pub fn classify_codesign(
  verify_ok: bool,
  verify_output: &str,
  display_output: &str,
) -> SignatureCheck {
  let field = |name: &str| {
    display_output
      .lines()
      .find_map(|line| line.strip_prefix(name))
      .map(|value| value.trim().to_string())
      .filter(|value| !value.is_empty() && value != "not set")
  };
  let detail = Some(if verify_ok {
    "codesign --verify --strict: valid".to_string()
  } else {
    let said: Vec<&str> = verify_output
      .lines()
      .map(str::trim)
      .filter(|line| !line.is_empty())
      .collect();
    format!(
      "codesign --verify --strict: {}",
      if said.is_empty() {
        "failed".to_string()
      } else {
        said.join("; ")
      }
    )
  });
  if display_output.contains("not signed at all") || verify_output.contains("not signed at all") {
    return SignatureCheck {
      status: SignatureStatus::Unsigned,
      authority: None,
      team_id: None,
      detail,
    };
  }
  let authority = field("Authority=");
  let status = if display_output.contains("Signature=adhoc") {
    SignatureStatus::Adhoc
  } else if verify_ok && authority.is_some() {
    SignatureStatus::Signed
  } else {
    SignatureStatus::Invalid
  };
  SignatureCheck {
    status,
    authority,
    team_id: field("TeamIdentifier="),
    detail,
  }
}

/// The code signature of `executable`: on macOS what `codesign` says about
/// the app bundle around it. Elsewhere nothing is checked, and the result
/// says so.
pub fn check_signature(executable: &Path) -> SignatureCheck {
  if !cfg!(target_os = "macos") {
    return SignatureCheck {
      status: SignatureStatus::NotChecked,
      authority: None,
      team_id: None,
      detail: Some("no code signature check on this platform".to_string()),
    };
  }
  let target = executable
    .ancestors()
    .find(|path| path.extension().is_some_and(|ext| ext == "app"))
    .unwrap_or(executable);
  let run = |args: &[&str]| {
    std::process::Command::new("/usr/bin/codesign")
      .args(args)
      .arg(target)
      .output()
  };
  match (
    run(&["--verify", "--strict", "--verbose=2"]),
    run(&["-dvv"]),
  ) {
    (Ok(verify), Ok(display)) => classify_codesign(
      verify.status.success(),
      &String::from_utf8_lossy(&verify.stderr),
      &String::from_utf8_lossy(&display.stderr),
    ),
    (Err(e), _) | (_, Err(e)) => SignatureCheck {
      status: SignatureStatus::NotChecked,
      authority: None,
      team_id: None,
      detail: Some(format!("codesign could not run: {e}")),
    },
  }
}

/// SHA-256 over an unpacked install: one line per file (`f <path> <sha256>`)
/// or symlink (`l <path> <target>`), sorted by path, with the install record
/// and the install marker left out. Any changed, added or removed file
/// changes it.
pub fn tree_digest(root: &Path) -> std::io::Result<String> {
  use sha2::Digest as _;
  fn walk(root: &Path, dir: &Path, lines: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
      let entry = entry?;
      let path = entry.path();
      let relative = path
        .strip_prefix(root)
        .map_err(std::io::Error::other)?
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
      if dir == root
        && (relative == RECORD_FILE
          || relative == format!("{RECORD_FILE}.tmp")
          || relative == crate::browser::INSTALLING_MARKER)
      {
        continue;
      }
      let kind = entry.file_type()?;
      if kind.is_symlink() {
        let target = std::fs::read_link(&path)?;
        lines.push(format!("l {relative} {}", target.to_string_lossy()));
      } else if kind.is_dir() {
        walk(root, &path, lines)?;
      } else {
        let digest = super::snapshots::digest_file(&path)?;
        lines.push(format!("f {relative} {}", digest.sha256_hex));
      }
    }
    Ok(())
  }
  let mut lines = Vec::new();
  walk(root, root, &mut lines)?;
  lines.sort();
  let mut hasher = sha2::Sha256::new();
  for line in &lines {
    hasher.update(line.as_bytes());
    hasher.update(b"\n");
  }
  Ok(
    hasher
      .finalize()
      .iter()
      .map(|b| format!("{b:02x}"))
      .collect(),
  )
}

fn now_secs() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|d| d.as_secs())
    .unwrap_or(0)
}

/// Write the record of a snapshot that was just verified and unpacked into
/// `install_dir`. Blocking: it hashes every unpacked file.
pub fn record_snapshot_install(
  install_dir: &Path,
  version: &str,
  platform_folder: &str,
  object: &SnapshotObject,
  digests: &ArchiveDigests,
) -> Result<InstallRecord, String> {
  let executable =
    snapshot_executable_in(install_dir).ok_or("no Chromium executable after unpacking")?;
  let files_sha256 = tree_digest(install_dir).map_err(|e| format!("hashing the install: {e}"))?;
  let record = InstallRecord {
    engine: "chromium".to_string(),
    version: version.to_string(),
    source: InstallSource::Snapshot,
    snapshot: Some(SnapshotProvenance {
      platform: platform_folder.to_string(),
      revision: object.revision,
      object: object.name.clone(),
      generation: object.generation.clone(),
      url: object.media_link.clone(),
      archive_size: digests.size,
      archive_md5: digests.md5_base64.clone(),
      archive_crc32c: digests.crc32c_base64.clone(),
      archive_sha256: digests.sha256_hex.clone(),
    }),
    executable: executable
      .strip_prefix(install_dir)
      .unwrap_or(&executable)
      .to_string_lossy()
      .to_string(),
    files_sha256,
    browser_version: detect_browser_version(&executable).map(|(_, version)| version),
    signature: check_signature(&executable),
    installed_at: now_secs(),
  };
  write_record(install_dir, &record).map_err(|e| format!("writing the install record: {e}"))?;
  Ok(record)
}

/// The executable a user pointed at: the file itself, or on macOS the main
/// executable of an `.app` bundle.
pub fn resolve_local_executable(path: &Path) -> Option<PathBuf> {
  if path.is_dir() && path.extension().is_some_and(|ext| ext == "app") {
    let macos = path.join("Contents").join("MacOS");
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let named = macos.join(&stem);
    if named.is_file() {
      return Some(named);
    }
    return std::fs::read_dir(&macos)
      .ok()?
      .flatten()
      .map(|entry| entry.path())
      .find(|candidate| candidate.is_file());
  }
  path.is_file().then(|| path.to_path_buf())
}

/// Why a path is not a Chromium this app can use.
#[derive(Debug, PartialEq, Eq)]
pub enum LocalRefusal {
  /// Not an executable file, or it would not say what it is.
  Invalid(String),
  /// A browser that is not open-source Chromium.
  NotChromium(String),
}

/// Check that `path` is a Chromium and record it under `binaries_dir`.
/// Blocking: it runs the executable once with `--version`.
pub fn register_local(binaries_dir: &Path, path: &Path) -> Result<InstallRecord, LocalRefusal> {
  if !path.is_absolute() {
    return Err(LocalRefusal::Invalid(
      "the path is not absolute".to_string(),
    ));
  }
  let executable = resolve_local_executable(path)
    .ok_or_else(|| LocalRefusal::Invalid("no executable at this path".to_string()))?;
  let executable = dunce::canonicalize(&executable)
    .map_err(|e| LocalRefusal::Invalid(format!("the path cannot be read: {e}")))?;
  if cfg!(target_os = "windows") {
    let lowered = executable.to_string_lossy().to_ascii_lowercase();
    if lowered.contains("\\google\\chrome") || lowered.contains("chrome for testing") {
      return Err(LocalRefusal::NotChromium("Google Chrome".to_string()));
    }
  }
  let (product, browser_version) = detect_browser_version(&executable)
    .ok_or_else(|| LocalRefusal::Invalid("it did not report a browser version".to_string()))?;
  if !is_chromium_product(&product) {
    return Err(LocalRefusal::NotChromium(product));
  }
  let version = local_version_id(&executable);
  let install_dir = binaries_dir.join("chromium").join(&version);
  std::fs::create_dir_all(&install_dir)
    .map_err(|e| LocalRefusal::Invalid(format!("the install folder cannot be made: {e}")))?;
  let record = InstallRecord {
    engine: "chromium".to_string(),
    version,
    source: InstallSource::Local,
    snapshot: None,
    executable: executable.to_string_lossy().to_string(),
    files_sha256: super::snapshots::digest_file(&executable)
      .map_err(|e| LocalRefusal::Invalid(format!("the executable cannot be read: {e}")))?
      .sha256_hex,
    browser_version: Some(browser_version),
    signature: check_signature(&executable),
    installed_at: now_secs(),
  };
  write_record(&install_dir, &record)
    .map_err(|e| LocalRefusal::Invalid(format!("the install record cannot be written: {e}")))?;
  Ok(record)
}

/// Whether a symlink at `link` (relative to the extraction root) pointing at
/// `target` stays inside the root. Absolute targets never do.
/// Only Unix extraction restores symlinks; the tests cover every platform.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn symlink_stays_inside(link: &Path, target: &Path) -> bool {
  let mut depth: Vec<&std::ffi::OsStr> = Vec::new();
  if let Some(parent) = link.parent() {
    for part in parent.components() {
      match part {
        Component::Normal(name) => depth.push(name),
        Component::CurDir => {}
        _ => return false,
      }
    }
  }
  for part in target.components() {
    match part {
      Component::Normal(name) => depth.push(name),
      Component::CurDir => {}
      Component::ParentDir => {
        if depth.pop().is_none() {
          return false;
        }
      }
      Component::RootDir | Component::Prefix(_) => return false,
    }
  }
  true
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn version_ids_are_revisions_or_local_ids_only() {
    assert!(is_valid_version("1778897"));
    assert!(is_valid_version("local-0123456789ab"));
    assert!(!is_valid_version("local-0123456789AB"));
    assert!(!is_valid_version("local-0123"));
    assert!(!is_valid_version("local-../../etc"));
    assert!(!is_valid_version("158.0.8127.39"));
    assert!(!is_valid_version(""));
    let id = local_version_id(Path::new(
      "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ));
    assert!(is_local_version(&id), "{id}");
    assert_eq!(
      id,
      local_version_id(Path::new(
        "/Applications/Chromium.app/Contents/MacOS/Chromium"
      ))
    );
    assert_ne!(id, local_version_id(Path::new("/usr/bin/chromium")));
  }

  #[test]
  fn version_output_names_the_product_and_version() {
    assert_eq!(
      parse_version_output("Chromium 162.0.8231.0 \n"),
      Some(("Chromium".to_string(), "162.0.8231.0".to_string()))
    );
    assert_eq!(
      parse_version_output("Chromium 131.0.6778.85 built on Debian GNU/Linux 12 (bookworm)"),
      Some(("Chromium".to_string(), "131.0.6778.85".to_string()))
    );
    assert_eq!(
      parse_version_output("Google Chrome 131.0.6778.85"),
      Some(("Google Chrome".to_string(), "131.0.6778.85".to_string()))
    );
    assert_eq!(
      parse_version_output("Google Chrome for Testing 131.0.6778.85"),
      Some((
        "Google Chrome for Testing".to_string(),
        "131.0.6778.85".to_string()
      ))
    );
    assert_eq!(parse_version_output(""), None);
    assert_eq!(parse_version_output("162.0.8231.0"), None);
    assert_eq!(parse_version_output("usage: foo [--bar]"), None);
  }

  #[test]
  fn only_chromium_counts_as_chromium() {
    assert!(is_chromium_product("Chromium"));
    assert!(is_chromium_product("chromium"));
    assert!(!is_chromium_product("Google Chrome"));
    assert!(!is_chromium_product("Google Chrome for Testing"));
    assert!(!is_chromium_product("Chromium-ish"));
    assert!(!is_chromium_product("Brave Browser"));
  }

  #[test]
  fn codesign_output_is_classified_honestly() {
    // A Chromium snapshot: linker-signed ad hoc, and the strict check fails.
    let snapshot = classify_codesign(
      false,
      "Chromium.app: code has no resources but signature indicates they must be present\n",
      "Executable=/x/Chromium.app/Contents/MacOS/Chromium\nIdentifier=Chromium\nSignature=adhoc\nTeamIdentifier=not set\n",
    );
    assert_eq!(snapshot.status, SignatureStatus::Adhoc);
    assert_eq!(snapshot.team_id, None);
    assert!(snapshot.detail.unwrap().contains("code has no resources"));

    let signed = classify_codesign(
      true,
      "Chromium.app: valid on disk\nChromium.app: satisfies its Designated Requirement\n",
      "Authority=Developer ID Application: Example (ABCDE12345)\nAuthority=Developer ID Certification Authority\nTeamIdentifier=ABCDE12345\n",
    );
    assert_eq!(signed.status, SignatureStatus::Signed);
    assert_eq!(
      signed.authority.as_deref(),
      Some("Developer ID Application: Example (ABCDE12345)")
    );
    assert_eq!(signed.team_id.as_deref(), Some("ABCDE12345"));

    let broken = classify_codesign(
      false,
      "Chromium.app: a sealed resource is missing or invalid\n",
      "Authority=Developer ID Application: Example (ABCDE12345)\nTeamIdentifier=ABCDE12345\n",
    );
    assert_eq!(broken.status, SignatureStatus::Invalid);

    let unsigned = classify_codesign(
      false,
      "chrome: code object is not signed at all\n",
      "chrome: code object is not signed at all\n",
    );
    assert_eq!(unsigned.status, SignatureStatus::Unsigned);
  }

  #[test]
  fn symlinks_may_not_leave_the_extraction_root() {
    let framework = Path::new("Chromium.app/Contents/Frameworks/Chromium Framework.framework");
    assert!(symlink_stays_inside(
      &framework.join("Versions/Current"),
      Path::new("162.0.8231.0")
    ));
    assert!(symlink_stays_inside(
      &framework.join("Chromium Framework"),
      Path::new("Versions/Current/Chromium Framework")
    ));
    assert!(symlink_stays_inside(
      Path::new("a/b/link"),
      Path::new("../../c")
    ));
    assert!(!symlink_stays_inside(
      Path::new("a/b/link"),
      Path::new("../../../c")
    ));
    assert!(!symlink_stays_inside(
      Path::new("link"),
      Path::new("/etc/passwd")
    ));
    assert!(!symlink_stays_inside(Path::new("link"), Path::new("..")));
    assert!(!symlink_stays_inside(Path::new("../link"), Path::new("x")));
  }

  #[test]
  fn the_tree_digest_changes_with_any_file_and_ignores_the_record() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("a/b")).unwrap();
    std::fs::write(root.join("a/b/one"), b"1").unwrap();
    std::fs::write(root.join("two"), b"2").unwrap();
    let first = tree_digest(root).unwrap();
    assert_eq!(first, tree_digest(root).unwrap());

    std::fs::write(root.join(RECORD_FILE), b"{}").unwrap();
    std::fs::write(root.join(crate::browser::INSTALLING_MARKER), b"").unwrap();
    assert_eq!(first, tree_digest(root).unwrap());

    std::fs::write(root.join("a/b/one"), b"changed").unwrap();
    let changed = tree_digest(root).unwrap();
    assert_ne!(first, changed);

    std::fs::write(root.join("a/three"), b"3").unwrap();
    assert_ne!(changed, tree_digest(root).unwrap());
  }

  #[test]
  fn a_record_round_trips_and_a_local_record_names_its_executable() {
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("chromium-bin");
    std::fs::write(&executable, b"#!/bin/sh\n").unwrap();
    let record = InstallRecord {
      engine: "chromium".to_string(),
      version: local_version_id(&executable),
      source: InstallSource::Local,
      snapshot: None,
      executable: executable.to_string_lossy().to_string(),
      files_sha256: "00".to_string(),
      browser_version: Some("162.0.8231.0".to_string()),
      signature: check_signature(&executable),
      installed_at: 1,
    };
    let install = dir.path().join("install");
    std::fs::create_dir_all(&install).unwrap();
    write_record(&install, &record).unwrap();
    assert_eq!(read_record(&install), Some(record));
    assert_eq!(chromium_executable_in(&install).unwrap(), executable);

    std::fs::remove_file(&executable).unwrap();
    assert!(chromium_executable_in(&install).is_err());
  }

  #[test]
  fn a_snapshot_is_found_where_its_archive_unpacks() {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path();
    assert!(chromium_executable_in(install).is_err());
    let executable = if cfg!(target_os = "macos") {
      install.join("Chromium.app/Contents/MacOS/Chromium")
    } else if cfg!(target_os = "windows") {
      install.join("chrome-win").join("chrome.exe")
    } else {
      install.join("chrome")
    };
    std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
    std::fs::write(&executable, b"").unwrap();
    if cfg!(target_os = "windows") {
      std::fs::write(executable.with_file_name("chrome.dll"), b"").unwrap();
    }
    assert_eq!(chromium_executable_in(install).unwrap(), executable);
  }

  #[cfg(unix)]
  #[test]
  fn a_local_chromium_is_registered_and_chrome_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = |name: &str, says: &str| {
      let path = dir.path().join(name);
      std::fs::write(&path, format!("#!/bin/sh\necho '{says}'\n")).unwrap();
      std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
      path
    };
    let binaries = dir.path().join("binaries");

    let chromium = script("chromium", "Chromium 131.0.6778.85");
    let record = register_local(&binaries, &chromium).unwrap();
    assert!(is_local_version(&record.version));
    assert_eq!(record.browser_version.as_deref(), Some("131.0.6778.85"));
    let install = binaries.join("chromium").join(&record.version);
    assert_eq!(
      dunce::canonicalize(chromium_executable_in(&install).unwrap()).unwrap(),
      dunce::canonicalize(&chromium).unwrap()
    );

    let chrome = script("chrome", "Google Chrome 131.0.6778.85");
    assert_eq!(
      register_local(&binaries, &chrome),
      Err(LocalRefusal::NotChromium("Google Chrome".to_string()))
    );
    let silent = script("silent", "");
    assert!(matches!(
      register_local(&binaries, &silent),
      Err(LocalRefusal::Invalid(_))
    ));
    assert!(matches!(
      register_local(&binaries, Path::new("relative/chromium")),
      Err(LocalRefusal::Invalid(_))
    ));
  }
}
