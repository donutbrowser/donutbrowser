//! When a task runs by itself: every N minutes, or once a day at a local
//! time. Runs fire only while the app is open; a time missed while it was
//! closed fires once when it opens again.

use super::model::Invalid;
use chrono::{DateTime, Duration, LocalResult, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

pub const MIN_INTERVAL_MINUTES: u32 = 5;
pub const MAX_INTERVAL_MINUTES: u32 = 7 * 24 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Schedule {
  #[default]
  Manual,
  Interval {
    minutes: u32,
  },
  /// Local wall-clock time.
  Daily {
    hour: u8,
    minute: u8,
  },
}

impl Schedule {
  pub fn validate(&self) -> Result<(), Invalid> {
    match *self {
      Schedule::Manual => Ok(()),
      Schedule::Interval { minutes }
        if (MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&minutes) =>
      {
        Ok(())
      }
      Schedule::Interval { .. } => Err(Invalid::new("schedule.minutes", "out_of_range")),
      Schedule::Daily { hour, minute } if hour < 24 && minute < 60 => Ok(()),
      Schedule::Daily { .. } => Err(Invalid::new("schedule.time", "out_of_range")),
    }
  }
}

/// The first time strictly after `after` that the schedule fires.
///
/// A daily time that a daylight-saving jump skips fires at the first minute
/// that exists after it; a time that happens twice fires the first time.
pub fn next_run<Tz: TimeZone>(schedule: &Schedule, after: &DateTime<Tz>) -> Option<DateTime<Tz>> {
  match *schedule {
    Schedule::Manual => None,
    Schedule::Interval { minutes } => Some(after.clone() + Duration::minutes(i64::from(minutes))),
    Schedule::Daily { hour, minute } => {
      let time = NaiveTime::from_hms_opt(u32::from(hour), u32::from(minute), 0)?;
      let tz = after.timezone();
      let mut day = after.date_naive();
      for _ in 0..3 {
        let mut local = day.and_time(time);
        // Walk forward through a skipped stretch, a minute at a time; no
        // zone skips more than a few hours.
        for _ in 0..(6 * 60) {
          let resolved = match tz.from_local_datetime(&local) {
            LocalResult::Single(at) => Some(at),
            LocalResult::Ambiguous(first, _) => Some(first),
            LocalResult::None => None,
          };
          if let Some(at) = resolved {
            if at > *after {
              return Some(at);
            }
            break;
          }
          local += Duration::minutes(1);
        }
        day = day.succ_opt()?;
      }
      None
    }
  }
}

/// `next_run` in this machine's zone, as epoch milliseconds.
pub fn next_run_ms(schedule: &Schedule, after_ms: u64) -> Option<u64> {
  let after = chrono::Local
    .timestamp_millis_opt(after_ms as i64)
    .single()?;
  next_run(schedule, &after).map(|at| at.timestamp_millis().max(0) as u64)
}

#[cfg(test)]
mod tests {
  use super::*;
  use chrono_tz::Tz;

  fn at(tz: Tz, text: &str) -> DateTime<Tz> {
    tz.from_local_datetime(&chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap())
      .earliest()
      .unwrap()
  }

  fn local(dt: &DateTime<Tz>) -> String {
    dt.format("%Y-%m-%d %H:%M %Z").to_string()
  }

  #[test]
  fn manual_never_runs_and_intervals_add_their_minutes() {
    let now = at(chrono_tz::UTC, "2026-03-01 10:00");
    assert_eq!(next_run(&Schedule::Manual, &now), None);
    let next = next_run(&Schedule::Interval { minutes: 90 }, &now).unwrap();
    assert_eq!(local(&next), "2026-03-01 11:30 UTC");
    let week = next_run(
      &Schedule::Interval {
        minutes: MAX_INTERVAL_MINUTES,
      },
      &now,
    )
    .unwrap();
    assert_eq!(local(&week), "2026-03-08 10:00 UTC");
  }

  #[test]
  fn daily_is_later_today_or_tomorrow_never_now() {
    let tz = chrono_tz::Europe::Moscow;
    let daily = Schedule::Daily {
      hour: 9,
      minute: 30,
    };
    assert_eq!(
      local(&next_run(&daily, &at(tz, "2026-05-10 08:00")).unwrap()),
      "2026-05-10 09:30 MSK"
    );
    assert_eq!(
      local(&next_run(&daily, &at(tz, "2026-05-10 09:30")).unwrap()),
      "2026-05-11 09:30 MSK"
    );
    assert_eq!(
      local(&next_run(&daily, &at(tz, "2026-12-31 23:59")).unwrap()),
      "2027-01-01 09:30 MSK"
    );
  }

  #[test]
  fn daily_survives_daylight_saving_jumps() {
    let tz = chrono_tz::America::New_York;
    // 2026-03-08 02:30 does not exist in New York: the clocks jump to 03:00.
    let skipped = Schedule::Daily {
      hour: 2,
      minute: 30,
    };
    assert_eq!(
      local(&next_run(&skipped, &at(tz, "2026-03-08 00:00")).unwrap()),
      "2026-03-08 03:00 EDT"
    );
    // 2026-11-01 01:30 happens twice: the first (EDT) one is taken.
    let doubled = Schedule::Daily {
      hour: 1,
      minute: 30,
    };
    let first = next_run(&doubled, &at(tz, "2026-11-01 00:00")).unwrap();
    assert_eq!(local(&first), "2026-11-01 01:30 EDT");
    // And the day after, once again at 01:30 local, now standard time.
    let next = next_run(&doubled, &first).unwrap();
    assert_eq!(local(&next), "2026-11-02 01:30 EST");
    // Across the autumn change a daily slot is 25 hours apart.
    let morning = Schedule::Daily { hour: 9, minute: 0 };
    let before = next_run(&morning, &at(tz, "2026-10-31 10:00")).unwrap();
    assert_eq!(local(&before), "2026-11-01 09:00 EST");
    assert_eq!((before - at(tz, "2026-10-31 09:00")).num_hours(), 25);
  }

  #[test]
  fn epoch_milliseconds_round_trip() {
    let now = 1_780_000_000_000u64;
    assert_eq!(
      next_run_ms(&Schedule::Interval { minutes: 5 }, now),
      Some(now + 5 * 60 * 1000)
    );
    assert_eq!(next_run_ms(&Schedule::Manual, now), None);
    let daily = next_run_ms(&Schedule::Daily { hour: 3, minute: 0 }, now).unwrap();
    assert!(daily > now && daily <= now + 25 * 3600 * 1000);
  }

  #[test]
  fn out_of_range_schedules_are_refused() {
    assert!(Schedule::Interval { minutes: 4 }.validate().is_err());
    assert!(Schedule::Interval {
      minutes: MAX_INTERVAL_MINUTES + 1
    }
    .validate()
    .is_err());
    assert!(Schedule::Interval { minutes: 5 }.validate().is_ok());
    assert!(Schedule::Daily {
      hour: 24,
      minute: 0
    }
    .validate()
    .is_err());
    assert!(Schedule::Daily {
      hour: 23,
      minute: 60
    }
    .validate()
    .is_err());
    assert!(Schedule::Daily {
      hour: 23,
      minute: 59
    }
    .validate()
    .is_ok());
    let parsed: Schedule = serde_json::from_str(r#"{"kind":"daily","hour":7,"minute":5}"#).unwrap();
    assert_eq!(parsed, Schedule::Daily { hour: 7, minute: 5 });
  }
}
