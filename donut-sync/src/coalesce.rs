//! Background work that many requests ask for at once, done once.
//!
//! A sync of one profile makes hundreds of requests, and each may ask for the
//! same follow-up: a usage count, a change marker. One run at a time per key
//! covers every request that came before it started, and asks made during a
//! run or its pause share the next one.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// When the first ask of a key runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum First {
  /// At once; asks that follow wait for the pause to end.
  Now,
  /// After the pause, with every ask made in it.
  AfterPause,
}

/// Keys with a run in progress, and whether another was asked for since.
type Asked = Arc<Mutex<HashMap<String, bool>>>;

pub struct Coalescer {
  first: First,
  pause: Duration,
  asked: Asked,
}

impl Coalescer {
  pub fn new(first: First, pause: Duration) -> Self {
    Self {
      first,
      pause,
      asked: Asked::default(),
    }
  }

  /// Runs `work` for `key` in the background, unless a run that has not
  /// started yet already covers it.
  pub fn ask<F, Fut>(&self, key: &str, work: F)
  where
    F: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
  {
    {
      let mut asked = self.asked.lock().unwrap();
      if let Some(again) = asked.get_mut(key) {
        *again = true;
        return;
      }
      asked.insert(key.to_string(), false);
    }
    let running = Running {
      asked: self.asked.clone(),
      key: key.to_string(),
    };
    let (first, pause) = (self.first, self.pause);
    tokio::spawn(async move {
      if first == First::AfterPause {
        tokio::time::sleep(pause).await;
      }
      loop {
        running.start();
        work().await;
        tokio::time::sleep(pause).await;
        if running.done() {
          return;
        }
      }
    });
  }
}

/// A key's run; dropping it, also when the work panics, frees the key.
struct Running {
  asked: Asked,
  key: String,
}

impl Running {
  fn start(&self) {
    self.asked.lock().unwrap().insert(self.key.clone(), false);
  }

  /// Whether nobody asked since the last start. The key is freed under the
  /// same lock, so an ask made after this starts a new run.
  fn done(&self) -> bool {
    let mut asked = self.asked.lock().unwrap();
    let done = asked.get(&self.key) != Some(&true);
    if done {
      asked.remove(&self.key);
    }
    done
  }
}

impl Drop for Running {
  fn drop(&mut self) {
    if std::thread::panicking()
      && let Ok(mut asked) = self.asked.lock()
    {
      asked.remove(&self.key);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::atomic::{AtomicUsize, Ordering};

  const PAUSE: Duration = Duration::from_secs(1);

  fn count(runs: &Arc<AtomicUsize>) -> impl Fn() -> std::future::Ready<()> + Send + 'static {
    let runs = runs.clone();
    move || {
      runs.fetch_add(1, Ordering::SeqCst);
      std::future::ready(())
    }
  }

  #[tokio::test(start_paused = true)]
  async fn a_burst_runs_once_now_and_once_after() {
    let coalescer = Coalescer::new(First::Now, PAUSE);
    let runs = Arc::new(AtomicUsize::new(0));
    coalescer.ask("a", count(&runs));
    tokio::time::sleep(PAUSE / 10).await;
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    for _ in 0..500 {
      coalescer.ask("a", count(&runs));
    }
    tokio::time::sleep(PAUSE * 5).await;
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    // The key is free again.
    coalescer.ask("a", count(&runs));
    tokio::time::sleep(PAUSE * 5).await;
    assert_eq!(runs.load(Ordering::SeqCst), 3);
  }

  #[tokio::test(start_paused = true)]
  async fn a_burst_before_a_delayed_run_is_one_run() {
    let coalescer = Coalescer::new(First::AfterPause, PAUSE);
    let runs = Arc::new(AtomicUsize::new(0));
    for _ in 0..500 {
      coalescer.ask("a", count(&runs));
    }
    tokio::time::sleep(PAUSE / 2).await;
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    tokio::time::sleep(PAUSE * 5).await;
    assert_eq!(runs.load(Ordering::SeqCst), 1);
  }

  #[tokio::test(start_paused = true)]
  async fn keys_do_not_wait_for_each_other() {
    let coalescer = Coalescer::new(First::Now, PAUSE);
    let runs = Arc::new(AtomicUsize::new(0));
    coalescer.ask("a", count(&runs));
    coalescer.ask("b", count(&runs));
    tokio::time::sleep(PAUSE / 10).await;
    assert_eq!(runs.load(Ordering::SeqCst), 2);
  }
}
