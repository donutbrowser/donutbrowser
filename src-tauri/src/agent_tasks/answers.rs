//! One answer for each question. A question can be answered in the window and
//! from the phone at the same moment: the first answer goes to the engine, and
//! the second hears that the question is closed.

use std::collections::{HashSet, VecDeque};
use std::sync::{LazyLock, Mutex, MutexGuard};

/// Answered questions remembered, so a late second answer is refused here.
const REMEMBERED: usize = 500;

#[derive(Default)]
struct Ledger {
  /// Answers on their way to an engine.
  sending: HashSet<String>,
  answered: VecDeque<String>,
}

static LEDGER: LazyLock<Mutex<Ledger>> = LazyLock::new(|| Mutex::new(Ledger::default()));

fn ledger() -> MutexGuard<'static, Ledger> {
  LEDGER
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The name of a question here. An engine numbers its questions for each task,
/// so two tasks may use the same id.
pub fn key(task_id: &str, id: &str) -> String {
  format!("{task_id}:{id}")
}

/// The right to answer one question. Dropped without `delivered`, the
/// question is open again.
pub struct Answer {
  key: String,
}

/// Take the right to answer the question `key`.
pub fn claim(key: String) -> Result<Answer, String> {
  let mut ledger = ledger();
  if ledger.answered.contains(&key) || !ledger.sending.insert(key.clone()) {
    return Err(crate::backend_error("AGENT_APPROVAL_UNKNOWN"));
  }
  Ok(Answer { key })
}

impl Answer {
  /// The engine has the answer.
  pub fn delivered(self) {
    note(self.key.clone());
  }
}

impl Drop for Answer {
  fn drop(&mut self) {
    ledger().sending.remove(&self.key);
  }
}

/// Record that `key` was answered.
pub fn note(key: String) {
  let mut ledger = ledger();
  if ledger.answered.contains(&key) {
    return;
  }
  ledger.answered.push_back(key);
  if ledger.answered.len() > REMEMBERED {
    ledger.answered.pop_front();
  }
}

/// Whether somebody answered `key`. A question that closed without an answer
/// went with its task.
pub fn was_answered(key: &str) -> bool {
  ledger().answered.iter().any(|known| known == key)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_the_first_answer_counts() {
    let first = claim(key("t1", "1")).unwrap();
    assert!(claim(key("t1", "1")).is_err(), "one answer is on its way");
    first.delivered();
    assert!(claim(key("t1", "1")).is_err(), "the question is answered");
    assert!(was_answered(&key("t1", "1")));
  }

  #[test]
  fn an_answer_that_did_not_arrive_leaves_the_question_open() {
    // The same number as the question of the other task.
    drop(claim(key("t2", "1")).unwrap());
    assert!(!was_answered(&key("t2", "1")));
    assert!(claim(key("t2", "1")).is_ok());
  }
}
