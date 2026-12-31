//! Which group each profile is in, as its metadata object says. Access by
//! group asks this for every object of a profile, so the answer is kept for a
//! moment, but never one that a write may have made old.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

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

struct Known {
  /// `None`: ask storage.
  group: Option<Group>,
  expires: Instant,
  /// When the object last changed, as far as this server knows. A read that
  /// began before this may have seen the object as it was. It lies ahead while
  /// a write straight to storage can land at any moment.
  changed: Instant,
}

/// Groups by the scoped key of the profile's metadata object.
#[derive(Default)]
pub struct GroupCache(Mutex<HashMap<String, Known>>);

impl GroupCache {
  pub fn get(&self, key: &str) -> Option<Group> {
    let cache = self.0.lock().unwrap();
    let known = cache.get(key)?;
    known
      .group
      .clone()
      .filter(|_| known.expires > Instant::now())
  }

  /// What a read that began at `began` said. An answer from before a change is
  /// not kept.
  pub fn insert(&self, key: String, group: Group, began: Instant) {
    self.change(key, |changed| {
      let changed = changed.unwrap_or(began);
      (began >= changed).then_some((Some(group), changed))
    });
  }

  /// The group a deleted profile had: the last word about it.
  pub fn keep_last(&self, key: String, group: Group) {
    self.change(key, |_| Some((Some(group), Instant::now())));
  }

  /// The object changes now: the next check reads it again.
  pub fn forget(&self, key: &str) {
    self.change(key.to_string(), |changed| {
      let now = Instant::now();
      Some((None, changed.map_or(now, |changed| changed.max(now))))
    });
  }

  /// Somebody got a URL that writes the object straight to storage. This server
  /// does not see that write, so for a moment each check reads the object.
  pub fn expect_write(&self, key: &str) {
    self.change(key.to_string(), |_| Some((None, Instant::now() + TTL)));
  }

  fn change(
    &self,
    key: String,
    next: impl FnOnce(Option<Instant>) -> Option<(Option<Group>, Instant)>,
  ) {
    let now = Instant::now();
    let mut cache = self.0.lock().unwrap();
    let before = cache.get(&key).map(|known| known.changed);
    let Some((group, changed)) = next(before) else {
      return;
    };
    if cache.len() > MAX {
      cache.retain(|_, known| known.expires > now);
      if cache.len() > MAX {
        cache.clear();
      }
    }
    let expires = now + TTL;
    cache.insert(
      key,
      Known {
        group,
        expires,
        changed,
      },
    );
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const KEY: &str = "users/o/profiles/p/metadata.json";

  fn named(id: &str) -> Group {
    Group::from_id(Some(id))
  }

  #[test]
  fn an_answer_from_before_a_change_is_not_kept() {
    let cache = GroupCache::default();
    let began = Instant::now();
    cache.insert(KEY.to_string(), named("a"), began);
    assert_eq!(cache.get(KEY), Some(named("a")));
    cache.forget(KEY);
    cache.insert(KEY.to_string(), named("a"), began);
    assert_eq!(cache.get(KEY), None);
    cache.insert(KEY.to_string(), named("b"), Instant::now());
    assert_eq!(cache.get(KEY), Some(named("b")));
  }

  #[test]
  fn nothing_is_kept_while_a_write_can_land() {
    let cache = GroupCache::default();
    cache.insert(KEY.to_string(), named("a"), Instant::now());
    cache.expect_write(KEY);
    cache.insert(KEY.to_string(), Group::Unnamed, Instant::now());
    cache.forget(KEY);
    cache.insert(KEY.to_string(), named("a"), Instant::now());
    assert_eq!(cache.get(KEY), None);
    // A delete is seen by this server, so it is the last word.
    cache.keep_last(KEY.to_string(), named("a"));
    assert_eq!(cache.get(KEY), Some(named("a")));
  }
}
