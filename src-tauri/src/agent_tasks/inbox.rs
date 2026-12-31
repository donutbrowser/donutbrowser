//! Everything that waits for the person, across profiles: a run's task or a
//! chat's turn with an open question (an approval, a captcha), and a change a
//! chat asked to make in the app. The window lists them in one place and
//! posts one notification per wait.

use super::host::{CallState, HostRequest};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitKind {
  /// The engine asks a question.
  Question,
  /// A chat asks to change something in the app.
  Change,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wait {
  /// The same for as long as this wait lasts, and new for the next.
  pub key: String,
  pub kind: WaitKind,
  pub profile_id: String,
  /// The run or chat it belongs to.
  pub batch_id: Option<String>,
  pub chat_id: Option<String>,
  pub routine_id: Option<String>,
  /// The chat's title, or the run's first words.
  pub title: String,
  /// The question, or for a change its method (`routines.save`, ...).
  pub text: String,
  /// For a change: the routine's name or the task's first words.
  pub subject: Option<String>,
  pub at: u64,
  /// The engine's task that asks.
  #[serde(skip)]
  pub task_id: String,
  /// What an answer names: the approval, or the call of a change.
  #[serde(skip)]
  pub answer_id: String,
  /// For a question: the whole of it, with what goes out.
  #[serde(skip)]
  pub approval: Option<super::model::Approval>,
}

fn subject(request: &HostRequest) -> String {
  match request {
    HostRequest::SaveRoutine { routine, .. } => routine.name.clone(),
    HostRequest::RunRoutine { name, .. } | HostRequest::DeleteRoutine { name, .. } => name.clone(),
    HostRequest::RunTask { prompt, .. } => prompt.lines().next().unwrap_or_default().to_string(),
  }
}

/// Every wait now, oldest first.
pub fn list() -> Vec<Wait> {
  let mut waits = Vec::new();
  {
    let store = super::store();
    for batch in store.batches.iter().filter(|batch| !batch.elsewhere) {
      for task in &batch.tasks {
        let Some(approval) = &task.approval else {
          continue;
        };
        waits.push(Wait {
          key: format!("{}:{}", batch.id, approval.approval_id),
          kind: WaitKind::Question,
          profile_id: task.profile_id.clone(),
          batch_id: Some(batch.id.clone()),
          chat_id: None,
          routine_id: batch.routine_id.clone(),
          title: batch
            .order
            .prompt
            .lines()
            .next()
            .unwrap_or_default()
            .to_string(),
          text: approval.question.clone(),
          subject: None,
          at: task
            .heard_at
            .or(task.started_at)
            .unwrap_or(batch.created_at),
          task_id: task.task_id.clone().unwrap_or_default(),
          answer_id: approval.approval_id.clone(),
          approval: Some(approval.clone()),
        });
      }
    }
  }
  for (chat_id, title, profile_id, turn) in super::chat::waiting() {
    let at = turn.task.heard_at.or(turn.task.started_at).unwrap_or(0);
    if let Some(approval) = &turn.task.approval {
      waits.push(Wait {
        key: format!("{chat_id}:{}", approval.approval_id),
        kind: WaitKind::Question,
        profile_id: profile_id.clone(),
        batch_id: None,
        chat_id: Some(chat_id.clone()),
        routine_id: None,
        title: title.clone(),
        text: approval.question.clone(),
        subject: None,
        at,
        task_id: turn.task.task_id.clone().unwrap_or_default(),
        answer_id: approval.approval_id.clone(),
        approval: Some(approval.clone()),
      });
    }
    for call in turn
      .host_calls
      .iter()
      .filter(|call| call.state == CallState::Pending)
    {
      waits.push(Wait {
        key: format!("{chat_id}:{}", call.call_id),
        kind: WaitKind::Change,
        profile_id: profile_id.clone(),
        batch_id: None,
        chat_id: Some(chat_id.clone()),
        routine_id: None,
        title: title.clone(),
        text: call.request.method().to_string(),
        subject: Some(subject(&call.request)),
        at: call.at,
        task_id: turn.task.task_id.clone().unwrap_or_default(),
        answer_id: call.call_id.clone(),
        approval: None,
      });
    }
  }
  waits.sort_by_key(|wait| wait.at);
  waits
}

#[tauri::command]
pub async fn list_agent_inbox() -> Result<Vec<Wait>, String> {
  super::ensure_entitled().await?;
  Ok(list())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::agent_tasks::answers;
  use crate::agent_tasks::batch::{Autonomy, Batch, Order};
  use crate::agent_tasks::briefing::Brief;
  use crate::agent_tasks::model::Approval;

  #[test]
  fn two_tasks_that_number_a_question_alike_keep_their_own_answers() {
    let mut batch = Batch::new(
      "inbox-batch".into(),
      Order {
        prompt: "Order the refill".into(),
        start_url: None,
        autonomy: Autonomy::Ask,
        max_credits: None,
        headless: false,
        brief: Brief::default(),
      },
      vec!["inbox-p1".into(), "inbox-p2".into()],
      2,
      0,
    );
    for (index, task) in batch.tasks.iter_mut().enumerate() {
      task.task_id = Some(format!("inbox-t{index}"));
      task.approval = Some(Approval {
        kind: None,
        approval_id: "1".into(),
        question: "Pay?".into(),
        ..Default::default()
      });
    }
    super::super::store().batches.push(batch);
    let keys: std::collections::HashSet<String> = list()
      .iter()
      .filter(|wait| wait.batch_id.as_deref() == Some("inbox-batch"))
      .map(|wait| answers::key(&wait.task_id, &wait.answer_id))
      .collect();
    super::super::store()
      .batches
      .retain(|batch| batch.id != "inbox-batch");
    assert_eq!(keys.len(), 2);
  }
}
