//! The object routes: presigned transfers, listing, deletes, restore points
//! and the team rules that guard them.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::try_join_all;
use futures_util::{StreamExt, TryStreamExt};
use regex_lite::Regex;
use serde_json::{Map, Value, json};

use crate::auth::{Mode, TeamRole, UserContext, group_id_valid};
use crate::backend::Backend;
use crate::coalesce::Coalescer;
use crate::error::ApiError;
use crate::group_cache::GroupCache;
use crate::index::Index;
use crate::jsval::{Body, Field};
use crate::log;
use crate::profile_root::ProfileRoot;
use crate::s3::Presigner;
use crate::slots::Slots;
use crate::store::{HeadOutput, ListInput, Store, StoreError};
use crate::time;
use crate::transfer::TransferSigner;

use access::Change;

#[path = "access.rs"]
pub mod access;
#[path = "admission.rs"]
mod admission;
#[path = "batches.rs"]
pub mod batches;
#[path = "deleted.rs"]
pub mod deleted;
#[path = "locks.rs"]
pub mod locks;
#[path = "publish.rs"]
pub mod publish;
#[path = "state.rs"]
pub mod state;
#[path = "stored.rs"]
pub mod stored;

const CONTEXT: &str = "SyncService";

/// A marker object older versions of this server wrote under each scope.
/// Buckets still have it; listings never return it.
pub const MANIFEST_KEY: &str = ".donut-sync-manifest";

/// Max presigned-URL lifetime, whatever a client asks for.
const MAX_PRESIGN_EXPIRES_IN: f64 = 3600.0;
/// Upper bound on a presign batch (each item is a signing operation).
const MAX_BATCH_ITEMS: usize = 1000;
/// How many restore points of each kind a profile keeps.
pub const SNAPSHOTS_PER_KIND: usize = 3;
/// Objects copied at a time.
const COPY_CONCURRENCY: usize = 32;
/// Profiles the cleanup removes at a time.
const REMOVALS_AT_ONCE: usize = 8;
/// After this, a restore point without its record is one that stopped halfway.
const SNAPSHOT_UNFINISHED_MS: i64 = 24 * 60 * 60 * 1000;
/// Accounts whose stored profiles are remembered.
const STORED_PROFILES_MAX: usize = 10_000;
/// How long the requests of one sync are waited for before their account's
/// profiles are counted.
const USAGE_PAUSE: Duration = Duration::from_secs(5);
/// How long an account's stored profiles are trusted to still be there.
const STORED_PROFILES_TTL: Duration = Duration::from_secs(60);

/// A profile's objects, relative to the namespace: its root and its id. A
/// restore point (`snapshots/<root>`) belongs to the profile it copies.
static PROFILE_KEY: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"^(?:snapshots/)?((?:teams/[^/]+/)?profiles/([^/]+)/)").unwrap());
/// A profile root as the restore-point routes take it.
static PROFILE_ROOT: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"^(?:teams/[^/]+/)?profiles/[^/]+/$").unwrap());
/// A restore point's id: its UTC time, then a short random part.
static SNAPSHOT_ID: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"^[0-9]{8}T[0-9]{6}Z-[0-9a-f]{4}$").unwrap());
/// A team's part of the namespace.
static TEAM_SCOPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^teams/[^/]+/").unwrap());
/// A group's config object, relative to the namespace.
static GROUP_KEY: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"^(?:teams/[^/]+/)?groups/([^/]+)\.json$").unwrap());
/// What a launcher's session may write, relative to the team namespace.
static LAUNCHER_WRITABLE: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new("^(teams/[^/]+/)?profiles/[^/]+/(files/[^\n\r\u{2028}\u{2029}]+|manifest\\.json)$")
    .unwrap()
});
/// A key inside a profile that counts against the plan, relative to the namespace.
static COUNTED_PROFILE_KEY: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"^profiles/([^/]+)/").unwrap());

/// A client-supplied `expiresIn`, clamped to a sane positive range.
fn clamp_expires_in(requested: Field) -> f64 {
  let value = requested.as_number().filter(|v| *v > 0.0).unwrap_or(3600.0);
  value.min(MAX_PRESIGN_EXPIRES_IN)
}

/// When a URL issued at `now` for `expires_in` seconds stops working, as
/// `expiresAt` reports it.
fn expires_ms(now: i64, expires_in: f64) -> i64 {
  (now as f64 + expires_in * 1000.0).trunc() as i64
}

/// `new Date(ms).toISOString()` for a fractional millisecond time.
fn iso_at(ms: f64) -> String {
  time::iso_from_ms(ms.trunc() as i64)
}

/// Only these metadata keys mean anything to sync: `updated-at` for
/// last-write-wins, `group-id` for team access by group. Anything else would
/// let a client sign arbitrary `x-amz-meta-*` values.
fn sanitize_metadata(metadata: Field) -> Option<Vec<(String, String)>> {
  if !metadata.truthy() {
    return None;
  }
  let map = metadata.as_object()?;
  let mut out = Vec::new();
  if let Some(Value::String(updated_at)) = map.get("updated-at") {
    out.push(("updated-at".to_string(), updated_at.clone()));
  }
  if let Some(Value::String(group)) = map.get("group-id")
    && group_id_valid(group)
  {
    out.push(("group-id".to_string(), group.clone()));
  }
  (!out.is_empty()).then_some(out)
}

fn metadata_json(metadata: &[(String, String)]) -> Value {
  Value::Object(
    metadata
      .iter()
      .map(|(k, v)| (k.clone(), Value::String(v.clone())))
      .collect(),
  )
}

fn store_error(error: StoreError) -> ApiError {
  ApiError::Internal(error.to_string())
}

/// A key the AWS SDK refused to build a request for (`undefined` or `null`).
fn require_key(key: &Option<String>) -> Result<&str, ApiError> {
  key
    .as_deref()
    .ok_or_else(|| ApiError::Internal("No value provided for input HTTP label: Key.".to_string()))
}

/// `value.startsWith(prefix)` on a field that must be a string. JavaScript
/// threw a `TypeError` on anything else.
fn field_starts_with(field: Field, prefix: &str) -> Result<bool, ApiError> {
  field
    .as_str()
    .map(|s| s.starts_with(prefix))
    .ok_or_else(|| {
      ApiError::Internal(format!(
        "Cannot read startsWith of {}",
        field.to_js_string()
      ))
    })
}

/// Whether keys under `relative` can be profile, restore-point or group
/// objects: a prefix of their roots, or a key inside one of them.
fn spans_group_data(relative: &str) -> bool {
  const ROOTS: [&str; 3] = ["profiles/", "groups/", "snapshots/"];
  let rest = match TEAM_SCOPE.find(relative) {
    Some(team) => &relative[team.end()..],
    None if "teams/".starts_with(relative) || relative.starts_with("teams/") => return true,
    None => relative,
  };
  ROOTS
    .iter()
    .any(|root| root.starts_with(rest) || rest.starts_with(root))
}

fn group_denied() -> ApiError {
  ApiError::forbidden_body(json!({
    "code": "TEAM_GROUP_ACCESS_DENIED",
    "message": "This member has no access to the group of this profile",
  }))
}

type ProfileIds = Arc<HashSet<String>>;

pub struct SyncService {
  store: Arc<dyn Store>,
  presigner: Presigner,
  transfer: Option<TransferSigner>,
  public_endpoint: String,
  public_endpoint_configured: bool,
  cloud: bool,
  backend: Option<Arc<Backend>>,
  groups: Arc<GroupCache>,
  index: Arc<Index>,
  /// Who may stream object bodies through this server.
  slots: Slots,
  batch_memory: batches::Memory,
  /// Each account's stored profile ids, as last listed.
  listed_profiles: Mutex<HashMap<String, (ProfileIds, Instant)>>,
  admitted: admission::Admitted,
  /// One question about an account's new profiles at a time.
  admissions: locks::ProfileLocks,
  usage_reports: Coalescer,
  lease_locks: locks::ProfileLocks,
  /// One checked write of a key at a time.
  write_locks: locks::ProfileLocks,
  marks: deleted::Marks,
  direct_uploads: Option<Arc<crate::sealer::DirectUploads>>,
}

pub struct SyncOptions {
  pub presigner: Presigner,
  /// Set when the store is sealed at rest: transfers go through this server.
  pub transfer: Option<TransferSigner>,
  pub public_endpoint: String,
  pub public_endpoint_configured: bool,
  /// `SYNC_JWT_PUBLIC_KEY` is set: Donut's own deployment.
  pub cloud: bool,
  pub backend: Option<Arc<Backend>>,
}

impl SyncService {
  pub fn new(store: Arc<dyn Store>, options: SyncOptions) -> Self {
    let direct_uploads = options
      .transfer
      .as_ref()
      .filter(|signer| !signer.keyring.unsealing())
      .map(|_| Arc::new(crate::sealer::DirectUploads::default()));
    let groups = Arc::new(GroupCache::default());
    Self {
      index: Arc::new(Index::new(store.clone(), groups.clone())),
      groups,
      slots: Slots::default(),
      batch_memory: batches::Memory::default(),
      store,
      presigner: options.presigner,
      transfer: options.transfer,
      public_endpoint: options.public_endpoint,
      public_endpoint_configured: options.public_endpoint_configured,
      cloud: options.cloud,
      backend: options.backend,
      listed_profiles: Mutex::new(HashMap::new()),
      admitted: admission::Admitted::default(),
      admissions: locks::ProfileLocks::default(),
      usage_reports: Coalescer::new(USAGE_PAUSE),
      lease_locks: locks::ProfileLocks::default(),
      write_locks: locks::ProfileLocks::default(),
      marks: deleted::Marks::default(),
      direct_uploads,
    }
  }

  pub fn store(&self) -> &Arc<dyn Store> {
    &self.store
  }

  pub fn index(&self) -> &Arc<Index> {
    &self.index
  }

  pub(crate) fn slots(&self) -> &Slots {
    &self.slots
  }

  pub fn transfer(&self) -> Option<&TransferSigner> {
    self.transfer.as_ref()
  }

  /// `transfer` of a presign-upload answer when the store is sealed: the
  /// signed URL newer apps upload through, in parts. Older apps keep the
  /// direct storage URL, whose writes the sealer seals afterwards.
  fn transfer_json(
    &self,
    origin: &str,
    key: &str,
    expires_in: f64,
    metadata: &[(String, String)],
    now: i64,
  ) -> Option<Value> {
    let signer = self.transfer.as_ref()?;
    Some(json!({
      "url": signer.url(origin, "PUT", key, expires_ms(now, expires_in), metadata),
      "partSize": crate::transfer_parts::PART_SIZE,
    }))
  }

  /// Notes the keys handed direct storage URLs, so the sealer seals what
  /// older apps write there.
  fn note_direct_uploads(&self, keys: &[String], now: i64, expires_in: f64) {
    if let Some(direct) = &self.direct_uploads {
      direct.note(keys, expires_ms(now, expires_in));
    }
  }

  /// Set while sealing: the keys handed direct URLs, for the sealer.
  pub fn direct_uploads(&self) -> Option<&Arc<crate::sealer::DirectUploads>> {
    self.direct_uploads.as_ref()
  }

  fn get_url(&self, origin: &str, key: &str, expires_in: f64, now: i64) -> String {
    match &self.transfer {
      Some(signer) => signer.url(origin, "GET", key, expires_ms(now, expires_in), &[]),
      None => self.presigner.get_url(key, expires_in, now),
    }
  }

  // --- startup and probes ----------------------------------------------------

  pub async fn ensure_bucket_exists(&self) -> Result<(), String> {
    match self.store.head_bucket().await {
      Ok(()) => Ok(()),
      Err(StoreError::NotFound) => match self.store.create_bucket().await {
        Ok(()) => Ok(()),
        // The bucket exists and is ours.
        Err(e) if e.code() == Some("BucketAlreadyOwnedByYou") => Ok(()),
        Err(e) => Err(format!("Failed to create S3 bucket: {e}")),
      },
      Err(e) => Err(format!("S3 connection failed: {e}")),
    }
  }

  pub async fn check_s3_connectivity(&self) -> bool {
    self.store.head_bucket().await.is_ok()
  }

  /// The address clients are sent to for transfers, for `/readyz`. Withheld
  /// in cloud mode: `/readyz` is public, and a managed deployment should not
  /// publish its storage host.
  /// Withheld too when transfers come here: devices never reach storage.
  pub fn diagnostic_storage_endpoint(&self) -> Option<&str> {
    (!self.cloud).then_some(self.public_endpoint.as_str())
  }

  /// A single-label host (`minio`, `s3`) resolves only inside a container
  /// network, so every presigned URL built from it fails for the desktop
  /// client while the server's own S3 calls succeed. Say it once at boot.
  pub fn warn_if_presign_endpoint_is_server_only(&self) {
    let Ok(url) = url::Url::parse(&self.public_endpoint) else {
      return;
    };
    let host = url.host_str().unwrap_or("").to_string();
    let single_label = !host.contains('.') && !host.contains(':') && host != "localhost";
    if single_label {
      log::warn(
        CONTEXT,
        &format!(
          "Storage endpoint '{}' uses the container-only host '{host}'. Presigned URLs built from it cannot be reached by Donut Browser, so every transfer will fail while /health and /readyz stay green. Set S3_PUBLIC_ENDPOINT to an address your devices can reach (and publish that port).",
          self.public_endpoint
        ),
      );
      return;
    }
    // A dotted host proves nothing: unset, clients get whatever address this
    // server uses for storage itself. State that, and leave the judgement to
    // the operator.
    if !self.public_endpoint_configured {
      log::log(
        CONTEXT,
        &format!(
          "S3_PUBLIC_ENDPOINT is not set, so presigned URLs will name '{}', the address this server uses for storage itself. Transfers go straight from each device to that address, and this server cannot verify a device can reach it. If transfers fail while /health and /readyz stay green, set S3_PUBLIC_ENDPOINT to an address your devices can reach and publish that port.",
          self.public_endpoint
        ),
      );
    }
  }

  // --- scoping ---------------------------------------------------------------

  /// A client key in the caller's namespace. Self-hosted keys pass through;
  /// `None` is a key the SDK could not use (`undefined` or `null`).
  fn scope_key(&self, ctx: &UserContext, key: Field) -> Option<String> {
    match ctx.mode {
      Mode::SelfHosted => key.to_key(),
      _ => Some(format!("{}{}", ctx.prefix, key.to_js_string())),
    }
  }

  fn scope_str(&self, ctx: &UserContext, key: &str) -> String {
    match ctx.mode {
      Mode::SelfHosted => key.to_string(),
      _ => format!("{}{key}", ctx.prefix),
    }
  }

  fn validate_key_access(&self, ctx: &UserContext, key: Option<&str>) -> Result<(), ApiError> {
    if ctx.mode == Mode::SelfHosted || key.is_some_and(|k| k.starts_with(&ctx.prefix)) {
      return Ok(());
    }
    Err(ApiError::forbidden("Access denied to this key"))
  }

  /// A launcher may write only what a session changes: a profile's files and
  /// its manifest. Never its settings, the team's proxies or groups, and never
  /// a whole profile or a tombstone.
  fn validate_write_access(&self, ctx: &UserContext, key: Option<&str>) -> Result<(), ApiError> {
    self.validate_key_access(ctx, key)?;
    if ctx.team_role != Some(TeamRole::Launcher) {
      return Ok(());
    }
    if LAUNCHER_WRITABLE.is_match(self.relative(ctx, key.unwrap_or(""))) {
      return Ok(());
    }
    Err(ApiError::forbidden_body(json!({
      "code": "TEAM_ROLE_READ_ONLY",
      "message": "This team role can run profiles but not change them",
    })))
  }

  fn relative<'a>(&self, ctx: &UserContext, key: &'a str) -> &'a str {
    key.get(ctx.prefix.len()..).unwrap_or("")
  }

  // --- object routes ---------------------------------------------------------

  pub async fn stat(&self, body: &Body, ctx: &UserContext) -> Result<Value, ApiError> {
    let key = self.scope_key(ctx, body.field("key")?);
    self.validate_key_access(ctx, key.as_deref())?;
    self.assert_reachable(ctx, [key.as_deref()]).await?;
    match self.store.head_object(require_key(&key)?).await {
      Ok(head) => Ok(stat_json(&head)),
      Err(StoreError::NotFound) => Ok(json!({ "exists": false })),
      Err(e) => Err(store_error(e)),
    }
  }

  pub async fn presign_upload(
    &self,
    body: &Body,
    ctx: &UserContext,
    origin: &str,
  ) -> Result<Value, ApiError> {
    let raw_key = body.field("key")?;
    let key = self.scope_key(ctx, raw_key);
    self.validate_write_access(ctx, key.as_deref())?;
    let metadata = sanitize_metadata(body.field("metadata")?);
    self
      .assert_change(ctx, key.as_deref(), Change::Put(metadata.as_deref()))
      .await?;
    self.refuse_deleted(key.as_deref()).await?;
    self.check_profiles(ctx, std::slice::from_ref(&key)).await?;

    let expires_in = clamp_expires_in(body.field("expiresIn")?);
    let now = time::now_ms();
    let expires_at = iso_at(now as f64 + expires_in * 1000.0);
    let scoped = require_key(&key)?;
    let metadata_or_none = metadata.as_deref().unwrap_or(&[]);
    let url = self
      .presigner
      .put_url(scoped, expires_in, metadata_or_none, now);
    let transfer = self.transfer_json(origin, scoped, expires_in, metadata_or_none, now);
    self.note_direct_uploads(&[scoped.to_string()], now, expires_in);

    if ctx.mode == Mode::Cloud && field_starts_with(raw_key, "profiles/")? {
      self.report_profile_usage_async(ctx);
    }
    self.index.watch([scoped]);

    let mut out = Map::new();
    out.insert("url".to_string(), Value::String(url));
    out.insert("expiresAt".to_string(), Value::String(expires_at));
    if let Some(metadata) = &metadata {
      out.insert("metadata".to_string(), metadata_json(metadata));
    }
    if let Some(transfer) = transfer {
      out.insert("transfer".to_string(), transfer);
    }
    Ok(Value::Object(out))
  }

  pub async fn presign_download(
    &self,
    body: &Body,
    ctx: &UserContext,
    origin: &str,
  ) -> Result<Value, ApiError> {
    let key = self.scope_key(ctx, body.field("key")?);
    self.validate_key_access(ctx, key.as_deref())?;
    self.assert_reachable(ctx, [key.as_deref()]).await?;
    let expires_in = clamp_expires_in(body.field("expiresIn")?);
    let now = time::now_ms();
    let expires_at = iso_at(now as f64 + expires_in * 1000.0);
    let url = self.get_url(origin, require_key(&key)?, expires_in, now);
    Ok(json!({ "url": url, "expiresAt": expires_at }))
  }

  pub async fn delete(&self, body: &Body, ctx: &UserContext) -> Result<Value, ApiError> {
    let raw_key = body.field("key")?;
    let key = self.scope_key(ctx, raw_key);
    self.validate_write_access(ctx, key.as_deref())?;
    self
      .assert_change(ctx, key.as_deref(), Change::Delete)
      .await?;
    let raw_tombstone = body.field("tombstoneKey")?;
    let tombstone_key = if raw_tombstone.truthy() {
      self.scope_key(ctx, raw_tombstone)
    } else {
      None
    };
    if raw_tombstone.truthy() {
      self.validate_write_access(ctx, tombstone_key.as_deref())?;
      self
        .assert_tombstone(ctx, key.as_deref(), tombstone_key.as_deref())
        .await?;
    }

    let mut written = self.index.writes();
    for key in [&key, &tombstone_key].into_iter().flatten() {
      written.add(key);
    }
    let deleted = match &key {
      Some(key) => match ProfileRoot::of_mark(key) {
        // The app stores the profile next: with the mark still there, every
        // write of it would be refused.
        Some(root) => {
          self.unmark(&root).await?;
          true
        }
        None => self.store.delete_object(key).await.is_ok(),
      },
      None => false,
    };

    let mut tombstone_created = false;
    if raw_tombstone.truthy() {
      let mut record = Map::new();
      // JSON.stringify drops an `undefined` id.
      match (ctx.mode, raw_key) {
        (Mode::SelfHosted, Field::Value(value)) => {
          record.insert("id".to_string(), value.clone());
        }
        (Mode::SelfHosted, Field::Undefined) => {}
        _ => {
          record.insert(
            "id".to_string(),
            Value::String(key.clone().unwrap_or_default()),
          );
        }
      }
      record.insert("deleted_at".to_string(), or_now(body.field("deletedAt")?));
      self
        .store
        .put_object(
          require_key(&tombstone_key)?,
          Value::Object(record).to_string().into_bytes(),
          "application/json",
          &[],
        )
        .await
        .map_err(store_error)?;
      tombstone_created = true;
    }

    if ctx.mode == Mode::Cloud && field_starts_with(raw_key, "profiles/")? {
      self.report_profile_usage_async(ctx);
    }
    written.record().await;
    Ok(json!({ "deleted": deleted, "tombstoneCreated": tombstone_created }))
  }

  pub async fn list(&self, body: &Body, ctx: &UserContext) -> Result<Value, ApiError> {
    let prefix = self.scope_key(ctx, body.field("prefix")?);
    // Scope applies to reads too, so a crafted prefix cannot enumerate
    // another tenant's objects.
    self.validate_key_access(ctx, prefix.as_deref())?;
    let max_keys = body.field("maxKeys")?;
    let token = body.field("continuationToken")?;
    let response = self
      .store
      .list_objects_v2(&ListInput {
        prefix,
        max_keys: Some(if max_keys.truthy() {
          max_keys.to_js_string()
        } else {
          "1000".to_string()
        }),
        continuation_token: token.to_key(),
        delimiter: None,
        start_after: None,
      })
      .await
      .map_err(store_error)?;

    let user_prefix = ctx.prefix.as_str();
    let objects: Vec<Value> = response
      .contents
      .iter()
      .filter(|object| {
        !object.key.ends_with(MANIFEST_KEY) && !object.key.starts_with(crate::sealer::INTERNAL_ROOT)
      })
      .map(|object| {
        let key = if !user_prefix.is_empty() {
          object.key.strip_prefix(user_prefix).unwrap_or(&object.key)
        } else {
          &object.key
        };
        json!({
          "key": key,
          "lastModified": object.last_modified_ms.map(time::iso_from_ms).unwrap_or_default(),
          "size": object.size.unwrap_or(0),
        })
      })
      .collect();
    let objects = self
      .reachable_only(ctx, objects, |object| {
        format!("{user_prefix}{}", object["key"].as_str().unwrap_or(""))
      })
      .await?;

    let mut out = Map::new();
    out.insert("objects".to_string(), Value::Array(objects));
    out.insert(
      "isTruncated".to_string(),
      Value::Bool(response.is_truncated),
    );
    if let Some(token) = response.next_continuation_token {
      out.insert("nextContinuationToken".to_string(), Value::String(token));
    }
    Ok(Value::Object(out))
  }

  pub async fn presign_upload_batch(
    &self,
    body: &Body,
    ctx: &UserContext,
    origin: &str,
  ) -> Result<Value, ApiError> {
    let items = body
      .field("items")?
      .as_array()
      .filter(|items| items.len() <= MAX_BATCH_ITEMS)
      .ok_or_else(|| {
        ApiError::bad_request(&format!(
          "items must be an array of at most {MAX_BATCH_ITEMS} entries"
        ))
      })?;
    let mut raw_keys = Vec::with_capacity(items.len());
    for item in items {
      if item.is_null() {
        return Err(ApiError::Internal(
          "Cannot read properties of null (reading 'key')".to_string(),
        ));
      }
      raw_keys.push(crate::jsval::field_of(item, "key"));
    }
    let keys: Vec<Option<String>> = raw_keys
      .iter()
      .map(|raw| self.scope_key(ctx, *raw))
      .collect();
    self.check_profiles(ctx, &keys).await?;

    let expires_in = clamp_expires_in(body.field("expiresIn")?);
    let now = time::now_ms();
    let expires_at = iso_at(now as f64 + expires_in * 1000.0);

    for key in &keys {
      self.validate_write_access(ctx, key.as_deref())?;
    }
    try_join_all(
      keys
        .iter()
        .map(|key| self.assert_change(ctx, key.as_deref(), Change::Put(None))),
    )
    .await?;
    self
      .refuse_deleted(keys.iter().filter_map(Option::as_deref))
      .await?;
    let mut out_items = Vec::with_capacity(keys.len());
    let mut direct = Vec::with_capacity(keys.len());
    for (raw, key) in raw_keys.iter().zip(&keys) {
      let scoped = require_key(key)?;
      let url = self.presigner.put_url(scoped, expires_in, &[], now);
      let mut item = Map::new();
      if let Field::Value(value) = raw {
        item.insert("key".to_string(), (*value).clone());
      }
      item.insert("url".to_string(), Value::String(url));
      item.insert("expiresAt".to_string(), Value::String(expires_at.clone()));
      if let Some(transfer) = self.transfer_json(origin, scoped, expires_in, &[], now) {
        item.insert("transfer".to_string(), transfer);
      }
      out_items.push(Value::Object(item));
      direct.push(scoped.to_string());
    }
    self.note_direct_uploads(&direct, now, expires_in);

    if ctx.mode == Mode::Cloud {
      let mut any_profile = false;
      for raw in &raw_keys {
        if field_starts_with(*raw, "profiles/")? {
          any_profile = true;
          break;
        }
      }
      if any_profile {
        self.report_profile_usage_async(ctx);
      }
    }

    self.index.watch(&direct);
    Ok(json!({ "items": out_items }))
  }

  pub async fn presign_download_batch(
    &self,
    body: &Body,
    ctx: &UserContext,
    origin: &str,
  ) -> Result<Value, ApiError> {
    let raw_keys = body
      .field("keys")?
      .as_array()
      .filter(|keys| keys.len() <= MAX_BATCH_ITEMS)
      .ok_or_else(|| {
        ApiError::bad_request(&format!(
          "keys must be an array of at most {MAX_BATCH_ITEMS} entries"
        ))
      })?;
    let expires_in = clamp_expires_in(body.field("expiresIn")?);
    let now = time::now_ms();
    let expires_at = iso_at(now as f64 + expires_in * 1000.0);

    let keys: Vec<Option<String>> = raw_keys
      .iter()
      .map(|raw| self.scope_key(ctx, Field::Value(raw)))
      .collect();
    for key in &keys {
      self.validate_key_access(ctx, key.as_deref())?;
    }
    self
      .assert_reachable(ctx, keys.iter().map(Option::as_deref))
      .await?;
    let mut items = Vec::with_capacity(keys.len());
    for (raw, key) in raw_keys.iter().zip(&keys) {
      let url = self.get_url(origin, require_key(key)?, expires_in, now);
      items.push(json!({ "key": raw, "url": url, "expiresAt": expires_at }));
    }
    Ok(json!({ "items": items }))
  }

  pub async fn delete_prefix(&self, body: &Body, ctx: &UserContext) -> Result<Value, ApiError> {
    let raw_prefix = body.field("prefix")?;
    let prefix = self.scope_key(ctx, raw_prefix);
    // The highest-blast-radius operation: scope it, and refuse an empty scoped
    // prefix, which would match the whole namespace.
    self.validate_write_access(ctx, prefix.as_deref())?;
    let relative = self.relative(ctx, prefix.as_deref().unwrap_or(""));
    // A member limited to some groups deletes one reachable profile or group,
    // never a prefix that spans profiles, restore points or groups.
    if ctx.group_ids.is_some()
      && !PROFILE_KEY.is_match(relative)
      && !GROUP_KEY.is_match(relative)
      && spans_group_data(relative)
    {
      return Err(group_denied());
    }
    self
      .assert_change(ctx, prefix.as_deref(), Change::Delete)
      .await?;
    if ctx.mode != Mode::SelfHosted && relative.is_empty() {
      return Err(ApiError::forbidden("Refusing to delete an empty prefix"));
    }
    let raw_tombstone = body.field("tombstoneKey")?;
    let tombstone_key = if raw_tombstone.truthy() {
      self.scope_key(ctx, raw_tombstone)
    } else {
      None
    };
    if raw_tombstone.truthy() {
      self.validate_write_access(ctx, tombstone_key.as_deref())?;
      self
        .assert_tombstone(ctx, prefix.as_deref(), tombstone_key.as_deref())
        .await?;
    }

    if let Some(root) = prefix
      .as_deref()
      .and_then(ProfileRoot::of_key)
      .filter(|root| Some(root.live()) == prefix && Some(root.mark()) == tombstone_key)
    {
      return self
        .delete_profile(ctx, &root, raw_prefix, body.field("deletedAt")?)
        .await;
    }

    let mut deleted_count = 0usize;
    let mut written = self.index.writes();
    let mut token = None;
    loop {
      let page = self
        .store
        .list_objects_v2(&ListInput {
          prefix: prefix.clone(),
          max_keys: Some("1000".to_string()),
          continuation_token: token.clone(),
          delimiter: None,
          start_after: None,
        })
        .await
        .map_err(store_error)?;
      let keys: Vec<String> = page.contents.iter().map(|o| o.key.clone()).collect();
      if !keys.is_empty() {
        for key in &keys {
          written.add(key);
        }
        self
          .store
          .delete_objects(&keys)
          .await
          .map_err(store_error)?;
        deleted_count += keys.len();
      }
      token = page.next_continuation_token;
      if token.is_none() {
        break;
      }
    }

    let mut tombstone_created = false;
    if raw_tombstone.truthy() && deleted_count > 0 {
      let mut record = Map::new();
      if let Field::Value(value) = raw_prefix {
        record.insert("prefix".to_string(), value.clone());
      }
      record.insert("deleted_at".to_string(), or_now(body.field("deletedAt")?));
      record.insert("deleted_count".to_string(), json!(deleted_count));
      written.add(require_key(&tombstone_key)?);
      self
        .store
        .put_object(
          require_key(&tombstone_key)?,
          Value::Object(record).to_string().into_bytes(),
          "application/json",
          &[],
        )
        .await
        .map_err(store_error)?;
      tombstone_created = true;
    }

    if ctx.mode == Mode::Cloud && field_starts_with(raw_prefix, "profiles/")? {
      self.report_profile_usage_async(ctx);
    }
    written.record().await;
    Ok(json!({ "deletedCount": deleted_count, "tombstoneCreated": tombstone_created }))
  }

  // --- restore points --------------------------------------------------------

  fn snapshot_root<'a>(&self, raw: Field<'a>) -> Result<&'a str, ApiError> {
    raw
      .as_str()
      .filter(|root| PROFILE_ROOT.is_match(root))
      .ok_or_else(|| ApiError::bad_request_body(json!({ "code": "SNAPSHOT_INVALID" })))
  }

  fn snapshot_id<'a>(&self, raw: Field<'a>) -> Result<&'a str, ApiError> {
    raw
      .as_str()
      .filter(|id| SNAPSHOT_ID.is_match(id))
      .ok_or_else(|| ApiError::bad_request_body(json!({ "code": "SNAPSHOT_INVALID" })))
  }

  /// Every object under `prefix`, with its size.
  async fn list_all(&self, prefix: &str) -> Result<Vec<(String, u64)>, ApiError> {
    let mut out = Vec::new();
    let mut token = None;
    loop {
      let page = self
        .store
        .list_objects_v2(&ListInput {
          prefix: Some(prefix.to_string()),
          max_keys: None,
          continuation_token: token.clone(),
          delimiter: None,
          start_after: None,
        })
        .await
        .map_err(store_error)?;
      out.extend(
        page
          .contents
          .into_iter()
          .map(|object| (object.key, object.size.unwrap_or(0))),
      );
      token = page.next_continuation_token;
      if token.is_none() {
        return Ok(out);
      }
    }
  }

  async fn copy_all(&self, pairs: Vec<(String, String)>) -> Result<(), ApiError> {
    futures_util::stream::iter(pairs)
      .map(|(from, to)| async move { self.store.copy_object(&from, &to).await })
      .buffer_unordered(COPY_CONCURRENCY)
      .try_collect::<()>()
      .await
      .map_err(store_error)
  }

  async fn delete_all(&self, keys: &[String]) -> Result<(), ApiError> {
    for chunk in keys.chunks(1000) {
      self
        .store
        .delete_objects(chunk)
        .await
        .map_err(store_error)?;
    }
    Ok(())
  }

  async fn read_snapshot(&self, key: &str) -> Option<Value> {
    let text = self.store.get_object_text(key).await.ok()?;
    if text.is_empty() {
      return None;
    }
    serde_json::from_str(&text).ok()
  }

  pub async fn list_snapshots(&self, body: &Body, ctx: &UserContext) -> Result<Value, ApiError> {
    let root = self.snapshot_root(body.field("profileRoot")?)?.to_string();
    Ok(json!({ "snapshots": self.snapshots_of(ctx, &root).await? }))
  }

  async fn snapshots_of(&self, ctx: &UserContext, root: &str) -> Result<Vec<Value>, ApiError> {
    let base = self.scope_str(ctx, &format!("snapshots/{root}"));
    self.validate_key_access(ctx, Some(&base))?;
    let manifest = self.scope_str(ctx, &format!("{root}manifest.json"));
    self
      .assert_reachable(ctx, [Some(manifest.as_str())])
      .await?;
    let records: Vec<String> = self
      .list_all(&base)
      .await?
      .into_iter()
      .map(|(key, _)| key)
      .filter(|key| key.ends_with("/snapshot.json"))
      .collect();
    let read =
      futures_util::future::join_all(records.iter().map(|key| self.read_snapshot(key))).await;
    let mut snapshots: Vec<Value> = read.into_iter().flatten().collect();
    if snapshots.len() > 1 && snapshots.iter().any(|s| !s["id"].is_string()) {
      return Err(ApiError::Internal(
        "A restore point record has no id".to_string(),
      ));
    }
    snapshots.sort_by(|a, b| {
      b["id"]
        .as_str()
        .unwrap_or("")
        .cmp(a["id"].as_str().unwrap_or(""))
    });
    Ok(snapshots)
  }

  /// Copies a profile's files and manifest into a new restore point, inside
  /// the store, and keeps the newest few of each kind.
  pub async fn create_snapshot(
    self: &Arc<Self>,
    body: &Body,
    ctx: &UserContext,
  ) -> Result<Value, ApiError> {
    let root = self.snapshot_root(body.field("profileRoot")?)?.to_string();
    let kind = if body.field("kind")?.as_str() == Some("auto") {
      "auto"
    } else {
      "manual"
    };
    let live = self.scope_str(ctx, &root);
    let base = self.scope_str(ctx, &format!("snapshots/{root}"));
    self.validate_write_access(ctx, Some(&base))?;
    self.assert_change(ctx, Some(&live), Change::Edit).await?;
    self.refuse_deleted([live.as_str()]).await?;
    // Goes on when the client leaves: a big profile takes longer than a proxy
    // in front of this server waits.
    let (sync, ctx) = (self.clone(), ctx.clone());
    tokio::spawn(async move { sync.copy_to_snapshot(&ctx, &root, kind).await })
      .await
      .map_err(|e| ApiError::Internal(e.to_string()))?
  }

  async fn copy_to_snapshot(
    &self,
    ctx: &UserContext,
    root: &str,
    kind: &str,
  ) -> Result<Value, ApiError> {
    let live = self.scope_str(ctx, root);
    let base = self.scope_str(ctx, &format!("snapshots/{root}"));
    let objects: Vec<(String, u64)> = self
      .list_all(&live)
      .await?
      .into_iter()
      .filter(|(key, _)| {
        let relative = &key[live.len().min(key.len())..];
        relative == "manifest.json" || relative.starts_with("files/")
      })
      .collect();
    let manifest = format!("{live}manifest.json");
    if !objects.iter().any(|(key, _)| *key == manifest) {
      return Err(ApiError::bad_request_body(
        json!({ "code": "SNAPSHOT_NOTHING_TO_KEEP" }),
      ));
    }
    let now = time::now_ms();
    let id = format!(
      "{}-{}",
      time::compact_stamp(now),
      &uuid::Uuid::new_v4().simple().to_string()[..4]
    );
    let target = format!("{base}{id}/");
    self
      .copy_all(
        objects
          .iter()
          .map(|(key, _)| (key.clone(), format!("{target}{}", &key[live.len()..])))
          .collect(),
      )
      .await?;
    let files = objects.len() - 1;
    let bytes: u64 = objects.iter().map(|(_, size)| size).sum();
    let snapshot = json!({
      "id": id,
      "createdAt": time::iso_from_ms(now),
      "kind": kind,
      "files": files,
      "bytes": bytes,
    });
    self
      .store
      .put_object(
        &format!("{target}snapshot.json"),
        snapshot.to_string().into_bytes(),
        "application/json",
        &[],
      )
      .await
      .map_err(store_error)?;
    self.keep_deleted([live.as_str()]).await?;
    self.prune_snapshots(ctx, root, kind, now).await?;
    log::log(
      CONTEXT,
      &format!("Snapshot created kind={kind} files={files} bytes={bytes}"),
    );
    Ok(snapshot)
  }

  async fn prune_snapshots(
    &self,
    ctx: &UserContext,
    root: &str,
    kind: &str,
    now: i64,
  ) -> Result<(), ApiError> {
    let snapshots = self.snapshots_of(ctx, root).await?;
    let old: Vec<String> = snapshots
      .iter()
      .filter(|s| s["kind"].as_str() == Some(kind))
      .skip(SNAPSHOTS_PER_KIND)
      .filter_map(|s| s["id"].as_str().map(str::to_string))
      .collect();
    for id in old {
      self.remove_snapshot(ctx, root, &id).await?;
    }
    self.remove_unfinished_snapshots(ctx, root, now).await
  }

  async fn remove_unfinished_snapshots(
    &self,
    ctx: &UserContext,
    root: &str,
    now: i64,
  ) -> Result<(), ApiError> {
    let base = self.scope_str(ctx, &format!("snapshots/{root}"));
    let too_old = time::compact_stamp(now - SNAPSHOT_UNFINISHED_MS);
    let mut unfinished: HashMap<String, Vec<String>> = HashMap::new();
    let mut finished = HashSet::new();
    for (key, _) in self.list_all(&base).await? {
      let Some((id, file)) = key[base.len()..].split_once('/') else {
        continue;
      };
      if file == "snapshot.json" {
        finished.insert(id.to_string());
      } else if SNAPSHOT_ID.is_match(id) && id < too_old.as_str() {
        unfinished.entry(id.to_string()).or_default().push(key);
      }
    }
    unfinished.retain(|id, _| !finished.contains(id));
    let keys: Vec<String> = unfinished.into_values().flatten().collect();
    self.delete_all(&keys).await
  }

  async fn remove_snapshot(&self, ctx: &UserContext, root: &str, id: &str) -> Result<(), ApiError> {
    self
      .delete_all_under(&self.scope_str(ctx, &format!("snapshots/{root}{id}/")))
      .await
  }

  async fn delete_all_under(&self, prefix: &str) -> Result<(), ApiError> {
    let keys: Vec<String> = self
      .list_all(prefix)
      .await?
      .into_iter()
      .map(|(key, _)| key)
      .collect();
    self.delete_all(&keys).await
  }

  pub async fn delete_snapshot(&self, body: &Body, ctx: &UserContext) -> Result<Value, ApiError> {
    let root = self.snapshot_root(body.field("profileRoot")?)?.to_string();
    let id = self.snapshot_id(body.field("id")?)?.to_string();
    let base = self.scope_str(ctx, &format!("snapshots/{root}"));
    self.validate_write_access(ctx, Some(&base))?;
    let live = self.scope_str(ctx, &root);
    self.assert_change(ctx, Some(&live), Change::Edit).await?;
    self.remove_snapshot(ctx, &root, &id).await?;
    Ok(json!({ "deleted": true }))
  }

  /// Puts a restore point's files back in place of the live ones. The
  /// manifest is the app's to write: it may be sealed, and the app must stamp
  /// it as the newest so every device takes the restored files.
  pub async fn restore_snapshot_files(
    self: &Arc<Self>,
    body: &Body,
    ctx: &UserContext,
  ) -> Result<Value, ApiError> {
    let root = self.snapshot_root(body.field("profileRoot")?)?.to_string();
    let id = self.snapshot_id(body.field("id")?)?.to_string();
    let live = self.scope_str(ctx, &root);
    let source = self.scope_str(ctx, &format!("snapshots/{root}{id}/"));
    self.validate_write_access(ctx, Some(&source))?;
    self.assert_change(ctx, Some(&live), Change::Edit).await?;
    self.refuse_deleted([live.as_str()]).await?;
    let kept: Vec<String> = self
      .list_all(&format!("{source}files/"))
      .await?
      .into_iter()
      .map(|(key, _)| key[source.len()..].to_string())
      .collect();
    if kept.is_empty()
      && !self
        .read_snapshot(&format!("{source}snapshot.json"))
        .await
        .is_some_and(|v| crate::jsval::truthy(&v))
    {
      return Err(ApiError::not_found_body(
        json!({ "code": "SNAPSHOT_NOT_FOUND" }),
      ));
    }
    // Goes on when the client leaves: half of the files put back is neither
    // the old profile nor the new one.
    let sync = self.clone();
    tokio::spawn(async move { sync.put_back(&live, &source, kept).await })
      .await
      .map_err(|e| ApiError::Internal(e.to_string()))?
  }

  /// `kept` from the restore point at `source` becomes the profile at `live`.
  async fn put_back(&self, live: &str, source: &str, kept: Vec<String>) -> Result<Value, ApiError> {
    let kept_set: HashSet<&str> = kept.iter().map(String::as_str).collect();
    let stale: Vec<String> = self
      .list_all(&format!("{live}files/"))
      .await?
      .into_iter()
      .map(|(key, _)| key)
      .filter(|key| !kept_set.contains(&key[live.len()..]))
      .collect();
    let mut written = self.index.writes();
    written.add(&format!("{live}manifest.json"));
    self
      .copy_all(
        kept
          .iter()
          .map(|relative| (format!("{source}{relative}"), format!("{live}{relative}")))
          .collect(),
      )
      .await?;
    self.delete_all(&stale).await?;
    self.keep_deleted([live]).await?;
    written.record().await;
    log::log(
      CONTEXT,
      &format!(
        "Snapshot restored restored={} removed={}",
        kept.len(),
        stale.len()
      ),
    );
    Ok(json!({ "restored": kept.len(), "removed": stale.len() }))
  }

  // --- the backend's cleanup -------------------------------------------------

  pub async fn cleanup_excess_profiles(
    &self,
    user_id: &str,
    max_profiles: usize,
  ) -> Result<Value, ApiError> {
    let user_prefix = format!("users/{user_id}/");
    let profile_prefix = format!("{user_prefix}profiles/");

    let mut profiles: Vec<(String, i64)> = Vec::new();
    let mut token = None;
    loop {
      let page = self
        .store
        .list_objects_v2(&ListInput {
          prefix: Some(profile_prefix.clone()),
          max_keys: Some("1000".to_string()),
          continuation_token: token.clone(),
          delimiter: Some("/".to_string()),
          start_after: None,
        })
        .await
        .map_err(store_error)?;
      for common in &page.common_prefixes {
        let id = common
          .replacen(&profile_prefix, "", 1)
          .strip_suffix('/')
          .map(str::to_string)
          .unwrap_or_else(|| common.replacen(&profile_prefix, "", 1));
        // The profile's age is its first object's.
        let first = self
          .store
          .list_objects_v2(&ListInput {
            prefix: Some(common.clone()),
            max_keys: Some("1".to_string()),
            continuation_token: None,
            delimiter: None,
            start_after: None,
          })
          .await
          .map_err(store_error)?;
        let mut last_modified = first.contents.first().and_then(|o| o.last_modified_ms);
        // A migrated object's time from before the migration is in its
        // metadata, which only a HEAD reads; it stays there after the key is
        // removed.
        if let Some(object) = first.contents.first() {
          last_modified = self
            .store
            .head_object(&object.key)
            .await
            .map_err(store_error)?
            .last_modified_ms
            .or(last_modified);
        }
        let last_modified = last_modified.unwrap_or(0);
        profiles.push((id, last_modified));
      }
      token = page.next_continuation_token;
      if token.is_none() {
        break;
      }
    }

    if max_profiles == 0 {
      // Restore points of a profile that is gone already stay until now.
      self
        .delete_all_under(&format!("{user_prefix}snapshots/"))
        .await?;
    }
    if profiles.len() <= max_profiles {
      return Ok(json!({ "deletedProfiles": [], "remaining": profiles.len() }));
    }

    // Newest first: the newest excess profiles go.
    profiles.sort_by_key(|profile| std::cmp::Reverse(profile.1));
    let excess = profiles.len() - max_profiles;
    let excess: Vec<String> = profiles
      .iter()
      .take(excess)
      .map(|(id, _)| id.clone())
      .collect();
    let user_prefix = user_prefix.as_str();
    let deleted: Vec<String> = futures_util::stream::iter(excess)
      .map(|id| async move {
        self.remove_excess_profile(user_prefix, &id).await?;
        Ok::<_, ApiError>(id)
      })
      .buffered(REMOVALS_AT_ONCE)
      .try_collect()
      .await?;

    let remaining = profiles.len() - deleted.len();
    match &self.backend {
      Some(backend) => {
        if let Err(e) = backend.report_profile_usage(user_id, remaining).await {
          log::warn(
            CONTEXT,
            &format!("Failed to report usage after cleanup: {e}"),
          );
        }
      }
      None => log::warn(
        CONTEXT,
        "Failed to report usage after cleanup: BACKEND_INTERNAL_URL is not set",
      ),
    }
    Ok(json!({ "deletedProfiles": deleted, "remaining": remaining }))
  }

  async fn remove_excess_profile(&self, user_prefix: &str, id: &str) -> Result<(), ApiError> {
    let mark = format!("{user_prefix}tombstones/profiles/{id}");
    let live = format!("{user_prefix}profiles/{id}/");
    let mut written = self.index.writes();
    written.add(&format!("{live}manifest.json"));
    written.add(&format!("{live}metadata.json"));
    written.add(&mark);
    self.delete_all_under(&live).await?;
    self
      .delete_all_under(&format!("{user_prefix}snapshots/profiles/{id}/"))
      .await?;
    let record = json!({
      "prefix": format!("profiles/{id}/"),
      "deleted_at": time::iso_from_ms(time::now_ms()),
      "reason": "excess_profile_cleanup",
    });
    self
      .store
      .put_object(
        &mark,
        record.to_string().into_bytes(),
        "application/json",
        &[],
      )
      .await
      .map_err(store_error)?;
    written.record().await;
    log::log(CONTEXT, &format!("Cleaned up excess profile {id}"));
    Ok(())
  }

  // --- which profiles an account may store -----------------------------------

  /// Refuses writes that would store a profile the account may not store.
  /// Settings never count.
  async fn check_profiles(
    &self,
    ctx: &UserContext,
    keys: &[Option<String>],
  ) -> Result<(), ApiError> {
    if ctx.mode != Mode::Cloud {
      return Ok(());
    }
    let mut written = HashSet::new();
    for key in keys.iter().flatten() {
      if let Some(found) = COUNTED_PROFILE_KEY.captures(self.relative(ctx, key)) {
        written.insert(found[1].to_string());
      }
    }
    if written.is_empty() {
      return Ok(());
    }
    self.check_profile_limit(ctx, &written).await?;
    self.admit_new_profiles(ctx, &written).await
  }

  /// Refuses more profiles than the plan allows. Only a new profile counts: a
  /// stored profile keeps syncing at the limit. Over the limit (after a
  /// downgrade), nothing under `profiles/` is written until profiles are
  /// removed.
  async fn check_profile_limit(
    &self,
    ctx: &UserContext,
    written: &HashSet<String>,
  ) -> Result<(), ApiError> {
    if ctx.profile_limit <= 0.0 || ctx.profile_limit.is_nan() {
      return Ok(());
    }
    // Profiles seen lately and within the plan need no new listing: a sync
    // asks for this many times over.
    if let Some(known) = self.known_profiles(&ctx.prefix)
      && known.len() as f64 <= ctx.profile_limit
      && written.is_subset(&known)
    {
      return Ok(());
    }
    let stored = self.stored_profile_ids(ctx).await?;
    let total = stored.len() + written.iter().filter(|id| !stored.contains(*id)).count();
    if total as f64 > ctx.profile_limit {
      return Err(ApiError::forbidden(&format!(
        "Profile limit reached ({}). Upgrade your plan for more profiles.",
        crate::jsval::js_number(ctx.profile_limit)
      )));
    }
    Ok(())
  }

  async fn stored_profile_ids(&self, ctx: &UserContext) -> Result<ProfileIds, ApiError> {
    let ids = Arc::new(stored_profile_ids(self.store.as_ref(), &ctx.prefix).await?);
    let mut known = self.listed_profiles.lock().unwrap();
    if known.len() > STORED_PROFILES_MAX {
      known.clear();
    }
    known.insert(
      ctx.prefix.clone(),
      (ids.clone(), Instant::now() + STORED_PROFILES_TTL),
    );
    Ok(ids)
  }

  fn known_profiles(&self, prefix: &str) -> Option<ProfileIds> {
    let known = self.listed_profiles.lock().unwrap();
    let (ids, expires) = known.get(prefix)?;
    (*expires > Instant::now()).then(|| ids.clone())
  }

  /// Counts the namespace's profiles and reports them, in the background. The
  /// count is for the effective namespace: the team account, for a team.
  fn report_profile_usage_async(&self, ctx: &UserContext) {
    let Some(backend) = self.backend.clone() else {
      return;
    };
    let Some(user_id) = ctx
      .prefix
      .strip_prefix("users/")
      .and_then(|rest| rest.strip_suffix('/'))
      .filter(|id| !id.is_empty() && !id.contains('/'))
      .map(str::to_string)
    else {
      return;
    };
    let store = self.store.clone();
    let prefix = ctx.prefix.clone();
    self.usage_reports.ask(&ctx.prefix, move || {
      let (store, backend) = (store.clone(), backend.clone());
      let (prefix, user_id) = (prefix.clone(), user_id.clone());
      async move {
        let outcome = match stored_profile_ids(store.as_ref(), &prefix).await {
          Ok(ids) => backend.report_profile_usage(&user_id, ids.len()).await,
          Err(e) => Err(e.describe()),
        };
        if let Err(e) = outcome {
          log::warn(CONTEXT, &format!("Failed to report profile usage: {e}"));
        }
      }
    });
  }
}

async fn stored_profile_ids(store: &dyn Store, prefix: &str) -> Result<HashSet<String>, ApiError> {
  let profile_prefix = format!("{prefix}profiles/");
  let mut ids = HashSet::new();
  let mut token = None;
  loop {
    let page = store
      .list_objects_v2(&ListInput {
        prefix: Some(profile_prefix.clone()),
        max_keys: Some("1000".to_string()),
        continuation_token: token.clone(),
        delimiter: Some("/".to_string()),
        start_after: None,
      })
      .await
      .map_err(store_error)?;
    for common in page.common_prefixes {
      if let Some(id) = common
        .strip_prefix(&profile_prefix)
        .and_then(|rest| rest.strip_suffix('/'))
        .filter(|id| !id.is_empty())
      {
        ids.insert(id.to_string());
      }
    }
    token = page.next_continuation_token;
    if token.is_none() {
      return Ok(ids);
    }
  }
}

/// `value || new Date().toISOString()`.
fn or_now(field: Field) -> Value {
  match field {
    Field::Value(value) if crate::jsval::truthy(value) => value.clone(),
    _ => Value::String(time::iso_from_ms(time::now_ms())),
  }
}

fn stat_json(head: &HeadOutput) -> Value {
  let mut out = Map::new();
  out.insert("exists".to_string(), Value::Bool(true));
  if let Some(ms) = head.last_modified_ms {
    out.insert(
      "lastModified".to_string(),
      Value::String(time::iso_from_ms(ms)),
    );
  }
  if let Some(size) = head.content_length {
    out.insert("size".to_string(), json!(size));
  }
  // For a write that must not replace another device's.
  if let Some(etag) = &head.etag {
    out.insert("etag".to_string(), json!(etag));
  }
  // User metadata, lowercased, without `x-amz-meta-`: clients read
  // `updated-at` here to resolve conflicts without downloading the body.
  out.insert("metadata".to_string(), metadata_json(&head.metadata));
  Value::Object(out)
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
