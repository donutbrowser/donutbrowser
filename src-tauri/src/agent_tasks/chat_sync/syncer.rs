//! One account's chat sync on this device: what it keeps (the device id and
//! the chat key, sealed; the cursor and the rev of each synced chat; the
//! deletes not yet sent) and one round of keys, deletes, listing and uploads.

use super::crypto::ChatKey;
use super::doc::Doc;
use super::remote::{Remote, WaitingDevice};
use crate::cloud_errors::BackendFailure;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use zeroize::Zeroizing;

const SECRETS_MAGIC: &[u8; 6] = b"DBCHK\x01";

/// What sync reads of a chat on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
  pub id: String,
  pub updated_at: u64,
  /// A turn is running, here or on another device.
  pub active: bool,
  /// A record that only a server with the account page's orders gets: a run, or
  /// this computer. An older page would show it as an empty chat.
  pub for_page: bool,
}

/// What became of a chat from another device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Merge {
  /// It replaced this device's copy.
  Take,
  /// This device's copy stays and goes up.
  Keep,
  /// Both are the same change.
  Same,
}

/// How the account page reaches this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
  pub key: String,
  pub instance_id: String,
}

/// The chats on this device, as sync sees them.
#[async_trait]
pub trait Local: Send + Sync {
  fn stamps(&self) -> Vec<Stamp>;
  fn get(&self, id: &str) -> Option<Doc>;
  /// A record from another device, which replaces this copy unless this copy
  /// wins (`records::merge`).
  fn offer(&self, doc: Doc) -> Merge;
  /// Delete a record another device deleted, and stop its work.
  async fn remove(&self, id: &str);
  /// The person looks at the records on the account page now.
  fn watched(&self) -> bool {
    false
  }
  /// What the device registers: its link key and its bridge.
  fn link(&self) -> Option<Link>;
  /// Whether this device may make the key of an account that has none.
  async fn may_make_key(&self, account: &str) -> Result<bool, BackendFailure>;
  /// The person starts the account again here. The key for that is on the disk
  /// before the old one is erased. False: it is not.
  fn make_next_key(&self, account: &str) -> bool;
  /// That key, which only this device has.
  fn next_key(&self, account: &str) -> Option<ChatKey>;
  /// The account has another key than this device, or none. Said at each look
  /// until the person ends it.
  fn key_was_replaced(&self, account: &str);
  /// The server still has the key from before: the erase did not go through.
  fn next_key_is_void(&self, account: &str);
  /// This device holds it now, on its disk too, and the server knows it.
  async fn next_key_counts(&self, account: &str);
  /// The device shows a code.
  fn waits(&self, _device: &WaitingDevice) {}
  fn profile_names(&self) -> HashMap<String, String>;
  /// Chats came or went.
  fn listed(&self);
}

/// The server's rev of a chat and the `updatedAt` it holds.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Synced {
  pub rev: i64,
  pub updated_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
  /// Set when a listing finished; a pass in progress is never kept.
  pub cursor: Option<String>,
  /// The chats on the server as this device last saw them.
  pub chats: BTreeMap<String, Synced>,
}

/// What never leaves this device in the clear.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Secrets {
  account: String,
  device_id: String,
  #[serde(default)]
  key_id: Option<String>,
  #[serde(default)]
  key: Option<Zeroizing<String>>,
  /// The key is not the account's any more. Only the person ends that, and not
  /// a server that shows the old one again.
  #[serde(default)]
  replaced: bool,
}

/// Where one install keeps its sync files.
pub struct Files {
  pub dir: PathBuf,
}

impl Files {
  fn key_file(&self) -> PathBuf {
    self.dir.join("key.dat")
  }

  fn state(&self) -> PathBuf {
    self.dir.join("state.json")
  }

  pub fn deletes(&self) -> PathBuf {
    self.dir.join("deletes.json")
  }

  fn load_secrets(&self) -> Option<Secrets> {
    match crate::vault::open(&self.key_file(), SECRETS_MAGIC) {
      Ok(Some(text)) => serde_json::from_str(&text).ok(),
      Ok(None) => None,
      Err(e) => {
        log::warn!("Agent chat sync key unreadable err=\"{e}\"");
        None
      }
    }
  }

  fn save_secrets(&self, secrets: &Secrets) -> bool {
    let Ok(text) = serde_json::to_string(secrets).map(Zeroizing::new) else {
      return false;
    };
    if let Err(e) = crate::vault::seal(&self.key_file(), SECRETS_MAGIC, &text) {
      log::warn!("Agent chat sync key save failed err=\"{e}\"");
      return false;
    }
    true
  }

  fn load_state(&self) -> State {
    std::fs::read(self.state())
      .ok()
      .and_then(|bytes| serde_json::from_slice(&bytes).ok())
      .unwrap_or_default()
  }

  fn save_state(&self, state: &State) {
    let Ok(bytes) = serde_json::to_vec(state) else {
      return;
    };
    if let Err(e) = crate::profile::encryption::atomic_write(&self.state(), &bytes) {
      log::warn!("Agent chat sync state save failed err=\"{e}\"");
    }
  }
}

/// Chats deleted here whose delete the server has not taken yet. Kept on
/// disk at once, so a delete made just before the app quits still goes out.
pub struct Deletes {
  ids: Mutex<BTreeSet<String>>,
  file: Option<PathBuf>,
}

impl Deletes {
  #[cfg(test)]
  pub fn in_memory() -> Self {
    Self {
      ids: Mutex::new(BTreeSet::new()),
      file: None,
    }
  }

  pub fn in_file(file: PathBuf) -> Self {
    let ids = std::fs::read(&file)
      .ok()
      .and_then(|bytes| serde_json::from_slice(&bytes).ok())
      .unwrap_or_default();
    Self {
      ids: Mutex::new(ids),
      file: Some(file),
    }
  }

  fn change(&self, change: impl FnOnce(&mut BTreeSet<String>) -> bool) {
    let mut ids = self.ids.lock().unwrap_or_else(|p| p.into_inner());
    if !change(&mut ids) {
      return;
    }
    if let (Some(file), Ok(bytes)) = (&self.file, serde_json::to_vec(&*ids)) {
      if let Err(e) = crate::profile::encryption::atomic_write(file, &bytes) {
        log::warn!("Agent chat sync deletes save failed err=\"{e}\"");
      }
    }
  }

  pub fn add(&self, id: &str) {
    self.change(|ids| ids.insert(id.to_string()));
  }

  pub fn done(&self, id: &str) {
    self.change(|ids| ids.remove(id));
  }

  pub fn clear(&self) {
    self.change(|ids| {
      let had = !ids.is_empty();
      ids.clear();
      had
    });
  }

  pub fn contains(&self, id: &str) -> bool {
    self
      .ids
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .contains(id)
  }

  pub fn list(&self) -> Vec<String> {
    self
      .ids
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .iter()
      .cloned()
      .collect()
  }
}

/// A lowercase hyphenated uuid, the only id the server takes.
pub fn is_uuid(id: &str) -> bool {
  uuid::Uuid::try_parse(id).is_ok_and(|parsed| parsed.hyphenated().to_string() == id)
}

pub struct Syncer {
  pub(super) remote: Box<dyn Remote>,
  pub(super) local: Arc<dyn Local>,
  pub(super) deletes: Arc<Deletes>,
  files: Option<Files>,
  pub(super) account: String,
  pub(super) device_id: String,
  pub(super) key: Option<ChatKey>,
  pub(super) state: State,
  /// The account's key id at the last look, once this session looked.
  pub(super) seen_key: Option<Option<String>>,
  /// The account has a key that this device does not use.
  pub(super) locked: bool,
  /// It held one, and somebody made another. It waits for its person.
  pub(super) replaced: bool,
  /// The disk does not have what this device holds.
  pub(super) unsaved: bool,
  /// The server knows the account page's orders.
  pub(super) page: bool,
  /// When each record last went up, and how large it was.
  pub(super) last_upload: HashMap<String, (Instant, usize)>,
  /// When this device last told the server who it is.
  pub(super) registered_at: Option<Instant>,
  /// Chats the server refused at this `updatedAt` (too many, unreadable copy).
  pub(super) refused: HashMap<String, u64>,
  /// When the next throttled upload is due.
  pub(super) next_due: Option<Instant>,
}

impl Syncer {
  /// The sync of `account`. Files of another account start over: a new
  /// device id, no key, nothing known to be synced.
  pub fn new(
    account: &str,
    remote: Box<dyn Remote>,
    local: Arc<dyn Local>,
    deletes: Arc<Deletes>,
    files: Option<Files>,
  ) -> Self {
    let secrets = files
      .as_ref()
      .and_then(Files::load_secrets)
      .filter(|secrets| secrets.account == account && is_uuid(&secrets.device_id));
    let fresh = secrets.is_none();
    let secrets = secrets.unwrap_or_else(|| Secrets {
      account: account.to_string(),
      device_id: uuid::Uuid::new_v4().to_string(),
      key_id: None,
      key: None,
      replaced: false,
    });
    let key = match (&secrets.key_id, secrets.key.as_deref()) {
      (Some(id), Some(key)) => ChatKey::from_parts(id, key),
      _ => None,
    };
    let state = match (&files, fresh) {
      (Some(files), false) => files.load_state(),
      _ => State::default(),
    };
    let mut syncer = Self {
      remote,
      local,
      deletes,
      files,
      account: account.to_string(),
      device_id: secrets.device_id,
      key,
      state,
      seen_key: None,
      // Also before the first look at the server, which can fail.
      locked: secrets.replaced,
      replaced: secrets.replaced,
      unsaved: false,
      page: false,
      last_upload: HashMap::new(),
      registered_at: None,
      refused: HashMap::new(),
      next_due: None,
    };
    if fresh {
      syncer.deletes.clear();
      syncer.save_secrets();
      syncer.save_state();
    }
    syncer
  }

  pub(super) fn save_secrets(&mut self) {
    if let Some(files) = &self.files {
      self.unsaved = !files.save_secrets(&Secrets {
        account: self.account.clone(),
        device_id: self.device_id.clone(),
        key_id: self.key.as_ref().map(|k| k.id.clone()),
        key: self.key.as_ref().map(|key| key.named().key),
        replaced: self.replaced,
      });
    }
  }

  /// The key of the account, as far as this device knows. Signatures count only
  /// with it (`access::plans::signing`), so a locked device has none.
  pub(super) fn key_that_counts(&self) -> Option<ChatKey> {
    self.key.clone().filter(|_| !self.locked)
  }

  pub(super) fn save_state(&self) {
    if let Some(files) = &self.files {
      files.save_state(&self.state);
    }
  }

  /// Keys, deletes, the listing and the uploads.
  pub async fn cycle(&mut self) -> Result<(), BackendFailure> {
    self.next_due = None;
    self.keys().await?;
    if self.replaced {
      return Ok(());
    }
    self.send_deletes().await?;
    if self.key.is_some() {
      self.look_who_waits().await?;
      self.pull().await?;
      self.push_or_look().await?;
    }
    Ok(())
  }

  /// The server takes no record under a key that is not the account's any more.
  /// That is the first word of a new one, so this device looks at the key at once
  /// and not at the next round.
  async fn push_or_look(&mut self) -> Result<(), BackendFailure> {
    match self.push().await {
      Err(e) if e.code == "CHAT_KEY_CHANGED" => self.keys().await,
      other => other,
    }
  }

  /// Deletes and uploads only, once this session has looked at the keys.
  pub async fn push_only(&mut self) -> Result<(), BackendFailure> {
    self.next_due = None;
    if self.seen_key.is_none() || self.replaced {
      return Ok(());
    }
    self.send_deletes().await?;
    if self.key.is_some() {
      self.push_or_look().await?;
    }
    Ok(())
  }

  async fn send_deletes(&mut self) -> Result<(), BackendFailure> {
    for id in self.deletes.list() {
      if !is_uuid(&id) {
        self.deletes.done(&id);
        continue;
      }
      match self.remote.delete_chat(&id).await {
        Ok(()) => {}
        Err(e) if e.status == 400 => {}
        Err(e) => return Err(e),
      }
      self.deletes.done(&id);
      if self.state.chats.remove(&id).is_some() {
        self.save_state();
      }
      self.last_upload.remove(&id);
      log::debug!("Agent chat sync delete sent chat={id}");
    }
    Ok(())
  }
}
