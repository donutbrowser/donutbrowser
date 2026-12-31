//! What MCP tools answer with, kept small: an agent pays for every byte in
//! its context.
//!
//! - `tool_json`: compact JSON text plus `structuredContent`, a list cut to fit
//!   when it is too large, with a note that says so.
//! - `list_profiles`: a short summary per profile, filters and paging, names
//!   next to ids so an agent needs no second call to read them.
//! - `profile_detail`: one profile without device internals, secrets or
//!   another person's email.
//! - `downloads`: a browser's downloads, the waiting ones first, without
//!   local paths.

use crate::profile::BrowserProfile;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// The most text one tool answer carries. Past it a list is cut to fit, so
/// one call can not fill an agent's context.
pub const MAX_TOOL_TEXT_BYTES: usize = 100_000;

/// A tool's answer: compact JSON text that every client reads, and the same
/// value as `structuredContent` for clients that read that instead (the spec
/// allows an object there, not a list).
pub fn tool_json(value: Value) -> Value {
  let text = serde_json::to_string(&value).unwrap_or_default();
  if text.len() <= MAX_TOOL_TEXT_BYTES {
    let mut result = json!({ "content": [{ "type": "text", "text": text }] });
    if value.is_object() {
      result["structuredContent"] = value;
    }
    return result;
  }
  let Value::Array(items) = value else {
    // One record this large has a large field the caller asked for by id;
    // cutting it would make it wrong, so it goes whole, once.
    return json!({ "content": [{ "type": "text", "text": text }] });
  };
  let total = items.len();
  let mut kept = Vec::new();
  let mut size = 2;
  for item in items {
    let item_size = serde_json::to_string(&item).map_or(0, |t| t.len()) + 1;
    if size + item_size > MAX_TOOL_TEXT_BYTES {
      break;
    }
    size += item_size;
    kept.push(item);
  }
  let shown = kept.len();
  json!({ "content": [
    { "type": "text", "text": serde_json::to_string(&kept).unwrap_or_default() },
    {
      "type": "text",
      "text": format!(
        "Truncated: {shown} of {total} items shown. Narrow the request (a filter, a limit or one id) to see the rest."
      )
    }
  ]})
}

/// Names for the ids a profile points at, read once per call.
#[derive(Default)]
pub struct Names {
  pub groups: HashMap<String, String>,
  pub proxies: HashMap<String, String>,
  pub vpns: HashMap<String, String>,
  pub statuses: HashMap<String, String>,
  /// Profiles running on the remote fleet.
  pub remote: HashSet<String>,
}

pub const DEFAULT_LIST_LIMIT: usize = 50;
pub const MAX_LIST_LIMIT: usize = 200;
const NOTE_CHARS: usize = 200;

#[derive(Debug, Default, PartialEq)]
pub struct ProfileQuery {
  pub text: Option<String>,
  pub group: Option<String>,
  pub tag: Option<String>,
  pub running: Option<bool>,
  pub limit: usize,
  pub offset: usize,
}

impl ProfileQuery {
  /// From the tool's arguments. A bad cursor or limit is an error, not a
  /// silent first page.
  pub fn from_arguments(arguments: &Value) -> Result<Self, String> {
    let text_of = |key: &str| {
      arguments
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
    };
    let limit = match arguments.get("limit") {
      None | Some(Value::Null) => DEFAULT_LIST_LIMIT,
      Some(value) => value
        .as_u64()
        .filter(|limit| (1..=MAX_LIST_LIMIT as u64).contains(limit))
        .ok_or_else(|| format!("limit must be a whole number from 1 to {MAX_LIST_LIMIT}"))?
        as usize,
    };
    let offset = match text_of("cursor") {
      None => 0,
      Some(cursor) => cursor
        .parse::<usize>()
        .map_err(|_| "cursor must be a next_cursor from an earlier page".to_string())?,
    };
    Ok(Self {
      text: text_of("query").map(|q| q.to_lowercase()),
      group: text_of("group"),
      tag: text_of("tag"),
      running: arguments.get("running").and_then(Value::as_bool),
      limit,
      offset,
    })
  }
}

fn running_state(profile: &BrowserProfile, names: &Names) -> &'static str {
  if profile.process_id.is_some() {
    "local"
  } else if names.remote.contains(&profile.id.to_string()) {
    "remote"
  } else {
    "stopped"
  }
}

fn short_note(note: &str) -> String {
  if note.chars().count() <= NOTE_CHARS {
    return note.to_string();
  }
  let cut: String = note.chars().take(NOTE_CHARS).collect();
  format!("{cut}…")
}

fn summary(profile: &BrowserProfile, names: &Names) -> Value {
  let id = profile.id.to_string();
  let named = |map: &HashMap<String, String>, id: &Option<String>| {
    id.as_ref()
      .map(|id| json!({ "id": id, "name": map.get(id) }))
  };
  let route = match (&profile.proxy_id, &profile.vpn_id) {
    (Some(proxy), _) => json!({ "kind": "proxy", "id": proxy, "name": names.proxies.get(proxy) }),
    (None, Some(vpn)) => json!({ "kind": "vpn", "id": vpn, "name": names.vpns.get(vpn) }),
    (None, None) => json!({ "kind": "direct" }),
  };
  let mut row = json!({
    "id": id,
    "name": profile.name,
    "group": named(&names.groups, &profile.group_id),
    "tags": profile.tags,
    "status": profile.status_id.as_ref().and_then(|s| names.statuses.get(s)),
    "route": route,
    "running": running_state(profile, names),
    "last_launch": profile.last_launch,
    "note": profile.note.as_deref().map(short_note),
  });
  // Only when set: most profiles have neither, and every byte is paid for.
  for (key, value) in [
    ("note_icon", &profile.note_icon),
    ("note_color", &profile.note_color),
  ] {
    if let Some(value) = value {
      row[key] = json!(value);
    }
  }
  row
}

fn matches(profile: &BrowserProfile, names: &Names, query: &ProfileQuery) -> bool {
  if let Some(text) = &query.text {
    let hit = profile.name.to_lowercase().contains(text)
      || profile
        .note
        .as_ref()
        .is_some_and(|note| note.to_lowercase().contains(text))
      || profile
        .tags
        .iter()
        .any(|tag| tag.to_lowercase().contains(text));
    if !hit {
      return false;
    }
  }
  if let Some(group) = &query.group {
    let ok = match &profile.group_id {
      None => group.eq_ignore_ascii_case("none"),
      Some(id) => {
        id == group
          || names
            .groups
            .get(id)
            .is_some_and(|name| name.eq_ignore_ascii_case(group))
      }
    };
    if !ok {
      return false;
    }
  }
  if let Some(tag) = &query.tag {
    if !profile.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
      return false;
    }
  }
  if let Some(running) = query.running {
    if (running_state(profile, names) != "stopped") != running {
      return false;
    }
  }
  true
}

/// The ids of the profiles an agent can work in, by name: all, those of a
/// group (its name or id) or those with a tag.
pub fn drivable_profiles(group: Option<&str>, tag: Option<&str>) -> Result<Vec<String>, String> {
  let profiles = crate::profile::ProfileManager::instance()
    .list_profiles()
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  let query = ProfileQuery {
    group: group.filter(|group| !group.is_empty()).map(str::to_string),
    tag: tag.filter(|tag| !tag.is_empty()).map(str::to_string),
    ..ProfileQuery::default()
  };
  let names = Names {
    groups: crate::group_manager::GROUP_MANAGER
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .get_all_groups()
      .unwrap_or_default()
      .into_iter()
      .map(|group| (group.id, group.name))
      .collect(),
    ..Names::default()
  };
  let mut found: Vec<BrowserProfile> = crate::team_rules::visible(profiles)
    .into_iter()
    .filter(|p| p.browser == "wayfern" && matches(p, &names, &query))
    .collect();
  found.sort_by_key(|p| (p.name.to_lowercase(), p.id));
  Ok(found.into_iter().map(|p| p.id.to_string()).collect())
}

/// The `list_profiles` answer. Only Wayfern profiles can be driven over MCP;
/// the others are counted, so an agent knows they exist.
pub fn list_profiles(profiles: &[BrowserProfile], names: &Names, query: &ProfileQuery) -> Value {
  let hidden = profiles.iter().filter(|p| p.browser != "wayfern").count();
  let mut found: Vec<&BrowserProfile> = profiles
    .iter()
    .filter(|p| p.browser == "wayfern" && matches(p, names, query))
    .collect();
  found.sort_by(|a, b| {
    a.name
      .to_lowercase()
      .cmp(&b.name.to_lowercase())
      .then_with(|| a.id.cmp(&b.id))
  });
  let total = found.len();
  let page: Vec<Value> = found
    .iter()
    .skip(query.offset)
    .take(query.limit)
    .map(|profile| summary(profile, names))
    .collect();
  let next = query.offset + page.len();
  let mut answer = json!({
    "profiles": page,
    "total": total,
    "next_cursor": (next < total).then(|| next.to_string()),
  });
  if hidden > 0 {
    answer["hidden"] = json!({
      "count": hidden,
      "reason": "Not Wayfern profiles: they can not be driven over MCP.",
    });
  }
  answer
}

/// One profile for `get_profile`. Left out: the device itself (ask
/// `get_profile_fingerprint`), the encryption salt, the creator's email and
/// id, and the launch hook URL, which can carry a token.
pub fn profile_detail(profile: &BrowserProfile, names: &Names) -> Value {
  let mut value = serde_json::to_value(profile).unwrap_or_default();
  if let Some(object) = value.as_object_mut() {
    for field in [
      "encryption_salt",
      "created_by_email",
      "created_by_id",
      "launch_hook",
      "process_id",
    ] {
      object.remove(field);
    }
    object.insert(
      "has_launch_hook".into(),
      json!(profile.launch_hook.is_some()),
    );
    object.insert("running".into(), json!(running_state(profile, names)));
    if let Some(Value::Object(config)) = object.get_mut("wayfern_config") {
      for field in [
        "fingerprint",
        "identity_baseline",
        "identity_overrides",
        "persona",
        "location",
        "geo_proxy_signature",
        "proxy",
      ] {
        config.remove(field);
      }
      // Shown when empty too, so a caller can read back a cleared list.
      config.entry("launch_args").or_insert_with(|| json!([]));
    }
    let summary = summary(profile, names);
    for field in ["group", "status", "route"] {
      object.insert(field.into(), summary[field].clone());
    }
  }
  value
}

/// The most downloads one list_downloads answer shows; every download that
/// waits for a decision is always among them.
const MAX_LISTED_DOWNLOADS: usize = 100;

/// A download as the tools show it: snake_case names, the tab id list_tabs
/// uses, and no local path, because a caller over the bridge does not see
/// this computer's files.
fn download_view(entry: &Value) -> Value {
  let mut view = serde_json::Map::new();
  for (from, to) in [
    ("id", "id"),
    ("url", "url"),
    ("fileName", "file_name"),
    ("receivedBytes", "received_bytes"),
    ("totalBytes", "total_bytes"),
    ("targetId", "tab_id"),
    ("awaiting", "awaiting"),
  ] {
    if let Some(value) = entry.get(from) {
      view.insert(to.to_string(), value.clone());
    }
  }
  if let Some(state) = entry.get("state").and_then(Value::as_str) {
    let state = if state == "inProgress" {
      "in_progress"
    } else {
      state
    };
    view.insert("state".to_string(), json!(state));
  }
  Value::Object(view)
}

/// What a download waits for: permission, location or warning.
pub fn awaiting_of(entry: &Value) -> Option<&str> {
  entry.get("awaiting").and_then(Value::as_str)
}

/// The list_downloads answer for a `Wayfern.getDownloads` reply, which lists
/// oldest first: every waiting entry, then the rest newest first, at most
/// MAX_LISTED_DOWNLOADS in all.
pub fn downloads(reply: &Value, awaiting_only: bool) -> Value {
  let listed = reply
    .get("downloads")
    .and_then(Value::as_array)
    .map(Vec::as_slice)
    .unwrap_or_default();
  let (waiting, rest): (Vec<_>, Vec<_>) = listed
    .iter()
    .partition(|entry| awaiting_of(entry).is_some());
  let mut downloads: Vec<Value> = waiting.iter().copied().map(download_view).collect();
  if !awaiting_only {
    let room = MAX_LISTED_DOWNLOADS.saturating_sub(downloads.len());
    downloads.extend(rest.iter().rev().take(room).copied().map(download_view));
  }
  let total = if awaiting_only {
    waiting.len()
  } else {
    listed.len()
  };
  json!({
    "downloads": downloads,
    "awaiting": waiting.len(),
    "truncated": downloads.len() < total,
  })
}

/// The `outputSchema` of a tool whose answer has a fixed shape.
pub fn output_schema_for(tool: &str) -> Option<Value> {
  match tool {
    "list_profiles" => Some(json!({
      "type": "object",
      "properties": {
        "profiles": {
          "type": "array",
          "items": {
            "type": "object",
            "properties": {
              "id": { "type": "string" },
              "name": { "type": "string" },
              "group": {
                "type": ["object", "null"],
                "properties": { "id": { "type": "string" }, "name": { "type": ["string", "null"] } }
              },
              "tags": { "type": "array", "items": { "type": "string" } },
              "status": { "type": ["string", "null"] },
              "route": {
                "type": "object",
                "properties": {
                  "kind": { "type": "string", "enum": ["proxy", "vpn", "direct"] },
                  "id": { "type": "string" },
                  "name": { "type": ["string", "null"] }
                },
                "required": ["kind"]
              },
              "running": { "type": "string", "enum": ["local", "remote", "stopped"] },
              "last_launch": { "type": ["integer", "null"] },
              "note": { "type": ["string", "null"] },
              "note_icon": { "type": "string" },
              "note_color": { "type": "string" }
            },
            "required": ["id", "name", "tags", "route", "running"]
          }
        },
        "total": { "type": "integer" },
        "next_cursor": { "type": ["string", "null"] },
        "hidden": {
          "type": "object",
          "properties": { "count": { "type": "integer" }, "reason": { "type": "string" } }
        }
      },
      "required": ["profiles", "total", "next_cursor"]
    })),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn profile(name: &str) -> BrowserProfile {
    BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: name.to_string(),
      browser: "wayfern".to_string(),
      ..Default::default()
    }
  }

  fn query(arguments: Value) -> ProfileQuery {
    ProfileQuery::from_arguments(&arguments).unwrap()
  }

  #[test]
  fn a_summary_is_small_and_names_what_ids_point_at() {
    let mut shop = profile("Shop");
    shop.group_id = Some("g1".into());
    shop.proxy_id = Some("p1".into());
    shop.status_id = Some("s1".into());
    shop.tags = vec!["eu".into()];
    shop.note = Some("x".repeat(500));
    shop.launch_hook = Some("https://hook.example/?token=secret".into());
    shop.wayfern_config = Some(crate::wayfern_manager::WayfernConfig {
      identity_overrides: Some("{\"a\":\"".to_string() + &"z".repeat(4000) + "\"}"),
      ..Default::default()
    });
    let names = Names {
      groups: HashMap::from([("g1".into(), "Europe".into())]),
      proxies: HashMap::from([("p1".into(), "Berlin".into())]),
      statuses: HashMap::from([("s1".into(), "Warming".into())]),
      ..Default::default()
    };
    let answer = list_profiles(&[shop.clone()], &names, &query(json!({})));
    let row = &answer["profiles"][0];
    assert_eq!(row["group"]["name"], "Europe");
    assert_eq!(row["route"]["name"], "Berlin");
    assert_eq!(row["status"], "Warming");
    assert_eq!(row["running"], "stopped");
    assert_eq!(row["note"].as_str().unwrap().chars().count(), 201);
    assert!(row.get("note_icon").is_none(), "no icon, so no key for one");
    let text = serde_json::to_string(row).unwrap();
    assert!(text.len() < 700, "summary is {} bytes", text.len());
    assert!(!text.contains("secret") && !text.contains("zzzz"));

    let detail = serde_json::to_string(&profile_detail(&shop, &names)).unwrap();
    assert!(!detail.contains("secret"), "the hook URL can carry a token");
    assert!(
      !detail.contains("zzzz"),
      "device internals are a separate tool"
    );
    assert!(detail.contains("\"has_launch_hook\":true"));
  }

  #[test]
  fn a_note_icon_and_color_show_in_the_summary_and_the_detail() {
    let mut shop = profile("Shop");
    shop.note = Some("**Paid**".into());
    shop.note_icon = Some("dollar".into());
    shop.note_color = Some("success".into());
    let names = Names::default();
    let answer = list_profiles(&[shop.clone()], &names, &query(json!({})));
    let row = &answer["profiles"][0];
    assert_eq!(row["note_icon"], "dollar");
    assert_eq!(row["note_color"], "success");
    let detail = profile_detail(&shop, &names);
    assert_eq!(detail["note_icon"], "dollar");
    assert_eq!(detail["note_color"], "success");
  }

  #[test]
  fn the_detail_shows_launch_arguments_even_when_there_are_none() {
    let mut shop = profile("Shop");
    shop.wayfern_config = Some(crate::wayfern_manager::WayfernConfig::default());
    let names = Names::default();
    assert_eq!(
      profile_detail(&shop, &names)["wayfern_config"]["launch_args"],
      json!([])
    );
    shop.wayfern_config = Some(crate::wayfern_manager::WayfernConfig {
      launch_args: vec!["--disable-gpu".into()],
      ..Default::default()
    });
    assert_eq!(
      profile_detail(&shop, &names)["wayfern_config"]["launch_args"],
      json!(["--disable-gpu"])
    );
  }

  #[test]
  fn filters_and_pages_combine() {
    let mut profiles: Vec<BrowserProfile> =
      (1..=5).map(|i| profile(&format!("Mail {i}"))).collect();
    profiles[0].process_id = Some(42);
    profiles[1].tags = vec!["VIP".into()];
    profiles[2].group_id = Some("g1".into());
    let mut camoufox = profile("Old");
    camoufox.browser = "camoufox".into();
    profiles.push(camoufox);
    let names = Names {
      groups: HashMap::from([("g1".into(), "Europe".into())]),
      remote: HashSet::from([profiles[3].id.to_string()]),
      ..Default::default()
    };

    let first = list_profiles(&profiles, &names, &query(json!({ "limit": 2 })));
    assert_eq!(first["total"], 5);
    assert_eq!(first["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(first["next_cursor"], "2");
    assert_eq!(first["hidden"]["count"], 1);
    let last = list_profiles(
      &profiles,
      &names,
      &query(json!({ "limit": 2, "cursor": "4" })),
    );
    assert_eq!(last["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(last["next_cursor"], Value::Null);

    let running = list_profiles(&profiles, &names, &query(json!({ "running": true })));
    let states: Vec<&str> = running["profiles"]
      .as_array()
      .unwrap()
      .iter()
      .map(|p| p["running"].as_str().unwrap())
      .collect();
    assert_eq!(states, ["local", "remote"]);
    for (arguments, expected) in [
      (json!({ "tag": "vip" }), 1),
      (json!({ "group": "europe" }), 1),
      (json!({ "group": "g1" }), 1),
      (json!({ "group": "none" }), 4),
      (json!({ "query": "MAIL 5" }), 1),
    ] {
      assert_eq!(
        list_profiles(&profiles, &names, &query(arguments.clone()))["total"],
        expected,
        "{arguments}"
      );
    }
    assert!(ProfileQuery::from_arguments(&json!({ "limit": 0 })).is_err());
    assert!(ProfileQuery::from_arguments(&json!({ "cursor": "abc" })).is_err());
  }

  #[test]
  fn objects_get_structured_content_and_long_lists_are_cut_with_a_note() {
    let small = tool_json(json!({ "a": 1 }));
    assert_eq!(small["structuredContent"]["a"], 1);
    assert_eq!(small["content"][0]["text"], "{\"a\":1}");
    assert!(tool_json(json!([1, 2]))["structuredContent"].is_null());

    let big: Vec<Value> = (0..5000)
      .map(|i| json!({ "i": i, "pad": "x".repeat(40) }))
      .collect();
    let answer = tool_json(Value::Array(big));
    let text = answer["content"][0]["text"].as_str().unwrap();
    assert!(text.len() <= MAX_TOOL_TEXT_BYTES);
    let kept: Vec<Value> = serde_json::from_str(text).unwrap();
    assert!(kept.len() < 5000);
    assert!(answer["content"][1]["text"]
      .as_str()
      .unwrap()
      .starts_with(&format!("Truncated: {} of 5000", kept.len())));
  }

  #[test]
  fn the_list_schema_describes_what_the_list_returns() {
    let schema = output_schema_for("list_profiles").unwrap();
    let names = Names::default();
    let answer = list_profiles(&[profile("A")], &names, &query(json!({})));
    for key in schema["required"].as_array().unwrap() {
      assert!(answer.get(key.as_str().unwrap()).is_some(), "{key}");
    }
    let row = &answer["profiles"][0];
    for key in schema["properties"]["profiles"]["items"]["required"]
      .as_array()
      .unwrap()
    {
      assert!(row.get(key.as_str().unwrap()).is_some(), "{key}");
    }
  }

  #[test]
  fn a_download_shows_in_the_tools_names_without_its_local_path() {
    let view = download_view(&json!({
      "id": "6f1c",
      "url": "https://example.com/a.pdf",
      "fileName": "a.pdf",
      "filePath": "/Users/someone/Downloads/a.pdf",
      "state": "inProgress",
      "receivedBytes": 10,
      "totalBytes": 20,
      "targetId": "TAB1",
      "awaiting": "location"
    }));
    assert_eq!(
      view,
      json!({
        "id": "6f1c",
        "url": "https://example.com/a.pdf",
        "file_name": "a.pdf",
        "state": "in_progress",
        "received_bytes": 10,
        "total_bytes": 20,
        "tab_id": "TAB1",
        "awaiting": "location"
      })
    );
    // A permission entry carries no file.
    assert_eq!(
      download_view(&json!({
        "id": "TAB1", "url": "https://example.com/", "targetId": "TAB1", "awaiting": "permission"
      })),
      json!({
        "id": "TAB1", "url": "https://example.com/", "tab_id": "TAB1", "awaiting": "permission"
      })
    );
  }

  #[test]
  fn waiting_downloads_come_first_then_the_newest() {
    let entry = |id: usize, awaiting: Option<&str>| {
      let mut entry = json!({ "id": id.to_string(), "state": "completed" });
      if let Some(awaiting) = awaiting {
        entry["awaiting"] = json!(awaiting);
      }
      entry
    };
    let ids = |answer: &Value| -> Vec<String> {
      answer["downloads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap().to_string())
        .collect()
    };
    let reply = json!({ "downloads": [
      entry(0, None), entry(1, Some("warning")), entry(2, None), entry(3, Some("location"))
    ] });
    let all = downloads(&reply, false);
    assert_eq!(ids(&all), ["1", "3", "2", "0"]);
    assert_eq!(all["awaiting"], 2);
    assert_eq!(all["truncated"], false);
    let waiting = downloads(&reply, true);
    assert_eq!(ids(&waiting), ["1", "3"]);
    assert_eq!(waiting["truncated"], false);

    // Past the cap the oldest finished downloads go; waiting ones never do.
    let mut many: Vec<_> = (0..150).map(|id| entry(id, None)).collect();
    many[5] = entry(5, Some("permission"));
    let capped = downloads(&json!({ "downloads": many }), false);
    let capped_ids = ids(&capped);
    assert_eq!(capped_ids.len(), MAX_LISTED_DOWNLOADS);
    assert_eq!(capped_ids[0], "5");
    assert_eq!(capped_ids[1], "149");
    assert_eq!(capped["truncated"], true);

    let empty = downloads(&json!({}), false);
    assert_eq!(empty["downloads"], json!([]));
    assert_eq!(empty["awaiting"], 0);
  }
}
