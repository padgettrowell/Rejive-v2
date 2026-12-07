//! A small rotating log file in Rejive's data folder. Panics are logged here
//! before the process aborts (spec §2.3).
//!
//! The data folder is the OS one for now. Persistence foundation adds Portable
//! mode and owns where Rejive's files live.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Past this size the log is moved to `rejive.log.1` at startup.
const MAX_BYTES: u64 = 1024 * 1024;

static LOG: OnceLock<Mutex<File>> = OnceLock::new();

/// The OS per-user data folder for Rejive.
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Rejive"))
    } else {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library/Application Support/Rejive"))
    }
}

/// Open the log, rotating it if it's grown too big, and log every panic to it.
/// Logging is best-effort: if the folder can't be written, Rejive runs without it.
pub fn init() {
    if let Some(file) = data_dir().and_then(|dir| open(dir).ok()) {
        let _ = LOG.set(Mutex::new(file));
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("panic: {info}"));
        default_hook(info);
    }));
}

fn open(dir: PathBuf) -> std::io::Result<File> {
    fs::create_dir_all(&dir)?;
    let path = dir.join("rejive.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        fs::rename(&path, dir.join("rejive.log.1"))?;
    }
    OpenOptions::new().create(true).append(true).open(path)
}

/// Append one line, stamped with Unix seconds. Also echoed to stderr.
pub fn write(message: &str) {
    eprintln!("{message}");
    let Some(log) = LOG.get() else { return };
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if let Ok(mut file) = log.lock() {
        let _ = writeln!(file, "{secs} {message}");
    }
}
