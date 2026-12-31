//! The records that move between the devices of an account: a chat, a task in
//! many profiles, and what a computer says about itself to the account page.
//! All three are JSON, sealed the same way. A record without `kind` is a chat.
//! An app from before tasks reads the other two as chats that do not open.

use crate::agent_tasks::batch::Batch;
use crate::agent_tasks::chat::Chat;
use crate::agent_tasks::web::card::Card;
use serde::{Deserialize, Serialize};

const TASK: &str = "task";
const COMPUTER: &str = "computer";

#[derive(Debug, Clone)]
pub enum Doc {
  Chat(Box<Chat>),
  Task(Box<Batch>),
  Computer(Box<Card>),
}

#[derive(Serialize)]
struct Tagged<'a, T> {
  kind: &'static str,
  #[serde(flatten)]
  record: &'a T,
}

#[derive(Deserialize)]
struct Kind {
  #[serde(default)]
  kind: Option<String>,
}

impl From<Chat> for Doc {
  fn from(chat: Chat) -> Self {
    Self::Chat(Box::new(chat))
  }
}

impl Doc {
  pub fn read(json: &[u8]) -> Option<Self> {
    let kind = serde_json::from_slice::<Kind>(json).ok()?.kind;
    match kind.as_deref() {
      None => serde_json::from_slice(json).ok().map(Self::Chat),
      Some(TASK) => serde_json::from_slice(json).ok().map(Self::Task),
      Some(COMPUTER) => serde_json::from_slice(json).ok().map(Self::Computer),
      Some(_) => None,
    }
  }

  pub fn json(&self) -> Option<Vec<u8>> {
    match self {
      Self::Chat(chat) => serde_json::to_vec(chat),
      Self::Task(batch) => serde_json::to_vec(&Tagged {
        kind: TASK,
        record: batch.as_ref(),
      }),
      Self::Computer(card) => serde_json::to_vec(&Tagged {
        kind: COMPUTER,
        record: card.as_ref(),
      }),
    }
    .ok()
  }

  pub fn id(&self) -> &str {
    match self {
      Self::Chat(chat) => &chat.id,
      Self::Task(batch) => &batch.id,
      Self::Computer(card) => &card.id,
    }
  }

  pub fn updated_at(&self) -> u64 {
    match self {
      Self::Chat(chat) => chat.updated_at,
      Self::Task(batch) => batch.updated_at,
      Self::Computer(card) => card.updated_at,
    }
  }

  /// Makes the copy that goes up smaller, the way there before the results.
  /// Each `round` cuts more. False when nothing is left to cut.
  pub fn shrink(&mut self, round: usize) -> bool {
    match self {
      Self::Chat(chat) => shrink_chat(chat, round),
      Self::Task(batch) => shrink_task(batch, round),
      Self::Computer(card) => card.shrink(round),
    }
  }
}

/// Without the steps of the oldest turns, twice as many turns each round, then
/// without the older half of the turns.
fn shrink_chat(chat: &mut Chat, round: usize) -> bool {
  let turns = chat.turns.len();
  let bare = chat
    .turns
    .iter()
    .take_while(|turn| turn.task.steps.is_empty())
    .count();
  if bare < turns {
    let cut = (1usize << round.min(16)).clamp(bare + 1, turns);
    for turn in &mut chat.turns[..cut] {
      turn.task.steps.clear();
    }
    return true;
  }
  if turns < 2 {
    return false;
  }
  chat.turns.drain(..turns - turns / 2);
  true
}

/// The steps each profile keeps, round by round. Then lists get shorter.
const STEPS_KEPT: [usize; 3] = [10, 3, 0];
const ROWS_KEPT: [usize; 3] = [100, 20, 5];

fn shrink_task(batch: &mut Batch, round: usize) -> bool {
  if let Some(kept) = STEPS_KEPT.get(round) {
    for task in &mut batch.tasks {
      let extra = task.steps.len().saturating_sub(*kept);
      task.steps.drain(..extra);
    }
    return true;
  }
  let Some(kept) = ROWS_KEPT.get(round - STEPS_KEPT.len()) else {
    return false;
  };
  for task in &mut batch.tasks {
    if let Some(serde_json::Value::Array(rows)) = &mut task.data {
      if rows.len() > *kept {
        rows.truncate(*kept);
        task.data_more = true;
      }
    }
  }
  true
}
