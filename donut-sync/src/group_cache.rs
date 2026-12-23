//! Which group each profile is in, as its metadata object says. Access by
//! group asks this for every object of a profile, so the answer is kept for a
//! moment.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::auth::group_id_valid;

/// How long a profile's group is trusted before it is read again.
const TTL: Duration = Duration::from_secs(30);
const MAX: usize = 10_000;

/// A profile's group, read from its metadata object.
#[derive(Clone, Debug, PartialEq)]
pub enum Group {
  /// No metadata object yet.
  Missing,
  /// A metadata object without a group id (written by an older app).
  Unnamed,
  Named(String),
}

impl Group {
  /// From the object's `group-id` metadata.
  pub fn from_id(id: Option<&str>) -> Self {
    match id {
      Some(id) if group_id_valid(id) => Self::Named(id.to_string()),
      _ => Self::Unnamed,
    }
  }
}

/// Groups by the scoped key of the profile's metadata object.
#[derive(Default)]
pub struct GroupCache(Mutex<HashMap<String, (Group, Instant)>>);

impl GroupCache {
  pub fn get(&self, key: &str) -> Option<Group> {
    let cache = self.0.lock().unwrap();
    let (group, expires) = cache.get(key)?;
    (*expires > Instant::now()).then(|| group.clone())
  }

  pub fn insert(&self, key: String, group: Group) {
    let mut cache = self.0.lock().unwrap();
    if cache.len() > MAX {
      cache.clear();
    }
    cache.insert(key, (group, Instant::now() + TTL));
  }

  pub fn forget(&self, key: &str) {
    self.0.lock().unwrap().remove(key);
  }
}
