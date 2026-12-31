//! What this computer says about itself to the account page: a sealed record
//! beside the chats. While no browser is allowed it names the computer and
//! nothing else.

use super::state::Browser;
use serde::{Deserialize, Serialize};

/// Orders whose outcome the record carries, and for how long.
pub const RECEIPTS: usize = 40;
pub const RECEIPT_AGE_MS: u64 = 48 * 60 * 60 * 1_000;

/// What became of an order. One that did what it says shows in the chats.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
  pub order_id: String,
  pub at: u64,
  /// A `{"code"}` error of the app, or none when it was done.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CardProfile {
  pub id: String,
  pub name: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub group: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub tags: Vec<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub country: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub place: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub os: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Card {
  pub id: String,
  pub updated_at: u64,
  /// The device of the sync, which orders name.
  pub computer_id: String,
  pub name: String,
  pub platform: String,
  pub version: String,
  pub link_key: String,
  /// The browsers that may start tasks here, by id.
  pub allowed: Vec<String>,
  /// Live pictures are on in Donut.
  pub pictures: bool,
  #[serde(default)]
  pub receipts: Vec<Receipt>,
  #[serde(default)]
  pub profiles: Vec<CardProfile>,
}

impl Card {
  /// Everything but the time, to see whether it says something new.
  pub fn says(&self, other: &Self) -> bool {
    let bare = |card: &Self| Self {
      updated_at: 0,
      ..card.clone()
    };
    bare(self) != bare(other)
  }

  /// A list too long for one record is cut in halves.
  pub fn shrink(&mut self, _round: usize) -> bool {
    let kept = self.profiles.len() / 2;
    self.profiles.truncate(kept);
    kept > 0
  }
}

/// The profiles that the agent can work in, as the person may see them.
pub fn profiles() -> Vec<CardProfile> {
  let known = crate::mcp_views::drivable_profiles(None, None).unwrap_or_default();
  let mut profiles: std::collections::HashMap<String, _> =
    crate::profile::ProfileManager::instance()
      .list_profiles()
      .unwrap_or_default()
      .into_iter()
      .map(|profile| (profile.id.to_string(), profile))
      .collect();
  let groups: std::collections::HashMap<String, String> = crate::group_manager::GROUP_MANAGER
    .lock()
    .ok()
    .and_then(|manager| manager.get_all_groups().ok())
    .unwrap_or_default()
    .into_iter()
    .map(|group| (group.id, group.name))
    .collect();
  let proxies = crate::proxy_manager::PROXY_MANAGER.get_stored_proxies();
  known
    .into_iter()
    .filter_map(|id| profiles.remove(&id))
    .map(|profile| {
      let proxy = profile
        .proxy_id
        .as_ref()
        .and_then(|id| proxies.iter().find(|proxy| proxy.id == *id));
      let check = proxy
        .and_then(|proxy| crate::proxy_manager::PROXY_MANAGER.get_cached_proxy_check(&proxy.id));
      CardProfile {
        id: profile.id.to_string(),
        name: profile.name,
        group: profile
          .group_id
          .as_ref()
          .and_then(|id| groups.get(id).cloned()),
        tags: profile.tags,
        country: check
          .as_ref()
          .and_then(|check| check.country_code.clone())
          .or_else(|| proxy.and_then(|proxy| proxy.geo_country.clone())),
        place: check
          .and_then(|check| check.city)
          .or_else(|| proxy.and_then(|proxy| proxy.geo_city.clone())),
        os: profile
          .wayfern_config
          .and_then(|config| config.os)
          .or(profile.host_os),
      }
    })
    .collect()
}

/// The names of the allowed browsers, in the order they were allowed.
pub fn allowed(browsers: &[Browser]) -> Vec<String> {
  browsers.iter().map(|browser| browser.id.clone()).collect()
}
