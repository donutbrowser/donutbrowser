//! Where a redacted screenshot is blacked out. The top frame is covered box by
//! box. A frame inside it, such as the card form of a payment service, is
//! covered whole as soon as something in it is private, or when it cannot be
//! looked into: a picture never shows what nobody checked.

use std::time::Duration;

use serde_json::{json, Value};

use crate::cdp_target::{CdpError, CdpTarget, PooledConnection};

/// A frame deeper than this is taken as private.
const DEEPEST: usize = 6;
/// Frames that are looked into. The rest are taken as private.
const MOST_FRAMES: usize = 40;
/// How long the look into the frames may take on a slow cloud session. What is
/// left by then is taken as private.
const PATIENCE: Duration = Duration::from_secs(20);
const REPLY: Duration = Duration::from_secs(10);

/// A frame of another site, which has a session of its own.
struct Attached {
  session: String,
  frame: String,
}

/// What [`crate::mcp_redact::BOXES_SCRIPT`] found in one frame.
#[derive(serde::Deserialize)]
struct Found {
  boxes: Vec<[f64; 4]>,
  frames: Vec<[f64; 4]>,
}

struct Look<'a> {
  page: &'a mut PooledConnection,
  script: &'a str,
  attached: Vec<Attached>,
  seen: usize,
  until: tokio::time::Instant,
}

/// The boxes to black out on `target`'s page, in page coordinates.
pub async fn boxes(target: &CdpTarget, secrets: &[String]) -> Result<Vec<[f64; 4]>, CdpError> {
  let script = format!(
    "({})({}, {})",
    crate::mcp_redact::BOXES_SCRIPT,
    json!(crate::mcp_redact::pattern_sources()),
    json!(secrets)
  );
  // The socket that the other tools use, so the page stays the agent's.
  let mut page = crate::cdp_target::lease(target).await?;
  let stateless = page.connection.is_stateless();
  let mut look = Look {
    page: &mut page,
    script: &script,
    attached: Vec::new(),
    seen: 0,
    until: tokio::time::Instant::now() + PATIENCE,
  };
  let outcome = look.page().await;
  if look.release_frames().await.is_ok() {
    page.connection.left_as_it_was(stateless);
  }
  crate::cdp_target::give_back(page).await;
  outcome
}

impl Look<'_> {
  async fn page(&mut self) -> Result<Vec<[f64; 4]>, CdpError> {
    let tree = self.call(None, "Page.getFrameTree", json!({})).await?;
    let top = crate::navigation_watch::main_frame_of(&tree)
      .ok_or_else(|| CdpError::Protocol("the page has no frame".to_string()))?;
    self.attach_frames(None).await?;
    let (world, found) = self.find(None, &top).await?;
    let mut boxes = found.boxes;
    for (index, frame) in found.frames.into_iter().enumerate() {
      if self.is_private(None, world, index, 1).await {
        boxes.push(frame);
      }
    }
    Ok(boxes)
  }

  /// Whether frame `index` of the frame behind `world` holds something private.
  async fn is_private(
    &mut self,
    session: Option<&str>,
    world: i64,
    index: usize,
    depth: usize,
  ) -> bool {
    self.seen += 1;
    if depth > DEEPEST || self.seen > MOST_FRAMES || tokio::time::Instant::now() > self.until {
      return true;
    }
    match Box::pin(self.look_into(session, world, index, depth)).await {
      Ok(private) => private,
      Err(e) => {
        log::debug!("Frame taken as private err=\"{e}\"");
        true
      }
    }
  }

  async fn look_into(
    &mut self,
    session: Option<&str>,
    world: i64,
    index: usize,
    depth: usize,
  ) -> Result<bool, CdpError> {
    let frame = self.frame_id(session, world, index).await?;
    let own = self
      .attached
      .iter()
      .find(|attached| attached.frame == frame)
      .map(|attached| attached.session.clone());
    let session = match own.as_deref() {
      Some(own) => {
        self.attach_frames(Some(own)).await?;
        Some(own)
      }
      None => session,
    };
    let (world, found) = self.find(session, &frame).await?;
    if !found.boxes.is_empty() {
      return Ok(true);
    }
    for index in 0..found.frames.len() {
      if self.is_private(session, world, index, depth + 1).await {
        return Ok(true);
      }
    }
    Ok(false)
  }

  /// The ID of the frame in element `index`.
  async fn frame_id(
    &mut self,
    session: Option<&str>,
    world: i64,
    index: usize,
  ) -> Result<String, CdpError> {
    let element = self
      .call(
        session,
        "Runtime.evaluate",
        json!({ "expression": format!("frameAt({index})"), "contextId": world }),
      )
      .await?;
    let object = element
      .pointer("/result/objectId")
      .ok_or_else(|| CdpError::Protocol("the frame is gone".to_string()))?;
    let node = self
      .call(session, "DOM.describeNode", json!({ "objectId": object }))
      .await?;
    node
      .pointer("/node/frameId")
      .and_then(Value::as_str)
      .map(str::to_string)
      .ok_or_else(|| CdpError::Protocol("the element holds no frame".to_string()))
  }

  /// Runs the script in a world of its own in `frame`.
  async fn find(&mut self, session: Option<&str>, frame: &str) -> Result<(i64, Found), CdpError> {
    let world = self
      .call(
        session,
        "Page.createIsolatedWorld",
        json!({ "frameId": frame, "worldName": "redact" }),
      )
      .await?;
    let world = world
      .get("executionContextId")
      .and_then(Value::as_i64)
      .ok_or_else(|| CdpError::Protocol("the frame gave no world".to_string()))?;
    let script = self.script;
    let reply = self
      .call(
        session,
        "Runtime.evaluate",
        json!({ "expression": script, "contextId": world, "returnByValue": true }),
      )
      .await?;
    let found = reply
      .pointer("/result/value")
      .and_then(|value| serde_json::from_value(value.clone()).ok())
      .ok_or_else(|| CdpError::Protocol("the frame was not read".to_string()))?;
    Ok((world, found))
  }

  /// Gives each frame of another site below `session` a session of its own.
  async fn attach_frames(&mut self, session: Option<&str>) -> Result<(), CdpError> {
    self
      .call(
        session,
        "Target.setAutoAttach",
        json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true }),
      )
      .await
      .map(|_| ())
  }

  /// Ends the sessions of the frames. The page's own session acts once more
  /// before: a page goes back to what its window shows when the session that
  /// acted on it last ends, and a menu that is open closes then.
  async fn release_frames(&mut self) -> Result<(), CdpError> {
    self
      .call(None, "Runtime.evaluate", json!({ "expression": "0" }))
      .await?;
    self
      .call(
        None,
        "Target.setAutoAttach",
        json!({ "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true }),
      )
      .await
      .map(|_| ())
  }

  /// Sends `method` to a frame's `session`, or to the page itself.
  async fn call(
    &mut self,
    session: Option<&str>,
    method: &str,
    params: Value,
  ) -> Result<Value, CdpError> {
    let id = self.page.allocate_id();
    let connection = &mut self.page.connection;
    match session {
      Some(_) => connection.send_to(session, id, method, params).await?,
      None => connection.send_command(id, method, params).await?,
    }
    let attached = &mut self.attached;
    connection
      .await_reply_noting(id, REPLY, |event| {
        if event.get("method").and_then(Value::as_str) != Some("Target.attachedToTarget") {
          return;
        }
        let text = |path: &str| event.pointer(path).and_then(Value::as_str);
        if let (Some(session), Some(frame)) = (
          text("/params/sessionId"),
          text("/params/targetInfo/targetId"),
        ) {
          attached.push(Attached {
            session: session.to_string(),
            frame: frame.to_string(),
          });
        }
      })
      .await
  }
}
