//! IDs as an agent writes them. A model copies a UUID character by character
//! and can lose a hyphen or a digit. "Profile not found" alone then reads as a
//! browser that died, so a damaged ID is repaired or the one it was meant to be
//! is named.

use serde_json::Value;

/// Arguments that name profiles. Every 32 hex digits are one of these.
const PROFILE_KEYS: &[&str] = &[
  "profile_id",
  "profile_ids",
  "leader_profile_id",
  "follower_profile_id",
  "follower_profile_ids",
];

/// Other arguments that hold a UUID. Some IDs of these kinds are no UUID, so
/// only one that still has hyphens is read as one.
const OTHER_KEYS: &[&str] = &[
  "proxy_id",
  "via_proxy_id",
  "vpn_id",
  "group_id",
  "extension_id",
  "extension_ids",
  "extension_group_id",
  "template_id",
  "status_id",
];

/// The characters two IDs may differ in and still be a slip of the same one.
const CLOSE: usize = 3;

fn hex_of(id: &str) -> Option<String> {
  let hex: String = id.trim().chars().filter(|c| *c != '-').collect();
  hex
    .chars()
    .all(|c| c.is_ascii_hexdigit())
    .then(|| hex.to_ascii_lowercase())
}

/// `id` with its hyphens where they belong, when it holds a whole UUID.
fn repaired(id: &str) -> Option<String> {
  let hex = hex_of(id).filter(|hex| hex.len() == 32)?;
  let whole = uuid::Uuid::try_parse(&hex).ok()?.to_string();
  (whole != id).then_some(whole)
}

/// Repairs every ID in `arguments`, at any depth.
pub fn repair(arguments: &mut Value) {
  match arguments {
    Value::Object(map) => {
      for (key, value) in map.iter_mut() {
        let profile = PROFILE_KEYS.contains(&key.as_str());
        if profile || OTHER_KEYS.contains(&key.as_str()) {
          repair_value(value, profile);
        } else {
          repair(value);
        }
      }
    }
    Value::Array(items) => items.iter_mut().for_each(repair),
    _ => {}
  }
}

fn repair_value(value: &mut Value, profile: bool) {
  match value {
    Value::String(id) if profile || id.contains('-') => {
      if let Some(whole) = repaired(id) {
        *id = whole;
      }
    }
    Value::Array(ids) => ids.iter_mut().for_each(|id| repair_value(id, profile)),
    _ => {}
  }
}

/// How many characters must change to turn `a` into `b`, or `None` past
/// [`CLOSE`].
fn distance(a: &str, b: &str) -> Option<usize> {
  if a.len().abs_diff(b.len()) > CLOSE {
    return None;
  }
  let b = b.as_bytes();
  let mut row: Vec<usize> = (0..=b.len()).collect();
  for (i, x) in a.bytes().enumerate() {
    let mut corner = row[0];
    row[0] = i + 1;
    for (j, y) in b.iter().enumerate() {
      let keep = corner + usize::from(x != *y);
      corner = row[j + 1];
      row[j + 1] = keep.min(row[j] + 1).min(corner + 1);
    }
  }
  row.last().copied().filter(|d| *d <= CLOSE)
}

/// The one of `known` that `wrong` was meant to be: as close as a slip, and
/// closer than every other.
pub fn meant<'a>(wrong: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
  let wrong = hex_of(wrong)?;
  let mut close: Vec<(usize, &str)> = known
    .filter_map(|id| Some((distance(&wrong, &hex_of(id)?)?, id)))
    .collect();
  close.sort_unstable();
  match close.as_slice() {
    [(_, only)] => Some(only),
    [(first, id), (second, _), ..] if first < second => Some(id),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  const ID: &str = "d4c4acb0-45b8-4786-82d5-a235792ac1bc";

  #[test]
  fn a_lost_or_misplaced_hyphen_is_put_back() {
    for written in [
      "d4c4acb0-45b8-4786-82d5a235792ac1bc",
      "d4c4acb045b8478682d5a235792ac1bc",
      "D4C4ACB0-45B8-4786-82D5-A235792AC1BC",
      " d4c4acb0-45b847-86-82d5-a235792ac1bc ",
    ] {
      let mut arguments = json!({
        "profile_id": written,
        "profile_ids": [written, "not an id"],
        "actions": [{ "profile_id": written }],
      });
      repair(&mut arguments);
      assert_eq!(arguments["profile_id"], ID, "{written}");
      assert_eq!(arguments["profile_ids"], json!([ID, "not an id"]));
      assert_eq!(arguments["actions"][0]["profile_id"], ID);
    }
  }

  #[test]
  fn what_is_no_damaged_uuid_stays_as_it_is() {
    let tab = "860FCF4A9AA388D9A8DAB0C01142ADFA";
    let arguments = json!({
      "profile_id": ID,
      "tab_id": tab,
      "group_id": tab,
      "proxy_id": "cloud-included",
      "url": "d4c4acb045b8478682d5a235792ac1bc",
      "schema": { "properties": { "profile_id": { "type": "string" } } },
    });
    let mut repaired = arguments.clone();
    repair(&mut repaired);
    assert_eq!(repaired, arguments);

    let mut proxy = json!({ "proxy_id": "d4c4acb0-45b8-4786-82d5a235792ac1bc" });
    repair(&mut proxy);
    assert_eq!(proxy["proxy_id"], ID);
  }

  #[test]
  fn a_slip_names_the_profile_it_was_meant_to_be() {
    let other = "5c45855c-7320-4961-b10d-a91d5090b39d";
    let near = "d4c4acb0-45b8-4786-82d5-a235792ac1bd";
    let known = [ID, other];
    for written in [
      "d4c4acb0-45b8-4786-82d5-a235792ac1b",
      "d4c4acb0-45b8-4768-82d5-a235792ac1bc",
      "d4c4acb0-45b8-4786-82d5-a235792ac1bcc",
    ] {
      assert_eq!(meant(written, known.into_iter()), Some(ID), "{written}");
    }
    assert_eq!(
      meant(&uuid::Uuid::new_v4().to_string(), known.into_iter()),
      None
    );
    assert_eq!(meant("Shop 1", known.into_iter()), None);
    // As close to two: naming one of them would be a guess.
    assert_eq!(
      meant(
        "d4c4acb0-45b8-4786-82d5-a235792ac1b",
        [ID, near].into_iter()
      ),
      None
    );
  }
}
