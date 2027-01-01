//! A program on this computer asks for the local API.
//!
//! It listens on a port of `127.0.0.1` and opens
//! `donutbrowser://local-api?name=<its name>&port=<port>&state=<random text>`.
//! The person answers in the window, and the program gets one POST: the address
//! and the token of the API, or why there are none.
//!
//! A website can open the same link. It cannot listen on this computer, so the
//! answer never reaches it, and nothing changes before the person says yes.

use crate::api_server;
use crate::template_link::SCHEME;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

const HOST: &str = "local-api";
/// Always the same path, so a link cannot aim the answer at a route of another
/// local server.
const ANSWER_PATH: &str = "/donut-local-api";
const REQUESTED: &str = "local-api-request";
/// Pages that show the switch or the token read them again.
const CHANGED: &str = "local-api-changed";
/// How long a program waits for the person.
const WAITS: Duration = Duration::from_secs(5 * 60);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
const MOST_WAITING: usize = 5;
/// Below it are the ports of system services.
const LOWEST_PORT: u16 = 1024;
const STATE_CHARS: std::ops::RangeInclusive<usize> = 16..=128;

/// Links that Donut remembers after their answer.
const MOST_SEEN: usize = 20;

static WAITING: Mutex<VecDeque<Waiting>> = Mutex::new(VecDeque::new());
/// The states of the last links. The system can hand over one link twice as
/// the app starts, and the second can come after the answer to the first.
static SEEN: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

#[derive(Debug, Clone, PartialEq)]
struct Request {
  name: String,
  port: u16,
  /// Goes back with the answer, so the program knows that it is for its link.
  state: String,
}

struct Waiting {
  id: String,
  request: Request,
}

fn waiting() -> MutexGuard<'static, VecDeque<Waiting>> {
  WAITING.lock().unwrap_or_else(|p| p.into_inner())
}

fn read(url: &url::Url) -> Option<Request> {
  let value = |key: &str| {
    url
      .query_pairs()
      .find(|(name, _)| name == key)
      .map(|(_, value)| value.into_owned())
  };
  let name = super::on_one_line(&value("name")?);
  let port = value("port")?.parse().ok()?;
  let state = value("state")?;
  let plain = state
    .bytes()
    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
  (!name.is_empty() && port >= LOWEST_PORT && plain && STATE_CHARS.contains(&state.len()))
    .then_some(Request { name, port, state })
}

/// Puts the question to the person. False for a link of another kind.
pub fn open(url: &str) -> bool {
  let Ok(url) = url::Url::parse(url) else {
    return false;
  };
  if url.scheme() != SCHEME || url.host_str() != Some(HOST) {
    return false;
  }
  let Some(request) = read(&url) else {
    log::warn!("Donut link refused reason=bad_local_api_request");
    return true;
  };
  if let Some(id) = note(request) {
    log::info!("Local API requested request={id}");
    let _ = crate::events::emit_empty(REQUESTED);
    tauri::async_runtime::spawn(end_unanswered(id));
  }
  true
}

fn is_new(state: &str) -> bool {
  let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
  if seen.iter().any(|known| known == state) {
    return false;
  }
  seen.push_back(state.to_string());
  if seen.len() > MOST_SEEN {
    seen.pop_front();
  }
  true
}

/// The new entry, or None when there is nothing new to ask.
fn note(request: Request) -> Option<String> {
  if !is_new(&request.state) {
    return None;
  }
  let mut waiting = waiting();
  // A program that asks again left its old port.
  waiting.retain(|w| w.request.name != request.name);
  if waiting.len() >= MOST_WAITING {
    log::warn!("Donut link refused reason=too_many_local_api_requests");
    return None;
  }
  let id = uuid::Uuid::new_v4().to_string();
  waiting.push_back(Waiting {
    id: id.clone(),
    request,
  });
  Some(id)
}

fn take(id: &str) -> Option<Request> {
  let mut waiting = waiting();
  let at = waiting.iter().position(|w| w.id == id)?;
  waiting.remove(at).map(|w| w.request)
}

async fn end_unanswered(id: String) {
  tokio::time::sleep(WAITS).await;
  let Some(request) = take(&id) else {
    return;
  };
  log::info!("Local API request ended request={id} reason=no_answer");
  let _ = crate::events::emit_empty(REQUESTED);
  refuse(&id, &request, "expired").await;
}

/// The one message that the program gets.
async fn send(request: &Request, mut answer: Value) -> Result<(), String> {
  answer["state"] = json!(request.state);
  let client = reqwest::Client::builder()
    .no_proxy()
    .redirect(reqwest::redirect::Policy::none())
    .timeout(ANSWER_TIMEOUT)
    .build()
    .map_err(|e| e.to_string())?;
  let response = client
    .post(format!("http://127.0.0.1:{}{ANSWER_PATH}", request.port))
    .json(&answer)
    .send()
    .await
    .map_err(|e| e.to_string())?;
  let status = response.status();
  if status.is_success() {
    Ok(())
  } else {
    Err(format!("the program answered {status}"))
  }
}

async fn refuse(id: &str, request: &Request, error: &str) {
  if let Err(e) = send(request, json!({ "error": error })).await {
    log::debug!("Local API refusal not delivered request={id} err=\"{e}\"");
  }
}

/// The question for the person.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalApiRequest {
  id: String,
  name: String,
  /// The API runs already, so a yes only gives the token away.
  is_on: bool,
}

/// The program that waits the longest.
#[tauri::command]
pub async fn get_local_api_request() -> Result<Option<LocalApiRequest>, String> {
  let is_on = api_server::get_api_server_status().await?.is_some();
  Ok(waiting().front().map(|w| LocalApiRequest {
    id: w.id.clone(),
    name: w.request.name.clone(),
    is_on,
  }))
}

/// Allows or refuses it. A yes turns the API on, unless the program has gone.
#[tauri::command]
pub async fn answer_local_api_request(
  app_handle: tauri::AppHandle,
  id: String,
  allow: bool,
) -> Result<(), String> {
  let Some(request) = take(&id) else {
    return Err(crate::backend_error("LOCAL_API_REQUEST_GONE"));
  };
  let _ = crate::events::emit_empty(REQUESTED);
  if !allow {
    log::info!("Local API refused request={id}");
    refuse(&id, &request, "denied").await;
    return Ok(());
  }
  let api = match api_server::turn_on(&app_handle).await {
    Ok(api) => api,
    Err(e) => {
      log::error!("Local API not turned on request={id} err=\"{e}\"");
      refuse(&id, &request, "failed").await;
      return Err(e);
    }
  };
  let access = json!({ "url": format!("http://127.0.0.1:{}", api.port), "token": api.token });
  if let Err(e) = send(&request, access).await {
    log::warn!("Local API token not delivered request={id} err=\"{e}\"");
    if api.was_off {
      api_server::turn_off(&app_handle).await?;
    }
    return Err(crate::backend_error("LOCAL_API_REQUEST_GONE"));
  }
  log::info!("Local API allowed request={id} port={}", api.port);
  let _ = crate::events::emit_empty(CHANGED);
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};

  const STATE: &str = "0123456789abcdef";

  fn asked(url: &str) -> Option<Request> {
    read(&url::Url::parse(url).unwrap())
  }

  fn request(name: &str, port: u16, state: &str) -> Request {
    Request {
      name: name.to_string(),
      port,
      state: state.to_string(),
    }
  }

  #[test]
  fn a_link_gives_the_name_the_port_and_the_state() {
    assert_eq!(
      asked(&format!(
        "donutbrowser://local-api?name=Claude%20Code&port=51234&state={STATE}&token=x"
      )),
      Some(request("Claude Code", 51234, STATE))
    );
    let tricky = "a%0Ab%E2%80%AEc%20%20d";
    let read = asked(&format!(
      "donutbrowser://local-api/?name={tricky}&port=51234&state={STATE}"
    ));
    assert_eq!(read.unwrap().name, "a bc d");
  }

  #[test]
  fn a_link_with_a_part_missing_or_wrong_is_refused() {
    let long = "a".repeat(129);
    for query in [
      format!("port=51234&state={STATE}"),
      format!("name=%20&port=51234&state={STATE}"),
      format!("name=A&state={STATE}"),
      format!("name=A&port=80&state={STATE}"),
      format!("name=A&port=70000&state={STATE}"),
      format!("name=A&port=example.com&state={STATE}"),
      "name=A&port=51234".to_string(),
      "name=A&port=51234&state=short".to_string(),
      "name=A&port=51234&state=0123456789abcdef%22".to_string(),
      format!("name=A&port=51234&state={long}"),
    ] {
      let url = format!("donutbrowser://local-api?{query}");
      assert_eq!(asked(&url), None, "{url}");
    }
  }

  #[test]
  #[serial_test::serial(local_api_request)]
  fn only_a_link_of_this_kind_is_taken() {
    waiting().clear();
    assert!(!open("donutbrowser://template/price-by-country"));
    assert!(!open(&format!(
      "https://local-api?name=A&port=51234&state={STATE}"
    )));
    assert!(open("donutbrowser://local-api"));
    assert!(waiting().is_empty());
  }

  #[test]
  #[serial_test::serial(local_api_request)]
  fn a_link_asks_once_and_a_program_has_one_question() {
    waiting().clear();
    let first = note(request("A", 50001, "state-of-a-first")).unwrap();
    assert_eq!(note(request("A", 50001, "state-of-a-first")), None);
    let other = note(request("B", 50002, "state-of-b-first")).unwrap();
    let again = note(request("A", 50003, "state-of-a-again")).unwrap();
    assert!(take(&first).is_none());
    assert_eq!(take(&other).unwrap().port, 50002);
    assert_eq!(take(&again).unwrap().port, 50003);
    assert!(take(&again).is_none());
    let late = note(request("A", 50003, "state-of-a-again"));
    assert_eq!(late, None, "the same link after its answer");

    for n in 0..MOST_WAITING {
      let state = format!("state-of-number-{n}");
      assert!(note(request(&format!("P{n}"), 50010, &state)).is_some());
    }
    assert_eq!(note(request("Late", 50020, "state-of-the-late")), None);
    waiting().clear();
  }

  /// One request to a local port, answered with `status`.
  async fn listen(status: &'static str) -> (u16, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let got = tokio::spawn(async move {
      let (mut socket, _) = listener.accept().await.unwrap();
      let mut text = String::new();
      while !text.ends_with('}') {
        let mut part = [0u8; 1024];
        let read = socket.read(&mut part).await.unwrap();
        assert!(read > 0, "closed early: {text}");
        text.push_str(&String::from_utf8_lossy(&part[..read]));
      }
      let answer = format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
      socket.write_all(answer.as_bytes()).await.unwrap();
      text
    });
    (port, got)
  }

  #[tokio::test]
  async fn the_answer_is_one_post_with_the_state() {
    let (port, got) = listen("204 No Content").await;
    let asker = request("A", port, STATE);
    send(&asker, json!({ "error": "denied" })).await.unwrap();
    let got = got.await.unwrap();
    let (head, body) = got.split_once("\r\n\r\n").unwrap();
    assert!(
      head.starts_with("POST /donut-local-api HTTP/1.1\r\n"),
      "{head}"
    );
    assert_eq!(
      serde_json::from_str::<Value>(body).unwrap(),
      json!({ "error": "denied", "state": STATE })
    );
  }

  #[tokio::test]
  async fn a_server_that_did_not_ask_is_no_delivery() {
    let (port, got) = listen("404 Not Found").await;
    let asker = request("A", port, STATE);
    assert!(send(&asker, json!({})).await.is_err());
    got.await.unwrap();
    assert!(send(&asker, json!({})).await.is_err());
  }
}
