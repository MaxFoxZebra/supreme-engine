//! Backups of a workspace: a zip a day, beside the app, the last fourteen kept.
//!
//! A workspace is plain files, and it is meant to be the user's to copy. But
//! nobody copies it until the day they need a copy, so the app makes one: once a
//! day, into the app's data folder (never the workspace, which may itself be
//! synced or versioned), one folder per workspace.
//!
//! What goes in is what cannot be made again: the CVs, the letters, the
//! applications, the bookkeeping beside them, the photo and the company logos.
//! Rendered pages and previews are left out; they come back on the next render.
//! Every application is written whole to a new file renamed into place, so a
//! backup taken mid-write has the one before or the one after, never half.
//!
//! A backup from before applications were files has applications.db in it;
//! restoring one moves its applications back out into files.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::Zoned;
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::worker::Worker;
use crate::{paths, place, workspace};

pub const KEEP: usize = 14;
const EVERY: Duration = Duration::from_secs(24 * 3600);

/// One backup or restore at a time.
static BUSY: Mutex<()> = Mutex::new(());

/// This workspace's backups: named after it, keyed by where it is.
pub fn folder(data: &Path, ws: &Path) -> io::Result<PathBuf> {
    Ok(data.join("backups").join(place::key(ws)?))
}

/// Whether a file goes in. Left out is what can be made again or is not the
/// user's.
fn wanted(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    // A database's journal, never on its own.
    !(rel.starts_with("applications.db-")
        || rel.starts_with(".trash/")
        || name.starts_with(".cvstudio-preview")
        || name.starts_with(".cvstudio-theme")
        || rel.starts_with("assets/") && !rel.starts_with("assets/logos/"))
}

fn entry(name: &str, m: &fs::Metadata) -> io::Result<Value> {
    let at = m.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    let at = at.as_secs() as f64 + 1e-9 * f64::from(at.subsec_nanos());
    Ok(json!({"name": name, "at": at, "size": m.len()}))
}

/// The names of a folder's backups, newest first: they sort in the order they
/// were made.
fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".zip"))
        .collect();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out
}

/// Backups of this workspace, newest first.
pub fn listing(data: &Path, ws: &Path) -> io::Result<Vec<Value>> {
    let dir = folder(data, ws)?;
    Ok(names(&dir)
        .iter()
        .filter_map(|n| entry(n, &fs::metadata(dir.join(n)).ok()?).ok())
        .collect())
}

/// Every file under `dir`, by its path from there. Links to folders are not
/// followed.
fn files(dir: &Path, rel: &str, out: &mut Vec<String>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        let rel = format!("{rel}{name}");
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            files(&e.path(), &(rel + "/"), out);
        } else if e.path().is_file() {
            out.push(rel);
        }
    }
}

fn zip(ws: &Path, to: &Path) -> io::Result<()> {
    let mut all = Vec::new();
    files(ws, "", &mut all);
    all.retain(|rel| wanted(rel));
    all.sort_unstable();
    let mut z = ZipWriter::new(File::create(to)?);
    for rel in all {
        let path = ws.join(&rel);
        // Gone since the listing (a temporary file renamed into place), or
        // held by another program (the lock file Excel keeps beside an open
        // sheet): the rest is still worth a backup.
        let (Ok(data), Ok(m)) = (fs::read(&path), fs::metadata(&path)) else {
            continue;
        };
        let mut how = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(data.len() as u64 >= u64::from(u32::MAX))
            .unix_permissions(0o644);
        if let Some(t) = m.modified().ok().and_then(zip_time) {
            how = how.last_modified_time(t);
        }
        z.start_file(rel, how)?;
        z.write_all(&data)?;
    }
    z.finish()?.sync_all()
}

fn zip_time(t: SystemTime) -> Option<zip::DateTime> {
    let t = Zoned::try_from(t).ok()?;
    let part = |n: i8| u8::try_from(n).ok();
    zip::DateTime::from_date_and_time(
        u16::try_from(t.year()).ok()?,
        part(t.month())?,
        part(t.day())?,
        part(t.hour())?,
        part(t.minute())?,
        part(t.second())?,
    )
    .ok()
}

/// Zip the workspace now. Returns the new backup's entry.
pub fn make(data: &Path, ws: &Path, reason: &str) -> io::Result<Value> {
    let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    make_sparing(data, ws, reason, None)
}

/// `spare` is a backup not to clear away, however old: the one being
/// restored.
fn make_sparing(data: &Path, ws: &Path, reason: &str, spare: Option<&str>) -> io::Result<Value> {
    let dir = folder(data, ws)?;
    fs::create_dir_all(&dir)?;
    // Names sort in the order they were made, to the millisecond, so the
    // newest is always first and clearing away old ones never takes it.
    let stem = loop {
        let stamp = Zoned::now().strftime("%Y%m%d-%H%M%S%3f").to_string();
        let stem = format!("{stamp}-{reason}");
        if !dir.join(format!("{stem}.zip")).exists() {
            break stem;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let name = format!("{stem}.zip");
    let (dest, part) = (dir.join(&name), dir.join(format!("{stem}.part")));
    if let Err(e) = zip(ws, &part).and_then(|()| fs::rename(&part, &dest)) {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    for old in names(&dir).iter().skip(KEEP) {
        if Some(old.as_str()) != spare {
            let _ = fs::remove_file(dir.join(old));
        }
    }
    entry(&name, &fs::metadata(&dest)?)
}

fn due(data: &Path, ws: &Path) -> io::Result<bool> {
    let dir = folder(data, ws)?;
    let Some(newest) = names(&dir).into_iter().next() else {
        return Ok(true);
    };
    let made = fs::metadata(dir.join(newest))?.modified()?;
    Ok(made.elapsed().is_ok_and(|age| age >= EVERY))
}

/// What a backup cannot be restored for.
#[derive(Debug)]
pub enum Refused {
    /// There is no such backup.
    Gone,
    /// It cannot be read or kept, and nothing has been touched: why.
    Unsure(String),
    /// It went wrong part of the way.
    Io(io::Error),
}

/// Put a backup's files back. What is there now is backed up first, so a
/// restore can itself be undone; files the backup does not have are left
/// alone. The applications are locked meanwhile, with the lock in `index`.
pub fn restore(data: &Path, ws: &Path, name: &str, index: &Path) -> Result<Value, Refused> {
    let unsure = |e: &dyn std::fmt::Display| Refused::Unsure(e.to_string());
    let name = Path::new(name).file_name().and_then(|n| n.to_str());
    let name = name.filter(|n| n.ends_with(".zip")).ok_or(Refused::Gone)?;
    let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let src = folder(data, ws).map_err(|e| unsure(&e))?.join(name);
    if !src.is_file() {
        return Err(Refused::Gone);
    }
    let file = File::open(&src).map_err(|e| unsure(&e))?;
    let mut z = ZipArchive::new(file).map_err(|e| unsure(&e))?;
    // Read all of it once before anything is written: a damaged backup must
    // not be found out halfway.
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| unsure(&e))?;
        io::copy(&mut f, &mut io::sink()).map_err(|e| unsure(&e))?;
    }
    let before = make_sparing(data, ws, "before-restore", Some(name)).map_err(|e| unsure(&e))?;
    put_back(&mut z, ws, index).map_err(Refused::Io)?;
    Ok(json!({"restored": name, "before": before["name"]}))
}

fn put_back(z: &mut ZipArchive<File>, ws: &Path, index: &Path) -> io::Result<()> {
    let root = place::real_path(ws)?;
    let _held = place::lock(&index.join(format!("{}.lock", place::key(ws)?)))?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let Some(rel) = f.enclosed_name().filter(|_| f.is_file()) else {
            continue;
        };
        // Nothing outside the workspace, through a link either.
        let target = place::real_path(&root.join(rel))?;
        if !target.starts_with(&root) || target == root {
            continue;
        }
        let mut data = Vec::new();
        io::copy(&mut f, &mut data)?;
        paths::write_whole(&target, data)?;
    }
    Ok(())
}

/// The day's backup of the workspace that is open, checked each hour for as
/// long as the worker is around.
pub fn daily(data: PathBuf, worker: Weak<Worker>) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(20)); // out of the way of the first render
        while let Some(worker) = worker.upgrade() {
            let ws = worker.workspace();
            drop(worker);
            if ws.is_dir() && !workspace::is_sample(&data, &ws) {
                let done = due(&data, &ws).and_then(|due| {
                    if due {
                        make(&data, &ws, "daily")?;
                    }
                    Ok(())
                });
                if let Err(e) = done {
                    eprintln!("backup failed: {e}");
                }
            }
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_in() {
        for (rel, yes) in [
            ("profile/cv.yaml", true),
            ("assets/logos/acme.png", true),
            ("assets/render-cache/p.png", false),
            (".trash/tracker/a.yaml", false),
            ("profile/.cvstudio-preview-1.yaml", false),
            (".cvstudio-edits.json", true),
            ("applications.db", true),
            ("applications.db-wal", false),
        ] {
            assert_eq!(wanted(rel), yes, "{rel}");
        }
    }

    #[test]
    fn restoring_the_oldest_backup_keeps_it() {
        let dir = std::env::temp_dir().join(format!("cvs-backup-{}", uuid::Uuid::new_v4()));
        let (data, ws, index) = (dir.join("data"), dir.join("ws"), dir.join("data/index"));
        fs::create_dir_all(ws.join("profile")).unwrap();
        fs::write(ws.join("profile/cv.yaml"), "one").unwrap();
        assert!(due(&data, &ws).unwrap());
        let first = make(&data, &ws, "daily").unwrap();
        let first = first["name"].as_str().unwrap();
        assert!(!due(&data, &ws).unwrap());
        fs::write(ws.join("profile/cv.yaml"), "two").unwrap();
        fs::write(ws.join("profile/new.yaml"), "new").unwrap();
        for _ in 1..KEEP {
            make(&data, &ws, "manual").unwrap();
        }
        assert_eq!(listing(&data, &ws).unwrap().len(), KEEP);
        for _ in 0..2 {
            let done = restore(&data, &ws, first, &index).unwrap();
            assert_eq!(done["restored"], first);
            assert_eq!(
                fs::read_to_string(ws.join("profile/cv.yaml")).unwrap(),
                "one"
            );
        }
        assert!(ws.join("profile/new.yaml").exists());
        make(&data, &ws, "manual").unwrap();
        assert_eq!(listing(&data, &ws).unwrap().len(), KEEP);
        // Refused, with nothing touched.
        for bad in ["../../etc/passwd", "", "nope.zip", first] {
            assert!(matches!(
                restore(&data, &ws, bad, &index),
                Err(Refused::Gone)
            ));
        }
        let broken = folder(&data, &ws).unwrap().join("0-broken.zip");
        fs::write(&broken, "not a zip").unwrap();
        assert!(matches!(
            restore(&data, &ws, "0-broken.zip", &index),
            Err(Refused::Unsure(_))
        ));
        assert_eq!(names(&folder(&data, &ws).unwrap()).len(), KEEP + 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nothing_is_put_outside_the_workspace() {
        let dir = std::env::temp_dir().join(format!("cvs-backup-{}", uuid::Uuid::new_v4()));
        let (data, ws) = (dir.join("data"), dir.join("ws"));
        fs::create_dir_all(&ws).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, ws.join("out")).unwrap();
        let to = folder(&data, &ws).unwrap();
        fs::create_dir_all(&to).unwrap();
        let mut z = ZipWriter::new(File::create(to.join("1-x.zip")).unwrap());
        for name in ["../a", "out/b", "fine/c"] {
            z.start_file(name, SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
        }
        z.finish().unwrap();
        #[cfg(unix)]
        restore(&data, &ws, "1-x.zip", &data.join("index")).unwrap();
        assert!(!dir.join("a").exists() && !dir.join("b").exists());
        #[cfg(unix)]
        assert!(ws.join("fine/c").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
