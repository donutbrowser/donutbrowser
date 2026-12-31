//! What each row of a table becomes, worked out before anything is written.
//!
//! What leaves this module for the window never holds a proxy login, a cookie
//! or a 2FA key, and no error names the value it refuses.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::columns::{filled_width, Columns};
use super::read::Row;
use crate::browser::ProxySettings;
use crate::cookie_manager::UnifiedCookie;
use crate::cookie_paste::{detect_format, IssueSeverity, PasteFormat};
use crate::proxy_manager::{ParsedProxyLine, ProxyManager, ProxyParseResult};

/// The longest name, group or external ID. A longer one is most likely another
/// column.
const MAX_TEXT_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
  Create,
  /// A profile with its external ID exists.
  Skip,
  Fail,
}

/// A proxy or group, and whether this row is the first to need a new one.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
  pub label: String,
  pub is_new: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieCount {
  pub count: usize,
  /// Expired or broken ones, which the import leaves out.
  pub left_out: usize,
}

/// A row as the window shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowPreview {
  pub row: usize,
  pub name: String,
  pub outcome: Outcome,
  /// Why it fails: an error code JSON.
  pub error: Option<String>,
  pub proxy: Option<Linked>,
  pub group: Option<Linked>,
  pub cookies: Option<CookieCount>,
  pub has_totp: bool,
  pub tags: Vec<String>,
  pub note: Option<String>,
  pub external_id: Option<String>,
}

/// A row that becomes a profile. Secrets stay in the table's cells until the
/// row is written.
#[derive(Debug, Clone)]
pub struct Draft {
  pub name: String,
  pub proxy: Option<ProxySettings>,
  pub group: Option<String>,
  pub tags: Vec<String>,
  pub note: Option<String>,
  pub external_id: Option<String>,
}

pub struct Planned {
  pub preview: RowPreview,
  /// `None` for a row that is skipped or fails.
  pub draft: Option<Draft>,
}

/// What is in the app before the import.
#[derive(Default)]
pub struct Existing {
  /// Lowercase profile names.
  pub names: HashSet<String>,
  pub external_ids: HashSet<String>,
  /// Lowercase group names, with the ids.
  pub groups: HashMap<String, String>,
  /// By `proxy_key`, with the ids.
  pub proxies: HashMap<String, String>,
}

/// What the member's rules allow. Each is asked with the group a profile goes
/// to: `None` for no group, `Some(None)` for a new one.
pub struct Allowed<'a> {
  pub new_shared: bool,
  pub new_profile_in: &'a dyn Fn(Option<Option<&str>>) -> bool,
}

pub struct Options<'a> {
  pub columns: &'a Columns,
  /// The site of cookies that are only `name=value`.
  pub cookie_site: Option<&'a str>,
  /// "Profile {n}" in the language of the app.
  pub default_name: &'a str,
  /// Columns a row can fill. A cell past them means a separator or a quote is
  /// wrong, and its values can be in the wrong columns.
  pub width: usize,
}

fn code(code: &str) -> String {
  crate::backend_error(code)
}

fn code_for_row(code: &str, row: usize) -> String {
  serde_json::json!({ "code": code, "params": { "row": row.to_string() } }).to_string()
}

/// The text of a cell on one line.
fn one_line(cell: &str) -> String {
  cell.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn cell(row: &Row, column: Option<usize>) -> &str {
  column
    .and_then(|index| row.cells.get(index))
    .map_or("", |cell| cell.trim())
}

/// Works out all rows in order. A new proxy, group or name of one row counts
/// for the rows after it.
pub fn plan(
  rows: &[Row],
  options: &Options,
  existing: &Existing,
  allowed: &Allowed,
) -> Vec<Planned> {
  let mut planner = Planner {
    options,
    existing,
    allowed,
    names: HashMap::new(),
    external_ids: HashMap::new(),
    groups: HashSet::new(),
    proxies: HashSet::new(),
    // A generated name also leaves out the names later rows ask for.
    asked_names: rows
      .iter()
      .map(|row| one_line(cell(row, options.columns.name)).to_lowercase())
      .collect(),
    next_number: 1,
  };
  rows.iter().map(|row| planner.row(row)).collect()
}

struct Planner<'a> {
  options: &'a Options<'a>,
  existing: &'a Existing,
  allowed: &'a Allowed<'a>,
  /// The names and external IDs of earlier rows, with the row numbers.
  names: HashMap<String, usize>,
  external_ids: HashMap<String, usize>,
  groups: HashSet<String>,
  proxies: HashSet<String>,
  asked_names: HashSet<String>,
  next_number: usize,
}

impl Planner<'_> {
  fn row(&mut self, row: &Row) -> Planned {
    let columns = self.options.columns;
    let text = |column| Some(one_line(cell(row, column))).filter(|text| !text.is_empty());
    let mut preview = RowPreview {
      row: row.number,
      name: shortened(text(columns.name).unwrap_or_default()),
      outcome: Outcome::Fail,
      error: None,
      proxy: None,
      group: None,
      cookies: None,
      has_totp: false,
      tags: Vec::new(),
      note: None,
      external_id: text(columns.external_id).map(shortened),
    };
    let known =
      text(columns.external_id).is_some_and(|id| self.existing.external_ids.contains(&id));
    if known {
      preview.outcome = Outcome::Skip;
      return Planned {
        preview,
        draft: None,
      };
    }
    match self.draft(row, &mut preview) {
      Ok(draft) => {
        preview.outcome = Outcome::Create;
        Planned {
          preview,
          draft: Some(draft),
        }
      }
      Err(error) => {
        preview.error = Some(error);
        Planned {
          preview,
          draft: None,
        }
      }
    }
  }

  fn draft(&mut self, row: &Row, preview: &mut RowPreview) -> Result<Draft, String> {
    let columns = self.options.columns;
    if filled_width(row) > self.options.width {
      return Err(code("TABLE_ROW_SHIFTED"));
    }
    let text = |column| -> Result<Option<String>, String> {
      let text = one_line(cell(row, column));
      if text.chars().count() > MAX_TEXT_CHARS {
        return Err(
          serde_json::json!({
            "code": "TABLE_VALUE_TOO_LONG",
            "params": { "max": MAX_TEXT_CHARS.to_string() }
          })
          .to_string(),
        );
      }
      Ok(Some(text).filter(|text| !text.is_empty()))
    };
    let name = text(columns.name)?;
    let group = text(columns.group)?;
    let external_id = text(columns.external_id)?;
    let tags = split_tags(cell(row, columns.tags));
    let note = Some(cell(row, columns.note).to_string()).filter(|note| !note.is_empty());
    let (proxy_cell, cookie_cell, totp_cell) = (
      cell(row, columns.proxy),
      cell(row, columns.cookies),
      cell(row, columns.totp),
    );
    if name.is_none()
      && group.is_none()
      && external_id.is_none()
      && tags.is_empty()
      && note.is_none()
      && [proxy_cell, cookie_cell, totp_cell]
        .iter()
        .all(|cell| cell.is_empty())
    {
      return Err(code("TABLE_ROW_EMPTY"));
    }

    if let Some(first) = external_id
      .as_ref()
      .and_then(|id| self.external_ids.get(id))
    {
      return Err(code_for_row("TABLE_ID_REPEATED", *first));
    }
    if let Some(name) = &name {
      let key = name.to_lowercase();
      if self.existing.names.contains(&key) {
        return Err(
          serde_json::json!({ "code": "PROFILE_NAME_EXISTS", "params": { "name": name } })
            .to_string(),
        );
      }
      if let Some(first) = self.names.get(&key) {
        return Err(code_for_row("TABLE_NAME_REPEATED", *first));
      }
    }

    preview.tags.clone_from(&tags);
    preview.note.clone_from(&note);

    let known_group = group
      .as_ref()
      .and_then(|name| self.existing.groups.get(&name.to_lowercase()));
    if let Some(name) = &group {
      preview.group = Some(Linked {
        label: name.clone(),
        is_new: known_group.is_none() && !self.groups.contains(&name.to_lowercase()),
      });
    }

    let proxy = if proxy_cell.is_empty() {
      None
    } else {
      Some(parse_proxy(proxy_cell)?)
    };
    let new_proxy_key = proxy
      .as_ref()
      .map(proxy_key)
      .filter(|key| !self.existing.proxies.contains_key(key));
    if let Some(proxy) = &proxy {
      preview.proxy = Some(Linked {
        label: proxy_label(proxy),
        is_new: new_proxy_key
          .as_ref()
          .is_some_and(|key| !self.proxies.contains(key)),
      });
    }

    if !cookie_cell.is_empty() {
      let (_, count) = parse_cookies(cookie_cell, self.options.cookie_site)?;
      preview.cookies = Some(count);
    }
    if !totp_cell.is_empty() {
      crate::totp::TotpKey::parse(totp_cell).map_err(|_| code("TOTP_KEY_INVALID"))?;
      preview.has_totp = true;
    }

    let new_group = group.is_some() && known_group.is_none();
    let into = group.as_ref().map(|_| known_group.map(String::as_str));
    if !(self.allowed.new_profile_in)(into)
      || ((new_group || new_proxy_key.is_some()) && !self.allowed.new_shared)
    {
      return Err(crate::team_rules::denied(crate::team_rights::Right::Create));
    }

    // Only a row that will be made takes its name, ID, proxy and group.
    let name = name.unwrap_or_else(|| self.free_name());
    preview.name.clone_from(&name);
    self.names.insert(name.to_lowercase(), row.number);
    if let Some(id) = &external_id {
      self.external_ids.insert(id.clone(), row.number);
    }
    self
      .groups
      .extend(group.as_ref().map(|name| name.to_lowercase()));
    self.proxies.extend(new_proxy_key);
    Ok(Draft {
      name,
      proxy,
      group,
      tags,
      note,
      external_id,
    })
  }

  fn free_name(&mut self) -> String {
    loop {
      let name = self
        .options
        .default_name
        .replace("{n}", &self.next_number.to_string());
      self.next_number += 1;
      let key = name.to_lowercase();
      if !self.existing.names.contains(&key)
        && !self.names.contains_key(&key)
        && !self.asked_names.contains(&key)
      {
        return name;
      }
    }
  }
}

fn shortened(text: String) -> String {
  if text.chars().count() <= MAX_TEXT_CHARS {
    return text;
  }
  text.chars().take(MAX_TEXT_CHARS).chain(['…']).collect()
}

fn split_tags(cell: &str) -> Vec<String> {
  let mut tags: Vec<String> = Vec::new();
  for tag in cell.split([',', ';', '\n']).map(one_line) {
    if !tag.is_empty() && !tags.contains(&tag) {
      tags.push(tag);
    }
  }
  tags
}

/// The proxy of a cell, in each form the proxy import reads.
pub fn parse_proxy(cell: &str) -> Result<ProxySettings, String> {
  let invalid = || code("TABLE_PROXY_INVALID");
  let parsed = match <[_; 1]>::try_from(ProxyManager::parse_txt_proxies(cell)) {
    Ok([ProxyParseResult::Parsed(parsed)]) => parsed,
    Ok([ProxyParseResult::Ambiguous { line, .. }]) => {
      by_host(&line).ok_or_else(|| code("TABLE_PROXY_AMBIGUOUS"))?
    }
    _ => return Err(invalid()),
  };
  let settings = ProxyManager::normalize_proxy_settings(ProxySettings {
    proxy_type: parsed.proxy_type,
    host: parsed.host,
    port: parsed.port,
    username: parsed.username.filter(|name| !name.is_empty()),
    password: parsed.password.filter(|password| !password.is_empty()),
    vless_uri: parsed.vless_uri,
    via: None,
  })
  .map_err(|_| invalid())?;
  let host_ok = !settings.host.is_empty() && !settings.host.contains(char::is_whitespace);
  if !host_ok || settings.port == 0 {
    return Err(invalid());
  }
  Ok(settings)
}

/// A line of four parts with a number in both port places, read by the part
/// that looks like a host. `None` when both or neither do.
fn by_host(line: &str) -> Option<ParsedProxyLine> {
  let (scheme, body) = line.split_once("://").unwrap_or(("http", line));
  let parts: Vec<&str> = body.split(':').collect();
  let [a, b, c, d] = parts.as_slice() else {
    return None;
  };
  let (host, port, user, password) = match (is_host(a), is_host(c)) {
    (true, false) => (a, b, c, d),
    (false, true) => (c, d, a, b),
    _ => return None,
  };
  let url = format!(
    "{scheme}://{}:{}@{host}:{port}",
    urlencoding::encode(user),
    urlencoding::encode(password)
  );
  match ProxyManager::parse_txt_proxies(&url).pop()? {
    ProxyParseResult::Parsed(parsed) => Some(parsed),
    _ => None,
  }
}

fn is_host(part: &str) -> bool {
  part == "localhost"
    || part.parse::<std::net::Ipv4Addr>().is_ok()
    || part
      .rsplit_once('.')
      .is_some_and(|(_, top)| top.len() > 1 && top.chars().all(char::is_alphabetic))
}

/// What makes two proxies the same one.
pub fn proxy_key(settings: &ProxySettings) -> String {
  serde_json::json!([
    settings.proxy_type.to_lowercase(),
    settings.host.to_lowercase(),
    settings.port,
    settings.username.as_deref().unwrap_or(""),
    settings.password.as_deref().unwrap_or(""),
    // The part after `#` is only the link's name.
    settings
      .vless_uri
      .as_deref()
      .map(|uri| uri.split_once('#').map_or(uri, |(link, _)| link)),
  ])
  .to_string()
}

fn proxy_label(settings: &ProxySettings) -> String {
  format!(
    "{}://{}:{}",
    settings.proxy_type, settings.host, settings.port
  )
}

/// The cookies of a cell that the import writes, in each format the cookie
/// paste reads.
pub fn parse_cookies(
  cell: &str,
  site: Option<&str>,
) -> Result<(Vec<UnifiedCookie>, CookieCount), String> {
  let parsed = crate::cookie_paste::parse_paste(cell, site);
  if parsed.site_required {
    return Err(code("TABLE_COOKIES_NEED_SITE"));
  }
  if parsed.cookies.is_empty() {
    return Err(code("TABLE_COOKIES_INVALID"));
  }
  let broken = parsed
    .issues
    .iter()
    .filter(|issue| issue.severity == IssueSeverity::Error)
    .count();
  let now = crate::proxy_manager::now_secs() as i64;
  let usable: Vec<UnifiedCookie> = parsed
    .cookies
    .into_iter()
    .filter(|cookie| cookie.expires == 0 || cookie.expires > now)
    .collect();
  if usable.is_empty() {
    return Err(code("TABLE_COOKIES_EXPIRED"));
  }
  let count = CookieCount {
    count: usable.len(),
    left_out: broken + parsed.expired_count,
  };
  Ok((usable, count))
}

pub fn is_proxy(cell: &str) -> bool {
  parse_proxy(cell).is_ok()
}

pub fn is_totp_link(cell: &str) -> bool {
  cell.starts_with("otpauth://")
}

pub fn is_cookie_export(cell: &str) -> bool {
  matches!(
    detect_format(cell),
    Some(PasteFormat::Json | PasteFormat::Netscape)
  )
}

/// Whether a cell of the first row can hold a secret, so it is not shown as
/// the title of its column.
pub fn may_be_secret(cell: &str) -> bool {
  cell.chars().count() > 60
    || cell.contains("://")
    || cell.contains('=')
    || cell.starts_with(['[', '{'])
    || is_proxy(cell)
    || (cell.chars().count() >= 16
      && !cell.contains(' ')
      && crate::totp::TotpKey::parse(cell).is_ok())
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
