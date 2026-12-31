//! Applications from before they were files: a database, applications.db.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{json, Value};

use super::files::{self, LEGACY_DB, TRASH_DIR};
use super::{record, time, Error, Record, Tracker};
use crate::worker::Worker;
use crate::{paths, py};

/// A row as a record: what is stored now, with its lists read.
fn from_row(row: &Value) -> Record {
    let stored: Vec<&str> = record::stored().collect();
    let row = row.as_object().into_iter().flatten();
    let row = row.filter(|(k, _)| stored.contains(&k.as_str()));
    let mut rec: Record = row.map(|(k, v)| (k.clone(), v.clone())).collect();
    for (k, none) in [
        ("status_history", json!([])),
        ("people", json!([])),
        ("rounds", json!([])),
        ("prep", Value::Null),
    ] {
        let read = rec.get(k).and_then(Value::as_str);
        let read = read.and_then(|s| serde_json::from_str::<Value>(s).ok());
        rec.insert(k.into(), read.filter(py::truthy).unwrap_or(none));
    }
    rec
}

impl Tracker {
    /// Move a database's applications into files, its trash into the trash,
    /// and the database itself beside it. How many applications were written.
    ///
    /// Only applications that have no file yet are, so a second computer
    /// opening a synced workspace whose database it still has does not bring
    /// back what the first one deleted, or put an old status over a new one.
    /// `overwrite` is for a restored backup, where the database is what was
    /// asked for.
    pub fn migrate(&self, ws: &Path, worker: &Worker, overwrite: bool) -> Result<usize, Error> {
        let db = ws.join(LEGACY_DB);
        if !db.exists() {
            return Ok(0);
        }
        let held = self.files.lock(ws)?;
        if !db.exists() {
            return Ok(0);
        }
        let old = worker.call("old_applications", &json!({ "path": LEGACY_DB }))?;
        let rows = |k: &str| old[k].as_array().cloned().unwrap_or_default();
        let now = self.files.scan_beside(ws)?;
        let binned = files::trash(ws)?;
        let binned: HashSet<String> = binned.iter().map(|(_, t)| py::text(t.get("id"))).collect();
        let mut written = 0;
        for row in rows("jobs") {
            let rec = from_row(&row);
            let id = py::text(rec.get("id"));
            let file = now.find(&id).map(|(name, _)| name.to_string());
            if !overwrite && (file.is_some() || binned.contains(&id)) {
                continue;
            }
            let name = file.unwrap_or_else(|| files::new_name(ws, &rec));
            self.files.put(ws, &name, &rec, &held)?;
            written += 1;
        }
        for t in rows("trash") {
            let id = py::text(t.get("id"));
            let row = t["data"]
                .as_str()
                .and_then(|s| serde_json::from_str(s).ok());
            let (Some(row), false, None) = (row, binned.contains(&id), now.find(&id)) else {
                continue;
            };
            let mut rec = from_row(&row);
            rec.insert("deleted_at".into(), t["deleted_at"].clone());
            let to = ws.join(TRASH_DIR).join(files::new_name(ws, &rec));
            paths::write_whole(&to, record::to_yaml(&rec))?;
        }
        let stamp: String = time::now().chars().filter(char::is_ascii_digit).collect();
        let bin = ws.join(".trash");
        std::fs::create_dir_all(&bin)?;
        std::fs::rename(&db, bin.join(format!("{stamp}-{LEGACY_DB}")))?;
        for side in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(ws.join(format!("{LEGACY_DB}{side}")));
        }
        Ok(written)
    }
}
