//! Where things are kept on this machine, and writing them whole.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn var(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

/// The app's data folder: preferences, fonts, logs, the tracker's locks.
/// The same as `app_data_dir` in server/cjkfonts.py.
pub fn app_data_dir() -> Option<PathBuf> {
    if let Some(dir) = var("CVSTUDIO_DATA_DIR") {
        return Some(dir.into());
    }
    #[cfg(windows)]
    {
        let base = var("LOCALAPPDATA").map(PathBuf::from).or_else(|| {
            var("USERPROFILE").map(|h| PathBuf::from(h).join("AppData").join("Local"))
        })?;
        Some(base.join("CV Studio"))
    }
    #[cfg(target_os = "macos")]
    {
        var("HOME").map(|h| PathBuf::from(h).join("Library/Application Support/CV Studio"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let base = var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
        Some(base.join("cv-studio"))
    }
}

/// Write a file so that a reader never sees half of it: a temporary file
/// beside it, renamed into place.
pub fn write_whole(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    write_within(path, data, Duration::from_secs(2))
}

/// The same, for a file another program may well keep open: a short wait for
/// it, and then an answer.
pub fn write_if_free(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    write_within(path, data, Duration::from_millis(200))
}

fn write_within(path: &Path, data: impl AsRef<[u8]>, wait: Duration) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?
        .to_string_lossy();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let done = std::fs::write(&tmp, data).and_then(|_| {
        // The file keeps the permissions it had.
        #[cfg(unix)]
        if let Ok(m) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, m.permissions());
        }
        replace(&tmp, path, wait)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Windows refuses to replace a file someone has open, and a sync client or
/// the Python side reading it counts; that lasts milliseconds.
fn replace(tmp: &Path, dest: &Path, wait: Duration) -> io::Result<()> {
    let until = Instant::now() + wait;
    loop {
        match std::fs::rename(tmp, dest) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
}
