//! Templates the person made. They stay on this device, in one file sealed
//! with this installation's vault key, until the person shares one with the
//! team: then Donut cloud keeps it, and the copy here goes. Taking it back
//! does the reverse. The library of ready-made templates is in `templates/`
//! at the root of the repository and needs none of this.

use super::output::Column;
use crate::cloud_errors::FailureCodes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;

const TEMPLATE_CODES: FailureCodes = FailureCodes {
  bad_request: "AGENT_TEMPLATE_INVALID",
  forbidden: "TEMPLATE_READ_ONLY",
  not_found: "TEMPLATE_NOT_FOUND",
  conflict: "TEMPLATE_LIMIT",
};

const MAGIC: [u8; 6] = *b"DBTPL\x01";
const MAX_NAME_CHARS: usize = 120;
const MAX_DESCRIPTION_CHARS: usize = 200;
const MAX_PROMPT_CHARS: usize = 8_000;
const MAX_FIELDS: usize = 20;
const MAX_LABEL_CHARS: usize = 60;
const MAX_LOCAL: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
  Text,
  Url,
  List,
  Country,
  Number,
}

/// A part of the prompt that changes, named there as `{{key}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
  pub key: String,
  #[serde(rename = "type")]
  pub kind: FieldKind,
  #[serde(default = "yes")]
  pub required: bool,
  #[serde(default)]
  pub label: String,
}

fn yes() -> bool {
  true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateDraft {
  pub name: String,
  #[serde(default)]
  pub description: String,
  pub prompt: String,
  #[serde(default)]
  pub fields: Vec<Field>,
  #[serde(default)]
  pub columns: Vec<Column>,
  #[serde(default)]
  pub effort: Option<super::options::Effort>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnTemplate {
  pub id: String,
  #[serde(flatten)]
  pub draft: TemplateDraft,
  #[serde(default)]
  pub updated_at: Option<String>,
  #[serde(default)]
  pub shared: bool,
  #[serde(default = "yes")]
  pub editable: bool,
  #[serde(default)]
  pub author: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnTemplates {
  /// This device's, then the team's, each newest first.
  templates: Vec<OwnTemplate>,
  /// The account is in a team whose cloud keeps templates.
  can_share: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Listed {
  Wrapped { templates: Vec<OwnTemplate> },
  Bare(Vec<OwnTemplate>),
}

fn invalid() -> String {
  crate::backend_error("AGENT_TEMPLATE_INVALID")
}

fn plain_key(key: &str) -> bool {
  key.len() <= 48
    && key.starts_with(|c: char| c.is_ascii_lowercase())
    && key.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The draft trimmed and within its limits, or why it is not saved.
fn checked(draft: TemplateDraft) -> Result<TemplateDraft, String> {
  let name = draft.name.trim().to_string();
  if name.is_empty() {
    return Err(crate::backend_error("NAME_CANNOT_BE_EMPTY"));
  }
  let prompt = draft.prompt.trim().to_string();
  if prompt.is_empty() {
    return Err(crate::backend_error("AGENT_PROMPT_EMPTY"));
  }
  if prompt.chars().count() > MAX_PROMPT_CHARS {
    return Err(
      serde_json::json!({ "code": "AGENT_TEXT_TOO_LONG", "params": { "max": MAX_PROMPT_CHARS.to_string() } })
        .to_string(),
    );
  }
  let description = draft.description.trim().to_string();
  let mut keys = HashSet::new();
  let fields_fit = draft.fields.len() <= MAX_FIELDS
    && draft.fields.iter().all(|field| {
      plain_key(&field.key)
        && !field.label.trim().is_empty()
        && field.label.chars().count() <= MAX_LABEL_CHARS
        && keys.insert(field.key.clone())
    });
  if name.chars().count() > MAX_NAME_CHARS
    || description.chars().count() > MAX_DESCRIPTION_CHARS
    || !fields_fit
  {
    return Err(invalid());
  }
  let columns = super::output::checked(Some(super::output::Output {
    columns: draft.columns,
  }))?
  .map(|output| output.columns)
  .unwrap_or_default();
  Ok(TemplateDraft {
    name,
    description,
    prompt,
    fields: draft.fields,
    columns,
    effort: draft.effort,
  })
}

fn file() -> std::path::PathBuf {
  crate::app_dirs::data_subdir().join("agent_templates.dat")
}

fn unreadable(e: impl std::fmt::Display) -> String {
  crate::backend_error_with_detail("AGENT_TEMPLATES_UNREADABLE", e)
}

fn read_local() -> Result<Vec<OwnTemplate>, String> {
  match crate::vault::open(&file(), &MAGIC).map_err(unreadable)? {
    None => Ok(Vec::new()),
    Some(json) => serde_json::from_str(&json).map_err(unreadable),
  }
}

/// One change at a time, so two edits never undo each other.
static WRITES: Mutex<()> = Mutex::new(());

fn change_local<T>(
  edit: impl FnOnce(&mut Vec<OwnTemplate>) -> Result<T, String>,
) -> Result<T, String> {
  let _guard = WRITES.lock().unwrap_or_else(|p| p.into_inner());
  let mut list = read_local()?;
  let result = edit(&mut list)?;
  let json = serde_json::to_string(&list).map_err(unreadable)?;
  crate::vault::seal(&file(), &MAGIC, &json).map_err(unreadable)?;
  crate::app_dirs::restrict_to_owner(&file());
  Ok(result)
}

/// Sealing derives a key, so it runs off the async workers.
async fn off_worker<T: Send + 'static>(
  work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
  tokio::task::spawn_blocking(work)
    .await
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
}

fn now() -> String {
  chrono::Utc::now().to_rfc3339()
}

fn add(list: &mut Vec<OwnTemplate>, draft: TemplateDraft) -> Result<OwnTemplate, String> {
  if list.len() >= MAX_LOCAL {
    return Err(invalid());
  }
  let saved = OwnTemplate {
    id: uuid::Uuid::new_v4().to_string(),
    draft,
    updated_at: Some(now()),
    shared: false,
    editable: true,
    author: None,
  };
  list.insert(0, saved.clone());
  Ok(saved)
}

/// Change the local one with this id; `None` when it is not on this device.
fn edit(list: &mut Vec<OwnTemplate>, id: &str, draft: TemplateDraft) -> Option<OwnTemplate> {
  let index = list.iter().position(|template| template.id == id)?;
  let mut template = list.remove(index);
  template.draft = draft;
  template.updated_at = Some(now());
  list.insert(0, template.clone());
  Some(template)
}

/// A template as the team's cloud answers it: shared, whatever it says.
fn from_team(mut template: OwnTemplate) -> OwnTemplate {
  template.shared = true;
  template
}

async fn in_team() -> bool {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return true;
  }
  crate::cloud_auth::CLOUD_AUTH
    .get_user()
    .await
    .is_some_and(|state| state.user.team_id.is_some())
}

fn url(id: Option<&str>) -> String {
  match id {
    Some(id) => format!("{}/templates/{id}", super::cloud::base()),
    None => format!("{}/templates", super::cloud::base()),
  }
}

async fn team_list() -> Result<Vec<OwnTemplate>, String> {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return Ok(super::mock::templates());
  }
  let listed: Listed = super::cloud::call_with(
    "templates",
    reqwest::Method::GET,
    url(None),
    None,
    TEMPLATE_CODES,
  )
  .await?;
  let list = match listed {
    Listed::Wrapped { templates } => templates,
    Listed::Bare(templates) => templates,
  };
  Ok(list.into_iter().map(from_team).collect())
}

/// Write one to the team: a new one without an `id`.
async fn team_save(id: Option<&str>, draft: TemplateDraft) -> Result<OwnTemplate, String> {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return super::mock::save_template(id, draft);
  }
  let (action, method) = match id {
    Some(_) => ("template_update", reqwest::Method::PATCH),
    None => ("template_share", reqwest::Method::POST),
  };
  let body = serde_json::to_value(draft).map_err(|_| invalid())?;
  super::cloud::call_with(action, method, url(id), Some(body), TEMPLATE_CODES)
    .await
    .map(from_team)
}

async fn team_delete(id: &str) -> Result<(), String> {
  #[cfg(feature = "e2e")]
  if super::mock::active() {
    return super::mock::delete_template(id);
  }
  super::cloud::call_with::<Option<Value>>(
    "template_delete",
    reqwest::Method::DELETE,
    url(Some(id)),
    None,
    TEMPLATE_CODES,
  )
  .await
  .map(|_| ())
}

static TEAM_READS: crate::log_streak::Streak =
  crate::log_streak::Streak::new(module_path!(), "Team templates read");

fn changed() {
  let _ = crate::events::emit_empty("agent-templates-changed");
}

#[tauri::command]
pub async fn list_agent_templates() -> Result<OwnTemplates, String> {
  super::ensure_entitled().await?;
  let mut templates = off_worker(read_local).await?;
  if !in_team().await {
    return Ok(OwnTemplates {
      templates,
      can_share: false,
    });
  }
  let can_share = match team_list().await {
    Ok(list) => {
      TEAM_READS.succeeded();
      templates.extend(list);
      true
    }
    // A server without these routes, or none in reach: the person's own
    // templates work without it.
    Err(e) => {
      TEAM_READS.failed(super::error_code(&e));
      false
    }
  };
  Ok(OwnTemplates {
    templates,
    can_share,
  })
}

#[tauri::command]
pub async fn create_agent_template(template: TemplateDraft) -> Result<OwnTemplate, String> {
  super::ensure_entitled().await?;
  let draft = checked(template)?;
  let saved = off_worker(move || change_local(|list| add(list, draft))).await?;
  changed();
  Ok(saved)
}

#[tauri::command]
pub async fn update_agent_template(
  id: String,
  template: TemplateDraft,
) -> Result<OwnTemplate, String> {
  super::ensure_entitled().await?;
  let id = super::cloud::segment(&id, "TEMPLATE_NOT_FOUND")?;
  let draft = checked(template)?;
  let local = {
    let (id, draft) = (id.clone(), draft.clone());
    off_worker(move || change_local(|list| Ok(edit(list, &id, draft)))).await?
  };
  let saved = match local {
    Some(saved) => saved,
    None => team_save(Some(&id), draft).await?,
  };
  changed();
  Ok(saved)
}

fn remove(list: &mut Vec<OwnTemplate>, id: &str) -> bool {
  let before = list.len();
  list.retain(|template| template.id != id);
  list.len() < before
}

#[tauri::command]
pub async fn delete_agent_template(id: String) -> Result<(), String> {
  super::ensure_entitled().await?;
  let id = super::cloud::segment(&id, "TEMPLATE_NOT_FOUND")?;
  let local = {
    let id = id.clone();
    off_worker(move || change_local(|list| Ok(remove(list, &id)))).await?
  };
  if !local {
    team_delete(&id).await?;
  }
  changed();
  Ok(())
}

/// Send a template to the team, or take it back to this device. The copy on
/// the other side goes only after the new one is saved, so none is lost.
#[tauri::command]
pub async fn share_agent_template(id: String, shared: bool) -> Result<OwnTemplate, String> {
  super::ensure_entitled().await?;
  let id = super::cloud::segment(&id, "TEMPLATE_NOT_FOUND")?;
  let not_found = || crate::backend_error("TEMPLATE_NOT_FOUND");
  let saved = if shared {
    let draft = off_worker(read_local)
      .await?
      .into_iter()
      .find(|template| template.id == id)
      .ok_or_else(not_found)?
      .draft;
    let saved = team_save(None, draft).await?;
    off_worker(move || change_local(|list| Ok(remove(list, &id)))).await?;
    saved
  } else {
    let template = team_list()
      .await?
      .into_iter()
      .find(|template| template.id == id)
      .ok_or_else(not_found)?;
    if !template.editable {
      return Err(crate::backend_error("TEMPLATE_READ_ONLY"));
    }
    let draft = checked(template.draft)?;
    let saved = off_worker(move || change_local(|list| add(list, draft))).await?;
    if let Err(e) = team_delete(&id).await {
      let copy = saved.id.clone();
      off_worker(move || change_local(|list| Ok(remove(list, &copy)))).await?;
      return Err(e);
    }
    saved
  };
  changed();
  Ok(saved)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn field(key: &str) -> Field {
    Field {
      key: key.into(),
      kind: FieldKind::Text,
      required: true,
      label: "City".into(),
    }
  }

  fn draft() -> TemplateDraft {
    TemplateDraft {
      name: " Hotels ".into(),
      description: " Cheap ones ".into(),
      prompt: " Find hotels in {{city}} ".into(),
      fields: vec![field("city")],
      columns: Vec::new(),
      effort: None,
    }
  }

  #[test]
  fn a_draft_is_trimmed_and_checked() {
    let ok = checked(draft()).unwrap();
    assert_eq!(
      (
        ok.name.as_str(),
        ok.description.as_str(),
        ok.prompt.as_str()
      ),
      ("Hotels", "Cheap ones", "Find hotels in {{city}}")
    );
    let refused = |edit: fn(&mut TemplateDraft)| {
      let mut bad = draft();
      edit(&mut bad);
      checked(bad).unwrap_err()
    };
    assert!(refused(|d| d.name = " ".into()).contains("NAME_CANNOT_BE_EMPTY"));
    assert!(refused(|d| d.prompt = " ".into()).contains("AGENT_PROMPT_EMPTY"));
    assert!(refused(|d| d.prompt = "x".repeat(8_001)).contains("AGENT_TEXT_TOO_LONG"));
    for bad in [
      refused(|d| d.name = "x".repeat(121)),
      refused(|d| d.description = "x".repeat(201)),
      refused(|d| d.fields = vec![field("city"), field("city")]),
      refused(|d| d.fields = vec![field("a b")]),
      refused(|d| d.fields = vec![field("City")]),
      refused(|d| d.fields[0].label = " ".into()),
      refused(|d| d.fields = (0..21).map(|n| field(&format!("f{n}"))).collect()),
    ] {
      assert!(bad.contains("AGENT_TEMPLATE_INVALID"), "{bad}");
    }
  }

  #[test]
  fn an_edit_and_a_removal_touch_only_their_template() {
    let mut list = Vec::new();
    let first = add(&mut list, checked(draft()).unwrap()).unwrap();
    let second = add(&mut list, checked(draft()).unwrap()).unwrap();
    assert_eq!(list[0].id, second.id, "newest first");
    let mut next = checked(draft()).unwrap();
    next.name = "Flights".into();
    let edited = edit(&mut list, &first.id, next).unwrap();
    assert_eq!(edited.id, first.id);
    assert_eq!(list[0].draft.name, "Flights");
    assert_eq!(list[1].draft.name, "Hotels");
    assert!(edit(&mut list, "gone", checked(draft()).unwrap()).is_none());
    assert!(!remove(&mut list, "gone"));
    assert!(remove(&mut list, &first.id));
    assert_eq!(list.len(), 1);
  }

  #[test]
  fn the_cloud_s_answer_reads_wrapped_or_bare() {
    let one = serde_json::json!({
      "id": "t1", "name": "Hotels", "description": "", "prompt": "Find {{city}}",
      "fields": [{ "key": "city", "type": "text", "required": true, "label": "City" }],
      "columns": [{ "name": "Price", "type": "number" }],
      "effort": "fast", "updatedAt": "2026-12-29T00:00:00Z", "editable": false, "author": "anna@example.com"
    });
    for body in [
      serde_json::json!({ "templates": [one.clone()] }),
      serde_json::json!([one]),
    ] {
      let list = match serde_json::from_value::<Listed>(body).unwrap() {
        Listed::Wrapped { templates } | Listed::Bare(templates) => templates,
      };
      let template = from_team(list.into_iter().next().unwrap());
      assert!(template.shared && !template.editable);
      assert_eq!(template.draft.fields[0].kind, FieldKind::Text);
      let shown = serde_json::to_value(&template).unwrap();
      assert_eq!(shown["updatedAt"], "2026-12-29T00:00:00Z");
      assert_eq!(shown["columns"][0]["type"], "number");
    }
  }
}
