//! Scripts that run longer than one tool call: started on their own socket to
//! the page, answered later. The result is kept in this app, never in the page.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::watch;

use crate::cdp_target::{CdpError, CdpTarget};

#[derive(Clone, Debug, PartialEq)]
pub enum JobState {
  Running,
  Done(Value),
  Failed(String),
}

struct Job {
  session: String,
  profile_id: String,
  tab_id: Option<String>,
  started: Instant,
  state: watch::Receiver<JobState>,
  task: tokio::task::AbortHandle,
  finished: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum JobError {
  Unavailable,
  LimitReached { max: usize },
  NotFound,
}

impl JobError {
  pub fn code(&self) -> &'static str {
    match self {
      Self::Unavailable => "JOBS_UNAVAILABLE",
      Self::LimitReached { .. } => "JOB_LIMIT_REACHED",
      Self::NotFound => "JOB_NOT_FOUND",
    }
  }
}

static JOBS: Mutex<Option<HashMap<String, Job>>> = Mutex::new(None);

fn with_jobs<T>(f: impl FnOnce(&mut HashMap<String, Job>) -> T) -> T {
  let mut guard = JOBS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let jobs = guard.get_or_insert_with(HashMap::new);
  if let Some(policy) = crate::mcp_policy::current().jobs {
    let keep = Duration::from_secs(policy.ttl_seconds);
    jobs.retain(|_, job| {
      job
        .finished
        .is_none_or(|finished| finished.elapsed() < keep)
    });
  }
  f(jobs)
}

fn outcome(reply: Result<Value, CdpError>) -> JobState {
  match reply {
    Ok(result) => match result.get("exceptionDetails") {
      Some(exception) => JobState::Failed(
        exception
          .pointer("/exception/description")
          .or_else(|| exception.get("text"))
          .and_then(Value::as_str)
          .unwrap_or("The script threw")
          .to_string(),
      ),
      None => JobState::Done(json!({
        "value": result.pointer("/result/value").cloned().unwrap_or(Value::Null),
        "type": result.pointer("/result/type").cloned().unwrap_or(Value::Null),
      })),
    },
    Err(CdpError::Protocol(message))
      if crate::navigation_watch::is_navigation_error(&json!({ "message": message })) =>
    {
      JobState::Done(json!({ "navigated": true }))
    }
    Err(error) => JobState::Failed(error.to_string()),
  }
}

/// Starts `script` on `target` for `session`, and answers the job's id.
pub fn start(
  session: &str,
  profile_id: &str,
  tab_id: Option<String>,
  target: CdpTarget,
  script: String,
) -> Result<String, JobError> {
  let policy = crate::mcp_policy::current()
    .jobs
    .ok_or(JobError::Unavailable)?;
  let running = with_jobs(|jobs| {
    jobs
      .values()
      .filter(|job| job.session == session && *job.state.borrow() == JobState::Running)
      .count()
  });
  if running >= policy.max_running {
    return Err(JobError::LimitReached {
      max: policy.max_running,
    });
  }
  let id = format!("job_{}", uuid::Uuid::new_v4().simple());
  let (report, state) = watch::channel(JobState::Running);
  let limit = Duration::from_secs(policy.max_seconds);
  let job_id = id.clone();
  let task = tokio::spawn(async move {
    let reply = async {
      let mut connection = target.connect().await?;
      connection
        .send_command(
          1,
          "Runtime.evaluate",
          json!({ "expression": script, "returnByValue": true, "awaitPromise": true }),
        )
        .await?;
      let reply = connection.await_reply(1, limit).await;
      connection.close().await;
      reply
    }
    .await;
    let state = outcome(reply);
    log::debug!(
      "Script job ended job={job_id} ok={}",
      matches!(state, JobState::Done(_))
    );
    let _ = report.send(state);
    with_jobs(|jobs| {
      if let Some(job) = jobs.get_mut(&job_id) {
        job.finished = Some(Instant::now());
      }
    });
  });
  with_jobs(|jobs| {
    jobs.insert(
      id.clone(),
      Job {
        session: session.to_string(),
        profile_id: profile_id.to_string(),
        tab_id,
        started: Instant::now(),
        state,
        task: task.abort_handle(),
        finished: None,
      },
    );
  });
  Ok(id)
}

/// The job's state after waiting up to `wait` for it to end.
pub async fn result(session: &str, id: &str, wait: Duration) -> Result<Value, JobError> {
  let (mut state, profile_id, tab_id, started) = with_jobs(|jobs| match jobs.get(id) {
    Some(job) if job.session == session => Ok((
      job.state.clone(),
      job.profile_id.clone(),
      job.tab_id.clone(),
      job.started,
    )),
    _ => Err(JobError::NotFound),
  })?;
  if *state.borrow() == JobState::Running && !wait.is_zero() {
    let _ = tokio::time::timeout(wait, state.wait_for(|s| *s != JobState::Running)).await;
  }
  let current = state.borrow().clone();
  let mut answer = json!({
    "job_id": id,
    "profile_id": profile_id,
    "tab_id": tab_id,
    "elapsed_ms": started.elapsed().as_millis() as u64,
  });
  match current {
    JobState::Running => answer["status"] = json!("running"),
    JobState::Done(value) => {
      answer["status"] = json!("done");
      for (key, value) in value.as_object().cloned().unwrap_or_default() {
        answer[key] = value;
      }
    }
    JobState::Failed(error) => {
      answer["status"] = json!("failed");
      answer["error"] = json!(error);
    }
  }
  Ok(answer)
}

pub fn cancel(session: &str, id: &str) -> Result<(), JobError> {
  with_jobs(|jobs| match jobs.get(id) {
    Some(job) if job.session == session => {
      job.task.abort();
      jobs.remove(id);
      Ok(())
    }
    _ => Err(JobError::NotFound),
  })
}

pub fn session_ended(session: &str) {
  with_jobs(|jobs| {
    jobs.retain(|_, job| {
      if job.session == session {
        job.task.abort();
        false
      } else {
        true
      }
    });
  });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_reply_becomes_a_value_an_error_or_a_navigation() {
    assert_eq!(
      outcome(Ok(json!({ "result": { "type": "number", "value": 42 } }))),
      JobState::Done(json!({ "value": 42, "type": "number" }))
    );
    assert_eq!(
      outcome(Ok(
        json!({ "exceptionDetails": { "text": "Uncaught", "exception": { "description": "Error: boom" } } })
      )),
      JobState::Failed("Error: boom".to_string())
    );
    assert_eq!(
      outcome(Err(CdpError::Protocol(
        r#"{"code":-32000,"message":"Inspected target navigated or closed"}"#.to_string()
      ))),
      JobState::Done(json!({ "navigated": true }))
    );
  }

  #[tokio::test]
  async fn an_unknown_or_foreign_job_is_not_found() {
    assert_eq!(
      result("s", "job_missing", Duration::ZERO).await,
      Err(JobError::NotFound)
    );
    assert_eq!(cancel("s", "job_missing"), Err(JobError::NotFound));
  }
}
