//! What the cloud holds, as the sync server last said it: every settings
//! object, every profile's manifest and metadata, every tombstone. The
//! subscription keeps it current, so a sync of something unchanged asks the
//! server nothing.
//!
//! It answers only while it is known to be current. Otherwise, and for an
//! older server without it, callers ask the server as before.

use super::entity::EntityKind;
use super::types::StatResponse;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a fresh answer holds until the subscription is up.
const HOLDS_UNCONNECTED: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoteObject {
  pub key: String,
  pub etag: Option<String>,
  pub last_modified: Option<String>,
  pub size: Option<u64>,
  pub updated_at: Option<u64>,
  pub group_id: Option<String>,
}

/// The server's answer to `state`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct StateAnswer {
  pub cursor: String,
  pub full: bool,
  pub objects: Vec<RemoteObject>,
  pub deleted: Vec<String>,
}

#[derive(Default)]
struct Index {
  cursor: Option<String>,
  objects: HashMap<String, RemoteObject>,
  /// Keys this device wrote and the server has not confirmed yet.
  unsure: HashSet<String>,
  connected: bool,
  fresh_until: Option<Instant>,
}

impl Index {
  fn is_current(&self) -> bool {
    self.cursor.is_some()
      && (self.connected || self.fresh_until.is_some_and(|until| Instant::now() < until))
  }

  fn put(&mut self, object: RemoteObject) {
    self.unsure.remove(&object.key);
    self.objects.insert(object.key.clone(), object);
  }

  fn drop_key(&mut self, key: &str) {
    self.unsure.remove(key);
    self.objects.remove(key);
  }
}

#[derive(Default)]
pub struct RemoteIndex(Mutex<Index>);

/// Whether the server lists `key` at all. Browser files are not listed.
fn is_listed(key: &str) -> bool {
  let key = key
    .strip_prefix("teams/")
    .and_then(|rest| rest.split_once('/'))
    .map_or(key, |(_, rest)| rest);
  if key.starts_with("tombstones/") || EntityKind::of_key(key).is_some() {
    return true;
  }
  key
    .strip_prefix("profiles/")
    .and_then(|rest| rest.split_once('/'))
    .is_some_and(|(_, object)| matches!(object, "manifest.json" | "metadata.json"))
}

impl RemoteIndex {
  fn lock(&self) -> MutexGuard<'_, Index> {
    self
      .0
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
  }

  /// Takes a `state` answer in. Returns the keys that are new or changed.
  pub fn take(&self, answer: StateAnswer) -> Vec<String> {
    let mut index = self.lock();
    let before = if answer.full {
      std::mem::take(&mut index.objects)
    } else {
      HashMap::new()
    };
    let mut changed = Vec::new();
    for object in answer.objects {
      if before.get(&object.key) != Some(&object) {
        changed.push(object.key.clone());
      }
      index.put(object);
    }
    for key in &answer.deleted {
      index.drop_key(key);
    }
    if answer.full {
      index.unsure.clear();
    }
    index.cursor = Some(answer.cursor);
    index.fresh_until = Some(Instant::now() + HOLDS_UNCONNECTED);
    changed
  }

  /// Where a subscription goes on from.
  pub fn cursor(&self) -> Option<String> {
    self.lock().cursor.clone()
  }

  pub fn connected(&self) {
    self.lock().connected = true;
  }

  pub fn disconnected(&self) {
    let mut index = self.lock();
    index.connected = false;
    index.fresh_until = None;
  }

  /// One change from the subscription. `cursor` is where it leaves off.
  pub fn changed(&self, object: RemoteObject, cursor: Option<String>) {
    let mut index = self.lock();
    // An older server's stream: there is no index to keep.
    if index.cursor.is_none() {
      return;
    }
    // A profile that moved into this member's groups announces only its
    // metadata; whether it has a manifest, the server has to say.
    if let Some(root) = object.key.strip_suffix("metadata.json") {
      let manifest = format!("{root}manifest.json");
      if !index.objects.contains_key(&manifest) {
        index.unsure.insert(manifest);
      }
    }
    index.put(object);
    index.cursor = cursor.or(index.cursor.take());
  }

  pub fn deleted(&self, key: &str, cursor: Option<String>) {
    let mut index = self.lock();
    if index.cursor.is_none() {
      return;
    }
    index.drop_key(key);
    index.cursor = cursor.or(index.cursor.take());
  }

  /// What the cloud holds under `key`; `None` when the index cannot say.
  pub fn look(&self, key: &str) -> Option<StatResponse> {
    let index = self.lock();
    if !index.is_current() || index.unsure.contains(key) || !is_listed(key) {
      return None;
    }
    Some(match index.objects.get(key) {
      Some(object) => StatResponse {
        exists: true,
        last_modified: object.last_modified.clone(),
        size: object.size,
        metadata: Some(
          [
            ("updated-at", object.updated_at.map(|at| at.to_string())),
            ("group-id", object.group_id.clone()),
          ]
          .into_iter()
          .filter_map(|(name, value)| Some((name.to_string(), value?)))
          .collect(),
        ),
        etag: object.etag.clone(),
      },
      None => StatResponse {
        exists: false,
        last_modified: None,
        size: None,
        metadata: None,
        etag: None,
      },
    })
  }

  /// The keys that start with `prefix`; `None` when the index cannot say.
  pub fn keys_under(&self, prefix: &str) -> Option<Vec<String>> {
    let index = self.lock();
    index.is_current().then(|| {
      index
        .objects
        .keys()
        .filter(|key| key.starts_with(prefix))
        .cloned()
        .collect()
    })
  }

  /// This device writes `key` now: the index says nothing about it until the
  /// server does.
  pub fn writing(&self, key: &str) {
    if is_listed(key) {
      self.lock().unsure.insert(key.to_string());
    }
  }

  /// This device deletes everything under `prefix` now.
  pub fn deleting_under(&self, prefix: &str) {
    let mut index = self.lock();
    let keys: Vec<String> = index
      .objects
      .keys()
      .filter(|key| key.starts_with(prefix))
      .cloned()
      .collect();
    index.unsure.extend(keys);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn object(key: &str, updated_at: u64) -> RemoteObject {
    RemoteObject {
      key: key.to_string(),
      etag: Some(format!("\"{updated_at}\"")),
      updated_at: Some(updated_at),
      ..RemoteObject::default()
    }
  }

  fn full(cursor: &str, objects: Vec<RemoteObject>) -> StateAnswer {
    StateAnswer {
      cursor: cursor.to_string(),
      full: true,
      objects,
      deleted: Vec::new(),
    }
  }

  fn updated_at(index: &RemoteIndex, key: &str) -> Option<String> {
    index
      .look(key)
      .and_then(|stat| stat.metadata?.remove("updated-at"))
  }

  #[test]
  fn it_answers_only_while_it_is_current() {
    let index = RemoteIndex::default();
    assert!(index.look("proxies/a.json").is_none(), "nothing known yet");
    let changed = index.take(full("i.1", vec![object("proxies/a.json", 5)]));
    assert_eq!(changed, ["proxies/a.json"]);
    assert_eq!(updated_at(&index, "proxies/a.json").as_deref(), Some("5"));
    assert!(!index.look("proxies/b.json").unwrap().exists);
    assert!(
      index.look("profiles/p/files/Cookies").is_none(),
      "files are not listed"
    );

    index.connected();
    index.changed(object("proxies/a.json", 6), Some("i.2".to_string()));
    assert_eq!(updated_at(&index, "proxies/a.json").as_deref(), Some("6"));
    assert_eq!(index.cursor().as_deref(), Some("i.2"));

    index.disconnected();
    assert!(index.look("proxies/a.json").is_none());
    assert!(index.keys_under("proxies/").is_none());
    assert_eq!(index.cursor().as_deref(), Some("i.2"), "to go on from");
  }

  #[test]
  fn a_key_this_device_writes_is_unknown_until_the_server_says() {
    let index = RemoteIndex::default();
    index.take(full(
      "i.1",
      vec![
        object("profiles/p/manifest.json", 1),
        object("groups/g.json", 1),
      ],
    ));
    index.writing("profiles/p/manifest.json");
    assert!(index.look("profiles/p/manifest.json").is_none());
    assert!(index.look("groups/g.json").is_some());
    index.changed(object("profiles/p/manifest.json", 2), None);
    assert!(index.look("profiles/p/manifest.json").is_some());

    index.deleting_under("profiles/p/");
    assert!(index.look("profiles/p/manifest.json").is_none());
    index.deleted("profiles/p/manifest.json", None);
    assert!(!index.look("profiles/p/manifest.json").unwrap().exists);
  }

  #[test]
  fn a_profile_that_comes_into_view_has_its_manifest_asked_for() {
    let index = RemoteIndex::default();
    index.take(full("i.1", Vec::new()));
    assert!(!index.look("profiles/p/manifest.json").unwrap().exists);
    index.changed(object("profiles/p/metadata.json", 1), None);
    assert!(index.look("profiles/p/manifest.json").is_none());
  }

  #[test]
  fn a_new_full_answer_names_what_changed_since() {
    let index = RemoteIndex::default();
    index.take(full(
      "i.1",
      vec![object("groups/a.json", 1), object("groups/b.json", 1)],
    ));
    let mut changed = index.take(full(
      "j.1",
      vec![object("groups/a.json", 1), object("groups/c.json", 1)],
    ));
    changed.sort();
    assert_eq!(changed, ["groups/c.json"]);
    assert!(!index.look("groups/b.json").unwrap().exists);

    let part = StateAnswer {
      cursor: "j.3".to_string(),
      full: false,
      objects: vec![object("groups/a.json", 2)],
      deleted: vec!["groups/c.json".to_string()],
    };
    assert_eq!(index.take(part), ["groups/a.json"]);
    let mut keys = index.keys_under("groups/").unwrap();
    keys.sort();
    assert_eq!(keys, ["groups/a.json"]);
  }

  #[test]
  fn team_keys_are_listed_too() {
    for key in [
      "teams/t/profiles/p/manifest.json",
      "teams/t/tombstones/profiles/p.json",
      "tombstones/proxies/a.json",
      "templates/a.json",
    ] {
      assert!(is_listed(key), "{key}");
    }
    for key in [
      "profiles/p/files/manifest.json",
      "teams/t/profiles/p/files/a",
      "snapshots/profiles/p/x/manifest.json",
      "extensions/e/file/e.crx",
    ] {
      assert!(!is_listed(key), "{key}");
    }
  }
}
