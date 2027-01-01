//! Tools that move bytes and secrets without passing them through the model:
//! one-time transfer URLs, downloads and screenshots as files, and secrets
//! held by reference.

use super::{form_element, ElementRef, McpCaller, McpError, McpServer, McpTool, FORM_GROUP};
use crate::mcp_transfer::{Incoming, Outgoing, TransferError};
use crate::wayfern_cdp::WayfernSession;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

const SECRET_READ_FN: &str = "function () { const value = (typeof this.value === 'string') ? this.value : this.textContent; return value == null ? '' : String(value); }";
const SECRET_ASSIGN_FN: &str = "function (name, value) { globalThis[name] = value; return true; }";

/// One saved screenshot: its reference, bytes and format.
type Shot = (String, Vec<u8>, String);

/// Screenshots saved for each holder, newest last.
static SCREENSHOTS: Mutex<Option<HashMap<String, Vec<Shot>>>> = Mutex::new(None);

fn element_properties() -> Value {
  json!({
    "selector": { "type": "string", "description": "CSS selector of the element" },
    "locator": crate::mcp_server::locator_schema("The element, as resolve_locator describes it"),
    "index": { "type": "integer", "description": "Index from get_interactive_elements" },
    "element_id": { "type": "string", "description": "An element id from perceive_page" }
  })
}

pub(super) fn tools() -> Vec<McpTool> {
  let tool = |name: &str, description: &str, input_schema: Value| McpTool {
    name: name.to_string(),
    description: description.to_string(),
    input_schema,
  };
  let mut from_page = element_properties();
  from_page["profile_id"] =
    json!({ "type": "string", "description": "The UUID of the running profile" });
  from_page["expression"] = json!({
    "type": "string",
    "description": "JavaScript whose value (a string, or a promise of one) is the secret. Give this or one element."
  });
  let mut to_page = element_properties();
  to_page["profile_id"] =
    json!({ "type": "string", "description": "The UUID of the running profile" });
  to_page["secret_ref"] = json!({ "type": "string", "description": "The secret, as secret_from_page or transfer_in named it" });
  to_page["js_variable"] = json!({
    "type": "string",
    "description": "Set this global variable of the page to the secret instead of typing it into an element"
  });
  to_page["expected_origin"] = json!({
    "type": "string",
    "description": "The site the page must be on, such as https://accounts.example.com (its scheme, host and port count, the rest of an address is ignored). Checked right before the first key: on another site nothing is typed, and the call fails with TYPE_NOT_APPLIED, reason wrong_page. Give it whenever you know the site"
  });
  to_page["clear_first"] =
    json!({ "type": "boolean", "description": "Clear the field before typing (default: true)" });
  vec![
    tool(
      "transfer_in",
      "Get a one-time URL to upload a file from your own shell to Donut, so its bytes never pass through a tool call: run `curl -fsS -T <path> '<url>'`. kind file: then give the ref to file_upload as {\"ref\": ...}. kind secret: the content becomes a held secret, for secret_to_page or transfer_out; it never appears in any answer. The URL works once and expires at expires_at.",
      json!({
        "type": "object",
        "properties": {
          "kind": { "type": "string", "enum": ["file", "secret"] },
          "file_name": { "type": "string", "description": "kind file: the name the file has when uploaded to a page (report.pdf)" }
        },
        "required": ["kind"]
      }),
    ),
    tool(
      "transfer_out",
      "Get a one-time URL to fetch something from Donut into your own shell, so its bytes never pass through a tool call: run `curl -fsS -o <path> '<url>'` (for a secret, then chmod 600 the file). kind download: a finished download of a profile running on this computer (ref is its id from list_downloads; profile_id required). kind screenshot: a ref from save_screenshot. kind file: a ref from transfer_in. kind secret: a held secret ref. The URL works once and expires at expires_at.",
      json!({
        "type": "object",
        "properties": {
          "kind": { "type": "string", "enum": ["download", "screenshot", "file", "secret"] },
          "ref": { "type": "string", "description": "What to fetch, by its id or reference" },
          "profile_id": { "type": "string", "description": "kind download: the profile whose download it is" },
          "delete_after": { "type": "boolean", "description": "kind download: delete the file from the browser's computer once you have fetched it (default: false)" }
        },
        "required": ["kind", "ref"]
      }),
    ),
    tool(
      "download_fetch",
      "Fetch a finished download of a profile running on this computer into your own shell: answers a one-time URL for `curl -fsS -o <path> '<url>'`, and by default deletes the browser's copy once you have it. Take the id from list_downloads.",
      json!({
        "type": "object",
        "properties": {
          "profile_id": { "type": "string", "description": "The UUID of the running profile" },
          "id": { "type": "string", "description": "The download's id from list_downloads" },
          "delete_after": { "type": "boolean", "description": "Delete the browser's copy once you have fetched it (default: true)" }
        },
        "required": ["profile_id", "id"]
      }),
    ),
    tool(
      "save_screenshot",
      "Take a screenshot as a file: answers a one-time URL for `curl -fsS -o <path> '<url>'` and a ref that transfer_out offers again, for the newest screenshots. The image never passes through a tool call.",
      json!({
        "type": "object",
        "properties": {
          "profile_id": { "type": "string", "description": "The UUID of the running profile" },
          "full_page": { "type": "boolean", "description": "The whole page, not only the visible part (default: false)" },
          "format": { "type": "string", "enum": ["png", "jpeg", "webp"], "description": "Default: png" },
          "quality": { "type": "integer", "description": "jpeg and webp quality, 0 to 100" },
          "max_width": { "type": "integer", "description": "The widest the image may be, in pixels (default: 1280, and up to 2000 for a page wider than 1970)" },
          "redact": { "type": "boolean", "description": "Black out what the screenshot tool's redact does: password fields, filled card fields, card numbers, other private text, and frames inside the page that have any of these or cannot be checked (default: false)" }
        },
        "required": ["profile_id"]
      }),
    ),
    tool(
      "secret_from_page",
      "Read a secret (a password, token or one-time code) from the page and hold it in Donut for a limited time. Answers only a secret_ref and its length; the value never appears in any answer, error or log. Use the ref with secret_to_page or transfer_out.",
      json!({ "type": "object", "properties": from_page, "required": ["profile_id"] }),
    ),
    tool(
      "secret_to_page",
      "Type a held secret into an element as a person types, or set a page variable to it. The value never appears in the answer.",
      json!({ "type": "object", "properties": to_page, "required": ["profile_id", "secret_ref"] }),
    ),
    tool(
      "evaluate_start",
      "Start a long script (many fetches, a slow page) that may take longer than one tool call. Answers a job_id at once; read the outcome with evaluate_result. The script runs as an async function body would: await works, and the value of the last expression (or of the promise) is the result, returned by value. The result is kept in Donut, never in the page.",
      json!({
        "type": "object",
        "properties": {
          "profile_id": { "type": "string", "description": "The UUID of the running profile" },
          "script": { "type": "string", "description": "JavaScript expression; a promise is awaited" }
        },
        "required": ["profile_id", "script"]
      }),
    ),
    tool(
      "evaluate_result",
      "The outcome of an evaluate_start job: status running, done (with value and type, or navigated when the script took the page away) or failed (with error). wait_ms waits for the job to end, up to what one call allows.",
      json!({
        "type": "object",
        "properties": {
          "job_id": { "type": "string" },
          "wait_ms": { "type": "integer", "description": "How long to wait for the job to end (default: 0)" }
        },
        "required": ["job_id"]
      }),
    ),
    tool(
      "evaluate_cancel",
      "Stop an evaluate_start job and forget it.",
      json!({
        "type": "object",
        "properties": { "job_id": { "type": "string" } },
        "required": ["job_id"]
      }),
    ),
    tool(
      "get_exit_info",
      "Where the profile's traffic comes out, measured by Donut outside the browser, without loading any page in the profile: public IP, country and city of the exit, through the profile's own route (the proxy or VPN of its running browser, here or in the cloud, else its stored proxy, else this computer's connection), and the timezone and language its identity shows pages.",
      json!({
        "type": "object",
        "properties": { "profile_id": { "type": "string", "description": "The UUID of the profile" } },
        "required": ["profile_id"]
      }),
    ),
    tool(
      "open_scratch_browser",
      "Open a temporary browser in the cloud for this session: a new profile is made, synced, and run remotely. It is stopped and deleted for good when you close it, when its time is up, or when this MCP session ends, and it uses remote hours like any cloud session. Answers scratch_id, state (creating, syncing, starting, live or failed) and profile_id; the page tools act on it by that profile_id once state is live. Waits as long as one call allows; when not yet live, call get_scratch_browser with wait true.",
      json!({
        "type": "object",
        "properties": {
          "os": { "type": "string", "enum": ["windows", "macos", "linux"], "description": "The operating system its identity shows" },
          "proxy_id": { "type": "string", "description": "A stored proxy to route it through" }
        }
      }),
    ),
    tool(
      "get_scratch_browser",
      "The state of a temporary cloud browser from open_scratch_browser. wait waits, as long as one call allows, until it is live or failed.",
      json!({
        "type": "object",
        "properties": {
          "scratch_id": { "type": "string" },
          "wait": { "type": "boolean", "description": "Default: false" }
        },
        "required": ["scratch_id"]
      }),
    ),
    tool(
      "close_scratch_browser",
      "Stop a temporary cloud browser and delete its profile for good.",
      json!({
        "type": "object",
        "properties": { "scratch_id": { "type": "string" } },
        "required": ["scratch_id"]
      }),
    ),
    tool(
      "fetch_page",
      "Load a URL in this session's temporary cloud browser (one is opened, or the live one reused) and answer what it shows: format text (the visible text), html, or json (the body parsed as JSON). method, headers and body go with the request through the browser's own network stack, as the site's own pages would send them, so a site's JSON API can be called as that browser. Answers url, title, http_status and content; when the browser is still starting, answers its state and scratch_id to call again with. Uses remote hours.",
      json!({
        "type": "object",
        "properties": {
          "url": { "type": "string" },
          "format": { "type": "string", "enum": ["text", "html", "json"], "description": "Default: text" },
          "method": { "type": "string", "description": "Default: GET" },
          "headers": { "type": "object", "description": "Request headers by name", "additionalProperties": { "type": "string" } },
          "body": { "type": "string", "description": "The request body" },
          "scratch_id": { "type": "string", "description": "The temporary cloud browser to use, as open_scratch_browser or fetch_page named it" },
          "os": { "type": "string", "enum": ["windows", "macos", "linux"], "description": "For a new temporary browser" },
          "proxy_id": { "type": "string", "description": "For a new temporary browser" },
          "max_chars": { "type": "integer", "description": "The most characters of content answered (default: 20000)" }
        },
        "required": ["url"]
      }),
    ),
    tool(
      "forget_secret",
      "Drop a held secret now instead of when its time is up.",
      json!({
        "type": "object",
        "properties": { "secret_ref": { "type": "string" } },
        "required": ["secret_ref"]
      }),
    ),
  ]
}

fn failed(code: &str) -> McpError {
  McpError {
    code: -32000,
    message: crate::backend_error(code),
    data: Some(json!({ "code": code })),
  }
}

fn transfer_failed(error: TransferError) -> McpError {
  failed(error.code())
}

fn secret_failed(error: crate::mcp_secrets::SecretError) -> McpError {
  failed(error.code())
}

impl<'a> McpCaller<'a> {
  /// Who may use what an earlier call was given a reference to: a secret, a
  /// file, a script that runs. That is the credential, because some clients open
  /// a session for each call. Without one it is the session.
  pub(super) fn holder(&self) -> Option<&'a str> {
    self.credential.or(self.session)
  }
}

fn require_holder<'a>(caller: McpCaller<'a>) -> Result<&'a str, McpError> {
  caller
    .holder()
    .ok_or_else(|| failed("MCP_SESSION_REQUIRED"))
}

fn expires_at(ms: u64) -> String {
  chrono::DateTime::from_timestamp_millis(ms as i64)
    .map(|time| time.to_rfc3339())
    .unwrap_or_default()
}

fn out_answer(offer: &crate::mcp_transfer::Offer, bytes: u64, sha256: Option<String>) -> Value {
  let mut answer = json!({
    "url": offer.url,
    "expires_at": expires_at(offer.expires_at_ms),
    "bytes": bytes,
    "fetch": format!("curl -fsS -o <path> '{}'", offer.url),
  });
  if let Some(sha256) = sha256 {
    answer["sha256"] = json!(sha256);
  }
  answer
}

fn keep_screenshot(holder: &str, bytes: Vec<u8>, format: &str) -> String {
  let random: [u8; 8] = rand::random();
  let reference = format!(
    "screenshot_{}",
    random
      .iter()
      .map(|b| format!("{b:02x}"))
      .collect::<String>()
  );
  let keep = crate::mcp_policy::current()
    .transfer
    .map_or(1, |policy| policy.max_open.max(1));
  let mut guard = SCREENSHOTS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let kept = guard
    .get_or_insert_with(HashMap::new)
    .entry(holder.to_string())
    .or_default();
  kept.push((reference.clone(), bytes, format.to_string()));
  while kept.len() > keep {
    kept.remove(0);
  }
  reference
}

fn kept_screenshot(holder: &str, reference: &str) -> Option<Vec<u8>> {
  SCREENSHOTS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .as_ref()?
    .get(holder)?
    .iter()
    .find(|(kept, _, _)| kept == reference)
    .map(|(_, bytes, _)| bytes.clone())
}

pub(super) fn session_ended(session: &str) {
  if let Some(kept) = SCREENSHOTS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .as_mut()
  {
    kept.remove(session);
  }
}

/// The finished download `id` in a `Wayfern.getDownloads` reply: its file
/// and size.
fn finished_download(reply: &Value, id: &str) -> Result<(std::path::PathBuf, u64), &'static str> {
  let entry = reply
    .get("downloads")
    .and_then(Value::as_array)
    .and_then(|list| {
      list
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
    })
    .ok_or("DOWNLOAD_NOT_FOUND")?;
  if entry.get("state").and_then(Value::as_str) != Some("completed") {
    return Err("DOWNLOAD_NOT_FINISHED");
  }
  let path = entry
    .get("filePath")
    .and_then(Value::as_str)
    .filter(|path| !path.is_empty())
    .ok_or("DOWNLOAD_NOT_FOUND")?;
  let path = std::path::PathBuf::from(path);
  let bytes = std::fs::metadata(&path)
    .map_err(|_| "DOWNLOAD_FILE_GONE")?
    .len();
  Ok((path, bytes))
}

fn file_sha256(path: &std::path::Path) -> Option<String> {
  use sha2::{Digest, Sha256};
  use std::io::Read;
  let mut file = std::fs::File::open(path).ok()?;
  let mut hasher = Sha256::new();
  let mut buffer = vec![0u8; 64 * 1024];
  loop {
    let read = file.read(&mut buffer).ok()?;
    if read == 0 {
      break;
    }
    hasher.update(&buffer[..read]);
  }
  Some(
    hasher
      .finalize()
      .iter()
      .map(|b| format!("{b:02x}"))
      .collect(),
  )
}

impl McpServer {
  /// Runs one of [`tools`], or `None` for any other name.
  pub(super) async fn dispatch_agent_tool(
    &self,
    caller: McpCaller<'_>,
    name: &str,
    arguments: &Value,
  ) -> Option<Result<Value, McpError>> {
    Some(match name {
      "transfer_in" => self.handle_transfer_in(caller, arguments).await,
      "transfer_out" => self.handle_transfer_out(caller, arguments, false).await,
      "download_fetch" => self.handle_transfer_out(caller, arguments, true).await,
      "save_screenshot" => self.handle_save_screenshot(caller, arguments).await,
      "secret_from_page" => self.handle_secret_from_page(caller, arguments).await,
      "secret_to_page" => self.handle_secret_to_page(caller, arguments).await,
      "evaluate_start" => self.handle_evaluate_start(caller, arguments).await,
      "open_scratch_browser" | "get_scratch_browser" | "close_scratch_browser" | "fetch_page" => {
        match require_holder(caller) {
          Ok(holder) => {
            McpServer::instance()
              .handle_scratch_tool(caller.session.unwrap_or(holder), holder, name, arguments)
              .await
          }
          Err(error) => Err(error),
        }
      }
      "get_exit_info" => self.handle_get_exit_info(arguments).await,
      "evaluate_result" => {
        async {
          let holder = require_holder(caller)?;
          let job_id = Self::require_str(arguments, "job_id")?;
          let budget = crate::mcp_policy::call_budget().unwrap_or_default();
          let wait = arguments
            .get("wait_ms")
            .and_then(Value::as_u64)
            .map_or(std::time::Duration::ZERO, std::time::Duration::from_millis)
            .min(budget);
          let answer = crate::mcp_jobs::result(holder, job_id, wait)
            .await
            .map_err(|e| failed(e.code()))?;
          Self::json_content(&answer)
        }
        .await
      }
      "evaluate_cancel" => (|| {
        let holder = require_holder(caller)?;
        let job_id = Self::require_str(arguments, "job_id")?;
        crate::mcp_jobs::cancel(holder, job_id).map_err(|e| failed(e.code()))?;
        Self::json_content(&json!({ "cancelled": job_id }))
      })(),
      "forget_secret" => (|| {
        let holder = require_holder(caller)?;
        let reference = Self::require_str(arguments, "secret_ref")?;
        Self::json_content(&json!({
          "forgotten": crate::mcp_secrets::forget(holder, reference)
        }))
      })(),
      _ => return None,
    })
  }

  async fn handle_get_exit_info(&self, arguments: &Value) -> Result<Value, McpError> {
    let profile_id = Self::require_str(arguments, "profile_id")?;
    let profile = self.get_wayfern_profile(profile_id)?;
    let running = crate::proxy_manager::PROXY_MANAGER.local_url_for_profile(profile_id);
    let stored = profile.proxy_id.as_deref().and_then(|proxy_id| {
      crate::proxy_manager::PROXY_MANAGER.resolve_proxy_for_profile(proxy_id, profile_id)
    });
    let in_cloud = match running {
      Some(_) => None,
      None => crate::cdp_target::remote_target(&profile)
        .await
        .map_err(|_| failed("EXIT_PROBE_FAILED"))?,
    };
    if let Some(target) = in_cloud {
      let ip = tokio::time::timeout(
        std::time::Duration::from_secs(40),
        crate::mcp_remote_exit::address(&target),
      )
      .await
      .map_err(|_| failed("EXIT_PROBE_FAILED"))?
      .map_err(|e| {
        log::debug!("Exit of a cloud session not measured profile={profile_id} err=\"{e}\"");
        failed("EXIT_PROBE_FAILED")
      })?;
      return Self::exit_answer(&profile, "cloud_session", &ip);
    }
    let (via, route) = match (running, stored) {
      (Some(url), _) => (Some(url), "running_browser"),
      (None, Some(settings)) => (
        Some(
          crate::fingerprint_consistency::probe_url_of(&settings)
            .ok_or_else(|| failed("EXIT_PROBE_UNSUPPORTED"))?,
        ),
        "stored_proxy",
      ),
      (None, None) if profile.vpn_id.is_some() => return Err(failed("EXIT_NEEDS_RUNNING_BROWSER")),
      (None, None) => (None, "direct"),
    };
    let ip = tokio::time::timeout(
      std::time::Duration::from_secs(20),
      crate::ip_utils::fetch_public_ip(via.as_deref()),
    )
    .await
    .map_err(|_| failed("EXIT_PROBE_FAILED"))?
    .map_err(|_| failed("EXIT_PROBE_FAILED"))?;
    Self::exit_answer(&profile, route, &ip)
  }

  fn exit_answer(
    profile: &crate::profile::BrowserProfile,
    route: &str,
    ip: &str,
  ) -> Result<Value, McpError> {
    let (city, country, country_code) = crate::geolocation::lookup_place(ip);
    let exit_timezone = crate::geolocation::get_geolocation(ip)
      .ok()
      .map(|geo| geo.timezone);
    let (timezone, language) = crate::fingerprint_consistency::identity_locale(profile);
    Self::json_content(&json!({
      "profile_id": profile.id.to_string(),
      "route": route,
      "ip": ip,
      "country": country,
      "country_code": country_code,
      "city": city,
      "exit_timezone": exit_timezone,
      "identity": { "timezone": timezone, "language": language },
    }))
  }

  async fn handle_evaluate_start(
    &self,
    caller: McpCaller<'_>,
    arguments: &Value,
  ) -> Result<Value, McpError> {
    let holder = require_holder(caller)?;
    let profile_id = Self::require_str(arguments, "profile_id")?;
    let script = Self::require_str(arguments, "script")?;
    let target = self.resolve_cdp_target(profile_id).await?;
    let job_id = crate::mcp_jobs::start(
      holder,
      profile_id,
      crate::mcp_tab_scope::used_tab(),
      target,
      script.to_string(),
    )
    .map_err(|e| failed(e.code()))?;
    Self::json_content(&json!({ "job_id": job_id, "status": "running" }))
  }

  async fn handle_transfer_in(
    &self,
    caller: McpCaller<'_>,
    arguments: &Value,
  ) -> Result<Value, McpError> {
    let holder = require_holder(caller)?;
    let kind = match Self::require_str(arguments, "kind")? {
      "file" => Incoming::File {
        name: arguments
          .get("file_name")
          .and_then(Value::as_str)
          .and_then(crate::agent_uploads::clean_name),
      },
      "secret" => Incoming::Secret,
      _ => return Err(failed("TRANSFER_BAD_REQUEST")),
    };
    let (offer, reference) = crate::mcp_transfer::offer_in(holder, kind)
      .await
      .map_err(transfer_failed)?;
    Self::json_content(&json!({
      "url": offer.url,
      "ref": reference,
      "expires_at": expires_at(offer.expires_at_ms),
      "max_bytes": offer.max_bytes,
      "upload": format!("curl -fsS -T <path> '{}'", offer.url),
    }))
  }

  async fn handle_transfer_out(
    &self,
    caller: McpCaller<'_>,
    arguments: &Value,
    fetch_download: bool,
  ) -> Result<Value, McpError> {
    let holder = require_holder(caller)?;
    let (kind, reference) = if fetch_download {
      ("download", Self::require_str(arguments, "id")?)
    } else {
      (
        Self::require_str(arguments, "kind")?,
        Self::require_str(arguments, "ref")?,
      )
    };
    let (outgoing, bytes, sha256) = match kind {
      "secret" => {
        let bytes = crate::mcp_secrets::length(holder, reference).map_err(secret_failed)? as u64;
        (
          Outgoing::Secret {
            reference: reference.to_string(),
          },
          bytes,
          None,
        )
      }
      "file" => {
        let received =
          crate::mcp_transfer::received_file(holder, reference).map_err(transfer_failed)?;
        (
          Outgoing::File {
            path: received.path,
            delete_after: false,
          },
          received.bytes,
          Some(received.sha256),
        )
      }
      "screenshot" => {
        let bytes = kept_screenshot(holder, reference)
          .ok_or_else(|| transfer_failed(TransferError::NotFound))?;
        let sha256 = crate::mcp_transfer::sha256_hex(&bytes);
        let length = bytes.len() as u64;
        (Outgoing::Bytes(bytes), length, Some(sha256))
      }
      "download" => {
        let profile_id = Self::require_str(arguments, "profile_id")?;
        let delete_after = arguments
          .get("delete_after")
          .and_then(Value::as_bool)
          .unwrap_or(fetch_download);
        let target = self.resolve_cdp_target(profile_id).await?;
        if target.is_remote() {
          return Err(failed("DOWNLOAD_FETCH_LOCAL_ONLY"));
        }
        let listed = self
          .send_cdp(&target, "Wayfern.getDownloads", json!({}))
          .await?;
        let (path, bytes) = finished_download(&listed, reference).map_err(failed)?;
        let sha256 = file_sha256(&path);
        (Outgoing::File { path, delete_after }, bytes, sha256)
      }
      _ => return Err(failed("TRANSFER_BAD_REQUEST")),
    };
    let offer = crate::mcp_transfer::offer_out(holder, outgoing, bytes)
      .await
      .map_err(transfer_failed)?;
    Self::json_content(&out_answer(&offer, bytes, sha256))
  }

  async fn handle_save_screenshot(
    &self,
    caller: McpCaller<'_>,
    arguments: &Value,
  ) -> Result<Value, McpError> {
    use base64::{engine::general_purpose, Engine as _};
    let holder = require_holder(caller)?;
    let (data, format) = self.capture_screenshot(arguments, "png").await?;
    let bytes = general_purpose::STANDARD
      .decode(data.as_bytes())
      .map_err(|_| failed("SCREENSHOT_FAILED"))?;
    let sha256 = crate::mcp_transfer::sha256_hex(&bytes);
    let length = bytes.len() as u64;
    let reference = keep_screenshot(holder, bytes.clone(), &format);
    let offer = crate::mcp_transfer::offer_out(holder, Outgoing::Bytes(bytes), length)
      .await
      .map_err(transfer_failed)?;
    let mut answer = out_answer(&offer, length, Some(sha256));
    answer["ref"] = json!(reference);
    answer["format"] = json!(format);
    Self::json_content(&answer)
  }

  /// The element `arguments` names, when they name one.
  async fn named_element(
    &self,
    caller: McpCaller<'_>,
    profile_id: &str,
    arguments: &Value,
  ) -> Result<Option<ElementRef>, McpError> {
    let named = ["selector", "locator", "index", "element_id"]
      .iter()
      .any(|key| arguments.get(key).is_some_and(|v| !v.is_null()));
    if !named {
      return Ok(None);
    }
    self
      .form_element_ref(caller, profile_id, arguments)
      .await
      .map(Some)
  }

  async fn handle_secret_from_page(
    &self,
    caller: McpCaller<'_>,
    arguments: &Value,
  ) -> Result<Value, McpError> {
    let holder = require_holder(caller)?;
    let profile_id = Self::require_str(arguments, "profile_id")?;
    let expression = arguments
      .get("expression")
      .and_then(Value::as_str)
      .filter(|e| !e.trim().is_empty());
    let element = self.named_element(caller, profile_id, arguments).await?;
    let ctx = self.agent_context(profile_id).await?;
    let mut page = WayfernSession::open(&ctx.target)
      .await
      .map_err(|e| super::AgentError::from(e).into_mcp())?;
    let outcome = async {
      let reply = match (expression, &element) {
        (Some(expression), None) => page
          .call(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
          )
          .await
          .map_err(super::AgentError::from)?,
        (None, Some(element)) => {
          let (object, _) = form_element(&mut page, element).await?;
          page
            .call(
              "Runtime.callFunctionOn",
              json!({ "objectId": object, "functionDeclaration": SECRET_READ_FN, "returnByValue": true }),
            )
            .await
            .map_err(super::AgentError::from)?
        }
        _ => {
          return Err(super::AgentError::InvalidArgument(
            "Give either expression or one element (selector, locator, index or element_id)"
              .to_string(),
          ))
        }
      };
      if reply.get("exceptionDetails").is_some() {
        return Err(super::AgentError::InvalidArgument(
          "The expression threw; the secret was not read".to_string(),
        ));
      }
      let value = match reply.pointer("/result/value") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => {
          return Err(super::AgentError::InvalidArgument(
            "The expression did not give a string".to_string(),
          ))
        }
      };
      Ok(value)
    }
    .await;
    let _ = page
      .call(
        "Runtime.releaseObjectGroup",
        json!({ "objectGroup": FORM_GROUP }),
      )
      .await;
    page.close().await;
    let value = outcome.map_err(super::AgentError::into_mcp)?;
    let length = value.chars().count();
    let reference = crate::mcp_secrets::store(holder, value.into_bytes()).map_err(secret_failed)?;
    Self::json_content(&json!({ "secret_ref": reference, "length": length }))
  }

  async fn handle_secret_to_page(
    &self,
    caller: McpCaller<'_>,
    arguments: &Value,
  ) -> Result<Value, McpError> {
    let holder = require_holder(caller)?;
    let profile_id = Self::require_str(arguments, "profile_id")?;
    let reference = Self::require_str(arguments, "secret_ref")?;
    let value =
      crate::mcp_secrets::with_value(holder, reference, |bytes| String::from_utf8(bytes.to_vec()))
        .map_err(secret_failed)?
        .map_err(|_| failed("SECRET_NOT_TEXT"))?;
    let variable = arguments
      .get("js_variable")
      .and_then(Value::as_str)
      .filter(|name| !name.trim().is_empty());
    let origin = arguments
      .get("expected_origin")
      .and_then(Value::as_str)
      .filter(|origin| !origin.trim().is_empty())
      .map(super::PageOrigin::parse)
      .transpose()
      .map_err(super::AgentError::into_mcp)?;
    let element = self.named_element(caller, profile_id, arguments).await?;
    let ctx = self.agent_context(profile_id).await?;
    match (variable, element) {
      (Some(name), None) => {
        let mut page = WayfernSession::open(&ctx.target)
          .await
          .map_err(|e| super::AgentError::from(e).into_mcp())?;
        let global = page
          .call(
            "Runtime.evaluate",
            json!({ "expression": "globalThis", "returnByValue": false }),
          )
          .await;
        // The object belongs to the page it was read from, so a page that
        // leaves after this check takes it along.
        if let Some(origin) = &origin {
          if let Err(refused) = origin.check(&mut page).await {
            page.close().await;
            return Err(refused.into_mcp());
          }
        }
        let outcome = match global.ok().and_then(|reply| {
          reply
            .pointer("/result/objectId")
            .and_then(Value::as_str)
            .map(str::to_string)
        }) {
          Some(object) => page
            .call(
              "Runtime.callFunctionOn",
              json!({
                "objectId": object,
                "functionDeclaration": SECRET_ASSIGN_FN,
                "arguments": [{ "value": name }, { "value": value }],
                "returnByValue": true,
              }),
            )
            .await
            .map(|_| ())
            .map_err(|_| failed("SECRET_NOT_SET")),
          None => Err(failed("SECRET_NOT_SET")),
        };
        page.close().await;
        outcome?;
        Self::json_content(&json!({ "set": name, "secret_ref": reference }))
      }
      (None, Some(element)) => {
        let clear_first = arguments
          .get("clear_first")
          .and_then(Value::as_bool)
          .unwrap_or(true);
        let typed = super::agent_type_secret(&ctx, &element, &value, clear_first, origin.as_ref())
          .await
          .map_err(super::AgentError::into_mcp)?;
        Self::json_content(&typed)
      }
      _ => Err(McpError {
        code: -32602,
        message: "Give either js_variable or one element (selector, locator, index or element_id)"
          .to_string(),
        data: None,
      }),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_download_is_fetched_only_when_finished_and_on_disk() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("report.pdf");
    std::fs::write(&file, b"pdf").unwrap();
    let reply = json!({ "downloads": [
      { "id": "1", "state": "completed", "filePath": file.to_string_lossy() },
      { "id": "2", "state": "in_progress", "filePath": "/nowhere/x" },
      { "id": "3", "state": "completed", "filePath": dir.path().join("gone").to_string_lossy() }
    ]});
    assert_eq!(finished_download(&reply, "1"), Ok((file, 3)));
    assert_eq!(finished_download(&reply, "2"), Err("DOWNLOAD_NOT_FINISHED"));
    assert_eq!(finished_download(&reply, "3"), Err("DOWNLOAD_FILE_GONE"));
    assert_eq!(finished_download(&reply, "4"), Err("DOWNLOAD_NOT_FOUND"));
  }

  #[tokio::test]
  async fn a_client_with_a_session_for_each_call_finds_its_secret_again() {
    let mine = uuid::Uuid::new_v4().to_string();
    let reference = crate::mcp_secrets::hold_for_test(&mine, b"a secret of this test");
    let arguments = json!({ "secret_ref": reference });
    let forget = async |session: &str, credential: Option<&str>| {
      let caller = McpCaller {
        session: Some(session),
        credential,
        toolsets: None,
      };
      let answer = McpServer::instance()
        .dispatch_agent_tool(caller, "forget_secret", &arguments)
        .await
        .unwrap()
        .unwrap();
      answer["structuredContent"]["forgotten"].as_bool()
    };
    super::super::forget_session_state("first call");
    assert_eq!(
      forget("next call", Some("another credential")).await,
      Some(false)
    );
    assert_eq!(forget("next call", None).await, Some(false));
    assert_eq!(forget("next call", Some(&mine)).await, Some(true));
  }

  #[test]
  fn a_holder_keeps_its_own_newest_screenshots() {
    crate::mcp_policy::set_for_test(None);
    let first = keep_screenshot("s-shots", vec![1], "png");
    let second = keep_screenshot("s-shots", vec![2], "png");
    assert_eq!(
      kept_screenshot("s-shots", &first),
      None,
      "one kept without a policy"
    );
    assert_eq!(kept_screenshot("s-shots", &second), Some(vec![2]));
    assert_eq!(kept_screenshot("other", &second), None);
    session_ended("s-shots");
    assert_eq!(kept_screenshot("s-shots", &second), None);
  }
}
