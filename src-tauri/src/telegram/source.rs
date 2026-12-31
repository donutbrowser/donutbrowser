//! What waits for the person and what the phone may do about it. Every
//! action goes through the command the window calls, after the same check of
//! the member's team rules, so the phone can do nothing the window could not.

use super::texts::{Action, End, Form, How, Question, Stop, Work};
use crate::agent_console::{ThreadKind, ThreadState};
use crate::agent_tasks::inbox::WaitKind;
use crate::agent_tasks::summary::{self, TaskStatus};
use crate::agent_tasks::{self, answers, chat, host, inbox};
use serde_json::{json, Value};
use std::future::Future;

/// What an answer goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
  Run {
    batch_id: String,
    profile_id: String,
    approval_id: String,
  },
  Chat {
    chat_id: String,
    approval_id: String,
  },
  Change {
    chat_id: String,
    call_id: String,
  },
  Agent {
    request_id: u64,
  },
}

/// A question that waits now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
  /// This question and no other, for as long as it waits.
  pub key: String,
  pub question: Question,
  pub target: Target,
}

impl Ask {
  /// What the stop button of the question stops. A connected agent runs
  /// somewhere else, so Donut cannot stop it.
  pub fn stop(&self) -> Option<Stop> {
    match &self.target {
      Target::Run {
        batch_id,
        profile_id,
        ..
      } => Some(Stop::Run {
        batch_id: batch_id.clone(),
        profile_id: profile_id.clone(),
      }),
      Target::Chat { chat_id, .. } | Target::Change { chat_id, .. } => {
        Some(Stop::Chat(chat_id.clone()))
      }
      Target::Agent { .. } => None,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
  Approve,
  Decline,
  /// Words for the agent. They never approve a step.
  Words(String),
  HandBack,
  Dismiss,
}

/// The app, as the phone sees it.
pub trait Source: Send + Sync + 'static {
  /// Every open question, oldest first.
  fn asks(&self) -> Vec<Ask>;
  /// Whether a question that no longer waits got an answer.
  fn was_answered(&self, key: &str) -> bool;
  fn working(&self) -> Vec<Work>;
  fn ended_runs(&self) -> Vec<(End, bool)>;
  /// How a chat's turn ended, and whether the person stopped it.
  fn ended_chat(&self, chat_id: &str) -> Option<(End, bool)>;
  fn answer(&self, target: Target, reply: Reply)
    -> impl Future<Output = Result<(), String>> + Send;
  fn stop(&self, stop: Stop) -> impl Future<Output = Result<(), String>> + Send;
}

pub struct App;

/// The names of the profiles this member may see, by id.
fn profile_names() -> std::collections::HashMap<String, String> {
  crate::profile::ProfileManager::instance()
    .list_profiles()
    .map(crate::team_rules::visible)
    .unwrap_or_default()
    .into_iter()
    .map(|profile| (profile.id.to_string(), profile.name))
    .collect()
}

/// The refusal the window would get for `command`.
fn allowed(command: &str, args: &Value) -> Result<(), String> {
  match crate::team_roles::refusal(command)
    .or_else(|| crate::team_rules::command_refusal(command, args))
  {
    Some(refused) => Err(refused),
    None => Ok(()),
  }
}

const AGENT_KEY: &str = "agent:";

fn end_of(ended: summary::Ended, names: &std::collections::HashMap<String, String>) -> (End, bool) {
  let name = ended
    .profile_id
    .as_ref()
    .and_then(|id| names.get(id).cloned());
  let how = match ended.status {
    Some(TaskStatus::Done) => How::Done,
    Some(TaskStatus::Stopped) => How::Stopped,
    Some(TaskStatus::NoCredits) => How::NoCredits,
    Some(TaskStatus::Budget) => How::Budget,
    Some(_) => How::Failed,
    None => How::Many {
      done: ended.done,
      failed: ended.failed,
      stopped: ended.stopped,
    },
  };
  let end = End {
    id: ended.id,
    name,
    title: ended.title,
    how,
    // The agent writes the rows of a list once, outside its words.
    result: match (ended.result, ended.list) {
      (Some(words), Some(list)) => Some(format!("{words}\n\n{list}").trim().to_string()),
      (words, list) => words.or(list),
    },
    partial: ended.partial,
  };
  (end, ended.stopped_by_person)
}

fn state_word(status: TaskStatus) -> &'static str {
  match status {
    TaskStatus::Queued => "queued",
    TaskStatus::Launching => "launching",
    TaskStatus::Paused => "paused",
    TaskStatus::NeedsApproval => "needs_approval",
    _ => "running",
  }
}

impl Source for App {
  fn asks(&self) -> Vec<Ask> {
    let waits = inbox::list();
    let requests = crate::agent_console::open_requests();
    if waits.is_empty() && requests.is_empty() {
      return Vec::new();
    }
    let names = profile_names();
    let mut asks: Vec<(u64, Ask)> = waits
      .into_iter()
      .filter_map(|wait| {
        let name = names.get(&wait.profile_id).cloned();
        let (change, form, target, text) = match (wait.kind, &wait.batch_id, &wait.chat_id) {
          (WaitKind::Question, Some(batch_id), _) => (
            None,
            Form::Approval,
            Target::Run {
              batch_id: batch_id.clone(),
              profile_id: wait.profile_id.clone(),
              approval_id: wait.answer_id.clone(),
            },
            wait.text.clone(),
          ),
          (WaitKind::Question, None, Some(chat_id)) => (
            None,
            Form::Approval,
            Target::Chat {
              chat_id: chat_id.clone(),
              approval_id: wait.answer_id.clone(),
            },
            wait.text.clone(),
          ),
          (WaitKind::Change, _, Some(chat_id)) => {
            let details = host::change_details(chat_id, &wait.answer_id)?;
            (
              Some((wait.text.clone(), wait.subject.clone().unwrap_or_default())),
              Form::Change {
                profiles: details
                  .profile_ids
                  .iter()
                  .filter_map(|id| names.get(id).cloned())
                  .collect(),
                schedule: details.schedule.map(|schedule| {
                  if schedule.timezone.is_empty() {
                    schedule.cron
                  } else {
                    format!("{} ({})", schedule.cron, schedule.timezone)
                  }
                }),
              },
              Target::Change {
                chat_id: chat_id.clone(),
                call_id: wait.answer_id.clone(),
              },
              details.prompt.unwrap_or_default(),
            )
          }
          _ => return None,
        };
        let action = wait.approval.and_then(|approval| {
          Some(Action {
            effect: approval.effect?,
            host: approval.host,
            control: approval.control,
            content: approval.content,
          })
        });
        Some((
          wait.at,
          Ask {
            key: answers::key(&wait.task_id, &wait.answer_id),
            question: Question {
              name,
              title: Some(wait.title),
              text,
              action,
              change,
              form,
            },
            target,
          },
        ))
      })
      .collect();
    asks.extend(requests.into_iter().map(|item| {
      let agent = crate::agent_console::client_name(item.session_id.as_deref());
      let profile = item
        .profile_id
        .as_ref()
        .and_then(|id| names.get(id).cloned());
      let (name, title) = match profile {
        Some(profile) => (Some(profile), agent),
        None => (agent, None),
      };
      (
        item.at,
        Ask {
          key: format!("{AGENT_KEY}{}", item.id),
          question: Question {
            name,
            title,
            text: item.text,
            action: None,
            change: None,
            form: if item.kind == ThreadKind::Help {
              Form::Help
            } else {
              Form::Question {
                choices: item.choices,
              }
            },
          },
          target: Target::Agent {
            request_id: item.id,
          },
        },
      )
    }));
    asks.sort_by_key(|(at, _)| *at);
    asks.into_iter().map(|(_, ask)| ask).collect()
  }

  fn was_answered(&self, key: &str) -> bool {
    match key.strip_prefix(AGENT_KEY) {
      Some(id) => id.parse().is_ok_and(|id| {
        matches!(
          crate::agent_console::request_state(id),
          Some(ThreadState::Answered | ThreadState::Dismissed)
        )
      }),
      None => answers::was_answered(key),
    }
  }

  fn working(&self) -> Vec<Work> {
    let works = summary::working();
    if works.is_empty() {
      return Vec::new();
    }
    let names = profile_names();
    works
      .into_iter()
      .filter_map(|work| {
        let stop = match (work.batch_id, work.chat_id) {
          (Some(batch_id), _) => Stop::Batch(batch_id),
          (None, Some(chat_id)) => Stop::Chat(chat_id),
          (None, None) => return None,
        };
        Some(Work {
          name: work
            .profile_id
            .as_ref()
            .and_then(|id| names.get(id).cloned()),
          title: work.title,
          state: state_word(work.status),
          progress: work.progress,
          stop,
        })
      })
      .collect()
  }

  fn ended_runs(&self) -> Vec<(End, bool)> {
    let ended = summary::ended_runs();
    if ended.is_empty() {
      return Vec::new();
    }
    let names = profile_names();
    ended.into_iter().map(|end| end_of(end, &names)).collect()
  }

  fn ended_chat(&self, chat_id: &str) -> Option<(End, bool)> {
    summary::ended_turn(chat_id).map(|end| end_of(end, &profile_names()))
  }

  async fn answer(&self, target: Target, reply: Reply) -> Result<(), String> {
    // A step takes a yes, or a no with words: only a button or a clear yes
    // approves it.
    let (approve, words) = match &reply {
      Reply::Approve => (true, None),
      Reply::Words(words) => (false, Some(words.clone())),
      Reply::Decline | Reply::HandBack | Reply::Dismiss => (false, None),
    };
    match target {
      Target::Run {
        batch_id,
        profile_id,
        approval_id,
      } => {
        allowed(
          "answer_agent_approval",
          &json!({ "batchId": batch_id, "profileId": profile_id }),
        )?;
        agent_tasks::answer_agent_approval(batch_id, profile_id, approval_id, approve, words).await
      }
      Target::Chat {
        chat_id,
        approval_id,
      } => {
        allowed("answer_agent_chat_approval", &json!({ "chatId": chat_id }))?;
        chat::answer_agent_chat_approval(chat_id, approval_id, approve, words).await
      }
      Target::Change { chat_id, call_id } => {
        allowed("answer_agent_chat_host_call", &json!({ "chatId": chat_id }))?;
        host::answer_as_asked(chat_id, call_id, approve).await
      }
      Target::Agent { request_id } => {
        if reply == Reply::Dismiss {
          allowed("dismiss_agent_request", &json!({}))?;
          return crate::agent_console::dismiss_agent_request(request_id)
            .await
            .map(|_| ());
        }
        allowed("answer_agent_request", &json!({}))?;
        crate::agent_console::answer_agent_request(request_id, words.unwrap_or_default())
          .await
          .map(|_| ())
      }
    }
  }

  async fn stop(&self, stop: Stop) -> Result<(), String> {
    match stop {
      Stop::Run {
        batch_id,
        profile_id,
      } => {
        allowed(
          "control_agent_task",
          &json!({ "batchId": batch_id, "profileId": profile_id }),
        )?;
        agent_tasks::control_agent_task(batch_id, profile_id, "stop".to_string(), None).await
      }
      Stop::Batch(batch_id) => {
        allowed("stop_agent_batch", &json!({ "batchId": batch_id }))?;
        agent_tasks::stop_agent_batch(batch_id).await
      }
      Stop::Chat(chat_id) => {
        allowed("control_agent_chat", &json!({ "chatId": chat_id }))?;
        chat::control_agent_chat(chat_id, "stop".to_string()).await
      }
    }
  }
}
