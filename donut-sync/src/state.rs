//! What a caller's namespace holds and what changed in it: the answer of
//! `/v1/objects/state` and the events of `/v1/objects/subscribe`.

use std::sync::Arc;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::{SyncService, store_error};
use crate::auth::UserContext;
use crate::error::ApiError;
use crate::index::{Change, Changes, Space};
use crate::jsval::Body;
use crate::time;

/// The caller's part of a cursor. A limited member sees a part of the
/// namespace, so a cursor from before the limits changed is unknown.
fn view(ctx: &UserContext) -> String {
  let mark = |of: String| format!("-{}", hex::encode(&Sha256::digest(of.as_bytes())[..4]));
  let groups = ctx.group_ids.clone().map(|mut groups| {
    groups.sort();
    mark(groups.join(","))
  });
  let rules = ctx.rules.as_ref().map(|rules| mark(format!("{rules:?}")));
  format!(
    "{}{}",
    groups.unwrap_or_default(),
    rules.unwrap_or_default()
  )
}

/// The cursor after change `seq`.
pub fn cursor(ctx: &UserContext, instance: &str, seq: u64) -> String {
  format!("{instance}{}.{seq}", view(ctx))
}

/// What changed after the caller's cursor; `None` when it is not known.
pub fn resume(space: &Space, ctx: &UserContext, cursor: &str) -> Option<Changes> {
  let (instance, seq) = cursor.rsplit_once('.')?;
  space.since(instance.strip_suffix(&view(ctx))?, seq.parse().ok()?)
}

/// What the index knows of a stored object, for both answers.
fn describe(out: &mut Map<String, Value>, change: &Change) {
  out.insert("key".to_string(), json!(*change.key));
  let Some(entry) = &change.entry else {
    return;
  };
  let last_modified = entry
    .last_modified_ms
    .map(time::iso_from_ms)
    .unwrap_or_default();
  out.insert("lastModified".to_string(), Value::String(last_modified));
  out.insert("size".to_string(), json!(entry.size));
  if let Some(etag) = &entry.etag {
    out.insert("etag".to_string(), json!(etag));
  }
  if let Some(updated_at) = entry.updated_at {
    out.insert("updatedAt".to_string(), json!(updated_at));
  }
  if let Some(group) = &entry.group_id {
    out.insert("groupId".to_string(), json!(group));
  }
}

/// `{"type":"change",...}` or `{"type":"delete","key"}`.
pub fn event(change: &Change) -> Value {
  let kind = match change.entry {
    Some(_) => "change",
    None => "delete",
  };
  let mut out = Map::new();
  out.insert("type".to_string(), json!(kind));
  describe(&mut out, change);
  Value::Object(out)
}

impl SyncService {
  /// `changes` without the ones a limited member may not see.
  pub(crate) async fn visible(
    &self,
    ctx: &UserContext,
    changes: Vec<Change>,
  ) -> Result<Vec<Change>, ApiError> {
    self
      .reachable_only(ctx, changes, |change| {
        format!("{}{}", ctx.prefix, change.key)
      })
      .await
  }

  pub async fn state(self: &Arc<Self>, body: &Body, ctx: &UserContext) -> Result<Value, ApiError> {
    let space = self.index.space(&ctx.prefix).await.map_err(store_error)?;
    let known = body
      .optional_field("since")
      .as_str()
      .and_then(|cursor| resume(&space, ctx, cursor));
    let full = known.is_none();
    let changes = known.unwrap_or_else(|| space.all());
    let (mut objects, mut deleted) = (Vec::new(), Vec::new());
    for change in self.visible(ctx, changes.items).await? {
      if change.entry.is_none() {
        deleted.push(json!(*change.key));
        continue;
      }
      let mut object = Map::new();
      describe(&mut object, &change);
      objects.push(Value::Object(object));
    }
    Ok(json!({
      "cursor": cursor(ctx, &changes.instance, changes.seq),
      "full": full,
      "objects": objects,
      "deleted": deleted,
    }))
  }
}
