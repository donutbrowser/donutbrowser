//! Rows read off a page's repeated items by a schema of keys: the items are
//! found, and each key is read from each item. The reading runs in a world of
//! its own, so page scripts see nothing.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Map, Value};

use super::{agent_click_locator, AgentClickRequest, AgentContext, AgentError};
use crate::wayfern_cdp::LocatorDescription;

/// One arrow function of the keys, the text an item shows, and the most rows
/// to answer.
const SCRIPT: &str = include_str!("mcp_server_items.js");

fn script_function() -> &'static str {
  SCRIPT.trim().trim_end_matches(';')
}
const MAX_KEYS: usize = 40;
const POLL: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
  Link,
  Image,
  Price,
  Date,
  Rating,
  Title,
  Description,
  Text,
  Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ValueType {
  Text,
  Number,
  Integer,
  Boolean,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
  pub name: String,
  pub kind: Kind,
  /// Words that name the element holding the value, most telling first.
  pub words: Vec<String>,
  /// `itemprop` names that hold the value.
  pub props: Vec<String>,
  pub value_type: ValueType,
}

/// The words that say what a key holds. The first kind a word names wins, in
/// this order, so `image_url` is an image and `product_url` a link.
const KINDS: &[(Kind, &[&str])] = &[
  (
    Kind::Image,
    &[
      "image",
      "images",
      "img",
      "thumbnail",
      "thumb",
      "photo",
      "picture",
      "logo",
      "avatar",
      "icon",
      "cover",
    ],
  ),
  (Kind::Link, &["href", "url", "link", "permalink", "uri"]),
  (
    Kind::Price,
    &[
      "price", "cost", "amount", "total", "fee", "salary", "pricing",
    ],
  ),
  (
    Kind::Date,
    &[
      "date",
      "time",
      "published",
      "posted",
      "updated",
      "created",
      "timestamp",
    ],
  ),
  (Kind::Rating, &["rating", "stars", "score"]),
  (
    Kind::Title,
    &["title", "name", "heading", "headline", "label"],
  ),
  (
    Kind::Description,
    &[
      "description",
      "desc",
      "summary",
      "snippet",
      "excerpt",
      "details",
      "body",
    ],
  ),
  (Kind::Text, &["text", "content"]),
];

/// Words too common in class names to say which element holds a key.
const VAGUE: &[&str] = &[
  "url", "href", "src", "uri", "text", "content", "body", "value", "item", "data", "info", "link",
];

const STOP: &[&str] = &[
  "the", "and", "for", "with", "each", "from", "its", "this", "that", "item", "items", "of", "to",
  "in", "on", "or", "an", "is",
];

/// `text` as lowercase words, split at separators and camelCase humps.
fn words(text: &str) -> Vec<String> {
  let mut out = Vec::new();
  let mut word = String::new();
  let mut previous_lower = false;
  for c in text.chars() {
    if !c.is_alphanumeric() {
      previous_lower = false;
      if !word.is_empty() {
        out.push(std::mem::take(&mut word));
      }
      continue;
    }
    if c.is_uppercase() && previous_lower && !word.is_empty() {
      out.push(std::mem::take(&mut word));
    }
    previous_lower = c.is_lowercase() || c.is_ascii_digit();
    word.extend(c.to_lowercase());
  }
  if !word.is_empty() {
    out.push(word);
  }
  out.retain(|w| w.chars().count() >= 2 && !STOP.contains(&w.as_str()));
  out
}

fn kind_of_word(word: &str) -> Option<Kind> {
  KINDS
    .iter()
    .find(|(_, names)| names.contains(&word))
    .map(|(kind, _)| *kind)
}

fn kind_of_words(words: &[String]) -> Option<Kind> {
  KINDS
    .iter()
    .find(|(_, names)| words.iter().any(|w| names.contains(&w.as_str())))
    .map(|(kind, _)| *kind)
}

fn synonyms(kind: Kind) -> &'static [&'static str] {
  match kind {
    Kind::Title => &["name", "headline"],
    Kind::Link => &["url"],
    Kind::Image => &["image", "thumbnailurl"],
    Kind::Price => &["price"],
    Kind::Date => &["datepublished", "datecreated", "datemodified", "startdate"],
    Kind::Rating => &["ratingvalue"],
    Kind::Description => &["description"],
    Kind::Text | Kind::Other => &[],
  }
}

fn key(name: &str, hint: &str, format: Option<&str>, value_type: ValueType) -> Key {
  let key_words = words(name);
  let hint_words = words(hint);
  let kind = match format {
    Some("uri" | "url" | "iri" | "uri-reference") => Some(Kind::Link),
    Some("date" | "date-time" | "time") => Some(Kind::Date),
    _ => None,
  }
  .or_else(|| kind_of_words(&key_words))
  .or_else(|| kind_of_words(&hint_words))
  .unwrap_or(Kind::Other);

  let mut telling = Vec::new();
  let mut kind_words = Vec::new();
  for word in key_words.iter().chain(hint_words.iter()) {
    if VAGUE.contains(&word.as_str()) || telling.contains(word) || kind_words.contains(word) {
      continue;
    }
    if kind_of_word(word).is_some() {
      kind_words.push(word.clone());
    } else {
      telling.push(word.clone());
    }
  }
  let specific = key_words
    .iter()
    .any(|w| kind_of_word(w).is_none() && !VAGUE.contains(&w.as_str()));
  let mut props = vec![key_words.concat()];
  if specific {
    props.extend(
      key_words
        .iter()
        .filter(|w| kind_of_word(w).is_none())
        .cloned(),
    );
  } else {
    props.extend(synonyms(kind).iter().map(|s| s.to_string()));
  }
  props.retain(|p| !p.is_empty());
  props.dedup();

  let mut matching = telling;
  matching.extend(kind_words);
  matching.truncate(6);
  Key {
    name: name.to_string(),
    kind,
    words: matching,
    props,
    value_type,
  }
}

fn property(name: &str, spec: &Value) -> Key {
  let text = |field: &str| spec.get(field).and_then(Value::as_str).unwrap_or("");
  let hint = format!("{} {}", text("description"), text("title"));
  let value_type = match spec.get("type") {
    Some(Value::String(t)) => Some(t.as_str()),
    Some(Value::Array(types)) => types
      .iter()
      .filter_map(Value::as_str)
      .find(|t| *t != "null"),
    _ => None,
  };
  let value_type = match value_type {
    Some("number") => ValueType::Number,
    Some("integer") => ValueType::Integer,
    Some("boolean") => ValueType::Boolean,
    _ => ValueType::Text,
  };
  key(
    name,
    &hint,
    spec.get("format").and_then(Value::as_str),
    value_type,
  )
}

/// The keys a schema asks for: `{key: hint}`, a JSON Schema with
/// `properties`, or a list of key names.
pub(super) fn parse_schema(schema: &Value) -> Result<Vec<Key>, String> {
  let keys: Vec<Key> = match schema {
    Value::Array(names) => names
      .iter()
      .map(|name| {
        name
          .as_str()
          .map(|name| key(name, "", None, ValueType::Text))
          .ok_or_else(|| "schema lists key names as strings".to_string())
      })
      .collect::<Result<_, _>>()?,
    Value::Object(map) => {
      let entries = match map.get("properties") {
        Some(Value::Object(properties)) => properties,
        _ => map,
      };
      entries
        .iter()
        .map(|(name, spec)| match spec {
          Value::String(hint) => key(name, hint, None, ValueType::Text),
          Value::Object(_) => property(name, spec),
          _ => key(name, "", None, ValueType::Text),
        })
        .collect()
    }
    _ => return Err("schema is an object of keys, or a list of key names".to_string()),
  };
  if keys.is_empty() {
    return Err("schema needs at least one key".to_string());
  }
  if keys.len() > MAX_KEYS {
    return Err(format!("schema has more than {MAX_KEYS} keys"));
  }
  if keys.iter().any(|k| k.name.trim().is_empty()) {
    return Err("every schema key needs a name".to_string());
  }
  Ok(keys)
}

/// The first number `text` shows: `$1,299.00`, `8,50 €`, `1.234,5`, `150k`.
fn parse_number(text: &str) -> Option<f64> {
  let start = text.find(|c: char| c.is_ascii_digit())?;
  let negative = text[..start].ends_with('-');
  let rest = &text[start..];
  let end = rest
    .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '\'' | '\u{a0}')))
    .unwrap_or(rest.len());
  let number = rest[..end].trim_end_matches(['.', ',', ' ', '\'', '\u{a0}']);
  let raw: String = number
    .chars()
    .filter(|c| !matches!(c, ' ' | '\'' | '\u{a0}'))
    .collect();
  let mut after = rest[number.len()..].chars();
  let multiplier = match (after.next(), after.next()) {
    (Some(suffix), next) if !next.is_some_and(char::is_alphabetic) => match suffix {
      'k' | 'K' => 1e3,
      'm' | 'M' => 1e6,
      'b' | 'B' => 1e9,
      _ => 1.0,
    },
    _ => 1.0,
  };
  let normalized = match (raw.rfind('.'), raw.rfind(',')) {
    (Some(dot), Some(comma)) if comma > dot => raw.replace('.', "").replace(',', "."),
    (Some(_), Some(_)) => raw.replace(',', ""),
    (None, Some(comma)) => {
      let decimals = raw.len() - comma - 1;
      if raw.matches(',').count() == 1 && (1..=2).contains(&decimals) {
        raw.replace(',', ".")
      } else {
        raw.replace(',', "")
      }
    }
    (Some(_), None) if raw.matches('.').count() > 1 => raw.replace('.', ""),
    _ => raw,
  };
  let value = normalized.parse::<f64>().ok()? * multiplier;
  Some(if negative { -value } else { value })
}

fn coerce(text: &str, value_type: ValueType) -> Value {
  match value_type {
    ValueType::Text => json!(text),
    ValueType::Number => parse_number(text).map_or_else(|| json!(text), |n| json!(n)),
    ValueType::Integer => match parse_number(text) {
      Some(n) if n.fract() == 0.0 && n.abs() < 9e15 => json!(n as i64),
      Some(n) => json!(n),
      None => json!(text),
    },
    ValueType::Boolean => match text.trim().to_lowercase().as_str() {
      "true" | "yes" | "1" | "✓" | "✔" | "on" => json!(true),
      "false" | "no" | "0" | "✗" | "✘" | "off" => json!(false),
      _ => json!(text),
    },
  }
}

/// How far an extraction may go.
pub(super) struct Bounds {
  pub max_pages: u64,
  pub max_rows: u64,
  pub max_bytes: u64,
  pub time_budget: Duration,
}

impl Bounds {
  pub(super) fn from_arguments(arguments: &Value, budget_ceiling_ms: u64) -> Self {
    let number = |name: &str, default: u64, ceiling: u64| {
      arguments
        .get(name)
        .and_then(Value::as_u64)
        .unwrap_or(default)
        .clamp(1, ceiling)
    };
    Self {
      max_pages: number("max_pages", 1, 200),
      max_rows: number("max_rows", 1_000, 100_000),
      max_bytes: number("max_bytes", 262_144, 8_388_608),
      time_budget: Duration::from_millis(number("time_budget_ms", 8_000, budget_ceiling_ms)),
    }
  }
}

pub(super) struct Request {
  pub keys: Vec<Key>,
  pub item_contains: Option<String>,
  pub next_page: Option<LocatorDescription>,
  pub bounds: Bounds,
}

/// What one page shows.
struct PageItems {
  container: Value,
  fields: Value,
  rows: Vec<Map<String, Value>>,
  total: u64,
}

impl PageItems {
  /// Enough of the page to tell it from the next one.
  fn signature(&self) -> String {
    let head: Vec<_> = self.rows.iter().take(3).collect();
    format!("{}:{}", self.total, json!(head))
  }
}

async fn read_page(
  ctx: &AgentContext,
  request: &Request,
  limit: u64,
) -> Result<Option<PageItems>, AgentError> {
  use crate::cdp_target::run_command;
  let tree = run_command(&ctx.target, "Page.getFrameTree", json!({}))
    .await
    .map_err(AgentError::Cdp)?;
  let frame = crate::navigation_watch::main_frame_of(&tree)
    .ok_or_else(|| AgentError::Malformed("Page.getFrameTree: no main frame".to_string()))?;
  let world = run_command(
    &ctx.target,
    "Page.createIsolatedWorld",
    json!({ "frameId": frame, "worldName": "items" }),
  )
  .await
  .map_err(AgentError::Cdp)?;
  let context = world
    .get("executionContextId")
    .and_then(Value::as_i64)
    .ok_or_else(|| AgentError::Malformed("Page.createIsolatedWorld: no context".to_string()))?;
  let keys: Vec<Value> = request
    .keys
    .iter()
    .map(|k| json!({ "name": k.name, "kind": k.kind, "words": k.words, "props": k.props }))
    .collect();
  let expression = format!(
    "({})({}, {}, {limit})",
    script_function(),
    json!(keys),
    json!(request.item_contains.as_deref().unwrap_or(""))
  );
  let reply = run_command(
    &ctx.target,
    "Runtime.evaluate",
    json!({ "expression": expression, "contextId": context, "returnByValue": true }),
  )
  .await
  .map_err(AgentError::Cdp)?;
  if let Some(exception) = reply.get("exceptionDetails") {
    let reason: String = exception
      .pointer("/exception/description")
      .or_else(|| exception.get("text"))
      .and_then(Value::as_str)
      .and_then(|text| text.lines().next())
      .unwrap_or("the script threw")
      .chars()
      .take(300)
      .collect();
    return Err(AgentError::Browser(format!(
      "The page's items could not be read: {reason}"
    )));
  }
  let value = reply
    .pointer("/result/value")
    .cloned()
    .unwrap_or(Value::Null);
  if value.get("container").is_none_or(Value::is_null) {
    return Ok(None);
  }
  let rows = value
    .get("rows")
    .and_then(Value::as_array)
    .map(|rows| {
      rows
        .iter()
        .filter_map(|row| row.as_object().cloned())
        .collect()
    })
    .unwrap_or_default();
  Ok(Some(PageItems {
    container: value["container"].clone(),
    fields: value.get("fields").cloned().unwrap_or(Value::Null),
    rows,
    total: value.get("total").and_then(Value::as_u64).unwrap_or(0),
  }))
}

/// The next page's items, once the page shows others than `before`. `None` when
/// the time runs out, or a dialog opens: the page shows nothing new behind one.
async fn next_items(
  ctx: &AgentContext,
  request: &Request,
  limit: u64,
  before: &str,
  deadline: Instant,
) -> Option<PageItems> {
  while Instant::now() + POLL < deadline {
    tokio::time::sleep(POLL).await;
    match read_page(ctx, request, limit).await {
      Ok(Some(page)) if page.signature() != before => return Some(page),
      Err(_) if crate::page_dialog::open_dialog(&ctx.target).is_some() => return None,
      _ => {}
    }
  }
  None
}

/// Reads the repeated items of the page, and of the pages `next_page` leads
/// to, as rows of the schema's keys.
pub(super) async fn extract(ctx: &AgentContext, request: &Request) -> Result<Value, AgentError> {
  let bounds = &request.bounds;
  let deadline = Instant::now() + bounds.time_budget;
  let mut rows: Vec<Value> = Vec::new();
  let mut byte_size: u64 = 2;
  let mut pages: u64 = 0;
  let mut stop = "complete";
  let mut dialog = None;
  let mut truncated = false;
  let mut container = Value::Null;
  let mut fields = Value::Null;
  let mut current = read_page(ctx, request, bounds.max_rows).await?;
  'pages: loop {
    let Some(page) = current.take() else {
      stop = if pages == 0 {
        "no-container"
      } else {
        "no-next"
      };
      break;
    };
    if pages == 0 {
      container = page.container.clone();
      fields = page.fields.clone();
    }
    let signature = page.signature();
    let shown = page.rows.len() as u64;
    for values in page.rows {
      let values: Map<String, Value> = request
        .keys
        .iter()
        .filter_map(|k| {
          let text = values.get(&k.name)?.as_str()?;
          Some((k.name.clone(), coerce(text, k.value_type)))
        })
        .collect();
      let row = json!({ "index": rows.len(), "page": pages, "values": values });
      let size = row.to_string().len() as u64 + u64::from(!rows.is_empty());
      if byte_size + size > bounds.max_bytes {
        stop = "byte-cap";
        truncated = true;
        break 'pages;
      }
      byte_size += size;
      rows.push(row);
    }
    pages += 1;
    if rows.len() as u64 >= bounds.max_rows && (page.total > shown || request.next_page.is_some()) {
      stop = "row-cap";
      truncated = true;
      break;
    }
    let Some(next) = &request.next_page else {
      break;
    };
    if pages >= bounds.max_pages {
      stop = "page-cap";
      truncated = true;
      break;
    }
    if Instant::now() >= deadline {
      stop = "time-budget";
      truncated = true;
      break;
    }
    let click = AgentClickRequest {
      locator: next.clone(),
      button: None,
      click_count: None,
    };
    match agent_click_locator(ctx, &click).await {
      Ok(_) => {}
      Err(AgentError::NoMatch { .. }) => {
        stop = "no-next";
        break;
      }
      Err(error) => return Err(error),
    }
    let left = bounds.max_rows - rows.len() as u64;
    current = next_items(ctx, request, left, &signature, deadline).await;
    if current.is_none() {
      dialog = crate::page_dialog::open_dialog(&ctx.target);
      stop = if dialog.is_some() {
        "dialog-open"
      } else {
        "time-budget"
      };
      truncated = true;
      break;
    }
  }
  let mut answer = json!({
    "rows": rows,
    "rowCount": rows.len(),
    "pageCount": pages,
    "byteSize": serde_json::to_vec(&rows).map_or(0, |b| b.len()),
    "truncated": truncated,
    "stopReason": stop,
    "container": container,
    "fields": fields,
  });
  if let Some(dialog) = dialog {
    answer["dialog"] = json!(dialog);
  }
  Ok(answer)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn words_split_case_and_separators() {
    assert_eq!(words("imageURL"), vec!["image", "url"]);
    assert_eq!(words("product_name"), vec!["product", "name"]);
    assert_eq!(words("ratingValue"), vec!["rating", "value"]);
    assert_eq!(words("the price of each item"), vec!["price"]);
  }

  #[test]
  fn a_key_reads_as_the_kind_its_words_name() {
    let kind = |name: &str, hint: &str| key(name, hint, None, ValueType::Text).kind;
    assert_eq!(kind("title", ""), Kind::Title);
    assert_eq!(kind("price", ""), Kind::Price);
    assert_eq!(kind("href", ""), Kind::Link);
    assert_eq!(kind("image_url", ""), Kind::Image);
    assert_eq!(kind("product_url", ""), Kind::Link);
    assert_eq!(kind("product", "a link to the product page"), Kind::Link);
    assert_eq!(kind("seller", ""), Kind::Other);
    assert_eq!(
      key("when", "", Some("date-time"), ValueType::Text).kind,
      Kind::Date
    );
  }

  #[test]
  fn specific_words_come_before_kind_words() {
    let author = key("author_name", "", None, ValueType::Text);
    assert_eq!(author.kind, Kind::Title);
    assert_eq!(author.words, vec!["author", "name"]);
    assert_eq!(author.props, vec!["authorname", "author"]);

    let title = key("title", "", None, ValueType::Text);
    assert_eq!(title.props, vec!["title", "name", "headline"]);
    let link = key("url", "", None, ValueType::Text);
    assert!(link.words.is_empty());
  }

  #[test]
  fn a_schema_is_a_map_a_json_schema_or_a_list() {
    let map = parse_schema(&json!({ "title": "", "price": "in dollars", "href": "link" })).unwrap();
    assert_eq!(map.len(), 3);

    let schema = parse_schema(&json!({
      "type": "object",
      "properties": {
        "price": { "type": "number" },
        "stock": { "type": ["integer", "null"] },
        "page": { "type": "string", "format": "uri" },
      }
    }))
    .unwrap();
    let price = schema.iter().find(|k| k.name == "price").unwrap();
    assert_eq!(price.value_type, ValueType::Number);
    let stock = schema.iter().find(|k| k.name == "stock").unwrap();
    assert_eq!(stock.value_type, ValueType::Integer);
    let page = schema.iter().find(|k| k.name == "page").unwrap();
    assert_eq!(page.kind, Kind::Link);

    assert_eq!(parse_schema(&json!(["title", "href"])).unwrap().len(), 2);
    assert!(parse_schema(&json!({})).is_err());
    assert!(parse_schema(&json!("title")).is_err());
    assert!(parse_schema(&json!([1])).is_err());
  }

  #[test]
  fn numbers_read_in_either_notation() {
    assert_eq!(parse_number("$1,299.00"), Some(1299.0));
    assert_eq!(parse_number("€8,50"), Some(8.5));
    assert_eq!(parse_number("1.234,56 €"), Some(1234.56));
    assert_eq!(parse_number("12 345 ₽"), Some(12345.0));
    assert_eq!(parse_number("$150k"), Some(150_000.0));
    assert_eq!(parse_number("4.5 out of 5"), Some(4.5));
    assert_eq!(parse_number("-3.2%"), Some(-3.2));
    assert_eq!(parse_number("1,000,000"), Some(1_000_000.0));
    assert_eq!(parse_number("3 months"), Some(3.0));
    assert_eq!(parse_number("Price - 3"), Some(3.0));
    assert_eq!(parse_number("none"), None);
  }

  #[test]
  fn values_take_the_schemas_type_or_stay_text() {
    assert_eq!(coerce("$12.99", ValueType::Number), json!(12.99));
    assert_eq!(coerce("3 left", ValueType::Integer), json!(3));
    assert_eq!(coerce("Yes", ValueType::Boolean), json!(true));
    assert_eq!(coerce("sold out", ValueType::Number), json!("sold out"));
    assert_eq!(coerce("Blue Mug", ValueType::Text), json!("Blue Mug"));
  }

  #[test]
  fn bounds_default_and_clamp() {
    let bounds = Bounds::from_arguments(&json!({ "max_rows": 0, "max_pages": 900 }), 80_000);
    assert_eq!(bounds.max_rows, 1);
    assert_eq!(bounds.max_pages, 200);
    assert_eq!(bounds.max_bytes, 262_144);
    assert_eq!(bounds.time_budget, Duration::from_millis(8_000));
    let long = Bounds::from_arguments(&json!({ "time_budget_ms": 500_000 }), 80_000);
    assert_eq!(long.time_budget, Duration::from_millis(80_000));
  }

  #[test]
  fn the_script_is_one_function_of_keys_text_and_limit() {
    assert!(script_function().starts_with("(keys, itemContains, limit) => {"));
    assert!(script_function().ends_with('}'));
  }
}
