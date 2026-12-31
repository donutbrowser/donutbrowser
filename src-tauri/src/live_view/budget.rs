//! How often each live picture may change. All tiles share one budget of
//! pictures a second, so more tiles make each of them slower and never the app.

use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
  Rest,
  /// An agent works in the profile.
  Agent,
  /// The pointer or the focus is on the tile.
  Watched,
  /// The one window shown large.
  Open,
}

/// Pictures a second for all tiles together.
const TILES_PER_SECOND: f64 = 12.0;
const REST: f64 = 2.0;
const AGENT: f64 = 3.0;
const WATCHED: f64 = 5.0;
/// The large window has its own share: a person reads and scrolls in it.
const OPEN: f64 = 15.0;
/// With more tiles than the budget has pictures, each still gets this.
const SLOWEST: f64 = 0.2;
/// While the app itself is out of sight, a picture is kept only so that a tile
/// has one when the app covers the browser again.
const KEEP: Duration = Duration::from_secs(5);

fn every(rate: f64) -> Duration {
  Duration::from_secs_f64(1.0 / rate)
}

/// The time between two pictures of each tile, in the order of `tiles`.
/// `in_sight` is whether the person can see the app.
pub fn intervals(tiles: &[Priority], in_sight: bool) -> Vec<Duration> {
  if !in_sight {
    return vec![KEEP; tiles.len()];
  }
  let count = |priority| tiles.iter().filter(|tile| **tile == priority).count() as f64;
  let mut left = TILES_PER_SECOND;
  let mut share = |tiles: f64, most: f64| {
    let rate = if tiles > 0.0 {
      (left / tiles).clamp(SLOWEST, most)
    } else {
      most
    };
    left = (left - rate * tiles).max(0.0);
    rate
  };
  let watched = share(count(Priority::Watched), WATCHED);
  let agent = share(count(Priority::Agent), AGENT);
  let rest = share(count(Priority::Rest), REST);
  tiles
    .iter()
    .map(|tile| {
      every(match tile {
        Priority::Open => OPEN,
        Priority::Watched => watched,
        Priority::Agent => agent,
        Priority::Rest => rest,
      })
    })
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn total(tiles: &[Priority]) -> f64 {
    intervals(tiles, true)
      .iter()
      .map(|interval| 1.0 / interval.as_secs_f64())
      .sum()
  }

  #[test]
  fn a_few_tiles_get_what_they_want() {
    use Priority::*;
    assert_eq!(
      intervals(&[Rest, Watched, Rest], true),
      vec![every(REST), every(WATCHED), every(REST)]
    );
  }

  #[test]
  fn many_tiles_share_the_budget() {
    let mut tiles = vec![Priority::Rest; 20];
    tiles.push(Priority::Watched);
    tiles.push(Priority::Agent);
    assert!(total(&tiles) <= TILES_PER_SECOND + 0.01);
    let intervals = intervals(&tiles, true);
    assert!(intervals[20] < intervals[21] && intervals[21] < intervals[0]);
  }

  #[test]
  fn no_tile_stands_still_among_many() {
    let slowest = intervals(&vec![Priority::Rest; 500], true)[0];
    assert_eq!(slowest, every(SLOWEST));
  }

  #[test]
  fn an_app_out_of_sight_only_keeps_a_picture() {
    assert_eq!(
      intervals(&[Priority::Watched, Priority::Open], false),
      vec![KEEP; 2]
    );
  }
}
