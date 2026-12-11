//! What a browser process wrote to its error output, kept as codes only: the
//! common Chromium and system failures (no sandbox, no display, a missing
//! library), and how many error and fatal lines it wrote. No line of the
//! output is kept or logged, so a log people post publicly says why a browser
//! quit without quoting it.

use std::collections::BTreeSet;
use std::fmt;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regex_lite::Regex;
use std::sync::LazyLock;
use tokio::io::AsyncReadExt;

/// Text a line must contain, and the code it is reported as.
const SIGNATURES: &[(&str, &str)] = &[
  ("No usable sandbox", "sandbox"),
  ("Failed to move to new namespace", "sandbox"),
  ("setuid sandbox", "sandbox"),
  ("Missing X server or $DISPLAY", "no_display"),
  ("cannot open display", "no_display"),
  ("Unable to open X display", "no_display"),
  ("Failed to connect to Wayland display", "no_display"),
  ("error while loading shared libraries", "missing_library"),
  ("Library not loaded", "missing_library"),
  ("appears to be in use by another", "profile_in_use"),
  ("GPU process isn't usable", "gpu"),
  ("GPU process exited unexpectedly", "gpu"),
  ("No space left on device", "disk_full"),
  ("Read-only file system", "read_only_disk"),
  ("Cannot allocate memory", "out_of_memory"),
  ("Out of memory", "out_of_memory"),
  ("Permission denied", "permission_denied"),
  ("Check failed", "check_failed"),
];

/// Chromium's line prefix, `[pid:tid:MMDD/HHMMSS.mmm:LEVEL:`.
static LEVEL_RE: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"^\[\d+:\d+:\d{4}/\d{6}\.\d+:([A-Z]+):").expect("valid level regex")
});

/// The name of a shared library the dynamic loader could not open.
static LIBRARY_RE: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"libraries: ([A-Za-z0-9_.+-]{1,64}\.so[0-9.]*)").expect("valid library regex")
});

/// Longest line read; the rest of a longer one is skipped.
const MAX_LINE_BYTES: usize = 4096;
/// How long to wait for the last output of a browser that has exited.
pub const EXIT_OUTPUT_WAIT: Duration = Duration::from_millis(300);

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
  causes: BTreeSet<&'static str>,
  library: Option<String>,
  errors: u32,
  fatal: u32,
  lines: u32,
}

impl Summary {
  fn note(&mut self, line: &str) {
    let line = line.trim();
    if line.is_empty() {
      return;
    }
    self.lines = self.lines.saturating_add(1);
    match LEVEL_RE.captures(line).as_ref().map(|caps| &caps[1]) {
      Some("ERROR") => self.errors = self.errors.saturating_add(1),
      Some("FATAL") => self.fatal = self.fatal.saturating_add(1),
      _ => {}
    }
    for (text, cause) in SIGNATURES {
      if line.contains(text) {
        self.causes.insert(cause);
      }
    }
    if self.library.is_none() {
      self.library = LIBRARY_RE.captures(line).map(|caps| caps[1].to_string());
    }
  }
}

/// `output=none`, or `output=<codes> errors=N fatal=N [library=<name>]`.
impl fmt::Display for Summary {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if self.lines == 0 {
      return f.write_str("output=none");
    }
    let causes: Vec<&str> = self.causes.iter().copied().collect();
    write!(
      f,
      "output={} errors={} fatal={}",
      if causes.is_empty() {
        "unknown".to_string()
      } else {
        causes.join(",")
      },
      self.errors,
      self.fatal
    )?;
    if let Some(library) = &self.library {
      write!(f, " library={library}")?;
    }
    Ok(())
  }
}

/// The error output of one browser process, read for its whole life so the
/// pipe never fills.
#[derive(Clone)]
pub struct BrowserOutput {
  summary: Arc<Mutex<Summary>>,
  ended: tokio::sync::watch::Sender<bool>,
}

impl BrowserOutput {
  fn new() -> Self {
    Self {
      summary: Arc::default(),
      ended: tokio::sync::watch::Sender::new(false),
    }
  }

  /// The output of a process that wrote none.
  pub fn none() -> Self {
    let output = Self::new();
    output.ended.send_replace(true);
    output
  }

  /// Start reading the error output of `child`, spawned with it piped. A
  /// child without a piped error output has none to read.
  pub fn watch(child: &mut tokio::process::Child) -> Self {
    let Some(mut stderr) = child.stderr.take() else {
      return Self::none();
    };
    let output = Self::new();
    let reader = output.clone();
    tauri::async_runtime::spawn(async move {
      let mut chunk = [0u8; 8192];
      let mut line = Vec::new();
      while let Ok(read) = stderr.read(&mut chunk).await {
        if read == 0 {
          break;
        }
        for &byte in &chunk[..read] {
          if byte == b'\n' {
            reader.note(&line);
            line.clear();
          } else if line.len() < MAX_LINE_BYTES {
            line.push(byte);
          }
        }
      }
      reader.note(&line);
      reader.ended.send_replace(true);
    });
    output
  }

  fn note(&self, line: &[u8]) {
    let mut summary = self.summary.lock().unwrap_or_else(|e| e.into_inner());
    summary.note(&String::from_utf8_lossy(line));
  }

  /// Wait up to `wait` for the output to end, then what it said.
  pub async fn settle(&self, wait: Duration) -> Summary {
    let mut ended = self.ended.subscribe();
    let _ = tokio::time::timeout(wait, ended.wait_for(|ended| *ended)).await;
    self.summary()
  }

  pub fn summary(&self) -> Summary {
    self
      .summary
      .lock()
      .unwrap_or_else(|e| e.into_inner())
      .clone()
  }
}

/// Whether a process ended the way a crash ends it: a fault signal, or a
/// Windows exception code. A normal quit or a termination request is not.
pub fn crashed(status: &ExitStatus) -> bool {
  #[cfg(unix)]
  {
    use std::os::unix::process::ExitStatusExt;
    status.signal().is_some_and(|signal| {
      [
        libc::SIGSEGV,
        libc::SIGBUS,
        libc::SIGILL,
        libc::SIGFPE,
        libc::SIGABRT,
        libc::SIGTRAP,
      ]
      .contains(&signal)
    })
  }
  #[cfg(windows)]
  {
    status
      .code()
      .is_some_and(|code| (code as u32) >= 0xC000_0000 || code as u32 == 0x8000_0003)
  }
  #[cfg(not(any(unix, windows)))]
  {
    let _ = status;
    false
  }
}

/// Wait for a launched browser to end, and log it when it crashed.
pub fn report_crash(mut child: tokio::process::Child, output: BrowserOutput, profile: uuid::Uuid) {
  let started = Instant::now();
  let pid = child.id().unwrap_or_default();
  tauri::async_runtime::spawn(async move {
    let Ok(status) = child.wait().await else {
      return;
    };
    if crashed(&status) {
      let summary = output.settle(EXIT_OUTPUT_WAIT).await;
      log::warn!(
        "Browser crashed profile={profile} pid={pid} status=\"{status}\" uptime_s={} {summary}",
        started.elapsed().as_secs()
      );
    }
  });
}

#[cfg(test)]
mod tests {
  use super::*;

  fn summary_of(lines: &[&str]) -> Summary {
    let mut summary = Summary::default();
    for line in lines {
      summary.note(line);
    }
    summary
  }

  #[test]
  fn known_failures_become_codes_and_nothing_else_is_kept() {
    let summary = summary_of(&[
      "[123:456:1209/101112.131:ERROR:some_file.cc(42)] secret-looking detail /home/alice",
      "[123:123:1209/101112.140:FATAL:zygote_host_impl_linux.cc(128)] No usable sandbox! Update your kernel.",
      "/opt/app/browser: error while loading shared libraries: libnss3.so: cannot open shared object file",
      "",
    ]);
    let shown = summary.to_string();
    assert_eq!(
      shown,
      "output=missing_library,sandbox errors=1 fatal=1 library=libnss3.so"
    );
    assert!(!shown.contains("alice") && !shown.contains("some_file"));
  }

  #[test]
  fn output_without_a_known_failure_is_counted_only() {
    assert_eq!(summary_of(&[]).to_string(), "output=none");
    assert_eq!(
      summary_of(&["[1:2:1209/101112.131:ERROR:x.cc(1)] something new"]).to_string(),
      "output=unknown errors=1 fatal=0"
    );
  }

  #[test]
  fn a_library_name_is_kept_only_when_it_is_plain() {
    let summary = summary_of(&["x: error while loading shared libraries: lib$(evil).so: cannot"]);
    assert_eq!(summary.library, None);
  }

  #[cfg(unix)]
  #[test]
  fn only_fault_signals_are_crashes() {
    use std::os::unix::process::ExitStatusExt;
    assert!(crashed(&ExitStatus::from_raw(libc::SIGSEGV)));
    assert!(crashed(&ExitStatus::from_raw(libc::SIGABRT)));
    assert!(!crashed(&ExitStatus::from_raw(libc::SIGTERM)));
    assert!(!crashed(&ExitStatus::from_raw(libc::SIGKILL)));
    assert!(!crashed(&ExitStatus::from_raw(0)));
    assert!(!crashed(&ExitStatus::from_raw(21 << 8)));
  }

  #[cfg(windows)]
  #[test]
  fn only_exception_codes_are_crashes() {
    use std::os::windows::process::ExitStatusExt;
    assert!(crashed(&ExitStatus::from_raw(0xC000_0005)));
    assert!(crashed(&ExitStatus::from_raw(0x8000_0003)));
    assert!(!crashed(&ExitStatus::from_raw(0)));
    assert!(!crashed(&ExitStatus::from_raw(1)));
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn the_output_of_a_process_is_read_to_its_end() {
    let mut child = tokio::process::Command::new("sh")
      .arg("-c")
      .arg("echo 'Missing X server or $DISPLAY' >&2; exit 1")
      .stdin(std::process::Stdio::null())
      .stdout(std::process::Stdio::null())
      .stderr(std::process::Stdio::piped())
      .spawn()
      .unwrap();
    let output = BrowserOutput::watch(&mut child);
    let _ = child.wait().await;
    let summary = output.settle(Duration::from_secs(5)).await;
    assert_eq!(summary.to_string(), "output=no_display errors=0 fatal=0");
  }

  #[tokio::test]
  async fn a_process_without_piped_output_has_none() {
    #[cfg(unix)]
    let mut command = tokio::process::Command::new("true");
    #[cfg(windows)]
    let mut command = {
      let mut command = tokio::process::Command::new("cmd");
      command.args(["/C", "exit 0"]);
      command
    };
    let mut child = command.stderr(std::process::Stdio::null()).spawn().unwrap();
    let output = BrowserOutput::watch(&mut child);
    let _ = child.wait().await;
    assert_eq!(
      output.settle(Duration::from_secs(5)).await.to_string(),
      "output=none"
    );
  }
}
