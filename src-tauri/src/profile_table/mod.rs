//! Profiles from a table: a spreadsheet with one account per row.
//!
//! The table is read once and stays in this process. The window gets only
//! what `rows` says about each row, never a proxy login, a cookie or a 2FA
//! key. A row becomes a profile whole or not at all, and a second run leaves
//! out the rows that are already profiles.

mod columns;
mod read;
mod rows;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::profile::{BrowserProfile, ProfileManager};
use crate::team_rights::{Right, NO_GROUP};
use columns::Columns;
use read::Row;
use rows::{Allowed, Draft, Existing, Options, Outcome, RowPreview};

const PROGRESS_EVERY: Duration = Duration::from_millis(150);

struct Table {
  id: String,
  rows: Vec<Row>,
  cancel: AtomicBool,
  /// The index of each row that is a profile now.
  made: Mutex<HashSet<usize>>,
  /// The rows the last run did not import, without the skipped ones.
  left: Mutex<Vec<usize>>,
}

/// The one open table. The page shows one at a time.
static OPEN: Mutex<Option<Arc<Table>>> = Mutex::new(None);
static IMPORTING: AtomicBool = AtomicBool::new(false);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn code(code: &str) -> String {
  crate::backend_error(code)
}

fn open_table(table_id: &str) -> Result<Arc<Table>, String> {
  locked(&OPEN)
    .clone()
    .filter(|table| table.id == table_id)
    .ok_or_else(|| code("TABLE_NOT_OPEN"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum TableSource {
  File { path: std::path::PathBuf },
  Text { text: String },
}

/// How to read the open table. What is left out is worked out from it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableSettings {
  #[serde(default)]
  has_header: Option<bool>,
  #[serde(default)]
  columns: Option<Columns>,
  #[serde(default)]
  cookie_site: Option<String>,
  /// "Profile {n}" in the language of the app.
  default_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePreview {
  table_id: String,
  has_header: bool,
  columns: Columns,
  /// The title of each column, `None` where it has none.
  titles: Vec<Option<String>>,
  rows: Vec<RowPreview>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RowStatus {
  Created,
  Skipped,
  Failed,
  Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowResult {
  row: usize,
  name: String,
  status: RowStatus,
  /// Why it failed: an error code JSON.
  error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TableProgress {
  table_id: String,
  done: usize,
  total: usize,
}

/// The table under some settings.
struct Reading<'a> {
  has_header: bool,
  columns: Columns,
  width: usize,
  titles: Vec<Option<String>>,
  /// The rows under the header, and the index of the first one.
  body: &'a [Row],
  body_starts: usize,
}

impl Table {
  fn new(rows: Vec<Row>) -> Self {
    Self {
      id: uuid::Uuid::new_v4().to_string(),
      rows,
      cancel: AtomicBool::new(false),
      made: Mutex::default(),
      left: Mutex::default(),
    }
  }

  fn read(&self, settings: &TableSettings) -> Reading<'_> {
    let first = self.rows.first();
    let has_header = settings
      .has_header
      .unwrap_or_else(|| first.is_some_and(|row| columns::known_headers(&row.cells) > 0));
    let body_starts = usize::from(has_header);
    let body = self.rows.get(body_starts..).unwrap_or_default();
    let header = first.filter(|_| has_header);
    let width = match header {
      Some(header) => columns::filled_width(header).max(columns::usual_width(body)),
      None => columns::width(body),
    };
    let columns = match (&settings.columns, header) {
      (Some(columns), _) => columns.clone(),
      (None, Some(header)) => Columns::from_headers(&header.cells),
      (None, None) => Columns::from_cells(body),
    };
    let titles = (0..width)
      .map(|index| {
        header
          .and_then(|header| header.cells.get(index))
          .map(|title| title.trim())
          .filter(|title| !title.is_empty() && !rows::may_be_secret(title))
          .map(str::to_string)
      })
      .collect();
    Reading {
      has_header,
      columns: columns.within(width),
      width,
      titles,
      body,
      body_starts,
    }
  }
}

impl Existing {
  fn load() -> Result<Self, String> {
    let profiles = ProfileManager::instance()
      .list_profiles()
      .map_err(|e| crate::wrap_backend_error(e, "Failed to list profiles"))?;
    let groups = locked(&crate::group_manager::GROUP_MANAGER)
      .get_all_groups()
      .map_err(|e| crate::wrap_backend_error(e, "Failed to read groups"))?;
    let proxies = crate::proxy_manager::PROXY_MANAGER.get_stored_proxies();
    Ok(Self {
      names: profiles.iter().map(|p| p.name.to_lowercase()).collect(),
      external_ids: profiles.into_iter().filter_map(|p| p.external_id).collect(),
      groups: groups
        .into_iter()
        .map(|group| (group.name.to_lowercase(), group.id))
        .collect(),
      proxies: proxies
        .into_iter()
        // The settings of these change by themselves.
        .filter(|proxy| {
          !proxy.is_cloud_managed && !proxy.is_cloud_derived && proxy.dynamic_proxy_url.is_none()
        })
        .map(|proxy| (rows::proxy_key(&proxy.proxy_settings), proxy.id))
        .collect(),
    })
  }
}

fn may_create_in(group: Option<Option<&str>>) -> bool {
  // A new group has no rules of its own yet, so the team's decide.
  let group = match group {
    None => Some(NO_GROUP),
    Some(existing) => existing,
  };
  crate::team_rules::may_shared(Right::Create, group)
}

fn plan(
  rows: &[Row],
  reading: &Reading,
  settings: &TableSettings,
  existing: &Existing,
) -> Vec<rows::Planned> {
  rows::plan(
    rows,
    &Options {
      columns: &reading.columns,
      cookie_site: settings.cookie_site.as_deref(),
      default_name: &settings.default_name,
      width: reading.width,
    },
    existing,
    &Allowed {
      new_shared: crate::team_rules::may_shared(Right::Create, None),
      new_profile_in: &may_create_in,
    },
  )
}

fn preview(table: &Table, settings: &TableSettings) -> Result<TablePreview, String> {
  let existing = Existing::load()?;
  let reading = table.read(settings);
  let rows = plan(reading.body, &reading, settings, &existing);
  Ok(TablePreview {
    table_id: table.id.clone(),
    has_header: reading.has_header,
    columns: reading.columns,
    titles: reading.titles,
    rows: rows.into_iter().map(|row| row.preview).collect(),
  })
}

/// Writes rows as profiles, and the proxies and groups they need.
struct Writer {
  existing: Existing,
  proxy_names: HashSet<String>,
  version: String,
  new_proxies: usize,
  new_groups: usize,
}

impl Writer {
  fn new(existing: Existing) -> Result<Self, String> {
    let version = crate::profile_templates::latest_wayfern_version().ok_or_else(|| {
      serde_json::json!({ "code": "BROWSER_NOT_DOWNLOADED", "params": { "browser": "Wayfern" } })
        .to_string()
    })?;
    Ok(Self {
      existing,
      proxy_names: crate::proxy_manager::PROXY_MANAGER
        .get_stored_proxies()
        .into_iter()
        .map(|proxy| proxy.name)
        .collect(),
      version,
      new_proxies: 0,
      new_groups: 0,
    })
  }

  fn group(&mut self, name: &str) -> Result<String, String> {
    let key = name.to_lowercase();
    if let Some(id) = self.existing.groups.get(&key) {
      return Ok(id.clone());
    }
    let group = locked(&crate::group_manager::GROUP_MANAGER)
      .add_group(name.to_string())
      .map_err(|e| crate::wrap_backend_error(e, "Failed to create group"))?;
    self.new_groups += 1;
    self.existing.groups.insert(key, group.id.clone());
    Ok(group.id)
  }

  /// The stored proxy with these settings, or a new one named after the
  /// profile that brings it.
  fn proxy(
    &mut self,
    settings: crate::browser::ProxySettings,
    profile_name: &str,
  ) -> Result<String, String> {
    let key = rows::proxy_key(&settings);
    if let Some(id) = self.existing.proxies.get(&key) {
      return Ok(id.clone());
    }
    let name = std::iter::once(profile_name.to_string())
      .chain((2..).map(|n| format!("{profile_name} ({n})")))
      .find(|name| !self.proxy_names.contains(name))
      .unwrap_or_default();
    let proxy = crate::proxy_manager::PROXY_MANAGER
      .add_stored_proxy(name.clone(), settings)
      .map_err(|_| code("TABLE_PROXY_INVALID"))?;
    self.new_proxies += 1;
    self.proxy_names.insert(name);
    self.existing.proxies.insert(key, proxy.id.clone());
    Ok(proxy.id)
  }

  fn profile(
    &mut self,
    row: &Row,
    draft: Draft,
    columns: &Columns,
    cookie_site: Option<&str>,
  ) -> Result<(), String> {
    let group_id = draft.group.map(|name| self.group(&name)).transpose()?;
    let proxy_id = draft
      .proxy
      .map(|settings| self.proxy(settings, &draft.name))
      .transpose()?;
    let id = uuid::Uuid::new_v4();
    let now = crate::proxy_manager::now_secs();
    let profile = BrowserProfile {
      id,
      name: draft.name,
      browser: "wayfern".to_string(),
      version: self.version.clone(),
      release_type: crate::profile::types::default_release_type(),
      proxy_id,
      group_id,
      tags: draft.tags,
      note: draft.note,
      external_id: draft.external_id,
      // No device yet: the first launch makes it, through the profile's own
      // proxy. Making all of them now would spend the hourly allowance.
      wayfern_config: Some(crate::wayfern_manager::WayfernConfig::default()),
      window_color: Some(crate::wayfern_manager::derive_profile_color(&id)),
      host_os: Some(crate::profile::types::get_host_os()),
      created_at: Some(now),
      updated_at: Some(now),
      ..Default::default()
    };
    let written = write_profile(
      &profile,
      rows::cell(row, columns.cookies),
      cookie_site,
      rows::cell(row, columns.totp),
    );
    if written.is_err() {
      let folder = ProfileManager::instance()
        .get_profiles_dir()
        .join(id.to_string());
      let _ = std::fs::remove_dir_all(folder);
      crate::profile_totp::forget_profile(&id.to_string());
    }
    written
  }
}

/// The profile comes last: it is not in the list before its cookies and 2FA
/// key are there.
fn write_profile(
  profile: &BrowserProfile,
  cookies: &str,
  cookie_site: Option<&str>,
  totp: &str,
) -> Result<(), String> {
  if !cookies.is_empty() {
    let (cookies, _) = rows::parse_cookies(cookies, cookie_site)?;
    crate::cookie_manager::CookieManager::write_to_new_profile(profile, &cookies)?;
  }
  if !totp.is_empty() {
    // The key's own label, else the profile's name.
    let id = profile.id.to_string();
    let label: String = profile.name.chars().take(60).collect();
    crate::profile_totp::add_unchecked(&id, "", totp)
      .or_else(|_| crate::profile_totp::add_unchecked(&id, &label, totp))?;
  }
  ProfileManager::instance()
    .add_in_batch(profile)
    .map_err(|e| crate::wrap_backend_error(e, "Failed to save profile"))
}

fn import(
  table: &Table,
  settings: &TableSettings,
  progress: impl Fn(usize, usize),
) -> Result<Vec<RowResult>, String> {
  let started = Instant::now();
  let existing = Existing::load()?;
  let reading = table.read(settings);
  let made = locked(&table.made).clone();
  // The rows an earlier run made are profiles now, not repeats.
  let (indexes, todo): (Vec<usize>, Vec<Row>) = reading
    .body
    .iter()
    .enumerate()
    .map(|(offset, row)| (reading.body_starts + offset, row))
    .filter(|(index, _)| !made.contains(index))
    .map(|(index, row)| (index, row.clone()))
    .unzip();
  let planned = plan(&todo, &reading, settings, &existing);
  let mut writer = Writer::new(existing)?;

  let total = todo.len();
  let mut results = Vec::with_capacity(total);
  let mut left = Vec::new();
  let mut told = Instant::now();
  progress(0, total);
  for ((index, row), planned) in indexes.into_iter().zip(&todo).zip(planned) {
    let mut result = RowResult {
      row: row.number,
      name: planned.preview.name,
      status: RowStatus::Failed,
      error: planned.preview.error,
    };
    if planned.preview.outcome == Outcome::Skip {
      result.status = RowStatus::Skipped;
    } else if let Some(draft) = planned.draft {
      if table.cancel.load(Ordering::SeqCst) {
        result.status = RowStatus::Cancelled;
      } else {
        match writer.profile(
          row,
          draft,
          &reading.columns,
          settings.cookie_site.as_deref(),
        ) {
          Ok(()) => {
            result.status = RowStatus::Created;
            locked(&table.made).insert(index);
          }
          Err(error) => result.error = Some(error),
        }
      }
    }
    if matches!(result.status, RowStatus::Failed | RowStatus::Cancelled) {
      left.push(index);
    }
    results.push(result);
    if told.elapsed() >= PROGRESS_EVERY {
      told = Instant::now();
      progress(results.len(), total);
    }
  }
  *locked(&table.left) = left;
  progress(total, total);

  ProfileManager::instance().batch_added();
  for (event, changed) in [
    ("proxies-changed", writer.new_proxies > 0),
    ("groups-changed", writer.new_groups > 0),
  ] {
    if changed {
      if let Err(e) = crate::events::emit_empty(event) {
        log::warn!("Event emit failed event={event} err=\"{e}\"");
      }
    }
  }
  let count = |status| results.iter().filter(|row| row.status == status).count();
  log::info!(
    "Profile table imported rows={total} created={} skipped={} failed={} cancelled={} new_proxies={} new_groups={} elapsed_ms={}",
    count(RowStatus::Created),
    count(RowStatus::Skipped),
    count(RowStatus::Failed),
    count(RowStatus::Cancelled),
    writer.new_proxies,
    writer.new_groups,
    started.elapsed().as_millis()
  );
  Ok(results)
}

async fn off_main_thread<T: Send + 'static>(
  work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(work)
    .await
    .map_err(|e| crate::wrap_backend_error(e, "Table task failed"))?
}

/// Read a table and work out what its rows become. It replaces the table that
/// was open.
#[tauri::command]
pub async fn open_profile_table(
  source: TableSource,
  settings: TableSettings,
) -> Result<TablePreview, String> {
  off_main_thread(move || {
    let table = Table::new(match source {
      TableSource::File { path } => read::from_file(&path)?,
      TableSource::Text { text } => read::from_text(&text)?,
    });
    let preview = preview(&table, &settings)?;
    *locked(&OPEN) = Some(Arc::new(table));
    Ok(preview)
  })
  .await
}

#[tauri::command]
pub async fn preview_profile_table(
  table_id: String,
  settings: TableSettings,
) -> Result<TablePreview, String> {
  let table = open_table(&table_id)?;
  off_main_thread(move || preview(&table, &settings)).await
}

/// Import the rows that are not profiles yet. One that fails does not stop
/// the others.
#[tauri::command]
pub async fn import_profile_table(
  table_id: String,
  settings: TableSettings,
) -> Result<Vec<RowResult>, String> {
  let table = open_table(&table_id)?;
  if IMPORTING.swap(true, Ordering::SeqCst) {
    return Err(code("TABLE_IMPORT_BUSY"));
  }
  table.cancel.store(false, Ordering::SeqCst);
  let done = off_main_thread(move || {
    import(&table, &settings, |done, total| {
      let progress = TableProgress {
        table_id: table.id.clone(),
        done,
        total,
      };
      if let Err(e) = crate::events::emit("profile-table-progress", progress) {
        log::debug!("Event emit failed event=profile-table-progress err=\"{e}\"");
      }
    })
  })
  .await;
  IMPORTING.store(false, Ordering::SeqCst);
  done
}

/// Stop the import of this table before its next row.
#[tauri::command]
pub fn cancel_profile_table_import(table_id: String) -> Result<(), String> {
  open_table(&table_id)?.cancel.store(true, Ordering::SeqCst);
  Ok(())
}

/// Save the rows the last import left out, as they were in the table.
#[tauri::command]
pub async fn save_profile_table_rest(
  table_id: String,
  path: std::path::PathBuf,
  settings: TableSettings,
) -> Result<(), String> {
  let table = open_table(&table_id)?;
  off_main_thread(move || {
    let header = table
      .rows
      .first()
      .filter(|_| table.read(&settings).has_header);
    let left = locked(&table.left).clone();
    let rows = left.iter().filter_map(|index| table.rows.get(*index));
    save(
      &path,
      &read::to_csv(
        header
          .into_iter()
          .chain(rows)
          .map(|row| row.cells.as_slice()),
      ),
    )
  })
  .await
}

/// Save a table that has only the header row.
#[tauri::command]
pub async fn save_sample_profile_table(
  path: std::path::PathBuf,
  headers: Vec<String>,
) -> Result<(), String> {
  off_main_thread(move || save(&path, &read::to_csv([headers.as_slice()]))).await
}

fn save(path: &std::path::Path, text: &str) -> Result<(), String> {
  std::fs::write(path, text).map_err(|e| {
    log::warn!("Profile table not saved err=\"{e}\"");
    code("TABLE_SAVE_FAILED")
  })?;
  crate::app_dirs::restrict_to_owner(path);
  Ok(())
}

/// Forget the table and the secrets in it.
#[tauri::command]
pub fn close_profile_table(table_id: String) {
  let mut open = locked(&OPEN);
  if open.as_ref().is_some_and(|table| table.id == table_id) {
    *open = None;
  }
}

#[cfg(test)]
#[path = "import_tests.rs"]
mod tests;
