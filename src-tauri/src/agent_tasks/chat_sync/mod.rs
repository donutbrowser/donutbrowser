//! Agent chats and runs on every device of the account and on its account
//! page. Donut cloud stores each record sealed under one chat key per account,
//! which it never holds: the first app makes the key. Another computer or a
//! browser gets it when the person types its code on a computer that has it
//! (`access::pairing`). A delete anywhere deletes everywhere.
//!
//! Only for accounts with the `agent` entitlement. The key and the device id
//! stay on this device, sealed with the vault. Nothing of a chat or a key
//! reaches the log.

mod crypto;
mod doc;
mod keys;
#[cfg(any(test, feature = "e2e"))]
mod memory;
mod records;
mod remote;
mod syncer;
#[cfg(test)]
mod tests;

use super::chat::{self, Chat};
use super::{ensure_entitled, web};
use crate::access::codes;
use crate::access::pairing::{guest, Keys, Party};
use crate::access::plans;
use crate::cloud_errors::BackendFailure;
use async_trait::async_trait;
use doc::Doc;
pub use remote::DeviceKind;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use syncer::{Deletes, Files, Local, Stamp, Syncer};
use tokio::sync::Notify;

pub use crypto::{b64, ChatKey};
pub(super) use records::merge;
use remote::WaitingDevice;
pub(super) use remote::CODES;
pub(super) use syncer::{Link, Merge};

const POLL_EVERY: Duration = Duration::from_secs(60);
/// While the chat panel is open.
const POLL_WATCHED: Duration = Duration::from_secs(10);
/// A window that gets the focus again this soon does not poll again.
const FOCUS_GAP: Duration = Duration::from_secs(10);

static WAKE: Notify = Notify::const_new();
static WATCHED: AtomicBool = AtomicBool::new(false);
static POLL_NOW: AtomicBool = AtomicBool::new(false);
/// The newest rev of a record this device sent or read.
static NEWEST_REV: AtomicI64 = AtomicI64::new(0);
static SHOWN: Mutex<ChatSyncView> = Mutex::new(ChatSyncView {
  locked: false,
  replaced: false,
  unsigned: false,
  code: None,
  used_up: false,
});
/// The account's chat key, while this computer has the one that counts.
static HELD: Mutex<Option<ChatKey>> = Mutex::new(None);
/// Another computer of the account signs what runs by itself, and this one has
/// no key for that.
static UNSIGNED: AtomicBool = AtomicBool::new(false);
static LAST_FOCUS: Mutex<Option<Instant>> = Mutex::new(None);
static SYNCER: tokio::sync::Mutex<Option<Syncer>> = tokio::sync::Mutex::const_new(None);
/// Chats whose current turn runs on another device, with that turn's id.
static FOREIGN: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);
static DELETES: LazyLock<Arc<Deletes>> =
  LazyLock::new(|| Arc::new(Deletes::in_file(files().deletes())));
static ROUND: crate::log_streak::Streak =
  crate::log_streak::Streak::new(module_path!(), "Agent chat sync");

fn files() -> Files {
  Files {
    dir: crate::app_dirs::data_dir().join("agent_chat_sync"),
  }
}

fn foreign() -> MutexGuard<'static, HashMap<String, String>> {
  FOREIGN.lock().unwrap_or_else(|p| p.into_inner())
}

// ---- Hooks ----

/// A chat changed on this device.
pub(super) fn changed() {
  WAKE.notify_one();
}

/// A chat was deleted on this device.
pub(super) fn deleted(chat_id: &str) {
  DELETES.add(chat_id);
  WAKE.notify_one();
}

/// The server says that a record changed at `rev`. What this device sent
/// itself is no news.
pub(super) fn changed_there(rev: i64) {
  if NEWEST_REV.load(Ordering::SeqCst) >= rev {
    return;
  }
  poll_soon();
}

/// Read the server now.
pub fn poll_soon() {
  POLL_NOW.store(true, Ordering::SeqCst);
  WAKE.notify_one();
}

/// The account left: its chat key and the browsers that it allowed close at
/// once, and not at the next round.
pub fn forget_account() {
  web::close();
  hold(None);
  UNSIGNED.store(false, Ordering::SeqCst);
  poll_soon();
}

/// Give the chat key to a browser whose code the person typed. The record of
/// this computer goes up with the same round.
pub async fn round_now() -> Result<(), String> {
  match round(true).await {
    Some(Ok(())) => Ok(()),
    Some(Err(e)) => Err(e.to_error_json()),
    None => Err(crate::backend_error("AGENT_NOT_ENTITLED")),
  }
}

fn focused() {
  let mut last = LAST_FOCUS.lock().unwrap_or_else(|p| p.into_inner());
  let now = Instant::now();
  if last.is_some_and(|at| now.duration_since(at) < FOCUS_GAP) {
    return;
  }
  *last = Some(now);
  poll_soon();
}

/// Called once at startup.
pub(super) fn start(app: &tauri::AppHandle) {
  use tauri::Manager;
  static STARTED: AtomicBool = AtomicBool::new(false);
  if STARTED.swap(true, Ordering::SeqCst) {
    return;
  }
  if let Some(window) = app.get_webview_window("main") {
    window.on_window_event(|event| {
      if let tauri::WindowEvent::Focused(true) = event {
        focused();
      }
    });
  }
  tauri::async_runtime::spawn(run());
}

// ---- The chats on this device ----

/// Whether this device runs the chat's current turn.
pub(super) fn runs_here(chat: &Chat) -> bool {
  chat
    .turns
    .last()
    .is_some_and(|turn| turn.task.status.is_active() && foreign().get(&chat.id) != Some(&turn.id))
}

struct AppDocs;

#[async_trait]
impl Local for AppDocs {
  fn stamps(&self) -> Vec<Stamp> {
    let stamp = |for_page: bool| {
      move |(id, updated_at, active)| Stamp {
        id,
        updated_at,
        active,
        for_page,
      }
    };
    let chats = chat::stamps().into_iter().map(stamp(false));
    let pages = super::stamps().into_iter().chain(web::card_stamp());
    chats.chain(pages.map(stamp(true))).collect()
  }

  fn get(&self, id: &str) -> Option<Doc> {
    chat::snapshot(id)
      .map(Doc::from)
      .or_else(|| super::kept(id).map(|batch| Doc::Task(Box::new(batch))))
      .or_else(|| web::card(id).map(|card| Doc::Computer(Box::new(card))))
  }

  fn offer(&self, doc: Doc) -> Merge {
    let remote = match doc {
      Doc::Chat(chat) => *chat,
      Doc::Task(batch) => return super::take_from_sync(*batch),
      // What a computer says about itself is for the account page. Its name is
      // for the list of those that have the tasks.
      Doc::Computer(card) => {
        web::heard_of(&card);
        return Merge::Same;
      }
    };
    let id = remote.id.clone();
    let running = remote
      .turns
      .last()
      .filter(|turn| turn.task.status.is_active())
      .map(|turn| turn.id.clone());
    let mut merged = Merge::Same;
    chat::put_remote(remote, |local, remote| {
      merged = merge(
        local.map(|chat| chat.updated_at),
        remote.updated_at,
        local.is_some_and(runs_here),
      );
      merged == Merge::Take
    });
    if merged == Merge::Take {
      match running {
        Some(turn) => foreign().insert(id, turn),
        None => foreign().remove(&id),
      };
    }
    merged
  }

  async fn remove(&self, id: &str) {
    foreign().remove(id);
    if super::remove_from_sync(id).await || web::card_deleted(id) {
      return;
    }
    if let Err(e) = chat::remove(id).await {
      log::debug!("Agent chat sync remove skipped chat={id} err={e}");
    }
  }

  fn profile_names(&self) -> HashMap<String, String> {
    crate::profile::ProfileManager::instance()
      .list_profiles()
      .map(|profiles| {
        profiles
          .into_iter()
          .map(|profile| (profile.id.to_string(), profile.name))
          .collect()
      })
      .unwrap_or_default()
  }

  fn listed(&self) {
    let _ = crate::events::emit_empty("agent-chats-changed");
  }

  fn watched(&self) -> bool {
    web::watched()
  }

  fn link(&self) -> Option<Link> {
    web::link()
  }

  async fn may_make_key(&self, account: &str) -> Result<bool, BackendFailure> {
    #[cfg(feature = "e2e")]
    if super::mock::keeps_chats() {
      return Ok(true);
    }
    plans::may_make_chat_key(account).await
  }

  fn make_next_key(&self, account: &str) -> bool {
    plans::make_next(account)
  }

  fn next_key(&self, account: &str) -> Option<ChatKey> {
    plans::next_chat_key(account)
  }

  fn key_was_replaced(&self, account: &str) {
    plans::keys_were_replaced(account);
  }

  fn next_key_is_void(&self, account: &str) {
    plans::next_is_void(account);
    plans::key_came();
  }

  async fn next_key_counts(&self, account: &str) {
    plans::next_counts(account);
    // Also when Donut stopped before it came to that.
    web::forget_everyone().await;
  }

  fn waits(&self, _device: &WaitingDevice) {
    codes::wanted(codes::Who::Computer, None);
  }
}

// ---- The loop ----

/// The signed-in account, when it has the `agent` entitlement.
pub async fn account() -> Option<String> {
  #[cfg(feature = "e2e")]
  if super::mock::keeps_chats() {
    return Some("e2e".to_string());
  }
  let auth = crate::cloud_auth::CLOUD_AUTH.get_user().await?;
  auth.user.entitlements().agent.then(|| auth.user.id.clone())
}

fn remote() -> Box<dyn remote::Remote> {
  #[cfg(feature = "e2e")]
  if super::mock::keeps_chats() {
    return Box::new(memory::Memory::in_file(files().dir.join("e2e-cloud.json")));
  }
  Box::new(remote::Http::cloud())
}

/// The sync of `account`, loaded when the slot holds another one or none.
fn ensure<'a>(slot: &'a mut Option<Syncer>, account: &str) -> (&'a mut Syncer, bool) {
  let fresh = slot.as_ref().map(|s| s.account.as_str()) != Some(account);
  if fresh {
    *slot = Some(Syncer::new(
      account,
      remote(),
      Arc::new(AppDocs),
      DELETES.clone(),
      Some(files()),
    ));
  }
  match slot {
    Some(syncer) => {
      if fresh {
        web::open(account, &syncer.device_id);
      }
      (syncer, fresh)
    }
    None => unreachable!("the slot was just filled"),
  }
}

fn show(view: ChatSyncView) {
  let mut shown = SHOWN.lock().unwrap_or_else(|p| p.into_inner());
  if *shown == view {
    return;
  }
  if shown.locked != view.locked {
    log::info!(
      "Agent chat sync locked={} replaced={}",
      view.locked,
      view.replaced
    );
  }
  let _ = crate::events::emit("agent-chat-sync", view.clone());
  *shown = view;
}

/// What this computer and the others agree on, as the window shows it.
fn settled(syncer: &Syncer) {
  if hold(syncer.key_that_counts()) {
    plans::key_came();
  }
  let unsigned = UNSIGNED.load(Ordering::SeqCst) && !syncer.locked;
  let waits = syncer.locked || unsigned;
  let guest = if waits {
    guest::now_shown()
  } else {
    guest::State::default()
  };
  show(ChatSyncView {
    locked: syncer.locked,
    replaced: syncer.replaced,
    unsigned,
    code: guest.code,
    used_up: guest.used_up,
  });
  if waits && WATCHED.load(Ordering::SeqCst) {
    guest::look();
  }
}

#[cfg(test)]
pub fn hold_for_test(id: Option<&str>) {
  hold(id.map(|id| ChatKey {
    id: id.to_string(),
    ..ChatKey::mint()
  }));
}

/// True when it is another key than before.
fn hold(key: Option<ChatKey>) -> bool {
  let mut held = HELD.lock().unwrap_or_else(|p| p.into_inner());
  let news = key.is_some() && *held != key;
  *held = key;
  news
}

/// Another computer signs for this account, and this one was not let in yet.
pub fn set_unsigned(unsigned: bool) {
  if UNSIGNED.swap(unsigned, Ordering::SeqCst) != unsigned {
    changed();
  }
}

/// This computer can be let in on another one now.
pub fn waits_for_code() -> bool {
  let shown = SHOWN.lock().unwrap_or_else(|p| p.into_inner());
  shown.locked || shown.unsigned
}

/// The person typed the code of this computer on another one, which gave the
/// keys of `account`. They count here from now on.
pub async fn take(of: &str, there: &Party, keys: Keys) {
  let _alone = crate::access::KEYS.lock().await;
  let Some(chat) = ChatKey::from_parts(&keys.chat.id, &keys.chat.key) else {
    return;
  };
  {
    let mut slot = SYNCER.lock().await;
    // Somebody else can sign in while a code is typed.
    let Some(account) = account().await.filter(|account| account == of) else {
      log::warn!("Keys not taken: another account is signed in now");
      return;
    };
    let (syncer, _) = ensure(&mut slot, &account);
    if syncer.key.as_ref() != Some(&chat) {
      // Whoever was let in with the old key has to come again.
      web::forget_everyone().await;
      syncer.hold(chat);
    }
    web::know(&account, &there.id);
    if let Some(sign) = keys.sign {
      plans::take_key(&account, &keys.chat.id, sign);
    }
    settled(syncer);
  }
  plans::settle().await;
}

/// The code that this computer shows is another one, or none.
pub fn code_changed() {
  if waits_for_code() {
    let guest = guest::now_shown();
    show(ChatSyncView {
      code: guest.code,
      used_up: guest.used_up,
      ..shown()
    });
  }
}

/// The account's chat key, while this computer has the one that counts.
pub fn key() -> Option<ChatKey> {
  HELD.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

fn report(result: &Result<(), BackendFailure>) {
  match result {
    Ok(()) => ROUND.succeeded(),
    Err(e) => ROUND.failed(format!("code={} status={}", e.code, e.status)),
  }
}

/// One round: everything when `poll`, else only what changed here.
/// `None` when there is no account to sync.
async fn round(poll: bool) -> Option<Result<(), BackendFailure>> {
  let Some(account) = account().await else {
    *SYNCER.lock().await = None;
    web::close();
    hold(None);
    show(ChatSyncView::default());
    return None;
  };
  let mut slot = SYNCER.lock().await;
  let (syncer, fresh) = ensure(&mut slot, &account);
  let result = if poll || fresh {
    syncer.cycle().await
  } else {
    syncer.push_only().await
  };
  let newest = syncer.state.chats.values().map(|synced| synced.rev).max();
  NEWEST_REV.store(newest.unwrap_or(0), Ordering::SeqCst);
  settled(syncer);
  report(&result);
  Some(result)
}

async fn run() {
  let mut next_poll = Instant::now();
  let mut hold_until: Option<Instant> = None;
  loop {
    let due = SYNCER.lock().await.as_ref().and_then(|s| s.next_due);
    let mut wake_at = due.map_or(next_poll, |due| due.min(next_poll));
    if let Some(until) = hold_until {
      wake_at = wake_at.max(until);
    }
    tokio::select! {
      _ = tokio::time::sleep_until(wake_at.into()) => {}
      _ = WAKE.notified() => {}
    }
    let now = Instant::now();
    let asked = POLL_NOW.swap(false, Ordering::SeqCst);
    if !asked && hold_until.is_some_and(|until| now < until) {
      continue;
    }
    let poll = asked || now >= next_poll;
    let outcome = round(poll).await;
    let interval = if WATCHED.load(Ordering::SeqCst) {
      POLL_WATCHED
    } else {
      POLL_EVERY
    };
    match outcome {
      Some(Err(_)) => {
        hold_until = Some(now + POLL_EVERY);
        next_poll = now + POLL_EVERY;
      }
      Some(Ok(())) if poll => {
        hold_until = None;
        next_poll = now + interval;
      }
      Some(Ok(())) => hold_until = None,
      None if poll => next_poll = now + POLL_EVERY,
      None => {}
    }
  }
}

// ---- Commands ----

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatSyncView {
  /// The account has a chat key that this device does not use.
  pub locked: bool,
  /// This device had one, and somebody erased it and made another.
  pub replaced: bool,
  /// Another computer signs what runs by itself, and this one cannot check it.
  pub unsigned: bool,
  /// What the person types on a computer that has the key.
  pub code: Option<String>,
  /// Wrong codes were typed too often. The person asks for another.
  pub used_up: bool,
}

pub fn shown() -> ChatSyncView {
  SHOWN.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

#[tauri::command]
pub async fn get_agent_chat_sync() -> Result<ChatSyncView, String> {
  ensure_entitled().await?;
  guest::look();
  Ok(shown())
}

/// Another code for this computer, after too many wrong ones.
#[tauri::command]
pub async fn show_new_access_code() -> Result<(), String> {
  ensure_entitled().await?;
  guest::again();
  Ok(())
}

/// The chat panel opened or closed. While it is open the server is read
/// every `POLL_WATCHED`.
#[tauri::command]
pub async fn watch_agent_chats(open: bool) -> Result<(), String> {
  ensure_entitled().await?;
  WATCHED.store(open, Ordering::SeqCst);
  if open {
    poll_soon();
  }
  Ok(())
}

/// Start again with the tasks of this computer: new keys, and every other
/// computer and browser shows its code once more. For a computer that cannot get
/// the tasks, for one whose tasks were erased elsewhere, and to take another
/// computer out.
#[tauri::command]
pub async fn erase_synced_agent_chats() -> Result<(), String> {
  ensure_entitled().await?;
  let _alone = crate::access::KEYS.lock().await;
  let account = account()
    .await
    .ok_or_else(|| crate::backend_error("AGENT_NOT_ENTITLED"))?;
  let mut slot = SYNCER.lock().await;
  let (syncer, _) = ensure(&mut slot, &account);
  if let Err(e) = syncer.start_over().await {
    // The next round finds out which key the account has.
    poll_soon();
    log::warn!(
      "Agent chat sync erase failed code={} status={}",
      e.code,
      e.status
    );
    if e.status == 403 {
      return Err(crate::backend_error("AGENT_NOT_ENTITLED"));
    }
    return Err(e.to_error_json());
  }
  hold(None);
  web::forget_everyone().await;
  let result = syncer.cycle().await;
  settled(syncer);
  report(&result);
  drop(slot);
  let _ = crate::events::emit_empty("agent-chats-changed");
  plans::settle().await;
  if plans::next_chat_key(&account).is_none() {
    return Ok(());
  }
  // The others are out, and the new keys do not count yet. The next rounds go on
  // with that, but the person must not read that all is done.
  Err(match result {
    Err(e) => e.to_error_json(),
    Ok(()) => crate::backend_error(crate::cloud_errors::UNAVAILABLE),
  })
}
