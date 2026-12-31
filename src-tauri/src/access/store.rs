//! What this computer keeps about access, for each account that used it. One
//! file, sealed with the vault.

use super::pairing::NamedKey;
use super::signing::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use zeroize::Zeroizing;

const MAGIC: [u8; 6] = *b"DBACC\x01";

/// A credential that may use this computer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Allowed {
  pub id: String,
  #[serde(default)]
  pub name: Option<String>,
  #[serde(default)]
  pub prefix: Option<String>,
  pub allowed_at: u64,
  pub used_at: u64,
}

/// Why this computer runs a plan as it is.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum By {
  /// The person made it or said yes to it here, or it was there before any
  /// Donut of the account signed.
  Person,
  /// Another computer of the person signed it.
  Signed,
  /// The same with a key that is not the account's any more. The computer that
  /// signed it may be the one that the person took out, so it needs a new
  /// signature or a yes.
  Before,
  /// An agent that is allowed on this computer made it. On another one it asks.
  Agent,
  /// It was there when this computer began to ask, and this computer is not the
  /// one that signs for what was there.
  Adopted,
}

impl By {
  /// It may be signed for the person's other computers.
  pub fn is_ours(self) -> bool {
    matches!(self, Self::Person | Self::Signed)
  }

  /// It counts as the person's own on this computer.
  pub fn is_theirs(self) -> bool {
    self.is_ours() || self == Self::Adopted
  }
}

/// The one content of a plan that counts here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Known {
  /// The digest of the content.
  pub mark: String,
  pub version: u64,
  pub by: By,
}

/// The keys with which this computer starts the account again. Both were made
/// at once, and nobody else has either.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Next {
  pub chat: NamedKey,
  /// It names the chat key from the start, so it never counts with another.
  pub sign: SigningKey,
}

impl Kept {
  /// The person starts the account again, and the cloud may have erased it. The
  /// computer that they take out can still have the signing key, so nothing
  /// counts only because of a signature until the new key does. This is on the
  /// disk before the erase, so a stop or a lost network leaves no gap.
  pub fn starts_again(&self) -> bool {
    self.next.is_some()
  }

  /// What is known of a plan, as far as it counts now.
  pub fn counts(&self, key: &str) -> Option<Known> {
    let mut known = self.known.get(key)?.clone();
    if self.starts_again() && known.by == By::Signed {
      known.by = By::Before;
    }
    Some(known)
  }

  /// The signing key is not the account's any more. What was believed only
  /// because another computer had signed it with that key needs a signature with
  /// the new one, or a yes: that computer may be the one that was taken out.
  /// False: there was nothing like that.
  pub fn doubt_others(&mut self) -> bool {
    let mut news = !self.was.is_empty();
    for known in self.known.values_mut() {
      if known.by == By::Signed {
        known.by = By::Before;
        news = true;
      }
    }
    self.was.clear();
    news
  }

  /// Signs with this key from now on, and no key from before comes back: a
  /// computer that was taken out may have it.
  pub fn sign_with(&mut self, key: SigningKey) {
    if self.signs.as_ref().is_none_or(|old| old.id != key.id) {
      self.doubt_others();
    }
    self.signs = Some(key);
    self.candidate = None;
    self.next = None;
  }

  /// From now on this content counts for the plan `key`. `is_off`: it is switched
  /// off.
  pub fn know(&mut self, key: String, known: Known, now: u64, is_off: bool) {
    let mark = known.mark.clone();
    let Some(old) = self.known.insert(key.clone(), known) else {
      return;
    };
    if old.mark == mark {
      return;
    }
    let was = self.was.entry(key).or_default();
    was.retain(|old| now.saturating_sub(old.until) < WAS_FOR_MS);
    if is_off || old.by.is_theirs() {
      was.push(Was {
        mark: old.mark,
        until: now,
        stopped: false,
      });
    }
    for old in was.iter_mut() {
      old.stopped |= is_off;
    }
  }
}

/// What counted for a plan before a change.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Was {
  pub mark: String,
  pub until: u64,
  /// The plan was switched off after it. What still waits of its fires does not
  /// run.
  pub stopped: bool,
}

/// How long it is known what counted before. A fire is not older.
const WAS_FOR_MS: u64 = 25 * 60 * 60 * 1_000;

/// What is known is never deleted to save space: without the versions, old
/// signatures would count again.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Kept {
  pub callers: Vec<Allowed>,
  /// What the person knows of the routines, recipes, schedules and playbooks,
  /// by `kind/id`. It stays when the plan is gone.
  pub known: BTreeMap<String, Known>,
  /// A fire from before a change still runs to its end: in many profiles it takes
  /// hours.
  pub was: BTreeMap<String, Vec<Was>>,
  /// Digests of those that the person does not want here.
  pub refused: BTreeSet<String>,
  /// The moments of a calendar that ran here, with their run (`slots`).
  pub ran: BTreeMap<String, BTreeMap<i64, String>>,
  /// What this computer signs with.
  pub signs: Option<SigningKey>,
  /// The key with which it asked to be the first that signs for the account.
  /// Gone as soon as it signs with any.
  pub candidate: Option<SigningKey>,
  /// The person starts the account again with this computer. They count when the
  /// cloud has the new chat key.
  pub next: Option<Next>,
  /// The account used this computer before anybody was asked, and what it had
  /// then is not written down yet.
  pub adopts: bool,
}

type All = BTreeMap<String, Kept>;

static OPEN: Mutex<Option<All>> = Mutex::new(None);

fn file() -> PathBuf {
  crate::app_dirs::data_dir().join("access.dat")
}

fn all() -> MutexGuard<'static, Option<All>> {
  let mut open = OPEN.lock().unwrap_or_else(|p| p.into_inner());
  if open.is_none() {
    let read = crate::vault::open(&file(), &MAGIC).unwrap_or_else(|e| {
      log::warn!("Access permissions unreadable, every agent asks again err=\"{e}\"");
      None
    });
    *open = Some(
      read
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default(),
    );
  }
  open
}

fn save(all: &All) -> bool {
  let Ok(text) = serde_json::to_string(all).map(Zeroizing::new) else {
    return false;
  };
  if let Err(e) = crate::vault::seal(&file(), &MAGIC, &text) {
    log::warn!("Access permissions not saved err=\"{e}\"");
    return false;
  }
  true
}

/// The signed-in account.
pub async fn account() -> Option<String> {
  let auth = crate::cloud_auth::CLOUD_AUTH.get_user().await?;
  Some(auth.user.id)
}

/// The account is on this computer. `adopts` counts only the first time.
pub fn begin(account: &str, adopts: bool) {
  let mut open = all();
  let Some(all) = open.as_mut() else {
    return;
  };
  if all.contains_key(account) {
    return;
  }
  let kept = Kept {
    adopts,
    ..Kept::default()
  };
  all.insert(account.to_string(), kept);
  save(all);
}

pub fn read<T>(account: &str, look: impl FnOnce(&Kept) -> T) -> T {
  let open = all();
  match open.as_ref().and_then(|all| all.get(account)) {
    Some(kept) => look(kept),
    None => look(&Kept::default()),
  }
}

/// Changes what is kept. `change` says whether it did.
pub fn change(account: &str, change: impl FnOnce(&mut Kept) -> bool) -> bool {
  let mut changed = false;
  change_and_save(account, |kept| {
    changed = change(kept);
    changed
  });
  changed
}

/// The same for what must be on the disk before the next step. False: it is
/// not.
pub fn change_and_save(account: &str, change: impl FnOnce(&mut Kept) -> bool) -> bool {
  let mut open = all();
  let Some(all) = open.as_mut() else {
    return false;
  };
  !change(all.entry(account.to_string()).or_default()) || save(all)
}

/// As after a restart of Donut.
#[cfg(test)]
pub fn reopen() {
  *OPEN.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  #[serial_test::serial(access_store)]
  fn what_the_person_said_outlives_a_restart_and_is_sealed() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    reopen();
    begin("me", true);
    assert!(change("me", |kept| kept.refused.insert("a-mark".into())));
    reopen();
    assert!(read("me", |kept| kept.adopts && kept.refused.contains("a-mark")));
    let bytes = std::fs::read(file()).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("a-mark"));
    assert!(
      !read("another", |kept| kept.refused.contains("a-mark")),
      "each account has its own"
    );

    // What was there is written down once. A later sign-in cannot bring the
    // question back, or everything that a stranger made meanwhile would pass.
    change("me", |kept| {
      kept.adopts = false;
      true
    });
    begin("me", true);
    assert!(!read("me", |kept| kept.adopts));
    begin("new here", false);
    assert!(!read("new here", |kept| kept.adopts));

    // An account that comes back after many others finds everything.
    for n in 0..20 {
      begin(&format!("account-{n}"), false);
    }
    assert!(read("me", |kept| kept.refused.contains("a-mark")));
    reopen();
  }
}
