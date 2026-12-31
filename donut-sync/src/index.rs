//! What each namespace stores, and what changed in it, in memory.
//!
//! Devices ask what changed since they last looked. Storage answers that only
//! with a LIST and a HEAD of each object, so this keeps the answer: the
//! *tracked* keys of a namespace (manifests, metadata, config objects and
//! tombstones, never a profile's files) with what a HEAD says about each, and
//! the last `LOG_KEPT` changes. This server's own writes are read again right
//! after they are made. Writes it does not see (direct storage URLs) are
//! looked for by watchers, and by a slow full pass while somebody listens.
//!
//! An index is built on first use and dropped when nobody uses it. A cursor
//! names the build it belongs to, so one from before a restart or a drop is
//! unknown and its holder starts over.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use futures_util::future::{join_all, try_join, try_join_all};
use futures_util::{StreamExt, TryStreamExt};
use tokio::sync::{Semaphore, watch};
use tokio::time::Instant;

use crate::group_cache::{Group, GroupCache};
use crate::log;
use crate::store::{HeadOutput, ListInput, ListObject, Store, StoreError};

const CONTEXT: &str = "Index";
/// Changes a cursor can go back.
pub const LOG_KEPT: usize = 4096;
const MAX_SPACES: usize = 1000;
/// HEADs at a time for one namespace, and for all of them.
const READS: usize = 32;
const MAX_READS: usize = 128;
const IDLE: Duration = Duration::from_secs(30 * 60);
const RESCAN_EVERY: Duration = Duration::from_secs(15 * 60);
const MAINTAIN_EVERY: Duration = Duration::from_secs(60);
/// When a watcher looks, in seconds after its URL was handed out: then every
/// `WATCH_EVERY` until `WATCH_FOR`.
const WATCH_AT: [u64; 6] = [1, 2, 4, 8, 15, 30];
const WATCH_EVERY: u64 = 60;
const WATCH_FOR: u64 = 600;
/// Watchers of one namespace; past this, the full pass finds the write.
const MAX_WATCHERS: usize = 2000;

const CONFIG_FOLDERS: [&str; 7] = [
  "proxies/",
  "groups/",
  "vpns/",
  "extensions/",
  "extension_groups/",
  "statuses/",
  "templates/",
];
const PROFILES: &str = "profiles/";
const TOMBSTONES: &str = "tombstones/";
const TEAMS: &str = "teams/";
const PROFILE_OBJECTS: [&str; 2] = ["manifest.json", "metadata.json"];

/// `name.json` with a name, in one path part.
fn is_config_file(rest: &str) -> bool {
  !rest.contains('/') && rest.strip_suffix(".json").is_some_and(|id| !id.is_empty())
}

fn without_team(relative: &str) -> &str {
  relative
    .strip_prefix(TEAMS)
    .and_then(|rest| rest.split_once('/'))
    .filter(|(team, _)| !team.is_empty())
    .map_or(relative, |(_, rest)| rest)
}

/// Whether the index keeps the key, relative to its namespace.
pub fn is_tracked(relative: &str) -> bool {
  let key = without_team(relative);
  if let Some(rest) = key.strip_prefix(PROFILES) {
    return rest
      .split_once('/')
      .is_some_and(|(id, name)| !id.is_empty() && PROFILE_OBJECTS.contains(&name));
  }
  if let Some(rest) = key.strip_prefix(TOMBSTONES) {
    return !rest.is_empty();
  }
  CONFIG_FOLDERS
    .iter()
    .any(|folder| key.strip_prefix(folder).is_some_and(is_config_file))
}

fn is_profile_metadata(relative: &str) -> bool {
  without_team(relative).starts_with(PROFILES) && relative.ends_with("/metadata.json")
}

/// What is known of a tracked object.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
  pub etag: Option<String>,
  pub last_modified_ms: Option<i64>,
  pub size: u64,
  /// The `updated-at` metadata, when it is a number.
  pub updated_at: Option<i64>,
  /// The `group-id` metadata of a profile's metadata object.
  pub group_id: Option<String>,
}

impl Entry {
  fn of(relative: &str, head: &HeadOutput) -> Self {
    Self {
      etag: head.etag.clone(),
      last_modified_ms: head.last_modified_ms,
      size: head.content_length.unwrap_or(0),
      updated_at: updated_at(head),
      group_id: is_profile_metadata(relative)
        .then(|| head.metadata_value("group-id").map(str::to_string))
        .flatten(),
    }
  }

  fn listed(object: ListObject) -> Self {
    Self {
      etag: object.etag,
      last_modified_ms: object.last_modified_ms,
      size: object.size.unwrap_or(0),
      updated_at: None,
      group_id: None,
    }
  }
}

/// The `updated-at` metadata as a number.
pub fn updated_at(head: &HeadOutput) -> Option<i64> {
  head.metadata_value("updated-at")?.trim().parse().ok()
}

/// ETags with and without quotes are the same ETag.
pub fn same_etag(a: Option<&str>, b: Option<&str>) -> bool {
  a.map(|a| a.trim_matches('"')) == b.map(|b| b.trim_matches('"'))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
  /// Relative to the namespace.
  pub key: Arc<str>,
  /// The sequence number a cursor after this change has.
  pub seq: u64,
  /// `None`: the object is gone.
  pub entry: Option<Entry>,
}

/// Changes up to `seq`, oldest first, one per key.
#[derive(Clone, Debug)]
pub struct Changes {
  pub instance: String,
  pub seq: u64,
  pub items: Vec<Change>,
}

struct Built {
  instance: String,
  entries: BTreeMap<Arc<str>, Entry>,
  seq: u64,
  log: VecDeque<(u64, Arc<str>)>,
}

impl Built {
  fn new(entries: BTreeMap<Arc<str>, Entry>) -> Self {
    Self {
      instance: uuid::Uuid::new_v4().simple().to_string()[..16].to_string(),
      entries,
      seq: 0,
      log: VecDeque::new(),
    }
  }

  /// Notes what a read said; `false` when it was known.
  fn record(&mut self, key: &str, entry: Option<Entry>) -> bool {
    if self.entries.get(key) == entry.as_ref() {
      return false;
    }
    let key: Arc<str> = match self.entries.get_key_value(key) {
      Some((known, _)) => known.clone(),
      None => key.into(),
    };
    match entry {
      Some(entry) => self.entries.insert(key.clone(), entry),
      None => self.entries.remove(&key),
    };
    self.seq += 1;
    self.log.push_back((self.seq, key));
    if self.log.len() > LOG_KEPT {
      self.log.pop_front();
    }
    true
  }

  /// Tells the access checks a profile's group. A deleted profile keeps its
  /// last one for a moment, so a member limited to it hears of the delete.
  fn teach_group(
    &self,
    groups: &GroupCache,
    prefix: &str,
    key: &str,
    entry: Option<&Entry>,
    began: Instant,
  ) {
    let metadata_key = match key.rsplit_once('/') {
      Some((root, name))
        if PROFILE_OBJECTS.contains(&name) && without_team(key).starts_with(PROFILES) =>
      {
        format!("{root}/metadata.json")
      }
      _ => return,
    };
    let scoped = format!("{prefix}{metadata_key}");
    let group = |metadata: &Entry| Group::from_id(metadata.group_id.as_deref());
    match entry {
      Some(_) if metadata_key != key => {}
      Some(entry) => groups.insert(scoped, group(entry), began),
      // Only an object that was here is a deleted one. A profile without a
      // manifest is read as "none" again and again.
      None if self.entries.contains_key(key) => {
        if let Some(last) = self.entries.get(metadata_key.as_str()) {
          groups.keep_last(scoped, group(last));
        }
      }
      None => {}
    }
  }

  /// `None` when the log no longer goes back to `seq`.
  fn after(&self, seq: u64) -> Option<Vec<Change>> {
    let missed = usize::try_from(self.seq.checked_sub(seq)?).ok()?;
    if missed > self.log.len() {
      return None;
    }
    let mut seen = HashSet::new();
    let mut items: Vec<Change> = self
      .log
      .iter()
      .rev()
      .take(missed)
      .filter(|(_, key)| seen.insert(key.clone()))
      .map(|(seq, key)| Change {
        key: key.clone(),
        seq: *seq,
        entry: self.entries.get(key).cloned(),
      })
      .collect();
    items.reverse();
    Some(items)
  }

  fn all(&self) -> Vec<Change> {
    self
      .entries
      .iter()
      .map(|(key, entry)| Change {
        key: key.clone(),
        seq: self.seq,
        entry: Some(entry.clone()),
      })
      .collect()
  }

  fn changes(&self, items: Vec<Change>) -> Changes {
    Changes {
      instance: self.instance.clone(),
      seq: self.seq,
      items,
    }
  }
}

/// Reads of one key under way. An answer to a read that began before one
/// already noted is old and is not noted.
#[derive(Default)]
struct Reading {
  running: usize,
  noted: u64,
}

struct Inner {
  built: Option<Built>,
  /// Keys written while the index is built: read again after it.
  dirty: BTreeSet<String>,
  failed_builds: u64,
  last_failure: Option<StoreError>,
  reading: HashMap<String, Reading>,
  /// Watched keys and the watcher each belongs to.
  watchers: HashMap<String, u64>,
  next_ticket: u64,
  subscribers: usize,
  last_used: Instant,
  last_scan: Instant,
}

impl Inner {
  fn ticket(&mut self) -> u64 {
    self.next_ticket += 1;
    self.next_ticket
  }
}

/// One namespace's index.
pub struct Space {
  prefix: String,
  inner: Mutex<Inner>,
  /// The latest sequence number; `None` once the index is dropped.
  signal: watch::Sender<Option<u64>>,
  building: Arc<tokio::sync::Mutex<()>>,
}

impl Space {
  fn new(prefix: &str) -> Self {
    let now = Instant::now();
    Self {
      prefix: prefix.to_string(),
      inner: Mutex::new(Inner {
        built: None,
        dirty: BTreeSet::new(),
        failed_builds: 0,
        last_failure: None,
        reading: HashMap::new(),
        watchers: HashMap::new(),
        next_ticket: 0,
        subscribers: 0,
        last_used: now,
        last_scan: now,
      }),
      signal: watch::Sender::new(Some(0)),
      building: Arc::default(),
    }
  }

  /// Every tracked key.
  pub fn all(&self) -> Changes {
    let inner = self.inner.lock().unwrap();
    let built = inner.built.as_ref().expect("handed out once built");
    built.changes(built.all())
  }

  /// What changed after a cursor; `None` when the cursor is not known here.
  pub fn since(&self, instance: &str, seq: u64) -> Option<Changes> {
    let inner = self.inner.lock().unwrap();
    let built = inner.built.as_ref().expect("handed out once built");
    if instance != built.instance {
      return None;
    }
    built.after(seq).map(|items| built.changes(items))
  }

  /// Whether the profile has an object of its own here.
  pub fn has_profile(&self, id: &str) -> bool {
    let inner = self.inner.lock().unwrap();
    let built = inner.built.as_ref().expect("handed out once built");
    PROFILE_OBJECTS.iter().any(|name| {
      built
        .entries
        .contains_key(format!("{PROFILES}{id}/{name}").as_str())
    })
  }

  /// The id of each profile with a manifest, and the manifest's ETag.
  pub fn manifests(&self) -> Vec<(String, Option<String>)> {
    let inner = self.inner.lock().unwrap();
    let built = inner.built.as_ref().expect("handed out once built");
    built
      .entries
      .iter()
      .filter_map(|(key, entry)| {
        let id = key.strip_prefix(PROFILES)?.strip_suffix("/manifest.json")?;
        Some((id.to_string(), entry.etag.clone()))
      })
      .collect()
  }

  fn entry(&self, key: &str) -> Option<Option<Entry>> {
    let inner = self.inner.lock().unwrap();
    Some(inner.built.as_ref()?.entries.get(key).cloned())
  }

  /// Notes that `key` is about to be read. `None` while the index is being
  /// built: the key is read once it is.
  fn begin_read(&self, key: &str) -> Option<(u64, Instant)> {
    let mut inner = self.inner.lock().unwrap();
    if inner.built.is_none() {
      inner.dirty.insert(key.to_string());
      return None;
    }
    inner.reading.entry(key.to_string()).or_default().running += 1;
    Some((inner.ticket(), Instant::now()))
  }

  /// Notes the answer to a read; `Err` when there was none.
  fn end_read(
    &self,
    groups: &GroupCache,
    key: &str,
    (ticket, began): (u64, Instant),
    outcome: Result<Option<Entry>, ()>,
  ) {
    let mut inner = self.inner.lock().unwrap();
    let Some(reading) = inner.reading.get_mut(key) else {
      return;
    };
    reading.running -= 1;
    let current = outcome.is_ok() && ticket > reading.noted;
    if current {
      reading.noted = ticket;
    }
    if reading.running == 0 {
      inner.reading.remove(key);
    }
    let (true, Ok(entry), Some(built)) = (current, outcome, &mut inner.built) else {
      return;
    };
    // Before anyone hears of the change: who may hear of it depends on it.
    built.teach_group(groups, &self.prefix, key, entry.as_ref(), began);
    if built.record(key, entry) {
      let seq = built.seq;
      self.signal.send_modify(|signal| {
        if signal.is_some() {
          *signal = Some(seq);
        }
      });
    }
  }

  fn close(&self) {
    self.signal.send_replace(None);
  }

  fn closed(&self) -> bool {
    self.signal.borrow().is_none()
  }
}

/// A listener of one namespace. Its index stays while this is held.
pub struct Subscription {
  space: Arc<Space>,
  signal: watch::Receiver<Option<u64>>,
}

impl Subscription {
  fn new(space: Arc<Space>) -> Self {
    space.inner.lock().unwrap().subscribers += 1;
    Self {
      signal: space.signal.subscribe(),
      space,
    }
  }

  pub fn space(&self) -> &Space {
    &self.space
  }

  /// Waits until something past `seq` was recorded; `false` when the index
  /// was dropped.
  pub async fn changed(&mut self, seq: u64) -> bool {
    match self
      .signal
      .wait_for(|latest| latest.is_none_or(|latest| latest > seq))
      .await
    {
      Ok(latest) => latest.is_some(),
      Err(_) => false,
    }
  }
}

impl Drop for Subscription {
  fn drop(&mut self) {
    let mut inner = self.space.inner.lock().unwrap();
    inner.subscribers -= 1;
    inner.last_used = Instant::now();
  }
}

/// Scoped keys being written. Dropped before `record`, because the write
/// failed or its caller left, they are watched: the write may still land.
pub struct Writes {
  index: Arc<Index>,
  keys: Vec<String>,
}

impl Writes {
  pub fn add(&mut self, key: &str) {
    let owned = account_prefix(key).is_some_and(|prefix| is_tracked(&key[prefix.len()..]));
    if owned || is_tracked(key) {
      self.keys.push(key.to_string());
    }
  }

  /// Reads the written keys again and records what changed.
  pub async fn record(mut self) {
    let keys = std::mem::take(&mut self.keys);
    self.index.refresh(keys).await;
  }
}

impl Drop for Writes {
  fn drop(&mut self) {
    if !self.keys.is_empty() && tokio::runtime::Handle::try_current().is_ok() {
      self.index.watch(&self.keys);
    }
  }
}

/// `users/<id>/` of a key in an account's namespace.
fn account_prefix(key: &str) -> Option<&str> {
  const USERS: &str = "users/";
  let end = key.strip_prefix(USERS)?.find('/')?;
  Some(&key[..=USERS.len() + end])
}

/// The keys a pass over a namespace has to know about.
#[derive(Default)]
struct Scan {
  /// Keys to HEAD. A profile's may not exist.
  heads: Vec<String>,
  /// Tombstones, known well enough from the listing.
  listed: Vec<(String, Entry)>,
}

pub struct Index {
  store: Arc<dyn Store>,
  groups: Arc<GroupCache>,
  reads: Semaphore,
  spaces: Mutex<HashMap<String, Arc<Space>>>,
  max_spaces: usize,
}

impl Index {
  pub fn new(store: Arc<dyn Store>, groups: Arc<GroupCache>) -> Self {
    Self {
      store,
      groups,
      reads: Semaphore::new(MAX_READS),
      spaces: Mutex::new(HashMap::new()),
      max_spaces: MAX_SPACES,
    }
  }

  // --- use ---------------------------------------------------------------------

  /// The namespace's index, built when it was not.
  pub async fn space(self: &Arc<Self>, prefix: &str) -> Result<Arc<Space>, StoreError> {
    let space = self.find_or_add(prefix);
    self.build_once(&space).await?;
    Ok(space)
  }

  pub async fn subscribe(self: &Arc<Self>, prefix: &str) -> Result<Subscription, StoreError> {
    let subscription = Subscription::new(self.find_or_add(prefix));
    self.build_once(&subscription.space).await?;
    Ok(subscription)
  }

  /// Builds the namespace's index in the background: it will be asked soon.
  pub fn warm(self: &Arc<Self>, prefix: &str) {
    let (index, prefix) = (self.clone(), prefix.to_string());
    tokio::spawn(async move {
      // A failure is logged where it happens.
      let _ = index.space(&prefix).await;
    });
  }

  pub fn writes(self: &Arc<Self>) -> Writes {
    Writes {
      index: self.clone(),
      keys: Vec::new(),
    }
  }

  /// Reads the tracked ones of these scoped keys again, after a write of
  /// them, and records what changed. The reads go on when the caller leaves.
  async fn refresh<K: AsRef<str>>(self: &Arc<Self>, keys: impl IntoIterator<Item = K>) {
    join_all(self.by_space(keys).into_iter().map(|(space, keys)| {
      let index = self.clone();
      tokio::spawn(async move { index.read_again(&space, keys).await })
    }))
    .await;
  }

  /// Looks for writes of these scoped keys that go straight to storage.
  pub fn watch<K: AsRef<str>>(self: &Arc<Self>, keys: impl IntoIterator<Item = K>) {
    let keys: Vec<K> = keys.into_iter().collect();
    // Also without an index: the access checks keep what they read themselves.
    for key in &keys {
      if key.as_ref().ends_with("/metadata.json") {
        self.groups.expect_write(key.as_ref());
      }
    }
    for (space, keys) in self.by_space(keys) {
      for key in keys {
        self.watch_key(&space, key);
      }
    }
  }

  // --- namespaces --------------------------------------------------------------

  fn find_or_add(self: &Arc<Self>, prefix: &str) -> Arc<Space> {
    let mut spaces = self.spaces.lock().unwrap();
    if let Some(space) = spaces.get(prefix) {
      space.inner.lock().unwrap().last_used = Instant::now();
      return space.clone();
    }
    if spaces.len() >= self.max_spaces
      && let Some(oldest) = spaces
        .iter()
        .min_by_key(|(_, space)| {
          let inner = space.inner.lock().unwrap();
          (inner.subscribers > 0, inner.last_used)
        })
        .map(|(prefix, _)| prefix.clone())
      && let Some(space) = spaces.remove(&oldest)
    {
      space.close();
    }
    let space = Arc::new(Space::new(prefix));
    spaces.insert(prefix.to_string(), space.clone());
    tokio::spawn(maintain(Arc::downgrade(self), Arc::downgrade(&space)));
    space
  }

  /// Drops the index of a namespace that is gone, and ends its streams.
  pub fn forget(&self, prefix: &str) {
    let gone = self.spaces.lock().unwrap().remove(prefix);
    if let Some(space) = gone {
      space.close();
    }
  }

  /// Drops the index when nobody used it for a while.
  fn drop_idle(&self, space: &Arc<Space>) -> bool {
    let mut spaces = self.spaces.lock().unwrap();
    {
      let inner = space.inner.lock().unwrap();
      if inner.subscribers > 0 || inner.last_used.elapsed() < IDLE {
        return false;
      }
    }
    if spaces
      .get(&space.prefix)
      .is_some_and(|current| Arc::ptr_eq(current, space))
    {
      spaces.remove(&space.prefix);
    }
    space.close();
    true
  }

  /// The indexes that keep some of these scoped keys, with those keys. A key
  /// under `users/<id>/` belongs to that account; the shared token's
  /// namespace is the whole bucket.
  fn by_space<K: AsRef<str>>(
    &self,
    keys: impl IntoIterator<Item = K>,
  ) -> Vec<(Arc<Space>, BTreeSet<String>)> {
    let mut found: HashMap<&str, (Arc<Space>, BTreeSet<String>)> = HashMap::new();
    let spaces = self.spaces.lock().unwrap();
    for key in keys {
      let key = key.as_ref();
      for prefix in [Some(""), account_prefix(key)].into_iter().flatten() {
        let relative = &key[prefix.len()..];
        if let Some((prefix, space)) = spaces.get_key_value(prefix)
          && is_tracked(relative)
        {
          found
            .entry(prefix)
            .or_insert_with(|| (space.clone(), BTreeSet::new()))
            .1
            .insert(relative.to_string());
        }
      }
    }
    found.into_values().collect()
  }

  // --- building ----------------------------------------------------------------

  /// One build at a time; callers who waited for one share its outcome. It
  /// goes on when the caller leaves.
  async fn build_once(self: &Arc<Self>, space: &Arc<Space>) -> Result<(), StoreError> {
    let failed_before = {
      let inner = space.inner.lock().unwrap();
      if inner.built.is_some() && space.building.try_lock().is_ok() {
        return Ok(());
      }
      inner.failed_builds
    };
    let guard = space.building.clone().lock_owned().await;
    {
      let inner = space.inner.lock().unwrap();
      if inner.built.is_some() {
        return Ok(());
      }
      if inner.failed_builds != failed_before
        && let Some(error) = &inner.last_failure
      {
        return Err(error.clone());
      }
    }
    let (index, space) = (self.clone(), space.clone());
    tokio::spawn(async move {
      let _guard = guard;
      index.build(&space).await
    })
    .await
    .map_err(|e| StoreError::Transport(format!("the index build stopped: {e}")))?
  }

  async fn build(self: &Arc<Self>, space: &Arc<Space>) -> Result<(), StoreError> {
    let started = Instant::now();
    space.inner.lock().unwrap().dirty.clear();
    let entries = match self.read_all(space).await {
      Ok(entries) => entries,
      Err(e) => {
        log::error(CONTEXT, &format!("Index not built err=\"{e}\""));
        let mut inner = space.inner.lock().unwrap();
        inner.failed_builds += 1;
        inner.last_failure = Some(e.clone());
        return Err(e);
      }
    };
    let objects = entries.len();
    let dirty = {
      let built = Built::new(entries);
      for (key, entry) in &built.entries {
        built.teach_group(&self.groups, &space.prefix, key, Some(entry), started);
      }
      let mut inner = space.inner.lock().unwrap();
      inner.built = Some(built);
      inner.last_failure = None;
      inner.last_scan = Instant::now();
      std::mem::take(&mut inner.dirty)
    };
    let changed = dirty.len();
    self.read_again(space, dirty).await;
    log::log(
      CONTEXT,
      &format!(
        "Index built objects={objects} read_again={changed} elapsed_ms={}",
        started.elapsed().as_millis()
      ),
    );
    Ok(())
  }

  async fn read_all(&self, space: &Space) -> Result<BTreeMap<Arc<str>, Entry>, StoreError> {
    let scan = self.scan(&space.prefix).await?;
    let mut entries: BTreeMap<Arc<str>, Entry> = scan
      .listed
      .into_iter()
      .map(|(key, entry)| (key.into(), entry))
      .collect();
    let mut reads = futures_util::stream::iter(scan.heads)
      .map(|key| async move {
        self
          .read(&space.prefix, &key)
          .await
          .map(|entry| (key, entry))
      })
      .buffer_unordered(READS);
    while let Some((key, entry)) = reads.try_next().await? {
      if let Some(entry) = entry {
        entries.insert(key.into(), entry);
      }
    }
    Ok(entries)
  }

  /// Lists what a namespace tracks, without listing any profile's files.
  async fn scan(&self, prefix: &str) -> Result<Scan, StoreError> {
    let (_, teams) = self.list(&format!("{prefix}{TEAMS}"), true).await?;
    let mut scan = Scan::default();
    for scope in std::iter::once(prefix.to_string()).chain(teams) {
      self.scan_scope(prefix, &scope, &mut scan).await?;
    }
    Ok(scan)
  }

  async fn scan_scope(&self, prefix: &str, scope: &str, scan: &mut Scan) -> Result<(), StoreError> {
    let folder = |name: &str| format!("{scope}{name}");
    let folders = CONFIG_FOLDERS.map(folder);
    let (profiles, tombstones) = (folder(PROFILES), folder(TOMBSTONES));
    let (configs, ((_, profiles), (tombstones, _))) = try_join(
      try_join_all(folders.iter().map(|folder| self.list(folder, true))),
      try_join(self.list(&profiles, true), self.list(&tombstones, false)),
    )
    .await?;
    let relative = |key: &str| key.get(prefix.len()..).unwrap_or("").to_string();
    scan.heads.extend(
      configs
        .iter()
        .flat_map(|(objects, _)| objects)
        .map(|object| relative(&object.key))
        .filter(|key| is_tracked(key)),
    );
    for profile in profiles {
      let root = relative(&profile);
      scan.heads.extend(
        PROFILE_OBJECTS
          .iter()
          .map(|name| format!("{root}{name}"))
          .filter(|key| is_tracked(key)),
      );
    }
    scan.listed.extend(
      tombstones
        .into_iter()
        .map(|object| (relative(&object.key), Entry::listed(object)))
        .filter(|(key, _)| is_tracked(key)),
    );
    Ok(())
  }

  /// Every object and common prefix under `prefix`.
  async fn list(
    &self,
    prefix: &str,
    folders: bool,
  ) -> Result<(Vec<ListObject>, BTreeSet<String>), StoreError> {
    let (mut objects, mut prefixes) = (Vec::new(), BTreeSet::new());
    let mut token = None;
    loop {
      let page = self
        .store
        .list_objects_v2(&ListInput {
          prefix: Some(prefix.to_string()),
          max_keys: Some("1000".to_string()),
          continuation_token: token,
          delimiter: folders.then(|| "/".to_string()),
          start_after: None,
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

  // --- reading -----------------------------------------------------------------

  async fn read(&self, prefix: &str, key: &str) -> Result<Option<Entry>, StoreError> {
    let _permit = self.reads.acquire().await;
    match self.store.head_object(&format!("{prefix}{key}")).await {
      Ok(head) => Ok(Some(Entry::of(key, &head))),
      Err(StoreError::NotFound) => Ok(None),
      Err(e) => Err(e),
    }
  }

  async fn read_again(self: &Arc<Self>, space: &Arc<Space>, keys: BTreeSet<String>) {
    futures_util::stream::iter(keys)
      .for_each_concurrent(READS, |key| async move {
        if !self.read_key(space, &key).await {
          // The write is made, so somebody has to see it.
          self.watch_key(space, key);
        }
      })
      .await;
  }

  /// Whether the read answered, or is left to the build under way.
  async fn read_key(&self, space: &Space, key: &str) -> bool {
    let Some(began) = space.begin_read(key) else {
      return true;
    };
    match self.read(&space.prefix, key).await {
      Ok(entry) => {
        space.end_read(&self.groups, key, began, Ok(entry));
        true
      }
      Err(e) => {
        space.end_read(&self.groups, key, began, Err(()));
        log::warn(CONTEXT, &format!("Changed object not read err=\"{e}\""));
        false
      }
    }
  }

  fn watch_key(self: &Arc<Self>, space: &Arc<Space>, key: String) {
    let (id, watched) = {
      let mut inner = space.inner.lock().unwrap();
      if inner.watchers.len() >= MAX_WATCHERS && !inner.watchers.contains_key(&key) {
        return;
      }
      let id = inner.ticket();
      (id, inner.watchers.insert(key.clone(), id).is_some())
    };
    tokio::spawn(watch_writes(
      Arc::downgrade(self),
      Arc::downgrade(space),
      key,
      id,
      watched,
    ));
  }

  /// Records what changed since the last pass without this server seeing it.
  async fn rescan(self: &Arc<Self>, space: &Arc<Space>) {
    let scan = match self.scan(&space.prefix).await {
      Ok(scan) => scan,
      Err(e) => {
        log::warn(CONTEXT, &format!("Namespace not listed again err=\"{e}\""));
        return;
      }
    };
    let keys = {
      let mut inner = space.inner.lock().unwrap();
      inner.last_scan = Instant::now();
      let Some(built) = &inner.built else {
        return;
      };
      let mut keys: BTreeSet<String> = scan.heads.into_iter().collect();
      let mut unchanged = HashSet::new();
      for (key, listed) in scan.listed {
        match built.entries.get(key.as_str()) {
          Some(known) if same_etag(known.etag.as_deref(), listed.etag.as_deref()) => {
            unchanged.insert(key);
          }
          _ => {
            keys.insert(key);
          }
        }
      }
      keys.extend(
        built
          .entries
          .keys()
          .filter(|key| !unchanged.contains(key.as_ref()))
          .map(|key| key.to_string()),
      );
      keys
    };
    self.read_again(space, keys).await;
  }
}

/// Lists a namespace again while somebody listens, and drops its index once
/// nobody used it for a while.
async fn maintain(index: Weak<Index>, space: Weak<Space>) {
  loop {
    tokio::time::sleep(MAINTAIN_EVERY).await;
    let (Some(index), Some(space)) = (index.upgrade(), space.upgrade()) else {
      return;
    };
    if space.closed() || index.drop_idle(&space) {
      return;
    }
    let due = {
      let inner = space.inner.lock().unwrap();
      inner.built.is_some() && inner.subscribers > 0 && inner.last_scan.elapsed() >= RESCAN_EVERY
    };
    if due {
      index.rescan(&space).await;
    }
  }
}

/// Reads `key` now and then until it changes or the time is up. `watched`:
/// an earlier URL was still being watched, so what it wrote is read first and
/// is not taken for this one's write.
async fn watch_writes(index: Weak<Index>, space: Weak<Space>, key: String, id: u64, watched: bool) {
  let started = Instant::now();
  let later =
    (WATCH_AT[WATCH_AT.len() - 1] + WATCH_EVERY..=WATCH_FOR).step_by(WATCH_EVERY as usize);
  let mut before = None;
  for at in watched
    .then_some(0)
    .into_iter()
    .chain(WATCH_AT)
    .chain(later)
  {
    if before.is_none()
      && at > 0
      && let Some(space) = space.upgrade()
    {
      before = space.entry(&key);
    }
    tokio::time::sleep_until(started + Duration::from_secs(at)).await;
    let (Some(index), Some(space)) = (index.upgrade(), space.upgrade()) else {
      return;
    };
    if space.closed() || space.inner.lock().unwrap().watchers.get(&key) != Some(&id) {
      return;
    }
    let changed = || before.is_some() && space.entry(&key) != before;
    if changed() {
      break;
    }
    index.read_key(&space, &key).await;
    if changed() {
      break;
    }
  }
  if let Some(space) = space.upgrade() {
    let mut inner = space.inner.lock().unwrap();
    if inner.watchers.get(&key) == Some(&id) {
      inner.watchers.remove(&key);
    }
  }
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
