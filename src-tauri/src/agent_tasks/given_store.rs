//! The runs in many profiles, over a restart: the person's own and those that
//! other agents gave. The cloud keeps the runs of routines. One file for each,
//! sealed with this installation's vault key like the agent's notes. A run that
//! Donut's close cut off comes back as stopped.

use super::batch::Batch;
use super::model::TaskStatus;
use super::{now_ms, store};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

const MAGIC: [u8; 6] = *b"DBGIV\x01";
/// Tasks of other agents kept, and for how long after they ended. The agent
/// looks as far back into a profile's history.
pub const MAX_KEPT: usize = 20;
/// The person's own runs kept.
pub const MAX_OWN: usize = 200;
const MAX_AGE_MS: u64 = 14 * 86_400_000;
/// The steps kept for each profile. The result matters, not the way there.
const MAX_SAVED_STEPS: usize = 20;
/// A running task changes several times a second, and a seal derives a key.
const SAVE_AFTER: Duration = Duration::from_secs(3);

/// The code of a task that Donut's close cut off.
pub const APP_CLOSED: &str = "AGENT_APP_CLOSED";

static CHANGED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static SAVING: AtomicBool = AtomicBool::new(false);
/// One write at a time, so an older state never lands on a newer one.
static WRITES: Mutex<()> = Mutex::new(());

fn changed() -> MutexGuard<'static, HashSet<String>> {
  CHANGED
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn dir() -> PathBuf {
  crate::app_dirs::data_subdir().join("agent_given")
}

/// The task's file. Its id is a UUID, so none names a path outside the folder.
fn file_in(dir: &Path, id: &str) -> Option<PathBuf> {
  let id = uuid::Uuid::parse_str(id).ok()?;
  Some(dir.join(format!("{id}.dat")))
}

/// Save the task soon, or delete its file when the list no longer has it.
pub fn save_soon(id: &str) {
  if cfg!(test) {
    return;
  }
  changed().insert(id.to_string());
  if SAVING.swap(true, Ordering::SeqCst) {
    return;
  }
  tauri::async_runtime::spawn(async {
    loop {
      tokio::time::sleep(SAVE_AFTER).await;
      let _ = tokio::task::spawn_blocking(flush).await;
      SAVING.store(false, Ordering::SeqCst);
      if changed().is_empty() || SAVING.swap(true, Ordering::SeqCst) {
        return;
      }
    }
  });
}

/// Save a new task at once: a quit or a crash in its first seconds must not
/// lose what somebody asked for.
pub fn save_now(id: &str) {
  if cfg!(test) {
    return;
  }
  changed().insert(id.to_string());
  tauri::async_runtime::spawn_blocking(flush);
}

/// Write what changed. It derives keys, so it runs off the async workers.
pub fn flush() {
  let _turn = WRITES
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner());
  let ids: Vec<String> = changed().drain().collect();
  let dir = dir();
  for id in ids {
    let batch = store().batches.iter().find(|b| b.id == id).cloned();
    let done = match &batch {
      Some(batch) => write(&dir, batch),
      None => remove(&dir, &id),
    };
    if let Err(e) = done {
      log::warn!("Agent task not saved batch={id} err=\"{e}\"");
    }
  }
}

fn write(dir: &Path, batch: &Batch) -> Result<(), String> {
  let file = file_in(dir, &batch.id).ok_or("bad id")?;
  let mut kept = batch.clone();
  for task in &mut kept.tasks {
    let extra = task.steps.len().saturating_sub(MAX_SAVED_STEPS);
    task.steps.drain(..extra);
  }
  let json = serde_json::to_string(&kept).map_err(|e| e.to_string())?;
  // A crash in the middle of a write leaves the state before it.
  let fresh = file.with_extension("new");
  crate::vault::seal(&fresh, &MAGIC, &json)?;
  std::fs::rename(&fresh, &file).map_err(|e| e.to_string())
}

fn remove(dir: &Path, id: &str) -> Result<(), String> {
  let file = file_in(dir, id).ok_or("bad id")?;
  match std::fs::remove_file(file) {
    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
    _ => Ok(()),
  }
}

/// Whether a task ended too long ago to keep.
pub fn is_old(batch: &Batch, now: u64) -> bool {
  let ended = batch.tasks.iter().filter_map(|task| task.finished_at).max();
  batch.is_finished() && now.saturating_sub(ended.unwrap_or(batch.created_at)) > MAX_AGE_MS
}

/// End what still ran: Donut closed under it.
pub fn cut_off(batch: &mut Batch, indexes: &[usize]) {
  for &index in indexes {
    if let Some(task) = batch.tasks.get_mut(index) {
      if task.status == TaskStatus::Stopped {
        task.error = Some(crate::backend_error(APP_CLOSED));
      }
    }
  }
}

fn over(count: usize, limit: usize) -> usize {
  count.saturating_sub(limit)
}

/// The tasks in `dir`, oldest first, and the files to delete: unreadable, too
/// old, or past the limit.
fn load(dir: &Path, now: u64) -> (Vec<Batch>, Vec<PathBuf>) {
  let mut found: Vec<(Batch, PathBuf)> = Vec::new();
  let mut gone = Vec::new();
  for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
    let path = entry.path();
    let batch = crate::vault::open(&path, &MAGIC)
      .ok()
      .flatten()
      .and_then(|json| serde_json::from_str::<Batch>(&json).ok())
      .filter(|batch| file_in(dir, &batch.id).as_ref() == Some(&path));
    match batch {
      Some(mut batch) => {
        // One that another device runs goes on there.
        if !batch.elsewhere {
          let ended = batch.end_all(now);
          cut_off(&mut batch, &ended);
          if !ended.is_empty() {
            batch.updated_at += 1;
          }
        }
        batch.restored = true;
        found.push((batch, path));
      }
      None => gone.push(path),
    }
  }
  found.sort_by_key(|(batch, _)| batch.created_at);
  let given = |batch: &Batch| batch.given_by.is_some();
  let mut over_given = over(found.iter().filter(|(b, _)| given(b)).count(), MAX_KEPT);
  let mut over_own = over(found.iter().filter(|(b, _)| !given(b)).count(), MAX_OWN);
  let mut kept = Vec::new();
  for (batch, path) in found {
    let left = if given(&batch) {
      &mut over_given
    } else {
      &mut over_own
    };
    if *left > 0 || (given(&batch) && is_old(&batch, now)) {
      *left = left.saturating_sub(1);
      gone.push(path);
    } else {
      kept.push(batch);
    }
  }
  (kept, gone)
}

/// Bring back the tasks from before the restart.
pub fn restore() {
  let (kept, gone) = load(&dir(), now_ms());
  for path in &gone {
    if let Err(e) = std::fs::remove_file(path) {
      log::warn!("Agent task file not removed err=\"{e}\"");
    }
  }
  if kept.is_empty() && gone.is_empty() {
    return;
  }
  log::info!(
    "Agent tasks restored count={} removed={}",
    kept.len(),
    gone.len()
  );
  let mut store = store();
  for batch in &kept {
    let _ = crate::events::emit("agent-batch", super::BatchView::from(batch));
  }
  store.batches.splice(0..0, kept);
}

#[cfg(test)]
mod tests {
  use super::super::batch::{Autonomy, Order};
  use super::super::briefing::Brief;
  use super::super::given::{GivenBy, Via};
  use super::*;

  const DAY_MS: u64 = 86_400_000;

  fn batch(created_at: u64) -> Batch {
    let mut batch = Batch::new(
      uuid::Uuid::new_v4().to_string(),
      Order {
        prompt: "Read the balance".into(),
        start_url: None,
        autonomy: Autonomy::Ask,
        max_credits: None,
        headless: false,
        brief: Brief {
          from_agent: true,
          ..Brief::default()
        },
      },
      vec!["p1".into(), "p2".into()],
      2,
      created_at,
    );
    batch.given_by = Some(GivenBy {
      name: Some("claude-code".into()),
      via: Via::Mcp,
    });
    batch.budget = Some(50);
    batch
  }

  fn ended(created_at: u64) -> Batch {
    let mut batch = batch(created_at);
    for task in &mut batch.tasks {
      task.status = TaskStatus::Done;
      task.finished_at = Some(created_at);
    }
    batch
  }

  #[test]
  fn a_task_comes_back_with_its_results_and_what_ran_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().join("data"));
    let dir = &dir.path().join("given");
    let mut given = batch(1_000);
    given.tasks[0].status = TaskStatus::Done;
    given.tasks[0].finished_at = Some(2_000);
    given.tasks[0].credits_used = 7;
    given.tasks[0].data = Some(serde_json::json!({ "Balance": 12 }));
    given.tasks[1].status = TaskStatus::Running;
    write(dir.as_path(), &given).unwrap();
    let sealed = std::fs::read(file_in(dir.as_path(), &given.id).unwrap()).unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("Balance"));

    let (kept, gone) = load(dir.as_path(), 5_000);
    assert!(gone.is_empty());
    let back = &kept[0];
    assert!(back.restored && back.is_finished());
    assert_eq!(back.given_by, given.given_by);
    assert_eq!(back.budget, Some(50));
    assert_eq!(back.order.prompt, "Read the balance");
    assert_eq!(back.tasks[0].data, given.tasks[0].data);
    assert_eq!(back.tasks[0].credits_used, 7);
    assert_eq!(back.tasks[0].error, None);
    assert_eq!(back.tasks[1].status, TaskStatus::Stopped);
    assert!(back.tasks[1].error.as_deref().unwrap().contains(APP_CLOSED));
  }

  #[test]
  fn old_tasks_extra_ones_and_foreign_files_go() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().join("data"));
    let dir = &dir.path().join("given");
    let now = 100 * DAY_MS;
    let old = ended(now - 15 * DAY_MS);
    write(dir.as_path(), &old).unwrap();
    let recent: Vec<Batch> = (0..3).map(|i| ended(now - 13 * DAY_MS + i)).collect();
    for batch in &recent {
      write(dir.as_path(), batch).unwrap();
    }
    std::fs::write(dir.as_path().join("x.dat"), b"no").unwrap();
    let (kept, gone) = load(dir.as_path(), now);
    let ids: Vec<&String> = kept.iter().map(|b| &b.id).collect();
    assert_eq!(ids, recent.iter().map(|b| &b.id).collect::<Vec<_>>());
    assert_eq!(gone.len(), 2);
  }

  #[test]
  fn a_file_goes_with_its_task_and_going_twice_is_fine() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().join("data"));
    let dir = &dir.path().join("given");
    let given = ended(1);
    write(dir.as_path(), &given).unwrap();
    remove(dir.as_path(), &given.id).unwrap();
    remove(dir.as_path(), &given.id).unwrap();
    assert!(load(dir.as_path(), 1).0.is_empty());
    assert!(remove(dir.as_path(), "../x").is_err());
  }
}
