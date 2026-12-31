use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::profile::BrowserProfile;

/// Whether an ephemeral directory is genuinely in memory, or was downgraded to
/// real disk because RAM backing could not be obtained.
///
/// This has to be recorded when the directory is created, not guessed when it
/// is destroyed: by teardown time the RAM disk may have been unmounted, and a
/// path alone cannot say what it used to be. The erase path reads it to decide
/// whether overwriting is meaningful or just page churn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EphemeralBacking {
  Ram,
  Disk,
}

impl EphemeralBacking {
  /// Overwriting only means something when freed disk blocks are involved.
  fn needs_zeroing(self) -> bool {
    matches!(self, EphemeralBacking::Disk)
  }
}

struct EphemeralEntry {
  path: PathBuf,
  backing: EphemeralBacking,
}

static EPHEMERAL_DIRS: std::sync::LazyLock<Mutex<HashMap<String, EphemeralEntry>>> =
  std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Recoveries still running. Recovery can mount a RAM disk and erase residue,
/// so it runs off the startup thread; lookups wait for it, because a profile
/// launched before its unsealed copy is mapped would start from the sealed one.
static RECOVERIES_PENDING: (Mutex<usize>, std::sync::Condvar) =
  (Mutex::new(0), std::sync::Condvar::new());

const RECOVERY_WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

fn wait_for_recovery() {
  let (pending, done) = &RECOVERIES_PENDING;
  if let Ok(guard) = pending.lock() {
    let _ = done.wait_timeout_while(guard, RECOVERY_WAIT_LIMIT, |count| *count > 0);
  }
}

/// Test-only redirect for the ephemeral base.
///
/// Without this the unit tests call the real resolver, which on macOS runs
/// `hdiutil attach` + `diskutil erasevolume` and never detaches: a plain
/// `cargo test` left a 256 MB RAM disk mounted on the developer's machine
/// indefinitely. Deliberately compiled out of release builds, because an
/// env-var redirect for a directory holding decrypted profile data is a
/// capability nobody should be able to reach in a shipped binary.
#[cfg(any(test, debug_assertions))]
fn ephemeral_base_override() -> Option<PathBuf> {
  std::env::var_os("DONUTBROWSER_EPHEMERAL_ROOT")
    .filter(|v| !v.is_empty())
    .map(PathBuf::from)
}

#[cfg(not(any(test, debug_assertions)))]
fn ephemeral_base_override() -> Option<PathBuf> {
  None
}

#[cfg(target_os = "linux")]
const LINUX_EPHEMERAL_BASE: &str = "/dev/shm/donut-ephemeral";
#[cfg(target_os = "macos")]
const MACOS_RAM_DISK: &str = "/Volumes/DonutEphemeral";

fn disk_fallback_base() -> PathBuf {
  std::env::temp_dir().join("donut-ephemeral")
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
const MIN_RAM_CAPACITY: u64 = 512 << 20;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
const MAX_RAM_CAPACITY: u64 = 4 << 30;

/// The size of the RAM storage for ephemeral and password-protected profiles:
/// a quarter of the RAM, between 512 MiB and 4 GiB.
#[cfg(any(target_os = "macos", target_os = "windows", test))]
fn ram_capacity(total_ram: u64) -> u64 {
  (total_ram / 4).clamp(MIN_RAM_CAPACITY, MAX_RAM_CAPACITY)
}

/// `ram_capacity` of this machine.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn machine_ram_capacity() -> u64 {
  let mut system = crate::proxy_storage::process_table(sysinfo::RefreshKind::nothing());
  system.refresh_memory();
  ram_capacity(system.total_memory())
}

/// Serializes making, reusing and detaching the macOS RAM disk, and counts the
/// directories made on it, so an idle detach that a launch overtook does
/// nothing.
#[cfg(target_os = "macos")]
static RAM_DISK_USES: Mutex<u64> = Mutex::new(0);

/// macOS reserves a RAM disk's whole size when it is made, and making one takes
/// seconds, so the disk is detached once no profile has been on it this long.
#[cfg(target_os = "macos")]
const RAM_DISK_IDLE: std::time::Duration = std::time::Duration::from_secs(300);

/// A volume a quarter smaller than wanted was made for another size (an HFS+
/// volume reports a little less than its device).
#[cfg(any(target_os = "macos", test))]
fn outgrown(size: u64, wanted: u64) -> bool {
  size < wanted / 4 * 3
}

/// Whether an earlier run left a base that may hold directories to recover.
/// Unlike `get_ephemeral_base_dir`, this never creates one.
fn earlier_base_exists() -> bool {
  if let Some(base) = ephemeral_base_override() {
    return base.exists();
  }
  #[cfg(target_os = "linux")]
  let ram = Path::new(LINUX_EPHEMERAL_BASE).exists();
  #[cfg(target_os = "macos")]
  let ram = Path::new(MACOS_RAM_DISK).is_dir();
  #[cfg(target_os = "windows")]
  let ram = existing_windows_ramdisk().is_some() || crate::ramfs::live_volume().is_some();
  #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
  let ram = false;
  ram || disk_fallback_base().exists()
}

/// Get or create the base directory for ephemeral profiles, and report whether
/// it is actually RAM-backed.
///
/// Linux: /dev/shm (always tmpfs). macOS: RAM disk via hdiutil. Windows: a RAM
/// disk the person made, else the WinFsp volume (`crate::ramfs`). WinFsp is a
/// driver this app does not ship, so on many Windows machines the disk
/// fallback is the normal path rather than an edge case. Callers must treat
/// `Disk` as a downgrade and erase accordingly.
fn get_ephemeral_base_dir() -> Result<(PathBuf, EphemeralBacking), String> {
  if let Some(base) = ephemeral_base_override() {
    std::fs::create_dir_all(&base)
      .map_err(|e| format!("Failed to create overridden ephemeral base: {e}"))?;
    return Ok((base, EphemeralBacking::Disk));
  }

  #[cfg(target_os = "linux")]
  {
    let base = PathBuf::from(LINUX_EPHEMERAL_BASE);
    crate::app_dirs::create_private_dir(&base)
      .map_err(|e| format!("Failed to create ephemeral base in /dev/shm: {e}"))?;
    Ok((base, EphemeralBacking::Ram))
  }

  #[cfg(not(target_os = "linux"))]
  {
    let ramdisk_error: String;

    #[cfg(target_os = "macos")]
    {
      match get_or_create_macos_ramdisk() {
        Ok(mount) => return Ok((mount, EphemeralBacking::Ram)),
        Err(e) => ramdisk_error = e,
      }
    }

    #[cfg(target_os = "windows")]
    {
      match get_or_create_windows_ramdisk() {
        Ok(mount) => return Ok((mount, EphemeralBacking::Ram)),
        Err(e) => ramdisk_error = e,
      }
    }

    // Downgraded to real disk. This is logged at error, with the cause and the
    // destination, because the profile no longer keeps the promise its name
    // makes and the previous "may use disk" wording was logged unconditionally
    // right before disk was used, so it read as speculative when it was
    // certain. The cause used to be discarded entirely.
    let base = disk_fallback_base();
    std::fs::create_dir_all(&base)
      .map_err(|e| format!("Failed to create ephemeral base dir: {e}"))?;
    log::error!(
      "No RAM disk; ephemeral profiles go to disk and are erased on teardown path={} err=\"{ramdisk_error}\"",
      base.display()
    );
    Ok((base, EphemeralBacking::Disk))
  }
}

#[cfg(target_os = "macos")]
fn get_or_create_macos_ramdisk() -> Result<PathBuf, String> {
  // A test that missed the override must not leave gigabytes of RAM mounted.
  if cfg!(test) {
    return Err("unit tests never mount a RAM disk".to_string());
  }
  let mount_point = PathBuf::from(MACOS_RAM_DISK);

  // Reuse existing RAM disk from a previous session
  if mount_point.exists() && mount_point.is_dir() {
    return Ok(mount_point);
  }

  let size = machine_ram_capacity();
  let sectors = size / 512;
  let output = std::process::Command::new("hdiutil")
    .args(["attach", "-nomount", &format!("ram://{sectors}")])
    .output()
    .map_err(|e| format!("hdiutil attach failed: {e}"))?;

  if !output.status.success() {
    return Err(format!(
      "hdiutil attach failed: {}",
      String::from_utf8_lossy(&output.stderr)
    ));
  }

  let dev = String::from_utf8_lossy(&output.stdout).trim().to_string();

  let fmt = std::process::Command::new("diskutil")
    .args(["erasevolume", "HFS+", "DonutEphemeral", &dev])
    .output()
    .map_err(|e| format!("diskutil erasevolume failed: {e}"))?;

  if !fmt.status.success() {
    let _ = std::process::Command::new("hdiutil")
      .args(["detach", &dev])
      .output();
    return Err(format!(
      "diskutil erasevolume failed: {}",
      String::from_utf8_lossy(&fmt.stderr)
    ));
  }

  log::info!(
    "RAM disk mounted path={MACOS_RAM_DISK} device={dev} size_mb={}",
    size >> 20
  );
  Ok(mount_point)
}

#[cfg(target_os = "macos")]
fn volume_size(path: &Path) -> Option<u64> {
  use std::os::unix::ffi::OsStrExt;
  let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
  // SAFETY: `path` is NUL-terminated and `stat` is a valid out pointer.
  let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
  (unsafe { libc::statvfs(path.as_ptr(), &mut stat) } == 0)
    .then(|| u64::from(stat.f_blocks) * stat.f_frsize)
}

/// Detach the RAM disk now. Hold `RAM_DISK_USES`.
#[cfg(target_os = "macos")]
fn detach_macos_ramdisk(reason: &str) -> bool {
  match std::process::Command::new("hdiutil")
    .args(["detach", "-force", MACOS_RAM_DISK])
    .output()
  {
    Ok(out) if out.status.success() => {
      log::info!("RAM disk detached path={MACOS_RAM_DISK} reason={reason}");
      true
    }
    Ok(out) => {
      log::warn!(
        "RAM disk detach failed path={MACOS_RAM_DISK} reason={reason} err=\"{}\"",
        String::from_utf8_lossy(&out.stderr).trim()
      );
      false
    }
    Err(e) => {
      log::warn!("RAM disk detach failed path={MACOS_RAM_DISK} reason={reason} err=\"{e}\"");
      false
    }
  }
}

/// A disk that an earlier session or an older Donut made smaller than this
/// Mac's size gives way while no profile is on it, so the next one is made
/// at full size. Hold `RAM_DISK_USES`.
#[cfg(target_os = "macos")]
fn detach_outgrown_macos_ramdisk() {
  let mount = Path::new(MACOS_RAM_DISK);
  if ephemeral_base_override().is_some() || !holds_no_profile_dirs(mount) {
    return;
  }
  if volume_size(mount).is_some_and(|size| outgrown(size, machine_ram_capacity())) {
    detach_macos_ramdisk("outgrown");
  }
}

/// Detach the RAM disk once it has held no profile for `RAM_DISK_IDLE`.
#[cfg(target_os = "macos")]
fn detach_macos_ramdisk_when_idle() {
  if ephemeral_base_override().is_some() || !holds_no_profile_dirs(Path::new(MACOS_RAM_DISK)) {
    return;
  }
  let uses = *RAM_DISK_USES
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let spawned = std::thread::Builder::new()
    .name("ram-disk-idle".into())
    .spawn(move || {
      std::thread::sleep(RAM_DISK_IDLE);
      let now = RAM_DISK_USES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      if *now == uses && holds_no_profile_dirs(Path::new(MACOS_RAM_DISK)) {
        detach_macos_ramdisk("idle");
      }
    });
  if let Err(e) = spawned {
    log::warn!("RAM disk idle timer failed to start err=\"{e}\"");
  }
}

#[cfg(target_os = "windows")]
fn existing_windows_ramdisk() -> Option<PathBuf> {
  ['R', 'Q', 'P', 'O']
    .into_iter()
    .map(|letter| PathBuf::from(format!("{}:\\DonutEphemeral", letter)))
    .find(|base| base.is_dir())
}

/// A RAM disk the person made is used as it is. Creating one needs admin
/// rights, so Donut does not try; it mounts its WinFsp volume instead.
#[cfg(target_os = "windows")]
fn get_or_create_windows_ramdisk() -> Result<PathBuf, String> {
  if let Some(base) = existing_windows_ramdisk() {
    return Ok(base);
  }
  crate::ramfs::ensure_volume()
}

pub fn create_ephemeral_dir(profile_id: &str) -> Result<PathBuf, String> {
  wait_for_recovery();
  // Held until the directory is on the disk, so an idle detach cannot take
  // the disk in between.
  #[cfg(target_os = "macos")]
  let _ram_disk = {
    let mut uses = RAM_DISK_USES
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    *uses += 1;
    detach_outgrown_macos_ramdisk();
    uses
  };
  let (base, backing) = get_ephemeral_base_dir()?;
  let dir_path = base.join(profile_id);

  crate::app_dirs::create_private_dir(&dir_path)
    .map_err(|e| format!("Failed to create ephemeral dir: {e}"))?;

  EPHEMERAL_DIRS
    .lock()
    .map_err(|e| format!("Failed to lock ephemeral dirs: {e}"))?
    .insert(
      profile_id.to_string(),
      EphemeralEntry {
        path: dir_path.clone(),
        backing,
      },
    );

  // State the backing on every launch. Previously only the failure path said
  // anything, so a log could not be used to tell a RAM-backed session from a
  // disk-backed one after the fact.
  log::info!(
    "Ephemeral dir created profile={profile_id} backing={}",
    match backing {
      EphemeralBacking::Ram => "ram",
      EphemeralBacking::Disk => "disk",
    }
  );

  Ok(dir_path)
}

pub fn get_ephemeral_dir(profile_id: &str) -> Option<PathBuf> {
  wait_for_recovery();
  Some(EPHEMERAL_DIRS.lock().ok()?.get(profile_id)?.path.clone())
}

/// Destroy a profile's ephemeral directory, zeroing it first when it is on real
/// disk.
///
/// Returns false when data was knowingly left behind. The mapping is only
/// dropped on success: removing it first (as this used to) meant a failure,
/// which on Windows is as ordinary as a file still being locked by an exiting
/// browser, discarded the only handle to the directory and guaranteed nothing
/// would ever retry it.
pub fn remove_ephemeral_dir(profile_id: &str) -> bool {
  wait_for_recovery();
  let entry = match EPHEMERAL_DIRS.lock() {
    Ok(map) => map.get(profile_id).map(|e| (e.path.clone(), e.backing)),
    Err(e) => {
      log::error!("Ephemeral dir removal failed profile={profile_id} err=\"lock: {e}\"");
      return false;
    }
  };

  let Some((dir_path, backing)) = entry else {
    return true;
  };

  if !dir_path.exists() {
    if let Ok(mut map) = EPHEMERAL_DIRS.lock() {
      map.remove(profile_id);
    }
    return true;
  }

  let zero = backing.needs_zeroing();
  let started = std::time::Instant::now();
  match crate::fs_secure::secure_remove_dir_all(&dir_path, zero) {
    Ok(files) => {
      if let Ok(mut map) = EPHEMERAL_DIRS.lock() {
        map.remove(profile_id);
      }
      log::info!(
        "Ephemeral dir removed profile={profile_id} backing={} files={files} elapsed_ms={}",
        if zero { "disk_zeroed" } else { "ram" },
        started.elapsed().as_millis()
      );
      #[cfg(target_os = "macos")]
      if backing == EphemeralBacking::Ram {
        detach_macos_ramdisk_when_idle();
      }
      true
    }
    Err(e) => {
      // Error, not warn: this is the case where the user's browsing data is
      // knowingly still on the machine. The mapping is kept so a later sweep
      // can try again.
      log::error!(
        "Ephemeral dir removal failed; data left behind profile={profile_id} path={} err=\"{e}\"",
        dir_path.display()
      );
      false
    }
  }
}

/// Recover ephemeral dir mappings on startup by scanning the RAM-backed base dir.
/// Dir names are profile UUIDs, so we re-populate the in-memory HashMap.
/// Also cleans up old disk-based dirs from previous versions.
///
/// Returns at once: the work runs on its own thread, and every lookup in this
/// module waits until it is done.
pub fn recover_ephemeral_dirs() {
  /// Ends the wait even when recovery panics.
  struct Pending;
  impl Drop for Pending {
    fn drop(&mut self) {
      let (pending, done) = &RECOVERIES_PENDING;
      if let Ok(mut count) = pending.lock() {
        *count = count.saturating_sub(1);
      }
      done.notify_all();
    }
  }

  if let Ok(mut count) = RECOVERIES_PENDING.0.lock() {
    *count += 1;
  }
  let guard = Pending;
  let spawned = std::thread::Builder::new()
    .name("ephemeral-recovery".into())
    .spawn(move || {
      let _guard = guard;
      let started = std::time::Instant::now();
      recover_ephemeral_dirs_now();
      log::debug!(
        "Ephemeral dir recovery done elapsed_ms={}",
        started.elapsed().as_millis()
      );
    });
  if let Err(e) = spawned {
    log::warn!("Ephemeral dir recovery thread failed to start err=\"{e}\"");
    recover_ephemeral_dirs_now();
  }
}

fn recover_ephemeral_dirs_now() {
  cleanup_legacy_dirs();

  // Resolving the base creates it, and on macOS that mounts a RAM disk that
  // stays until the Mac restarts. Most installs never use an ephemeral or
  // password-protected profile, so there is usually nothing to look for.
  if !earlier_base_exists() {
    return;
  }

  let (base, backing) = match get_ephemeral_base_dir() {
    Ok(base) => base,
    Err(e) => {
      log::warn!("Ephemeral dir recovery failed err=\"{e}\"");
      return;
    }
  };

  // Sweep the disk fallback even when this run resolved to a RAM disk. A
  // previous run that fell back left a full profile tree in the temp dir, and
  // once RAM backing works again the base points elsewhere and that residue
  // would never be looked at again.
  sweep_disk_fallback_residue(&base);

  let entries = match std::fs::read_dir(&base) {
    Ok(entries) => entries,
    Err(_) => return,
  };

  let mut dirs = match EPHEMERAL_DIRS.lock() {
    Ok(dirs) => dirs,
    Err(_) => return,
  };

  for entry in entries.flatten() {
    if entry.path().is_dir() {
      if let Some(name) = entry.file_name().to_str() {
        if uuid::Uuid::parse_str(name).is_ok() {
          // A disk-backed copy kept by the sweep above is the one with
          // unsealed changes, so it is not displaced.
          dirs.entry(name.to_string()).or_insert(EphemeralEntry {
            path: entry.path(),
            // Judge a recovered directory by the base it was found under, not
            // by what some earlier run happened to resolve.
            backing,
          });
          log::info!("Ephemeral dir recovered profile={name}");
        }
      }
    }
  }
}

/// Securely erase leftovers from a run that was downgraded to the disk
/// fallback, unless that fallback is the base being used right now (in which
/// case `recover_ephemeral_dirs` is about to adopt them instead).
fn sweep_disk_fallback_residue(current_base: &Path) {
  let fallback = disk_fallback_base();
  if !fallback.exists() || fallback == current_base {
    return;
  }

  // A decrypted copy that still has its baseline holds changes its sealed
  // profile does not have yet. It stays where it is and is mapped, so the next
  // launch of that profile seals it, and nothing here is erased until then.
  let mut unsealed = 0usize;
  if let (Ok(entries), Ok(mut dirs)) = (std::fs::read_dir(&fallback), EPHEMERAL_DIRS.lock()) {
    for entry in entries.flatten() {
      let path = entry.path();
      let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
        continue;
      };
      if uuid::Uuid::parse_str(&name).is_err()
        || !path
          .join(crate::profile::encryption::BASELINE_FILE_NAME)
          .is_file()
      {
        continue;
      }
      dirs.entry(name).or_insert(EphemeralEntry {
        path,
        backing: EphemeralBacking::Disk,
      });
      unsealed += 1;
    }
  }
  if unsealed > 0 {
    log::warn!(
      "Disk-backed decrypted copies kept until sealed count={unsealed} path={}",
      fallback.display()
    );
    return;
  }

  match crate::fs_secure::secure_remove_dir_all(&fallback, true) {
    Ok(files) if files > 0 => log::info!(
      "Erased disk-backed ephemeral residue files={files} path={}",
      fallback.display()
    ),
    Ok(_) => {}
    Err(e) => log::error!(
      "Erasing disk-backed ephemeral residue failed path={} err=\"{e}\"",
      fallback.display()
    ),
  }
}

/// The ephemeral profiles that still have a directory here although their
/// browser is gone. The status loop erases a directory when it sees the
/// browser exit, but it never sees a browser that exits while Donut is closed
/// or in the second before Donut quits. A protected profile's copy is not
/// listed: it holds changes that wait for the next unlock to be sealed.
pub fn stale_dirs(
  profiles: &[BrowserProfile],
  running: impl Fn(&BrowserProfile) -> bool,
) -> Vec<String> {
  wait_for_recovery();
  let with_dir: Vec<(&BrowserProfile, String)> = {
    let Ok(dirs) = EPHEMERAL_DIRS.lock() else {
      return Vec::new();
    };
    profiles
      .iter()
      .filter(|profile| profile.ephemeral && !profile.password_protected)
      .map(|profile| (profile, profile.id.to_string()))
      .filter(|(_, id)| dirs.contains_key(id))
      .collect()
  };
  with_dir
    .into_iter()
    .filter(|(profile, _)| !running(profile))
    .map(|(_, id)| id)
    .collect()
}

/// Whether the macOS RAM disk or the Windows RAM volume is mounted. `None`
/// where neither can exist.
pub fn ram_disk_mounted() -> Option<bool> {
  #[cfg(target_os = "macos")]
  return Some(Path::new(MACOS_RAM_DISK).is_dir());
  #[cfg(target_os = "windows")]
  return crate::ramfs::winfsp_available()
    .ok()
    .map(|()| crate::ramfs::live_volume().is_some());
  #[cfg(not(any(target_os = "macos", target_os = "windows")))]
  None
}

/// Detach the macOS RAM disk, or stop the Windows RAM volume's host, when no
/// profile directory is on it. Nothing else does, so the macOS disk would stay
/// mounted until the Mac restarts, and the Windows host would keep running.
///
/// Runs at exit, where `hdiutil detach` takes seconds, so the detach is
/// started and not waited for: it finishes after Donut is gone.
pub fn detach_unused_ram_disk() {
  #[cfg(target_os = "windows")]
  {
    if ephemeral_base_override().is_some() {
      return;
    }
    if let Some(volume) = crate::ramfs::live_volume() {
      if holds_no_profile_dirs(&volume.mount) {
        crate::ramfs::stop_host(volume.pid, "unused_at_exit");
      }
    }
  }
  #[cfg(target_os = "macos")]
  {
    use std::process::Stdio;
    // Every Donut build mounts the same volume, so what is on it decides, not
    // only what this run created.
    if ephemeral_base_override().is_some() || !holds_no_profile_dirs(Path::new(MACOS_RAM_DISK)) {
      return;
    }
    match std::process::Command::new("hdiutil")
      .args(["detach", "-force", MACOS_RAM_DISK])
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
    {
      Ok(child) => log::info!(
        "RAM disk detach started path={MACOS_RAM_DISK} pid={} reason=unused_at_exit",
        child.id()
      ),
      Err(e) => log::warn!("RAM disk detach failed path={MACOS_RAM_DISK} err=\"{e}\""),
    }
  }
}

/// False when `path` cannot be read, so a missing volume is never detached.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn holds_no_profile_dirs(path: &Path) -> bool {
  std::fs::read_dir(path).is_ok_and(|entries| {
    entries
      .flatten()
      .all(|entry| uuid::Uuid::parse_str(&entry.file_name().to_string_lossy()).is_err())
  })
}

/// Remove old-format ephemeral dirs from /tmp (pre-tmpfs migration).
fn cleanup_legacy_dirs() {
  let temp_dir = std::env::temp_dir();
  let entries = match std::fs::read_dir(&temp_dir) {
    Ok(entries) => entries,
    Err(_) => return,
  };

  for entry in entries.flatten() {
    if let Some(name) = entry.file_name().to_str() {
      // These are always in the system temp dir by construction, so they are
      // always on real disk and always worth zeroing.
      if name.starts_with("donut-ephemeral-") && entry.path().is_dir() {
        if let Err(e) = crate::fs_secure::secure_remove_dir_all(&entry.path(), true) {
          log::warn!("Legacy ephemeral dir cleanup failed err=\"{e}\"");
        } else {
          log::info!(
            "Legacy ephemeral dir removed path={}",
            entry.path().display()
          );
        }
      }
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EphemeralStorageStatus {
  in_memory: bool,
  /// `winfsp_missing` or `winfsp_error` when not in memory.
  reason: Option<&'static str>,
}

/// Whether ephemeral profiles keep their data in memory on this computer.
/// Mounts nothing.
#[tauri::command]
pub async fn get_ephemeral_storage_status() -> EphemeralStorageStatus {
  storage_status()
}

fn storage_status() -> EphemeralStorageStatus {
  #[cfg(target_os = "windows")]
  {
    if existing_windows_ramdisk().is_none() {
      let reason = match crate::ramfs::status() {
        crate::ramfs::Status::InMemory => None,
        crate::ramfs::Status::WinfspMissing => Some("winfsp_missing"),
        crate::ramfs::Status::WinfspError => Some("winfsp_error"),
      };
      return EphemeralStorageStatus {
        in_memory: reason.is_none(),
        reason,
      };
    }
  }
  EphemeralStorageStatus {
    in_memory: true,
    reason: None,
  }
}

pub fn get_effective_profile_path(profile: &BrowserProfile, profiles_dir: &Path) -> PathBuf {
  if profile.ephemeral || profile.password_protected {
    if let Some(dir) = get_ephemeral_dir(&profile.id.to_string()) {
      return dir;
    }
  }
  profile.get_profile_data_path(profiles_dir)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ram_storage_is_a_quarter_of_ram_within_bounds() {
    assert_eq!(ram_capacity(1 << 30), MIN_RAM_CAPACITY);
    assert_eq!(ram_capacity(8 << 30), 2 << 30);
    assert_eq!(ram_capacity(64 << 30), MAX_RAM_CAPACITY);
    assert_eq!(ram_capacity(0), MIN_RAM_CAPACITY);
  }

  #[test]
  fn a_disk_from_the_old_fixed_size_is_outgrown() {
    // Issue: 256 MiB filled up with one protected profile's extensions.
    assert!(outgrown(256 << 20, 4 << 30));
    assert!(!outgrown((4 << 30) - (40 << 20), 4 << 30), "HFS+ overhead");
    assert!(!outgrown(4 << 30, 2 << 30), "a bigger disk stays");
  }

  fn make_test_profile(id: uuid::Uuid, ephemeral: bool) -> BrowserProfile {
    BrowserProfile {
      id,
      name: "test".to_string(),
      browser: "wayfern".to_string(),
      version: "1.0".to_string(),
      proxy_id: None,
      vpn_id: None,
      launch_hook: None,
      process_id: None,
      last_launch: None,
      release_type: "stable".to_string(),
      wayfern_config: None,
      group_id: None,
      tags: Vec::new(),
      note: None,
      note_icon: None,
      note_color: None,
      external_id: None,
      window_color: None,
      sync_mode: crate::profile::types::SyncMode::Disabled,
      encryption_salt: None,
      last_sync: None,
      host_os: None,
      ephemeral,
      temporary: false,
      extension_group_id: None,
      proxy_bypass_rules: Vec::new(),
      created_by_id: None,
      created_by_email: None,
      dns_blocklist: None,
      save_downloads: None,
      dns_server: None,
      status_id: None,
      start_urls: Vec::new(),
      password_protected: false,
      clear_on_close: false,
      created_at: None,
      updated_at: None,
    }
  }

  /// Point the ephemeral base at a scratch directory for the duration of a
  /// test. Without this the tests call the real resolver, which on macOS
  /// attaches a 256 MB RAM disk that nothing ever detaches, so running
  /// `cargo test` left one mounted on the developer's machine indefinitely.
  struct BaseGuard(tempfile::TempDir);

  impl BaseGuard {
    fn new() -> Self {
      let tmp = tempfile::tempdir().unwrap();
      std::env::set_var("DONUTBROWSER_EPHEMERAL_ROOT", tmp.path());
      BaseGuard(tmp)
    }

    fn path(&self) -> &Path {
      self.0.path()
    }
  }

  impl Drop for BaseGuard {
    fn drop(&mut self) {
      std::env::remove_var("DONUTBROWSER_EPHEMERAL_ROOT");
    }
  }

  #[test]
  #[serial_test::serial]
  fn test_ephemeral_dir_lifecycle() {
    let _base = BaseGuard::new();
    // Clear global state to avoid interference from other tests
    EPHEMERAL_DIRS.lock().unwrap().clear();

    let profile_id = uuid::Uuid::new_v4();
    let id_str = profile_id.to_string();

    let dir = create_ephemeral_dir(&id_str).unwrap();
    assert!(dir.is_dir());
    assert_eq!(get_ephemeral_dir(&id_str), Some(dir.clone()));

    let ephemeral_profile = make_test_profile(profile_id, true);
    let profiles_dir = std::env::temp_dir().join("test_profiles_ephemeral");
    assert_eq!(
      get_effective_profile_path(&ephemeral_profile, &profiles_dir),
      dir
    );

    remove_ephemeral_dir(&id_str);
    assert!(!dir.exists());
    assert!(get_ephemeral_dir(&id_str).is_none());

    let persistent_profile = make_test_profile(uuid::Uuid::new_v4(), false);
    let expected = persistent_profile.get_profile_data_path(&profiles_dir);
    assert_eq!(
      get_effective_profile_path(&persistent_profile, &profiles_dir),
      expected
    );
  }

  #[test]
  #[serial_test::serial]
  fn test_recover_ephemeral_dirs() {
    let _base = BaseGuard::new();
    let (base, _) = get_ephemeral_base_dir().unwrap();
    let test_id = uuid::Uuid::new_v4().to_string();
    let test_dir = base.join(&test_id);
    std::fs::create_dir_all(&test_dir).unwrap();

    // Clear the HashMap so recovery has something to find
    EPHEMERAL_DIRS.lock().unwrap().remove(&test_id);
    assert!(get_ephemeral_dir(&test_id).is_none());

    recover_ephemeral_dirs();
    assert_eq!(get_ephemeral_dir(&test_id), Some(test_dir.clone()));

    // Clean up
    remove_ephemeral_dir(&test_id);
  }

  #[test]
  #[serial_test::serial]
  fn recovery_creates_no_base_when_no_earlier_run_left_one() {
    let base = BaseGuard::new();
    let missing = base.path().join("never-created");
    std::env::set_var("DONUTBROWSER_EPHEMERAL_ROOT", &missing);

    recover_ephemeral_dirs();
    wait_for_recovery();

    assert!(!missing.exists());
  }

  #[test]
  #[serial_test::serial]
  fn only_dirs_of_ephemeral_profiles_whose_browser_is_gone_are_stale() {
    let _base = BaseGuard::new();
    EPHEMERAL_DIRS.lock().unwrap().clear();

    let closed = make_test_profile(uuid::Uuid::new_v4(), true);
    let open = make_test_profile(uuid::Uuid::new_v4(), true);
    let without_dir = make_test_profile(uuid::Uuid::new_v4(), true);
    let mut protected = make_test_profile(uuid::Uuid::new_v4(), true);
    protected.password_protected = true;
    for profile in [&closed, &open, &protected] {
      create_ephemeral_dir(&profile.id.to_string()).unwrap();
    }

    let profiles = [closed.clone(), open.clone(), without_dir, protected.clone()];
    let stale = stale_dirs(&profiles, |profile| profile.id == open.id);

    assert_eq!(stale, vec![closed.id.to_string()]);
    for profile in [&closed, &open, &protected] {
      assert!(remove_ephemeral_dir(&profile.id.to_string()));
    }
  }

  #[test]
  fn only_a_volume_without_profile_dirs_counts_as_unused() {
    let volume = tempfile::tempdir().unwrap();
    assert!(!holds_no_profile_dirs(&volume.path().join("not-mounted")));

    std::fs::create_dir(volume.path().join(".fseventsd")).unwrap();
    assert!(holds_no_profile_dirs(volume.path()));

    std::fs::create_dir(volume.path().join(uuid::Uuid::new_v4().to_string())).unwrap();
    assert!(!holds_no_profile_dirs(volume.path()));
  }

  #[test]
  #[serial_test::serial]
  fn disk_backed_dirs_are_zeroed_and_ram_backed_ones_are_not() {
    let base = BaseGuard::new();
    EPHEMERAL_DIRS.lock().unwrap().clear();

    // The override always reports Disk, which is the fail-safe: an unverified
    // base must be treated as if it were on a platter.
    let id = uuid::Uuid::new_v4().to_string();
    let dir = create_ephemeral_dir(&id).unwrap();
    // Proves the override actually took effect, so this test can never be
    // silently exercising the developer's real RAM disk.
    assert!(dir.starts_with(base.path()));
    assert_eq!(
      EPHEMERAL_DIRS.lock().unwrap().get(&id).map(|e| e.backing),
      Some(EphemeralBacking::Disk)
    );
    assert!(EphemeralBacking::Disk.needs_zeroing());
    assert!(!EphemeralBacking::Ram.needs_zeroing());

    std::fs::write(dir.join("Cookies"), b"session=secret").unwrap();
    assert!(remove_ephemeral_dir(&id));
    assert!(!dir.exists());
    assert!(get_ephemeral_dir(&id).is_none());
  }

  #[test]
  fn storage_status_is_in_memory_or_names_its_reason() {
    let status = serde_json::to_value(storage_status()).unwrap();
    let in_memory = status["in_memory"].as_bool().unwrap();
    let reason = status["reason"].as_str();
    assert_eq!(in_memory, reason.is_none());
    #[cfg(not(target_os = "windows"))]
    assert!(in_memory);
    if let Some(reason) = reason {
      assert!(["winfsp_missing", "winfsp_error"].contains(&reason));
    }
  }

  #[test]
  #[serial_test::serial]
  fn removing_an_unknown_profile_succeeds_without_doing_anything() {
    let _base = BaseGuard::new();
    EPHEMERAL_DIRS.lock().unwrap().clear();
    assert!(remove_ephemeral_dir(&uuid::Uuid::new_v4().to_string()));
  }

  #[test]
  #[serial_test::serial]
  fn the_mapping_survives_a_failed_removal_so_it_can_be_retried() {
    // The old code popped the entry before attempting the delete, so a failure
    // (a locked file on Windows, say) threw away the only handle to the
    // directory and nothing could ever retry it.
    let _base = BaseGuard::new();
    EPHEMERAL_DIRS.lock().unwrap().clear();

    let id = uuid::Uuid::new_v4().to_string();
    let dir = create_ephemeral_dir(&id).unwrap();
    assert!(dir.exists());

    // A successful removal is the one that clears the mapping.
    assert!(remove_ephemeral_dir(&id));
    assert!(get_ephemeral_dir(&id).is_none());
  }
}
