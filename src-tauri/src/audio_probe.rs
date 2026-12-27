//! Whether the audio output answers, asked in a process of its own.
//!
//! WebKitGTK opens the audio device on the page's main thread and waits for the
//! audio server there. One that accepts the connection and never answers, as
//! on a desktop without a service manager to keep it running, would freeze the
//! whole window on the first interface sound. So on Linux a child process
//! opens the same output first, and the page stays silent unless it is quick.

#[cfg(target_os = "linux")]
pub(crate) const ARG: &str = "--probe-audio";

/// Whether the page may open the audio output.
#[tauri::command]
pub async fn audio_output_answers() -> bool {
  #[cfg(target_os = "linux")]
  return linux::answers().await;
  #[cfg(not(target_os = "linux"))]
  true
}

#[cfg(target_os = "linux")]
pub(crate) use linux::run as run_probe;

#[cfg(target_os = "linux")]
mod linux {
  use super::ARG;
  use crate::log_streak::Streak;
  use std::ffi::{c_char, c_int, c_void, CStr};
  use std::process::Stdio;
  use std::time::{Duration, Instant};

  /// The page waits as long as the output takes to open, so a slow one is
  /// refused like one that never answers.
  const OPEN_LIMIT: Duration = Duration::from_millis(500);
  /// Covers loading GStreamer from a slow disk too.
  const PROBE_LIMIT: Duration = Duration::from_secs(5);

  static PROBE: Streak = Streak::new(module_path!(), "Audio output check");

  pub(super) async fn answers() -> bool {
    let started = Instant::now();
    let outcome = match std::env::current_exe() {
      Ok(exe) => {
        let mut command = tokio::process::Command::new(exe);
        command.arg(ARG);
        succeeds_within(command, PROBE_LIMIT).await
      }
      Err(e) => Err(e.to_string()),
    };
    match outcome {
      Ok(()) => {
        PROBE.succeeded();
        log::debug!(
          "Audio output answers elapsed_ms={}",
          started.elapsed().as_millis()
        );
        true
      }
      Err(e) => {
        PROBE.failed(format!("{e}, interface sounds stay off"));
        false
      }
    }
  }

  /// Run `command` to a successful exit, or kill it at `limit`.
  async fn succeeds_within(
    mut command: tokio::process::Command,
    limit: Duration,
  ) -> Result<(), String> {
    let mut child = command
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .kill_on_drop(true)
      .spawn()
      .map_err(|e| e.to_string())?;
    match tokio::time::timeout(limit, child.wait()).await {
      Ok(Ok(status)) if status.success() => Ok(()),
      Ok(Ok(status)) => Err(format!("the output did not open: {status}")),
      Ok(Err(e)) => Err(e.to_string()),
      Err(_) => Err(format!("no answer in {} s", limit.as_secs())),
    }
  }

  /// The child's side: play a moment of silence and report through the exit
  /// code.
  pub(crate) fn run() -> i32 {
    // SAFETY: nothing else runs in this process, and the signatures in `play`
    // are the ones GStreamer 1.x has kept stable.
    match unsafe { play_silence() } {
      Some(took) if took <= OPEN_LIMIT => 0,
      Some(_) => 2,
      None => 1,
    }
  }

  /// How long the output took to start, `None` when it did not. GStreamer is
  /// loaded by name: WebKitGTK already depends on it.
  unsafe fn play_silence() -> Option<Duration> {
    type Init = unsafe extern "C" fn(*mut c_int, *mut c_void, *mut c_void) -> c_int;
    type ParseLaunch = unsafe extern "C" fn(*const c_char, *mut c_void) -> *mut c_void;
    type SetState = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type GetState = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int, u64) -> c_int;
    const PLAYING: c_int = 4;
    const SUCCESS: c_int = 1;

    let library = libc::dlopen(c"libgstreamer-1.0.so.0".as_ptr(), libc::RTLD_NOW);
    if library.is_null() {
      return None;
    }
    let symbol = |name: &CStr| {
      let found = libc::dlsym(library, name.as_ptr());
      (!found.is_null()).then_some(found)
    };
    let init: Init = std::mem::transmute(symbol(c"gst_init_check")?);
    let parse_launch: ParseLaunch = std::mem::transmute(symbol(c"gst_parse_launch")?);
    let set_state: SetState = std::mem::transmute(symbol(c"gst_element_set_state")?);
    let get_state: GetState = std::mem::transmute(symbol(c"gst_element_get_state")?);

    let null = std::ptr::null_mut();
    if init(std::ptr::null_mut(), null, null) == 0 {
      return None;
    }
    let pipeline = parse_launch(
      c"audiotestsrc wave=silence num-buffers=5 ! autoaudiosink".as_ptr(),
      null,
    );
    if pipeline.is_null() {
      return None;
    }
    let started = Instant::now();
    set_state(pipeline, PLAYING);
    let reached = get_state(
      pipeline,
      std::ptr::null_mut(),
      std::ptr::null_mut(),
      PROBE_LIMIT.as_nanos() as u64,
    );
    (reached == SUCCESS).then(|| started.elapsed())
  }

  #[cfg(test)]
  mod tests {
    use super::*;

    fn sh(script: &str) -> tokio::process::Command {
      let mut command = tokio::process::Command::new("sh");
      command.args(["-c", script]);
      command
    }

    #[tokio::test]
    async fn an_output_that_never_answers_is_refused_in_time() {
      let started = Instant::now();
      let limit = Duration::from_millis(200);
      assert!(succeeds_within(sh("exec sleep 30"), limit).await.is_err());
      assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn only_a_clean_exit_counts_as_an_answer() {
      let limit = Duration::from_secs(10);
      assert!(succeeds_within(sh("exit 0"), limit).await.is_ok());
      assert!(succeeds_within(sh("exit 2"), limit).await.is_err());
    }
  }
}
