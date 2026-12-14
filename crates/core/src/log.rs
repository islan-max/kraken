//! Minimal file log in %LOCALAPPDATA%\kraken\kraken.log. Messages are in Portuguese (user-facing).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

static LOCK: Mutex<()> = Mutex::new(());

/// Folder where kraken keeps its data.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("kraken");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Appends one line to the log (and to stderr in debug builds).
pub fn write(level: &str, msg: &str) {
    let _guard = LOCK.lock();
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("{secs} [{level}] {msg}\n");
    if cfg!(debug_assertions) {
        eprint!("{line}");
    }
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(data_dir().join("kraken.log"))
    {
        let _ = f.write_all(line.as_bytes());
    }
}

#[macro_export]
macro_rules! info {
    ($($t:tt)*) => { $crate::log::write("INFO", &format!($($t)*)) };
}

#[macro_export]
macro_rules! error {
    ($($t:tt)*) => { $crate::log::write("ERRO", &format!($($t)*)) };
}
