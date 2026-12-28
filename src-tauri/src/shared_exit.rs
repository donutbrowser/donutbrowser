//! Which other profiles reach the internet from the same exit IP.
//!
//! Off unless the person turned on `warn_shared_exit`. While it is off,
//! nothing here runs and nothing is kept.
//!
//! Every address comes from the exit measurement a launch makes for the
//! fingerprint gate or for WebRTC, together with the time of that measurement.
//! An exit that could not be measured gives no finding.
//!
//! The evidence differs in strength, and each finding says which one it has
//! (`ExitEvidence`): a profile that is open now is not the same claim as an
//! address a profile had some days ago, because a rotating proxy moves on.
//!
//! The store stays on this device and goes when the profile is deleted. An
//! ephemeral or password-protected profile promises to leave nothing readable
//! on disk, so its exit is kept in memory only. Addresses are never logged.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, MutexGuard};

use crate::fingerprint_consistency::{self, MeasuredExit};
use crate::profile::types::BrowserProfile;

/// An older address says too little about where a profile is reached from.
const REMEMBER_SECS: u64 = 7 * 24 * 60 * 60;

/// How long a measurement of an open profile still describes its exit now.
const CURRENT_SECS: u64 = 30 * 60;

/// How strong the claim about the other profile is, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitEvidence {
  /// Open, through the same proxy or VPN: the exit is shared by definition.
  SameRoute,
  /// Open, and measured at this address a moment ago.
  Now,
  /// Open, but its exit was measured a while ago.
  Open,
  /// Not open. It had this address at `measured_at`.
  Earlier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedExit {
  pub profile_id: String,
  pub profile_name: String,
  pub evidence: ExitEvidence,
  /// Unix seconds the other profile's exit was measured. `None` when the
  /// shared route is the evidence.
  pub measured_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ExitRecord {
  ip: IpAddr,
  measured_at: u64,
  /// Whether the profile's latest launch had this exit. False after a launch
  /// whose exit nobody measured: the address belongs to an earlier session.
  latest: bool,
}

type Store = BTreeMap<String, ExitRecord>;

/// One read-modify-write of the file at a time.
static STORE_LOCK: Mutex<()> = Mutex::new(());
/// Exits of the profiles that leave nothing on disk.
static PRIVATE: LazyLock<Mutex<HashMap<String, ExitRecord>>> = LazyLock::new(Default::default);
/// Profiles past the gate whose browser is not up yet, so two launches at the
/// same moment still see each other.
static LAUNCHING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn enabled() -> bool {
  crate::settings_manager::SettingsManager::instance()
    .load_settings()
    .is_ok_and(|settings| settings.warn_shared_exit)
}

fn store_path() -> PathBuf {
  crate::app_dirs::data_dir().join("profile_exits.json")
}

fn read_store() -> Store {
  std::fs::read(store_path())
    .ok()
    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    .unwrap_or_default()
}

fn update(change: impl FnOnce(&mut Store) -> bool) {
  let _guard = lock(&STORE_LOCK);
  let mut store = read_store();
  if !change(&mut store) {
    return;
  }
  let written = serde_json::to_vec(&store)
    .map_err(std::io::Error::other)
    .and_then(|bytes| crate::profile::encryption::atomic_write(&store_path(), &bytes));
  if let Err(e) = written {
    log::warn!("Profile exits save failed err=\"{e}\"");
  }
}

fn leaves_nothing_on_disk(profile: &BrowserProfile) -> bool {
  profile.ephemeral || profile.password_protected
}

/// An IPv4 address written as IPv6 is still that IPv4 address. Otherwise the
/// two families never match: they are different addresses of an exit, and only
/// one of them was measured.
fn parse_ip(ip: &str) -> Option<IpAddr> {
  ip.trim().parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

/// What is known about another profile when a launch looks for a shared exit.
struct OtherProfile<'a> {
  id: String,
  name: &'a str,
  open: bool,
  route: Option<String>,
  record: Option<ExitRecord>,
}

fn evidence_of(
  other: &OtherProfile<'_>,
  ip: IpAddr,
  route: &str,
  now: u64,
) -> Option<(ExitEvidence, Option<u64>)> {
  if other.open && other.route.as_deref() == Some(route) {
    return Some((ExitEvidence::SameRoute, None));
  }
  let record = other.record.as_ref().filter(|record| record.ip == ip)?;
  let age = now.saturating_sub(record.measured_at);
  let evidence = if other.open && record.latest {
    if age < CURRENT_SECS {
      ExitEvidence::Now
    } else {
      ExitEvidence::Open
    }
  } else if age < REMEMBER_SECS {
    ExitEvidence::Earlier
  } else {
    return None;
  };
  Some((evidence, Some(record.measured_at)))
}

/// Strongest evidence first, then the most recent.
fn shared_with(others: &[OtherProfile<'_>], ip: IpAddr, route: &str, now: u64) -> Vec<SharedExit> {
  let mut found: Vec<SharedExit> = others
    .iter()
    .filter_map(|other| {
      let (evidence, measured_at) = evidence_of(other, ip, route, now)?;
      Some(SharedExit {
        profile_id: other.id.clone(),
        profile_name: other.name.to_string(),
        evidence,
        measured_at,
      })
    })
    .collect();
  found.sort_by(|a, b| {
    a.evidence
      .cmp(&b.evidence)
      .then(b.measured_at.cmp(&a.measured_at))
      .then_with(|| a.profile_name.cmp(&b.profile_name))
  });
  found
}

fn find_locked(profile: &BrowserProfile, launching: &HashSet<String>) -> Vec<SharedExit> {
  let Some(key) = fingerprint_consistency::exit_cache_key(profile) else {
    return Vec::new();
  };
  let Some(ip) = fingerprint_consistency::measured_exit(&key).and_then(|exit| parse_ip(&exit.ip))
  else {
    return Vec::new();
  };
  let profiles = match crate::profile::ProfileManager::instance().list_profiles() {
    Ok(profiles) => profiles,
    Err(e) => {
      log::warn!(
        "Shared exit check skipped, profiles unreadable profile={} err=\"{e}\"",
        profile.id
      );
      return Vec::new();
    }
  };
  let accepted = crate::launch_gate_prefs::accepted_exit_peers(&profile.id.to_string());
  let stored = read_store();
  let private = lock(&PRIVATE);
  let others: Vec<OtherProfile<'_>> = profiles
    .iter()
    .filter(|other| other.id != profile.id)
    .filter_map(|other| {
      let id = other.id.to_string();
      if accepted.contains(&id) {
        return None;
      }
      let open = launching.contains(&id) || crate::profile::trash::is_running_locally(other);
      let route = open
        .then(|| fingerprint_consistency::exit_cache_key(other))
        .flatten();
      let record = private
        .get(&id)
        .or_else(|| stored.get(&id))
        .cloned()
        // Open since before the warning was turned on: its route may have
        // been measured for that launch.
        .or_else(|| {
          let exit = fingerprint_consistency::last_measured_exit(route.as_ref()?)?;
          record_of(&exit)
        });
      Some(OtherProfile {
        id,
        name: &other.name,
        open,
        route: route.map(|key| key.identity),
        record,
      })
    })
    .collect();
  shared_with(&others, ip, &key.identity, crate::proxy_manager::now_secs())
}

fn record_of(exit: &MeasuredExit) -> Option<ExitRecord> {
  Some(ExitRecord {
    ip: parse_ip(&exit.ip)?,
    measured_at: exit.measured_at,
    latest: true,
  })
}

/// The profiles that share the exit measured for `profile`, minus the pairs
/// the person accepted. Reads only what is already measured.
pub fn find(profile: &BrowserProfile) -> Vec<SharedExit> {
  if !enabled() {
    return Vec::new();
  }
  find_locked(profile, &lock(&LAUNCHING))
}

/// One launch, from the gate until its browser is recorded or the launch
/// fails.
pub struct ExitClaim {
  profile_id: String,
}

impl ExitClaim {
  pub fn new(profile: &BrowserProfile) -> Self {
    Self {
      profile_id: profile.id.to_string(),
    }
  }

  /// The browser is up: remember the exit it was launched with. `routed` is
  /// false when it went out directly, whatever route the profile names.
  pub fn launched(&self, profile: &BrowserProfile, routed: bool) {
    if !enabled() {
      return;
    }
    let exit = fingerprint_consistency::exit_cache_key(profile)
      .filter(|_| routed)
      .and_then(|key| fingerprint_consistency::measured_exit(&key))
      .and_then(|exit| record_of(&exit));
    remember(profile, exit);
  }
}

impl Drop for ExitClaim {
  fn drop(&mut self) {
    lock(&LAUNCHING).remove(&self.profile_id);
  }
}

/// Let `profile` go on with its launch: from here on other launches see it as
/// open.
pub fn claim(profile: &BrowserProfile) {
  lock(&LAUNCHING).insert(profile.id.to_string());
}

/// `find`, and `claim` in the same step when nothing was found, so of two
/// launches at the same moment one always sees the other.
pub fn find_or_claim(profile: &BrowserProfile) -> Vec<SharedExit> {
  let mut launching = lock(&LAUNCHING);
  let found = find_locked(profile, &launching);
  if found.is_empty() {
    launching.insert(profile.id.to_string());
  }
  found
}

/// Whether the entry changed. A launch with no measured exit keeps the address
/// of the earlier session, no longer as the current one.
fn set_record(slot: &mut Option<ExitRecord>, exit: Option<ExitRecord>) -> bool {
  match (exit, slot.as_mut()) {
    (Some(exit), _) => *slot = Some(exit),
    (None, Some(record)) if record.latest => record.latest = false,
    (None, _) => return false,
  }
  true
}

fn remember(profile: &BrowserProfile, exit: Option<ExitRecord>) {
  let id = profile.id.to_string();
  if leaves_nothing_on_disk(profile) {
    let mut private = lock(&PRIVATE);
    let mut slot = private.remove(&id);
    set_record(&mut slot, exit);
    private.extend(slot.map(|record| (id, record)));
    return;
  }
  let now = crate::proxy_manager::now_secs();
  update(|store| {
    let mut slot = store.remove(&id);
    let changed = set_record(&mut slot, exit);
    store.extend(slot.map(|record| (id, record)));
    if changed {
      store.retain(|_, record| now.saturating_sub(record.measured_at) < REMEMBER_SECS);
    }
    changed
  });
}

/// The profile is gone for good, or must leave nothing on disk from now on.
pub fn forget(profile_id: &str) {
  lock(&PRIVATE).remove(profile_id);
  update(|store| store.remove(profile_id).is_some());
}

/// The warning was turned off, so nothing of it stays.
pub fn forget_all() {
  lock(&PRIVATE).clear();
  let _guard = lock(&STORE_LOCK);
  match std::fs::remove_file(store_path()) {
    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
      log::warn!("Profile exits delete failed err=\"{e}\"");
    }
    _ => {}
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const NOW: u64 = 1_800_000_000;
  const HOUR: u64 = 60 * 60;

  fn ip(text: &str) -> IpAddr {
    parse_ip(text).unwrap()
  }

  fn record(address: &str, age: u64) -> ExitRecord {
    ExitRecord {
      ip: ip(address),
      measured_at: NOW - age,
      latest: true,
    }
  }

  fn other<'a>(
    name: &'a str,
    open: bool,
    route: &str,
    record: Option<ExitRecord>,
  ) -> OtherProfile<'a> {
    OtherProfile {
      id: name.to_string(),
      name,
      open,
      route: open.then(|| route.to_string()),
      record,
    }
  }

  fn evidence(other: OtherProfile<'_>) -> Option<ExitEvidence> {
    shared_with(&[other], ip("203.0.113.7"), "http://mine:1", NOW)
      .first()
      .map(|found| found.evidence)
  }

  fn profile() -> BrowserProfile {
    BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: "p".into(),
      browser: "wayfern".into(),
      ..Default::default()
    }
  }

  #[test]
  fn an_open_profile_on_the_same_route_shares_the_exit_without_a_record() {
    assert_eq!(
      evidence(other("a", true, "http://mine:1", None)),
      Some(ExitEvidence::SameRoute)
    );
    assert_eq!(evidence(other("a", false, "http://mine:1", None)), None);
  }

  #[test]
  fn two_different_proxies_with_one_exit_are_found_by_the_measured_address() {
    let shared = Some(record("203.0.113.7", 60));
    assert_eq!(
      evidence(other("a", true, "http://theirs:1", shared)),
      Some(ExitEvidence::Now)
    );
    let elsewhere = Some(record("203.0.113.8", 60));
    assert_eq!(
      evidence(other("a", true, "http://theirs:1", elsewhere)),
      None
    );
  }

  #[test]
  fn the_claim_weakens_with_the_age_of_the_measurement() {
    let at = |open, age| evidence(other("a", open, "r", Some(record("203.0.113.7", age))));
    assert_eq!(at(true, 5 * HOUR), Some(ExitEvidence::Open));
    assert_eq!(at(false, 60), Some(ExitEvidence::Earlier));
    assert_eq!(at(false, 3 * HOUR), Some(ExitEvidence::Earlier));
    assert_eq!(at(false, REMEMBER_SECS), None);
  }

  #[test]
  fn an_open_profile_whose_exit_was_not_measured_only_had_the_old_address() {
    let mut old = record("203.0.113.7", 60);
    old.latest = false;
    assert_eq!(
      evidence(other("a", true, "r", Some(old))),
      Some(ExitEvidence::Earlier)
    );
  }

  #[test]
  fn ipv4_never_matches_ipv6_but_a_mapped_ipv4_is_the_same_address() {
    assert_eq!(ip("::ffff:203.0.113.7"), ip("203.0.113.7"));
    assert_eq!(
      evidence(other("a", true, "r", Some(record("2001:db8::7", 60)))),
      None
    );
    assert_eq!(ip("2001:0db8:0:0::7"), ip("2001:db8::7"));
  }

  #[test]
  fn the_strongest_evidence_comes_first_then_the_most_recent() {
    let address = "203.0.113.7";
    let others = [
      other("old", false, "r", Some(record(address, 9 * HOUR))),
      other("recent", false, "r", Some(record(address, HOUR))),
      other("route", true, "mine", None),
      other("now", true, "r", Some(record(address, 60))),
    ];
    let names: Vec<String> = shared_with(&others, ip(address), "mine", NOW)
      .into_iter()
      .map(|found| found.profile_name)
      .collect();
    assert_eq!(names, ["route", "now", "recent", "old"]);
  }

  #[test]
  fn an_exit_is_kept_on_disk_until_the_profile_is_deleted() {
    let _guard = crate::app_dirs::set_test_data_dir(tempfile::tempdir().expect("tempdir").keep());
    let profile = profile();
    let id = profile.id.to_string();
    let now = crate::proxy_manager::now_secs();
    let exit = ExitRecord {
      ip: ip("203.0.113.7"),
      measured_at: now,
      latest: true,
    };
    remember(&profile, Some(exit.clone()));
    assert_eq!(read_store().get(&id), Some(&exit));

    // A launch nobody measured keeps the address as an earlier one.
    remember(&profile, None);
    assert!(!read_store()[&id].latest);

    forget(&id);
    assert!(read_store().is_empty());
  }

  #[test]
  fn an_ephemeral_or_protected_profile_leaves_nothing_on_disk() {
    let _guard = crate::app_dirs::set_test_data_dir(tempfile::tempdir().expect("tempdir").keep());
    let mut ephemeral = profile();
    ephemeral.ephemeral = true;
    let mut protected = profile();
    protected.password_protected = true;
    for profile in [&ephemeral, &protected] {
      remember(profile, Some(record("203.0.113.7", 0)));
      assert!(!store_path().exists());
      assert!(lock(&PRIVATE).contains_key(&profile.id.to_string()));
      forget(&profile.id.to_string());
      assert!(!lock(&PRIVATE).contains_key(&profile.id.to_string()));
    }
  }

  #[test]
  fn turning_the_warning_off_deletes_the_file() {
    let _guard = crate::app_dirs::set_test_data_dir(tempfile::tempdir().expect("tempdir").keep());
    let now = crate::proxy_manager::now_secs();
    remember(
      &profile(),
      Some(ExitRecord {
        ip: ip("203.0.113.7"),
        measured_at: now,
        latest: true,
      }),
    );
    assert!(store_path().exists());
    forget_all();
    assert!(!store_path().exists());
  }

  #[test]
  fn nothing_is_found_while_the_warning_is_off() {
    let _guard = crate::app_dirs::set_test_data_dir(tempfile::tempdir().expect("tempdir").keep());
    assert!(!enabled());
    assert!(find(&profile()).is_empty());
  }
}
