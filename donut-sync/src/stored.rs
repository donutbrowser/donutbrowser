//! `POST /v1/internal/stored-profiles`: how much an account's profiles store.
//!
//! The index knows which profiles there are and when one changed, never the
//! size of its files, and the manifest that lists them can be sealed with a
//! key of the user. So a profile's own objects are listed, and only when its
//! manifest is another one than the caller saw last.

use std::collections::HashMap;

use futures_util::{StreamExt, TryStreamExt};
use serde_json::{Value, json};

use super::{SyncService, store_error};
use crate::error::ApiError;
use crate::jsval::{Body, Field, field_of};

/// Profiles measured at a time.
const CONCURRENCY: usize = 8;
const MAX_KNOWN: usize = 100_000;
/// Files stored under the name of their content. Each has a copy at its path.
const BY_CONTENT: &str = "files/.objects/";

/// The bytes of a profile and its restore points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Size {
  /// Each file once.
  bytes: u64,
  /// Everything that is stored.
  stored: u64,
}

impl Size {
  fn add(&mut self, relative: &str, size: u64) {
    self.stored += size;
    if !relative.starts_with(BY_CONTENT) {
      self.bytes += size;
    }
  }
}

/// Whether the caller wants sizes. Without them the answer costs no listing.
pub fn wants_sizes(body: &Body) -> bool {
  !matches!(
    body.optional_field("sizes"),
    Field::Value(Value::Bool(false))
  )
}

/// The manifests the caller measured before: each profile's ETag.
pub fn known_manifests(body: &Body) -> Result<HashMap<String, String>, ApiError> {
  let known = body.optional_field("known");
  if known.is_nullish() {
    return Ok(HashMap::new());
  }
  known
    .as_array()
    .filter(|items| items.len() <= MAX_KNOWN)
    .and_then(|items| {
      items
        .iter()
        .map(|item| {
          let id = field_of(item, "id").as_str()?.to_string();
          let etag = field_of(item, "etag").as_str()?.to_string();
          Some((id, etag))
        })
        .collect()
    })
    .ok_or_else(|| ApiError::bad_request("known must be a list of profiles with their etag"))
}

impl SyncService {
  /// The profiles of `users/<user_id>/`, with their sizes when `known` is
  /// given. One whose manifest is the known one comes without a size: it did
  /// not change.
  pub async fn stored_profiles(
    &self,
    user_id: &str,
    known: Option<&HashMap<String, String>>,
  ) -> Result<Value, ApiError> {
    let prefix = format!("users/{user_id}/");
    let space = self.index.space(&prefix).await.map_err(store_error)?;
    let prefix = prefix.as_str();
    let profiles: Vec<Value> = futures_util::stream::iter(space.manifests())
      .map(|(id, etag)| async move {
        let changed = known.is_some_and(|known| etag.is_none() || known.get(&id) != etag.as_ref());
        if !changed {
          return Ok(json!({ "id": id, "etag": etag }));
        }
        let size = self.profile_size(prefix, &id).await?;
        Ok::<_, ApiError>(json!({
          "id": id,
          "etag": etag,
          "bytes": size.bytes,
          "storedBytes": size.stored,
        }))
      })
      .buffered(CONCURRENCY)
      .try_collect()
      .await?;
    Ok(json!({ "profiles": profiles }))
  }

  async fn profile_size(&self, prefix: &str, id: &str) -> Result<Size, ApiError> {
    let mut size = Size::default();
    let live = format!("{prefix}profiles/{id}/");
    for (key, bytes) in self.list_all(&live).await? {
      size.add(&key[live.len()..], bytes);
    }
    let restore_points = format!("{prefix}snapshots/profiles/{id}/");
    for (key, bytes) in self.list_all(&restore_points).await? {
      let relative = &key[restore_points.len()..];
      // Below the id of the restore point the names are those of a profile.
      size.add(relative.split_once('/').map_or(relative, |(_, r)| r), bytes);
    }
    Ok(size)
  }
}

#[cfg(test)]
#[path = "stored_tests.rs"]
mod tests;
