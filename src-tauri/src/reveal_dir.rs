//! Opens one of Donut's own folders in the system's file manager.

use std::path::Path;

/// `what` names the folder in the log, such as `log`.
pub fn reveal_dir(dir: &Path, what: &str) -> Result<(), String> {
  let tool = if cfg!(target_os = "macos") {
    "open"
  } else if cfg!(target_os = "windows") {
    "explorer"
  } else {
    "xdg-open"
  };
  let child = std::process::Command::new(tool)
    .arg(dir)
    .spawn()
    .map_err(|e| {
      log::warn!("Folder not opened folder=\"{what}\" tool={tool} err=\"{e}\"");
      crate::backend_error("FOLDER_OPEN_FAILED")
    })?;
  log::info!(
    "Process spawned pid={} purpose=\"reveal {what} dir\" tool={tool}",
    child.id()
  );
  Ok(())
}
