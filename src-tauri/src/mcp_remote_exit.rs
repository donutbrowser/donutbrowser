//! Where a browser in the cloud comes out. Its proxy or VPN runs on the cloud
//! host, so nothing on this computer can measure it. The browser's own network
//! stack asks for the address from an empty tab that no window shows: the
//! security rules of an open page would refuse the request, and no page sees it.

use std::time::Duration;

use serde_json::{json, Value};

use crate::cdp_target::{CdpConnection, CdpError, CdpTarget};

const REPLY: Duration = Duration::from_secs(12);

/// The public address of the browser behind `target`.
pub async fn address(target: &CdpTarget) -> Result<String, String> {
  let mut browser = Browser {
    connection: target.connect().await.map_err(|e| e.to_string())?,
    next_id: 1,
  };
  let outcome = match browser.open_tab().await {
    Ok(tab) => {
      let outcome = browser.ask(&tab).await;
      let _ = browser
        .call(None, "Target.closeTarget", json!({ "targetId": tab }))
        .await;
      outcome
    }
    Err(e) => Err(e.to_string()),
  };
  browser.connection.close().await;
  outcome
}

struct Browser {
  connection: CdpConnection,
  next_id: u64,
}

impl Browser {
  async fn open_tab(&mut self) -> Result<String, CdpError> {
    let hidden = json!({ "url": "about:blank", "hidden": true });
    let created = match self.call(None, "Target.createTarget", hidden).await {
      // A browser without hidden tabs opens it behind the others.
      Err(CdpError::Protocol(_)) => {
        let behind = json!({ "url": "about:blank", "background": true });
        self.call(None, "Target.createTarget", behind).await?
      }
      created => created?,
    };
    created
      .get("targetId")
      .and_then(Value::as_str)
      .map(str::to_string)
      .ok_or_else(|| CdpError::Protocol("no tab was made".to_string()))
  }

  async fn ask(&mut self, tab: &str) -> Result<String, String> {
    let attached = self
      .call(
        None,
        "Target.attachToTarget",
        json!({ "targetId": tab, "flatten": true }),
      )
      .await
      .map_err(|e| e.to_string())?;
    let session = attached
      .get("sessionId")
      .and_then(Value::as_str)
      .ok_or_else(|| "the tab gave no session".to_string())?
      .to_string();
    let mut errors = Vec::new();
    for url in crate::ip_utils::address_services() {
      match self.ask_one(&session, tab, url).await {
        Ok(address) => return Ok(address),
        Err(e) => errors.push(format!("{url}: {e}")),
      }
    }
    Err(errors.join("; "))
  }

  async fn ask_one(&mut self, session: &str, frame: &str, url: &str) -> Result<String, String> {
    let session = Some(session);
    let loaded = self
      .call(
        session,
        "Network.loadNetworkResource",
        json!({
          "frameId": frame,
          "url": url,
          "options": { "disableCache": true, "includeCredentials": false },
        }),
      )
      .await
      .map_err(|e| e.to_string())?;
    let stream = loaded
      .pointer("/resource/stream")
      .and_then(Value::as_str)
      .ok_or_else(|| {
        loaded
          .pointer("/resource/netErrorName")
          .and_then(Value::as_str)
          .unwrap_or("no answer")
          .to_string()
      })?;
    let read = self
      .call(session, "IO.read", json!({ "handle": stream }))
      .await;
    let _ = self
      .call(session, "IO.close", json!({ "handle": stream }))
      .await;
    let read = read.map_err(|e| e.to_string())?;
    let data = read.get("data").and_then(Value::as_str).unwrap_or_default();
    let text = if read.get("base64Encoded").and_then(Value::as_bool) == Some(true) {
      use base64::{engine::general_purpose, Engine as _};
      general_purpose::STANDARD
        .decode(data)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
    } else {
      data.to_string()
    };
    let address = text.trim();
    crate::ip_utils::validate_ip(address)
      .then(|| address.to_string())
      .ok_or_else(|| "the answer is no address".to_string())
  }

  /// Sends `method` to a tab's `session`, or to the browser.
  async fn call(
    &mut self,
    session: Option<&str>,
    method: &str,
    params: Value,
  ) -> Result<Value, CdpError> {
    let id = self.next_id;
    self.next_id += 1;
    self.connection.send_to(session, id, method, params).await?;
    self.connection.await_reply(id, REPLY).await
  }
}
