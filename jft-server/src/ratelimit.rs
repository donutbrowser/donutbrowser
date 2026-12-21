//! Fixed-window request counters, in memory. One server process keeps its own
//! counts: several replicas behind a load balancer each allow the full limit.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;

const SHARDS: usize = 32;
const PRUNE_AT: usize = 20_000;

#[derive(Clone, Copy)]
struct Window {
  start: u64,
  length: u64,
  count: u64,
}

pub struct RateLimiter {
  shards: Vec<Mutex<HashMap<String, Window>>>,
}

impl Default for RateLimiter {
  fn default() -> Self {
    Self {
      shards: (0..SHARDS).map(|_| Mutex::new(HashMap::new())).collect(),
    }
  }
}

impl RateLimiter {
  fn shard(&self, key: &str) -> &Mutex<HashMap<String, Window>> {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    &self.shards[(hasher.finish() as usize) % SHARDS]
  }

  /// Counts one request. `Err(seconds)` is how long until the window resets.
  pub fn hit(&self, key: &str, limit: u64, window_secs: u64, now: u64) -> Result<u64, u64> {
    let start = now - now % window_secs;
    let mut map = self.shard(key).lock().unwrap_or_else(|p| p.into_inner());
    if map.len() > PRUNE_AT {
      map.retain(|_, w| w.start + w.length > now);
    }
    let window = map.entry(key.to_string()).or_insert(Window {
      start,
      length: window_secs,
      count: 0,
    });
    if window.start != start || window.length != window_secs {
      *window = Window {
        start,
        length: window_secs,
        count: 0,
      };
    }
    if window.count >= limit {
      return Err((start + window_secs).saturating_sub(now).max(1));
    }
    window.count += 1;
    Ok(limit - window.count)
  }

  /// Forgets a key, e.g. failed sign-ins after a successful one.
  pub fn reset(&self, key: &str) {
    self
      .shard(key)
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .remove(key);
  }
}

pub fn now_secs() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|d| d.as_secs())
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_window_limits_then_resets() {
    let limiter = RateLimiter::default();
    let now = 7_200;
    assert_eq!(limiter.hit("k", 2, 3600, now), Ok(1));
    assert_eq!(limiter.hit("k", 2, 3600, now + 1), Ok(0));
    assert_eq!(limiter.hit("k", 2, 3600, now + 10), Err(3590));
    assert_eq!(limiter.hit("other", 2, 3600, now + 10), Ok(1));
    assert_eq!(limiter.hit("k", 2, 3600, now + 3600), Ok(1));
    limiter.reset("k");
    assert_eq!(limiter.hit("k", 2, 3600, now + 3600), Ok(1));
  }
}
