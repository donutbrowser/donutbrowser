//! Deleted profiles stay deleted. The app deletes a profile with a mark
//! (`tombstones/profiles/<id>.json`), and removes the mark before it stores
//! the profile again. While the mark is there, nothing is written under the
//! profile: the server refuses it, and removes what a request that was under
//! way still wrote.
//!
//! A direct storage URL from before the deletion works for up to an hour, and
//! its upload does not pass here. So every deletion leaves records in the
//! bucket, and the profile is cleared again when they are due. The same goes
//! for a whole account.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::{Map, Value, json};

use super::locks::{LEASE_ROOT, ProfileLocks};
use super::{SyncService, or_now, store_error};
use crate::auth::{Mode, UserContext};
use crate::error::ApiError;
use crate::jsval::Field;
use crate::log;
use crate::migrate::purge;
use crate::profile_root::ProfileRoot;
use crate::store::{ListInput, StoreError};
use crate::time;

const CONTEXT: &str = "Deleted";
/// What is still to be cleared again, by the time it is due.
const DUE: &str = ".donut-sync-at-rest/deleted/";
/// When a deleted profile is cleared again: once its last direct URL is dead,
/// and once more for an upload that such a URL started and that took long.
const AFTER_MS: [i64; 2] = [70 * 60 * 1000, 20 * 3600 * 1000];
const PASS_EVERY: Duration = Duration::from_secs(300);
const CONCURRENCY: usize = 8;
/// How long an answer about a mark is trusted. A deletion here corrects it at
/// once, so this is for a mark that another process wrote.
const KNOWN_FOR: Duration = Duration::from_secs(30);
const KNOWN_MAX: usize = 10_000;

/// What this process knows about marks.
#[derive(Default)]
pub struct Marks {
  /// A deletion, a clearing and the removal of a mark, one at a time.
  locks: ProfileLocks,
  known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
  marked: HashMap<String, (bool, Instant)>,
  /// How often a mark was written or removed here.
  changes: u64,
}

impl Marks {
  /// The answer known, or the state to hand to `learn` with the one read.
  fn known(&self, mark: &str) -> Result<bool, u64> {
    let known = self.known.lock().unwrap();
    match known.marked.get(mark) {
      Some((marked, until)) if *until > Instant::now() => Ok(*marked),
      _ => Err(known.changes),
    }
  }

  /// Keeps an answer read from storage, unless a mark changed meanwhile.
  fn learn(&self, mark: &str, marked: bool, seen: u64) {
    let mut known = self.known.lock().unwrap();
    if known.changes == seen {
      known.keep(mark, marked);
    }
  }

  fn set(&self, mark: &str, marked: bool) {
    let mut known = self.known.lock().unwrap();
    known.changes += 1;
    known.keep(mark, marked);
  }

  fn forget(&self, mark: &str) {
    let mut known = self.known.lock().unwrap();
    known.changes += 1;
    known.marked.remove(mark);
  }
}

impl Known {
  fn keep(&mut self, mark: &str, marked: bool) {
    if self.marked.len() >= KNOWN_MAX {
      self.marked.clear();
    }
    self
      .marked
      .insert(mark.to_string(), (marked, Instant::now() + KNOWN_FOR));
  }
}

/// 410: an app takes 404 for an older server and 409 for a change by another
/// device.
pub const GONE: u16 = 410;

fn gone() -> ApiError {
  ApiError::Http {
    status: GONE,
    body: json!({
      "code": "PROFILE_DELETED",
      "message": "This profile was deleted from the sync server. Turn its sync off and on to store it again",
    }),
  }
}

/// How many objects went.
#[derive(Debug, Default, PartialEq)]
struct Removed {
  live: usize,
  restore_points: usize,
}

#[derive(Debug, Default, PartialEq)]
pub struct PassReport {
  pub records: usize,
  /// Objects that were there again.
  pub removed: usize,
  pub failed: usize,
}

impl SyncService {
  async fn is_deleted(&self, root: &ProfileRoot) -> Result<bool, StoreError> {
    let mark = root.mark();
    let seen = match self.marks.known(&mark) {
      Ok(marked) => return Ok(marked),
      Err(seen) => seen,
    };
    let marked = match self.store.head_object(&mark).await {
      Ok(_) => true,
      Err(StoreError::NotFound) => false,
      Err(e) => return Err(e),
    };
    self.marks.learn(&mark, marked, seen);
    Ok(marked)
  }

  async fn deleted_among<'a>(
    &self,
    keys: impl IntoIterator<Item = &'a str>,
  ) -> Result<Vec<ProfileRoot>, StoreError> {
    let roots: HashSet<ProfileRoot> = keys.into_iter().filter_map(ProfileRoot::of_key).collect();
    let mut deleted = Vec::new();
    for root in roots {
      if self.is_deleted(&root).await? {
        deleted.push(root);
      }
    }
    Ok(deleted)
  }

  /// Refuses a write of these scoped keys when one is a deleted profile's.
  pub(crate) async fn refuse_deleted<'a>(
    &self,
    keys: impl IntoIterator<Item = &'a str>,
  ) -> Result<(), ApiError> {
    match self.deleted_among(keys).await.map_err(store_error)? {
      deleted if deleted.is_empty() => Ok(()),
      _ => Err(gone()),
    }
  }

  /// After a write of these scoped keys: takes it back when the profile was
  /// deleted meanwhile. A deletion writes its mark before it lists what to
  /// remove, so either it finds the write or the write finds the mark.
  pub(crate) async fn keep_deleted<'a>(
    &self,
    keys: impl IntoIterator<Item = &'a str>,
  ) -> Result<(), ApiError> {
    let deleted = self.deleted_among(keys).await.map_err(store_error)?;
    for root in &deleted {
      self.clear_deleted(root).await?;
    }
    if deleted.is_empty() {
      Ok(())
    } else {
      Err(gone())
    }
  }

  /// Marks a profile as deleted and removes its files and restore points.
  pub(super) async fn delete_profile(
    &self,
    ctx: &UserContext,
    root: &ProfileRoot,
    prefix: Field<'_>,
    deleted_at: Field<'_>,
  ) -> Result<Value, ApiError> {
    let mark = root.mark();
    let lock = self.marks.locks.lock_for(&mark);
    let _held = lock.lock().await;
    // The app deletes under the team's root too, whichever holds the profile.
    if !root.team.is_empty() && !self.any_under(&root.live()).await? {
      return Ok(json!({ "deletedCount": 0, "tombstoneCreated": false }));
    }
    let mut record = Map::new();
    if let Field::Value(value) = prefix {
      record.insert("prefix".to_string(), value.clone());
    }
    record.insert("deleted_at".to_string(), or_now(deleted_at));
    let mut written = self.index.writes();
    written.add(&mark);
    self.marks.set(&mark, true);
    let marked = self
      .store
      .put_object(
        &mark,
        Value::Object(record).to_string().into_bytes(),
        "application/json",
        &[],
      )
      .await;
    if let Err(e) = marked {
      self.marks.forget(&mark);
      return Err(store_error(e));
    }
    // Again: a request may have looked while the mark was on its way.
    self.marks.set(&mark, true);
    if let Err(e) = self
      .clear_again_later(json!({ "mark": mark }), time::now_ms())
      .await
    {
      log::warn(
        CONTEXT,
        &format!("Late uploads of a deleted profile not watched err=\"{e}\""),
      );
    }
    let removed = self.remove_profile(root).await?;
    if ctx.mode == Mode::Cloud {
      self.report_profile_usage_async(ctx);
    }
    written.record().await;
    Ok(json!({ "deletedCount": removed.live, "tombstoneCreated": true }))
  }

  /// Removes a mark: the app stores the profile again.
  pub(super) async fn unmark(&self, root: &ProfileRoot) -> Result<(), ApiError> {
    let mark = root.mark();
    let lock = self.marks.locks.lock_for(&mark);
    let _held = lock.lock().await;
    let removed = self.store.delete_object(&mark).await;
    match removed {
      Ok(_) => self.marks.set(&mark, false),
      Err(_) => self.marks.forget(&mark),
    }
    removed.map(|_| ()).map_err(store_error)
  }

  async fn any_under(&self, prefix: &str) -> Result<bool, ApiError> {
    let page = self
      .store
      .list_objects_v2(&ListInput {
        prefix: Some(prefix.to_string()),
        max_keys: Some("1".to_string()),
        ..ListInput::default()
      })
      .await
      .map_err(store_error)?;
    Ok(!page.contents.is_empty())
  }

  async fn remove_profile(&self, root: &ProfileRoot) -> Result<Removed, ApiError> {
    let mut removed = Removed::default();
    let mut written = self.index.writes();
    for (prefix, count) in [
      (root.live(), &mut removed.live),
      (root.restore_points(), &mut removed.restore_points),
    ] {
      let keys: Vec<String> = self
        .list_all(&prefix)
        .await?
        .into_iter()
        .map(|(key, _)| key)
        .collect();
      for key in &keys {
        written.add(key);
      }
      self.delete_all(&keys).await?;
      *count = keys.len();
    }
    written.record().await;
    Ok(removed)
  }

  /// Removes what is under a profile that is still deleted.
  async fn clear_deleted(&self, root: &ProfileRoot) -> Result<Removed, ApiError> {
    let mark = root.mark();
    let lock = self.marks.locks.lock_for(&mark);
    let _held = lock.lock().await;
    match self.store.head_object(&mark).await {
      Ok(_) => {}
      Err(StoreError::NotFound) => {
        self.marks.set(&mark, false);
        return Ok(Removed::default());
      }
      Err(e) => return Err(store_error(e)),
    }
    let removed = self.remove_profile(root).await?;
    if removed != Removed::default() {
      log::warn(
        CONTEXT,
        &format!(
          "Files of a deleted profile removed profile={} files={} restore_point_files={}",
          root.id, removed.live, removed.restore_points
        ),
      );
    }
    Ok(removed)
  }

  /// Removes everything an account stored. Its id never comes back.
  pub async fn delete_account(&self, user_id: &str) -> Result<Value, ApiError> {
    let space = format!("users/{user_id}/");
    // A device that is still signed in may write for some minutes.
    self
      .clear_again_later(json!({ "space": space }), time::now_ms())
      .await
      .map_err(store_error)?;
    let removed = self.remove_space(&space).await?;
    log::log(CONTEXT, &format!("Account removed objects={removed}"));
    Ok(json!({ "deletedObjects": removed }))
  }

  async fn remove_space(&self, space: &str) -> Result<usize, ApiError> {
    if !is_account_space(space) {
      return Err(ApiError::Internal(
        "Not the namespace of one account".to_string(),
      ));
    }
    let mut removed = 0;
    for prefix in [space.to_string(), format!("{LEASE_ROOT}{space}")] {
      let keys: Vec<String> = self
        .list_all(&prefix)
        .await?
        .into_iter()
        .map(|(key, _)| key)
        .collect();
      self.delete_all(&keys).await?;
      removed += keys.len();
    }
    self.index.forget(space);
    Ok(removed)
  }

  /// Notes in the bucket what to clear again, so a restart keeps it.
  async fn clear_again_later(&self, what: Value, now_ms: i64) -> Result<(), StoreError> {
    for after in AFTER_MS {
      let record = format!(
        "{DUE}{:013}-{}",
        now_ms + after,
        uuid::Uuid::new_v4().simple()
      );
      self
        .store
        .put_object(
          &record,
          what.to_string().into_bytes(),
          "application/json",
          &[],
        )
        .await?;
    }
    Ok(())
  }

  /// The records that are due. Their names sort by time.
  async fn due_records(&self, now_ms: i64) -> Result<Vec<String>, StoreError> {
    let mut due = Vec::new();
    let mut token = None;
    loop {
      let page = self
        .store
        .list_objects_v2(&ListInput {
          prefix: Some(DUE.to_string()),
          continuation_token: token,
          ..ListInput::default()
        })
        .await?;
      for object in page.contents {
        if due_at(&object.key).is_some_and(|at| at > now_ms) {
          return Ok(due);
        }
        due.push(object.key);
      }
      token = page.next_continuation_token;
      if token.is_none() {
        return Ok(due);
      }
    }
  }

  /// Clears again what is due.
  pub async fn clear_due(&self, now_ms: i64) -> Result<PassReport, StoreError> {
    let records = self.due_records(now_ms).await?;
    let outcomes: Vec<Result<usize, ApiError>> = futures_util::stream::iter(records)
      .map(|record| async move { self.clear_record(&record).await })
      .buffer_unordered(CONCURRENCY)
      .collect()
      .await;
    let mut report = PassReport::default();
    for outcome in outcomes {
      report.records += 1;
      match outcome {
        Ok(removed) => report.removed += removed,
        Err(_) => report.failed += 1,
      }
    }
    Ok(report)
  }

  async fn clear_record(&self, record: &str) -> Result<usize, ApiError> {
    let text = match self.store.get_object_text(record).await {
      Ok(text) => text,
      Err(StoreError::NotFound) => return Ok(0),
      Err(e) => return Err(store_error(e)),
    };
    let what: Value = serde_json::from_str(&text).unwrap_or_default();
    let removed = if let Some(space) = what["space"].as_str() {
      self.remove_space(space).await?
    } else if let Some(root) = what["mark"].as_str().and_then(ProfileRoot::of_mark) {
      let removed = self.clear_deleted(&root).await?;
      removed.live + removed.restore_points
    } else {
      log::warn(CONTEXT, &format!("Record names nothing key={record}"));
      0
    };
    purge(self.store.as_ref(), record)
      .await
      .map_err(store_error)?;
    Ok(removed)
  }
}

/// `users/<id>/`: never a shorter prefix, which would name every account.
fn is_account_space(space: &str) -> bool {
  space
    .strip_prefix("users/")
    .and_then(|rest| rest.strip_suffix('/'))
    .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

fn due_at(record: &str) -> Option<i64> {
  record.strip_prefix(DUE)?.split('-').next()?.parse().ok()
}

/// Clears what is due for as long as the server runs.
pub fn spawn(sync: Arc<SyncService>) {
  tokio::spawn(async move {
    let mut failing = false;
    loop {
      tokio::time::sleep(PASS_EVERY).await;
      let failure = match sync.clear_due(time::now_ms()).await {
        Ok(report) if report.failed == 0 => None,
        Ok(report) => Some(format!(
          "failed={} records={}",
          report.failed, report.records
        )),
        Err(e) => Some(format!("err=\"{e}\"")),
      };
      match &failure {
        Some(why) if !failing => log::warn(
          CONTEXT,
          &format!("Deleted profiles not checked for late uploads {why}"),
        ),
        None if failing => log::log(CONTEXT, "Deleted profiles checked again"),
        _ => {}
      }
      failing = failure.is_some();
    }
  });
}

#[cfg(test)]
#[path = "deleted_tests.rs"]
mod tests;
