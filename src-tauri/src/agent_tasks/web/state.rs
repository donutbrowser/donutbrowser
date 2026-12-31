//! What this computer keeps for the account page: its link key, the browsers
//! the person allowed, the orders it has seen and what became of the last
//! ones. One file, sealed with the vault, for one account and one device of
//! the sync. Another account starts over, with nobody allowed.

use super::card::{self, Card, Receipt};
use super::cloud;
use super::seal::{LinkKey, Shared};
use crate::access::codes::without_digits;
use crate::agent_tasks::chat_sync::Link;
use crate::agent_tasks::now_ms;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

const MAGIC: [u8; 6] = *b"DBWEB\x01";
/// A browser that was not used for this long is asked for its code again.
const UNUSED_MS: u64 = 30 * 24 * 60 * 60 * 1_000;
/// An order lives a day. Its id is remembered for longer than that.
const SEEN_MS: u64 = 3 * 24 * 60 * 60 * 1_000;
/// The profile list is read again at most this often.
const LOOK_EVERY_MS: u64 = 10_000;
/// The last use of a browser is written at most this often.
const USED_EVERY_MS: u64 = 60 * 60 * 1_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Browser {
  pub id: String,
  pub link_key: String,
  #[serde(default)]
  pub label: Option<String>,
  pub allowed_at: u64,
  pub used_at: u64,
}

/// Another computer that has the tasks of the account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
  pub id: String,
  /// None until its record was read.
  #[serde(default)]
  pub name: Option<String>,
  pub seen_at: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
  account: String,
  computer_id: String,
  link_key: String,
  /// The id of this computer's record. A new one when somebody deleted it: the
  /// server takes nothing more under the old id.
  card_id: String,
  #[serde(default)]
  browsers: Vec<Browser>,
  /// The others, for the person to see and to take out.
  #[serde(default)]
  computers: Vec<Computer>,
  #[serde(default)]
  seen: Vec<(String, u64)>,
  #[serde(default)]
  receipts: Vec<Receipt>,
}

struct Open {
  saved: Saved,
  link: LinkKey,
  card: Option<Card>,
  looked_at: u64,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Open>> {
  OPEN.lock().unwrap_or_else(|p| p.into_inner())
}

fn file() -> PathBuf {
  crate::app_dirs::data_dir()
    .join("agent_chat_sync")
    .join("web.dat")
}

fn new_id() -> String {
  uuid::Uuid::new_v4().to_string()
}

fn read(account: &str, computer_id: &str) -> Option<Saved> {
  let text = match crate::vault::open(&file(), &MAGIC) {
    Ok(text) => text?,
    Err(e) => {
      log::warn!("Account page permissions unreadable err=\"{e}\"");
      return None;
    }
  };
  serde_json::from_str::<Saved>(&text)
    .ok()
    .filter(|saved| saved.account == account && saved.computer_id == computer_id)
}

/// What is open, when it belongs to this account. Somebody else can sign in
/// while a code is typed.
fn of<'a>(open: &'a mut Option<Open>, account: &str) -> Option<&'a mut Open> {
  open.as_mut().filter(|open| open.saved.account == account)
}

impl Open {
  fn change_computers(&mut self, change: impl FnOnce(&mut Vec<Computer>)) -> bool {
    let before = self.saved.computers.clone();
    change(&mut self.saved.computers);
    let news = self.saved.computers != before;
    if news {
      self.save();
    }
    news
  }

  fn save(&self) {
    let Ok(text) = serde_json::to_string(&self.saved) else {
      return;
    };
    if let Err(e) = crate::vault::seal(&file(), &MAGIC, &text) {
      log::warn!("Account page permissions not saved err=\"{e}\"");
    }
  }

  fn drop_unused(&mut self, now: u64) -> bool {
    let before = self.saved.browsers.len();
    self
      .saved
      .browsers
      .retain(|browser| now.saturating_sub(browser.used_at) < UNUSED_MS);
    self.saved.browsers.len() != before
  }

  fn build(&self, now: u64) -> Card {
    let on = !self.saved.browsers.is_empty();
    Card {
      id: self.saved.card_id.clone(),
      updated_at: now,
      computer_id: self.saved.computer_id.clone(),
      name: crate::sync::lease::device_name(),
      platform: std::env::consts::OS.to_string(),
      version: env!("CARGO_PKG_VERSION").to_string(),
      link_key: self.link.public(),
      allowed: card::allowed(&self.saved.browsers),
      pictures: on && crate::live_view::shown(),
      receipts: self.saved.receipts.clone(),
      profiles: if on { card::profiles() } else { Vec::new() },
    }
  }

  /// The record, looked at again when it is time. Its date moves only when it
  /// says something new.
  fn card(&mut self, now: u64) -> &Card {
    let due = now.saturating_sub(self.looked_at) >= LOOK_EVERY_MS;
    let fresh = (due || self.card.is_none()).then(|| self.build(now));
    if let Some(mut fresh) = fresh {
      self.looked_at = now;
      if let Some(old) = &self.card {
        fresh.updated_at = if fresh.says(old) {
          now.max(old.updated_at + 1)
        } else {
          old.updated_at
        };
      }
      self.card = Some(fresh);
    }
    self.card.get_or_insert_with(|| unreachable!("built above"))
  }
}

/// The sync knows its account and its device id: read what was kept for them.
pub fn open(account: &str, computer_id: &str) {
  let saved = read(account, computer_id);
  let fresh = saved.is_none();
  let link = saved
    .as_ref()
    .and_then(|saved| LinkKey::from_secret(&saved.link_key))
    .unwrap_or_else(LinkKey::mint);
  let mut saved = saved.unwrap_or_else(|| Saved {
    account: account.to_string(),
    computer_id: computer_id.to_string(),
    link_key: String::new(),
    card_id: new_id(),
    browsers: Vec::new(),
    computers: Vec::new(),
    seen: Vec::new(),
    receipts: Vec::new(),
  });
  saved.link_key = link.secret();
  let mut open = Open {
    saved,
    link,
    card: None,
    looked_at: 0,
  };
  let dropped = open.drop_unused(now_ms());
  if fresh || dropped {
    open.save();
  }
  *lock() = Some(open);
}

/// The account left this computer. Its file stays for its next sign-in.
pub fn close() {
  *lock() = None;
}

pub fn is_open() -> bool {
  lock().is_some()
}

pub fn computer_id() -> Option<String> {
  lock().as_ref().map(|open| open.saved.computer_id.clone())
}

/// What the server tells browsers, so that they can write to this computer.
pub fn link() -> Option<Link> {
  let open = lock();
  open.as_ref().map(|open| Link {
    key: open.link.public(),
    instance_id: crate::mcp_remote::instance_id(),
  })
}

// ---- The browsers ----

pub fn browsers() -> Vec<Browser> {
  lock()
    .as_ref()
    .map(|open| open.saved.browsers.clone())
    .unwrap_or_default()
}

/// False when nothing changed.
fn change_computers(change: impl FnOnce(&mut Vec<Computer>)) -> bool {
  let mut open = lock();
  open
    .as_mut()
    .is_some_and(|open| open.change_computers(change))
}

pub fn computers() -> Vec<Computer> {
  lock()
    .as_ref()
    .map(|open| open.saved.computers.clone())
    .unwrap_or_default()
}

/// Another computer got the keys of this one, or gave its own.
pub fn know(account: &str, id: &str) -> bool {
  let mut open = lock();
  of(&mut open, account).is_some_and(|open| {
    open.change_computers(|computers| {
      if !computers.iter().any(|known| known.id == id) {
        computers.push(Computer {
          id: id.to_string(),
          name: None,
          seen_at: now_ms(),
        });
      }
    })
  })
}

/// The record of a computer that has the chat key, so it has the tasks.
pub fn heard_of(card: &Card) -> bool {
  if computer_id().as_ref() == Some(&card.computer_id) {
    return false;
  }
  change_computers(|computers| {
    computers.retain(|known| known.id != card.computer_id);
    computers.push(Computer {
      id: card.computer_id.clone(),
      name: Some(without_digits(&card.name)),
      seen_at: card.updated_at,
    });
  })
}

/// The keys of the account are new ones: nobody else has them.
pub fn forget_everyone() {
  let mut open = lock();
  let Some(open) = open.as_mut() else {
    return;
  };
  open.saved.computers.clear();
  open.saved.browsers.clear();
  open.looked_at = 0;
  open.save();
}

pub fn allow(account: &str, browser: cloud::Browser, now: u64) {
  let mut open = lock();
  let Some(open) = of(&mut open, account) else {
    return;
  };
  open
    .saved
    .browsers
    .retain(|known| known.id != browser.device_id);
  open.saved.browsers.push(Browser {
    id: browser.device_id,
    link_key: browser.link_key,
    label: browser.label,
    allowed_at: now,
    used_at: now,
  });
  open.looked_at = 0;
  open.save();
}

/// One browser may start nothing here any more.
pub fn forget(browser_id: &str) {
  let mut open = lock();
  let Some(open) = open.as_mut() else {
    return;
  };
  open
    .saved
    .browsers
    .retain(|browser| browser.id != browser_id);
  open.looked_at = 0;
  open.save();
}

/// The keys shared with an allowed browser, and this computer's id.
pub fn shared_with(browser_id: &str) -> Option<Shared> {
  let mut open = lock();
  let open = open.as_mut()?;
  if open.drop_unused(now_ms()) {
    open.looked_at = 0;
    open.save();
  }
  let browser = open.saved.browsers.iter().find(|b| b.id == browser_id)?;
  open
    .link
    .with(&open.saved.computer_id, browser_id, &browser.link_key)
}

// ---- The orders ----

/// Remember an order before it is done. False when it was seen before.
pub fn note_order(order_id: &str, browser_id: &str, now: u64) -> bool {
  let mut open = lock();
  let Some(open) = open.as_mut() else {
    return false;
  };
  if open.saved.seen.iter().any(|(id, _)| id == order_id) {
    return false;
  }
  open
    .saved
    .seen
    .retain(|(_, at)| now.saturating_sub(*at) < SEEN_MS);
  open.saved.seen.push((order_id.to_string(), now));
  let browser = open.saved.browsers.iter_mut().find(|b| b.id == browser_id);
  if let Some(browser) = browser {
    if now.saturating_sub(browser.used_at) > USED_EVERY_MS {
      browser.used_at = now;
    }
  }
  open.save();
  true
}

pub fn receipt(order_id: &str, error: Option<String>, now: u64) {
  let mut open = lock();
  let Some(open) = open.as_mut() else {
    return;
  };
  let receipts = &mut open.saved.receipts;
  receipts.retain(|old| now.saturating_sub(old.at) < card::RECEIPT_AGE_MS);
  receipts.push(Receipt {
    order_id: order_id.to_string(),
    at: now,
    error,
  });
  let extra = receipts.len().saturating_sub(card::RECEIPTS);
  receipts.drain(..extra);
  open.looked_at = 0;
  open.save();
}

// ---- The record ----

/// Look at the record again at the next round.
pub fn card_changed() {
  if let Some(open) = lock().as_mut() {
    open.looked_at = 0;
  }
}

pub fn card_stamp() -> Option<(String, u64, bool)> {
  let mut open = lock();
  let card = open.as_mut()?.card(now_ms());
  Some((card.id.clone(), card.updated_at, false))
}

pub fn card(id: &str) -> Option<Card> {
  let open = lock();
  open
    .as_ref()?
    .card
    .as_ref()
    .filter(|card| card.id == id)
    .cloned()
}

/// Somebody deleted this computer's record. It goes up again under a new id.
pub fn card_deleted(id: &str) -> bool {
  let mut open = lock();
  let Some(open) = open.as_mut().filter(|open| open.saved.card_id == id) else {
    return false;
  };
  open.saved.card_id = new_id();
  open.card = None;
  open.save();
  true
}

#[cfg(test)]
mod tests {
  use super::*;

  fn browser(id: &str) -> cloud::Browser {
    cloud::Browser {
      device_id: id.into(),
      link_key: LinkKey::mint().public(),
      label: Some("Chrome, Windows".into()),
    }
  }

  #[test]
  #[serial_test::serial(web_state)]
  fn permissions_belong_to_one_account_and_survive_a_restart_sealed() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    open("me", "computer-1");
    assert!(browsers().is_empty(), "nobody is allowed at first");
    assert!(shared_with("b1").is_none());
    let key = link().unwrap().key;
    allow("me", browser("b1"), now_ms());
    assert!(shared_with("b1").is_some());
    assert!(note_order("o1", "b1", now_ms()));

    close();
    assert!(shared_with("b1").is_none() && link().is_none());
    open("me", "computer-1");
    assert_eq!(link().unwrap().key, key);
    assert!(shared_with("b1").is_some());
    assert!(!note_order("o1", "b1", now_ms()), "seen before the restart");
    let bytes = std::fs::read(file()).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("Chrome"));

    open("somebody-else", "computer-1");
    assert!(browsers().is_empty());
    assert_ne!(link().unwrap().key, key);
    close();
  }

  #[test]
  #[serial_test::serial(web_state)]
  fn the_others_have_a_name_and_all_go_with_new_keys() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    open("me", "here");
    let own = card(&card_stamp().unwrap().0).unwrap();
    heard_of(&own);
    assert!(computers().is_empty(), "not this one");
    know("me", "there");
    know("me", "there");
    know("another account", "elsewhere");
    assert_eq!(computers().len(), 1);
    assert_eq!(computers()[0].name, None);
    let theirs = Card {
      computer_id: "there".into(),
      name: "Office 12".into(),
      ..own
    };
    heard_of(&theirs);
    close();
    open("me", "here");
    let known = computers();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_deref(), Some("Office ##"));
    allow("me", browser("b1"), now_ms());
    allow("another account", browser("b2"), now_ms());
    assert_eq!(browsers().len(), 1);
    forget_everyone();
    assert!(computers().is_empty() && browsers().is_empty());
    assert!(shared_with("b1").is_none());
    close();
  }

  #[test]
  #[serial_test::serial(web_state)]
  fn a_browser_that_nobody_used_for_a_month_is_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    open("me", "computer-1");
    allow("me", browser("old"), now_ms() - UNUSED_MS - 1);
    allow("me", browser("new"), now_ms());
    assert!(shared_with("old").is_none());
    assert_eq!(browsers().len(), 1);
    forget("new");
    assert!(browsers().is_empty());
    close();
  }

  #[test]
  #[serial_test::serial(web_state)]
  fn the_record_names_profiles_only_while_a_browser_is_allowed_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    open("me", "computer-1");
    let (id, at, active) = card_stamp().unwrap();
    assert!(!active);
    assert_eq!(card_stamp().unwrap().1, at, "nothing new, no new date");
    let first = card(&id).unwrap();
    assert!(first.allowed.is_empty() && first.profiles.is_empty() && !first.pictures);
    allow("me", browser("b1"), now_ms());
    let (_, later, _) = card_stamp().unwrap();
    assert!(later > at);
    assert_eq!(card(&id).unwrap().allowed, ["b1"]);
    receipt("o1", Some("{\"code\":\"AGENT_BUSY\"}".into()), now_ms());
    card_stamp();
    assert_eq!(card(&id).unwrap().receipts[0].order_id, "o1");

    assert!(!card_deleted("another"));
    assert!(card_deleted(&id));
    let (again, _, _) = card_stamp().unwrap();
    assert_ne!(again, id);
    close();
  }
}
