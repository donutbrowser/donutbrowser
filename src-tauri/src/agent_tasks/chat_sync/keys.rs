//! The account's chat key on this device: register every session, make the key
//! when the account has none, and take it when the person typed the code of this
//! computer on another one (`access::pairing`).
//!
//! Whoever has a session of the account can register a device of any kind,
//! erase the key, make another and hand it out. So no word of the server opens
//! anything, and no key comes from it. A computer that holds a key asks its
//! person before it takes another.

use super::crypto::ChatKey;
use super::remote::DeviceKind;
use super::syncer::Syncer;
use crate::cloud_errors::BackendFailure;
use std::time::{Duration, Instant};

const REGISTER_EVERY: Duration = Duration::from_secs(10 * 60);

impl Syncer {
  async fn register(&mut self) -> Result<(), BackendFailure> {
    let link = self
      .local
      .link()
      .ok_or_else(|| crate::cloud_errors::transport_failure("no link key"))?;
    self.remote.register(&self.device_id, &link).await?;
    self.registered_at = Some(Instant::now());
    Ok(())
  }

  /// The server keeps a limited number of devices, and an erase removes all of
  /// them. One that is gone comes back.
  async fn stay_known(&mut self, erased: bool) -> Result<(), BackendFailure> {
    let due = self
      .registered_at
      .is_none_or(|at| at.elapsed() >= REGISTER_EVERY);
    if due || erased {
      self.register().await?;
    }
    Ok(())
  }

  /// Settle which key this device holds: keep it, make it, or wait (locked).
  pub(super) async fn keys(&mut self) -> Result<(), BackendFailure> {
    let current = self.remote.key(&self.device_id).await?.key_id;
    // What it means for this device comes before the next request, which can
    // fail.
    let next = self.next_key(current.as_deref());
    let held = self.key.as_ref().map(|key| &key.id);
    if held.is_some() && held != current.as_ref() && !self.replaced {
      log::warn!("Agent chat sync stopped: the account's key was replaced elsewhere");
      self.replaced = true;
      self.save_secrets();
    }
    if self.replaced {
      self.locked = true;
      self.local.key_was_replaced(&self.account);
    }
    let moved_on = self.seen_key.as_ref().is_some_and(|seen| *seen != current);
    self.stay_known(moved_on).await?;
    self.seen_key = Some(current.clone());
    self.locked = self.replaced || self.key.is_none();
    if self.key.is_none() {
      match (current, &next) {
        // It was made, and the answer got lost or Donut stopped.
        (Some(id), Some(next)) if id == next.id => self.hold(next.clone()),
        (Some(_), _) => {}
        (None, Some(next)) => self.create_key(next.clone()).await?,
        (None, None) if self.local.may_make_key(&self.account).await? => {
          self.create_key(ChatKey::mint()).await?;
        }
        (None, None) => {}
      }
    }
    if next.is_some_and(|next| self.key.as_ref() == Some(&next)) {
      if self.unsaved {
        self.save_secrets();
      }
      // Before that a restart would lose it, and nobody else has it.
      if !self.unsaved {
        self.local.next_key_counts(&self.account).await;
      }
    }
    Ok(())
  }

  /// The key of a new start that is not over yet. The server says whether its
  /// erase went through: Donut can stop before it hears that, and an answer can
  /// get lost.
  fn next_key(&mut self, current: Option<&str>) -> Option<ChatKey> {
    let next = self.local.next_key(&self.account)?;
    let held = self.key.as_ref().map(|key| key.id.as_str());
    if held.is_none() || held == Some(next.id.as_str()) {
      return Some(next);
    }
    if held == current {
      self.local.next_key_is_void(&self.account);
      return None;
    }
    if current.is_none_or(|current| current == next.id) {
      self.forget_erased();
    }
    Some(next)
  }

  /// Hold `key` from now on. The next listing is a full pass, so chats
  /// synced under an earlier key that the server no longer has go.
  pub(super) fn hold(&mut self, key: ChatKey) {
    self.seen_key = Some(Some(key.id.clone()));
    self.key = Some(key);
    self.replaced = false;
    self.save_secrets();
    self.state.cursor = None;
    self.save_state();
    self.locked = false;
  }

  async fn create_key(&mut self, key: ChatKey) -> Result<(), BackendFailure> {
    match self.remote.create_key(&key.id, &self.device_id).await {
      Ok(()) => {
        log::info!("Agent chat sync key created");
        self.hold(key);
        Ok(())
      }
      // Another device made one first, or somebody erased this one already.
      Err(e) if matches!(e.code.as_str(), "CHAT_KEY_EXISTS" | "CHAT_KEY_USED") => {
        self.locked = true;
        self.seen_key = None;
        Ok(())
      }
      Err(e) => Err(e),
    }
  }

  /// Tells the person of a computer that shows a code.
  pub(super) async fn look_who_waits(&mut self) -> Result<(), BackendFailure> {
    let waiting = self.remote.waiting().await?;
    self.page = waiting.codes;
    let others = waiting
      .devices
      .iter()
      .filter(|device| device.kind == DeviceKind::App && device.device_id != self.device_id);
    for device in others {
      self.local.waits(device);
    }
    Ok(())
  }

  /// The account starts again with what is on this device. The next round makes
  /// its new key and sends everything up.
  pub async fn start_over(&mut self) -> Result<(), BackendFailure> {
    // What another computer wrote and this one did not read yet would be lost.
    self.keys().await?;
    if self.key.is_some() && !self.locked {
      self.pull().await?;
    }
    if !self.local.make_next_key(&self.account) {
      return Err(crate::cloud_errors::transport_failure("keys not saved"));
    }
    self.erase().await
  }

  /// Erase the account's key, every device and every synced chat. The chats on
  /// this device stay.
  async fn erase(&mut self) -> Result<(), BackendFailure> {
    self.remote.erase().await?;
    self.forget_erased();
    self.registered_at = None;
    self.seen_key = None;
    Ok(())
  }

  fn forget_erased(&mut self) {
    log::info!("Agent chat sync erased chats={}", self.state.chats.len());
    self.key = None;
    self.replaced = false;
    self.save_secrets();
    self.state = Default::default();
    self.save_state();
    self.refused.clear();
    self.last_upload.clear();
  }
}
