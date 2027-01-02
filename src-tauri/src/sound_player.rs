//! Interface sounds on Linux, each played by a process of its own.
//!
//! WebKitGTK opens and closes its audio output on the page's main thread and
//! waits there without a limit. A sound system that hangs for a while would
//! freeze the whole window at each click. So on Linux the page only computes
//! the samples, and a child process plays them or is stopped.

#[cfg(target_os = "linux")]
pub(crate) const ARG: &str = "--play-sound";

/// Play 16-bit stereo samples at 48 kHz, and answer whether they were heard.
/// Only the page on Linux asks: the others play by themselves.
#[tauri::command]
pub async fn play_interface_sound(request: tauri::ipc::Request<'_>) -> Result<bool, String> {
  #[cfg(target_os = "linux")]
  return Ok(linux::play(linux::samples_of(request.body())).await);
  #[cfg(not(target_os = "linux"))]
  {
    let _ = request;
    Ok(false)
  }
}

#[cfg(target_os = "linux")]
pub(crate) use linux::run as run_player;

#[cfg(target_os = "linux")]
mod linux {
  use super::ARG;
  use crate::log_streak::Streak;
  use std::ffi::{c_char, c_int, c_void, CStr};
  use std::process::Stdio;
  use std::sync::Mutex;
  use std::time::{Duration, Instant};
  use tauri::ipc::InvokeBody;
  use tokio::io::AsyncWriteExt;

  /// A sound that starts later than this no longer belongs to its click.
  const OPEN_LIMIT: Duration = Duration::from_millis(500);
  /// Covers loading GStreamer from a slow disk and the longest sound.
  const PLAY_LIMIT: Duration = Duration::from_secs(5);
  /// How long the sounds stay off after the sound system did not answer.
  const RETRY_AFTER: Duration = Duration::from_secs(60);
  const MOST_AT_ONCE: usize = 3;
  /// Three seconds of samples.
  const MOST_BYTES: usize = 3 * 48_000 * 4;

  static PLAYER: Streak = Streak::new(module_path!(), "Interface sound");
  static TURNS: Mutex<Turns> = Mutex::new(Turns {
    playing: 0,
    off_since: None,
  });

  /// Who may play now.
  struct Turns {
    playing: usize,
    off_since: Option<Instant>,
  }

  impl Turns {
    fn take(&mut self, now: Instant) -> bool {
      let off = self
        .off_since
        .is_some_and(|since| now.duration_since(since) < RETRY_AFTER);
      if off || self.playing >= MOST_AT_ONCE {
        return false;
      }
      self.playing += 1;
      true
    }

    fn give_back(&mut self, heard: bool, now: Instant) {
      self.playing = self.playing.saturating_sub(1);
      self.off_since = (!heard).then_some(now);
    }
  }

  fn turns() -> std::sync::MutexGuard<'static, Turns> {
    TURNS.lock().unwrap_or_else(|e| e.into_inner())
  }

  /// The samples of a request. A webview without binary requests sends them
  /// as a list of numbers.
  pub(super) fn samples_of(body: &InvokeBody) -> Vec<u8> {
    match body {
      InvokeBody::Raw(bytes) => bytes.clone(),
      InvokeBody::Json(value) => value
        .as_array()
        .map(|bytes| {
          bytes
            .iter()
            .filter_map(|byte| byte.as_u64().and_then(|byte| u8::try_from(byte).ok()))
            .collect()
        })
        .unwrap_or_default(),
    }
  }

  pub(super) async fn play(samples: Vec<u8>) -> bool {
    if samples.is_empty() || samples.len() > MOST_BYTES || !turns().take(Instant::now()) {
      return false;
    }
    let outcome = match std::env::current_exe() {
      Ok(exe) => {
        let mut command = tokio::process::Command::new(exe);
        command.arg(ARG);
        feed(command, &samples, PLAY_LIMIT).await
      }
      Err(e) => Err(e.to_string()),
    };
    turns().give_back(outcome.is_ok(), Instant::now());
    match outcome {
      Ok(()) => {
        PLAYER.succeeded();
        true
      }
      Err(e) => {
        PLAYER.failed(format!(
          "{e}, interface sounds stay off for {} s",
          RETRY_AFTER.as_secs()
        ));
        false
      }
    }
  }

  /// Run `command` with `input` to a successful exit, or kill it at `limit`.
  async fn feed(
    mut command: tokio::process::Command,
    input: &[u8],
    limit: Duration,
  ) -> Result<(), String> {
    let mut child = command
      .stdin(Stdio::piped())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .kill_on_drop(true)
      .spawn()
      .map_err(|e| e.to_string())?;
    let stdin = child.stdin.take();
    let played = async {
      if let Some(mut stdin) = stdin {
        // A child that stopped early says why with its exit status.
        let _ = stdin.write_all(input).await;
      }
      child.wait().await
    };
    match tokio::time::timeout(limit, played).await {
      Ok(Ok(status)) if status.success() => Ok(()),
      Ok(Ok(status)) if status.code() == Some(TOO_SLOW) => Err(format!(
        "the sound system did not answer in {} ms",
        OPEN_LIMIT.as_millis()
      )),
      Ok(Ok(status)) => Err(format!("the sound did not play: {status}")),
      Ok(Err(e)) => Err(e.to_string()),
      Err(_) => Err(format!("no answer in {} s", limit.as_secs())),
    }
  }

  const FAILED: c_int = 1;
  const TOO_SLOW: c_int = 2;

  /// The child's side: play what comes on the standard input, and report
  /// through the exit code.
  pub(crate) fn run() -> i32 {
    // SAFETY: only the timer below runs beside this, and the signatures in
    // `play_input` are the ones GStreamer 1.x has kept stable.
    match unsafe { play_input() } {
      Some(()) => 0,
      None => FAILED,
    }
  }

  /// Any step of GStreamer can hang in the sound system, so a timer ends the
  /// whole process when the sound has not started in time.
  fn exit_unless(started: std::sync::mpsc::Receiver<()>) {
    std::thread::spawn(move || {
      if started.recv_timeout(OPEN_LIMIT).is_err() {
        // SAFETY: ends this process at once, without waiting for GStreamer.
        unsafe { libc::_exit(TOO_SLOW) }
      }
    });
  }

  /// GStreamer is loaded by name: WebKitGTK already depends on it.
  unsafe fn play_input() -> Option<()> {
    type Init = unsafe extern "C" fn(*mut c_int, *mut c_void, *mut c_void) -> c_int;
    type ParseLaunch = unsafe extern "C" fn(*const c_char, *mut c_void) -> *mut c_void;
    type SetState = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type GetState = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int, u64) -> c_int;
    type GetBus = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type NextMessage = unsafe extern "C" fn(*mut c_void, u64, c_int) -> *mut c_void;
    const PLAYING: c_int = 4;
    const SUCCESS: c_int = 1;
    const END_OR_ERROR: c_int = 1 | 1 << 1;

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
    let get_bus: GetBus = std::mem::transmute(symbol(c"gst_element_get_bus")?);
    let next_message: NextMessage = std::mem::transmute(symbol(c"gst_bus_timed_pop_filtered")?);

    let null = std::ptr::null_mut();
    if init(std::ptr::null_mut(), null, null) == 0 {
      return None;
    }
    let pipeline = parse_launch(
      c"fdsrc fd=0 ! rawaudioparse format=pcm pcm-format=s16le sample-rate=48000 num-channels=2 ! audioconvert ! audioresample ! autoaudiosink"
        .as_ptr(),
      null,
    );
    if pipeline.is_null() {
      return None;
    }
    let bus = get_bus(pipeline);
    let (started, has_started) = std::sync::mpsc::channel();
    exit_unless(has_started);
    set_state(pipeline, PLAYING);
    let limit = PLAY_LIMIT.as_nanos() as u64;
    if get_state(pipeline, std::ptr::null_mut(), std::ptr::null_mut(), limit) != SUCCESS {
      return None;
    }
    started.send(()).ok()?;
    (!next_message(bus, limit, END_OR_ERROR).is_null()).then_some(())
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
    async fn a_player_that_hangs_is_stopped_in_time() {
      let started = Instant::now();
      let limit = Duration::from_millis(200);
      // More than a pipe holds, which the child never reads.
      let samples = vec![0; MOST_BYTES];
      assert!(feed(sh("exec sleep 30"), &samples, limit).await.is_err());
      assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn the_player_gets_all_samples_and_its_exit_code_counts() {
      let limit = Duration::from_secs(10);
      let count = "test \"$(wc -c)\" -eq 200000";
      assert!(feed(sh(count), &[7; 200_000], limit).await.is_ok());
      let slow = feed(sh("exit 2"), &[7; 200_000], limit).await.unwrap_err();
      assert!(slow.contains("did not answer"), "{slow}");
      assert!(feed(sh("exit 1"), &[7; 4], limit).await.is_err());
    }

    #[test]
    fn a_failure_keeps_the_sounds_off_for_a_while() {
      let mut turns = Turns {
        playing: 0,
        off_since: None,
      };
      let now = Instant::now();
      for _ in 0..MOST_AT_ONCE {
        assert!(turns.take(now));
      }
      assert!(!turns.take(now), "only a few at once");
      turns.give_back(true, now);
      assert!(turns.take(now));
      turns.give_back(false, now);
      assert!(!turns.take(now + RETRY_AFTER - Duration::from_millis(1)));
      assert!(turns.take(now + RETRY_AFTER));
    }

    #[test]
    fn samples_come_as_bytes_or_as_numbers() {
      assert_eq!(samples_of(&InvokeBody::Raw(vec![1, 255])), vec![1, 255]);
      assert_eq!(
        samples_of(&InvokeBody::Json(serde_json::json!([1, 255, 256, "x"]))),
        vec![1, 255]
      );
      assert!(samples_of(&InvokeBody::Json(serde_json::json!({}))).is_empty());
    }
  }
}
