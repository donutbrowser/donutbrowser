//! `donut-sync remove-leftovers`: removes files and restore points that still
//! lie under profiles deleted long ago.
//!
//! It lists what it would remove, and removes it only with `--remove`. A
//! profile that was stored again after its deletion is left alone, and so is
//! one where something was written in the last day.

use std::collections::HashSet;
use std::sync::Arc;

use futures_util::StreamExt;

use crate::at_rest::Keyring;
use crate::config::Config;
use crate::profile_root::ProfileRoot;
use crate::store::{ListInput, ListObject, Store, StoreError};
use crate::time;

pub const COMMAND: &str = "remove-leftovers";
const DAY_MS: i64 = 24 * 3600 * 1000;
const CONCURRENCY: usize = 8;
const DELETES_PER_CALL: usize = 1000;

const USAGE: &str = "Usage: donut-sync remove-leftovers [--remove]

Lists the files and restore points that still lie under deleted profiles, with
one line for each profile and a sum. Only profiles count whose deletion is more
than one day ago and that were not stored again since.

  --remove  Remove what the list shows.";

/// Why a profile was deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  ByPerson,
  PlanEnded,
}

impl Kind {
  fn name(self) -> &'static str {
    match self {
      Kind::ByPerson => "deleted",
      Kind::PlanEnded => "plan-ended",
    }
  }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Sum {
  pub objects: u64,
  pub bytes: u64,
}

impl Sum {
  fn of(objects: &[ListObject]) -> Self {
    Self {
      objects: objects.len() as u64,
      bytes: objects.iter().filter_map(|o| o.size).sum(),
    }
  }

  fn add(&mut self, other: Self) {
    self.objects += other.objects;
    self.bytes += other.bytes;
  }
}

#[derive(Debug, PartialEq)]
pub struct Leftover {
  pub root: ProfileRoot,
  pub kind: Kind,
  pub deleted_ms: i64,
  pub files: Sum,
  pub restore_points: Sum,
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
  pub found: Vec<Leftover>,
  /// Deleted profiles left alone: stored again since.
  pub stored_again: u64,
  /// Deleted profiles left alone: deleted or written in the last day.
  pub recent: u64,
}

enum Verdict {
  Nothing,
  StoredAgain,
  Recent,
  Leftover(Leftover, Vec<String>),
}

async fn list(
  store: &dyn Store,
  prefix: &str,
  delimiter: Option<&str>,
) -> Result<(Vec<ListObject>, Vec<String>), StoreError> {
  let (mut objects, mut prefixes, mut token) = (Vec::new(), Vec::new(), None);
  loop {
    let page = store
      .list_objects_v2(&ListInput {
        prefix: Some(prefix.to_string()),
        delimiter: delimiter.map(str::to_string),
        continuation_token: token,
        ..ListInput::default()
      })
      .await?;
    objects.extend(page.contents);
    prefixes.extend(page.common_prefixes);
    token = page.next_continuation_token;
    if token.is_none() {
      return Ok((objects, prefixes));
    }
  }
}

/// Every profile with a mark, whatever wrote it.
async fn marked(store: &dyn Store) -> Result<Vec<ProfileRoot>, StoreError> {
  let mut spaces = list(store, "users/", Some("/")).await?.1;
  spaces.push(String::new());
  let mut roots = Vec::new();
  let mut seen = HashSet::new();
  for space in spaces {
    let mut teams = list(store, &format!("{space}teams/"), Some("/")).await?.1;
    teams.push(space.clone());
    for scope in teams {
      let marks = format!("{scope}tombstones/profiles/");
      for mark in list(store, &marks, None).await?.0 {
        let name = &mark.key[marks.len()..];
        let root = ProfileRoot {
          space: space.clone(),
          team: scope[space.len()..].to_string(),
          id: name.strip_suffix(".json").unwrap_or(name).to_string(),
        };
        if !root.id.is_empty() && !root.id.contains('/') && seen.insert(root.clone()) {
          roots.push(root);
        }
      }
    }
  }
  Ok(roots)
}

/// When the object was written, as devices see it.
async fn written_ms(store: &dyn Store, key: &str) -> Result<Option<i64>, StoreError> {
  match store.head_object(key).await {
    Ok(head) => Ok(Some(head.last_modified_ms.unwrap_or(i64::MAX))),
    Err(StoreError::NotFound) => Ok(None),
    Err(e) => Err(e),
  }
}

/// The later of the profile's marks.
async fn deletion(
  store: &dyn Store,
  root: &ProfileRoot,
) -> Result<Option<(i64, Kind)>, StoreError> {
  let by_person = written_ms(store, &root.mark()).await?;
  let plan_ended = written_ms(store, &root.plan_mark()).await?;
  Ok(
    by_person
      .map(|ms| (ms, Kind::ByPerson))
      .into_iter()
      .chain(plan_ended.map(|ms| (ms, Kind::PlanEnded)))
      .max_by_key(|(ms, _)| *ms),
  )
}

async fn examine(store: &dyn Store, root: ProfileRoot, now_ms: i64) -> Result<Verdict, StoreError> {
  let files = list(store, &root.live(), None).await?.0;
  let restore_points = list(store, &root.restore_points(), None).await?.0;
  if files.is_empty() && restore_points.is_empty() {
    return Ok(Verdict::Nothing);
  }
  // Read after the listing: an app removes the mark before it stores the
  // profile again, so a mark that is still there vouches for the list.
  let Some((deleted_ms, kind)) = deletion(store, &root).await? else {
    return Ok(Verdict::StoredAgain);
  };
  let manifest = written_ms(store, &format!("{}manifest.json", root.live())).await?;
  if manifest.is_some_and(|ms| ms > deleted_ms) {
    return Ok(Verdict::StoredAgain);
  }
  let recent = |ms: i64| ms > now_ms - DAY_MS;
  if recent(deleted_ms)
    || files
      .iter()
      .chain(&restore_points)
      .any(|object| object.last_modified_ms.is_none_or(recent))
  {
    return Ok(Verdict::Recent);
  }
  let leftover = Leftover {
    root,
    kind,
    deleted_ms,
    files: Sum::of(&files),
    restore_points: Sum::of(&restore_points),
  };
  let keys = files
    .into_iter()
    .chain(restore_points)
    .map(|object| object.key)
    .collect();
  Ok(Verdict::Leftover(leftover, keys))
}

/// Finds the leftovers, prints one line for each, and removes them when asked.
pub async fn remove_leftovers(
  store: &dyn Store,
  remove: bool,
  now_ms: i64,
) -> Result<Report, StoreError> {
  let roots = marked(store).await?;
  let mut verdicts = futures_util::stream::iter(roots)
    .map(|root| async move {
      let verdict = examine(store, root, now_ms).await?;
      if remove && let Verdict::Leftover(_, keys) = &verdict {
        for chunk in keys.chunks(DELETES_PER_CALL) {
          store.delete_objects(chunk).await?;
        }
      }
      Ok::<_, StoreError>(verdict)
    })
    .buffered(CONCURRENCY);
  let mut report = Report::default();
  while let Some(verdict) = verdicts.next().await {
    match verdict? {
      Verdict::Nothing => {}
      Verdict::StoredAgain => report.stored_again += 1,
      Verdict::Recent => report.recent += 1,
      Verdict::Leftover(found, _) => {
        println!(
          "{}{} {} at={} files={} bytes={} restore_point_files={} restore_point_bytes={}",
          if remove { "removed " } else { "" },
          found.root.live(),
          found.kind.name(),
          time::iso_from_ms(found.deleted_ms),
          found.files.objects,
          found.files.bytes,
          found.restore_points.objects,
          found.restore_points.bytes,
        );
        report.found.push(found);
      }
    }
  }
  Ok(report)
}

fn summary(report: &Report, remove: bool) -> String {
  let mut lines = Vec::new();
  for kind in [Kind::ByPerson, Kind::PlanEnded] {
    let (mut files, mut restore_points) = (Sum::default(), Sum::default());
    let of_kind = report.found.iter().filter(|found| found.kind == kind);
    let profiles = of_kind
      .inspect(|found| {
        files.add(found.files);
        restore_points.add(found.restore_points);
      })
      .count();
    lines.push(format!(
      "{} profiles={profiles} files={} bytes={} restore_point_files={} restore_point_bytes={}",
      kind.name(),
      files.objects,
      files.bytes,
      restore_points.objects,
      restore_points.bytes,
    ));
  }
  lines.push(format!(
    "left alone: stored_again={} deleted_or_written_in_the_last_day={}",
    report.stored_again, report.recent
  ));
  lines.push(if remove {
    "Removed.".to_string()
  } else {
    "Nothing was removed. Run it with --remove to remove what the list shows.".to_string()
  });
  lines.join("\n")
}

pub async fn run(config: &Config, args: &[String]) -> i32 {
  let remove = match args {
    [] => false,
    [arg] if arg == "--remove" => true,
    [arg] if arg == "--help" || arg == "-h" => {
      println!("{USAGE}");
      return 0;
    }
    _ => {
      eprintln!("{USAGE}");
      return 2;
    }
  };
  let store = match store(config) {
    Ok(store) => store,
    Err(message) => {
      eprintln!("{message}");
      return 1;
    }
  };
  match remove_leftovers(store.as_ref(), remove, time::now_ms()).await {
    Ok(report) => {
      println!("{}", summary(&report, remove));
      0
    }
    Err(e) => {
      eprintln!("Stopped: {e}. It is safe to run again.");
      1
    }
  }
}

fn store(config: &Config) -> Result<Arc<dyn Store>, String> {
  let keyring = config
    .at_rest_key
    .as_deref()
    .map(Keyring::parse)
    .transpose()?
    .map(Arc::new);
  Ok(crate::served_store(
    Arc::new(crate::raw_store(config)?),
    keyring.as_ref(),
  ))
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
