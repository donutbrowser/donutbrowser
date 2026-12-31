//! Work that nobody waits for: on a thread of its own, behind everything else.

use std::time::Duration;

/// Runs `work` at low priority. `None` when it did not end well.
pub async fn quietly<T: Send + 'static>(
  name: &str,
  work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
  let (done, answer) = tokio::sync::oneshot::channel();
  let started = std::thread::Builder::new()
    .name(name.to_string())
    .spawn(move || {
      step_back();
      let _ = done.send(work());
    });
  if let Err(e) = started {
    log::warn!("Background thread did not start name={name} err=\"{e}\"");
    return None;
  }
  answer.await.ok()
}

/// Threads that read at the same time. More would not be quiet.
const READERS: usize = 4;

/// The answer of `of` for each item, in their order. `quietly` runs this, and
/// the threads it starts are as quiet.
pub fn spread<T: Sync, A: Send>(items: &[T], of: impl Fn(&T) -> A + Sync) -> Vec<A> {
  std::thread::scope(|scope| {
    let running: Vec<_> = items
      .chunks(items.len().div_ceil(READERS).max(1))
      .map(|some| {
        let of = &of;
        scope.spawn(move || {
          step_back();
          some.iter().map(of).collect::<Vec<A>>()
        })
      })
      .collect();
    running
      .into_iter()
      .flat_map(|one| {
        one
          .join()
          .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
      })
      .collect()
  })
}

/// Longer than a launch takes. After that, one that hangs does not hold the
/// work any more.
const PATIENCE: Duration = Duration::from_secs(20);

pub fn wait_while(busy: impl Fn() -> bool) {
  let start = std::time::Instant::now();
  while busy() && start.elapsed() < PATIENCE {
    std::thread::sleep(Duration::from_millis(100));
  }
}

#[cfg(target_os = "macos")]
fn step_back() {
  // SAFETY: it changes only the calling thread.
  unsafe {
    libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
  }
}

#[cfg(target_os = "linux")]
fn step_back() {
  // SAFETY: on Linux the id of a thread names that thread alone.
  unsafe {
    let thread = libc::syscall(libc::SYS_gettid) as libc::id_t;
    libc::setpriority(libc::PRIO_PROCESS, thread, 10);
  }
}

#[cfg(target_os = "windows")]
fn step_back() {
  use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
  };
  // SAFETY: the handle is the calling thread's own and needs no closing.
  unsafe {
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
  }
}
