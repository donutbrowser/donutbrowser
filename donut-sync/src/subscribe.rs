//! `GET /v1/objects/subscribe`: a client's changes as server-sent events, as
//! the index records them.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{Instant, interval_at};

use crate::auth::{Standing, UserContext};
use crate::error::ApiError;
use crate::http::AppState;
use crate::index::{Changes, Subscription};
use crate::log;
use crate::sync::state::{cursor, event, resume};

const CONTEXT: &str = "Subscribe";
const PING_INTERVAL: Duration = Duration::from_secs(30);
/// How often the caller's access is checked again.
const CHECK_INTERVAL: Duration = Duration::from_secs(300);
/// The wait after an index that could not be built.
const BUILD_PAUSE: Duration = Duration::from_secs(15);
/// Chunks queued for a client that is not reading, and events' bytes in one.
const QUEUE: usize = 256;
const CHUNK: usize = 16 * 1024;
/// How long the first events wait for a client to read: there may be more of
/// them than the queue holds.
const REPLAY_STALL: Duration = Duration::from_secs(60);

pub struct Subscriber {
  pub ctx: UserContext,
  pub authorization: Option<String>,
  /// The cursor a newer app resumes from. An older app has none.
  pub since: Option<String>,
}

/// Why a stream is over.
enum End {
  ClientGone,
  /// The client reads too slowly. It comes back with its cursor.
  Slow,
  /// The changes it missed are no longer known.
  Behind,
  /// Its access changed.
  Access,
  Failed(String),
}

impl From<ApiError> for End {
  fn from(error: ApiError) -> Self {
    Self::Failed(error.describe())
  }
}

struct Stream {
  state: Arc<AppState>,
  subscriber: Subscriber,
  tx: mpsc::Sender<Bytes>,
}

fn frame(id: &str, data: &Value) -> String {
  format!("id: {id}\ndata: {data}\n\n")
}

impl Stream {
  fn cursor(&self, instance: &str, seq: u64) -> String {
    cursor(&self.subscriber.ctx, instance, seq)
  }

  /// The changes the client may see, as chunks of whole events.
  async fn chunks(&self, changes: Changes) -> Result<Vec<Bytes>, End> {
    let ctx = &self.subscriber.ctx;
    let mut chunks = Vec::new();
    let mut chunk = String::new();
    for change in self.state.sync.visible(ctx, changes.items).await? {
      let id = self.cursor(&changes.instance, change.seq);
      chunk.push_str(&frame(&id, &event(&change)));
      if chunk.len() >= CHUNK {
        chunks.push(Bytes::from(std::mem::take(&mut chunk)));
      }
    }
    if !chunk.is_empty() {
      chunks.push(Bytes::from(chunk));
    }
    Ok(chunks)
  }

  async fn send(&self, chunk: Bytes) -> Result<(), End> {
    match tokio::time::timeout(REPLAY_STALL, self.tx.send(chunk)).await {
      Ok(Ok(())) => Ok(()),
      Ok(Err(_)) => Err(End::ClientGone),
      Err(_) => Err(End::Slow),
    }
  }

  fn push(&self, chunk: Bytes) -> Result<(), End> {
    self.tx.try_send(chunk).map_err(|e| match e {
      mpsc::error::TrySendError::Full(_) => End::Slow,
      mpsc::error::TrySendError::Closed(_) => End::ClientGone,
    })
  }

  /// The namespace's index. Storage that does not answer is asked again.
  async fn subscription(&self) -> Result<Subscription, End> {
    loop {
      tokio::select! {
        () = self.tx.closed() => return Err(End::ClientGone),
        found = self.state.sync.index().subscribe(&self.subscriber.ctx.prefix) => {
          if let Ok(subscription) = found {
            return Ok(subscription);
          }
        }
      }
      // Something to read, so the client keeps the connection.
      self.push(Bytes::from(format!(
        "data: {}\n\n",
        json!({ "type": "ping" })
      )))?;
      tokio::time::sleep(BUILD_PAUSE).await;
    }
  }

  /// Sends what the client missed. Returns where it is now.
  async fn replay(&self, subscription: &Subscription) -> Result<(String, u64), End> {
    let space = subscription.space();
    let missed = match &self.subscriber.since {
      None => Some(space.all()),
      Some(since) => resume(space, &self.subscriber.ctx, since),
    };
    let Some(missed) = missed else {
      let now = space.all();
      let id = self.cursor(&now.instance, now.seq);
      self
        .send(Bytes::from(frame(&id, &json!({ "type": "resync" }))))
        .await?;
      return Ok((now.instance, now.seq));
    };
    let position = (missed.instance.clone(), missed.seq);
    for chunk in self.chunks(missed).await? {
      self.send(chunk).await?;
    }
    Ok(position)
  }

  async fn access_holds(&self) -> bool {
    let standing = self
      .state
      .guard
      .standing(
        &self.subscriber.ctx,
        self.subscriber.authorization.as_deref(),
      )
      .await;
    match standing {
      Standing::Same | Standing::Unknown => true,
      Standing::Changed => false,
      // A newer app comes back with a fresh token and its cursor. An older one
      // would be sent every key again, so its stream goes on as it always did.
      Standing::Expired => self.subscriber.since.is_none(),
    }
  }

  async fn run(&self) -> Result<std::convert::Infallible, End> {
    self.send(Bytes::from_static(b"\n")).await?;
    let mut subscription = self.subscription().await?;
    let (instance, mut seq) = self.replay(&subscription).await?;
    let start = Instant::now();
    let mut ping = interval_at(start + PING_INTERVAL, PING_INTERVAL);
    let mut check = interval_at(start + CHECK_INTERVAL, CHECK_INTERVAL);
    loop {
      tokio::select! {
        () = self.tx.closed() => return Err(End::ClientGone),
        kept = subscription.changed(seq) => {
          if !kept {
            return Err(End::Behind);
          }
          let changes = subscription.space().since(&instance, seq).ok_or(End::Behind)?;
          seq = changes.seq;
          for chunk in self.chunks(changes).await? {
            self.push(chunk)?;
          }
        }
        _ = ping.tick() => {
          let id = self.cursor(&instance, seq);
          self.push(Bytes::from(frame(&id, &json!({ "type": "ping" }))))?;
        }
        _ = check.tick() => {
          if !self.access_holds().await {
            return Err(End::Access);
          }
        }
      }
    }
  }
}

/// Starts a client's stream: a blank line, then one `id:`/`data:` frame per
/// event. It ends when the client goes away or falls behind.
pub fn spawn(state: Arc<AppState>, subscriber: Subscriber) -> mpsc::Receiver<Bytes> {
  let (tx, rx) = mpsc::channel(QUEUE);
  let stream = Stream {
    state,
    subscriber,
    tx,
  };
  tokio::spawn(async move {
    let reason = match stream.run().await {
      Err(End::ClientGone) => return,
      Err(End::Slow) => "slow_client",
      Err(End::Behind) => "behind",
      Err(End::Access) => "access_changed",
      Err(End::Failed(e)) => {
        log::error(CONTEXT, &format!("Stream ended err=\"{e}\""));
        return;
      }
    };
    log::log(CONTEXT, &format!("Stream ended reason={reason}"));
  });
  rx
}

#[cfg(test)]
#[path = "subscribe_tests.rs"]
mod tests;
