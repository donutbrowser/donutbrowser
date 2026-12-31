//! What works now and how it ended, for a person who is not at the window.

use super::batch::Batch;
use super::model::Task;
use super::{chat, store};

pub use super::model::TaskStatus;

/// A run, or a chat with a turn running here.
#[derive(Debug, Clone)]
pub struct Working {
  pub batch_id: Option<String>,
  pub chat_id: Option<String>,
  /// The profile it works in; none for a run in more than one.
  pub profile_id: Option<String>,
  pub title: String,
  pub status: TaskStatus,
  /// Ended tasks and all tasks, for a run in more than one profile.
  pub progress: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct Ended {
  pub id: String,
  pub profile_id: Option<String>,
  pub title: String,
  /// How the only task ended; none for a run in more than one profile.
  pub status: Option<TaskStatus>,
  pub done: usize,
  pub failed: usize,
  pub stopped: usize,
  pub result: Option<String>,
  /// The rows of a list, a line for each.
  pub list: Option<String>,
  /// The result is what the agent had when its steps or credits ran out.
  pub partial: bool,
  /// The person stopped it, so its end is no news.
  pub stopped_by_person: bool,
}

fn title_of(prompt: &str) -> String {
  prompt.lines().next().unwrap_or_default().trim().to_string()
}

fn only_task(batch: &Batch) -> Option<&Task> {
  match batch.tasks.as_slice() {
    [task] => Some(task),
    _ => None,
  }
}

/// Everything that works now, oldest first: runs, then chats.
pub fn working() -> Vec<Working> {
  let mut list: Vec<Working> = store()
    .batches
    .iter()
    .filter(|batch| !batch.is_finished() && !batch.elsewhere)
    .map(|batch| {
      let only = only_task(batch);
      let tally = batch.tally();
      Working {
        batch_id: Some(batch.id.clone()),
        chat_id: None,
        profile_id: only.map(|task| task.profile_id.clone()),
        title: title_of(&batch.order.prompt),
        status: only.map_or(TaskStatus::Running, |task| task.status),
        progress: only
          .is_none()
          .then_some((tally.done + tally.failed + tally.stopped, batch.tasks.len())),
      }
    })
    .collect();
  list.extend(
    chat::running()
      .into_iter()
      .map(|(chat_id, title, profile_id, turn)| Working {
        batch_id: None,
        chat_id: Some(chat_id),
        profile_id: Some(profile_id),
        title,
        status: turn.task.status,
        progress: None,
      }),
  );
  list
}

/// The runs in the list that have ended. A run whose failed tasks were
/// started again is not among them until it ends once more.
pub fn ended_runs() -> Vec<Ended> {
  store()
    .batches
    .iter()
    .filter(|batch| batch.is_finished() && !batch.restored)
    .map(|batch| {
      let only = only_task(batch);
      let tally = batch.tally();
      Ended {
        id: batch.id.clone(),
        profile_id: only.map(|task| task.profile_id.clone()),
        title: title_of(&batch.order.prompt),
        status: only.map(|task| task.status),
        done: tally.done,
        failed: tally.failed,
        stopped: tally.stopped,
        result: only.and_then(|task| task.result.clone()),
        list: only
          .and_then(|task| task.data.as_ref())
          .and_then(|data| super::output::list_text(data, &batch.order.brief.columns)),
        partial: only.is_some_and(|task| task.partial.is_some()),
        stopped_by_person: batch.stopping || tally.stopped == batch.tasks.len(),
      }
    })
    .collect()
}

/// How the current turn of a chat ended; none while it runs.
pub fn ended_turn(chat_id: &str) -> Option<Ended> {
  let turn = chat::current_turn(chat_id).ok()?;
  let task = turn.task;
  task.status.is_final().then(|| Ended {
    id: turn.id,
    profile_id: Some(task.profile_id),
    title: title_of(&turn.text),
    status: Some(task.status),
    done: 0,
    failed: 0,
    stopped: 0,
    partial: task.partial.is_some(),
    result: task.result,
    list: None,
    stopped_by_person: task.status == TaskStatus::Stopped,
  })
}
