//! One agent task as Donut sees it: the status, the steps the engine reports,
//! an open approval, the result and the credits. The engine decides what
//! happens; this only records what it says.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;

/// Steps kept per task. The oldest go first.
pub const MAX_STEPS: usize = 300;
/// The longest step, question or result text kept.
pub const MAX_TEXT_CHARS: usize = 4_000;
/// The longest answer read from the engine, before the blocks Donut takes
/// out of its end and the cut to `MAX_TEXT_CHARS`.
const MAX_ANSWER_CHARS: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
  Queued,
  Launching,
  Running,
  Paused,
  NeedsApproval,
  Done,
  Failed,
  Stopped,
  NoCredits,
  Budget,
}

impl TaskStatus {
  pub fn is_final(self) -> bool {
    matches!(
      self,
      Self::Done | Self::Failed | Self::Stopped | Self::NoCredits | Self::Budget
    )
  }

  /// Holds a browser and a concurrency slot.
  pub fn is_active(self) -> bool {
    matches!(
      self,
      Self::Launching | Self::Running | Self::Paused | Self::NeedsApproval
    )
  }

  fn from_finished(status: &str) -> Self {
    match status {
      "done" => Self::Done,
      "stopped" => Self::Stopped,
      "no_credits" => Self::NoCredits,
      "budget" => Self::Budget,
      _ => Self::Failed,
    }
  }

  /// The status the cloud's run record takes.
  pub fn run_status(self) -> &'static str {
    match self {
      Self::Queued => "queued",
      Self::Launching | Self::Running | Self::Paused | Self::NeedsApproval => "running",
      Self::Done => "done",
      Self::Failed => "failed",
      Self::Stopped => "stopped",
      Self::NoCredits => "no_credits",
      Self::Budget => "budget",
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
  /// The engine's number for the step; one it sent without a number gets
  /// the next when the task takes it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub index: Option<u64>,
  pub kind: String,
  pub text: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub url: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub tool: Option<String>,
  /// Where the pointer ended, when the engine says so.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub point: Option<Point>,
  pub at: u64,
}

/// A point of the page and the size of the view it is in, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
  pub x: u32,
  pub y: u32,
  pub width: u32,
  pub height: u32,
}

impl Point {
  /// `None` unless the point is inside a view that has a size.
  fn parse(value: &Value) -> Option<Self> {
    serde_json::from_value::<Self>(value.clone())
      .ok()
      .filter(|p| p.width > 0 && p.height > 0 && p.x <= p.width && p.y <= p.height)
  }
}

/// What the agent waits for: leave to act, or an answer in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalKind {
  Approval,
  Question,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
  pub approval_id: String,
  pub question: String,
  /// Absent from an engine that does not say.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub kind: Option<ApprovalKind>,
  /// What the action does outside the browser: `post`, `message`, `payment`,
  /// `delete`, `account`, or a word the app shows as "an action". This and
  /// the rest are absent from an engine that does not say.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub effect: Option<String>,
  /// The whole text that goes out.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub content: Option<String>,
  /// The name of the button, and the site.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub control: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub host: Option<String>,
}

/// Why an answer is not complete. An older engine only says that it is not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Partial {
  /// `steps`, `credits_set`, `no_credits` or `actions`: which limit it met.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
  /// The steps of the task until then.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub steps: Option<u64>,
}

impl Partial {
  fn parse(params: &Value) -> Option<Self> {
    (params.get("partial") == Some(&Value::Bool(true))).then(|| Self {
      reason: said(params, "reason", MAX_NAME_CHARS),
      steps: params.get("steps").and_then(Value::as_u64),
    })
  }
}

/// What the engine reported, decoded from a `Wayfern.agent*` event.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineEvent {
  Step(Step),
  Approval(Approval),
  Finished {
    status: TaskStatus,
    /// The whole answer, until the task takes it.
    result: Option<String>,
    error: Option<String>,
    /// `result` is what the agent had when its steps or credits ran out.
    partial: Option<Partial>,
    credits_used: u64,
    /// What the answer found, by the columns the task asked for.
    data: Option<super::output::Found>,
  },
  Credits(u64),
}

fn text_up_to(params: &Value, key: &str, max: usize) -> Option<String> {
  params
    .get(key)
    .and_then(Value::as_str)
    .map(|value| value.chars().take(max).collect())
}

/// Of an approval: the longest name, and the longest text that goes out. The
/// engine cuts the text before this, so it is never cut in silence here.
const MAX_NAME_CHARS: usize = 300;
const MAX_CONTENT_CHARS: usize = 8_000;

/// A text the engine gave. An empty one says nothing.
fn said(params: &Value, key: &str, max: usize) -> Option<String> {
  text_up_to(params, key, max).filter(|value| !value.trim().is_empty())
}

fn text(params: &Value, key: &str) -> Option<String> {
  text_up_to(params, key, MAX_TEXT_CHARS)
}

/// An engine error that is a bare code (`AGENT_ENGINE_RESTARTED`) becomes the
/// app's JSON error, so the interface translates it; prose stays as it is.
fn coded_error(error: String) -> String {
  // The gateway's daily cap, as the app names it.
  if error == "ACTION_CAP" {
    return crate::backend_error("AGENT_ACTION_CAP");
  }
  let is_code = !error.is_empty()
    && error
      .chars()
      .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
  if is_code {
    crate::backend_error(&error)
  } else {
    error
  }
}

fn credits(params: &Value) -> u64 {
  params
    .get("creditsUsed")
    .and_then(Value::as_f64)
    .map_or(0, super::cloud::whole_credits)
}

impl EngineEvent {
  /// Decode one CDP event. Returns the task it belongs to with the event, or
  /// `None` for anything that is not an agent event.
  pub fn parse(method: &str, params: &Value, now_ms: u64) -> Option<(String, Self)> {
    let task_id = params.get("taskId")?.as_str()?.to_string();
    let event = match method {
      "Wayfern.agentStep" => Self::Step(Step {
        index: params.get("index").and_then(Value::as_u64),
        kind: match params.get("kind").and_then(Value::as_str) {
          Some(kind @ ("think" | "act" | "observe")) => kind.to_string(),
          _ => "observe".to_string(),
        },
        text: text(params, "text").unwrap_or_default(),
        url: text(params, "url"),
        tool: text(params, "tool"),
        point: params.get("point").and_then(Point::parse),
        at: now_ms,
      }),
      "Wayfern.agentApproval" => Self::Approval(Approval {
        approval_id: params.get("approvalId")?.as_str()?.to_string(),
        question: text(params, "question").unwrap_or_default(),
        kind: match params.get("kind").and_then(Value::as_str) {
          Some("question") => Some(ApprovalKind::Question),
          Some("approval") => Some(ApprovalKind::Approval),
          _ => None,
        },
        effect: said(params, "effect", MAX_NAME_CHARS),
        content: said(params, "content", MAX_CONTENT_CHARS),
        control: said(params, "control", MAX_NAME_CHARS),
        host: said(params, "host", MAX_NAME_CHARS),
      }),
      "Wayfern.agentFinished" => Self::Finished {
        partial: Partial::parse(params),
        status: TaskStatus::from_finished(params.get("status").and_then(Value::as_str)?),
        result: text_up_to(params, "result", MAX_ANSWER_CHARS),
        error: text(params, "error").map(coded_error),
        credits_used: credits(params),
        data: None,
      },
      "Wayfern.agentCredits" => Self::Credits(credits(params)),
      _ => return None,
    };
    Some((task_id, event))
  }
}

/// One profile's part of a run, or one turn of a chat.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
  pub profile_id: String,
  /// Set when the engine is asked to start; a new one on every retry.
  pub task_id: Option<String>,
  /// The cloud's record of this run, for a routine.
  pub run_id: Option<String>,
  pub status: TaskStatus,
  pub steps: VecDeque<Step>,
  pub approval: Option<Approval>,
  pub result: Option<String>,
  /// The answer is not complete: the steps or the credits ran out.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub partial: Option<Partial>,
  /// A backend error code, or the engine's own words when it failed.
  pub error: Option<String>,
  /// What the answer found, by the routine's columns.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  /// One object, or the array of a list.
  pub data: Option<Value>,
  /// The list had more rows than these.
  #[serde(default)]
  pub data_more: bool,
  /// Credits of this attempt, as the engine reports them.
  pub credits_used: u64,
  /// Credits of the earlier attempts: a retry spends them again, never back.
  #[serde(default)]
  pub credits_before: u64,
  pub started_at: Option<u64>,
  pub finished_at: Option<u64>,
  /// Donut started this browser for the task, so it stops it after.
  #[serde(skip)]
  pub launched_here: bool,
  /// When the engine or a person last moved the task on.
  #[serde(skip)]
  pub heard_at: Option<u64>,
}

impl Task {
  pub fn queued(profile_id: String) -> Self {
    Self {
      profile_id,
      task_id: None,
      run_id: None,
      status: TaskStatus::Queued,
      steps: VecDeque::new(),
      approval: None,
      result: None,
      partial: None,
      error: None,
      data: None,
      data_more: false,
      credits_used: 0,
      credits_before: 0,
      started_at: None,
      finished_at: None,
      launched_here: false,
      heard_at: None,
    }
  }

  /// Back to the queue for another attempt. The credits spent so far stay;
  /// the run record does not, because the cloud has it as ended.
  pub fn requeue(&mut self) {
    let spent = self.total_credits();
    *self = Self::queued(std::mem::take(&mut self.profile_id));
    self.credits_before = spent;
  }

  /// Since when the task waits: its last word was the question.
  pub fn asked_at(&self) -> Option<u64> {
    self.heard_at.or(self.started_at)
  }

  /// Since when a task the engine works on has been silent. `None` while it
  /// has not started, or waits for a person (paused, a question).
  pub fn silent_since(&self) -> Option<u64> {
    if !matches!(self.status, TaskStatus::Launching | TaskStatus::Running) {
      return None;
    }
    self.task_id.as_ref()?;
    self.heard_at.or(self.started_at)
  }

  /// Credits of every attempt.
  pub fn total_credits(&self) -> u64 {
    self.credits_before + self.credits_used
  }

  pub fn fail(&mut self, code: String, now_ms: u64) {
    self.status = TaskStatus::Failed;
    self.error = Some(code);
    self.approval = None;
    self.finished_at = Some(now_ms);
  }

  /// Apply an engine event. Returns whether anything changed. A finished task
  /// takes nothing more, so a late step cannot reopen it.
  pub fn apply(&mut self, event: EngineEvent, now_ms: u64) -> bool {
    if self.status.is_final() {
      return false;
    }
    self.heard_at = Some(now_ms);
    match event {
      EngineEvent::Step(mut step) => {
        match step.index {
          Some(index) if self.steps.iter().any(|known| known.index == Some(index)) => {
            return false;
          }
          Some(_) => {}
          None => {
            step.index = Some(
              self
                .steps
                .iter()
                .filter_map(|known| known.index)
                .max()
                .map_or(0, |last| last + 1),
            )
          }
        }
        if self.steps.len() >= MAX_STEPS {
          self.steps.pop_front();
        }
        self.steps.push_back(step);
        if self.status == TaskStatus::Launching {
          self.status = TaskStatus::Running;
        }
      }
      EngineEvent::Approval(approval) => {
        self.approval = Some(approval);
        self.status = TaskStatus::NeedsApproval;
      }
      EngineEvent::Finished {
        partial,
        status,
        result,
        error,
        credits_used,
        data,
      } => {
        self.status = status;
        self.result = result.map(|text| text.chars().take(MAX_TEXT_CHARS).collect());
        self.partial = partial.filter(|_| status != TaskStatus::Done && self.result.is_some());
        self.error = error;
        self.data_more = data.as_ref().is_some_and(|data| data.more);
        self.data = data.map(|data| data.value);
        self.credits_used = self.credits_used.max(credits_used);
        self.approval = None;
        self.finished_at = Some(now_ms);
      }
      EngineEvent::Credits(used) => {
        if used <= self.credits_used {
          return false;
        }
        self.credits_used = used;
      }
    }
    true
  }

  /// Where the agent's pointer is: the last step that said so.
  pub fn pointer(&self) -> Option<Point> {
    self.steps.iter().rev().find_map(|step| step.point)
  }

  /// The person answered the open approval.
  pub fn answered(&mut self, approval_id: &str, now_ms: u64) -> bool {
    if self
      .approval
      .as_ref()
      .is_some_and(|open| open.approval_id == approval_id)
    {
      self.approval = None;
      self.status = TaskStatus::Running;
      self.heard_at = Some(now_ms);
      return true;
    }
    false
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn running() -> Task {
    let mut task = Task::queued("p1".into());
    task.task_id = Some("t1".into());
    task.status = TaskStatus::Running;
    task
  }

  #[test]
  fn a_bare_engine_code_becomes_a_translatable_error() {
    let EngineEvent::Finished { error, .. } = event(
      "Wayfern.agentFinished",
      json!({"taskId": "t1", "status": "failed", "error": "AGENT_ENGINE_RESTARTED", "creditsUsed": 3}),
    ) else {
      panic!("a finished event");
    };
    assert_eq!(
      error.as_deref(),
      Some(crate::backend_error("AGENT_ENGINE_RESTARTED").as_str())
    );
    let EngineEvent::Finished { error, .. } = event(
      "Wayfern.agentFinished",
      json!({"taskId": "t1", "status": "failed", "error": "The page did not load.", "creditsUsed": 3}),
    ) else {
      panic!("a finished event");
    };
    assert_eq!(error.as_deref(), Some("The page did not load."));
  }

  #[test]
  fn an_approval_says_what_goes_out_word_for_word() {
    let text = "  Two lines,\n\nand spaces stay.  ";
    let EngineEvent::Approval(approval) = event(
      "Wayfern.agentApproval",
      json!({"taskId": "t1", "approvalId": "a", "question": "Click?", "kind": "approval",
        "effect": "post", "content": text, "control": "Share", "host": "social.example"}),
    ) else {
      panic!("an approval");
    };
    assert_eq!(approval.content.as_deref(), Some(text));
    assert_eq!(approval.effect.as_deref(), Some("post"));
    assert_eq!(approval.control.as_deref(), Some("Share"));
    assert_eq!(approval.host.as_deref(), Some("social.example"));
    // An older engine sends none of it, and an empty text says nothing.
    let EngineEvent::Approval(old) = event(
      "Wayfern.agentApproval",
      json!({"taskId": "t1", "approvalId": "a", "question": "Click?", "content": " "}),
    ) else {
      panic!("an approval");
    };
    assert_eq!((old.effect, old.content, old.host), (None, None, None));
  }

  #[test]
  fn work_that_ended_too_early_is_kept_and_never_counts_as_done() {
    let end = |status: &str, partial: bool| {
      let mut task = running();
      task.apply(
        event(
          "Wayfern.agentFinished",
          json!({"taskId": "t1", "status": status, "partial": partial,
            "result": "Four of nine orders", "creditsUsed": 3}),
        ),
        5,
      );
      task
    };
    let kept = end("failed", true);
    assert_eq!(kept.status, TaskStatus::Failed);
    assert_eq!(kept.partial, Some(Partial::default()), "an older engine");
    assert_eq!(kept.result.as_deref(), Some("Four of nine orders"));
    assert!(end("budget", true).partial.is_some());
    assert!(end("done", true).partial.is_none(), "a full answer is full");
    assert!(end("failed", false).partial.is_none());
    let EngineEvent::Finished { partial, .. } = event(
      "Wayfern.agentFinished",
      json!({"taskId": "t1", "status": "failed", "partial": true, "result": "x",
        "reason": "steps", "steps": 40}),
    ) else {
      panic!("a finished event");
    };
    let partial = serde_json::to_value(partial.unwrap()).unwrap();
    assert_eq!(partial, json!({ "reason": "steps", "steps": 40 }));
    let json = serde_json::to_value(end("done", false)).unwrap();
    assert!(json.get("partial").is_none());
  }

  fn event(method: &str, params: Value) -> EngineEvent {
    EngineEvent::parse(method, &params, 1)
      .expect("an agent event")
      .1
  }

  #[test]
  fn events_decode_to_the_task_they_name() {
    let (task, step) = EngineEvent::parse(
      "Wayfern.agentStep",
      &json!({"taskId": "t1", "index": 2, "kind": "act", "text": "Click Buy", "tool": "click"}),
      5,
    )
    .unwrap();
    assert_eq!(task, "t1");
    assert!(
      matches!(step, EngineEvent::Step(Step { index: Some(2), ref kind, .. }) if kind == "act")
    );
    assert!(EngineEvent::parse("Wayfern.agentStep", &json!({"index": 1}), 0).is_none());
    assert!(EngineEvent::parse("Page.loadEventFired", &json!({"taskId": "t1"}), 0).is_none());
    let unknown = event(
      "Wayfern.agentStep",
      json!({"taskId": "t1", "kind": "dance"}),
    );
    assert!(matches!(unknown, EngineEvent::Step(Step { ref kind, .. }) if kind == "observe"));
  }

  #[test]
  fn the_pointer_is_that_of_the_last_step_with_a_point() {
    let mut task = running();
    let step = |index: u64, point: Value| {
      event(
        "Wayfern.agentStep",
        json!({ "taskId": "t1", "index": index, "kind": "observe", "text": "x", "point": point }),
      )
    };
    assert_eq!(task.pointer(), None);
    let known = json!({ "x": 300, "y": 200, "width": 1200, "height": 800 });
    task.apply(step(0, known), 1);
    // An engine without points, one outside its view, and one with no view.
    task.apply(step(1, Value::Null), 2);
    task.apply(
      step(2, json!({ "x": 900, "y": 1, "width": 800, "height": 600 })),
      3,
    );
    task.apply(
      step(3, json!({ "x": 0, "y": 0, "width": 0, "height": 0 })),
      4,
    );
    let point = task.pointer().unwrap();
    assert_eq!((point.x, point.y, point.width), (300, 200, 1200));
  }

  #[test]
  fn an_approval_says_what_it_waits_for() {
    let kind = |params: Value| match event("Wayfern.agentApproval", params) {
      EngineEvent::Approval(approval) => approval.kind,
      _ => unreachable!(),
    };
    let asked = |kind: &str| json!({ "taskId": "t1", "approvalId": "a", "kind": kind });
    assert_eq!(kind(asked("question")), Some(ApprovalKind::Question));
    assert_eq!(kind(asked("approval")), Some(ApprovalKind::Approval));
    assert_eq!(kind(json!({ "taskId": "t1", "approvalId": "a" })), None);
  }

  #[test]
  fn a_task_moves_through_approval_to_its_end() {
    let mut task = running();
    assert!(task.apply(
      event(
        "Wayfern.agentStep",
        json!({"taskId": "t1", "index": 0, "kind": "think", "text": "Plan"})
      ),
      1
    ));
    assert!(
      !task.apply(
        event(
          "Wayfern.agentStep",
          json!({"taskId": "t1", "index": 0, "kind": "think", "text": "Plan"})
        ),
        1
      ),
      "a repeated step is ignored"
    );
    task.apply(
      event(
        "Wayfern.agentApproval",
        json!({"taskId": "t1", "approvalId": "a1", "question": "Pay?"}),
      ),
      2,
    );
    assert_eq!(task.status, TaskStatus::NeedsApproval);
    assert!(!task.answered("other", 2));
    assert!(task.answered("a1", 2));
    assert_eq!(task.status, TaskStatus::Running);
    task.apply(
      event(
        "Wayfern.agentCredits",
        json!({"taskId": "t1", "creditsUsed": 40}),
      ),
      3,
    );
    assert!(!task.apply(
      event(
        "Wayfern.agentCredits",
        json!({"taskId": "t1", "creditsUsed": 10})
      ),
      3
    ));
    assert_eq!(task.credits_used, 40);
    task.apply(
      event(
        "Wayfern.agentFinished",
        json!({"taskId": "t1", "status": "done", "result": "Ordered", "creditsUsed": 55}),
      ),
      4,
    );
    assert_eq!(task.status, TaskStatus::Done);
    assert_eq!(task.credits_used, 55);
    assert_eq!(task.finished_at, Some(4));
    assert!(
      !task.apply(
        event(
          "Wayfern.agentStep",
          json!({"taskId": "t1", "index": 9, "text": "late"})
        ),
        5
      ),
      "a finished task takes no more steps"
    );
  }

  #[test]
  fn every_engine_end_maps_to_a_status() {
    for (wire, status) in [
      ("done", TaskStatus::Done),
      ("failed", TaskStatus::Failed),
      ("stopped", TaskStatus::Stopped),
      ("no_credits", TaskStatus::NoCredits),
      ("budget", TaskStatus::Budget),
      ("mystery", TaskStatus::Failed),
    ] {
      let mut task = running();
      task.apply(
        event(
          "Wayfern.agentFinished",
          json!({"taskId": "t1", "status": wire}),
        ),
        1,
      );
      assert_eq!(task.status, status, "{wire}");
      assert!(task.status.is_final());
    }
  }

  #[test]
  fn steps_are_capped_and_text_is_cut() {
    let mut task = running();
    for index in 0..(MAX_STEPS as u64 + 5) {
      task.apply(
        event(
          "Wayfern.agentStep",
          json!({"taskId": "t1", "index": index, "text": "x".repeat(MAX_TEXT_CHARS + 10)}),
        ),
        1,
      );
    }
    assert_eq!(task.steps.len(), MAX_STEPS);
    assert_eq!(task.steps.front().unwrap().index, Some(5));
    assert_eq!(
      task.steps.back().unwrap().text.chars().count(),
      MAX_TEXT_CHARS
    );
  }

  #[test]
  fn a_long_answer_reaches_its_owner_whole_and_is_cut_when_kept() {
    let long = format!("{}```memory\nfact\n```", "x".repeat(MAX_TEXT_CHARS * 2));
    let finished = event(
      "Wayfern.agentFinished",
      json!({"taskId": "t1", "status": "done", "result": long}),
    );
    let EngineEvent::Finished { result, .. } = &finished else {
      panic!("finished");
    };
    assert!(
      result.as_deref().unwrap().ends_with("```"),
      "the end is read"
    );
    let mut task = running();
    task.apply(finished, 2);
    assert_eq!(
      task.result.as_deref().unwrap().chars().count(),
      MAX_TEXT_CHARS
    );
  }

  #[test]
  fn a_retry_keeps_only_the_profile_and_the_credits() {
    let mut task = running();
    task.run_id = Some("r1".into());
    task.credits_used = 7;
    task.fail("AGENT_BUSY".into(), 3);
    task.requeue();
    assert_eq!(task.status, TaskStatus::Queued);
    assert!(task.run_id.is_none(), "the cloud has that run as ended");
    assert!(task.task_id.is_none() && task.error.is_none());
    assert_eq!(task.profile_id, "p1");
    assert_eq!(task.total_credits(), 7);
  }

  #[test]
  fn a_step_without_a_number_takes_the_next() {
    let mut task = running();
    for params in [
      json!({"taskId": "t1", "index": 4, "text": "a"}),
      json!({"taskId": "t1", "text": "b"}),
      json!({"taskId": "t1", "text": "c"}),
    ] {
      assert!(task.apply(event("Wayfern.agentStep", params), 1));
    }
    let numbers: Vec<_> = task.steps.iter().map(|step| step.index).collect();
    assert_eq!(numbers, vec![Some(4), Some(5), Some(6)]);
    let mut fresh = running();
    assert!(fresh.apply(
      event("Wayfern.agentStep", json!({"taskId": "t1", "text": "x"})),
      1
    ));
    assert_eq!(fresh.steps[0].index, Some(0));
  }

  #[test]
  fn only_a_task_the_engine_works_on_can_fall_silent() {
    let mut task = Task::queued("p1".into());
    assert_eq!(task.silent_since(), None);
    task.status = TaskStatus::Launching;
    task.started_at = Some(10);
    assert_eq!(task.silent_since(), None, "the engine has no task yet");
    task.task_id = Some("t1".into());
    assert_eq!(task.silent_since(), Some(10));
    task.apply(EngineEvent::Credits(1), 20);
    assert_eq!(task.silent_since(), Some(20));
    task.status = TaskStatus::NeedsApproval;
    assert_eq!(task.silent_since(), None, "a person holds it");
    task.status = TaskStatus::Done;
    assert_eq!(task.silent_since(), None);
  }
}
