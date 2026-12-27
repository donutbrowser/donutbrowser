//! The live stream of the account's profile locks and of the asks for them
//! (`GET /api/profile-locks/events`). It feeds `team_lock::PROFILE_LOCK` and
//! `profile_requests`. While it is down, the lock heartbeat asks for the list.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::Deserialize;

use crate::log_streak::Streak;
use crate::profile_requests::ProfileRequest;
use crate::remote_session::{
  jittered, open_event_stream, reconnect_delay, EventStreamReader, SseFrame,
};
use crate::team_lock::{ProfileLockInfo, PROFILE_LOCK};

const PATH: &str = "/api/profile-locks/events";

static LIVE: AtomicBool = AtomicBool::new(false);
static TASK: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);
static STREAM: Streak = Streak::new(module_path!(), "Profile lock stream");

/// One frame of the stream.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(
  tag = "type",
  rename_all = "lowercase",
  rename_all_fields = "camelCase"
)]
enum Frame {
  /// Everything the account may see. It can come again.
  State {
    locks: Vec<ProfileLockInfo>,
    #[serde(default)]
    requests: Vec<ProfileRequest>,
  },
  Lock {
    lock: ProfileLockInfo,
  },
  Released {
    profile_id: String,
  },
  Request {
    request: ProfileRequest,
  },
  /// An owner or admin changed what this member may do.
  Access,
  #[serde(other)]
  Unknown,
}

fn task() -> std::sync::MutexGuard<'static, Option<tauri::async_runtime::JoinHandle<()>>> {
  TASK
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Opens the stream, in place of one that is already open.
pub(crate) fn start() {
  let mut task = task();
  if let Some(old) = task.take() {
    old.abort();
  }
  LIVE.store(false, Ordering::SeqCst);
  *task = Some(tauri::async_runtime::spawn(run()));
}

pub(crate) fn stop() {
  if let Some(old) = task().take() {
    old.abort();
  }
  LIVE.store(false, Ordering::SeqCst);
}

/// Whether the stream says each change now, so nothing has to be asked for.
pub(crate) fn is_live() -> bool {
  LIVE.load(Ordering::SeqCst)
}

async fn run() {
  let mut attempt = 0u32;
  loop {
    match open_event_stream(PATH, None).await {
      Ok(response) => {
        let ended = follow(EventStreamReader::new(response)).await;
        if LIVE.swap(false, Ordering::SeqCst) {
          attempt = 0;
        }
        if let Err(e) = ended {
          STREAM.failed(format_args!("err=\"{e}\""));
        }
      }
      Err(e) => STREAM.failed(format_args!(
        "err=\"{}\"",
        e.lines().next().unwrap_or_default()
      )),
    }
    tokio::time::sleep(jittered(reconnect_delay(attempt))).await;
    attempt = attempt.saturating_add(1);
  }
}

async fn follow(mut reader: EventStreamReader) -> Result<(), String> {
  while let Some(frames) = reader.next().await? {
    for frame in frames {
      match parse(&frame) {
        Some(Frame::Unknown) | None => {}
        Some(frame) => apply(frame).await,
      }
    }
  }
  Ok(())
}

fn parse(frame: &SseFrame) -> Option<Frame> {
  if frame.event.as_deref() == Some("error") {
    return None;
  }
  serde_json::from_str(&frame.data)
    .inspect_err(|e| log::warn!("Profile lock frame undecodable, ignored err=\"{e}\""))
    .ok()
}

async fn apply(frame: Frame) {
  match frame {
    Frame::State { locks, requests } => {
      PROFILE_LOCK.show_all(locks).await;
      crate::profile_requests::show_all(requests).await;
      LIVE.store(true, Ordering::SeqCst);
      STREAM.succeeded();
    }
    Frame::Lock { lock } => PROFILE_LOCK.show(lock).await,
    Frame::Released { profile_id } => PROFILE_LOCK.show_released(&profile_id).await,
    Frame::Request { request } => crate::profile_requests::show(request).await,
    Frame::Access => {
      // The next refresh gets it otherwise.
      if let Err(e) = crate::cloud_auth::CLOUD_AUTH.fetch_profile().await {
        log::warn!("Changed team access not read err=\"{e}\"");
      }
    }
    Frame::Unknown => {}
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::profile_requests::{RequestRole, RequestStatus};
  use crate::team_lock::LockState;

  fn frame(data: serde_json::Value) -> Option<Frame> {
    parse(&SseFrame {
      id: None,
      event: data["type"].as_str().map(str::to_string),
      data: data.to_string(),
    })
  }

  fn lock(state: &str) -> serde_json::Value {
    serde_json::json!({
      "profileId": "p1", "lockedBy": "u2", "lockedByEmail": "mate@example.com",
      "lockedAt": "2026-12-01T00:00:00.000Z", "expiresAt": "2026-12-01T00:05:00.000Z",
      "state": state, "canRequest": state == "running"
    })
  }

  #[test]
  fn each_frame_of_the_cloud_reads_as_what_it_says() {
    let request = serde_json::json!({
      "id": "r1", "profileId": "p1", "role": "asker", "status": "ready", "reason": null,
      "holderEmail": "mate@example.com", "requesterEmail": "me@example.com",
      "createdAt": "2026-12-01T00:00:00.000Z", "expiresAt": "2026-12-01T00:10:00.000Z",
      "reservedUntil": "2026-12-01T00:03:00.000Z"
    });
    let Some(Frame::State { locks, requests }) = frame(serde_json::json!({
      "type": "state", "at": "t", "locks": [lock("saving")], "requests": [request]
    })) else {
      panic!("a state frame");
    };
    assert_eq!(locks[0].state, LockState::Saving);
    assert!(!locks[0].can_request);
    assert_eq!(requests[0].role, RequestRole::Asker);
    assert_eq!(requests[0].status, RequestStatus::Ready);

    assert!(matches!(
      frame(serde_json::json!({ "type": "lock", "at": "t", "lock": lock("running") })),
      Some(Frame::Lock { lock }) if lock.can_request
    ));
    assert!(matches!(
      frame(serde_json::json!({ "type": "released", "at": "t", "profileId": "p1" })),
      Some(Frame::Released { profile_id }) if profile_id == "p1"
    ));
    assert!(matches!(
      frame(serde_json::json!({ "type": "request", "at": "t", "request": request })),
      Some(Frame::Request { request }) if request.id == "r1"
    ));
    assert!(matches!(
      frame(serde_json::json!({ "type": "access", "at": "t" })),
      Some(Frame::Access)
    ));
  }

  #[test]
  fn a_newer_or_broken_frame_does_not_end_the_stream() {
    assert!(matches!(
      frame(serde_json::json!({ "type": "somethingnew", "at": "t" })),
      Some(Frame::Unknown)
    ));
    assert!(frame(serde_json::json!({ "type": "lock", "lock": 7 })).is_none());
    assert!(parse(&SseFrame {
      id: None,
      event: Some("error".to_string()),
      data: "Internal server error".to_string(),
    })
    .is_none());
  }
}
