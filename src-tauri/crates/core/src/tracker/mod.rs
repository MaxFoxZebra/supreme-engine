//! Job applications: one YAML file each, in the workspace's tracker folder.
//!
//! CVs are documents and applications are records, but both are the user's, so
//! both are plain files in the folder they own. An application is
//! tracker/acme-backend-engineer-3f9a1c2e.yaml, readable and editable in any
//! editor, and the workspace can sit in OneDrive, Dropbox, iCloud or Syncthing and
//! follow them from one computer to the next. A database file could not: a sync
//! client copies it whole, mid-write or from two machines at once, and the whole
//! tracker goes with it. With a file each, the worst a sync conflict can do is
//! leave two copies of one application, and the newer one is shown.
//!
//! What was read is kept in memory by each file's size, time and inode, so a list
//! reads only the files that changed.
//!
//! Two processes write here, the app and an AI client's MCP server. Every write
//! goes to a temporary file renamed into place, so a reader never sees half of
//! one, and every read-modify-write holds a lock (on this machine, outside the
//! workspace), so two status changes cannot both read the same history and drop
//! one of its entries.
//!
//! A workspace from before this kept its applications in applications.db. The
//! first read moves them out into files and the database into .trash.
//!
//! What cannot be read with certainty is not guessed at: [`Error::Unsure`].

pub mod files;
mod legacy;
pub mod lifecycle;
mod record;
pub mod report;
pub mod time;

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::{paths, py, yaml};
pub use files::DIR;
use files::{Files, Snapshot};
pub use record::{clean_match, clean_people, match_score, rescored, stored, waiting_round, Record};

pub const TRASH_DAYS: i64 = 30;

#[derive(Debug)]
pub enum Error {
    /// Something here is not as it should be, and nothing was done: what.
    Unsure(String),
    /// It is not for whoever asked to read or to change.
    Denied(String),
    /// What it is about is not there.
    Missing(String),
    /// What was asked for cannot be done, in words for whoever asked.
    Bad(String),
    Io(std::io::Error),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<yaml::Unsure> for Error {
    fn from(e: yaml::Unsure) -> Self {
        // Not even ruamel can read it: there is nobody left to ask.
        match e.1 {
            true => Error::Bad(e.0),
            false => Error::Unsure(e.0),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Unsure(s) | Error::Bad(s) | Error::Denied(s) | Error::Missing(s) => {
                f.write_str(s)
            }
            Error::Io(e) => e.fmt(f),
        }
    }
}

type Result<T> = std::result::Result<T, Error>;

fn no_such_job() -> Error {
    Error::Bad("No such job.".into())
}

pub struct Tracker {
    files: Files,
}

/// Which applications a list is of.
#[derive(Default)]
pub struct Filter<'a> {
    pub status: Option<&'a str>,
    pub q: Option<&'a str>,
    /// A node of the funnel.
    pub node: Option<&'a str>,
}

impl Tracker {
    /// `index_dir` is where the locks are: `index` in the app's data folder.
    pub fn new(index_dir: PathBuf) -> Self {
        Self {
            files: Files::new(index_dir),
        }
    }

    /// The tracker of this installation, if it has a data folder.
    pub fn here() -> Option<Self> {
        Some(Self::new(paths::app_data_dir()?.join("index")))
    }

    fn rows(&self, ws: &Path) -> Result<Vec<Record>> {
        let s = self.files.scan(ws)?;
        Ok(s.jobs.iter().map(|(_, r)| record::row(r)).collect())
    }

    pub fn list(&self, ws: &Path, f: &Filter) -> Result<Vec<Record>> {
        let mut rows = self.rows(ws)?;
        let nodes = lifecycle::nodes();
        if let Some(n) = f.node.and_then(|id| nodes.iter().find(|n| n.0 == id)) {
            rows.retain(|r| r["status"].as_str().is_some_and(|s| n.2.contains(&s)));
        }
        if let Some(s) = f.status.filter(|s| !s.is_empty()) {
            rows.retain(|r| r["status"] == *s);
        }
        if let Some(q) = f.q.filter(|q| !q.is_empty()) {
            let needle = caseless::default_case_fold_str(q);
            rows.retain(|r| {
                ["title", "company", "notes"].iter().any(|k| {
                    caseless::default_case_fold_str(&py::text(r.get(*k))).contains(&needle)
                })
            });
        }
        // Newest first; the same second keeps the folder's order.
        rows.sort_by_cached_key(|r| std::cmp::Reverse(py::text(r.get("updated_at"))));
        Ok(rows)
    }

    /// One application.
    pub fn get(&self, ws: &Path, id: &str) -> Result<Record> {
        let s = self.files.scan(ws)?;
        let (_, rec) = s.find(id).ok_or_else(no_such_job)?;
        Ok(record::row(rec))
    }

    /// A fingerprint of the folder, to notice a change made elsewhere.
    pub fn stamp(&self, ws: &Path) -> Result<String> {
        Ok(self.files.scan(ws)?.stamp())
    }

    /// The file an application is in, as the workspace names it.
    pub fn file_of(&self, ws: &Path, id: &str) -> Result<Option<String>> {
        let s = self.files.scan(ws)?;
        Ok(s.find(id).map(|(name, _)| format!("{DIR}/{name}")))
    }

    /// Put an application's file back as it once was, text and all.
    pub fn put_text(&self, ws: &Path, file: &str, text: &str) -> Result<()> {
        let _held = self.files.lock(ws)?;
        Ok(paths::write_whole(&ws.join(file), text)?)
    }

    /// `detect` names the language of a posting, for when nobody said.
    pub fn add(
        &self,
        ws: &Path,
        data: &Record,
        detect: impl FnOnce(&str) -> Option<String>,
    ) -> Result<Record> {
        let given = |k: &str| data.get(k).is_some_and(py::truthy);
        if !(given("title") && given("company")) {
            return Err(Error::Bad(
                "A job needs at least a title and a company.".into(),
            ));
        }
        let status = match py::text(data.get("status")) {
            s if s.is_empty() => "pending".to_string(),
            s => s,
        };
        record::known_status(&status)?;
        let now = time::now();
        let mut job = json!({
            "id": uuid::Uuid::new_v4().simple().to_string(),
            "created_at": now, "updated_at": now,
            "status_history": [{"status": status, "at": now}],
        });
        let job = job.as_object_mut().expect("an object above");
        for f in record::FIELDS {
            job.insert(f.into(), data.get(f).cloned().unwrap_or(Value::Null));
        }
        let tz = py::text(data.get("interview_tz"));
        record::valid_tz(&tz)?;
        job["interview_tz"] = if tz.is_empty() {
            Value::Null
        } else {
            json!(tz)
        };
        job["status"] = json!(status);
        if !given("salary_currency") {
            job["salary_currency"] = json!("EUR");
        }
        if !given("language") {
            let text = format!(
                "{} {}",
                py::text(data.get("title")),
                py::text(data.get("description"))
            );
            job["language"] = json!(detect(&text));
        }
        storable(job)?;
        let held = self.files.lock(ws)?;
        // Not into a folder that has something to move out of first.
        self.files.scan(ws)?;
        self.files.put(ws, &files::new_name(ws, job), job, &held)?;
        Ok(record::row(job))
    }

    /// Write whole applications as they are given, with the past they come
    /// with: the sample data.
    pub fn put_all(&self, ws: &Path, jobs: &[Record]) -> Result<()> {
        let held = self.files.lock(ws)?;
        for job in jobs {
            storable(job)?;
            self.files.put(ws, &files::new_name(ws, job), job, &held)?;
        }
        Ok(())
    }

    /// Set stored fields exactly as given: no history, no time stamped.
    pub fn set_stored(&self, ws: &Path, id: &str, fields: &Record) -> Result<Record> {
        let held = self.files.lock(ws)?;
        let s = self.files.scan(ws)?;
        let (name, rec) = s.find(id).ok_or_else(no_such_job)?;
        let mut rec = Record::clone(rec);
        for k in record::stored().filter(|k| *k != "id") {
            if let Some(v) = fields.get(k) {
                rec.insert(k.into(), v.clone());
            }
        }
        storable(&rec)?;
        self.files.put(ws, name, &rec, &held)?;
        Ok(record::row(&rec))
    }

    /// Change fields on one application, appending to its status history.
    ///
    /// `append_note` is not a field: it adds a dated line to `notes`, so an AI
    /// client can say why it changed something without being able to erase
    /// what the user typed.
    pub fn update(&self, ws: &Path, id: &str, data: &Record) -> Result<Record> {
        record::valid_tz(&py::text(data.get("interview_tz")))?;
        // Read, change and write under one lock, or two status changes both
        // read the same history and the second drops the first one's entry.
        let held = self.files.lock(ws)?;
        let s = self.files.scan(ws)?;
        let (name, cur) = s.find(id).ok_or_else(no_such_job)?;
        let mut new = changed(cur, data)?;
        if new.is_empty() {
            return Ok(record::row(cur));
        }
        new.insert("updated_at".into(), json!(time::now()));
        let mut rec = Record::clone(cur);
        rec.extend(new);
        storable(&rec)?;
        self.files.put(ws, name, &rec, &held)?;
        Ok(record::row(&rec))
    }

    /// Point every application to one company at the same logo. Returns how
    /// many there are.
    pub fn set_company_logo(&self, ws: &Path, company: &str, logo: &str) -> Result<usize> {
        let want = py::strip(company).to_lowercase();
        let held = self.files.lock(ws)?;
        let s = self.files.scan(ws)?;
        let mut n = 0;
        for (name, rec) in &s.jobs {
            if py::text(rec.get("company")).to_lowercase() != want {
                continue;
            }
            n += 1;
            if rec.get("logo") != Some(&json!(logo)) {
                let mut rec = Record::clone(rec);
                rec.insert("logo".into(), json!(logo));
                rec.insert("updated_at".into(), json!(time::now()));
                self.files.put(ws, name, &rec, &held)?;
            }
        }
        Ok(n)
    }

    /// Move an application to the workspace's trash. [`Tracker::restore`]
    /// brings it back as it was; after [`TRASH_DAYS`] it is gone for good.
    pub fn delete(&self, ws: &Path, id: &str) -> Result<()> {
        let held = self.files.lock(ws)?;
        let s = self.files.scan(ws)?;
        let Some((name, rec)) = s.find(id) else {
            return Ok(());
        };
        // Read before anything moves: a trash that cannot be read is left to
        // Python whole, not half done.
        let old = files::trash(ws)?;
        let mut rec = Record::clone(rec);
        rec.insert("deleted_at".into(), json!(time::now()));
        paths::write_whole(&ws.join(files::TRASH_DIR).join(name), record::to_yaml(&rec))?;
        remove(&ws.join(files::DIR).join(name))?;
        let cutoff = std::time::SystemTime::now()
            - std::time::Duration::from_secs(TRASH_DAYS as u64 * 86400);
        let cutoff = time::stamp(cutoff);
        for (f, t) in old {
            // Not the one just written, which may have taken an old one's name.
            if f.file_name().is_some_and(|n| n != name) && py::text(t.get("deleted_at")) < cutoff {
                remove(&f)?;
            }
        }
        drop(held);
        Ok(())
    }

    /// Put a deleted application back, with the id and history it had.
    pub fn restore(&self, ws: &Path, id: &str) -> Result<Record> {
        let held = self.files.lock(ws)?;
        let hit = files::trash(ws)?.into_iter().find(|(_, t)| t["id"] == *id);
        let Some((file, mut rec)) = hit else {
            return Err(Error::Bad(
                "That application is no longer in the trash.".into(),
            ));
        };
        rec.shift_remove("deleted_at");
        let s = self.files.scan(ws)?;
        let own = file.file_name().unwrap_or_default().to_string_lossy();
        let name = s.find(id).map_or(own.as_ref(), |(n, _)| n);
        self.files.put(ws, name, &rec, &held)?;
        remove(&file)?;
        Ok(record::row(&rec))
    }

    /// What is in the trash, newest first. One that is back in the list is
    /// left out.
    pub fn list_trash(&self, ws: &Path) -> Result<Vec<Value>> {
        let live: Snapshot = self.files.scan(ws)?;
        let mut out: Vec<Value> = files::trash(ws)?
            .iter()
            .filter(|(_, t)| live.find(&py::text(t.get("id"))).is_none())
            .map(|(_, t)| {
                json!({"id": t["id"], "company": t.get("company"), "title": t.get("title"),
                       "deleted_at": t.get("deleted_at")})
            })
            .collect();
        out.sort_by_cached_key(|t| std::cmp::Reverse(py::text(t.get("deleted_at"))));
        Ok(out)
    }

    pub fn alerts(&self, ws: &Path) -> Result<Value> {
        Ok(report::alerts(&self.list(ws, &Filter::default())?))
    }

    /// Node counts and flow volumes for the funnel, of the applications made
    /// on or after `since`, an ISO date.
    pub fn funnel(&self, ws: &Path, since: Option<&str>) -> Result<Value> {
        Ok(report::funnel(self.rows(ws)?, since))
    }

    /// Interviews and follow-ups as an iCalendar file; of one application,
    /// given its id.
    pub fn ics(&self, ws: &Path, id: Option<&str>) -> Result<String> {
        report::ics(&self.list(ws, &Filter::default())?, id)
    }

    /// Everything in one file, for a spreadsheet or another tracker.
    pub fn export(&self, ws: &Path, csv: bool) -> Result<String> {
        let rows = self.list(ws, &Filter::default())?;
        Ok(if csv {
            report::csv(&rows)
        } else {
            report::json(&rows)
        })
    }
}

/// Never write a file that would not read back.
fn storable(rec: &Record) -> Result<()> {
    record::expected_shape(rec).map_err(Error::Unsure)
}

fn remove(f: &Path) -> Result<()> {
    match std::fs::remove_file(f) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// The fields `data` changes on `cur`. Only ones that differ: reconciling a
/// mailbox gives the same interview time on every run, and writing it back
/// would move the application to the top of a list nothing changed in.
fn changed(cur: &Record, data: &Record) -> Result<Record> {
    let mut new: Record = Map::new();
    let differs = |k: &str, v: &Value| !record::same(Some(v), cur.get(k));
    for f in record::FIELDS {
        if let Some(v) = data.get(f).filter(|v| differs(f, v)) {
            new.insert(f.into(), v.clone());
        }
    }
    if let Some(p) = data.get("prep") {
        let p = record::clean_prep(p);
        if differs("prep", &p) {
            new.insert("prep".into(), p);
        }
    }
    if let Some(m) = data.get("match") {
        let m = record::clean_match(m)?;
        if differs("match", &m) {
            new.insert("match".into(), m);
        }
    }
    if let Some(p) = data.get("people") {
        let people = record::clean_people(p)?;
        // contact_email is what the mail matching reads: keep it the first
        // person's.
        let first = people
            .iter()
            .map(|p| &p["email"])
            .find(|e| py::truthy(e))
            .cloned()
            .unwrap_or(Value::Null);
        let people = Value::Array(people);
        if differs("people", &people) {
            new.insert("people".into(), people);
            if differs("contact_email", &first) && !new.contains_key("contact_email") {
                new.insert("contact_email".into(), first);
            }
        }
    }
    rounds(cur, data, &mut new)?;
    let note = py::text(data.get("append_note"));
    let note = py::strip(&note);
    if !note.is_empty() {
        let stamped = format!("[{}] {note}", time::today());
        let had = py::text(cur.get("notes"));
        let had = had.trim_end_matches(py::is_space);
        let notes = if had.is_empty() {
            stamped
        } else {
            format!("{had}\n{stamped}")
        };
        new.insert("notes".into(), json!(notes));
    }
    // A status change appends to the history rather than overwriting it; the
    // history is the whole point of the funnel.
    if let Some(to) = data.get("status").filter(|s| py::truthy(s)) {
        let was = cur.get("status").filter(|s| py::truthy(s));
        if to != was.unwrap_or(&json!("pending")) {
            record::known_status(&py::to_str(to))?;
            let mut hist = cur
                .get("status_history")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            hist.push(json!({"status": to, "at": time::now()}));
            new.insert("status_history".into(), Value::Array(hist));
        }
    }
    Ok(new)
}

/// Rounds carry the interview time: writing them moves interview_at to the
/// next one. Writing interview_at alone (the calendar, a mail reconcile)
/// moves that round, or adds one when none is waiting.
fn rounds(cur: &Record, data: &Record, new: &mut Record) -> Result<()> {
    let had = cur.get("rounds").filter(|r| py::truthy(r));
    let rounds = match (data.get("rounds"), data.get("interview_at"), had) {
        (Some(r), _, _) => record::clean_rounds(r)?,
        (None, Some(at), Some(had)) => {
            let mut rounds = had.as_array().cloned().unwrap_or_default();
            let at = py::text(Some(at));
            let at = py::head(&at, 16);
            let tz = py::text(data.get("interview_tz").or_else(|| cur.get("interview_tz")));
            let open = rounds
                .iter_mut()
                .filter_map(Value::as_object_mut)
                .find(|r| !r.get("outcome").is_some_and(py::truthy));
            if let Some(r) = open {
                r.insert("at".into(), json!(at));
                r.insert("tz".into(), json!(tz));
            } else if !at.is_empty() {
                rounds.push(json!({"kind": "", "at": at, "tz": tz}));
            }
            record::clean_rounds(&Value::Array(rounds))?
        }
        _ => return Ok(()),
    };
    if data.contains_key("rounds") {
        let (at, tz) = record::interview_of(&rounds);
        for (k, v) in [("interview_at", at), ("interview_tz", tz)] {
            if !record::same(Some(&v), cur.get(k)) && !new.contains_key(k) {
                new.insert(k.into(), v);
            }
        }
    }
    let rounds = Value::Array(rounds);
    if !record::same(Some(&rounds), cur.get("rounds")) {
        new.insert("rounds".into(), rounds);
    }
    Ok(())
}
