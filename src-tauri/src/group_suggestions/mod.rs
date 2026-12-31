//! Suggests how to sort the profiles without a group into the groups that
//! exist, or into new ones. All on this computer: it reads what Donut has about
//! the profiles, and from their own files the sites they know. Those stay in memory for the time of one answer and never reach a log,
//! an error or the sync. `engine` decides; it moves nothing.

mod engine;
mod sites;
mod thread;

use std::collections::HashMap;
use std::time::Instant;

use serde::Serialize;

use crate::profile::{BrowserProfile, ProfileManager};
use crate::team_rights::Right;
use engine::{Facts, Model, Reason, Table, Target};

/// Word vectors, shared with the search in the template library.
static WORD_TABLE: &[u8] = include_bytes!("../../../templates/search/table.bin");
/// Written by `scripts/group-model`.
static WEIGHTS: &[u8] = include_bytes!("weights.bin");

/// One answer at a time.
static ANSWERING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A text and how to read it: as it is, as a country code, or as a topic that
/// the window has a name for.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
enum Name {
  Text(String),
  Country(String),
  Topic(&'static str),
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
enum Why {
  NamesStart(String),
  NamesContain(String),
  Tagged(String),
  SignedIn(String),
  StartPage(String),
  Uses(String),
  NotesMention(String),
  Country(String),
  NamesCountry(String),
  NamesTopic(&'static str),
  Sites(Vec<String>),
  NameOrSite(String),
  Extensions,
  MailAddresses,
}

impl From<Reason> for Why {
  fn from(reason: Reason) -> Self {
    match reason {
      Reason::NamesStart(text) => Self::NamesStart(text),
      Reason::NamesContain(text) => Self::NamesContain(text),
      Reason::Tagged(text) => Self::Tagged(text),
      Reason::SignedIn(text) => Self::SignedIn(text),
      Reason::StartPage(text) => Self::StartPage(text),
      Reason::Uses(text) => Self::Uses(text),
      Reason::NotesMention(text) => Self::NotesMention(text),
      Reason::Country(code) => Self::Country(code),
      Reason::NamesCountry(code) => Self::NamesCountry(code),
      Reason::NamesTopic(topic) => Self::NamesTopic(topic),
      Reason::Sites(names) => Self::Sites(names),
      Reason::NameOrSite(text) => Self::NameOrSite(text),
      Reason::Extensions => Self::Extensions,
      Reason::MailAddresses => Self::MailAddresses,
    }
  }
}

#[derive(Debug, Serialize)]
pub struct GroupSuggestion {
  /// `None`: a new group.
  group_id: Option<String>,
  name: Name,
  reason: Why,
  profile_ids: Vec<String>,
}

/// The word vectors as a file, for the search in the template library.
#[tauri::command]
pub fn get_word_table() -> tauri::ipc::Response {
  tauri::ipc::Response::new(WORD_TABLE.to_vec())
}

/// Where the profiles without a group belong. Empty when nothing is sure
/// enough, and for a member who may not sort the team's profiles.
#[tauri::command]
pub async fn suggest_groups() -> Result<Vec<GroupSuggestion>, String> {
  if crate::team_roles::is_read_only() {
    return Ok(Vec::new());
  }
  let _answering = ANSWERING.lock().await;
  thread::quietly("group-suggestions", answer)
    .await
    .unwrap_or_else(|| Err(crate::backend_error("INTERNAL_ERROR")))
}

/// Where a proxy or a VPN is, as far as this computer knows.
#[derive(Default, Clone)]
struct Place {
  country: Option<String>,
  city: Option<String>,
  provider: Option<String>,
}

/// What is the same for all profiles, looked up once.
struct Known<'a> {
  groups: HashMap<&'a str, usize>,
  routes: HashMap<String, Place>,
  extensions: HashMap<String, String>,
  launches: std::collections::BTreeMap<String, u64>,
}

/// What is told about one profile. A protected profile, and one that forgets
/// what it does, tell only their name and settings.
fn facts_of(profile: &BrowserProfile, known: &Known) -> Facts {
  let mut sites: Vec<engine::Site> = Vec::new();
  for domain in profile
    .start_urls
    .iter()
    .filter_map(|url| sites::registered_domain_of_url(url))
  {
    if sites.iter().all(|site| site.domain != domain) {
      sites.push(engine::Site {
        domain,
        start_page: true,
        ..engine::Site::default()
      });
    }
  }
  let config = profile.wayfern_config.as_ref();
  let location: serde_json::Value = config
    .and_then(|config| config.location.as_deref())
    .and_then(|location| serde_json::from_str(location).ok())
    .unwrap_or_default();
  let of_location = |key: &str| location[key].as_str().map(str::to_string);
  let route = profile.proxy_id.as_ref().or(profile.vpn_id.as_ref());
  let place = route
    .and_then(|id| known.routes.get(id))
    .cloned()
    .unwrap_or_default();
  Facts {
    name: profile.name.clone(),
    tags: profile.tags.clone(),
    note: if tells_little(profile) {
      None
    } else {
      profile.note.clone()
    },
    country: place.country,
    city: place.city,
    provider: place.provider,
    route: route.cloned(),
    extension_group: profile
      .extension_group_id
      .as_ref()
      .and_then(|id| known.extensions.get(id).cloned()),
    status: profile.status_id.clone(),
    os: config
      .and_then(|config| config.os.clone())
      .or_else(|| profile.host_os.clone()),
    time_zone: of_location("timezone"),
    language: of_location("language"),
    created: profile.created_at,
    launched: profile.last_launch,
    launches: known
      .launches
      .get(&profile.id.to_string())
      .map_or(0, |launches| u32::try_from(*launches).unwrap_or(u32::MAX)),
    sites,
    group: profile
      .group_id
      .as_deref()
      .and_then(|id| known.groups.get(id).copied()),
  }
}

fn tells_little(profile: &BrowserProfile) -> bool {
  profile.password_protected || profile.ephemeral || profile.temporary || profile.clear_on_close
}

/// Two capital letters, or nothing.
fn country_code(code: &str) -> Option<String> {
  (code.len() == 2 && code.bytes().all(|byte| byte.is_ascii_alphabetic()))
    .then(|| code.to_ascii_uppercase())
}

fn answer() -> Result<Vec<GroupSuggestion>, String> {
  let start = Instant::now();
  let internal = |e: &dyn std::fmt::Display| {
    log::warn!("Group suggestions failed err=\"{e}\"");
    crate::backend_error("INTERNAL_ERROR")
  };
  let manager = ProfileManager::instance();
  let mut profiles = manager.list_profiles().map_err(|e| internal(&e))?;
  profiles.retain(|profile| !profile.temporary && crate::team_rules::may(Right::See, profile));
  let movable = |profile: &BrowserProfile| {
    profile.group_id.is_none() && crate::team_rules::may(Right::Edit, profile)
  };
  if !profiles.iter().any(movable) {
    return Ok(Vec::new());
  }
  let groups = crate::group_manager::GroupManager::new()
    .get_all_groups()
    .map_err(|e| internal(&e))?;
  let places: HashMap<&str, usize> = groups
    .iter()
    .enumerate()
    .map(|(place, group)| (group.id.as_str(), place))
    .collect();
  let known = Known {
    groups: places,
    routes: routes(),
    extensions: crate::extension_manager::ExtensionManager::new()
      .list_groups()
      .unwrap_or_default()
      .into_iter()
      .map(|group| (group.id, group.name))
      .collect(),
    launches: crate::profile::activity::launches(),
  };
  let mut facts: Vec<Facts> = profiles
    .iter()
    .map(|profile| facts_of(profile, &known))
    .collect();
  let folder = manager.get_profiles_dir();
  let used = thread::spread(&profiles, |profile| {
    // Reading takes no lock, so the browser of a profile that runs does not
    // notice it. On Windows an open file cannot be replaced.
    let in_use = cfg!(windows) && crate::profile::trash::is_running_locally(profile);
    if tells_little(profile) || profile.browser != "wayfern" || in_use {
      return Vec::new();
    }
    // A browser that starts has the disk for itself.
    thread::wait_while(crate::browser_runner::is_any_profile_launching);
    if crate::browser_runner::is_profile_launching(&profile.id.to_string()) {
      return Vec::new();
    }
    let data = profile.get_profile_data_path(&folder);
    sites::known_to(
      &data,
      &crate::cookie_manager::CookieManager::wayfern_cookie_path(&data),
      &crate::indexed_db::origins_on_disk(&data),
    )
  });
  let read = used.iter().filter(|sites| !sites.is_empty()).count();
  for (facts, used) in facts.iter_mut().zip(used) {
    for site in used {
      match facts.sites.iter_mut().find(|own| own.domain == site.domain) {
        Some(own) => {
          own.signed_in |= site.signed_in;
          own.session |= site.session;
          own.visits = site.visits;
        }
        None => facts.sites.push(site),
      }
    }
  }
  let read_ms = start.elapsed().as_millis();
  let names: Vec<String> = groups.iter().map(|group| group.name.clone()).collect();
  let model = Model::read(WEIGHTS).ok_or_else(|| internal(&"weights of another version"))?;
  let table = Table::read(WORD_TABLE);
  let found = engine::suggest(&facts, &names, table.as_ref(), &model);
  drop(facts);

  let may_create = crate::team_rules::may_shared(Right::Create, None);
  let suggestions: Vec<GroupSuggestion> = found
    .into_iter()
    .filter_map(|one| {
      let (group_id, name) = match one.target {
        Target::Existing(place) => {
          let group = groups.get(place)?;
          if !crate::team_rules::may_shared(Right::Edit, Some(&group.id)) {
            return None;
          }
          (Some(group.id.clone()), Name::Text(group.name.clone()))
        }
        _ if !may_create => return None,
        Target::Named(name) => (None, Name::Text(name)),
        Target::Country(code) => (None, Name::Country(code)),
        Target::Topic(topic) => (None, Name::Topic(topic)),
      };
      let profile_ids: Vec<String> = one
        .profiles
        .iter()
        .map(|at| &profiles[*at])
        .filter(|profile| movable(profile))
        .map(|profile| profile.id.to_string())
        .collect();
      (!profile_ids.is_empty()).then(|| GroupSuggestion {
        group_id,
        name,
        reason: one.reason.into(),
        profile_ids,
      })
    })
    .collect();
  log::debug!(
    "Group suggestions ready profiles={} read={read} suggestions={} read_ms={read_ms} elapsed_ms={}",
    profiles.len(),
    suggestions.len(),
    start.elapsed().as_millis()
  );
  Ok(suggestions)
}

/// Where each stored proxy and VPN is: as the person or the provider set it, as
/// the last check found it, or as the name of a VPN says.
fn routes() -> HashMap<String, Place> {
  let manager = &crate::proxy_manager::PROXY_MANAGER;
  let mut routes: HashMap<String, Place> = manager
    .get_stored_proxies()
    .into_iter()
    .map(|proxy| {
      let check = manager.get_cached_proxy_check(&proxy.id);
      let place = Place {
        country: proxy
          .geo_country
          .as_deref()
          .and_then(country_code)
          .or_else(|| country_code(check.as_ref()?.country_code.as_deref()?)),
        city: proxy
          .geo_city
          .clone()
          .or_else(|| check.as_ref()?.city.clone()),
        provider: proxy
          .geo_isp
          .clone()
          .or_else(|| check.as_ref()?.isp.clone()),
      };
      (proxy.id, place)
    })
    .collect();
  let vpns = crate::vpn::VPN_STORAGE
    .lock()
    .ok()
    .and_then(|storage| storage.list_configs().ok())
    .unwrap_or_default();
  routes.extend(vpns.into_iter().map(|vpn| {
    let place = Place {
      country: engine::country_in(&vpn.name).map(str::to_string),
      ..Place::default()
    };
    (vpn.id, place)
  }));
  routes
}

#[cfg(test)]
mod tests;
