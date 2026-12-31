//! Which folder a workspace really is, what its things in the app's data
//! folder are called, and the locks taken there. Versions before 0.51 named and
//! locked them from Python, so what is here keeps to its rules: the app and an
//! AI client's server of another version find the same files and wait for each
//! other.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};
use unicode_general_category::{get_general_category, GeneralCategory as G};

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha1_hex(s: &str) -> String {
    hex(&Sha1::digest(s.as_bytes()))
}

/// A lock held. Letting go of it unlocks.
pub struct Guard(File);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// One holder at a time, across threads and processes, a version before 0.51
/// included: it locks the same file the same way (flock, or the file's first
/// byte on Windows, which locking all of it covers).
pub fn lock(file: &Path) -> io::Result<Guard> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let f = File::options()
        .read(true)
        .append(true)
        .create(true)
        .open(file)?;
    loop {
        match f.lock() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            done => break done?,
        }
    }
    Ok(Guard(f))
}

/// What a workspace's lock is called: the folder's name and a hash of its
/// real path, as every version has made it. Its
/// backups and its history are in folders of the same name.
pub fn key(ws: &Path) -> io::Result<String> {
    let real = real_path(ws)?;
    let text = real
        .to_str()
        .ok_or_else(|| io::Error::other("a folder name that is not text"))?;
    let name = real
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let safe: String = name
        .chars()
        .map(|c| {
            if is_alnum(c) || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    let safe = if safe.is_empty() { "workspace" } else { &safe };
    Ok(format!("{safe}-{}", &sha1_hex(text)[..10]))
}

/// Python's `str.isalnum`: a letter or a number, and not the marks that Rust
/// counts as alphabetic.
pub fn is_alnum(c: char) -> bool {
    matches!(
        get_general_category(c),
        G::UppercaseLetter
            | G::LowercaseLetter
            | G::TitlecaseLetter
            | G::ModifierLetter
            | G::OtherLetter
            | G::DecimalNumber
            | G::LetterNumber
            | G::OtherNumber
    )
}

#[cfg(windows)]
pub fn real_path(p: &Path) -> io::Result<PathBuf> {
    let full = match dunce::canonicalize(p) {
        // Not there yet: where it would be.
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else {
                return Err(e);
            };
            return Ok(real_path(dir)?.join(name));
        }
        full => full?,
    };
    // Python writes a network folder as \\server\share.
    Ok(
        match full.to_str().and_then(|s| s.strip_prefix(r"\\?\UNC\")) {
            Some(rest) => PathBuf::from(format!(r"\\{rest}")),
            None => full,
        },
    )
}

/// Whether two names are one file: my-cv and My-CV are, on the file systems
/// Windows and macOS use.
pub fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| fs::metadata(p).map(|m| (m.dev(), m.ino())).ok();
        id(a).is_some() && id(a) == id(b)
    }
    #[cfg(not(unix))]
    {
        let full = |p: &Path| fs::canonicalize(p).ok();
        full(a).is_some() && full(a) == full(b)
    }
}

/// Links followed and dots taken out, and nothing else: the system's own
/// version also corrects the case on a Mac, which Python's does not, and the
/// two have to agree on the lock's name.
#[cfg(not(windows))]
pub fn real_path(p: &Path) -> io::Result<PathBuf> {
    use std::path::Component;
    let full = std::path::absolute(p)?;
    let mut todo: Vec<std::ffi::OsString> = parts(&full);
    let mut out = PathBuf::from("/");
    let mut links = 0;
    fn parts(p: &Path) -> Vec<std::ffi::OsString> {
        let mut v: Vec<_> = p
            .components()
            .filter(|c| matches!(c, Component::Normal(_) | Component::ParentDir))
            .map(|c| c.as_os_str().to_owned())
            .collect();
        v.reverse();
        v
    }
    while let Some(part) = todo.pop() {
        if part == ".." {
            out.pop();
            continue;
        }
        let next = out.join(&part);
        match fs::read_link(&next) {
            Ok(target) => {
                links += 1;
                if links > 64 {
                    return Err(io::Error::other("too many links"));
                }
                if target.is_absolute() {
                    out = PathBuf::from("/");
                }
                todo.extend(parts(&target));
            }
            Err(_) => out = next,
        }
    }
    Ok(out)
}
