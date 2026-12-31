//! Live pictures of running browsers, in the tiles of the page and in the one
//! window shown large.
//!
//! The page says which tiles it shows ([`watch_live_pictures`]). One loop
//! ([`arrange`]) decides once a second, and at each change, which browser may
//! be recorded and how often, and one [`watcher`] for each browser does it.
//! Seeing a picture is free. Input into it is part of browser automation.

mod budget;
mod input;
mod message;
mod pictures;
mod sight;
mod watcher;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::{mpsc, watch, Notify};

use budget::Priority;
use input::LiveInput;
use sight::{Sight, Window};
use watcher::Plan;

const SETTINGS_EVENT: &str = "live-picture-settings-changed";
/// How often the windows of the system are looked at while tiles are open.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How often pictures of ended browsers are looked for while no tile is open.
const TIDY_EVERY: Duration = Duration::from_secs(30);
/// A tile that scrolls out and back in keeps its connection this long.
const KEEP_CONNECTION: Duration = Duration::from_secs(10);
/// How long one request for a still keeps its profile watched.
const STILL_WANTED: Duration = Duration::from_secs(8);
const STILL_WIDTH: u32 = 640;
const SMALLEST_SIDE: u32 = 80;
const LARGEST_SIDE: u32 = 2560;
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_LONGEST: Duration = Duration::from_secs(15);

static CONNECTIONS: crate::log_streak::KeyedStreak =
  crate::log_streak::KeyedStreak::new(module_path!(), "Live picture connection");
static CHANGED: Notify = Notify::const_new();
static ARRANGING: AtomicBool = AtomicBool::new(false);
static ENGINE: LazyLock<Mutex<Engine>> = LazyLock::new(Default::default);

/// One tile of the page. The size is in device pixels.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tile {
  profile_id: String,
  width: u32,
  height: u32,
  priority: Priority,
}

impl Tile {
  fn size(&self) -> (u32, u32) {
    let side = |side: u32| side.clamp(SMALLEST_SIDE, LARGEST_SIDE);
    let width = side(self.width);
    if self.priority == Priority::Open {
      (width, side(self.height))
    } else {
      // A tile is filled in its width and crops the page at the bottom, so a
      // tall page must not be made narrower to fit.
      (width, side(width * 2))
    }
  }
}

/// What the watcher of a browser learned about it.
#[derive(Default)]
struct Facts {
  /// 0 while no browser runs on this device.
  pid: AtomicU32,
  headless: AtomicBool,
  relayed: AtomicBool,
}

struct Watcher {
  generation: u64,
  plan: watch::Sender<Plan>,
  inputs: mpsc::UnboundedSender<LiveInput>,
  facts: Arc<Facts>,
  unwanted_since: Option<Instant>,
}

#[derive(Default)]
struct Engine {
  tiles: Vec<Tile>,
  page_visible: bool,
  /// Profiles whose tile was open at the last round.
  open: HashSet<String>,
  /// Requests for a still, and until when they count.
  stills: HashMap<String, Instant>,
  /// Until when somebody away from this computer looks at a still.
  afar_until: Option<Instant>,
  watchers: HashMap<String, Watcher>,
  choices: Option<Choices>,
  generation: u64,
}

fn engine() -> MutexGuard<'static, Engine> {
  ENGINE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The person's choices, kept on this device.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choices {
  shown: bool,
  hidden_profile_ids: Vec<String>,
}

impl Choices {
  fn stored() -> Self {
    Self::of(
      crate::settings_manager::SettingsManager::instance()
        .load_settings()
        .unwrap_or_default(),
    )
  }

  fn of(settings: crate::settings_manager::AppSettings) -> Self {
    Self {
      shown: settings.live_pictures.unwrap_or(true),
      hidden_profile_ids: settings.live_pictures_hidden,
    }
  }

  fn allow(&self, profile_id: &str) -> bool {
    self.shown && !self.hidden_profile_ids.iter().any(|id| id == profile_id)
  }
}

fn choices() -> Choices {
  if let Some(choices) = engine().choices.clone() {
    return choices;
  }
  let stored = Choices::stored();
  engine().choices = Some(stored.clone());
  stored
}

/// Whether a browser may be recorded now without waking up its page.
///
/// A page that the person cannot see is put to sleep by the browser, and
/// recording it would wake it up. `held` is a page that is awake for another
/// reason: Donut's agent drives it, or the person uses it in the large window.
fn may_record(sight: Sight, headless: bool, held: bool) -> bool {
  match sight {
    Sight::Visible | Sight::Unknown => true,
    // On Linux a browser does not know that its window is covered.
    Sight::Covered => cfg!(target_os = "linux") || headless || held,
    Sight::Minimized => headless || held,
  }
}

fn start_arranging() {
  if ARRANGING.swap(true, Ordering::SeqCst) {
    return;
  }
  tauri::async_runtime::spawn(async {
    loop {
      let next = arrange().await;
      match next {
        Some(wait) => {
          let _ = tokio::time::timeout(wait, CHANGED.notified()).await;
        }
        None => CHANGED.notified().await,
      }
    }
  });
}

/// Something changed that the next look should not wait for.
pub fn look_again() {
  if ARRANGING.load(Ordering::SeqCst) {
    CHANGED.notify_one();
  }
}

/// The tiles of the page and the stills asked for, one entry for each profile
/// whose picture may be shown.
fn wanted(engine: &mut Engine, choices: &Choices) -> Vec<Tile> {
  let now = Instant::now();
  engine.stills.retain(|_, until| *until > now);
  let mut tiles = engine.tiles.clone();
  for profile_id in engine.stills.keys() {
    if !tiles.iter().any(|tile| tile.profile_id == *profile_id) {
      tiles.push(Tile {
        profile_id: profile_id.clone(),
        width: STILL_WIDTH,
        height: STILL_WIDTH,
        priority: Priority::Agent,
      });
    }
  }
  tiles.retain(|tile| choices.allow(&tile.profile_id));
  tiles
}

/// One round: starts, plans and ends the watchers. Returns how long the next
/// round may wait, `None` for as long as nothing changes.
async fn arrange() -> Option<Duration> {
  let choices = choices();
  let (tiles, page_visible, any) = {
    let mut engine = engine();
    let tiles = wanted(&mut engine, &choices);
    let any = !engine.watchers.is_empty();
    (tiles, engine.page_visible, any)
  };
  if tiles.is_empty() && !any {
    pictures::forget_ended(crate::proxy_storage::is_process_running);
    return pictures::any().then_some(TIDY_EVERY);
  }
  let windows = tokio::task::spawn_blocking(|| sight::recent(Duration::ZERO))
    .await
    .unwrap_or_default();
  let in_sight = page_visible
    && !matches!(
      sight::of_process(std::process::id(), &windows),
      Sight::Covered | Sight::Minimized
    );
  let person_uses = tiles.iter().any(|tile| tile.priority == Priority::Open)
    && crate::cloud_auth::CLOUD_AUTH
      .can_use_browser_automation()
      .await;
  // An agent connected from outside may only read, which does not wake a page.
  let agents: HashSet<String> = tiles
    .iter()
    .map(|tile| &tile.profile_id)
    .filter(|id| crate::agent_tasks::working_in(id))
    .cloned()
    .collect();
  let priorities: Vec<Priority> = tiles.iter().map(|tile| tile.priority).collect();
  let afar = engine()
    .afar_until
    .is_some_and(|until| until > Instant::now());
  let intervals = budget::intervals(&priorities, in_sight || afar);

  let mut engine = engine();
  let open: HashSet<String> = tiles.iter().map(|tile| tile.profile_id.clone()).collect();
  for (tile, interval) in tiles.iter().zip(intervals) {
    let agent = agents.contains(&tile.profile_id);
    let held = agent || (person_uses && tile.priority == Priority::Open);
    let facts = engine
      .watchers
      .get(&tile.profile_id)
      .map(|watcher| watcher.facts.clone());
    let plan = plan(
      tile,
      interval,
      facts.as_deref(),
      &windows,
      in_sight || afar,
      agent,
      held,
    );
    let opened = !engine.open.contains(&tile.profile_id);
    match engine.watchers.get_mut(&tile.profile_id) {
      Some(watcher) => {
        watcher.unwanted_since = None;
        watcher.plan.send_if_modified(|current| {
          let changed = *current != plan;
          if changed {
            *current = plan;
          }
          changed
        });
        if opened {
          let pid = watcher.facts.pid.load(Ordering::SeqCst);
          pictures::begin(&tile.profile_id, (pid != 0).then_some(pid));
        }
      }
      None => {
        engine.generation += 1;
        let watcher = start_watcher(&tile.profile_id, engine.generation, plan);
        engine.watchers.insert(tile.profile_id.clone(), watcher);
      }
    }
  }
  engine.watchers.retain(|profile_id, watcher| {
    if open.contains(profile_id) {
      return true;
    }
    watcher
      .plan
      .send_if_modified(|plan| std::mem::replace(&mut plan.capture, false));
    let since = *watcher.unwanted_since.get_or_insert_with(Instant::now);
    since.elapsed() < KEEP_CONNECTION
  });
  engine.open = open;
  Some(LOOK_EVERY)
}

fn plan(
  tile: &Tile,
  interval: Duration,
  facts: Option<&Facts>,
  windows: &[Window],
  in_sight: bool,
  agent: bool,
  held: bool,
) -> Plan {
  let (width, height) = tile.size();
  let pid = facts.map_or(0, |facts| facts.pid.load(Ordering::SeqCst));
  let read =
    |fact: fn(&Facts) -> &AtomicBool| facts.is_some_and(|facts| fact(facts).load(Ordering::SeqCst));
  let (relayed, headless) = (read(|facts| &facts.relayed), read(|facts| &facts.headless));
  let capture = if relayed || headless {
    // Its window is never covered by the app, so nothing must be kept.
    in_sight
  } else {
    pid != 0 && may_record(sight::of_process(pid, windows), headless, held)
  };
  Plan {
    capture,
    width,
    height,
    interval,
    guard: (pid != 0 && !relayed && !headless && !held).then_some(pid),
    agent,
    titles: sight::titles(pid, windows)
      .into_iter()
      .map(str::to_string)
      .collect(),
  }
}

fn start_watcher(profile_id: &str, generation: u64, plan: Plan) -> Watcher {
  let (plan, mut plans) = watch::channel(plan);
  let (inputs, mut received) = mpsc::unbounded_channel();
  let facts = Arc::new(Facts::default());
  let learned = facts.clone();
  let profile_id = profile_id.to_string();
  tauri::async_runtime::spawn(async move {
    keep_watching(&profile_id, &learned, &mut plans, &mut received).await;
    let mut engine = engine();
    if engine
      .watchers
      .get(&profile_id)
      .is_some_and(|watcher| watcher.generation == generation)
    {
      engine.watchers.remove(&profile_id);
    }
  });
  Watcher {
    generation,
    plan,
    inputs,
    facts,
    unwanted_since: None,
  }
}

/// Watches a profile's browser, again after each end, until its tile is gone
/// for good.
async fn keep_watching(
  profile_id: &str,
  facts: &Facts,
  plans: &mut watch::Receiver<Plan>,
  inputs: &mut mpsc::UnboundedReceiver<LiveInput>,
) {
  let mut retry = RETRY_FIRST;
  let mut shown = false;
  loop {
    let profile = crate::profile::ProfileManager::instance()
      .find_profile(profile_id)
      .map_err(|e| e.to_string());
    let Ok(profile) = profile else {
      pictures::forget(profile_id);
      return;
    };
    let pid = profile
      .process_id
      .filter(|pid| crate::proxy_storage::is_process_running(*pid));
    let target = match pid {
      Some(_) => None,
      None => remote(&profile).await,
    };
    let runs = pid.is_some() || target.is_some();
    facts.relayed.store(target.is_some(), Ordering::SeqCst);
    if let Some(pid) = pid {
      facts.headless.store(is_headless(pid), Ordering::SeqCst);
    }
    facts.pid.store(pid.unwrap_or(0), Ordering::SeqCst);
    if runs {
      pictures::begin(profile_id, pid);
      shown = true;
      look_again();
      let started = Instant::now();
      match watcher::watch(&profile, target.as_ref(), plans, inputs).await {
        Ok(()) => return,
        Err(e) => {
          let ended = pid.is_some_and(|pid| !crate::proxy_storage::is_process_running(pid));
          if started.elapsed() > RETRY_LONGEST {
            retry = RETRY_FIRST;
          }
          if ended {
            log::debug!("Live picture ended profile={profile_id} err=\"{e}\"");
          } else if started.elapsed() < RETRY_FIRST {
            CONNECTIONS.failed(&format!("profile={profile_id}"), e);
          } else {
            CONNECTIONS.succeeded(&format!("profile={profile_id}"));
          }
        }
      }
    } else if std::mem::take(&mut shown) {
      pictures::forget(profile_id);
    }
    let wait = tokio::time::sleep(retry);
    tokio::pin!(wait);
    loop {
      tokio::select! {
        () = &mut wait => break,
        changed = plans.changed() => if changed.is_err() {
          return;
        },
        // Input for a page that is not there.
        input = inputs.recv() => if input.is_none() {
          return;
        },
      }
    }
    retry = (retry * 2).min(RETRY_LONGEST);
  }
}

/// The relay to the profile's cloud session, when one runs.
async fn remote(profile: &crate::profile::BrowserProfile) -> Option<crate::cdp_target::CdpTarget> {
  if !crate::cloud_auth::CLOUD_AUTH.is_logged_in().await {
    return None;
  }
  crate::cdp_target::remote_target(profile)
    .await
    .ok()
    .flatten()
}

fn is_headless(pid: u32) -> bool {
  use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
  let pid = Pid::from_u32(pid);
  let Ok(mut system) = System::new() else {
    return false;
  };
  system.refresh_processes_specifics(
    ProcessesToUpdate::Some(&[pid]),
    true,
    ProcessRefreshKind::nothing()
      .with_cmd(UpdateKind::Always)
      .without_tasks(),
  );
  system.process(pid).is_some_and(|process| {
    process
      .cmd()
      .iter()
      .any(|arg| arg.to_string_lossy().starts_with("--headless"))
  })
}

/// The last picture of a running profile and its site, and a request to keep
/// it fresh for a while.
pub fn still(profile_id: &str) -> Option<(Vec<u8>, String)> {
  if !choices().allow(profile_id) {
    return None;
  }
  engine()
    .stills
    .insert(profile_id.to_string(), Instant::now() + STILL_WANTED);
  start_arranging();
  look_again();
  pictures::last(profile_id)
}

/// The same for the person who looks from another device: the app itself may be
/// out of sight, and the picture is fresh all the same. None while the last
/// picture is older than `age`: it shows what was there before the agent came.
pub fn still_from_afar(profile_id: &str, age: Duration) -> Option<(Vec<u8>, String)> {
  engine().afar_until = Some(Instant::now() + STILL_WANTED);
  still(profile_id)?;
  pictures::last_within(profile_id, age)
}

/// The last picture that is not older than `age`, as it is, without a new one.
pub fn seen_within(profile_id: &str, age: Duration) -> Option<(Vec<u8>, String)> {
  may_show(profile_id)
    .then(|| pictures::last_within(profile_id, age))
    .flatten()
}

/// Whether live pictures are on, and not hidden for this profile.
pub fn may_show(profile_id: &str) -> bool {
  choices().allow(profile_id)
}

/// Whether live pictures are on.
pub fn shown() -> bool {
  choices().shown
}

/// The page is ready: its pictures come through `channel`.
#[tauri::command]
pub async fn open_live_pictures(channel: Channel<InvokeResponseBody>) -> Result<(), String> {
  pictures::open(channel);
  engine().open.clear();
  Ok(())
}

/// The tiles the page shows now, all of them, and whether the page is visible.
#[tauri::command]
pub async fn watch_live_pictures(tiles: Vec<Tile>, visible: bool) -> Result<(), String> {
  {
    let mut engine = engine();
    engine.tiles = tiles;
    engine.page_visible = visible;
  }
  start_arranging();
  look_again();
  Ok(())
}

/// The page handled `count` messages, so more may come.
#[tauri::command]
pub async fn live_pictures_drawn(count: u32) -> Result<(), String> {
  pictures::drawn(count);
  Ok(())
}

/// Sends the person's input to the page of a live picture. False when no
/// picture of the profile is live.
#[tauri::command]
pub async fn live_view_input(profile_id: String, input: LiveInput) -> Result<bool, String> {
  if !crate::agent_tasks::working_in(&profile_id)
    && !crate::cloud_auth::CLOUD_AUTH
      .can_use_browser_automation()
      .await
  {
    return Err(crate::backend_error("PREVIEWS_NOT_ENTITLED"));
  }
  let sent = engine()
    .watchers
    .get(&profile_id)
    .is_some_and(|watcher| watcher.plan.borrow().capture && watcher.inputs.send(input).is_ok());
  if sent {
    crate::human_activity::note_view_input(&profile_id);
  }
  Ok(sent)
}

#[tauri::command]
pub async fn get_live_picture_settings() -> Result<Choices, String> {
  Ok(choices())
}

fn choose(change: impl FnOnce(&mut crate::settings_manager::AppSettings)) -> Result<(), String> {
  crate::settings_manager::SettingsManager::instance()
    .edit(change)
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  let stored = Choices::stored();
  engine().choices = Some(stored.clone());
  if !stored.shown {
    pictures::forget_all();
  }
  for profile_id in &stored.hidden_profile_ids {
    pictures::forget(profile_id);
  }
  look_again();
  crate::agent_tasks::web::pictures_changed();
  let _ = crate::events::emit(SETTINGS_EVENT, stored);
  Ok(())
}

/// The switch "Show live pictures" for all profiles.
#[tauri::command]
pub async fn set_live_pictures_shown(shown: bool) -> Result<(), String> {
  choose(|settings| settings.live_pictures = Some(shown))
}

/// Hides or shows the picture of one profile.
#[tauri::command]
pub async fn set_profile_picture_hidden(profile_id: String, hidden: bool) -> Result<(), String> {
  let profiles = crate::profile::ProfileManager::instance();
  profiles
    .find_profile(&profile_id)
    .map_err(|_| crate::backend_error("PROFILE_NOT_FOUND"))?;
  choose(|settings| {
    settings
      .live_pictures_hidden
      .retain(|id| *id != profile_id && profiles.find_profile(id).is_ok());
    if hidden {
      settings.live_pictures_hidden.push(profile_id);
    }
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn tile(profile_id: &str, priority: Priority) -> Tile {
    Tile {
      profile_id: profile_id.to_string(),
      width: 300,
      height: 190,
      priority,
    }
  }

  #[test]
  fn a_page_out_of_sight_is_never_recorded_unless_it_is_awake_already() {
    assert!(may_record(Sight::Visible, false, false));
    assert!(!may_record(Sight::Minimized, false, false));
    assert_eq!(
      may_record(Sight::Covered, false, false),
      cfg!(target_os = "linux")
    );
    assert!(may_record(Sight::Minimized, false, true));
    assert!(may_record(Sight::Minimized, true, false));
  }

  #[test]
  fn nothing_is_recorded_before_the_browser_is_known() {
    let tile = tile("a", Priority::Rest);
    let second = Duration::from_secs(1);
    assert!(!plan(&tile, second, None, &[], true, false, false).capture);
    let facts = Facts::default();
    facts.pid.store(7, Ordering::SeqCst);
    assert!(plan(&tile, second, Some(&facts), &[], true, false, false).capture);
  }

  #[test]
  fn a_cloud_session_rests_while_the_app_is_out_of_sight() {
    let tile = tile("a", Priority::Rest);
    let facts = Facts::default();
    facts.relayed.store(true, Ordering::SeqCst);
    let second = Duration::from_secs(1);
    assert!(plan(&tile, second, Some(&facts), &[], true, false, false).capture);
    assert!(!plan(&tile, second, Some(&facts), &[], false, false, false).capture);
  }

  #[test]
  fn pictures_are_on_until_the_person_turns_them_off() {
    let shown = |live_pictures| {
      Choices::of(crate::settings_manager::AppSettings {
        live_pictures,
        ..Default::default()
      })
      .shown
    };
    assert!(shown(None));
    assert!(shown(Some(true)));
    assert!(!shown(Some(false)));
  }

  #[test]
  fn hidden_profiles_and_the_switch_leave_no_tile() {
    let mut engine = Engine {
      tiles: vec![tile("a", Priority::Rest), tile("b", Priority::Rest)],
      ..Engine::default()
    };
    engine
      .stills
      .insert("c".to_string(), Instant::now() + STILL_WANTED);
    let mut choices = Choices {
      shown: true,
      hidden_profile_ids: vec!["b".to_string()],
    };
    let ids =
      |tiles: Vec<Tile>| -> Vec<String> { tiles.into_iter().map(|tile| tile.profile_id).collect() };
    assert_eq!(ids(wanted(&mut engine, &choices)), ["a", "c"]);
    choices.shown = false;
    assert!(wanted(&mut engine, &choices).is_empty());
  }

  #[test]
  fn a_tile_is_read_as_the_page_sends_it_and_kept_in_bounds() {
    let read = |width: u32, priority: &str| -> Tile {
      serde_json::from_value(serde_json::json!({
        "profileId": "a", "width": width, "height": 100, "priority": priority,
      }))
      .unwrap()
    };
    assert_eq!(read(10, "rest").size(), (80, 160));
    assert_eq!(read(9999, "open").size(), (LARGEST_SIDE, 100));
    assert_eq!(read(320, "watched").priority, Priority::Watched);
  }
}
