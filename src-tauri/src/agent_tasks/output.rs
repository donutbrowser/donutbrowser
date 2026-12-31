//! Structured output: a routine names columns, its prompt asks for JSON with
//! those keys, and each run reports what it got as `data`: one object, or an
//! array of them when the task makes a list. The cloud keeps the rows; a batch
//! reads back as a table or a CSV file.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MAX_COLUMNS: usize = 20;
const MAX_COLUMN_NAME_CHARS: usize = 60;
/// The largest `data` object the cloud takes.
const MAX_DATA_BYTES: usize = 32 * 1024;
const MAX_VALUE_CHARS: usize = 2_000;
/// Rows of a list that are kept for each profile.
pub const MAX_ROWS: usize = 500;
/// The largest list the cloud takes.
const MAX_LIST_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ColumnKind {
  #[default]
  Text,
  Number,
  Bool,
  Url,
}

impl ColumnKind {
  /// How the prompt names the kind.
  pub fn words(self) -> &'static str {
    match self {
      Self::Text => "text",
      Self::Number => "number",
      Self::Bool => "true or false",
      Self::Url => "a web address",
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
  pub name: String,
  #[serde(rename = "type", default)]
  pub kind: ColumnKind,
  /// The sum over all rows means something. For the app only: the cloud does
  /// not know the field, and a routine's own columns come without it.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub count: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Output {
  #[serde(default)]
  pub columns: Vec<Column>,
}

/// The columns trimmed, named once each and at most `MAX_COLUMNS`; none is
/// no output at all.
pub fn checked(output: Option<Output>) -> Result<Option<Output>, String> {
  let Some(output) = output else {
    return Ok(None);
  };
  if output.columns.len() > MAX_COLUMNS {
    return Err(crate::backend_error("AGENT_ROUTINE_INVALID"));
  }
  let mut columns: Vec<Column> = Vec::with_capacity(output.columns.len());
  for column in output.columns {
    let name = column.name.trim().to_string();
    if name.is_empty() || name.chars().count() > MAX_COLUMN_NAME_CHARS {
      return Err(crate::backend_error("AGENT_ROUTINE_INVALID"));
    }
    if columns
      .iter()
      .any(|seen| seen.name.eq_ignore_ascii_case(&name))
    {
      return Err(crate::backend_error("AGENT_COLUMN_DUPLICATE"));
    }
    columns.push(Column {
      name,
      kind: column.kind,
      count: column.count,
    });
  }
  Ok((!columns.is_empty()).then_some(Output { columns }))
}

fn cut(text: &str) -> String {
  text.chars().take(MAX_VALUE_CHARS).collect()
}

fn number(value: &Value) -> Value {
  match value {
    Value::Number(_) => value.clone(),
    Value::String(text) => text
      .trim()
      .replace([',', ' '], "")
      .parse::<f64>()
      .ok()
      .filter(|n| n.is_finite())
      .map_or(Value::Null, Value::from),
    _ => Value::Null,
  }
}

fn boolean(value: &Value) -> Value {
  match value {
    Value::Bool(_) => value.clone(),
    Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
      "true" | "yes" | "y" | "1" => Value::Bool(true),
      "false" | "no" | "n" | "0" => Value::Bool(false),
      _ => Value::Null,
    },
    Value::Number(n) => n.as_f64().map_or(Value::Null, |n| Value::Bool(n != 0.0)),
    _ => Value::Null,
  }
}

/// `linde.example`, as pages and people write an address, also with a port.
fn is_plain_host(text: &str) -> bool {
  let host = match text.split_once(':') {
    Some((host, port)) if port.parse::<u16>().is_ok() => host,
    Some(_) => return false,
    None => text,
  };
  let is_label = |label: &str| {
    !label.is_empty()
      && !label.starts_with('-')
      && !label.ends_with('-')
      && label.chars().all(|c| c.is_alphanumeric() || c == '-')
  };
  // The last part has letters only, so a number such as 4.50 is no host.
  let is_end = |end: &str| {
    end.starts_with("xn--") || end.chars().count() > 1 && end.chars().all(char::is_alphabetic)
  };
  host
    .rsplit_once('.')
    .is_some_and(|(name, end)| is_end(end) && is_label(end) && name.split('.').all(is_label))
}

/// An address with its scheme as it came, or a plain host with `https://`.
fn web_address(text: &str) -> Option<String> {
  if super::cloud::is_web_url(text) {
    return Some(text.to_string());
  }
  let host = text.split(['/', '?', '#']).next().unwrap_or_default();
  if !is_plain_host(host) || text.contains(char::is_whitespace) {
    return None;
  }
  let url = format!("https://{text}");
  url::Url::parse(&url).is_ok().then_some(url)
}

fn coerce(value: &Value, kind: ColumnKind) -> Value {
  match (kind, value) {
    (_, Value::Null) => Value::Null,
    (ColumnKind::Number, _) => number(value),
    (ColumnKind::Bool, _) => boolean(value),
    (ColumnKind::Url, Value::String(text)) => {
      web_address(text.trim()).map_or(Value::Null, |url| Value::from(cut(&url)))
    }
    (ColumnKind::Url, _) => Value::Null,
    (ColumnKind::Text, Value::String(text)) => Value::from(cut(text)),
    (ColumnKind::Text, other) => Value::from(cut(&other.to_string())),
  }
}

/// What an object has for a column, by its name in any case.
fn value_of<'a>(object: &'a Map<String, Value>, column: &Column) -> Option<&'a Value> {
  object.get(&column.name).or_else(|| {
    object
      .iter()
      .find(|(key, _)| key.trim().eq_ignore_ascii_case(&column.name))
      .map(|(_, value)| value)
  })
}

/// Whether an object names a column that was asked for. One that names none is
/// something else the agent wrote down, such as an example.
pub fn answers(object: &Map<String, Value>, columns: &[Column]) -> bool {
  columns
    .iter()
    .any(|column| value_of(object, column).is_some())
}

/// The answer's object as the columns say: each column once, by its own
/// name, of its own kind, `null` where the answer had nothing. Without
/// columns, the object as it came. Never more than the cloud takes.
pub fn fit(object: &Map<String, Value>, columns: &[Column]) -> Map<String, Value> {
  let mut out = Map::new();
  if columns.is_empty() {
    for (key, value) in object.iter().take(MAX_COLUMNS) {
      out.insert(cut(key), coerce(value, ColumnKind::Text));
    }
  } else {
    for column in columns {
      let value = value_of(object, column).unwrap_or(&Value::Null);
      out.insert(column.name.clone(), coerce(value, column.kind));
    }
  }
  while serde_json::to_vec(&out).map_or(0, |bytes| bytes.len()) > MAX_DATA_BYTES {
    let Some(longest) = out
      .iter()
      .filter_map(|(key, value)| value.as_str().map(|text| (key.clone(), text.len())))
      .max_by_key(|(_, len)| *len)
      .map(|(key, _)| key)
    else {
      break;
    };
    out.insert(longest, Value::Null);
  }
  out
}

/// What an answer found: the object, or the array of a list.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
  pub value: Value,
  /// The list had more rows than these.
  pub more: bool,
}

/// The JSON of an answer, before it is fitted to the columns.
pub enum Read {
  One(Map<String, Value>),
  /// The rows, and whether the text ended before the list did.
  List(Vec<Map<String, Value>>, bool),
}

/// The rows of an array: every object that names an asked column. `None` for
/// an array of something else.
fn rows_of(items: Vec<Value>, columns: &[Column]) -> Option<Vec<Map<String, Value>>> {
  let empty = items.is_empty();
  let rows: Vec<_> = items
    .into_iter()
    .filter_map(|item| match item {
      Value::Object(object) if answers(&object, columns) => Some(object),
      _ => None,
    })
    .collect();
  (empty || !rows.is_empty()).then_some(rows)
}

/// The whole objects of a list that is not valid JSON: the answer ended inside
/// it, or it has one object on each line.
fn read_loose(body: &str, columns: &[Column]) -> Option<Read> {
  let array = body.starts_with('[');
  let mut rest = body.strip_prefix('[').unwrap_or(body);
  let mut items = Vec::new();
  let cut = loop {
    rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    if rest.is_empty() {
      break array;
    }
    if rest.starts_with(']') {
      break false;
    }
    let mut next = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
    match next.next() {
      Some(Ok(item)) => items.push(item),
      _ => break true,
    }
    rest = &rest[next.byte_offset()..];
  };
  if items.is_empty() {
    return None;
  }
  rows_of(items, columns).map(|rows| Read::List(rows, cut))
}

/// Read the body of a ```json``` block: an object, an array of them, or an
/// object around that array. `None` when it names no asked column.
pub fn read(body: &str, columns: &[Column]) -> Option<Read> {
  let body = body.trim();
  match serde_json::from_str::<Value>(body) {
    Ok(Value::Object(object)) if answers(&object, columns) => Some(Read::One(object)),
    Ok(Value::Object(object)) => {
      let mut lists = object.into_iter().filter_map(|(_, value)| match value {
        Value::Array(items) => Some(items),
        _ => None,
      });
      let (items, None) = (lists.next()?, lists.next()) else {
        return None;
      };
      rows_of(items, columns).map(|rows| Read::List(rows, false))
    }
    Ok(Value::Array(items)) => rows_of(items, columns).map(|rows| Read::List(rows, false)),
    Ok(_) => None,
    Err(_) => read_loose(body, columns),
  }
}

/// What was read, kept to the columns and to what the cloud takes.
pub fn found(read: Read, columns: &[Column]) -> Found {
  let (rows, cut) = match read {
    Read::One(object) => {
      return Found {
        value: Value::Object(fit(&object, columns)),
        more: false,
      }
    }
    Read::List(rows, cut) => (rows, cut),
  };
  let all = rows.len();
  let mut bytes = 0;
  let kept: Vec<Value> = rows
    .iter()
    .take(MAX_ROWS)
    .map(|row| Value::Object(fit(row, columns)))
    .take_while(|row| {
      bytes += serde_json::to_vec(row).map_or(0, |row| row.len() + 1);
      bytes <= MAX_LIST_BYTES
    })
    .collect();
  Found {
    // An agent that was asked for the first 500 stops there.
    more: cut || kept.len() < all || kept.len() == MAX_ROWS,
    value: Value::Array(kept),
  }
}

/// The rows of a task's data, whether it is one object or a list.
pub fn rows(data: &Value) -> Vec<&Map<String, Value>> {
  match data {
    Value::Object(object) => vec![object],
    Value::Array(items) => items.iter().filter_map(Value::as_object).collect(),
    _ => Vec::new(),
  }
}

/// The rows of a list as text, a line for each, for a place without a table.
pub fn list_text(data: &Value, columns: &[Column]) -> Option<String> {
  data.as_array()?;
  let lines: Vec<String> = rows(data)
    .into_iter()
    .map(|row| {
      columns
        .iter()
        .map(|column| cell(row.get(&column.name)))
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
    })
    .collect();
  Some(lines.join("\n"))
}

fn no_data() -> Value {
  Value::Object(Map::new())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TableRow {
  pub run_id: String,
  #[serde(default)]
  pub profile_id: Option<String>,
  #[serde(default)]
  pub status: String,
  #[serde(default)]
  pub finished_at: Option<String>,
  /// One object, or the array of a list.
  #[serde(default = "no_data")]
  pub data: Value,
  /// The list had more rows than these.
  #[serde(default)]
  pub data_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Table {
  /// The batch the rows are of; none when the routine has not run.
  #[serde(default)]
  pub batch_id: Option<String>,
  #[serde(default)]
  pub columns: Vec<Column>,
  #[serde(default)]
  pub rows: Vec<TableRow>,
}

fn table_url(routine_id: &str, resource: &str, batch_id: Option<&str>) -> Result<String, String> {
  let id = super::cloud::segment(routine_id, "AGENT_ROUTINE_NOT_FOUND")?;
  let mut url = format!("{}/routines/{id}/{resource}", super::cloud::base());
  if let Some(batch) = batch_id.map(str::trim).filter(|b| !b.is_empty()) {
    url.push_str("?batchId=");
    url.push_str(&urlencoding::encode(batch));
  }
  Ok(url)
}

/// One CSV field, quoted when it must be.
fn csv_field(text: &str) -> String {
  // A cell that starts like a formula would run as one in a spreadsheet.
  let text = if text.starts_with(['=', '+', '-', '@']) && text.parse::<f64>().is_err() {
    format!("'{text}")
  } else {
    text.to_string()
  };
  if text.contains([',', '"', '\n', '\r']) {
    format!("\"{}\"", text.replace('"', "\"\""))
  } else {
    text
  }
}

fn cell(value: Option<&Value>) -> String {
  match value {
    None | Some(Value::Null) => String::new(),
    Some(Value::String(text)) => text.clone(),
    Some(other) => other.to_string(),
  }
}

/// A table as CSV: profile, status, finished, then the columns. Each row of a
/// list is a line with its profile. A profile that found nothing has one.
pub fn to_csv(table: &Table, profile_name: impl Fn(&str) -> String) -> String {
  let mut lines = Vec::with_capacity(table.rows.len() + 1);
  let mut head = vec!["profile".to_string(), "status".into(), "finished_at".into()];
  head.extend(table.columns.iter().map(|c| csv_field(&c.name)));
  lines.push(head.join(","));
  for row in &table.rows {
    let ran = [
      csv_field(
        &row
          .profile_id
          .as_deref()
          .map(&profile_name)
          .unwrap_or_default(),
      ),
      csv_field(&row.status),
      csv_field(row.finished_at.as_deref().unwrap_or_default()),
    ];
    let nothing = Map::new();
    let mut found = rows(&row.data);
    if found.is_empty() {
      found.push(&nothing);
    }
    for values in found {
      let mut fields = ran.to_vec();
      fields.extend(
        table
          .columns
          .iter()
          .map(|column| csv_field(&cell(values.get(&column.name)))),
      );
      lines.push(fields.join(","));
    }
  }
  let mut csv = lines.join("\r\n");
  csv.push_str("\r\n");
  csv
}

pub async fn table(routine_id: &str, batch_id: Option<&str>) -> Result<Table, String> {
  let url = table_url(routine_id, "table", batch_id)?;
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    let _ = url;
    return super::mock::table(routine_id, batch_id);
  }
  super::cloud::call("table", reqwest::Method::GET, url, None).await
}

#[tauri::command]
pub async fn get_agent_routine_table(
  id: String,
  batch_id: Option<String>,
) -> Result<Table, String> {
  super::ensure_entitled().await?;
  table(&id, batch_id.as_deref()).await
}

/// The table as CSV at `path`. Profiles go by their names on this device, so
/// the file reads without Donut. Returns the rows.
fn write_csv(table: &Table, path: &str) -> Result<u64, String> {
  let names: std::collections::HashMap<String, String> = crate::profile::ProfileManager::instance()
    .list_profiles()
    .map(|profiles| {
      profiles
        .into_iter()
        .map(|profile| (profile.id.to_string(), profile.name))
        .collect()
    })
    .unwrap_or_default();
  let csv = to_csv(table, |id| {
    names.get(id).cloned().unwrap_or_else(|| id.to_string())
  });
  std::fs::write(path, csv.as_bytes())
    .map_err(|e| crate::backend_error_with_detail("AGENT_EXPORT_FAILED", e))?;
  let lines = table.rows.iter().map(|row| rows(&row.data).len().max(1));
  Ok(lines.sum::<usize>() as u64)
}

/// The table of one batch of a routine, written to `path` as CSV.
#[tauri::command]
pub async fn export_agent_routine_table(
  id: String,
  batch_id: Option<String>,
  path: String,
) -> Result<u64, String> {
  super::ensure_entitled().await?;
  let rows = write_csv(&table(&id, batch_id.as_deref()).await?, &path)?;
  log::info!("Agent routine table exported routine={id} rows={rows}");
  Ok(rows)
}

/// The column a task without columns answers in.
const ANSWER_COLUMN: &str = "result";
/// The status of a row whose task ran out of steps or credits before its end.
const PARTIAL: &str = "partial";

/// What a batch on this device found, by profile. Without
/// columns each row holds the answer in words.
fn batch_table(batch: &super::batch::Batch) -> Table {
  let asked = &batch.order.brief.columns;
  let columns = if asked.is_empty() {
    vec![Column {
      name: ANSWER_COLUMN.to_string(),
      kind: ColumnKind::Text,
      count: false,
    }]
  } else {
    asked.clone()
  };
  let rows = batch
    .tasks
    .iter()
    .map(|task| TableRow {
      run_id: task.task_id.clone().unwrap_or_default(),
      profile_id: Some(task.profile_id.clone()),
      status: if task.partial.is_some() {
        PARTIAL.to_string()
      } else {
        serde_json::to_value(task.status)
          .ok()
          .and_then(|status| status.as_str().map(str::to_string))
          .unwrap_or_default()
      },
      finished_at: task
        .finished_at
        .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64))
        .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
      data: if asked.is_empty() {
        let answer = task.result.clone().map_or(Value::Null, Value::from);
        Value::Object(Map::from_iter([(ANSWER_COLUMN.to_string(), answer)]))
      } else {
        task.data.clone().unwrap_or_else(no_data)
      },
      data_more: task.data_more,
    })
    .collect();
  Table {
    batch_id: Some(batch.id.clone()),
    columns,
    rows,
  }
}

/// The result of a task in several profiles, written to `path` as CSV.
#[tauri::command]
pub async fn export_agent_batch(batch_id: String, path: String) -> Result<u64, String> {
  super::ensure_entitled().await?;
  let table = super::store()
    .batches
    .iter()
    .find(|batch| batch.id == batch_id)
    .map(batch_table)
    .ok_or_else(|| crate::backend_error("AGENT_BATCH_NOT_FOUND"))?;
  let rows = write_csv(&table, &path)?;
  log::info!("Agent task exported batch={batch_id} rows={rows}");
  Ok(rows)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn columns() -> Vec<Column> {
    vec![
      Column {
        name: "Orders".into(),
        kind: ColumnKind::Number,
        count: false,
      },
      Column {
        name: "Paid".into(),
        kind: ColumnKind::Bool,
        count: false,
      },
      Column {
        name: "Page".into(),
        kind: ColumnKind::Url,
        count: false,
      },
      Column {
        name: "Note".into(),
        kind: ColumnKind::Text,
        count: false,
      },
    ]
  }

  #[test]
  fn an_answer_fits_the_columns() {
    let object = json!({ "orders": "1,204", "PAID": "yes", "Page": "javascript:alert(1)", "Note": 7, "Other": 1 });
    let data = fit(object.as_object().unwrap(), &columns());
    assert_eq!(
      Value::Object(data),
      json!({ "Orders": 1204.0, "Paid": true, "Page": null, "Note": "7" })
    );
    let missing = fit(&Map::new(), &columns());
    assert!(missing.values().all(Value::is_null));
    assert_eq!(missing.len(), 4);
  }

  #[test]
  fn a_web_address_without_its_scheme_gets_one() {
    let read = |text: &str| coerce(&Value::from(text), ColumnKind::Url);
    for (text, url) in [
      ("linde.example", "https://linde.example"),
      (" www.linde.example ", "https://www.linde.example"),
      (
        "linde.example/menu?day=1#top",
        "https://linde.example/menu?day=1#top",
      ),
      (
        "linde.example?from=https://maps.example",
        "https://linde.example?from=https://maps.example",
      ),
      ("linde.example:8443/menu", "https://linde.example:8443/menu"),
      ("café-linde.example", "https://café-linde.example"),
      ("linde.xn--p1ai", "https://linde.xn--p1ai"),
      // One with a scheme stays as it came.
      ("http://linde.example", "http://linde.example"),
      ("https://linde.example/a", "https://linde.example/a"),
    ] {
      assert_eq!(read(text), json!(url), "{text}");
    }
    for text in [
      "",
      "none",
      "n/a",
      "4.50",
      "4.50/night",
      "192.0.2.1",
      "e.g.",
      "Not found. See the page",
      "linde.example or oak.example",
      "info@linde.example",
      "linde.example:secret@oak.example",
      "-linde.example",
      "linde..example",
      "//linde.example",
      "/menu.html",
      "localhost:3000",
      "linde.example:99999",
      "mailto:info@linde.example",
      "tel:+49301234",
      "ftp://linde.example",
      "javascript:alert(1)",
      "data:text/html,linde.example",
    ] {
      assert_eq!(read(text), Value::Null, "{text}");
    }
  }

  #[test]
  fn data_never_outgrows_what_the_cloud_takes() {
    let columns: Vec<Column> = (0..20)
      .map(|i| Column {
        name: format!("C{i}"),
        kind: ColumnKind::Text,
        count: false,
      })
      .collect();
    let object: Map<String, Value> = (0..20)
      .map(|i| (format!("C{i}"), Value::from("é".repeat(5_000))))
      .collect();
    let data = fit(&object, &columns);
    assert!(serde_json::to_vec(&data).unwrap().len() <= MAX_DATA_BYTES);
    assert_eq!(data.len(), 20);
  }

  fn list(body: &str) -> Option<Found> {
    read(body, &columns()).map(|read| found(read, &columns()))
  }

  #[test]
  fn a_list_reads_in_each_shape_a_model_writes() {
    let two = json!([
      { "Orders": 1, "Paid": null, "Page": null, "Note": "a" },
      { "Orders": 2, "Paid": null, "Page": null, "Note": null },
    ]);
    for body in [
      r#"[{"orders": 1, "Note": "a"}, {"Orders": 2}]"#,
      r#"{"rows": [{"Orders": 1, "Note": "a"}, {"Orders": 2}], "found": 2}"#,
      "{\"Orders\": 1, \"Note\": \"a\"}\n{\"Orders\": 2}",
      // Something else between the rows is not a row.
      r#"[{"Orders": 1, "Note": "a"}, "and", {"x": 1}, {"Orders": 2}]"#,
    ] {
      let read = list(body).unwrap_or_else(|| panic!("{body}"));
      assert_eq!(read.value, two, "{body}");
      assert!(!read.more, "{body}");
    }
    // An answer that ended inside its list keeps the whole rows, and says so.
    let cut = list(r#"[{"Orders": 1, "Note": "a"}, {"Orders": 2}, {"Ord"#).unwrap();
    assert_eq!((cut.value, cut.more), (two, true));
    let nothing = list("[]").unwrap();
    assert_eq!((nothing.value, nothing.more), (json!([]), false));
    let one = list(r#"{"Orders": 3}"#).unwrap();
    assert!(one.value.is_object(), "one object stays one");
    for other in [
      "[1, 2]",
      r#"{"x": 1}"#,
      r#"{"a": [1], "b": [2]}"#,
      r#"{"Ord"#,
      "",
    ] {
      assert!(list(other).is_none(), "{other}");
    }
  }

  #[test]
  fn a_long_list_keeps_its_first_rows_and_says_that_there_were_more() {
    let rows = |count: usize, note: &str| {
      let rows: Vec<Value> = (0..count)
        .map(|n| json!({ "Orders": n, "Note": note }))
        .collect();
      list(&Value::from(rows).to_string()).unwrap()
    };
    let short = rows(MAX_ROWS - 1, "");
    assert!(!short.more);
    let long = rows(MAX_ROWS + 1, "");
    assert_eq!(long.value.as_array().unwrap().len(), MAX_ROWS);
    assert!(long.more);
    let heavy = rows(MAX_ROWS - 1, &"é".repeat(MAX_VALUE_CHARS));
    assert!(heavy.more);
    assert!(serde_json::to_vec(&heavy.value).unwrap().len() <= MAX_LIST_BYTES);
  }

  #[test]
  fn each_row_of_a_list_is_a_line_with_its_profile() {
    let row = |profile: &str, data: Value| TableRow {
      run_id: profile.into(),
      profile_id: Some(profile.into()),
      status: "done".into(),
      finished_at: None,
      data,
      data_more: false,
    };
    let table = Table {
      batch_id: None,
      columns: columns()[..1].to_vec(),
      rows: vec![
        row("p1", json!([{ "Orders": 1 }, { "Orders": 2 }])),
        row("p2", json!([])),
        row("p3", json!({ "Orders": 3 })),
      ],
    };
    assert_eq!(
      to_csv(&table, str::to_string),
      "profile,status,finished_at,Orders\r\np1,done,,1\r\np1,done,,2\r\np2,done,,\r\np3,done,,3\r\n"
    );
    let text = json!([{ "Orders": 1, "Note": "a" }, { "Orders": 2, "Note": null }]);
    assert_eq!(list_text(&text, &columns()).as_deref(), Some("1 · a\n2"));
    assert_eq!(list_text(&json!({ "Orders": 1 }), &columns()), None);
  }

  #[test]
  fn columns_are_checked_before_they_are_sent() {
    let named = |names: &[&str]| Output {
      columns: names
        .iter()
        .map(|name| Column {
          name: name.to_string(),
          kind: ColumnKind::Text,
          count: false,
        })
        .collect(),
    };
    assert_eq!(checked(None).unwrap(), None);
    assert_eq!(checked(Some(named(&[]))).unwrap(), None);
    assert_eq!(
      checked(Some(named(&[" Orders "])))
        .unwrap()
        .unwrap()
        .columns[0]
        .name,
      "Orders"
    );
    assert!(checked(Some(named(&["A", "a"])))
      .unwrap_err()
      .contains("AGENT_COLUMN_DUPLICATE"));
    assert!(checked(Some(named(&[" "])))
      .unwrap_err()
      .contains("AGENT_ROUTINE_INVALID"));
    let too_many: Vec<String> = (0..=MAX_COLUMNS).map(|i| format!("C{i}")).collect();
    let refs: Vec<&str> = too_many.iter().map(String::as_str).collect();
    assert!(checked(Some(named(&refs))).is_err());
  }

  #[test]
  fn a_table_reads_as_csv_with_names_and_safe_cells() {
    let table = Table {
      batch_id: Some("b1".into()),
      columns: columns(),
      rows: vec![TableRow {
        run_id: "r1".into(),
        profile_id: Some("p1".into()),
        status: "done".into(),
        finished_at: Some("2026-11-18T09:00:00Z".into()),
        data: json!({ "Orders": 3, "Paid": false, "Page": null, "Note": "=HYPERLINK(\"x\"), \"y\"" }),
        data_more: false,
      }],
    };
    let csv = to_csv(&table, |_| "Store, EU".to_string());
    let lines: Vec<&str> = csv.split("\r\n").collect();
    assert_eq!(lines[0], "profile,status,finished_at,Orders,Paid,Page,Note");
    assert_eq!(
      lines[1],
      "\"Store, EU\",done,2026-11-18T09:00:00Z,3,false,,\"'=HYPERLINK(\"\"x\"\"), \"\"y\"\"\""
    );
  }

  #[test]
  fn a_task_reads_as_a_table_with_and_without_columns() {
    use crate::agent_tasks::batch::{Autonomy, Batch, Order};
    use crate::agent_tasks::model::TaskStatus;
    let batch = |columns: Vec<Column>| {
      let mut batch = Batch::new(
        "b1".into(),
        Order {
          prompt: "Count".into(),
          start_url: None,
          autonomy: Autonomy::Ask,
          max_credits: None,
          headless: false,
          brief: crate::agent_tasks::briefing::Brief {
            columns,
            ..Default::default()
          },
        },
        vec!["p1".into(), "p2".into()],
        2,
        0,
      );
      batch.tasks[0].status = TaskStatus::Done;
      batch.tasks[0].finished_at = Some(1_766_998_800_000);
      batch.tasks[0].result = Some("Three, all paid".into());
      batch.tasks[0].data = Some(json!({ "Orders": 3 }));
      batch.tasks[1].status = TaskStatus::NoCredits;
      batch
    };
    let named = vec![Column {
      name: "Orders".into(),
      kind: ColumnKind::Number,
      count: false,
    }];
    let csv = to_csv(&batch_table(&batch(named)), str::to_string);
    assert_eq!(
      csv,
      "profile,status,finished_at,Orders\r\np1,done,2025-12-29T09:00:00Z,3\r\np2,no_credits,,\r\n"
    );
    let mut early = batch(vec![Column {
      name: "Orders".into(),
      kind: ColumnKind::Number,
      count: false,
    }]);
    early.tasks[1].partial = Some(Default::default());
    early.tasks[1].data = Some(json!({ "Orders": 4 }));
    let csv = to_csv(&batch_table(&early), str::to_string);
    assert!(csv.ends_with("p2,partial,,4\r\n"), "{csv}");
    let plain = to_csv(&batch_table(&batch(Vec::new())), str::to_string);
    assert!(plain.starts_with("profile,status,finished_at,result\r\n"));
    assert!(plain.contains("p1,done,2025-12-29T09:00:00Z,\"Three, all paid\""));
  }
}
