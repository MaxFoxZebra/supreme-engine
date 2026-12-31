//! Who last wrote each field of a CV, and what it changed from the one it was
//! copied from.
//!
//! Two different questions, which look the same on screen and are not. "Is
//! this line different from the base CV?" is worked out live from the two
//! documents, whoever changed it and whenever, and needs nothing stored but a
//! pointer to the base. "Who last wrote this line?" is history, and only a
//! record of the writes can answer it.
//!
//! The second needs care. An address like `cv.sections.experience[2]` is wrong
//! the moment an entry is inserted above it, so every edit also keeps an anchor
//! (section, entry title, key) and a hash of the value it wrote. It counts only
//! while it can be found again and the value is still the one it wrote.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::tracker::Error;
use crate::yaml::Doc;
use crate::{documents, paths, place, py, review, workspace};

pub const EDITS_FILE: &str = ".cvstudio-edits.json";
const KEEP: usize = 200;
const MAX_AGE: f64 = 60.0 * 60.0 * 24.0 * 30.0;
const VALUE_CHARS: usize = 300;

/// Where a field is: keys, and positions in lists.
pub type Field = Vec<Value>;

type Record = Map<String, Value>;

pub fn unsure<T>(why: &str) -> Result<T, Error> {
    Err(Error::Unsure(why.into()))
}

pub fn now() -> f64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs_f64()
}

/// A file of bookkeeping beside the documents, by document; empty, when it is
/// not what it should be.
pub fn sidecar(ws: &Path, name: &str) -> Result<Record, Error> {
    let empty = || Map::from_iter([("docs".to_string(), json!({}))]);
    let text = match fs::read(ws.join(name)) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(empty()),
        Err(e) => return Err(e.into()),
    };
    // Notes about the documents, never the documents: notes nobody can read
    // are started again.
    Ok(match serde_json::from_slice(&text).unwrap_or_default() {
        Value::Object(data) if data.get("docs").is_some_and(Value::is_object) => data,
        _ => empty(),
    })
}

/// What a sidecar has on one document, if anything.
pub fn about<'a>(book: &'a Record, rel: &str) -> Option<&'a Record> {
    book["docs"].get(rel)?.as_object()
}

pub fn write_sidecar(ws: &Path, name: &str, book: &Record) -> io::Result<()> {
    paths::write_whole(&ws.join(name), json!(book).to_string())
}

/// What the outline calls an entry.
pub fn title(entry: &Value, i: usize) -> String {
    let nth = format!("entry {}", i + 1);
    let Value::Object(e) = entry else {
        if !py::truthy(entry) {
            return nth;
        }
        let text = py::to_str(entry);
        let words = py::words(&text);
        let start = words[..words.len().min(4)].join(" ");
        return if start.is_empty() { nth } else { start };
    };
    let keys = [
        "company",
        "institution",
        "name",
        "title",
        "label",
        "position",
        "bullet",
    ];
    match keys
        .iter()
        .find_map(|k| e.get(*k).filter(|v| py::truthy(v)))
    {
        Some(v) => py::to_str(v),
        None => nth,
    }
}

/// The fields of a value, none when it is not one that has any.
pub fn fields(v: &Value) -> &Record {
    static NONE: std::sync::LazyLock<Record> = std::sync::LazyLock::new(Map::new);
    v.as_object().unwrap_or(&NONE)
}

/// The value at a path, nothing when it leads nowhere.
pub fn get_at<'a>(data: &'a Value, path: &[Value]) -> &'a Value {
    path.iter().fold(data, |node, k| match (node, k) {
        (Value::Array(_), Value::Number(n)) => &node[n.as_u64().unwrap_or(u64::MAX) as usize],
        (Value::Object(_), k) => &node[py::to_str(k)],
        _ => &Value::Null,
    })
}

/// The keys of either, in order, the first one's first.
pub fn keys<'a>(a: &'a Record, b: &'a Record) -> impl Iterator<Item = &'a String> {
    a.keys().chain(b.keys().filter(|k| !a.contains_key(*k)))
}

/// The fields at which two versions differ. A list is not followed through a
/// change of length: every place in it that differs is one.
fn changed(before: &Value, after: &Value, at: &[Value]) -> Result<Vec<Field>, Error> {
    let (a, b) = (fields(before), fields(after));
    let mut out = Vec::new();
    let with = |k: Value| at.iter().cloned().chain([k]).collect::<Field>();
    for k in keys(a, b) {
        let here = with(json!(k));
        match (&before[k], &after[k]) {
            (x @ Value::Object(_), y @ Value::Object(_)) => out.extend(changed(x, y, &here)?),
            (Value::Array(x), Value::Array(y)) => {
                for i in 0..x.len().max(y.len()) {
                    let nothing = &Value::Null;
                    let (p, q) = (x.get(i).unwrap_or(nothing), y.get(i).unwrap_or(nothing));
                    let here: Field = here.iter().cloned().chain([json!(i)]).collect();
                    if p.is_object() && q.is_object() {
                        out.extend(changed(p, q, &here)?);
                    } else if !py::eq(p, q) {
                        out.push(here);
                    }
                }
            }
            (x, y) if !py::eq(x, y) => out.push(here),
            _ => {}
        }
    }
    Ok(out)
}

/// The fields of the CV at which two versions of a document differ.
pub fn cv_changes(before: &Value, after: &Value) -> Result<Vec<Field>, Error> {
    let cv = |v| fields(v).get("cv").unwrap_or(&Value::Null);
    changed(cv(before), cv(after), &[json!("cv")])
}

pub fn key_of(path: &[Value]) -> String {
    let parts: Vec<String> = path.iter().map(py::to_str).collect();
    parts.join(".")
}

fn clip(v: &Value) -> String {
    let text = match v {
        Value::String(s) => s.clone(),
        v => py::json(v, false),
    };
    match py::head(&text, VALUE_CHARS) {
        short if short.len() < text.len() => format!("{short}…"),
        _ => text,
    }
}

/// Enough to find a field again after the entries around it have moved.
fn anchor(path: &[Value], data: &Value) -> Result<Option<Value>, Error> {
    let [cv, sections, name, at, rest @ ..] = path else {
        return Ok(None);
    };
    let Some(i) = at.as_u64().filter(|_| cv == "cv" && sections == "sections") else {
        return Ok(None);
    };
    let entry = title(get_at(data, &path[..4]), i as usize);
    let mut out = json!({"section": name, "entry": entry, "i": i});
    for (k, v) in ["key", "at"].iter().zip(rest) {
        out[k] = v.clone();
    }
    Ok(Some(out))
}

/// Whose doing a change to a document is.
#[derive(Clone, Copy, Debug)]
pub struct Author<'a> {
    /// "you", or an AI client's id.
    pub by: &'a str,
    /// What the client calls itself.
    pub agent: Option<&'a str>,
}

impl Author<'static> {
    pub const YOU: Self = Self {
        by: "you",
        agent: None,
    };
}

/// What is recorded beside the documents, to be added to and written back.
pub struct Edits(Record);

impl Edits {
    pub fn read(ws: &Path) -> Result<Self, Error> {
        Ok(Self(sidecar(ws, EDITS_FILE)?))
    }

    pub fn write(&self, ws: &Path) -> io::Result<()> {
        write_sidecar(ws, EDITS_FILE, &self.0)
    }

    /// The document this one was copied from.
    pub fn base_of(&self, rel: &str) -> Option<&str> {
        let base = about(&self.0, rel)?.get("base")?;
        base["path"].as_str().filter(|p| !p.is_empty())
    }

    /// The documents noted, by name.
    pub fn documents(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.0["docs"].as_object().into_iter().flatten()
    }

    /// Note something of a document under a name, in place of what was there.
    pub fn note(&mut self, rel: &str, name: &str, what: Value) {
        let doc = &mut self.0["docs"][rel];
        if !doc.is_object() {
            *doc = json!({});
        }
        doc[name] = what;
    }

    /// Where an edit's field is now, None if that cannot be trusted. Where it
    /// was, first: nothing has usually moved. Else by its anchor, which
    /// survives a reorder. Either way it has to still say what was written,
    /// or somebody has changed it since.
    pub fn refind(&self, edit: &Value, data: &Value) -> Result<Option<Field>, Error> {
        let Some(want) = edit["to_hash"].as_str() else {
            return Ok(None);
        };
        let is = |at: &Field| place::sha1_hex(&py::json(get_at(data, at), true))[..12] == *want;
        let field = edit["field"].as_array().cloned().unwrap_or_default();
        if is(&field) {
            return Ok(Some(field));
        }
        let anchor = &edit["anchor"];
        let section = vec![json!("cv"), json!("sections"), anchor["section"].clone()];
        if !anchor.is_object() {
            return Ok(None);
        }
        let entries = get_at(data, &section).as_array();
        for (i, entry) in entries.into_iter().flatten().enumerate() {
            if title(entry, i) != py::text(Some(&anchor["entry"])) {
                continue;
            }
            let mut at = section.clone();
            at.push(json!(i));
            let rest = ["key", "at"].map(|k| &anchor[k]);
            at.extend(rest.into_iter().filter(|v| !v.is_null()).cloned());
            if is(&at) {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }

    /// What is noted about one document; nothing of one not noted.
    pub fn about(&self, rel: &str) -> &Value {
        &self.0["docs"][rel]
    }

    /// Drop the documents that are no longer in the workspace, or the notes
    /// grow with everything ever deleted.
    pub fn forget_deleted(&mut self, ws: &Path) {
        if let Some(docs) = self.0["docs"].as_object_mut() {
            docs.retain(|rel, _| ws.join(rel).is_file());
        }
    }

    pub fn set_base_of(&mut self, rel: &str, base: &str) {
        self.note(rel, "base", json!({"path": base, "at": now()}));
    }

    /// A document renamed, or deleted: its notes go with it, and what named
    /// it names it as it is called now.
    pub fn moved(&mut self, old: &str, new: Option<&str>) {
        fn walk(v: &mut Value, old: &str, new: Option<&str>) {
            match v {
                Value::Object(o) => o.values_mut().for_each(|v| walk(v, old, new)),
                Value::Array(a) => a.iter_mut().for_each(|v| walk(v, old, new)),
                v if *v == *old => *v = json!(new),
                _ => {}
            }
        }
        if let Some(docs) = self.0["docs"].as_object_mut() {
            let notes = docs.shift_remove(old);
            if let (Some(notes), Some(new)) = (notes, new) {
                docs.insert(new.into(), notes);
            }
        }
        self.0.values_mut().for_each(|v| walk(v, old, new));
    }

    /// Note who changed which fields of a document, the newest edit of each
    /// field alone, with the value it held before anyone started on it.
    pub fn add(
        &mut self,
        who: Author,
        rel: &str,
        changes: &[Field],
        before: &Value,
        after: &Value,
        tool: &str,
    ) -> Result<(), Error> {
        let now = now();
        let mut log = match about(&self.0, rel).and_then(|d| d.get("edits")) {
            Some(Value::Array(log)) => log.clone(),
            _ => Vec::new(),
        };
        for field in changes {
            let value = get_at(after, field);
            let mut edit = json!({"at": now, "by": who.by, "tool": tool, "field": field});
            if let Some(agent) = who.agent {
                edit["agent"] = json!(agent);
            }
            if let Some(anchor) = anchor(field, after)? {
                edit["anchor"] = anchor;
            }
            edit["from"] = json!(clip(get_at(before, field)));
            edit["to"] = json!(clip(value));
            edit["to_hash"] = json!(place::sha1_hex(&py::json(value, true))[..12]);
            log.push(edit);
        }
        let at = |e: &Value| e["at"].as_f64().unwrap_or_default();
        let mut newest: Map<String, Value> = Map::new();
        for mut edit in log {
            if at(&edit) < now - MAX_AGE {
                continue;
            }
            let key = match &edit["field"] {
                Value::Array(path) => key_of(path),
                _ => String::new(),
            };
            if let Some(held) = newest.get(&key) {
                if at(&edit) < at(held) {
                    continue;
                }
                edit["from"] = held["from"].clone();
            }
            newest.insert(key, edit);
        }
        let mut all: Vec<Value> = newest.into_iter().map(|(_, e)| e).collect();
        all.sort_by(|a, b| at(a).total_cmp(&at(b)));
        all.drain(..all.len().saturating_sub(KEEP));
        let doc = &mut self.0["docs"][rel];
        if doc.is_null() {
            *doc = json!({});
        }
        doc["edits"] = json!(all);
        Ok(())
    }
}

/// Where a changed field is, in the words the outline uses.
pub fn place_of(path: &[Value], mine: &Value, theirs: &Value) -> String {
    let words = |v: &Value| py::to_str(v).replace('_', " ");
    if path.len() < 2 || path[0] != "cv" || path[1] != "sections" {
        let rest: Vec<String> = path.iter().skip(1).map(py::to_str).collect();
        return format!("Header · {}", rest.join(" › "));
    }
    let mut bits = Vec::new();
    if let Some(section) = path.get(2) {
        bits.push(py::capitalize(&words(section)));
    }
    if let Some(i) = path.get(3).and_then(Value::as_u64) {
        let entry = match get_at(mine, &path[..4]) {
            Value::Null => get_at(theirs, &path[..4]),
            entry => entry,
        };
        if entry.is_object() {
            bits.push(title(entry, i as usize));
        }
    }
    match path.get(4..).unwrap_or_default() {
        [] => {}
        [key, Value::Number(n)] if key == "highlights" => {
            bits.push(format!("bullet {}", n.as_u64().unwrap_or_default() + 1));
        }
        [key, ..] => bits.push(words(key)),
    }
    bits.join(" › ")
}

pub fn brief(v: &Value) -> Option<String> {
    Some(match v {
        Value::Null => return None,
        Value::Object(_) => title(v, 0),
        Value::Array(a) if a.len() == 1 => "1 item".into(),
        Value::Array(a) => format!("{} items", a.len()),
        v => {
            let text = py::to_str(v);
            let text = py::words(&text).join(" ");
            if text.chars().count() <= 160 {
                text
            } else {
                format!("{}…", py::head(&text, 157))
            }
        }
    })
}

/// A copy and the document it was copied from, to compare.
pub struct Copied {
    pub base: String,
    /// The base's text and the copy's, and both as read.
    pub then: String,
    pub now: String,
    pub theirs: Doc,
    pub mine: Doc,
}

impl Copied {
    /// None when it is not a copy, or one of the two is gone.
    pub fn read(ws: &Path, rel: &str, base: &str) -> Result<Option<Self>, Error> {
        let Some(at) = workspace::inside(ws, base)? else {
            return Ok(None);
        };
        let (now, then) = (documents::text(ws, rel)?, documents::text(ws, &at)?);
        let (Some(now), Some(then)) = (now, then) else {
            return Ok(None);
        };
        let (theirs, mine) = (documents::parse(&then)?, documents::parse(&now)?);
        Ok(Some(Self {
            base: base.into(),
            then,
            now,
            theirs,
            mine,
        }))
    }

    pub fn units(&self) -> Result<Vec<Value>, Error> {
        review::cv_units(&self.theirs.value, &self.mine.value)
    }

    pub fn sig(&self) -> String {
        review::signature(Some(&self.then), &self.now)
    }
}

/// What became of a field, by what it said and says.
pub fn kind(before: &Value, after: &Value) -> &'static str {
    match (before, after) {
        (Value::Null, _) => "added",
        (_, Value::Null) => "removed",
        _ => "changed",
    }
}

/// What a tailored CV changed from the one it was copied from: its own base,
/// which stays what it is when another document becomes the base CV.
pub fn base_diff(ws: &Path, rel: &str) -> Result<Value, Error> {
    let edits = Edits::read(ws)?;
    let base = edits.base_of(rel);
    let out = json!({"base": base, "missing": false, "changes": [], "design": [],
                     "units": [], "sig": null});
    let Some(base) = base else {
        return Ok(out);
    };
    let Some(two) = Copied::read(ws, rel, base)? else {
        let mut out = out;
        out["missing"] = json!(true);
        return Ok(out);
    };
    let (theirs, mine) = (&two.theirs.value, &two.mine.value);
    let mut changes = Vec::new();
    for f in cv_changes(theirs, mine)? {
        let (before, after) = (get_at(theirs, &f), get_at(mine, &f));
        changes.push(json!({
            "key": key_of(&f),
            "where": place_of(&f, mine, theirs),
            "kind": kind(before, after),
            "before": brief(before),
            "after": brief(after),
        }));
    }
    let mut design: Vec<String> = changed(&theirs["design"], &mine["design"], &[json!("design")])?
        .iter()
        .filter_map(|f| f.get(1).map(py::to_str))
        .collect();
    design.sort();
    design.dedup();
    Ok(
        json!({"base": two.base, "missing": false, "changes": changes, "design": design,
              "units": two.units()?, "sig": two.sig()}),
    )
}

/// Make a document the base CV, or, with None, none.
pub fn set_base(ws: &Path, path: Option<&str>) -> Result<(), Error> {
    let mut book = sidecar(ws, EDITS_FILE)?;
    match path {
        None => {
            book.shift_remove("base");
        }
        Some(path) => {
            let bad = |why: String| Err(Error::Bad(why));
            let Some(rel) = workspace::inside(ws, path)? else {
                return bad("path outside the workspace".into());
            };
            if !ws.join(&rel).is_file() {
                return bad(format!("There is no document at {path}."));
            }
            if rel.starts_with("letters/") {
                return bad("A cover letter cannot be the base CV.".into());
            }
            if !is_cv(&ws.join(&rel)) {
                return bad(format!("{path} is not a CV."));
            }
            book.insert("base".into(), json!({"path": rel, "at": now()}));
        }
    }
    Ok(write_sidecar(ws, EDITS_FILE, &book)?)
}

/// Text as Python reads it from a file: every line end is `\n`.
pub fn newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Whether a file is a CV rather than some other YAML, from its first 8,000
/// characters.
pub fn is_cv(file: &Path) -> bool {
    let Ok(data) = fs::read(file) else {
        return false;
    };
    let text: String = data.utf8_chunks().map(|c| c.valid()).collect();
    Regex::new(r"(?m)^cv:[\s\x1c-\x1f]*$")
        .expect("a pattern")
        .is_match(py::head(&newlines(&text), 8000))
}

/// The CV every tailored copy starts from.
#[derive(Debug, PartialEq)]
pub struct Base {
    pub path: String,
    /// When it was chosen, if it was.
    pub at: Value,
    pub exists: bool,
}

impl Base {
    pub fn json(&self) -> Value {
        json!({"path": self.path, "at": self.at, "missing": !self.exists})
    }
}

/// The base CV: the one chosen, or the only one that is nobody's copy. Two of
/// those are a choice nobody made, but tailoring a CV or translating it does
/// not make it any less the one the others came from.
pub fn base_cv(ws: &Path) -> Result<Option<Base>, Error> {
    let notes = sidecar(ws, EDITS_FILE)?;
    let base = fields(notes.get("base").unwrap_or(&Value::Null));
    if let Some(path) = base.get("path").and_then(Value::as_str) {
        if let Some(rel) = workspace::inside(ws, path)?.filter(|_| !path.is_empty()) {
            return Ok(Some(Base {
                path: path.into(),
                at: base.get("at").cloned().unwrap_or_default(),
                exists: ws.join(rel).exists(),
            }));
        }
    }
    let mut mine = Vec::new();
    for file in workspace::profile_files(ws).iter().filter(|f| is_cv(f)) {
        let rel = file.to_str().map(|name| workspace::inside(ws, name));
        mine.extend(rel.transpose()?.flatten());
    }
    let edits = Edits(notes);
    let from = |rel: &str| {
        let of = edits.about(rel)["translation"]["of"].as_str();
        of.or(edits.base_of(rel)).map(String::from)
    };
    let copied = |rel: &String| from(rel).is_some_and(|of| of != *rel && mine.contains(&of));
    let mut first = mine.iter().filter(|rel| !copied(rel));
    let (Some(only), None) = (first.next(), first.next()) else {
        return Ok(None);
    };
    Ok(Some(Base {
        path: only.clone(),
        at: Value::Null,
        exists: true,
    }))
}

/// Say which CV is the base while there is still only one it can be, before
/// another is written beside it that says nothing of where it came from.
pub fn keep_base(ws: &Path) -> Result<(), Error> {
    match base_cv(ws)? {
        Some(base) if base.at.is_null() => set_base(ws, Some(&base.path)),
        _ => Ok(()),
    }
}

/// A text's fingerprint, as a match keeps it.
pub fn fingerprint(text: &str) -> String {
    place::sha1_hex(text)[..12].to_string()
}

/// The base CV and a fingerprint of its text, when there is one.
pub fn base_fingerprint(ws: &Path) -> Result<Option<(String, Option<String>)>, Error> {
    let Some(Base {
        path, exists: true, ..
    }) = base_cv(ws)?
    else {
        return Ok(None);
    };
    let sig = match fs::read(place::real_path(&ws.join(&path))?) {
        Ok(data) => {
            let text = String::from_utf8_lossy(&data);
            Some(fingerprint(&newlines(&text)))
        }
        Err(_) => None,
    };
    Ok(Some((path, sig)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_is_the_one_chosen_or_the_only_one() {
        let ws = std::env::temp_dir().join(format!("cvs-base-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(ws.join("profile")).unwrap();
        let write = |name: &str, text: &str| fs::write(ws.join(name), text).unwrap();
        let base = || base_cv(&ws).unwrap().map(|b| (b.path, b.exists));
        assert_eq!(base(), None);
        write("profile/a.yaml", "cv:\r\n  name: A\r\n");
        write("profile/notes.yaml", "cv: none\n");
        assert_eq!(base(), Some(("profile/a.yaml".into(), true)));
        // The same text, whatever its line ends.
        let sig = |ws: &Path| base_fingerprint(ws).unwrap().unwrap().1.unwrap();
        assert_eq!(sig(&ws), fingerprint("cv:\n  name: A\n"));
        write("profile/b.yaml", "cv:\n  name: B\n");
        assert_eq!(base(), None);
        // A copy, a translation and a copy of a copy leave the first the base.
        write("profile/c.yaml", "cv:\n  name: C\n");
        write("profile/a.fr.yaml", "cv:\n  name: A\n");
        write(
            EDITS_FILE,
            r#"{"docs": {"profile/b.yaml": {"base": {"path": "profile/a.yaml"}},
                "profile/c.yaml": {"base": {"path": "profile/b.yaml"}},
                "profile/a.fr.yaml": {"translation": {"of": "profile/a.yaml"}}}}"#,
        );
        assert_eq!(base(), Some(("profile/a.yaml".into(), true)));
        for extra in ["profile/c.yaml", "profile/a.fr.yaml"] {
            fs::remove_file(ws.join(extra)).unwrap();
        }
        write(
            EDITS_FILE,
            r#"{"docs": {}, "base": {"path": "profile/b.yaml"}}"#,
        );
        assert_eq!(base(), Some(("profile/b.yaml".into(), true)));
        fs::remove_file(ws.join("profile/b.yaml")).unwrap();
        assert_eq!(base(), Some(("profile/b.yaml".into(), false)));
        assert_eq!(base_fingerprint(&ws).unwrap(), None);
        // Notes nobody can read are no notes.
        write(EDITS_FILE, "{");
        assert_eq!(base(), Some(("profile/a.yaml".into(), true)));
        write(EDITS_FILE, r#"{"docs": {}, "base": {"path": "../../x"}}"#);
        assert_eq!(base(), Some(("profile/a.yaml".into(), true)));
        fs::remove_dir_all(ws).unwrap();
    }
}
