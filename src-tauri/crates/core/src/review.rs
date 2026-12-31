//! What an AI client changed, kept until you have looked at it.
//!
//! The port of server/review.py, whose notes explain the idea. The MCP server
//! still writes the record, from Python; here it is shown and resolved. Making
//! a document out of the changes kept or undone needs ruamel, which keeps the
//! comments, so that is asked of the worker (see documents.rs).

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::provenance::{self, fields, keys, sidecar, title, unsure, write_sidecar, Edits};
use crate::tracker::Error;
use crate::{diff, documents, letters, place, py, workspace};

pub const FILE: &str = ".cvstudio-review.json";

type Record = Map<String, Value>;

/// What a resolve request was looking at, so that one made of a document that
/// has moved on since is refused.
pub fn signature(before: Option<&str>, now: &str) -> String {
    let raw = format!("{}\0\0{now}", before.unwrap_or("\0created"));
    place::sha1_hex(&raw)[..12].to_string()
}

/// What is waiting on a document, if it still exists.
pub fn entry(ws: &Path, rel: &str) -> Result<Option<Record>, Error> {
    let book = sidecar(ws, FILE)?;
    let e = provenance::about(&book, rel);
    Ok(e.filter(|_| ws.join(rel).is_file()).cloned())
}

/// Every document with changes waiting, and whose they are, for badges.
pub fn pending(ws: &Path) -> Result<Record, Error> {
    let book = sidecar(ws, FILE)?;
    let docs = book["docs"].as_object().into_iter().flatten();
    let there = docs.filter(|(rel, _)| ws.join(rel).is_file());
    let brief = |e: &Value| {
        let keys = ["by", "agent", "since", "at", "writes", "created"].iter();
        keys.map(|k| (k.to_string(), e[*k].clone())).collect()
    };
    Ok(there
        .map(|(rel, e)| (rel.clone(), Value::Object(brief(e))))
        .collect())
}

/// A document renamed or deleted takes its pending review with it.
pub fn moved(ws: &Path, old: &str, new: Option<&str>) -> Result<(), Error> {
    let mut book = sidecar(ws, FILE)?;
    let docs = book["docs"].as_object_mut().expect("checked when read");
    if let Some(e) = docs.shift_remove(old) {
        if let Some(new) = new {
            docs.insert(new.into(), e);
        }
        write_sidecar(ws, FILE, &book)?;
    }
    Ok(())
}

pub fn clear(ws: &Path, rel: &str) -> Result<(), Error> {
    let mut book = sidecar(ws, FILE)?;
    let docs = book["docs"].as_object_mut().expect("checked when read");
    if docs.shift_remove(rel).is_some() {
        write_sidecar(ws, FILE, &book)?;
    }
    Ok(())
}

/// Compare a document with `text` from now on.
pub fn set_before(ws: &Path, rel: &str, text: &str) -> Result<(), Error> {
    let mut book = sidecar(ws, FILE)?;
    if let Some(e @ Value::Object(_)) = book["docs"].get_mut(rel) {
        e["before"] = json!(text);
        e["created"] = json!(false);
        write_sidecar(ws, FILE, &book)?;
    }
    Ok(())
}

/// Note that an AI client changed a document, which held `before` until now.
///
/// `before` is None for a document the client created, or, with `base`, the
/// text of the document it was copied from as it was then: a copy is new, and
/// what it changed is what it says that its base did not. Only the first
/// write since the last review keeps its text; later ones add to the count.
pub fn checkpoint(
    ws: &Path,
    rel: &str,
    before: Option<&str>,
    who: provenance::Author,
    tool: &str,
    base: Option<&str>,
) -> Result<(), Error> {
    let mut book = sidecar(ws, FILE)?;
    let now = provenance::now();
    let docs = book["docs"].as_object_mut().expect("checked when read");
    let e = docs.entry(rel).or_insert_with(|| {
        let mut e = json!({"before": before, "created": before.is_none() || base.is_some(),
                           "since": now, "writes": 0, "tools": []});
        if let Some(base) = base {
            e["base"] = json!(base);
        }
        e
    });
    if !e.is_object() {
        return unsure("a review that is not a record");
    }
    e["at"] = json!(now);
    e["by"] = json!(who.by);
    if let Some(agent) = who.agent {
        e["agent"] = json!(agent);
    }
    e["writes"] = json!(e["writes"].as_i64().unwrap_or(0) + 1);
    let mut tools = e["tools"].as_array().cloned().unwrap_or_default();
    if !tools.contains(&json!(tool)) {
        tools.push(json!(tool));
        tools.drain(..tools.len().saturating_sub(8));
    }
    e["tools"] = json!(tools);
    Ok(write_sidecar(ws, FILE, &book)?)
}

/// The text a record keeps, None for a document made from nothing.
pub fn kept(e: &Record) -> Result<Option<&str>, Error> {
    match e.get("before") {
        Some(Value::String(s)) => Ok(Some(s)),
        None | Some(Value::Null) => Ok(None),
        Some(_) => unsure("a text that is not one"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tag {
    Same,
    Changed,
    Added,
    Removed,
}

impl Tag {
    fn name(self) -> &'static str {
        match self {
            Tag::Same => "eq",
            Tag::Changed => "chg",
            Tag::Added => "ins",
            Tag::Removed => "del",
        }
    }
}

type Step = (Tag, Option<usize>, Option<usize>);

/// Every item of either list, in order. Items are matched on their key; a run
/// replaced by another is paired off, so an edited paragraph reads as edited
/// and not as one removed and one added.
fn align(before: &[String], after: &[String], same: impl Fn(usize, usize) -> bool) -> Vec<Step> {
    let a: Vec<&str> = before.iter().map(String::as_str).collect();
    let b: Vec<&str> = after.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for op in diff::ops(&a, &b) {
        let both = op.i.len().min(op.j.len());
        for (i, j) in op.i.clone().zip(op.j.clone()) {
            let tag = if op.same && same(i, j) {
                Tag::Same
            } else {
                Tag::Changed
            };
            out.push((tag, Some(i), Some(j)));
        }
        out.extend(op.i.skip(both).map(|i| (Tag::Removed, Some(i), None)));
        out.extend(op.j.skip(both).map(|j| (Tag::Added, None, Some(j))));
    }
    out
}

fn label(known: &[(&str, &str)], key: &str) -> String {
    match known.iter().find(|(k, _)| *k == key) {
        Some((_, said)) => (*said).into(),
        None => worded(key),
    }
}

fn worded(key: &str) -> String {
    py::capitalize(&key.replace('_', " "))
}

// --- letters -------------------------------------------------------------------

const LETTER_FIELDS: [(&str, &str); 7] = [
    ("subject", "Subject"),
    ("to", "Addressed to"),
    ("place", "Written from"),
    ("date", "Date"),
    ("language", "Language"),
    ("looks_like", "Letterhead from"),
    ("letterhead", "Letterhead"),
];

fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("a pattern")
}

fn chunks(body: &str) -> Vec<String> {
    static BLANK: LazyLock<Regex> = LazyLock::new(|| pattern(r"\n[\s\x1c-\x1f]*\n"));
    BLANK
        .split(py::strip(body))
        .filter(|c| !py::strip(c).is_empty())
        .map(|c| c.trim_matches('\n').to_string())
        .collect()
}

/// A paragraph as the page prints it: its line breaks are not a change.
fn chunk_key(chunk: &str) -> String {
    static BULLET: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A[-*•][\s\x1c-\x1f]+"));
    let lines: Vec<&str> = chunk
        .split('\n')
        .map(py::strip)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.iter().all(|l| BULLET.is_match(l)) {
        let items: Vec<String> = lines
            .iter()
            .map(|l| format!("- {}", BULLET.replace(l, "")))
            .collect();
        return items.join("\n");
    }
    lines.join(" ")
}

fn letter_units(before: &str, now: &str) -> Result<Vec<Value>, Error> {
    let ((bm, bb), (am, ab)) = (letters::split(before), letters::split(now));
    let read = |m: Option<String>| documents::parse(&m.unwrap_or_default());
    let (bm, am) = (read(bm)?, read(am)?);
    bm.comparable(&am)?;
    // A header that is not one is no header.
    let none = Record::new();
    let (bm, am) = (
        bm.value.as_object().unwrap_or(&none),
        am.value.as_object().unwrap_or(&none),
    );
    let mut units = Vec::new();
    let known = LETTER_FIELDS.iter().map(|(k, _)| *k);
    let others = keys(bm, am)
        .map(String::as_str)
        .filter(|k| !["application", "company"].contains(k))
        .filter(|k| !LETTER_FIELDS.iter().any(|(f, _)| f == k));
    let nothing = &Value::Null;
    let blank = |v: &Value| match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    };
    for k in known.chain(others) {
        let (b, a) = (bm.get(k).unwrap_or(nothing), am.get(k).unwrap_or(nothing));
        if !py::eq(b, a) && !(blank(b) && blank(a)) {
            units.push(json!({"id": format!("meta:{k}"), "kind": "field",
                              "label": label(&LETTER_FIELDS, k), "before": b, "after": a}));
        }
    }
    let of = |body: &str| -> Vec<String> { chunks(body).iter().map(|c| chunk_key(c)).collect() };
    let (bk, ak) = (of(&bb), of(&ab));
    // Paragraphs of the letter as it is now, before this one: where a removed
    // one was taken from.
    let mut seen = 0;
    for (n, (tag, bi, ai)) in align(&bk, &ak, |_, _| true).into_iter().enumerate() {
        let at = seen;
        seen += usize::from(ai.is_some());
        let label = match tag {
            Tag::Same => continue,
            Tag::Changed => "Paragraph changed",
            Tag::Added => "Paragraph added",
            Tag::Removed => "Paragraph removed",
        };
        units.push(
            json!({"id": format!("body:{n}"), "kind": "para", "tag": tag.name(), "label": label,
                   "at": at, "before": bi.map(|i| &bk[i]), "after": ai.map(|i| &ak[i])}),
        );
    }
    Ok(units)
}

// --- CVs -----------------------------------------------------------------------

const HEADER_LABELS: [(&str, &str); 8] = [
    ("name", "Name"),
    ("headline", "Headline"),
    ("location", "Location"),
    ("email", "Email"),
    ("phone", "Phone"),
    ("website", "Website"),
    ("social_networks", "Social networks"),
    ("photo", "Photo"),
];
const TOP_LABELS: [(&str, &str); 4] = [
    ("design", "Design"),
    ("locale", "Language and dates"),
    ("settings", "Settings"),
    ("rendercv_settings", "Settings"),
];

fn entry_keys(list: &[Value]) -> Result<Vec<String>, Error> {
    let key = |(i, e): (usize, &Value)| {
        Ok(match e {
            Value::Object(_) => format!("t:{}", title(e, i)),
            e => format!("s:{}", py::json(e, true)),
        })
    };
    list.iter().enumerate().map(key).collect()
}

/// The ways a CV differs from another version, each something a person would
/// decide about: a field of the header, an entry, a section, a block.
pub fn cv_units(before: &Value, now: &Value) -> Result<Vec<Value>, Error> {
    let nothing = &Value::Null;
    let get = |m: &Record, k: &str| m.get(k).cloned().unwrap_or_default();
    let (b, a) = (fields(before), fields(now));
    let (bcv, acv) = (
        fields(b.get("cv").unwrap_or(nothing)),
        fields(a.get("cv").unwrap_or(nothing)),
    );
    let mut units = Vec::new();
    for k in keys(bcv, acv).filter(|k| *k != "sections") {
        let (x, y) = (get(bcv, k), get(acv, k));
        if !py::eq(&x, &y) {
            units.push(json!({"id": format!("cv:{k}"), "kind": "field",
                              "label": label(&HEADER_LABELS, k), "where": "Header",
                              "before": x, "after": y}));
        }
    }
    let none = Record::new();
    let sections = |cv: &Record| match cv.get("sections") {
        Some(Value::Object(s)) => s.clone(),
        _ => none.clone(),
    };
    let (bs, r#as) = (sections(bcv), sections(acv));
    for name in keys(&r#as, &bs) {
        let (x, y) = (get(&bs, name), get(&r#as, name));
        if py::eq(&x, &y) {
            continue;
        }
        let section = worded(name);
        let (Value::Array(bl), Value::Array(al)) = (&x, &y) else {
            let label = match (&x, &y) {
                (Value::Null, _) => "Section added",
                (_, Value::Null) => "Section removed",
                _ => "Section changed",
            };
            units.push(
                json!({"id": format!("sec:{name}"), "kind": "section", "label": label,
                       "where": section, "section": name, "before": x, "after": y}),
            );
            continue;
        };
        let steps = align(&entry_keys(bl)?, &entry_keys(al)?, |i, j| {
            py::eq(&bl[i], &al[j])
        });
        for (n, (tag, bi, ai)) in steps.into_iter().enumerate() {
            let label = match tag {
                Tag::Same => continue,
                Tag::Changed => "Changed",
                Tag::Added => "Added",
                Tag::Removed => "Removed",
            };
            let (e, i) = match (bi, ai) {
                (_, Some(i)) => (&al[i], i),
                (Some(i), None) => (&bl[i], i),
                (None, None) => continue,
            };
            let named = if e.is_object() {
                title(e, i)
            } else {
                section.clone()
            };
            units.push(
                json!({"id": format!("ent:{name}:{n}"), "kind": "entry", "tag": tag.name(),
                       "label": label, "where": format!("{section} › {named}"),
                       "section": name, "i": ai, "before": bi.map(|i| &bl[i]),
                       "after": ai.map(|i| &al[i])}),
            );
        }
    }
    for k in keys(b, a).filter(|k| *k != "cv") {
        let (x, y) = (get(b, k), get(a, k));
        if !py::eq(&x, &y) {
            units.push(json!({"id": format!("top:{k}"), "kind": "block",
                              "label": label(&TOP_LABELS, k), "where": "Document",
                              "before": x, "after": y}));
        }
    }
    Ok(units)
}

// --- a document with changes waiting -------------------------------------------

/// The changes waiting on a document, and what they are changes from.
pub struct Waiting {
    pub entry: Record,
    pub now: String,
    pub before: Option<String>,
    pub base: Option<String>,
    pub units: Vec<Value>,
}

impl Waiting {
    pub fn read(ws: &Path, rel: &str) -> Result<Option<Self>, Error> {
        let Some(entry) = entry(ws, rel)? else {
            return Ok(None);
        };
        let Some(now) = documents::text(ws, rel)? else {
            return Ok(None);
        };
        let is_letter = documents::is_letter(rel);
        let (mut before, mut base) = compared_with(ws, rel, &entry)?;
        let created = |what: &str| {
            vec![json!({"id": "created", "kind": "created", "label": format!("New {what}")})]
        };
        let new = if is_letter { "letter" } else { "CV" };
        let mut units = match &before {
            None => created(new),
            Some(before) if is_letter => letter_units(before, &now)?,
            Some(before) => {
                let (then, now) = (documents::parse(before)?, documents::parse(&now)?);
                cv_units(&then.value, &now.value)?
            }
        };
        if base.is_some() && units.is_empty() {
            // Copied and not changed yet: nothing differs, but it is still a
            // new document somebody else made.
            (before, base) = (None, None);
            units = created(new);
        }
        Ok(Some(Self {
            entry,
            now,
            before,
            base,
            units,
        }))
    }

    pub fn sig(&self) -> String {
        signature(self.before.as_deref(), &self.now)
    }

    fn json(&self) -> Value {
        let get = |k: &str| self.entry.get(k).cloned().unwrap_or_default();
        let is = |k: &str| self.entry.get(k).is_some_and(py::truthy);
        let tools = if is("tools") { get("tools") } else { json!([]) };
        json!({"by": get("by"), "agent": get("agent"), "since": get("since"), "at": get("at"),
               "writes": get("writes"), "tools": tools, "created": is("created"),
               "base": self.base, "sig": self.sig(), "units": self.units})
    }
}

/// What a review compares a document with, and the base when it is one: a
/// copy is compared with what it was copied from, as that was then.
fn compared_with(
    ws: &Path,
    rel: &str,
    e: &Record,
) -> Result<(Option<String>, Option<String>), Error> {
    let before = kept(e)?.map(String::from);
    if !e.get("created").is_some_and(py::truthy) || documents::is_letter(rel) {
        return Ok((before, None));
    }
    if before.is_some() {
        return match e.get("base") {
            None | Some(Value::Null) => Ok((before, None)),
            Some(Value::String(base)) => Ok((before, Some(base.clone()))),
            Some(_) => unsure("a base that is not a path"),
        };
    }
    let edits = Edits::read(ws)?;
    let Some(base) = edits.base_of(rel) else {
        return Ok((None, None));
    };
    let Some(at) = workspace::inside(ws, base)? else {
        return Ok((None, None));
    };
    let text = documents::text(ws, &at)?;
    let base = text.is_some().then(|| base.to_string());
    Ok((text, base))
}

/// The changes waiting on a document, as units to keep or undo; nothing once
/// everything has been changed back, by hand or otherwise.
pub fn payload(ws: &Path, rel: &str) -> Result<Value, Error> {
    match Waiting::read(ws, rel)? {
        Some(w) if w.units.is_empty() => {
            clear(ws, rel)?;
            Ok(Value::Null)
        }
        Some(w) => Ok(w.json()),
        None => Ok(Value::Null),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(units: &[Value]) -> Vec<&str> {
        units.iter().map(|u| u["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn a_letter_by_paragraph() {
        let before = "---\nsubject: Hi\nplace: ''\n---\nDear A,\n\nOne\nline.\n\nTwo.\n\nBye\n";
        let now =
            "---\nsubject: Hello\ndate: 2026-09-12\n---\nDear A,\n\nOne line.\n\nBye\n\n* a\n- b\n";
        let units = letter_units(before, now).unwrap();
        assert_eq!(
            ids(&units),
            ["meta:subject", "meta:date", "body:2", "body:4"]
        );
        assert_eq!(
            (&units[2]["tag"], &units[2]["at"]),
            (&json!("del"), &json!(2))
        );
        assert_eq!(units[3]["after"], "- a\n- b");
        assert_eq!(letters::split("no header\n").1, "no header");
    }

    #[test]
    fn a_cv_by_entry() {
        let cv = |jobs: Value, more: Value| {
            let mut cv = json!({"cv": {"name": "A", "sections": {"work_done": jobs}}});
            cv["cv"]
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            cv
        };
        let before = cv(
            json!([{"company": "X", "n": 1}, {"company": "Y"}]),
            json!({}),
        );
        let now = cv(
            json!([{"company": "X", "n": 2}, {"company": "Z"}, "text here"]),
            json!({"email": "a@b.c"}),
        );
        let units = cv_units(&before, &now).unwrap();
        assert_eq!(
            ids(&units),
            [
                "cv:email",
                "ent:work_done:0",
                "ent:work_done:1",
                "ent:work_done:2"
            ]
        );
        assert_eq!(units[1]["where"], "Work done › X");
        assert_eq!(units[3]["where"], "Work done › Work done");
        assert_eq!(cv_units(&now, &now).unwrap(), Vec::<Value>::new());
        // What was no CV had nothing in it.
        assert_eq!(cv_units(&json!([1]), &now).unwrap().len(), 3);
    }
}
