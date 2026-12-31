//! The stand-in Wayfern for Windows, which starts real executables only. It
//! answers the status query with the terms file of the session, as the shell
//! script in `lib/fixtures.mjs` does elsewhere. Beside a `stand-in-browser.mjs`
//! it also runs that as the browser when a profile launches.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn terms_file() -> Option<PathBuf> {
    let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(roaming.join("Wayfern").join("license-accepted"))
}

/// The text value of `key` in a flat JSON object.
fn text_of(json: &str, key: &str) -> Option<String> {
    let rest = json.split_once(&format!("\"{key}\":\""))?.1;
    let mut value = String::new();
    let mut chars = rest.chars();
    loop {
        match chars.next()? {
            '"' => return Some(value),
            '\\' => value.push(chars.next()?),
            c => value.push(c),
        }
    }
}

fn accept() -> Option<()> {
    let file = terms_file()?;
    std::fs::create_dir_all(file.parent()?).ok()?;
    std::fs::write(file, "1").ok()
}

fn answer(document: &Path) -> Option<()> {
    let query = std::fs::read_to_string(document).ok()?;
    let result = text_of(&query, "resultFile")?;
    let terms = if terms_file()?.exists() {
        "accepted"
    } else {
        "required"
    };
    std::fs::write(result, format!("{{\"terms\":\"{terms}\"}}")).ok()
}

fn browser(args: &[String]) -> Option<ExitCode> {
    let script = std::env::current_exe()
        .ok()?
        .with_file_name("stand-in-browser.mjs");
    if !script.exists()
        || !args
            .iter()
            .any(|arg| arg.starts_with("--remote-debugging-port="))
    {
        return None;
    }
    let status = std::process::Command::new("node")
        .arg(script)
        .args(args)
        .status()
        .ok()?;
    Some(ExitCode::from(status.code().unwrap_or(1) as u8))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = browser(&args) {
        return code;
    }
    let done = if args
        .iter()
        .any(|arg| arg == "--accept-terms-and-conditions")
    {
        accept()
    } else {
        args.iter()
            .find_map(|arg| arg.strip_prefix("--wayfern-identity-file="))
            .and_then(|document| answer(Path::new(document)))
    };
    ExitCode::from(u8::from(done.is_none()))
}
