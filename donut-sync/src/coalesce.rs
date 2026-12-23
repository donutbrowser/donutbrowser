//! Background work that many requests ask for at once, done once.
//!
//! A sync of one profile makes hundreds of requests, and each may ask for the
//! same follow-up. One run after a pause covers every request made in it, and
//! asks made during a run share the next one.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Keys with a run planned or in progress, and whether another was asked for
/// since the last one started.
type Asked = Arc<Mutex<HashMap<String, bool>>>;

pub struct Coalescer {
  pause: Duration,
  asked: Asked,
}

impl Coalescer {
  pub fn new(pause: Duration) -> Self {
    Self {
      pause,
      asked: Asked::default(),
    }
  }

  /// Runs `work` for `key` in the background after the pause, unless a run
  /// that has not started yet already covers it.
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
    let pause = self.pause;
    tokio::spawn(async move {
      loop {
        tokio::time::sleep(pause).await;
        running.start();
        work().await;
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
  async fn a_burst_is_one_run_and_the_key_is_free_after_it() {
    let coalescer = Coalescer::new(PAUSE);
    let runs = Arc::new(AtomicUsize::new(0));
    for round in 1..=2 {
      for _ in 0..500 {
        coalescer.ask("a", count(&runs));
      }
      tokio::time::sleep(PAUSE / 2).await;
      assert_eq!(runs.load(Ordering::SeqCst), round - 1);
      tokio::time::sleep(PAUSE * 5).await;
      assert_eq!(runs.load(Ordering::SeqCst), round);
    }
  }

  #[tokio::test(start_paused = true)]
  async fn an_ask_during_a_run_gets_the_next_one() {
    let coalescer = Coalescer::new(PAUSE);
    let runs = Arc::new(AtomicUsize::new(0));
    let slow = {
      let runs = runs.clone();
      move || {
        let runs = runs.clone();
        async move {
          runs.fetch_add(1, Ordering::SeqCst);
          tokio::time::sleep(PAUSE).await;
        }
      }
    };
    coalescer.ask("a", slow.clone());
    tokio::time::sleep(PAUSE * 3 / 2).await;
    coalescer.ask("a", slow);
    coalescer.ask("b", count(&runs));
    tokio::time::sleep(PAUSE * 5).await;
    assert_eq!(runs.load(Ordering::SeqCst), 3);
  }
}
