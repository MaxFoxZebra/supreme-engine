//! The documents of a workspace as a set: listing them, looking through them,
//! and making, renaming and deleting one.
//!
//! What is in a document is documents.rs's business. Here it is which there
//! are, and what else names one: the marks beside it, the application it was
//! sent with, the letters that look like it. A rename or a deletion changes
//! all of those.

use std::fs;
use std::path::Path;
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use regex::Regex;
use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

use crate::documents::{self, is_letter};
use crate::provenance::{self, Edits};
use crate::tracker::{time, Error, Filter, Record, Tracker};
use crate::{languages, letters, paths, place, py, review, workspace};

/// The CV a new workspace starts with, and "New CV" without one to copy.
pub const STARTER: &str = include_str!("starter.yaml");

/// A bullet as an earlier version of the starter had it.
const STARTER_BULLET: [&str; 2] = [
    "What you achieved, with its real number or a scope you can count",
    "An achievement with a number in it, because numbers get read first",
];

const SHOWN: usize = 8;

/// Why a document was not made, renamed or deleted.
pub enum Refused {
    /// It is not there.
    Gone,
    /// It leads outside the workspace.
    Outside,
    /// In words for the user.
    No(String),
    Failed(Error),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Refused::Gone => f.write_str("That document no longer exists."),
            Refused::Outside => f.write_str("path outside the workspace"),
            Refused::No(why) => f.write_str(why),
            Refused::Failed(e) => e.fmt(f),
        }
    }
}

impl<E: Into<Error>> From<E> for Refused {
    fn from(e: E) -> Self {
        match e.into() {
            Error::Bad(why) => Refused::No(why),
            e => Refused::Failed(e),
        }
    }
}

type Done<T> = Result<T, Refused>;

fn no<T>(why: impl Into<String>) -> Done<T> {
    Err(Refused::No(why.into()))
}

/// Seconds since 1970, as Python's `st_mtime`.
fn mtime(file: &Path) -> Option<f64> {
    let at = fs::metadata(file).and_then(|m| m.modified()).ok()?;
    let since = at.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_secs() as f64 + 1e-9 * f64::from(since.subsec_nanos()))
}

pub fn changed_at(file: &Path) -> Value {
    json!(mtime(file))
}

/// Who last worked on a document, when that was not you.
fn last_client(about: &Value) -> Value {
    let mut best: Option<&Value> = None;
    let at = |e: &Value| e["at"].as_f64().unwrap_or_default();
    for e in about["edits"].as_array().into_iter().flatten() {
        if matches!(e["by"].as_str(), None | Some("you")) {
            continue;
        }
        if best.is_none_or(|b| at(e) > at(b)) {
            best = Some(e);
        }
    }
    match best {
        Some(b) => json!({"by": b["by"], "at": b["at"], "agent": b["agent"]}),
        None => Value::Null,
    }
}

/// Every document, with who last worked on it: read off the bookkeeping, not
/// out of the documents, since the list wants a mark on a dozen of them and
/// none is open.
pub fn list(ws: &Path) -> Result<Vec<Value>, Error> {
    let edits = Edits::read(ws)?;
    let waiting = review::pending(ws)?;
    let mut out = Vec::new();
    for (rel, label, group) in workspace::document_files(ws) {
        let file = ws.join(&rel);
        let about = edits.about(&rel);
        // Not UTF-8, or gone since: listed as it is, without a language.
        let text = documents::text(ws, &rel).ok().flatten().unwrap_or_default();
        if is_letter(&rel) {
            let header = letters::header(&text);
            let looks = header.get("looks_like").cloned().unwrap_or_default();
            out.push(json!({
                "path": rel, "label": label, "group": group, "letter": true,
                "mtime": mtime(&file), "ai": last_client(about), "base": null,
                "lang": languages::code_of(&py::text(header.get("language"))),
                "translation_of": null, "looks_like": looks,
                "review": waiting.get(&rel),
            }));
            continue;
        }
        if !provenance::is_cv(&file) {
            continue;
        }
        let of = &about["translation"]["of"];
        let suffix = format!(".{}", py::to_str(&about["translation"]["lang"]));
        let label = match label.strip_suffix(&suffix) {
            Some(short) if py::truthy(of) => short,
            _ => &label,
        };
        out.push(json!({
            "path": rel, "label": label, "group": group,
            "mtime": mtime(&file), "ai": last_client(about),
            "base": about["base"]["path"],
            "lang": languages::of_file(&text),
            "translation_of": of,
            "review": waiting.get(&rel),
        }));
    }
    Ok(out)
}

/// Lower case without accents, one character for one, so that a place in the
/// folded text is a place in the text: "résumé" finds "resume".
fn fold(text: &str) -> Vec<char> {
    let one = |c: char| {
        let plain = std::iter::once(c).nfd().next().unwrap_or(c);
        plain.to_lowercase().next().unwrap_or(plain)
    };
    text.chars().map(one).collect()
}

fn find(text: &[char], word: &[char]) -> Option<usize> {
    text.windows(word.len()).position(|w| w == word)
}

/// Documents that hold every word of `q`, with the line around the first.
pub fn search(ws: &Path, q: &str) -> Result<Vec<Value>, Error> {
    let folded: String = fold(q).into_iter().collect();
    let words: Vec<Vec<char>> = py::words(&folded)
        .iter()
        .map(|w| w.chars().collect())
        .collect();
    let mut out = Vec::new();
    let Some(first) = words.first() else {
        return Ok(out);
    };
    for d in list(ws)? {
        let rel = d["path"].as_str().unwrap_or_default();
        let Some(text) = documents::text(ws, rel).ok().flatten() else {
            continue;
        };
        let folded = fold(&text);
        let Some(at) = find(&folded, first) else {
            continue;
        };
        if !words.iter().all(|w| find(&folded, w).is_some()) {
            continue;
        }
        let text: Vec<char> = text.chars().collect();
        out.push(json!({
            "path": d["path"], "label": d["label"], "group": d["group"],
            "line": line_around(&text, at),
        }));
        if out.len() == SHOWN {
            break;
        }
    }
    Ok(out)
}

/// The line a place is in, short enough for a list and with the place in view.
fn line_around(text: &[char], at: usize) -> String {
    let start = text[..at]
        .iter()
        .rposition(|c| *c == '\n')
        .map_or(0, |n| n + 1);
    let end = text[at..]
        .iter()
        .position(|c| *c == '\n')
        .map_or(text.len(), |n| at + n);
    let line: String = text[start..end].iter().collect();
    let mut line = py::strip(&line);
    // A YAML list item or a Markdown bullet: the words, not the dash.
    if let Some(rest) = line.strip_prefix(['-', '*']) {
        if rest.starts_with(py::is_space) {
            line = rest.trim_start_matches(py::is_space);
        }
    }
    let long: Vec<char> = line.chars().collect();
    if long.len() <= 140 {
        return line.into();
    }
    let cut = (at - start).saturating_sub(60).min(long.len());
    let shown: String = long[cut..(cut + 130).min(long.len())].iter().collect();
    let before = if cut > 0 { "…" } else { "" };
    format!("{before}{}…", py::strip(&shown))
}

/// A document's name as typed, without what a file name cannot hold.
pub fn clean_name(raw: &str) -> String {
    let keep = |c: &char| place::is_alnum(*c) || matches!(c, '-' | '_' | ' ');
    let kept: String = raw.chars().filter(keep).collect();
    py::strip(&kept).into()
}

/// The file at a path the interface gives.
fn existing(ws: &Path, raw: &str) -> Done<String> {
    match workspace::inside(ws, raw)? {
        None => Err(Refused::Outside),
        Some(rel) if ws.join(&rel).is_file() => Ok(rel),
        Some(_) => Err(Refused::Gone),
    }
}

/// A new document: a copy of `from`, or the starter CV.
pub fn create(ws: &Path, name: &str, letter: bool, from: Option<&str>) -> Done<Value> {
    let name = clean_name(name);
    if name.is_empty() {
        return no("Please give it a name.");
    }
    let folder = if letter { "letters" } else { "profile" };
    let ext = if from.is_some_and(is_letter) {
        ".md"
    } else {
        ".yaml"
    };
    let Some(rel) = workspace::inside(ws, &format!("{folder}/{name}{ext}"))? else {
        return Err(Refused::Outside);
    };
    if ws.join(&rel).exists() {
        return Ok(Value::Null);
    }
    match from {
        None => documents::write(ws, &rel, STARTER)?,
        Some(from) => {
            let from = existing(ws, from)?;
            let text = documents::text(ws, &from)?.ok_or(Refused::Gone)?;
            documents::write(ws, &rel, &text)?;
            lineage(ws, &rel, &from)?;
        }
    }
    Ok(json!({"ok": true, "path": rel}))
}

/// Remember which document this one was copied from.
pub fn lineage(ws: &Path, rel: &str, base: &str) -> Result<(), Error> {
    let mut edits = Edits::read(ws)?;
    edits.forget_deleted(ws);
    edits.set_base_of(rel, base);
    Ok(edits.write(ws)?)
}

/// Rename a CV or a letter where it is, keep a translation's language in its
/// name (my-cv.fr.yaml stays .fr), and point everything that named it at it.
pub fn rename(t: &Tracker, ws: &Path, raw: &str, name: &str) -> Done<Value> {
    static LANGUAGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^.+(\.[a-z]{2}(?:-[a-z]{2})?)$").expect("a pattern"));
    let was = existing(ws, raw)?;
    let clean = clean_name(name);
    if clean.is_empty() {
        return no("Please give it a name.");
    }
    let (folder, file) = was.rsplit_once('/').unwrap_or(("", &was));
    let dot = file.rfind('.').filter(|at| *at > 0).unwrap_or(file.len());
    let (stem, ext) = file.split_at(dot);
    let edits = Edits::read(ws)?;
    let suffix = match LANGUAGE.captures(stem) {
        Some(m) if py::truthy(&edits.about(&was)["translation"]) => m[1].to_string(),
        _ => String::new(),
    };
    let named = format!("{clean}{suffix}{ext}");
    let now = match folder {
        "" => named.clone(),
        folder => format!("{folder}/{named}"),
    };
    if now == was {
        return Ok(json!({"ok": true, "path": was}));
    }
    let (from, to) = (ws.join(&was), ws.join(&now));
    // my-cv to My-CV is one file on the systems Windows and macOS use, and a
    // rename all the same.
    if to.exists() && !place::same_file(&to, &from) {
        return no(format!("Something called {named} already exists."));
    }
    let jobs = named_by(t, ws, &was, Some(&now))?;
    fs::rename(&from, &to)?;
    repoint(t, ws, &was, Some(&now), jobs);
    Ok(json!({"ok": true, "path": now, "was": was}))
}

/// Move a CV or a letter to the workspace's trash and detach it from its
/// application. The base CV, and one other languages are translated from, are
/// refused: both would leave something pointing at nothing.
pub fn delete(t: &Tracker, ws: &Path, raw: &str) -> Done<Value> {
    let rel = existing(ws, raw)?;
    if provenance::base_cv(ws)?.is_some_and(|b| b.path == rel) {
        return no(
            "This is the base CV, which every tailored CV is copied from. \
                   Choose another base first, on Documents.",
        );
    }
    let mut others: Vec<String> = list(ws)?
        .iter()
        .filter(|d| d["translation_of"] == *rel)
        .map(|d| py::to_str(&d["lang"]))
        .collect();
    others.sort();
    if !others.is_empty() {
        return no(format!(
            "Other languages are translated from it ({}). Delete those first.",
            others.join(", ")
        ));
    }
    let jobs = named_by(t, ws, &rel, None)?;
    let trashed = trash(ws, &rel)?;
    repoint(t, ws, &rel, None, jobs);
    Ok(json!({"ok": true, "trashed": trashed}))
}

/// Move a file to the trash, under a name no other has there.
pub fn trash(ws: &Path, rel: &str) -> Result<String, Error> {
    fs::create_dir_all(ws.join(".trash"))?;
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let stamp: String = time::now()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    let stamp = format!("{}-{}", &stamp[..8], &stamp[8..]);
    let mut to = format!(".trash/{stamp}-{name}");
    let mut n = 1;
    while ws.join(&to).exists() {
        n += 1;
        to = format!(".trash/{stamp}-{n}-{name}");
    }
    fs::rename(ws.join(rel), ws.join(&to))?;
    Ok(to)
}

/// Point everything that named `old` at `new`, or at nothing. The document
/// has moved by now, so one of these failing does not stop the others.
fn repoint(t: &Tracker, ws: &Path, old: &str, new: Option<&str>, jobs: Vec<(String, Record)>) {
    let lost = |what: &str, done: Result<(), Error>| {
        if let Err(e) = done {
            eprintln!("{what} still name {old}: {e}");
        }
    };
    lost(
        "the marks",
        Edits::read(ws).and_then(|mut edits| {
            edits.moved(old, new);
            Ok(edits.write(ws)?)
        }),
    );
    for (id, changes) in jobs {
        lost("an application", t.update(ws, &id, &changes).map(|_| ()));
    }
    for (rel, _, _) in workspace::document_files(ws) {
        if is_letter(&rel) {
            lost("a letter", repoint_letter(ws, &rel, old, new));
        }
    }
    lost("the changes to review", review::moved(ws, old, new));
}

/// The applications that name a document, and what to write in each. Asked
/// before it moves: a tracker that cannot be read is found out in time.
fn named_by(
    t: &Tracker,
    ws: &Path,
    old: &str,
    new: Option<&str>,
) -> Result<Vec<(String, Record)>, Error> {
    let changes = |j: &Record| -> Record {
        let named = ["cv_path", "letter_path"].iter();
        let named = named.filter(|k| j.get(**k).is_some_and(|v| *v == *old));
        named.map(|k| (k.to_string(), json!(new))).collect()
    };
    let jobs = t.list(ws, &Filter::default())?;
    let jobs = jobs.iter().map(|j| (py::to_str(&j["id"]), changes(j)));
    Ok(jobs.filter(|(_, c)| !c.is_empty()).collect())
}

/// Only the lines that name it change: the rest of a letter's header is as
/// its writer left it.
fn repoint_letter(ws: &Path, rel: &str, old: &str, new: Option<&str>) -> Result<(), Error> {
    let Some(text) = documents::text(ws, rel)? else {
        return Ok(());
    };
    if let Some(text) = letters::renamed(&text, old, new) {
        documents::write(ws, rel, &text)?;
    }
    Ok(())
}

/// Create a workspace's folders, and its first CV. Whether it is new.
pub fn bootstrap(ws: &Path) -> Result<bool, Error> {
    let mut new = !ws.exists();
    for folder in ["profile", "applications", "tracker", "letters", "assets"] {
        fs::create_dir_all(ws.join(folder))?;
    }
    if workspace::profile_files(ws).is_empty() {
        documents::write(ws, "profile/my-cv.yaml", STARTER)?;
        // The one moment the base is not a guess: it is the only CV there
        // is, and the app put it there.
        provenance::set_base(ws, Some("profile/my-cv.yaml"))?;
        new = true;
    }
    Ok(new)
}

/// Whether the base CV is still the one the app wrote. The welcome is about
/// that, and not about this being the first launch: setting up can take two.
pub fn starter_untouched(ws: &Path) -> bool {
    let Ok(Some(base)) = provenance::base_cv(ws) else {
        return false;
    };
    let Ok(Some(text)) = documents::text(ws, &base.path) else {
        return false;
    };
    text == STARTER || text == STARTER.replace(STARTER_BULLET[0], STARTER_BULLET[1])
}

/// What changed in the workspace, cheaply enough to ask every few seconds:
/// how the app notices that an AI client, or a sync client, was here.
pub fn pulse(t: &Tracker, ws: &Path, scans: Option<String>) -> Value {
    let docs: Map<String, Value> = workspace::document_files(ws)
        .into_iter()
        .filter_map(|(rel, _, _)| Some((rel.clone(), json!(mtime(&ws.join(&rel))?))))
        .collect();
    json!({
        "docs": docs,
        "mcp": activity(ws),
        "jobs": t.stamp(ws).ok(),
        "edits": mtime(&ws.join(provenance::EDITS_FILE)),
        "review": mtime(&ws.join(review::FILE)),
        "scans": scans,
    })
}

pub const ACTIVITY_FILE: &str = ".cvstudio-mcp.json";

/// The latest calls an AI client made, and when each was last heard from:
/// the only honest evidence that one is wired up.
pub fn activity(ws: &Path) -> Value {
    let log = fs::read(ws.join(ACTIVITY_FILE)).ok();
    let log: Option<Vec<Value>> = log.and_then(|l| serde_json::from_slice(&l).ok());
    let log = log.unwrap_or_default();
    let mut seen = Map::new();
    for e in &log {
        if let Some(who) = e["by"].as_str().filter(|w| !w.is_empty()) {
            seen.insert(
                who.into(),
                json!({"at": e["at"], "agent": e["agent"], "tool": e["tool"], "version": e["version"]}),
            );
        }
    }
    let recent: Vec<&Value> = log.iter().rev().take(8).collect();
    json!({"last": log.last(), "recent": recent, "seen": seen})
}

/// Note a call an AI client made, for the app to show. The last twenty.
pub fn note_activity(ws: &Path, entry: Value) {
    let file = ws.join(ACTIVITY_FILE);
    let log = fs::read(&file).ok();
    let log: Option<Vec<Value>> = log.and_then(|l| serde_json::from_slice(&l).ok());
    let mut log = log.unwrap_or_default();
    log.push(entry);
    log.drain(..log.len().saturating_sub(20));
    if let Err(e) = paths::write_whole(&file, json!(log).to_string()) {
        eprintln!("activity: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_with_the_word_in_view() {
        let find_in = |text: &str, word: &str| {
            let w: Vec<char> = word.chars().collect();
            let at = find(&fold(text), &w).unwrap();
            line_around(&text.chars().collect::<Vec<_>>(), at)
        };
        assert_eq!(
            find_in("a\n  - Mon résumé ici\nb", "resume"),
            "Mon résumé ici"
        );
        assert_eq!(find_in("-5 degrees", "degrees"), "-5 degrees");
        let long = format!("{} needle {}", "x".repeat(100), "y".repeat(100));
        let shown = find_in(&long, "needle");
        assert!(shown.starts_with('…') && shown.ends_with('…') && shown.contains("needle"));
        assert!(fold("İŒÉ").len() == 3);
    }

    #[test]
    fn a_new_workspace_and_its_documents() {
        let ws = std::env::temp_dir().join(format!("cvs-lib-{}", uuid::Uuid::new_v4()));
        let t = Tracker::new(ws.join("index"));
        assert!(bootstrap(&ws).unwrap());
        assert!(!bootstrap(&ws).unwrap());
        assert!(starter_untouched(&ws));
        let said = |d: Done<Value>| match d {
            Ok(v) => py::to_str(&v["path"]),
            Err(Refused::Gone) => "gone".into(),
            Err(Refused::Outside) => "outside".into(),
            Err(Refused::No(why)) => why,
            Err(Refused::Failed(e)) => panic!("{e}"),
        };
        let base = "profile/my-cv.yaml";
        assert_eq!(
            said(create(&ws, "Côté / Ops", false, Some(base))),
            "profile/Côté  Ops.yaml"
        );
        assert_eq!(
            said(create(&ws, " / ", false, None)),
            "Please give it a name."
        );
        assert_eq!(said(create(&ws, "x", false, Some("../y.yaml"))), "outside");
        assert!(create(&ws, "my-cv", false, None).is_ok_and(|v| v.is_null()));
        assert_eq!(
            said(rename(&t, &ws, "profile/Côté  Ops.yaml", "Ops")),
            "profile/Ops.yaml"
        );
        assert_eq!(
            said(rename(&t, &ws, "profile/Ops.yaml", "my-cv")),
            "Something called my-cv.yaml already exists."
        );
        // By name: Windows and the others do not sort them the same way.
        let all = list(&ws).unwrap();
        let ops = all.iter().find(|d| d["path"] == "profile/Ops.yaml");
        assert_eq!(ops.unwrap()["base"], base);
        assert_eq!(said(delete(&t, &ws, "profile/none.yaml")), "gone");
        assert!(said(delete(&t, &ws, base)).starts_with("This is the base CV"));
        assert!(delete(&t, &ws, "profile/Ops.yaml").is_ok());
        assert_eq!(list(&ws).unwrap().len(), 1);
        fs::remove_dir_all(ws).unwrap();
    }
}
