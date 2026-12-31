//! Whether an account may store one more profile. A profile that is stored
//! already never asks: its sync goes on whatever the backend says.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::json;

use super::{SyncService, store_error};
use crate::auth::{Mode, UserContext};
use crate::backend::Admission;
use crate::error::ApiError;
use crate::log;

const CONTEXT: &str = "Admission";
/// How long an admitted profile is let in without another question. By then
/// it is stored and in the index.
const TTL: Duration = Duration::from_secs(60 * 60);
const KEPT: usize = 100_000;

/// The profiles that were let in and may not be stored yet, by the root of
/// their namespace and their id.
#[derive(Default)]
pub struct Admitted(Mutex<HashMap<String, Instant>>);

impl Admitted {
  fn has(&self, prefix: &str, id: &str) -> bool {
    let known = self.0.lock().unwrap();
    known
      .get(&format!("{prefix}{id}"))
      .is_some_and(|expires| *expires > Instant::now())
  }

  fn add(&self, prefix: &str, ids: &[String]) {
    let mut known = self.0.lock().unwrap();
    if known.len() + ids.len() > KEPT {
      let now = Instant::now();
      known.retain(|_, expires| *expires > now);
      if known.len() + ids.len() > KEPT {
        known.clear();
      }
    }
    let expires = Instant::now() + TTL;
    known.extend(ids.iter().map(|id| (format!("{prefix}{id}"), expires)));
  }
}

fn unavailable() -> ApiError {
  ApiError::Http {
    status: 503,
    body: json!({
      "code": "CLOUD_PROFILES_UNAVAILABLE",
      "message": "The Donut account service could not be reached. Try again.",
    }),
  }
}

impl SyncService {
  /// Asks the backend about the profiles in `written` that are not stored
  /// yet, and refuses the write when it does.
  pub(super) async fn admit_new_profiles(
    &self,
    ctx: &UserContext,
    written: &HashSet<String>,
  ) -> Result<(), ApiError> {
    let (Mode::Cloud, Some(backend), Some(user)) = (ctx.mode, &self.backend, ctx.sub.as_deref())
    else {
      return Ok(());
    };
    let Some(account) = ctx
      .prefix
      .strip_prefix("users/")
      .and_then(|rest| rest.strip_suffix('/'))
    else {
      return Ok(());
    };
    if written.iter().all(|id| self.admitted.has(&ctx.prefix, id)) {
      return Ok(());
    }
    // The first sync of a profile writes it with many requests at once: one of
    // them asks, the others wait for its answer.
    let lock = self.admissions.lock_for(&ctx.prefix);
    let _held = lock.lock().await;
    let space = self.index.space(&ctx.prefix).await.map_err(store_error)?;
    let mut new: Vec<String> = written
      .iter()
      .filter(|id| !self.admitted.has(&ctx.prefix, id) && !space.has_profile(id))
      .cloned()
      .collect();
    if new.is_empty() {
      return Ok(());
    }
    new.sort();
    match backend.admit_profiles(account, user, &new).await {
      Ok(Admission::Granted) => {
        self.admitted.add(&ctx.prefix, &new);
        Ok(())
      }
      Ok(Admission::Refused { status, body }) => Err(ApiError::Http { status, body }),
      Err(e) => {
        log::warn(
          CONTEXT,
          &format!("New profiles not checked count={} err=\"{e}\"", new.len()),
        );
        Err(unavailable())
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_admitted_profile_belongs_to_one_namespace() {
    let admitted = Admitted::default();
    admitted.add("users/a/", &["p1".to_string()]);
    assert!(admitted.has("users/a/", "p1"));
    assert!(!admitted.has("users/a/", "p2"));
    assert!(!admitted.has("users/b/", "p1"));
  }

  #[test]
  fn the_list_of_admitted_profiles_does_not_grow_without_end() {
    let admitted = Admitted::default();
    for round in 0..3 {
      let ids: Vec<String> = (0..KEPT / 2 + 1).map(|i| format!("{round}-{i}")).collect();
      admitted.add("users/a/", &ids);
      assert!(admitted.has("users/a/", &format!("{round}-0")));
      assert!(admitted.0.lock().unwrap().len() <= KEPT);
    }
  }
}
