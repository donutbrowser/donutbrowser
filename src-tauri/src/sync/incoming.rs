//! Files on their way into a profile.
//!
//! A download goes to a folder of its own and moves into the profile only
//! when every file is there, so a sync that is stopped or cut off leaves the
//! profile as it was, never half new. The moves follow a plan written first:
//! a crash between two of them is finished by the next sync or launch.
//!
//! A downloaded file stays in the folder until it is used, named by its path
//! and content, so a download that starts again skips what it has.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

const PLAN: &str = "plan.json";

/// What an install does, in order: moves, then deletes.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
  /// (file in the folder, path in the profile).
  pub moves: Vec<(String, String)>,
  /// Paths in the profile.
  pub deletes: Vec<String>,
}

pub struct Incoming {
  profile_dir: PathBuf,
  dir: PathBuf,
}

/// The file a download of `path` at content `hash` waits in.
pub fn slot(path: &str, hash: &str) -> String {
  blake3::hash(format!("{path}\n{hash}").as_bytes())
    .to_hex()
    .to_string()
}

fn not_found_is_fine(result: io::Result<()>) -> io::Result<()> {
  match result {
    Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
    other => other,
  }
}

impl Incoming {
  pub fn of(profile_dir: &Path) -> Self {
    Self {
      profile_dir: profile_dir.to_path_buf(),
      dir: profile_dir.join(".donut-sync").join("incoming"),
    }
  }

  pub fn holds(&self, slot: &str) -> bool {
    self.dir.join(slot).is_file()
  }

  /// Keeps `data` in `slot`. The slot appears whole or not at all.
  pub fn put(&self, slot: &str, data: &[u8]) -> io::Result<()> {
    fs::create_dir_all(&self.dir)?;
    let part = self.dir.join(format!("{slot}.part"));
    fs::write(&part, data)?;
    fs::rename(part, self.dir.join(slot))
  }

  /// Moves the plan's files into the profile and deletes what it names.
  pub fn install(&self, plan: &Plan) -> io::Result<()> {
    if plan.moves.is_empty() && plan.deletes.is_empty() {
      return Ok(());
    }
    fs::create_dir_all(&self.dir)?;
    let part = self.dir.join("plan.part");
    fs::write(&part, serde_json::to_vec(plan)?)?;
    fs::rename(part, self.dir.join(PLAN))?;
    self.finish().map(|_| ())
  }

  /// Carries out a written plan, from wherever it stopped. Whether there was
  /// one.
  pub fn finish(&self) -> io::Result<bool> {
    let path = self.dir.join(PLAN);
    let json = match fs::read(&path) {
      Ok(json) => json,
      Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
      Err(e) => return Err(e),
    };
    let Ok(plan) = serde_json::from_slice::<Plan>(&json) else {
      log::warn!("Install plan unreadable, dropped path={PLAN}");
      fs::remove_file(path)?;
      return Ok(false);
    };
    for (slot, target) in &plan.moves {
      let from = self.dir.join(slot);
      // Moved before the crash.
      if !from.is_file() {
        continue;
      }
      let to = self.profile_dir.join(target);
      if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
      }
      fs::rename(from, to)?;
    }
    for target in &plan.deletes {
      not_found_is_fine(fs::remove_file(self.profile_dir.join(target)))?;
    }
    // The plan goes first: without it the rest is only leftovers.
    not_found_is_fine(fs::remove_file(path))?;
    if let Err(e) = fs::remove_dir_all(&self.dir) {
      log::debug!("Download folder not removed err=\"{e}\"");
    }
    Ok(true)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::TempDir;

  fn profile() -> (TempDir, Incoming) {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("profile")).unwrap();
    fs::write(dir.path().join("profile/Cookies"), "old").unwrap();
    fs::write(dir.path().join("profile/Gone"), "old").unwrap();
    let incoming = Incoming::of(dir.path());
    (dir, incoming)
  }

  fn read(dir: &TempDir, path: &str) -> Option<String> {
    fs::read_to_string(dir.path().join(path)).ok()
  }

  fn plan() -> Plan {
    Plan {
      moves: vec![
        (slot("profile/Cookies", "a"), "profile/Cookies".to_string()),
        (
          slot("profile/new/File", "b"),
          "profile/new/File".to_string(),
        ),
      ],
      deletes: vec!["profile/Gone".to_string(), "profile/Never".to_string()],
    }
  }

  #[test]
  fn a_download_changes_nothing_until_it_is_installed() {
    let (dir, incoming) = profile();
    let cookies = slot("profile/Cookies", "a");
    incoming.put(&cookies, b"new").unwrap();
    assert!(incoming.holds(&cookies));
    assert!(
      !incoming.holds(&slot("profile/Cookies", "c")),
      "other content"
    );
    assert_eq!(read(&dir, "profile/Cookies").unwrap(), "old");
    assert!(!incoming.finish().unwrap(), "no plan, nothing to finish");

    incoming
      .put(&slot("profile/new/File", "b"), b"file")
      .unwrap();
    incoming.install(&plan()).unwrap();
    assert_eq!(read(&dir, "profile/Cookies").unwrap(), "new");
    assert_eq!(read(&dir, "profile/new/File").unwrap(), "file");
    assert_eq!(read(&dir, "profile/Gone"), None);
    assert!(!dir.path().join(".donut-sync/incoming").exists());
  }

  #[test]
  fn an_install_cut_short_is_finished_later() {
    let (dir, incoming) = profile();
    // The first move was made, then the app died.
    incoming
      .put(&slot("profile/new/File", "b"), b"file")
      .unwrap();
    fs::write(dir.path().join("profile/Cookies"), "new").unwrap();
    fs::write(
      dir.path().join(".donut-sync/incoming").join(PLAN),
      serde_json::to_vec(&plan()).unwrap(),
    )
    .unwrap();

    assert!(Incoming::of(dir.path()).finish().unwrap());
    assert_eq!(read(&dir, "profile/Cookies").unwrap(), "new");
    assert_eq!(read(&dir, "profile/new/File").unwrap(), "file");
    assert_eq!(read(&dir, "profile/Gone"), None);
    assert!(!Incoming::of(dir.path()).finish().unwrap());
  }
}
