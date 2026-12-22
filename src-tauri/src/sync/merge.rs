//! Two edits of the same thing, joined field by field.
//!
//! Devices and teammates change a profile's settings at the same time. Each
//! side is compared with the copy both started from: a field only one side
//! changed keeps that change, and only a field both changed goes to the newer
//! edit.

use serde_json::{Map, Value};
use std::collections::HashSet;

pub type Fields = Map<String, Value>;

/// How the fields of a kind of thing belong together.
pub struct Shape {
  /// Fields that make sense only as one side set them.
  pub together: &'static [&'static [&'static str]],
  /// Lists where each entry is a choice of its own.
  pub sets: &'static [&'static str],
  /// Fields that are not part of an edit.
  pub ignored: &'static [&'static str],
}

#[derive(Debug, PartialEq)]
pub struct Merged {
  pub fields: Fields,
  /// Fields both sides changed, to different values: the older change is lost.
  pub conflicts: Vec<String>,
}

fn field<'a>(fields: &'a Fields, name: &str) -> &'a Value {
  fields.get(name).unwrap_or(&Value::Null)
}

/// Joins `local` and `remote`, which both started from `base`.
pub fn merge(
  base: &Fields,
  local: &Fields,
  remote: &Fields,
  local_is_newer: bool,
  shape: &Shape,
) -> Merged {
  let newer = if local_is_newer { local } else { remote };
  // What is in no other list comes from the newer side.
  let mut merged = Merged {
    fields: newer.clone(),
    conflicts: Vec::new(),
  };
  let mut done: HashSet<&str> = shape.ignored.iter().copied().collect();
  let take = |merged: &mut Merged, names: &[&str]| {
    let changed = |side: &Fields| names.iter().any(|n| field(side, n) != field(base, n));
    let differs = names.iter().any(|n| field(local, n) != field(remote, n));
    let winner = match (changed(local), changed(remote)) {
      (true, false) => local,
      (false, true) => remote,
      _ => newer,
    };
    if differs && changed(local) && changed(remote) {
      merged.conflicts.push(names[0].to_string());
    }
    for name in names {
      match winner.get(*name) {
        Some(value) => merged.fields.insert(name.to_string(), value.clone()),
        None => merged.fields.remove(*name),
      };
    }
  };
  for names in shape.together {
    take(&mut merged, names);
    done.extend(names.iter().copied());
  }
  let names: Vec<&String> = local
    .keys()
    .chain(remote.keys().filter(|name| !local.contains_key(*name)))
    .collect();
  for name in names {
    if !done.insert(name) {
      continue;
    }
    if shape.sets.contains(&name.as_str()) {
      let joined = join_sets(field(base, name), field(local, name), field(remote, name));
      merged.fields.insert(name.clone(), joined);
    } else {
      take(&mut merged, &[name]);
    }
  }
  merged
}

/// The remote entries this side did not remove, then the ones it added.
fn join_sets(base: &Value, local: &Value, remote: &Value) -> Value {
  let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
  let (base, local, remote) = (list(base), list(local), list(remote));
  let mut joined: Vec<Value> = remote
    .iter()
    .filter(|entry| local.contains(entry) || !base.contains(entry))
    .cloned()
    .collect();
  for entry in local {
    if !base.contains(&entry) && !joined.contains(&entry) {
      joined.push(entry);
    }
  }
  Value::Array(joined)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  const SHAPE: Shape = Shape {
    together: &[&["proxy_id", "vpn_id"]],
    sets: &["tags"],
    ignored: &["updated_at"],
  };

  fn fields(value: Value) -> Fields {
    value.as_object().unwrap().clone()
  }

  fn join(base: Value, local: Value, remote: Value, local_is_newer: bool) -> (Value, Vec<String>) {
    let merged = merge(
      &fields(base),
      &fields(local),
      &fields(remote),
      local_is_newer,
      &SHAPE,
    );
    (Value::Object(merged.fields), merged.conflicts)
  }

  #[test]
  fn each_side_keeps_the_fields_it_changed() {
    let base = json!({"name": "a", "note": "x", "color": null, "updated_at": 1});
    let local = json!({"name": "b", "note": "x", "color": null, "updated_at": 5});
    let remote = json!({"name": "a", "note": "y", "color": "red", "updated_at": 9});
    for local_is_newer in [true, false] {
      let (joined, conflicts) = join(base.clone(), local.clone(), remote.clone(), local_is_newer);
      assert_eq!(joined["name"], "b");
      assert_eq!(joined["note"], "y");
      assert_eq!(joined["color"], "red");
      assert_eq!(conflicts, Vec::<String>::new());
    }
  }

  #[test]
  fn a_field_both_changed_goes_to_the_newer_edit_and_is_named() {
    let base = json!({"name": "a"});
    let (joined, conflicts) = join(
      base.clone(),
      json!({"name": "b"}),
      json!({"name": "c"}),
      true,
    );
    assert_eq!(
      (joined["name"].as_str(), conflicts),
      (Some("b"), vec!["name".to_string()])
    );
    let (joined, _) = join(
      base.clone(),
      json!({"name": "b"}),
      json!({"name": "c"}),
      false,
    );
    assert_eq!(joined["name"], "c");
    // The same change twice is no conflict.
    let (_, conflicts) = join(base, json!({"name": "b"}), json!({"name": "b"}), true);
    assert!(conflicts.is_empty());
  }

  #[test]
  fn fields_that_belong_together_come_from_one_side() {
    // One side moved to a proxy, the other to a VPN: never both.
    let base = json!({"proxy_id": null, "vpn_id": null});
    let local = json!({"proxy_id": "p", "vpn_id": null});
    let remote = json!({"proxy_id": null, "vpn_id": "v"});
    let (joined, conflicts) = join(base, local, remote, false);
    assert_eq!(joined, json!({"proxy_id": null, "vpn_id": "v"}));
    assert_eq!(conflicts, ["proxy_id"]);
  }

  #[test]
  fn lists_of_choices_join() {
    let (joined, conflicts) = join(
      json!({"tags": ["a", "b", "c"]}),
      json!({"tags": ["a", "c", "mine"]}),
      json!({"tags": ["theirs", "a", "b"]}),
      true,
    );
    // `b` was removed here, `c` there; each side's new tag stays.
    assert_eq!(joined["tags"], json!(["theirs", "a", "mine"]));
    assert!(conflicts.is_empty());
  }

  #[test]
  fn a_field_one_side_left_out_or_does_not_know_is_kept_right() {
    let base = json!({"note_icon": "star"});
    let (joined, _) = join(
      base,
      json!({"new_setting": 1}),
      json!({"note_icon": "star"}),
      false,
    );
    assert_eq!(
      joined,
      json!({"new_setting": 1}),
      "removed here, added here"
    );
  }
}
