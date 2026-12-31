//! When a plan is due, by the words that are signed.
//!
//! The cloud says for which moment it fired a plan. Whoever has a session can
//! change the calendar, wait for the fire and put the signed words back. So the
//! moment has to be one of the signed calendar and close to now, and each runs
//! once.

use super::store;
use crate::agent_tasks::now_ms;
use chrono::{DateTime, Datelike, Days, FixedOffset, NaiveDate, NaiveTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::Value;
use std::str::FromStr;

/// Two clocks differ.
const EARLY_MS: i64 = 10 * 60 * 1_000;
/// Many profiles take their time.
const LATE_MS: i64 = 24 * 60 * 60 * 1_000;
const MINUTE_MS: i64 = 60 * 1_000;
const HALF_A_DAY_MS: i64 = 12 * 60 * MINUTE_MS;

/// One moment of a signed calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
  at: i64,
  /// No other moment that ran is nearer than this. A calendar of intervals names
  /// no moments, only what is between them.
  apart: i64,
}

impl Slot {
  /// A start by hand, at this moment.
  pub fn by_hand(at: u64) -> Option<Self> {
    let at = i64::try_from(at).ok().filter(|at| is_near(*at))?;
    Some(Self { at, apart: 0 })
  }

  /// Whether it is from before this time.
  pub fn is_before(&self, time: u64) -> bool {
    i64::try_from(time).is_ok_and(|time| self.at < time)
  }
}

fn is_near(at: i64) -> bool {
  (-EARLY_MS..=LATE_MS).contains(&(now_ms() as i64 - at))
}

fn near(at: &str) -> Option<DateTime<Utc>> {
  let at = DateTime::parse_from_rfc3339(at).ok()?.to_utc();
  is_near(at.timestamp_millis()).then_some(at)
}

/// A name of the time zone database in any case, or an offset as `+05:30`.
enum Zone {
  Named(Tz),
  Fixed(FixedOffset),
}

impl Zone {
  fn of(name: &str) -> Option<Self> {
    let named = Tz::from_str(name).ok().or_else(|| {
      chrono_tz::TZ_VARIANTS
        .iter()
        .find(|zone| zone.name().eq_ignore_ascii_case(name))
        .copied()
    });
    if let Some(named) = named {
      return Some(Self::Named(named));
    }
    let digits = name.get(1..)?.replace(':', "");
    let full = format!("{}{digits:0<4}", name.get(..1)?);
    let is_offset = matches!(digits.len(), 2 | 4);
    let offset = FixedOffset::from_str(&full).ok().filter(|_| is_offset)?;
    Some(Self::Fixed(offset))
  }

  /// What a clock on the wall there is ahead of UTC.
  fn ahead_ms(&self, at: i64) -> Option<i64> {
    let at = DateTime::from_timestamp_millis(at)?.naive_utc();
    let offset = match self {
      Self::Named(zone) => zone.offset_from_utc_datetime(&at).fix(),
      Self::Fixed(offset) => *offset,
    };
    Some(i64::from(offset.local_minus_utc()) * 1_000)
  }

  /// When a clock there shows this time, as the cloud counts it: the first time
  /// when it does so twice, and the time after the gap when it never does.
  fn at(&self, date: NaiveDate, minute: u32) -> Option<i64> {
    let time = NaiveTime::from_hms_opt(minute / 60, minute % 60, 0)?;
    let wall = date.and_time(time).and_utc().timestamp_millis();
    let before = wall - self.ahead_ms(wall - HALF_A_DAY_MS)?;
    let after = wall - self.ahead_ms(wall + HALF_A_DAY_MS)?;
    let (first, last) = (before.min(after), before.max(after));
    let shows = |at: i64| self.ahead_ms(at).is_some_and(|ahead| at + ahead == wall);
    Some(if shows(first) { first } else { last })
  }
}

/// The day of the week with 0 or 7 for Sunday, as crontab counts. The parser
/// begins with 1.
fn weekdays(field: &str) -> String {
  const NAMES: [&str; 8] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
  let name = |day: &str| {
    let known = day.parse::<usize>().ok().and_then(|day| NAMES.get(day));
    known.map_or_else(|| day.to_string(), |name| (*name).to_string())
  };
  let item = |item: &str| {
    let (days, step) = item.split_at(item.find('/').unwrap_or(item.len()));
    let days: Vec<String> = days.split('-').map(name).collect();
    format!("{}{step}", days.join("-"))
  };
  let items: Vec<String> = field.split(',').map(item).collect();
  items.join(",")
}

/// The moment `at` of a routine with this calendar. None: it is not one.
pub fn of_routine(cron: &str, timezone: &str, at: &str) -> Option<Slot> {
  let at = near(at)?;
  let fields: Vec<&str> = cron.split_whitespace().collect();
  let [minute, hour, day, month, weekday] = fields.as_slice() else {
    return None;
  };
  let weekday = weekdays(weekday);
  let calendar = format!("0 {minute} {hour} {day} {month} {weekday}");
  let calendar = cron::Schedule::from_str(&calendar).ok()?;
  let has = match Zone::of(timezone)? {
    Zone::Named(zone) => calendar.includes(at.with_timezone(&zone)),
    Zone::Fixed(zone) => calendar.includes(at.with_timezone(&zone)),
  };
  has.then(|| Slot {
    at: at.timestamp_millis(),
    apart: 0,
  })
}

/// The moment `at` of a schedule of a recipe.
pub fn of_schedule(job: &Value, at: &str) -> Option<Slot> {
  let at = near(at)?.timestamp_millis();
  let number = |name: &str| job.get(name).and_then(Value::as_i64);
  let text = |name: &str| job.get(name).and_then(Value::as_str);
  let slot = |apart: i64| Some(Slot { at, apart });
  match text("cadence")? {
    "once" => {
      let only = DateTime::parse_from_rfc3339(text("runOnceAt")?).ok()?;
      (only.timestamp_millis() == at).then_some(())?;
      slot(0)
    }
    "interval" => {
      let minutes = number("intervalMinutes").filter(|minutes| *minutes > 0)?;
      slot(minutes.checked_mul(MINUTE_MS)?)
    }
    "weekly" => {
      let zone = Zone::of(text("timezone")?)?;
      let minute = u32::try_from(number("runAtMinute")?).ok()?;
      let days = number("daysMask")?;
      let today = DateTime::from_timestamp_millis(at + zone.ahead_ms(at)?)?.date_naive();
      // A time that a clock skips just before midnight comes on the day after.
      let dates = [Some(today), today.checked_sub_days(Days::new(1))];
      let is_one = |date: &NaiveDate| {
        days & (1 << date.weekday().num_days_from_monday()) != 0
          && zone.at(*date, minute) == Some(at)
      };
      dates.iter().flatten().any(is_one).then_some(())?;
      slot(0)
    }
    _ => None,
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
  First,
  /// The cloud asks once more about the same run.
  Again,
  /// It ran, or another one ran too short a time ago.
  No,
}

/// Writes down that `run` is what runs for this moment of `what`.
pub fn take(account: &str, what: &str, slot: Slot, run: &str) -> Taken {
  let mut taken = Taken::No;
  store::change(account, |kept| {
    let ran = kept.ran.entry(what.to_string()).or_default();
    if let Some(before) = ran.get(&slot.at) {
      if before == run {
        taken = Taken::Again;
      }
      return false;
    }
    if ran
      .keys()
      .any(|at| at.abs_diff(slot.at) < slot.apart as u64)
    {
      return false;
    }
    ran.insert(slot.at, run.to_string());
    taken = Taken::First;
    // An older moment is refused by its age. The last one stays for what counts
    // from it.
    let old = now_ms() as i64 - 2 * LATE_MS;
    let last = ran.keys().next_back().copied();
    ran.retain(|at, _| *at >= old || Some(*at) == last);
    true
  });
  taken
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn text(at: DateTime<Utc>) -> String {
    at.to_rfc3339()
  }

  /// The last full minute.
  fn minute() -> DateTime<Utc> {
    let now = now_ms() as i64;
    DateTime::from_timestamp_millis(now - now % MINUTE_MS).unwrap()
  }

  #[test]
  fn a_routine_is_due_at_the_moments_of_its_calendar_only() {
    let at = minute();
    let in_berlin = at.with_timezone(&chrono_tz::Europe::Berlin);
    let day = in_berlin.weekday().num_days_from_sunday();
    let daily = in_berlin.format("%-M %-H * * *").to_string();
    let weekly = format!("{} {day}", in_berlin.format("%-M %-H * *"));
    let other_day = format!("{} {}", in_berlin.format("%-M %-H * *"), (day + 1) % 7);
    let is_due = |cron: &str, zone: &str, at: DateTime<Utc>| {
      of_routine(cron, zone, &text(at)).map(|slot| slot.at) == Some(at.timestamp_millis())
    };
    assert!(is_due("* * * * *", "UTC", at));
    assert!(is_due(&daily, "Europe/Berlin", at));
    assert!(is_due(&weekly, "Europe/Berlin", at));
    assert!(!is_due(&other_day, "Europe/Berlin", at));
    assert!(!is_due(&daily, "Asia/Kolkata", at));
    let minutes = chrono::Duration::minutes;
    assert!(!is_due(&daily, "Europe/Berlin", at - minutes(1)));
    assert!(!is_due(
      "* * * * *",
      "UTC",
      at + chrono::Duration::seconds(1)
    ));
    // A right moment of another day.
    assert!(!is_due(&daily, "Europe/Berlin", at - minutes(3 * 24 * 60)));
    assert!(!is_due("* * * * *", "UTC", at + minutes(60)));
    for (cron, zone) in [
      ("* * * *", "UTC"),
      ("x * * * *", "UTC"),
      ("* * * * *", "Mars"),
    ] {
      assert!(!is_due(cron, zone, at), "{cron} {zone}");
    }
    assert_eq!(of_routine("* * * * *", "UTC", "today"), None);
  }

  #[test]
  fn sunday_is_0_and_7() {
    assert_eq!(weekdays("1-5"), "Mon-Fri");
    assert_eq!(weekdays("0,6"), "Sun,Sat");
    assert_eq!(weekdays("7"), "Sun");
    assert_eq!(weekdays("*/2"), "*/2");
    assert_eq!(weekdays("mon"), "mon");
  }

  #[test]
  fn a_clock_that_jumps_shows_a_time_as_the_cloud_counts_it() {
    let new_york = Zone::of("america/new_york").unwrap();
    let at = |year, month, day, minute| {
      let date = NaiveDate::from_ymd_opt(year, month, day).unwrap();
      let at = new_york.at(date, minute).unwrap();
      text(DateTime::from_timestamp_millis(at).unwrap())
    };
    assert_eq!(at(2026, 7, 1, 9 * 60), "2026-07-01T13:00:00+00:00");
    // 02:30 does not exist, so it is 03:30.
    assert_eq!(at(2026, 3, 8, 150), "2026-03-08T07:30:00+00:00");
    // 01:30 comes twice.
    assert_eq!(at(2026, 11, 1, 90), "2026-11-01T05:30:00+00:00");
    for (name, ahead) in [("+05:30", 330), ("+0530", 330), ("-03", -180)] {
      let zone = Zone::of(name).unwrap();
      assert_eq!(zone.ahead_ms(0), Some(ahead * MINUTE_MS), "{name}");
    }
    for odd in ["", "+", "+5", "+05:3", "+25:00", "é", "Mars/Base"] {
      assert!(Zone::of(odd).is_none(), "{odd}");
    }
  }

  #[test]
  fn a_schedule_is_due_by_its_own_kind_of_calendar() {
    let at = minute();
    let is_due = |job: Value, at: DateTime<Utc>| of_schedule(&job, &text(at)).is_some();
    let in_kolkata = at + chrono::Duration::minutes(330);
    let day = 1 << in_kolkata.weekday().num_days_from_monday();
    let weekly = |days: i64| {
      let time = in_kolkata.time().signed_duration_since(NaiveTime::MIN);
      json!({
        "cadence": "weekly", "daysMask": days, "runAtMinute": time.num_minutes(),
        "timezone": "Asia/Kolkata",
      })
    };
    assert!(is_due(weekly(day), at));
    assert!(is_due(weekly(127), at));
    assert!(!is_due(weekly(127 - day), at));
    assert!(!is_due(weekly(127), at - chrono::Duration::minutes(5)));

    let once = json!({ "cadence": "once", "runOnceAt": text(at) });
    assert!(is_due(once.clone(), at));
    assert!(!is_due(once, at - chrono::Duration::minutes(5)));
    let long_ago = at - chrono::Duration::days(2);
    let late = json!({ "cadence": "once", "runOnceAt": text(long_ago) });
    assert!(!is_due(late, long_ago));

    assert!(is_due(
      json!({ "cadence": "interval", "intervalMinutes": 60 }),
      at
    ));
    for odd in [
      json!({ "cadence": "interval" }),
      json!({ "cadence": "interval", "intervalMinutes": 0 }),
      json!({ "cadence": "hourly" }),
      json!({}),
    ] {
      assert!(!is_due(odd.clone(), at), "{odd}");
    }
  }

  #[test]
  #[serial_test::serial(access_store)]
  fn each_moment_runs_once_and_intervals_keep_their_distance() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let now = minute().timestamp_millis();
    let me = "slots";
    let slot = |ago: i64, apart: i64| Slot {
      at: now - ago * MINUTE_MS,
      apart: apart * MINUTE_MS,
    };
    assert_eq!(take(me, "a", slot(0, 0), "1"), Taken::First);
    assert_eq!(take(me, "a", slot(0, 0), "1"), Taken::Again);
    assert_eq!(take(me, "a", slot(0, 0), "2"), Taken::No);
    assert_eq!(take(me, "a", slot(1, 0), "2"), Taken::First);
    assert_eq!(take(me, "b", slot(0, 0), "2"), Taken::First);

    // Each hour. Somebody who switches it off and on gets no more than that.
    assert_eq!(take(me, "c", slot(90, 60), "1"), Taken::First);
    assert_eq!(take(me, "c", slot(60, 60), "2"), Taken::No);
    assert_eq!(take(me, "c", slot(30, 60), "2"), Taken::First);
    assert_eq!(take(me, "c", slot(0, 60), "3"), Taken::No);

    // The last one is known however long ago it was.
    let days = 24 * 60;
    assert_eq!(take(me, "d", slot(9 * days, 0), "1"), Taken::First);
    assert_eq!(take(me, "d", slot(5 * days, 0), "2"), Taken::First);
    let count = || store::read(me, |kept| kept.ran["d"].len());
    assert_eq!(count(), 1);
    assert_eq!(take(me, "d", slot(0, 0), "3"), Taken::First);
    assert_eq!(count(), 1);
  }
}
