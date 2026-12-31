//! Pictures of the working windows for a browser that looks. It says every few
//! seconds which profiles it shows, and what it said counts for a short time,
//! so a closed page costs nothing. Every picture shows work of the agent, never
//! a window that the person uses alone, and leaves only while live pictures are
//! on in Donut. The last one of each profile is kept in memory, so a profile
//! that rests shows where the agent was. It is sealed for that one browser.

use super::seal::Shared;
use super::state;
use crate::access::codes;
use crate::agent_tasks::chat_sync;
use crate::agent_tasks::{now_ms, Task};
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a browser's word counts.
const COUNTS_FOR: Duration = Duration::from_secs(20);
/// One picture for all browsers together at most this often.
const EVERY: Duration = Duration::from_millis(500);
/// What one page can show: its tiles, and the windows that work.
const MOST_PROFILES: usize = 100;
/// Kept pictures that go out in one turn, beside a live one.
const KEPT_AT_ONCE: usize = 4;
const MOST_KEPT: usize = 200;
const WIDTH: u32 = 480;
/// A picture on a tile.
const WIDTH_KEPT: u32 = 320;
/// The only window on the page is shown large.
const WIDTH_ALONE: u32 = 640;
const QUALITY: u8 = 60;
const SUBJECT: &str = "live";
/// A word that is older was kept by somebody and sent again.
const FRESH_MS: u64 = 2 * 60 * 1_000;

struct Looking {
  profile_ids: Vec<String>,
  until: Instant,
  /// The last picture sent of each profile, so a still page is sent once.
  sent: HashMap<String, u64>,
  /// Where the next look starts.
  next: usize,
}

static LOOKING: LazyLock<Mutex<HashMap<String, Looking>>> = LazyLock::new(Default::default);
static SENDING: AtomicBool = AtomicBool::new(false);

/// The last picture of the agent's work in a profile, small.
struct Kept {
  jpeg: Vec<u8>,
  host: String,
  at: u64,
  hash: u64,
}

static KEPT: LazyLock<Mutex<HashMap<String, Kept>>> = LazyLock::new(Default::default);

fn kept() -> MutexGuard<'static, HashMap<String, Kept>> {
  KEPT.lock().unwrap_or_else(|p| p.into_inner())
}

fn looking() -> MutexGuard<'static, HashMap<String, Looking>> {
  LOOKING.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Word {
  at: u64,
  #[serde(default)]
  profile_ids: Vec<String>,
  /// The page closes, or goes out of sight.
  #[serde(default)]
  leaves: bool,
}

/// The words of a browser, unless they were kept by somebody and sent again.
fn read(shared: &Shared, subject: &str, data: &str) -> Option<Word> {
  shared
    .open(subject, data)
    .and_then(|words| serde_json::from_slice::<Word>(&words).ok())
    .filter(|word| now_ms().abs_diff(word.at) < FRESH_MS)
}

/// Whether an allowed browser sealed `data` as `subject` a moment ago.
pub fn fresh(browser_id: &str, subject: &str, data: &str) -> bool {
  state::shared_with(browser_id).is_some_and(|shared| read(&shared, subject, data).is_some())
}

/// A browser said what it shows now, or knocks for the first time.
pub fn heard(browser_id: &str, data: &str) {
  let Some(shared) = state::shared_with(browser_id) else {
    log::debug!("Account page waits for its code browser={browser_id}");
    codes::wanted(codes::Who::Browser, None);
    return;
  };
  let word = read(&shared, SUBJECT, data);
  let Some(mut word) = word else {
    return;
  };
  word.profile_ids.truncate(MOST_PROFILES);
  let first = {
    let mut looking = looking();
    if word.leaves {
      looking.remove(browser_id);
      return;
    }
    let first = looking.is_empty();
    let entry = looking
      .entry(browser_id.to_string())
      .or_insert_with(|| Looking {
        profile_ids: Vec::new(),
        until: Instant::now(),
        sent: HashMap::new(),
        next: 0,
      });
    entry.until = Instant::now() + COUNTS_FOR;
    if entry.profile_ids != word.profile_ids {
      // A tile that opens gets its picture at once, also of a still page.
      entry.sent.clear();
      entry.profile_ids = word.profile_ids;
    }
    first
  };
  if first {
    // What waited for its slow turn goes up now.
    chat_sync::changed();
  }
  start_sending();
}

/// Whether a browser of the person looks now. Its records then go up faster.
pub fn watched() -> bool {
  looking().values().any(|look| look.until > Instant::now())
}

pub fn leave_forgotten() {
  let allowed: Vec<String> = state::browsers().into_iter().map(|b| b.id).collect();
  looking().retain(|id, _| allowed.contains(id));
  if allowed.is_empty() {
    kept().clear();
  }
}

/// Live pictures went off, or a profile hides its own.
pub fn forget_hidden() {
  kept().retain(|id, _| crate::live_view::may_show(id));
}

/// The agent leaves a profile: its last picture stays, unless the profile is
/// one that leaves nothing behind.
pub fn keep_picture(task: &Task) {
  let Some(started) = task.started_at else {
    return;
  };
  if state::browsers().is_empty() {
    return;
  }
  let id = task.profile_id.clone();
  let Some((jpeg, host)) = seen_since(&id, started) else {
    return;
  };
  tauri::async_runtime::spawn_blocking(move || {
    if !leaves_traces(&id) {
      return;
    }
    let Some(jpeg) = smaller(&jpeg, WIDTH_KEPT) else {
      return;
    };
    let picture = Kept {
      hash: hash_of(&jpeg, &host),
      jpeg,
      host,
      at: now_ms(),
    };
    let mut kept = kept();
    kept.insert(id, picture);
    if kept.len() > MOST_KEPT {
      let oldest = kept
        .iter()
        .min_by_key(|(_, picture)| picture.at)
        .map(|(id, _)| id.clone());
      if let Some(oldest) = oldest {
        kept.remove(&oldest);
      }
    }
  });
}

fn leaves_traces(profile_id: &str) -> bool {
  crate::profile::ProfileManager::instance()
    .list_profiles()
    .unwrap_or_default()
    .iter()
    .find(|profile| profile.id.to_string() == profile_id)
    .is_some_and(|p| !(p.ephemeral || p.clear_on_close || p.password_protected))
}

fn hash_of(jpeg: &[u8], host: &str) -> u64 {
  let mut hasher = DefaultHasher::new();
  (jpeg, host).hash(&mut hasher);
  hasher.finish()
}

fn start_sending() {
  if SENDING.swap(true, Ordering::SeqCst) {
    return;
  }
  tauri::async_runtime::spawn(async {
    loop {
      let targets = targets();
      if targets.is_empty() && !watched() {
        SENDING.store(false, Ordering::SeqCst);
        return;
      }
      let mut kept = 0;
      for (browser_id, profile_id) in targets {
        match send(&browser_id, &profile_id).await {
          Sent::Nothing => {}
          Sent::Live => break,
          Sent::Kept => kept += 1,
        }
        if kept == KEPT_AT_ONCE {
          break;
        }
      }
      tokio::time::sleep(EVERY).await;
    }
  });
}

/// The windows to look at in this turn, the one that waited longest first.
fn targets() -> Vec<(String, String)> {
  let resting: HashSet<String> = kept().keys().cloned().collect();
  let mut looking = looking();
  looking.retain(|_, look| look.until > Instant::now());
  let mut found = Vec::new();
  for (browser_id, look) in looking.iter_mut() {
    let count = look.profile_ids.len();
    for step in 0..count {
      let id = &look.profile_ids[(look.next + step) % count];
      if resting.contains(id) || crate::agent_tasks::working_in(id) {
        found.push((browser_id.clone(), id.clone()));
      }
    }
    look.next = look.next.wrapping_add(1);
  }
  found
}

/// How old a picture can be that was taken after `started`.
fn age_since(started: u64) -> Duration {
  Duration::from_millis(now_ms().saturating_sub(started))
}

/// A new picture of the work that goes on in a profile.
fn working_picture(profile_id: &str) -> Option<(Vec<u8>, String)> {
  let started = crate::agent_tasks::working_since(profile_id)?;
  #[cfg(feature = "e2e")]
  if crate::agent_tasks::mock::active() {
    return seen_since(profile_id, started);
  }
  crate::live_view::still_from_afar(profile_id, age_since(started))
}

/// The last picture of work that began at `started`.
fn seen_since(profile_id: &str, started: u64) -> Option<(Vec<u8>, String)> {
  #[cfg(feature = "e2e")]
  if crate::agent_tasks::mock::active() {
    return crate::live_view::may_show(profile_id)
      .then(|| crate::agent_tasks::mock::picture(profile_id));
  }
  crate::live_view::seen_within(profile_id, age_since(started))
}

enum Sent {
  Nothing,
  Live,
  Kept,
}

/// Sends one picture, unless there is none or the browser has it.
async fn send(browser_id: &str, profile_id: &str) -> Sent {
  if let Some((jpeg, host)) = working_picture(profile_id) {
    let Some(alone) = is_new(browser_id, profile_id, hash_of(&jpeg, &host)) else {
      return Sent::Nothing;
    };
    let width = if alone { WIDTH_ALONE } else { WIDTH };
    let small = tokio::task::spawn_blocking(move || smaller(&jpeg, width)).await;
    return match small {
      Ok(Some(jpeg)) if give(browser_id, &packed(profile_id, &host, now_ms(), &jpeg)) => Sent::Live,
      _ => Sent::Nothing,
    };
  }
  let picture = {
    let kept = kept();
    let Some(picture) = kept.get(profile_id) else {
      return Sent::Nothing;
    };
    if !crate::live_view::may_show(profile_id)
      || is_new(browser_id, profile_id, picture.hash).is_none()
    {
      return Sent::Nothing;
    }
    packed(profile_id, &picture.host, picture.at, &picture.jpeg)
  };
  if give(browser_id, &picture) {
    Sent::Kept
  } else {
    Sent::Nothing
  }
}

/// Notes that the browser gets this picture. None when it has it already, else
/// whether the page shows this profile alone.
fn is_new(browser_id: &str, profile_id: &str, hash: u64) -> Option<bool> {
  let mut looking = looking();
  let look = looking.get_mut(browser_id)?;
  (look.sent.insert(profile_id.to_string(), hash) != Some(hash))
    .then_some(look.profile_ids.len() == 1)
}

fn give(browser_id: &str, picture: &[u8]) -> bool {
  let (Some(shared), Some(computer_id)) = (state::shared_with(browser_id), state::computer_id())
  else {
    return false;
  };
  let Some(data) = shared.seal(SUBJECT, picture) else {
    return false;
  };
  crate::mcp_remote::offer_json(
    &json!({ "t": "live", "to": browser_id, "from": computer_id, "data": data }),
  )
}

/// The length of the header in two bytes, the header, then the JPEG.
fn packed(profile_id: &str, host: &str, at: u64, jpeg: &[u8]) -> Vec<u8> {
  let host: String = host.chars().take(253).collect();
  let header = json!({ "profileId": profile_id, "host": host, "at": at }).to_string();
  let mut out = Vec::with_capacity(2 + header.len() + jpeg.len());
  out.extend_from_slice(&(header.len() as u16).to_le_bytes());
  out.extend_from_slice(header.as_bytes());
  out.extend_from_slice(jpeg);
  out
}

fn smaller(jpeg: &[u8], width: u32) -> Option<Vec<u8>> {
  use image::codecs::jpeg::JpegEncoder;
  let picture = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).ok()?;
  let picture = if picture.width() > width {
    picture.thumbnail(width, width * 2)
  } else {
    picture
  };
  let mut out = Vec::new();
  JpegEncoder::new_with_quality(&mut out, QUALITY)
    .encode_image(&picture.to_rgb8())
    .ok()?;
  Some(out)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_picture_gets_small_and_carries_its_profile() {
    let mut big = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut big)
      .encode_image(&image::RgbImage::from_pixel(
        960,
        600,
        image::Rgb([9, 90, 200]),
      ))
      .unwrap();
    let small = smaller(&big, WIDTH).unwrap();
    let read = image::load_from_memory(&small).unwrap();
    assert_eq!((read.width(), read.height()), (480, 300));
    assert!(smaller(b"not a picture", WIDTH).is_none());

    let packed = packed("p1", "shop.example", 7, &small);
    let length = usize::from(u16::from_le_bytes([packed[0], packed[1]]));
    let header: serde_json::Value = serde_json::from_slice(&packed[2..2 + length]).unwrap();
    assert_eq!(header["profileId"], "p1");
    assert_eq!(header["host"], "shop.example");
    assert_eq!(header["at"], 7);
    assert_eq!(&packed[2 + length..], small.as_slice());
  }

  #[test]
  #[serial_test::serial(web_state)]
  fn nobody_who_is_not_allowed_gets_a_picture() {
    state::close();
    heard("stranger", "v1.AAAA.AAAA");
    assert!(!watched());
    assert!(targets().is_empty());
  }
}
