use super::*;
use crate::profile::types::SyncMode;
use crate::team_roles::{team_data_commands, team_data_tools};

const SHARED: &str = "00000000-0000-4000-8000-000000000001";
const SECOND: &str = "00000000-0000-4000-8000-000000000002";
const OWN: &str = "00000000-0000-4000-8000-000000000003";

fn profile(id: &str, group: Option<&str>, sync_mode: SyncMode) -> BrowserProfile {
  BrowserProfile {
    id: uuid::Uuid::parse_str(id).unwrap(),
    group_id: group.map(str::to_string),
    sync_mode,
    ..BrowserProfile::default()
  }
}

fn refusal(table: &[Asks], rules: Value, name: &str, args: Value) -> Option<Right> {
  let profiles = [
    profile(SHARED, Some("g1"), SyncMode::Regular),
    profile(SECOND, None, SyncMode::Regular),
    profile(OWN, Some("g1"), SyncMode::Disabled),
  ];
  refusal_under(
    &Rules::parse(Some(&rules)).unwrap(),
    &profiles,
    table,
    name,
    &args,
  )
}

#[test]
fn a_command_asks_for_its_right_on_the_profiles_it_names() {
  let no_start = json!([{ "scope": "group", "id": "g1", "deny": ["start"] }]);
  let launch = |id: &str| json!({ "profile": { "id": id } });
  let asked = |args| refusal(COMMANDS, no_start.clone(), "launch_browser_profile", args);
  assert_eq!(asked(launch(SHARED)), Some(Right::Start));
  assert_eq!(asked(launch(SECOND)), None);
  // A profile that does not sync is the member's own.
  assert_eq!(asked(launch(OWN)), None);

  let no_cookies = json!([{ "scope": "profile", "id": SECOND, "deny": ["cookies"] }]);
  let copy = json!({ "request": {
    "source_profile_id": SHARED, "target_profile_ids": [SHARED, SECOND], "selected_cookies": [],
  } });
  assert_eq!(
    refusal(COMMANDS, no_cookies.clone(), "copy_profile_cookies", copy),
    Some(Right::Cookies)
  );
  assert_eq!(
    refusal(
      COMMANDS,
      no_cookies,
      "export_profile_cookies",
      json!({ "profileId": SHARED })
    ),
    None
  );

  let no_edit = json!([{ "scope": "team", "deny": ["edit"] }]);
  let pairs = json!({ "pairs": [{ "profile_id": SECOND, "proxy_id": "x" }] });
  assert_eq!(
    refusal(COMMANDS, no_edit, "distribute_proxies_to_profiles", pairs),
    Some(Right::Edit)
  );
}

#[test]
fn a_copy_or_an_archive_takes_the_profile_out() {
  let rules = json!([{ "scope": "team", "deny": ["takeOut"] }]);
  for command in ["export_profile", "clone_profile"] {
    let args = json!({ "profileId": SHARED });
    assert_eq!(
      refusal(COMMANDS, rules.clone(), command, args),
      Some(Right::TakeOut)
    );
  }
  let switch = |id: &str, mode: &str| {
    refusal(
      COMMANDS,
      rules.clone(),
      "set_profile_sync_mode",
      json!({ "profileId": id, "syncMode": mode }),
    )
  };
  assert_eq!(switch(SHARED, "Disabled"), Some(Right::TakeOut));
  assert_eq!(switch(SHARED, "Encrypted"), None);
  assert_eq!(switch(OWN, "Regular"), None);
  let tool = json!({ "profile_id": SHARED, "mode": "Disabled" });
  assert_eq!(
    refusal(TOOLS, rules, "set_profile_cloud_sync", tool),
    Some(Right::TakeOut)
  );
}

#[test]
fn a_new_profile_needs_create_where_it_goes() {
  let rules = json!([
    { "scope": "team", "deny": ["create"] },
    { "scope": "group", "id": "g1", "allow": ["create"] },
  ]);
  let create = |args| refusal(COMMANDS, rules.clone(), "create_browser_profile_new", args);
  assert_eq!(create(json!({ "groupId": "g1" })), None);
  assert_eq!(create(json!({ "groupId": "g2" })), Some(Right::Create));
  assert_eq!(create(json!({ "groupId": null })), Some(Right::Create));
  assert_eq!(create(json!({})), Some(Right::Create));
  let on = json!({ "profileId": OWN, "syncMode": "Regular" });
  assert_eq!(refusal(COMMANDS, rules, "set_profile_sync_mode", on), None);
}

#[test]
fn a_move_gives_no_right() {
  let rules = json!([{ "scope": "group", "id": "g1", "deny": ["delete"] }]);
  let assign = |group: Value| {
    refusal(
      COMMANDS,
      rules.clone(),
      "assign_profiles_to_group",
      json!({ "profileIds": [SHARED], "groupId": group }),
    )
  };
  assert_eq!(assign(json!("g2")), Some(Right::Edit));
  assert_eq!(assign(Value::Null), Some(Right::Edit));
  assert_eq!(assign(json!("g1")), None);
  let bulk = |patch: Value| {
    refusal(
      COMMANDS,
      rules.clone(),
      "bulk_update_profiles",
      json!({ "profileIds": [SHARED], "patch": patch }),
    )
  };
  assert_eq!(bulk(json!({ "group_id": null })), Some(Right::Edit));
  assert_eq!(bulk(json!({ "tags_add": ["x"] })), None);
}

#[test]
fn nothing_is_done_with_a_hidden_profile() {
  let rules = json!([{ "scope": "profile", "id": SHARED, "deny": ["see"] }]);
  let page = json!({ "profile_id": SHARED });
  assert_eq!(
    refusal(TOOLS, rules.clone(), "navigate", page),
    Some(Right::See)
  );
  let traffic = json!({ "profileId": SHARED });
  assert_eq!(
    refusal(COMMANDS, rules, "get_profile_traffic_snapshot", traffic),
    Some(Right::See)
  );
}

#[test]
fn a_group_and_the_shared_items_have_their_own_rules() {
  let rules = json!([
    { "scope": "team", "deny": ["delete"] },
    { "scope": "group", "id": "g1", "allow": ["delete"] },
  ]);
  let trash = |kind: &str, id: &str| {
    refusal(
      COMMANDS,
      rules.clone(),
      "trash_entity",
      json!({ "kind": kind, "id": id }),
    )
  };
  assert_eq!(trash("group", "g1"), None);
  assert_eq!(trash("group", "g2"), Some(Right::Delete));
  assert_eq!(trash("proxy", "g1"), Some(Right::Delete));
}

/// The commands a launcher may not run, that the rules say nothing about.
const LEFT_TO_THE_ROLE: &[&str] = &[
  // They act on this computer's own trash.
  "purge_trashed_profile",
  "empty_trash",
  "purge_trashed_entity",
];

#[test]
fn every_change_of_team_data_asks_for_a_right() {
  let asked = |table: &[Asks], name: &str| table.iter().any(|asks| asks.calls.contains(&name));
  for command in team_data_commands() {
    assert!(
      asked(COMMANDS, command)
        || LEFT_TO_THE_ROLE.contains(command)
        || *command == "set_profile_sync_mode",
      "{command} asks for no right"
    );
  }
  for tool in team_data_tools() {
    assert!(
      asked(TOOLS, tool) || *tool == "set_profile_cloud_sync",
      "{tool} asks for no right"
    );
  }
}

#[test]
fn every_call_that_asks_exists() {
  let lib = include_str!("lib.rs");
  let start = lib.find("tauri::generate_handler![").unwrap();
  let registry = &lib[start..start + lib[start..].find("])").unwrap()];
  let registered: Vec<&str> = registry
    .lines()
    .map(|line| line.trim().trim_end_matches(','))
    .map(|line| line.rsplit("::").next().unwrap_or(line))
    .collect();
  for command in COMMANDS.iter().flat_map(|asks| asks.calls) {
    assert!(registered.contains(command), "{command} is not registered");
  }
  let tools: Vec<String> = crate::mcp_server::McpServer::new()
    .get_tools()
    .into_iter()
    .map(|tool| tool.name)
    .collect();
  for tool in TOOLS.iter().flat_map(|asks| asks.calls) {
    // `update_vpn` is only a route.
    let known = *tool == "update_vpn" || tools.iter().any(|name| name == tool);
    assert!(known, "{tool} is not an MCP tool");
  }
}

#[test]
fn every_route_is_one_the_api_has() {
  let api = include_str!("api_server.rs");
  for (method, route, tool) in ROUTES {
    let handler = format!("{},\n  path = \"{route}\"", method.to_lowercase());
    assert!(api.contains(&handler), "{method} {route}");
    assert!(
      *tool == "set_profile_cloud_sync" || TOOLS.iter().any(|asks| asks.calls.contains(tool)),
      "{tool}"
    );
  }
}

#[test]
fn a_refusal_of_the_server_names_the_right() {
  let answer = r#"{"code":"TEAM_RIGHT_DENIED","message":"x","right":"start"}"#;
  assert_eq!(denied_in(answer), Some(denied(Right::Start)));
  assert_eq!(denied_in(r#"{"code":"PROFILE_LEASE_HELD"}"#), None);
  assert_eq!(denied_in("not json"), None);
}
