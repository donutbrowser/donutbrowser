//! What this device still owes the cloud: edits not sent yet, syncs that
//! failed, and deletes until they are done.
//!
//! It is kept on disk, so an edit made offline, or just before the app quit,
//! goes up later, and a delete the server never heard of is not undone by the
//! next download. Each failure waits longer than the one before; a connection
//! that comes back ends the wait.

use super::entity::EntityKind;
use super::types::SyncError;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

const FILE_NAME: &str = "sync_owed.json";
/// The waits after each failure, in seconds. The last one repeats.
const WAITS: [u64; 6] = [5, 20, 60, 300, 900, 1800];
/// A failure that lasts until a person or a plan changes something: a
/// refusal, or data this device cannot open.
pub const WAIT_FOR_CHANGE: u64 = 3600;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Work {
  SyncProfile { id: String },
  SyncEntity { kind: EntityKind, id: String },
  DeleteEntity { kind: EntityKind, id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Owed {
  #[serde(flatten)]
  pub work: Work,
  /// Unix seconds. A cloud copy changed after a delete wins over it.
  pub since: u64,
  #[serde(default)]
  pub failures: usize,
  #[serde(default)]
  pub due_at: u64,
  /// The last failure lasts until someone changes something.
  #[serde(default)]
  pub needs_change: bool,
}

struct Ledger {
  path: PathBuf,
  entries: Vec<Owed>,
}

impl Ledger {
  fn load(path: PathBuf) -> Self {
    let entries = match std::fs::read(&path) {
      Ok(json) => serde_json::from_slice(&json).unwrap_or_else(|e| {
        log::warn!("Owed sync work unreadable, ignored file={FILE_NAME} err=\"{e}\"");
        Vec::new()
      }),
      Err(_) => Vec::new(),
    };
    Self { path, entries }
  }

  fn save(&self) {
    let saved = if self.entries.is_empty() {
      match std::fs::remove_file(&self.path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
      }
    } else {
      serde_json::to_vec(&self.entries)
        .map_err(std::io::Error::other)
        .and_then(|json| {
          if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
          }
          let part = self.path.with_extension("json.tmp");
          std::fs::write(&part, json)?;
          std::fs::rename(part, &self.path)
        })
    };
    if let Err(e) = saved {
      log::warn!("Owed sync work not saved file={FILE_NAME} err=\"{e}\"");
    }
  }
}

fn with_ledger<R>(f: impl FnOnce(&mut Ledger) -> R) -> R {
  static LEDGER: Mutex<Option<Ledger>> = Mutex::new(None);
  let path = crate::app_dirs::data_dir().join(FILE_NAME);
  let mut ledger: MutexGuard<'_, Option<Ledger>> = LEDGER
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  if ledger.as_ref().is_none_or(|l| l.path != path) {
    *ledger = Some(Ledger::load(path));
  }
  f(ledger.as_mut().expect("loaded above"))
}

/// Notes work before it is tried, so that a crash cannot lose it. A delete
/// ends what else was owed for the same entity, and the other way around.
pub fn add(work: Work, now: u64) {
  add_all([work], now);
}

/// `add` for many, saved once.
pub fn add_all(works: impl IntoIterator<Item = Work>, now: u64) {
  with_ledger(|ledger| {
    for work in works {
      ledger
        .entries
        .retain(|owed| owed.work != work && Some(&owed.work) != opposite(&work).as_ref());
      ledger.entries.push(Owed {
        work,
        since: now,
        failures: 0,
        due_at: now,
        needs_change: false,
      });
    }
    ledger.save();
  });
}

fn opposite(work: &Work) -> Option<Work> {
  match work {
    Work::SyncEntity { kind, id } => Some(Work::DeleteEntity {
      kind: *kind,
      id: id.clone(),
    }),
    Work::DeleteEntity { kind, id } => Some(Work::SyncEntity {
      kind: *kind,
      id: id.clone(),
    }),
    Work::SyncProfile { .. } => None,
  }
}

/// The work is done, or no longer wanted.
pub fn done(work: &Work) {
  with_ledger(|ledger| {
    let before = ledger.entries.len();
    ledger.entries.retain(|owed| owed.work != *work);
    if ledger.entries.len() != before {
      ledger.save();
    }
  });
}

/// The work failed: it is due again after a wait. Returns that wait, in
/// seconds.
pub fn failed(work: &Work, error: &SyncError, now: u64) -> u64 {
  with_ledger(|ledger| {
    let i = match ledger.entries.iter().position(|owed| owed.work == *work) {
      Some(i) => i,
      None => {
        ledger.entries.push(Owed {
          work: work.clone(),
          since: now,
          failures: 0,
          due_at: now,
          needs_change: false,
        });
        ledger.entries.len() - 1
      }
    };
    let owed = &mut ledger.entries[i];
    let wait = match error {
      SyncError::AuthError(_) | SyncError::InvalidData(_) | SyncError::SerializationError(_) => {
        WAIT_FOR_CHANGE
      }
      _ => WAITS[owed.failures.min(WAITS.len() - 1)],
    };
    owed.failures += 1;
    owed.needs_change = wait == WAIT_FOR_CHANGE;
    owed.due_at = now + wait;
    ledger.save();
    wait
  })
}

/// The sync went through, and another look is due after `wait`.
pub fn look_again(work: &Work, wait: u64, now: u64) {
  with_ledger(|ledger| {
    ledger.entries.retain(|owed| owed.work != *work);
    ledger.entries.push(Owed {
      work: work.clone(),
      since: now,
      failures: 0,
      due_at: now + wait,
      needs_change: false,
    });
    ledger.save();
  });
}

/// Takes what is due now. It counts as running until `done` or `failed`, and
/// comes up again only if neither is heard for as long as the longest wait.
pub fn take_due(now: u64) -> Vec<Owed> {
  with_ledger(|ledger| {
    let mut due = Vec::new();
    for owed in ledger.entries.iter_mut().filter(|o| o.due_at <= now) {
      due.push(owed.clone());
      owed.due_at = now + WAITS[WAITS.len() - 1];
    }
    if !due.is_empty() {
      ledger.save();
    }
    due
  })
}

/// Makes everything due: the server can be reached again, or the app starts.
pub fn retry_now() {
  with_ledger(|ledger| {
    for owed in &mut ledger.entries {
      owed.due_at = 0;
    }
    if !ledger.entries.is_empty() {
      ledger.save();
    }
  });
}

/// Whether a sync of the profile failed and runs again without anyone's help.
pub fn is_retried_soon(profile_id: &str) -> bool {
  with_ledger(|ledger| {
    ledger.entries.iter().any(|owed| {
      owed.failures > 0
        && !owed.needs_change
        && matches!(&owed.work, Work::SyncProfile { id } if id == profile_id)
    })
  })
}

/// When the entity was deleted here, while the cloud has not heard of it.
pub fn deleted_at(kind: EntityKind, id: &str) -> Option<u64> {
  with_ledger(|ledger| {
    ledger.entries.iter().find_map(|owed| match &owed.work {
      Work::DeleteEntity { kind: k, id: i } if *k == kind && i == id => Some(owed.since),
      _ => None,
    })
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn isolated() -> (tempfile::TempDir, crate::app_dirs::TestDirGuard) {
    let dir = tempfile::TempDir::new().unwrap();
    let guard = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    (dir, guard)
  }

  fn sync(id: &str) -> Work {
    Work::SyncEntity {
      kind: EntityKind::Proxy,
      id: id.to_string(),
    }
  }

  fn delete(id: &str) -> Work {
    Work::DeleteEntity {
      kind: EntityKind::Proxy,
      id: id.to_string(),
    }
  }

  fn due(now: u64) -> Vec<Work> {
    take_due(now).into_iter().map(|owed| owed.work).collect()
  }

  fn offline() -> SyncError {
    SyncError::NetworkError("dns error".to_string())
  }

  #[test]
  fn an_edit_is_owed_until_it_is_done_and_waits_longer_after_each_failure() {
    let _isolated = isolated();
    add(sync("a"), 100);
    assert_eq!(due(100), [sync("a")]);
    assert_eq!(due(101), [], "it runs");
    let waits: Vec<u64> = (0..8)
      .map(|_| failed(&sync("a"), &offline(), 200))
      .collect();
    assert_eq!(waits, [5, 20, 60, 300, 900, 1800, 1800, 1800]);
    assert_eq!(due(300), []);
    retry_now();
    assert_eq!(due(300), [sync("a")]);
    done(&sync("a"));
    retry_now();
    assert_eq!(due(9999), []);
  }

  #[test]
  fn a_refusal_waits_long_and_a_failure_nobody_noted_before_is_owed() {
    let _isolated = isolated();
    let profile = Work::SyncProfile {
      id: "p".to_string(),
    };
    let refused = SyncError::AuthError("(403 Forbidden) limit".to_string());
    assert_eq!(failed(&profile, &offline(), 0), 5);
    assert!(is_retried_soon("p"));
    assert_eq!(failed(&profile, &refused, 0), WAIT_FOR_CHANGE);
    assert!(!is_retried_soon("p"), "only a person can help now");
    assert_eq!(due(WAIT_FOR_CHANGE), [profile]);
  }

  #[test]
  fn a_delete_and_an_edit_replace_each_other() {
    let _isolated = isolated();
    add(sync("a"), 1);
    add(delete("a"), 2);
    assert_eq!(deleted_at(EntityKind::Proxy, "a"), Some(2));
    assert_eq!(due(2), [delete("a")]);
    add(sync("a"), 3);
    assert_eq!(deleted_at(EntityKind::Proxy, "a"), None);
    assert_eq!(due(3), [sync("a")]);
  }

  #[test]
  fn owed_work_survives_a_restart_and_leaves_no_file_when_done() {
    let (dir, _guard) = isolated();
    add_all([sync("a"), delete("b")], 7);
    let stored = Ledger::load(dir.path().join(FILE_NAME));
    let works: Vec<Work> = stored.entries.iter().map(|o| o.work.clone()).collect();
    assert_eq!(works, [sync("a"), delete("b")]);
    done(&sync("a"));
    done(&delete("b"));
    assert!(!dir.path().join(FILE_NAME).exists());
  }
}
