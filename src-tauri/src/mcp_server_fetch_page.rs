//! One request through a browser's own network stack, as the page would make
//! it: a navigation whose method, headers and body are set before it leaves,
//! then the document it loaded, as text, HTML or JSON.

use crate::cdp_target::CdpTarget;
use serde_json::{json, Value};
use std::time::Duration;

const LOAD_WAIT: Duration = Duration::from_secs(45);

pub(super) struct Request {
  pub url: String,
  pub method: Option<String>,
  pub headers: Vec<(String, String)>,
  pub body: Option<String>,
  pub format: String,
}

impl Request {
  fn overrides(&self) -> bool {
    self.method.as_deref().is_some_and(|method| method != "GET")
      || !self.headers.is_empty()
      || self.body.is_some()
  }

  /// `Fetch.continueRequest` for the document request.
  fn continue_params(&self, request_id: &str) -> Value {
    use base64::{engine::general_purpose, Engine as _};
    let mut params = json!({ "requestId": request_id });
    if let Some(method) = &self.method {
      params["method"] = json!(method);
    }
    if let Some(body) = &self.body {
      params["postData"] = json!(general_purpose::STANDARD.encode(body.as_bytes()));
    }
    if !self.headers.is_empty() {
      params["headers"] = Value::Array(
        self
          .headers
          .iter()
          .map(|(name, value)| json!({ "name": name, "value": value }))
          .collect(),
      );
    }
    params
  }
}

/// What a page shows, for `format`.
fn content_expression(format: &str) -> &'static str {
  match format {
    "html" => "document.documentElement ? document.documentElement.outerHTML : ''",
    "json" => "(() => { const text = document.body ? document.body.innerText : ''; try { return JSON.parse(text); } catch (e) { return text; } })()",
    _ => "document.body ? document.body.innerText : ''",
  }
}

/// Loads `request` in `target`'s page and answers what it shows.
pub(super) async fn run(target: &CdpTarget, request: &Request) -> Result<Value, String> {
  let mut page = target
    .connect()
    .await
    .map_err(|_| "FETCH_PAGE_FAILED".to_string())?;
  let outcome = load(&mut page, request).await;
  page.close().await;
  outcome
}

async fn load(
  page: &mut crate::cdp_target::CdpConnection,
  request: &Request,
) -> Result<Value, String> {
  let fail = |_| "FETCH_PAGE_FAILED".to_string();
  page.call(1, "Page.enable", json!({})).await.map_err(fail)?;
  page
    .call(4, "Network.enable", json!({}))
    .await
    .map_err(fail)?;
  let intercept = request.overrides();
  if intercept {
    page
      .call(
        2,
        "Fetch.enable",
        json!({ "patterns": [{ "urlPattern": "*", "resourceType": "Document", "requestStage": "Request" }] }),
      )
      .await
      .map_err(fail)?;
  }
  page
    .send_command(3, "Page.navigate", json!({ "url": request.url }))
    .await
    .map_err(fail)?;
  let mut status: Option<i64> = None;
  let mut overridden = false;
  let mut next_id = 10;
  let deadline = tokio::time::Instant::now() + LOAD_WAIT;
  loop {
    let text = match tokio::time::timeout_at(deadline, page.next_text()).await {
      Ok(Some(Ok(text))) => text,
      Ok(_) => return Err("FETCH_PAGE_FAILED".to_string()),
      Err(_) => return Err("FETCH_PAGE_TIMEOUT".to_string()),
    };
    let Ok(message) = crate::cdp_target::parse_frame(&text) else {
      continue;
    };
    if message.get("id").and_then(Value::as_u64) == Some(3) {
      if let Some(error) = message.pointer("/result/errorText").and_then(Value::as_str) {
        return Err(format!("FETCH_PAGE_FAILED: {error}"));
      }
      continue;
    }
    match message.get("method").and_then(Value::as_str) {
      Some("Fetch.requestPaused") => {
        let Some(request_id) = message.pointer("/params/requestId").and_then(Value::as_str) else {
          continue;
        };
        let params = if overridden {
          json!({ "requestId": request_id })
        } else {
          overridden = true;
          request.continue_params(request_id)
        };
        let _ = page
          .send_command(next_id, "Fetch.continueRequest", params)
          .await;
        next_id += 1;
      }
      Some("Network.responseReceived")
        if status.is_none()
          && message.pointer("/params/type").and_then(Value::as_str) == Some("Document") =>
      {
        status = message
          .pointer("/params/response/status")
          .and_then(Value::as_i64);
      }
      Some("Page.loadEventFired") => break,
      _ => {}
    }
  }
  if intercept {
    let _ = page.call(next_id, "Fetch.disable", json!({})).await;
    next_id += 1;
  }
  let landed = page
    .call(
      next_id,
      "Runtime.evaluate",
      json!({
        "expression": format!(
          "({{ url: location.href, title: document.title, content: {} }})",
          content_expression(&request.format)
        ),
        "returnByValue": true,
      }),
    )
    .await
    .map_err(fail)?;
  let mut answer = landed
    .pointer("/result/value")
    .cloned()
    .filter(Value::is_object)
    .ok_or_else(|| "FETCH_PAGE_FAILED".to_string())?;
  answer["format"] = json!(request.format);
  answer["http_status"] = json!(status);
  Ok(answer)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn request(method: Option<&str>, body: Option<&str>) -> Request {
    Request {
      url: "https://example.test/api".to_string(),
      method: method.map(str::to_string),
      headers: vec![("Accept".to_string(), "application/json".to_string())],
      body: body.map(str::to_string),
      format: "json".to_string(),
    }
  }

  #[test]
  fn a_request_with_a_body_overrides_the_navigation() {
    let post = request(Some("POST"), Some("{\"a\":1}"));
    assert!(post.overrides());
    let params = post.continue_params("r1");
    assert_eq!(params["method"], "POST");
    assert_eq!(params["postData"], "eyJhIjoxfQ==");
    assert_eq!(params["headers"][0]["name"], "Accept");

    let plain = Request {
      headers: Vec::new(),
      ..request(Some("GET"), None)
    };
    assert!(!plain.overrides());
    assert!(content_expression("html").contains("outerHTML"));
    assert!(content_expression("json").contains("JSON.parse"));
  }
}
