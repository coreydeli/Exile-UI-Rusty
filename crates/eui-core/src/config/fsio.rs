//! File helpers shared by the stores: atomic writes and corrupt-file quarantine.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing::{error, warn};

/// Writes `contents` to `path` atomically: write `<path>.tmp`, fsync it, rename over `path`,
/// then fsync the directory (best effort). Creates missing parent directories.
pub(crate) fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = parent {
        fs::create_dir_all(dir)?;
    }
    let tmp = tmp_path(path);
    let result = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
        return result;
    }
    if let Some(dir) = parent {
        // Durability of the rename itself; not all platforms allow opening a directory.
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

pub(crate) fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Reads a text file. A missing file is `None` (normal on first run); other errors are logged and
/// treated like a missing file so the application keeps running with defaults.
pub(crate) fn read_optional(path: &Path) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            warn!(path = %path.display(), error = %e, "cannot read file, using defaults");
            None
        }
    }
}

/// Renames a file that failed to parse to `<file>.corrupt-<unix_ts>` so the user does not lose it,
/// and logs a warning. Returns the new path if the rename succeeded.
pub(crate) fn quarantine(path: &Path, reason: &dyn std::fmt::Display) -> Option<PathBuf> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".corrupt-{ts}"));
    let target = path.with_file_name(name);
    match fs::rename(path, &target) {
        Ok(()) => {
            warn!(path = %path.display(), moved_to = %target.display(), %reason, "corrupt file moved aside, using defaults");
            Some(target)
        }
        Err(e) => {
            error!(path = %path.display(), error = %e, %reason, "corrupt file could not be moved aside, using defaults");
            None
        }
    }
}
