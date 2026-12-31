//! The rules an owner or admin set for the signed-in member, on this computer.
//!
//! `team_rights` decides, here as on the servers, which refuse the same things
//! whatever this side does. This module knows which right each command, MCP
//! tool and API route asks for and on what, so the app never offers or starts
//! what would be refused. The rules cover the team's profiles: one that does
//! not sync is this person's own.

use std::sync::RwLock;

use serde_json::{json, Value};

use crate::cloud_auth::CloudUser;
use crate::profile::{BrowserProfile, ProfileManager};
use crate::team_rights::{Place, Right, Rules, NO_GROUP};

static RULES: RwLock<Option<Rules>> = RwLock::new(None);

/// What a call acts on, by where its arguments name it. A path goes into
/// objects by `.` and through lists.
enum On {
  Profiles(&'static str),
  /// The same profiles, which the call may also move to the group at the
  /// second path.
  Moved(&'static str, &'static str),
  /// A new profile, in the group at this path.
  New(&'static str),
  /// New profiles from the template at this path, in the template's group.
  FromTemplate(&'static str),
  /// A profile that is not here now, so its group is not known.
  Gone(&'static str),
  /// Rows that go to groups of their own. The call itself asks for each row.
  EachRow,
  Group(&'static str),
  Shared,
  /// An item of the kind at the first path, with the id at the second.
  Item(&'static str, &'static str),
}

struct Asks {
  calls: &'static [&'static str],
  right: Right,
  on: On,
}

const fn asks(calls: &'static [&'static str], right: Right, on: On) -> Asks {
  Asks { calls, right, on }
}

/// The commands of the app's own window.
const COMMANDS: &[Asks] = &[
  asks(
    &["launch_browser_profile"],
    Right::Start,
    On::Profiles("profile.id"),
  ),
  asks(
    &[
      "open_url_with_profile",
      "start_profile_remote_session",
      "save_cookie_bot_schedule",
      "run_cookie_bot_now",
    ],
    Right::Start,
    On::Profiles("profileId"),
  ),
  asks(
    &["start_sync_session"],
    Right::Start,
    On::Profiles("leaderProfileId"),
  ),
  asks(
    &["start_sync_session"],
    Right::Start,
    On::Profiles("followerProfileIds"),
  ),
  asks(
    &[
      "read_profile_cookies",
      "analyze_pasted_cookies",
      "import_pasted_cookies",
      "export_profile_cookies",
      "export_profile_storage_state",
      "import_profile_storage_state",
    ],
    Right::Cookies,
    On::Profiles("profileId"),
  ),
  asks(
    &["copy_profile_cookies"],
    Right::Cookies,
    On::Profiles("request.source_profile_id"),
  ),
  asks(
    &["copy_profile_cookies"],
    Right::Cookies,
    On::Profiles("request.target_profile_ids"),
  ),
  asks(
    &["export_profile", "clone_profile"],
    Right::TakeOut,
    On::Profiles("profileId"),
  ),
  asks(&["clone_profile"], Right::Create, On::Profiles("profileId")),
  asks(
    &["create_browser_profile_new", "import_browser_profiles"],
    Right::Create,
    On::New("groupId"),
  ),
  asks(
    &["bulk_create_profiles"],
    Right::Create,
    On::New("settings.group_id"),
  ),
  asks(&["import_profile_archive"], Right::Create, On::New("")),
  asks(&["import_profile_table"], Right::Create, On::EachRow),
  asks(
    &["restore_trashed_profile"],
    Right::Create,
    On::Gone("profileId"),
  ),
  asks(
    &["delete_profile"],
    Right::Delete,
    On::Profiles("profileId"),
  ),
  asks(
    &["delete_selected_profiles"],
    Right::Delete,
    On::Profiles("profileIds"),
  ),
  asks(
    &[
      "rename_profile",
      "update_profile_proxy",
      "update_profile_vpn",
      "update_profile_tags",
      "update_profile_note",
      "update_profile_clear_on_close",
      "update_profile_launch_hook",
      "update_profile_window_color",
      "update_profile_proxy_bypass_rules",
      "update_profile_dns_blocklist",
      "update_profile_dns_server",
      "update_profile_start_urls",
      "update_wayfern_config",
      "match_profile_fingerprint_to_exit",
      "assign_extension_group_to_profile",
      "apply_group_bookmarks_to_profile",
      "add_profile_totp",
      "delete_profile_totp",
      "set_profile_password",
      "change_profile_password",
      "remove_profile_password",
      "create_restore_point",
      "delete_restore_point",
      "restore_restore_point",
    ],
    Right::Edit,
    On::Profiles("profileId"),
  ),
  asks(
    &["set_profiles_status"],
    Right::Edit,
    On::Profiles("profileIds"),
  ),
  asks(
    &["distribute_proxies_to_profiles"],
    Right::Edit,
    On::Profiles("pairs.profile_id"),
  ),
  asks(
    &["bulk_update_profiles"],
    Right::Edit,
    On::Moved("profileIds", "patch.group_id"),
  ),
  asks(
    &["assign_profiles_to_group"],
    Right::Edit,
    On::Moved("profileIds", "groupId"),
  ),
  asks(
    &[
      "update_profile_group",
      "set_group_bookmarks",
      "set_group_sync_enabled",
    ],
    Right::Edit,
    On::Group("groupId"),
  ),
  asks(&["trash_entity"], Right::Delete, On::Item("kind", "id")),
  asks(&["trash_entities"], Right::Delete, On::Item("kind", "ids")),
  asks(
    &["restore_trashed_entity"],
    Right::Create,
    On::Item("kind", "id"),
  ),
  asks(
    &[
      "create_profile_group",
      "create_stored_proxy",
      "import_proxies_json",
      "import_proxies_from_parsed",
      "create_cloud_location_proxy",
      "import_vpn_config",
      "create_vpn_config_manual",
      "add_extension",
      "add_unpacked_extension",
      "create_extension_group",
      "create_profile_template",
      "save_profile_template_from_profile",
      "create_profile_status",
    ],
    Right::Create,
    On::Shared,
  ),
  asks(
    &[
      "update_stored_proxy",
      "set_proxy_rotation_url",
      "set_proxy_sync_enabled",
      "update_vpn_config",
      "set_vpn_sync_enabled",
      "update_extension",
      "update_extension_from_path",
      "update_extension_from_store",
      "update_extension_group",
      "add_extension_to_group",
      "remove_extension_from_group",
      "set_extension_sync_enabled",
      "set_extension_group_sync_enabled",
      "update_profile_template",
      "update_profile_status",
    ],
    Right::Edit,
    On::Shared,
  ),
  asks(
    &[
      "delete_stored_proxy",
      "delete_vpn_config",
      "delete_extension",
      "delete_extension_group",
      "delete_profile_template",
      "delete_profile_status",
    ],
    Right::Delete,
    On::Shared,
  ),
];

/// The MCP tools. An API route asks as the tool that does the same.
const TOOLS: &[Asks] = &[
  asks(
    &[
      "run_profile",
      "run_profile_remote",
      "set_cookie_bot_schedule",
      "run_cookie_bot_now",
    ],
    Right::Start,
    On::Profiles("profile_id"),
  ),
  // give_task asks once more with the profiles of a group or tag.
  asks(
    &["batch_run_profiles", "give_task"],
    Right::Start,
    On::Profiles("profile_ids"),
  ),
  asks(&["answer_task"], Right::Start, On::Profiles("profile_id")),
  asks(
    &["start_sync_session"],
    Right::Start,
    On::Profiles("leader_profile_id"),
  ),
  asks(
    &["start_sync_session"],
    Right::Start,
    On::Profiles("follower_profile_ids"),
  ),
  asks(
    &[
      "import_profile_cookies",
      "export_profile_storage_state",
      "import_profile_storage_state",
    ],
    Right::Cookies,
    On::Profiles("profile_id"),
  ),
  asks(
    &["create_profile", "import_browser_profiles"],
    Right::Create,
    On::New("group_id"),
  ),
  asks(
    &["create_profiles_from_template"],
    Right::Create,
    On::FromTemplate("template_id"),
  ),
  asks(
    &["delete_profile"],
    Right::Delete,
    On::Profiles("profile_id"),
  ),
  asks(
    &["update_profile"],
    Right::Edit,
    On::Moved("profile_id", "group_id"),
  ),
  asks(
    &["bulk_update_profiles"],
    Right::Edit,
    On::Moved("profile_ids", "patch.group_id"),
  ),
  asks(
    &["assign_profiles_to_group"],
    Right::Edit,
    On::Moved("profile_ids", "group_id"),
  ),
  asks(
    &[
      "update_profile_fingerprint",
      "update_profile_proxy_bypass_rules",
      "update_profile_dns_blocklist",
      "assign_extension_group_to_profile",
    ],
    Right::Edit,
    On::Profiles("profile_id"),
  ),
  asks(
    &["distribute_proxies"],
    Right::Edit,
    On::Profiles("pairs.profile_id"),
  ),
  asks(&["update_group"], Right::Edit, On::Group("group_id")),
  asks(&["delete_group"], Right::Delete, On::Group("group_id")),
  asks(
    &[
      "create_group",
      "create_proxy",
      "import_proxies",
      "import_vpn",
      "add_extension",
      "create_extension_group",
      "create_profile_status",
      "create_profile_template",
    ],
    Right::Create,
    On::Shared,
  ),
  asks(
    &[
      "update_proxy",
      "update_vpn",
      "update_extension",
      "update_extension_group",
      "add_extension_to_group",
      "remove_extension_from_group",
      "update_profile_status",
      "update_profile_template",
    ],
    Right::Edit,
    On::Shared,
  ),
  asks(
    &[
      "delete_proxy",
      "delete_vpn",
      "delete_extension",
      "delete_extension_group",
      "delete_profile_status",
      "delete_profile_template",
    ],
    Right::Delete,
    On::Shared,
  ),
];

/// The API routes that change something or run a profile, and the tool each
/// one asks as.
const ROUTES: &[(&str, &str, &str)] = &[
  ("POST", "/v1/profiles", "create_profile"),
  ("PUT", "/v1/profiles/{id}", "update_profile"),
  ("DELETE", "/v1/profiles/{id}", "delete_profile"),
  ("POST", "/v1/profiles/{id}/run", "run_profile"),
  ("POST", "/v1/profiles/{id}/run-remote", "run_profile_remote"),
  ("POST", "/v1/profiles/{id}/open-url", "run_profile"),
  (
    "POST",
    "/v1/profiles/{id}/cloud-sync",
    "set_profile_cloud_sync",
  ),
  (
    "POST",
    "/v1/profiles/{id}/cookies/import",
    "import_profile_cookies",
  ),
  (
    "GET",
    "/v1/profiles/{id}/storage-state",
    "export_profile_storage_state",
  ),
  (
    "POST",
    "/v1/profiles/{id}/storage-state",
    "import_profile_storage_state",
  ),
  ("POST", "/v1/profiles/batch/run", "batch_run_profiles"),
  ("POST", "/v1/profiles/bulk-edit", "bulk_update_profiles"),
  ("POST", "/v1/agent/tasks", "give_task"),
  ("POST", "/v1/agent/tasks/{id}/answer", "answer_task"),
  (
    "POST",
    "/v1/profiles/distribute-proxies",
    "distribute_proxies",
  ),
  ("POST", "/v1/profiles/import", "import_browser_profiles"),
  (
    "POST",
    "/v1/templates/{id}/profiles",
    "create_profiles_from_template",
  ),
  (
    "PUT",
    "/v1/cookie-bot/schedules/{profile_id}",
    "set_cookie_bot_schedule",
  ),
  ("POST", "/v1/cookie-bot/runs", "run_cookie_bot_now"),
  ("POST", "/v1/groups", "create_group"),
  ("PUT", "/v1/groups/{id}", "update_group"),
  ("DELETE", "/v1/groups/{id}", "delete_group"),
  ("POST", "/v1/statuses", "create_profile_status"),
  ("PUT", "/v1/statuses/{id}", "update_profile_status"),
  ("DELETE", "/v1/statuses/{id}", "delete_profile_status"),
  ("POST", "/v1/templates", "create_profile_template"),
  ("PUT", "/v1/templates/{id}", "update_profile_template"),
  ("DELETE", "/v1/templates/{id}", "delete_profile_template"),
  ("POST", "/v1/proxies", "create_proxy"),
  ("POST", "/v1/proxies/import", "import_proxies"),
  ("PUT", "/v1/proxies/{id}", "update_proxy"),
  ("DELETE", "/v1/proxies/{id}", "delete_proxy"),
  ("POST", "/v1/vpns", "import_vpn"),
  ("POST", "/v1/vpns/import", "import_vpn"),
  ("PUT", "/v1/vpns/{id}", "update_vpn"),
  ("DELETE", "/v1/vpns/{id}", "delete_vpn"),
  ("POST", "/v1/extensions", "add_extension"),
  ("PUT", "/v1/extensions/{id}", "update_extension"),
  ("DELETE", "/v1/extensions/{id}", "delete_extension"),
  ("POST", "/v1/extension-groups", "create_extension_group"),
  ("PUT", "/v1/extension-groups/{id}", "update_extension_group"),
  (
    "DELETE",
    "/v1/extension-groups/{id}",
    "delete_extension_group",
  ),
  (
    "POST",
    "/v1/extension-groups/{id}/extensions/{extension_id}",
    "add_extension_to_group",
  ),
  (
    "DELETE",
    "/v1/extension-groups/{id}/extensions/{extension_id}",
    "remove_extension_from_group",
  ),
];

/// Record the signed-in account, or `None` once signed out.
pub fn observe(user: Option<&CloudUser>) {
  let rules = user
    .filter(|user| user.team_id.is_some() && user.team_role.as_deref() != Some("owner"))
    .and_then(|user| Rules::parse(user.team_rules.as_ref()));
  let mut held = RULES
    .write()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  if *held == rules {
    return;
  }
  log::info!("Team rules changed limited={}", rules.is_some());
  *held = rules;
  drop(held);
  // The lists leave out what the member may not see.
  for changed in ["team-rules-changed", "profiles-changed", "groups-changed"] {
    let _ = crate::events::emit_empty(changed);
  }
}

/// The member's rules. `None`: the role alone decides.
fn current() -> Option<Rules> {
  std::sync::LazyLock::force(&crate::cloud_auth::CLOUD_AUTH);
  RULES
    .read()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .clone()
}

/// The refusal a person or an agent reads, naming the right.
pub fn denied(right: Right) -> String {
  json!({ "code": "TEAM_RIGHT_DENIED", "params": { "right": right.name() } }).to_string()
}

/// The refusal in a server's answer, when the rules are why.
pub fn denied_in(answer: &str) -> Option<String> {
  let body: Value = serde_json::from_str(answer).ok()?;
  (body["code"] == "TEAM_RIGHT_DENIED")
    .then(|| denied(Right::named(body["right"].as_str().unwrap_or("")).unwrap_or(Right::See)))
}

fn group_of(profile: &BrowserProfile) -> &str {
  profile.group_id.as_deref().unwrap_or(NO_GROUP)
}

fn place_in<'a>(profile_id: &'a str, group: &'a str) -> Place<'a> {
  Place::Profile {
    id: profile_id,
    group: Some(group),
  }
}

fn allows(rules: &Rules, right: Right, profile: &BrowserProfile) -> bool {
  !profile.is_sync_enabled()
    || rules.allows(right, place_in(&profile.id.to_string(), group_of(profile)))
}

/// Whether the member may use `right` on a profile.
pub fn may(right: Right, profile: &BrowserProfile) -> bool {
  current().is_none_or(|rules| allows(&rules, right, profile))
}

/// Whether the member may use `right` on a profile the cloud says is in
/// `group`.
pub fn may_in_cloud(right: Right, profile_id: &str, group: Option<&str>) -> bool {
  current().is_none_or(|rules| rules.allows(right, place_in(profile_id, group.unwrap_or(NO_GROUP))))
}

/// Whether the member may use `right` on a group, or with `None` on the
/// team's shared items.
pub fn may_shared(right: Right, group: Option<&str>) -> bool {
  current().is_none_or(|rules| rules.allows(right, group.map_or(Place::Team, Place::Group)))
}

/// Whether any rules are set for this member.
pub fn are_set() -> bool {
  current().is_some()
}

/// `profiles` without the ones the member may not see.
pub fn visible(profiles: Vec<BrowserProfile>) -> Vec<BrowserProfile> {
  match current() {
    None => profiles,
    Some(rules) => profiles
      .into_iter()
      .filter(|profile| allows(&rules, Right::See, profile))
      .collect(),
  }
}

/// The values at `path` in a call's arguments.
fn at<'a>(value: &'a Value, path: &str) -> Vec<&'a Value> {
  if let Value::Array(items) = value {
    return items.iter().flat_map(|item| at(item, path)).collect();
  }
  if path.is_empty() {
    return vec![value];
  }
  let (name, rest) = path.split_once('.').unwrap_or((path, ""));
  value.get(name).map_or(Vec::new(), |inner| at(inner, rest))
}

fn ids_at<'a>(args: &'a Value, path: &str) -> Vec<&'a str> {
  at(args, path)
    .into_iter()
    .filter_map(Value::as_str)
    .collect()
}

/// The group a call names. `None` when it names none, and `NO_GROUP` when it
/// says there is to be none.
fn target_group<'a>(args: &'a Value, path: &str) -> Option<&'a str> {
  let named = *at(args, path).first()?;
  Some(
    named
      .as_str()
      .filter(|id| !id.is_empty())
      .unwrap_or(NO_GROUP),
  )
}

struct Call<'a> {
  rules: &'a Rules,
  args: &'a Value,
  profiles: &'a [BrowserProfile],
}

impl Call<'_> {
  /// The profiles a call names that are on this computer. The call itself
  /// answers for one that is not.
  fn named(&self, path: &str) -> Vec<&BrowserProfile> {
    let ids = ids_at(self.args, path);
    self
      .profiles
      .iter()
      .filter(|profile| ids.contains(&profile.id.to_string().as_str()))
      .collect()
  }

  fn each(&self, right: Right, path: &str) -> bool {
    self
      .named(path)
      .into_iter()
      .all(|profile| allows(self.rules, right, profile))
  }

  fn may(&self, right: Right, on: &On) -> bool {
    let rules = self.rules;
    match on {
      On::Profiles(path) => self.each(right, path),
      On::Moved(path, group) => {
        self.each(right, path)
          && target_group(self.args, group).is_none_or(|to| {
            self
              .named(path)
              .into_iter()
              .all(|profile| self.may_move(profile, to))
          })
      }
      On::New("") => rules.allows(right, Place::Group(NO_GROUP)),
      On::New(group) => {
        let group = target_group(self.args, group).unwrap_or(NO_GROUP);
        rules.allows(right, Place::Group(group))
      }
      On::FromTemplate(path) => ids_at(self.args, path).into_iter().all(|id| {
        // The call itself answers for a template that is not there.
        crate::profile_templates::get(id).map_or(true, |template| {
          let group = template.settings.group_id.as_deref().unwrap_or(NO_GROUP);
          rules.allows(right, Place::Group(group))
        })
      }),
      On::Gone(path) => ids_at(self.args, path)
        .into_iter()
        .all(|id| rules.allows(right, Place::Profile { id, group: None })),
      On::EachRow => true,
      On::Group(path) => ids_at(self.args, path)
        .into_iter()
        .all(|id| rules.allows(right, Place::Group(id))),
      On::Item(kind, path) if ids_at(self.args, kind) == ["group"] => ids_at(self.args, path)
        .into_iter()
        .all(|id| rules.allows(right, Place::Group(id))),
      On::Shared | On::Item(..) => rules.allows(right, Place::Team),
    }
  }

  /// Into another group, a profile is like a new one there, and the move
  /// gives no right the member does not have on it now.
  fn may_move(&self, profile: &BrowserProfile, to: &str) -> bool {
    if !profile.is_sync_enabled() || group_of(profile) == to {
      return true;
    }
    let id = profile.id.to_string();
    let (here, there) = (place_in(&id, group_of(profile)), place_in(&id, to));
    self.rules.allows(Right::Create, there) && !self.rules.widens(here, there)
  }

  /// Turning sync on adds the profile to the team. Turning it off deletes
  /// the team's copy and keeps one here.
  fn sync_switch_refusal(&self, path: &str, off: bool) -> Option<Right> {
    let rules = self.rules;
    self.named(path).into_iter().find_map(|profile| {
      let id = profile.id.to_string();
      let place = place_in(&id, group_of(profile));
      let needed: &[Right] = match (profile.is_sync_enabled(), off) {
        (true, true) => &[Right::Delete, Right::TakeOut],
        (true, false) => &[Right::Edit],
        (false, true) => &[],
        (false, false) => &[Right::Create],
      };
      needed
        .iter()
        .copied()
        .find(|right| !rules.allows(*right, place))
    })
  }
}

fn call_refusal(table: &[Asks], name: &str, args: &Value) -> Option<Right> {
  let rules = current()?;
  let profiles = ProfileManager::instance()
    .list_profiles()
    .unwrap_or_default();
  refusal_under(&rules, &profiles, table, name, args)
}

fn refusal_under(
  rules: &Rules,
  profiles: &[BrowserProfile],
  table: &[Asks],
  name: &str,
  args: &Value,
) -> Option<Right> {
  let call = Call {
    rules,
    args,
    profiles,
  };
  // Nothing is done with a profile the member may not see.
  for path in ["profileId", "profileIds", "profile_id", "profile_ids"] {
    if !call.each(Right::See, path) {
      return Some(Right::See);
    }
  }
  match name {
    "set_profile_sync_mode" => {
      let off = ids_at(args, "syncMode") == ["Disabled"];
      return call.sync_switch_refusal("profileId", off);
    }
    "set_profile_cloud_sync" => {
      let off = ids_at(args, "mode") == ["Disabled"];
      return call.sync_switch_refusal("profile_id", off);
    }
    _ => {}
  }
  table
    .iter()
    .filter(|asks| asks.calls.contains(&name))
    .find(|asks| !call.may(asks.right, &asks.on))
    .map(|asks| asks.right)
}

fn logged(kind: &str, name: &str, right: Right) -> String {
  log::info!(
    "Refused by the team's rules {kind}={name} right={}",
    right.name()
  );
  denied(right)
}

/// The refusal for a command of the app's window.
pub fn command_refusal(command: &str, args: &Value) -> Option<String> {
  call_refusal(COMMANDS, command, args).map(|right| logged("command", command, right))
}

/// The refusal for an MCP tool.
pub fn tool_refusal(tool: &str, args: &Value) -> Option<String> {
  call_refusal(TOOLS, tool, args).map(|right| logged("tool", tool, right))
}

/// The refusal for a request to the local API. `ids` are its path's parameters
/// and `body` what it carries.
pub fn route_refusal(
  method: &str,
  route: &str,
  ids: &[(String, String)],
  body: &Value,
) -> Option<String> {
  let mut args = body.clone();
  if !args.is_object() {
    args = json!({});
  }
  for (name, id) in ids {
    let name = match (name.as_str(), route) {
      ("id", route) if route.starts_with("/v1/profiles/") => "profile_id",
      ("id", route) if route.starts_with("/v1/groups/") => "group_id",
      ("id", route) if route.starts_with("/v1/templates/") => "template_id",
      (name, _) => name,
    };
    args[name] = json!(id);
  }
  let tool = ROUTES
    .iter()
    .find(|(m, r, _)| *m == method && *r == route)
    .map_or("", |(_, _, tool)| tool);
  call_refusal(TOOLS, tool, &args)
    .map(|right| logged("route", &format!("\"{method} {route}\""), right))
}

/// The rights the member does not have, for the pages: on shared items, on
/// each group and on each profile. Only what is refused is listed. `null`
/// without rules.
#[tauri::command]
pub fn get_team_rights() -> Value {
  let Some(rules) = current() else {
    return Value::Null;
  };
  let missing = |place: Place| -> Vec<Right> {
    Right::ALL
      .into_iter()
      .filter(|right| !rules.allows(*right, place))
      .collect()
  };
  let mut groups = serde_json::Map::new();
  let local = crate::group_manager::GROUP_MANAGER
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .get_all_groups()
    .unwrap_or_default();
  for id in local
    .iter()
    .map(|group| group.id.as_str())
    .chain([NO_GROUP])
  {
    groups.insert(id.to_string(), json!(missing(Place::Group(id))));
  }
  let mut profiles = serde_json::Map::new();
  for profile in ProfileManager::instance()
    .list_profiles()
    .unwrap_or_default()
    .iter()
    .filter(|profile| profile.is_sync_enabled())
  {
    let id = profile.id.to_string();
    let missing = missing(place_in(&id, group_of(profile)));
    if !missing.is_empty() {
      profiles.insert(id, json!(missing));
    }
  }
  json!({ "team": missing(Place::Team), "groups": groups, "profiles": profiles })
}

#[cfg(test)]
#[path = "team_rules_tests.rs"]
mod tests;
