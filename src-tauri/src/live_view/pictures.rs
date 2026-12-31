//! The last picture of each running browser, in memory only, and the channel
//! that brings the pictures to the page.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tauri::ipc::{Channel, InvokeResponseBody};
use uuid::Uuid;

use super::message::{Kind, Message};

/// Messages the page has not handled yet. Above this it gets no more pictures
/// until it caught up, so a page that stands still never fills the memory.
const MOST_IN_FLIGHT: u32 = 48;

pub struct Picture {
  pub jpeg: Vec<u8>,
  pub page: (u16, u16),
  pub taken: Instant,
}

#[derive(Default)]
struct Shown {
  /// The browser process the picture is of.
  pid: Option<u32>,
  picture: Option<Picture>,
  host: String,
  live: bool,
  /// The page has not got the newest picture.
  late: bool,
}

#[derive(Default)]
struct Store {
  channel: Option<Channel<InvokeResponseBody>>,
  in_flight: u32,
  shown: HashMap<Uuid, Shown>,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(Default::default);

fn store() -> MutexGuard<'static, Store> {
  STORE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Store {
  fn send(&mut self, profile: Uuid, kind: Kind) {
    let Some(channel) = self.channel.clone() else {
      return;
    };
    let full = self.in_flight >= MOST_IN_FLIGHT;
    let Some(shown) = self.shown.get_mut(&profile) else {
      return;
    };
    if kind == Kind::Picture {
      shown.late = full;
      if full {
        return;
      }
    }
    let picture = shown.picture.as_ref();
    let bytes = Message {
      kind,
      profile,
      page: picture.map_or((0, 0), |picture| picture.page),
      age_ms: picture.map_or(0, |picture| {
        picture
          .taken
          .elapsed()
          .as_millis()
          .min(u128::from(u32::MAX)) as u32
      }),
      live: shown.live,
      host: &shown.host,
      jpeg: match (kind, picture) {
        (Kind::Picture, Some(picture)) => &picture.jpeg,
        _ => &[],
      },
    }
    .bytes();
    if let Err(e) = channel.send(InvokeResponseBody::Raw(bytes)) {
      log::debug!("Live picture not sent err=\"{e}\"");
      self.channel = None;
      return;
    }
    self.in_flight += 1;
  }

  fn change(&mut self, profile: Uuid, kind: Kind, change: impl FnOnce(&mut Shown) -> bool) {
    let changed = self.shown.get_mut(&profile).is_some_and(change);
    if changed {
      self.send(profile, kind);
    }
  }
}

fn id(profile_id: &str) -> Uuid {
  Uuid::parse_str(profile_id).unwrap_or_default()
}

/// The page is ready for pictures. One that was open before is gone.
pub fn open(channel: Channel<InvokeResponseBody>) {
  let mut store = store();
  store.channel = Some(channel);
  store.in_flight = 0;
}

/// The page handled `count` messages. What waited for that goes out now.
pub fn drawn(count: u32) {
  let mut store = store();
  store.in_flight = store.in_flight.saturating_sub(count);
  if store.in_flight >= MOST_IN_FLIGHT / 2 {
    return;
  }
  let late: Vec<Uuid> = store
    .shown
    .iter()
    .filter(|(_, shown)| shown.late)
    .map(|(profile, _)| *profile)
    .collect();
  for profile in late {
    store.send(profile, Kind::Picture);
  }
}

/// A tile of this profile opened. It gets the last picture at once, unless
/// that is of an earlier session of the browser.
pub fn begin(profile_id: &str, pid: Option<u32>) {
  let profile = id(profile_id);
  let mut store = store();
  let shown = store.shown.entry(profile).or_default();
  if shown.pid != pid {
    *shown = Shown {
      pid,
      ..Shown::default()
    };
  }
  if shown.picture.is_some() {
    store.send(profile, Kind::Picture);
  }
}

pub fn keep(profile_id: &str, picture: Picture) {
  store().change(id(profile_id), Kind::Picture, |shown| {
    shown.picture = Some(picture);
    true
  });
}

pub fn note_host(profile_id: &str, host: &str) {
  store().change(id(profile_id), Kind::State, |shown| {
    let changed = shown.host != host;
    if changed {
      shown.host = host.to_string();
    }
    changed
  });
}

pub fn note_live(profile_id: &str, live: bool) {
  store().change(id(profile_id), Kind::State, |shown| {
    std::mem::replace(&mut shown.live, live) != live
  });
}

/// The browser closed, or the person hid its picture: nothing of it stays.
pub fn forget(profile_id: &str) {
  let profile = id(profile_id);
  let mut store = store();
  if let Some(shown) = store.shown.get_mut(&profile) {
    *shown = Shown::default();
    store.send(profile, Kind::Gone);
    store.shown.remove(&profile);
  }
}

/// Forgets the pictures of browsers that ended while nobody watched them.
pub fn forget_ended(is_running: impl Fn(u32) -> bool) {
  let ended: Vec<Uuid> = store()
    .shown
    .iter()
    .filter(|(_, shown)| shown.pid.is_some_and(|pid| !is_running(pid)))
    .map(|(profile, _)| *profile)
    .collect();
  for profile in ended {
    forget(&profile.to_string());
  }
}

pub fn any() -> bool {
  !store().shown.is_empty()
}

pub fn forget_all() {
  let all: Vec<Uuid> = store().shown.keys().copied().collect();
  for profile in all {
    forget(&profile.to_string());
  }
}

/// The last picture and its site, for a caller that shows a still.
pub fn last(profile_id: &str) -> Option<(Vec<u8>, String)> {
  last_within(profile_id, Duration::MAX)
}

/// The same, unless it is older than `age`.
pub fn last_within(profile_id: &str, age: Duration) -> Option<(Vec<u8>, String)> {
  let store = store();
  let shown = store.shown.get(&id(profile_id))?;
  let picture = shown.picture.as_ref()?;
  (picture.taken.elapsed() <= age).then(|| (picture.jpeg.clone(), shown.host.clone()))
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::{Arc, Mutex};

  type Sent = Arc<Mutex<Vec<Vec<u8>>>>;

  fn listen() -> Sent {
    let sent = Sent::default();
    let to = sent.clone();
    open(Channel::new(move |body| {
      if let InvokeResponseBody::Raw(bytes) = body {
        to.lock().unwrap().push(bytes);
      }
      Ok(())
    }));
    sent
  }

  fn picture(byte: u8) -> Picture {
    Picture {
      jpeg: vec![byte],
      page: (100, 50),
      taken: Instant::now(),
    }
  }

  fn kinds(sent: &Sent) -> Vec<u8> {
    sent.lock().unwrap().iter().map(|bytes| bytes[0]).collect()
  }

  #[test]
  #[serial_test::serial(live_pictures)]
  fn a_tile_that_opens_again_gets_the_last_picture_of_this_session_only() {
    let profile = Uuid::new_v4().to_string();
    let sent = listen();
    begin(&profile, Some(1));
    assert!(sent.lock().unwrap().is_empty(), "nothing to show yet");
    keep(&profile, picture(7));
    assert!(last_within(&profile, Duration::from_secs(60)).is_some());
    assert!(last_within(&profile, Duration::ZERO).is_none(), "too old");
    begin(&profile, Some(1));
    assert_eq!(kinds(&sent), [1, 1]);
    begin(&profile, Some(2));
    assert_eq!(kinds(&sent), [1, 1], "a new session starts empty");
    assert!(last(&profile).is_none());
    forget(&profile);
  }

  #[test]
  #[serial_test::serial(live_pictures)]
  fn a_page_that_stands_still_gets_the_newest_picture_when_it_is_back() {
    let profile = Uuid::new_v4().to_string();
    let sent = listen();
    begin(&profile, Some(1));
    for byte in 0..200 {
      keep(&profile, picture(byte));
    }
    assert_eq!(sent.lock().unwrap().len(), MOST_IN_FLIGHT as usize);
    drawn(MOST_IN_FLIGHT);
    let sent = sent.lock().unwrap();
    assert_eq!(sent.len(), MOST_IN_FLIGHT as usize + 1);
    assert_eq!(sent.last().unwrap().last(), Some(&199));
    drop(sent);
    forget(&profile);
  }

  #[test]
  #[serial_test::serial(live_pictures)]
  fn a_change_is_told_once_and_the_end_clears_the_tile() {
    let profile = Uuid::new_v4().to_string();
    let sent = listen();
    begin(&profile, Some(1));
    note_host(&profile, "shop.test");
    note_host(&profile, "shop.test");
    note_live(&profile, true);
    note_live(&profile, true);
    forget(&profile);
    keep(&profile, picture(1));
    assert_eq!(kinds(&sent), [2, 2, 3], "nothing after the end");
  }

  #[test]
  #[serial_test::serial(live_pictures)]
  fn an_ended_browser_leaves_no_picture() {
    let (ended, running) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    listen();
    begin(&ended, Some(11));
    begin(&running, Some(12));
    keep(&ended, picture(1));
    keep(&running, picture(2));
    forget_ended(|pid| pid == 12);
    assert!(last(&ended).is_none() && last(&running).is_some());
    forget_all();
    assert!(last(&running).is_none());
  }
}
