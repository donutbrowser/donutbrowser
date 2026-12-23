//! `POST /v1/objects/publish-profile`: switches a profile to a new set of
//! files with one write. A device uploads the files and their manifest under
//! names nobody reads yet, then asks for the switch.

use std::sync::Arc;

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::{PROFILE_ROOT, SyncService, store_error};
use crate::auth::{Mode, UserContext};
use crate::error::ApiError;
use crate::index::same_etag;
use crate::jsval::{Body, Field, field_of};
use crate::log;
use crate::store::{CopySpec, HeadOutput, StoreError};
use crate::time;

const CONTEXT: &str = "Publish";
const MAX_COPIES: usize = 20_000;
const MAX_DELETES: usize = 20_000;
/// Copies at a time for one profile, and for all of them.
const CONCURRENCY: usize = 16;
static COPIES: Semaphore = Semaphore::const_new(128);
const DELETES_PER_CALL: usize = 1000;

/// What to switch to, with scoped keys.
struct Publish {
  manifest: String,
  manifest_object: String,
  content_type: Option<String>,
  /// The ETag the manifest must have; `Some(None)`: there must be none.
  expected: Option<Option<String>>,
  copies: Vec<(String, String)>,
  deletes: Vec<String>,
}

fn invalid(message: &str) -> ApiError {
  ApiError::bad_request(message)
}

/// A file of the profile: below `files/`, by plain path parts.
fn file_path(path: Field<'_>) -> Result<&str, ApiError> {
  path
    .as_str()
    .filter(|path| {
      path.starts_with("files/")
        && path
          .split('/')
          .all(|part| !part.is_empty() && part != "." && part != "..")
    })
    .ok_or_else(|| invalid("a path must be below files/, without empty, . or .. parts"))
}

fn list<'a>(body: &'a Body, name: &str, max: usize) -> Result<&'a [Value], ApiError> {
  match body.optional_field(name) {
    field if field.is_nullish() => Ok(&[]),
    field => field
      .as_array()
      .filter(|items| items.len() <= max)
      .map(Vec::as_slice)
      .ok_or_else(|| invalid(&format!("{name} must be an array of at most {max} entries"))),
  }
}

impl Publish {
  /// `root` is the scoped profile root.
  fn parse(body: &Body, root: &str) -> Result<Self, ApiError> {
    let scoped = |path| Ok::<_, ApiError>(format!("{root}{}", file_path(path)?));
    let expected = match body.optional_field("expected") {
      Field::Undefined => None,
      Field::Value(Value::Null) => Some(None),
      Field::Value(Value::String(etag)) => Some(Some(etag.clone())),
      _ => return Err(invalid("expected must be an ETag or null")),
    };
    Ok(Self {
      manifest: format!("{root}manifest.json"),
      manifest_object: scoped(body.optional_field("manifestObject"))?,
      content_type: body
        .optional_field("contentType")
        .as_str()
        .map(str::to_string),
      expected,
      copies: list(body, "copies", MAX_COPIES)?
        .iter()
        .map(|copy| {
          Ok((
            scoped(field_of(copy, "from"))?,
            scoped(field_of(copy, "to"))?,
          ))
        })
        .collect::<Result<_, ApiError>>()?,
      deletes: list(body, "deletes", MAX_DELETES)?
        .iter()
        .map(|path| scoped(Field::Value(path)))
        .collect::<Result<_, ApiError>>()?,
    })
  }

  fn written(&self) -> impl Iterator<Item = &String> {
    [&self.manifest, &self.manifest_object]
      .into_iter()
      .chain(self.copies.iter().flat_map(|(from, to)| [from, to]))
      .chain(&self.deletes)
  }
}

impl SyncService {
  pub async fn publish_profile(
    self: &Arc<Self>,
    body: &Body,
    ctx: &UserContext,
  ) -> Result<Value, ApiError> {
    let root = body
      .optional_field("profileRoot")
      .as_str()
      .filter(|root| {
        PROFILE_ROOT.is_match(root) && !root.split('/').any(|part| part == "." || part == "..")
      })
      .ok_or_else(|| invalid("profileRoot must be profiles/<id>/"))?;
    let publish = Publish::parse(body, &self.scope_str(ctx, root))?;
    for key in publish.written() {
      self.validate_write_access(ctx, Some(key))?;
    }
    self
      .assert_group_write(ctx, Some(&publish.manifest), None)
      .await?;
    self
      .check_profile_limit(ctx, &[Some(publish.manifest.clone())])
      .await?;
    // Goes on when the client leaves: after the switch the copies have to
    // follow.
    let (sync, ctx) = (self.clone(), ctx.clone());
    tokio::spawn(async move { sync.publish(&ctx, publish).await })
      .await
      .map_err(|e| ApiError::Internal(e.to_string()))?
  }

  async fn head_or_none(&self, key: &str) -> Result<Option<HeadOutput>, ApiError> {
    match self.store.head_object(key).await {
      Ok(head) => Ok(Some(head)),
      Err(StoreError::NotFound) => Ok(None),
      Err(e) => Err(store_error(e)),
    }
  }

  async fn publish(&self, ctx: &UserContext, publish: Publish) -> Result<Value, ApiError> {
    let lock = self.publish_locks.lock_for(&publish.manifest);
    let _held = lock.lock().await;

    if let Some(expected) = &publish.expected {
      let current = self.head_or_none(&publish.manifest).await?;
      let as_expected = match (&current, expected) {
        (None, None) => true,
        (Some(head), Some(expected)) => same_etag(head.etag.as_deref(), Some(expected)),
        _ => false,
      };
      if !as_expected {
        return Err(ApiError::Http {
          status: 409,
          body: json!({
            "code": "MANIFEST_CHANGED",
            "etag": current.and_then(|head| head.etag),
          }),
        });
      }
    }

    let mut written = self.index.writes();
    written.add(&publish.manifest);
    self.switch_manifest(&publish).await?;
    // The switch is made: nothing from here on fails the request.
    let head = self.head_or_none(&publish.manifest).await.ok().flatten();

    let total = publish.copies.len();
    let copied = futures_util::stream::iter(publish.copies)
      .map(|(from, to)| async move {
        let _permit = COPIES.acquire().await;
        self.store.copy_object(&from, &to).await
      })
      .buffer_unordered(CONCURRENCY)
      .fold((0usize, None), |(copied, error), outcome| async move {
        match outcome {
          Ok(()) => (copied + 1, error),
          Err(e) => (copied, Some(e)),
        }
      });
    let (copied, mut error) = copied.await;
    let mut failed = total - copied;
    // Older apps read `files/{path}`, so other devices hear of the manifest
    // once the copies are there.
    written.record().await;

    let mut deletes = publish.deletes;
    deletes.push(publish.manifest_object);
    for chunk in deletes.chunks(DELETES_PER_CALL) {
      if let Err(e) = self.store.delete_objects(chunk).await {
        failed += chunk.len();
        error = Some(e);
      }
    }
    if let Some(error) = error {
      log::warn(
        CONTEXT,
        &format!("Profile files not all in place failed={failed} err=\"{error}\""),
      );
    }
    if ctx.mode == Mode::Cloud {
      self.report_profile_usage_async(ctx);
    }
    let (etag, last_modified) = head.map_or((None, None), |h| (h.etag, h.last_modified_ms));
    Ok(json!({
      "etag": etag,
      "lastModified": last_modified.map(time::iso_from_ms),
      "copied": copied,
      "failed": failed,
    }))
  }

  /// Copies the new manifest over the profile's, with its own metadata.
  async fn switch_manifest(&self, publish: &Publish) -> Result<(), ApiError> {
    let Some(source) = self.head_or_none(&publish.manifest_object).await? else {
      // Not a 404: an app takes that for a server without this route.
      return Err(ApiError::bad_request_body(
        json!({ "code": "MANIFEST_OBJECT_MISSING" }),
      ));
    };
    let content_type = publish
      .content_type
      .as_deref()
      .or(source.content_type.as_deref());
    self
      .store
      .copy_object_with(
        &publish.manifest_object,
        &publish.manifest,
        CopySpec {
          source_version: None,
          if_match: source.etag.as_deref(),
          replace: Some((content_type, &source.metadata)),
        },
      )
      .await
      .map(|_| ())
      .map_err(store_error)
  }
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;
