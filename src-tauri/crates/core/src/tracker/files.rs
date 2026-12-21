//! The tracker folder: one YAML file an application, and the lock every
//! writer on this machine takes, here and in Python.
//!
//! What was read is kept in memory by each file's size, time and inode, so a
//! list reads only the files that changed. Python also keeps that on disk
//! because it parses slowly; here there is no need.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use unicode_general_category::{get_general_category, GeneralCategory as G};
use unicode_normalization::UnicodeNormalization;

use super::record::{self, Record};
use super::{time, Error};
use crate::{paths, py, yaml};

pub const DIR: &str = "tracker";
pub const TRASH_DIR: &str = ".trash/tracker";
const LEGACY_DB: &str = "applications.db";

/// A file as it was when read: time in nanoseconds, size, inode.
type Sig = (i128, u64, u64);

/// What a file held: an application, not one, or not certain which.
type Read = Result<Option<Arc<Record>>, String>;

type Seen = BTreeMap<String, (Sig, Read)>;

/// A tracker folder as it is now.
pub struct Snapshot {
    /// The applications, by the first file name each id was seen under.
    pub jobs: Vec<(String, Arc<Record>)>,
    /// Files holding an application another file holds newer, by id.
    pub conflicts: BTreeMap<String, Vec<String>>,
    sigs: Vec<(String, Sig)>,
}

impl Snapshot {
    pub fn find(&self, id: &str) -> Option<(&str, &Arc<Record>)> {
        self.jobs
            .iter()
            .find(|(_, r)| r["id"] == *id)
            .map(|(n, r)| (n.as_str(), r))
    }

    /// A fingerprint of the folder, for noticing a change made elsewhere.
    pub fn stamp(&self) -> String {
        let mut h = Sha1::new();
        for (name, (t, size, ino)) in &self.sigs {
            h.update(format!("{name}:[{t}, {size}, {ino}];"));
        }
        format!("{}:{}", self.jobs.len(), &hex(&h.finalize())[..16])
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha1_hex(s: &str) -> String {
    hex(&Sha1::digest(s.as_bytes()))
}

fn sig(m: &fs::Metadata) -> Sig {
    let t = m
        .modified()
        .ok()
        .map(|t| match t.duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_nanos() as i128,
            Err(e) => -(e.duration().as_nanos() as i128),
        })
        .unwrap_or(0);
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(m);
    #[cfg(not(unix))]
    let ino = 0;
    (t, m.len(), ino)
}

/// One file as a record, or None when it is not one: not text, a list, a sync
/// client's half-written copy. A file written by hand needs no id or dates:
/// the file's name and time stand in until the app next saves it.
fn parse(path: &Path, name: &str, m: &fs::Metadata) -> Read {
    let Ok(text) = fs::read_to_string(path) else {
        return Ok(None);
    };
    let Value::Object(mut rec) = yaml::load(&text).map_err(|e| format!("{name}: {}", e.0))? else {
        return Ok(None);
    };
    let id = match rec.get("id") {
        Some(Value::Array(_) | Value::Object(_)) => return Err(format!("{name}: an odd id")),
        id => py::text(id),
    };
    rec.insert(
        "id".into(),
        json!(if id.is_empty() { sha1_hex(name) } else { id }),
    );
    let stamp = m.modified().map_or_else(|_| time::now(), time::stamp);
    for k in ["created_at", "updated_at"] {
        if !rec.contains_key(k) {
            rec.insert(k.into(), json!(stamp));
        }
    }
    record::expected_shape(&rec).map_err(|e| format!("{name}: {e}"))?;
    Ok(Some(Arc::new(rec)))
}

/// The folders of every workspace looked at, and what was last read there.
pub struct Files {
    index_dir: PathBuf,
    mem: Mutex<HashMap<PathBuf, Seen>>,
}

/// Held while reading, changing and writing back. Letting go of it unlocks.
pub struct Guard(File);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Files {
    pub fn new(index_dir: PathBuf) -> Self {
        Self {
            index_dir,
            mem: Mutex::default(),
        }
    }

    /// One writer at a time on this workspace, across processes: the same
    /// lock file Python takes, locked the same way (flock, or the file's
    /// first byte on Windows, which locking all of it covers).
    pub fn lock(&self, ws: &Path) -> Result<Guard, Error> {
        fs::create_dir_all(&self.index_dir)?;
        let f = File::options()
            .read(true)
            .append(true)
            .create(true)
            .open(self.index_dir.join(format!("{}.lock", key(ws)?)))?;
        loop {
            match f.lock() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                done => break done?,
            }
        }
        Ok(Guard(f))
    }

    /// The folder as it is now, reading only the files that changed.
    pub fn scan(&self, ws: &Path) -> Result<Snapshot, Error> {
        if ws.join(LEGACY_DB).exists() {
            return Err(Error::Unsure(
                "applications.db is still to be moved out of".into(),
            ));
        }
        let mut mem = self.mem.lock().unwrap_or_else(|e| e.into_inner());
        let old = mem.entry(ws.to_path_buf()).or_default();
        let mut seen = Seen::new();
        for e in fs::read_dir(ws.join(DIR)).into_iter().flatten().flatten() {
            let Ok(name) = e.file_name().into_string() else {
                return Err(Error::Unsure("a file name that is not text".into()));
            };
            if name.starts_with('.') || !(name.ends_with(".yaml") || name.ends_with(".yml")) {
                continue;
            }
            let path = e.path();
            // Follows a link, as Python does.
            let Ok(m) = fs::metadata(&path) else { continue };
            if !m.is_file() {
                continue;
            }
            let now = sig(&m);
            let entry = match old.remove(&name) {
                Some(hit) if hit.0 == now => hit,
                _ => (now, parse(&path, &name, &m)),
            };
            seen.insert(name, entry);
        }
        *old = seen;
        snapshot(old)
    }

    /// Write one application.
    pub fn put(&self, ws: &Path, name: &str, rec: &Record, _held: &Guard) -> Result<(), Error> {
        Ok(paths::write_whole(
            &ws.join(DIR).join(name),
            &record::to_yaml(rec),
        )?)
    }
}

/// One application, two files: a sync client keeping both sides of a conflict
/// ("… (conflicted copy).yaml"), or a copy made by hand. The newer is the
/// application; the others are listed.
fn snapshot(seen: &Seen) -> Result<Snapshot, Error> {
    let mut jobs: Vec<(String, Arc<Record>)> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut conflicts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, (_, read)) in seen {
        let rec = match read {
            Ok(Some(rec)) => rec,
            Ok(None) => continue,
            Err(why) => return Err(Error::Unsure(why.clone())),
        };
        let id = rec["id"].as_str().expect("set as text when read");
        let Some(&i) = at.get(id) else {
            at.insert(id, jobs.len());
            jobs.push((name.clone(), rec.clone()));
            continue;
        };
        // A tie goes to the shorter name: the copy is the one the sync
        // client added words to.
        let rank = |n: &str, r: &Record| {
            (
                py::text(r.get("updated_at")),
                std::cmp::Reverse(n.chars().count()),
            )
        };
        let drop = if rank(name, rec) > rank(&jobs[i].0, &jobs[i].1) {
            std::mem::replace(&mut jobs[i], (name.clone(), rec.clone())).0
        } else {
            name.clone()
        };
        conflicts.entry(id.to_string()).or_default().push(drop);
    }
    Ok(Snapshot {
        jobs,
        conflicts,
        sigs: seen.iter().map(|(n, (s, _))| (n.clone(), *s)).collect(),
    })
}

/// The files in the trash, with what they hold.
pub fn trash(ws: &Path) -> Result<Vec<(PathBuf, Record)>, Error> {
    let mut out = Vec::new();
    for e in fs::read_dir(ws.join(TRASH_DIR))
        .into_iter()
        .flatten()
        .flatten()
    {
        let Ok(name) = e.file_name().into_string() else {
            return Err(Error::Unsure("a file name that is not text".into()));
        };
        let yaml = name.ends_with("ml") && name[..name.len() - 2].contains(".y");
        if name.starts_with('.') || !yaml {
            continue;
        }
        let path = e.path();
        let Ok(m) = fs::metadata(&path) else { continue };
        match parse(&path, &name, &m) {
            Ok(Some(rec)) => out.push((path, Arc::unwrap_or_clone(rec))),
            Ok(None) => {}
            Err(why) => return Err(Error::Unsure(why)),
        }
    }
    Ok(out)
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.nfkd().filter(char::is_ascii) {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// company-role-id.yaml: findable by eye, unique by the id. Given once, when
/// the application is made; a renamed role keeps its file.
pub fn new_name(ws: &Path, rec: &Record) -> String {
    let words: Vec<String> = ["company", "title"]
        .iter()
        .map(|k| {
            let s = slug(&py::text(rec.get(*k)));
            py::head(&s, 40).trim_matches('-').to_string()
        })
        .filter(|w| !w.is_empty())
        .collect();
    let stem = if words.is_empty() {
        "application".into()
    } else {
        words.join("-")
    };
    let id = py::text(rec.get("id"));
    let name = format!("{stem}-{}.yaml", py::head(&id, 8));
    if ws.join(DIR).join(&name).exists() {
        let more: String = id.chars().skip(8).take(8).collect();
        return format!("{stem}-{}{more}.yaml", py::head(&id, 8));
    }
    name
}

/// What a workspace's lock is called: the folder's name and a hash of its
/// real path, exactly as `_key` in server/jobs.py has it.
fn key(ws: &Path) -> Result<String, Error> {
    let real = real_path(ws)?;
    let text = real
        .to_str()
        .ok_or_else(|| Error::Unsure("a folder name that is not text".into()))?;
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
fn is_alnum(c: char) -> bool {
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
fn real_path(p: &Path) -> io::Result<PathBuf> {
    let full = dunce::canonicalize(p)?;
    // Python writes a network folder as \\server\share.
    Ok(
        match full.to_str().and_then(|s| s.strip_prefix(r"\\?\UNC\")) {
            Some(rest) => PathBuf::from(format!(r"\\{rest}")),
            None => full,
        },
    )
}

/// Links followed and dots taken out, and nothing else: the system's own
/// version also corrects the case on a Mac, which Python's does not, and the
/// two have to agree on the lock's name.
#[cfg(not(windows))]
fn real_path(p: &Path) -> io::Result<PathBuf> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_ascii() {
        assert_eq!(slug("Société Générale"), "societe-generale");
        assert_eq!(slug("  C++ / Rust & Go! "), "c-rust-go");
        assert_eq!(slug("株式会社"), "");
    }
}
