//! A CV in several languages.
//!
//! A translation is a second document, saved beside its source as
//! `<stem>.<code>.yaml` and linked to it in the sidecar with a copy of what
//! the source said when it was translated. That copy is what lets the
//! translation say what it is missing when the source moves on: the source
//! now against the source then, never a guess about the translated text. The
//! copy itself, with its dates and section titles in the new language, is the
//! worker's to write, whose YAML library keeps a file's comments.

use std::path::Path;

use serde_json::{json, Map, Value};

use crate::provenance::{
    brief, cv_changes, get_at, key_of, kind, now, place_of, unsure, Edits, Field,
};
use crate::tracker::Error;
use crate::worker::Worker;
use crate::{documents, languages, py, workspace};

/// What a document is a translation of, as recorded, if it is one.
fn link<'a>(edits: &'a Edits, rel: &str) -> Option<&'a Value> {
    let link = &edits.about(rel)["translation"];
    link["of"].as_str().filter(|of| !of.is_empty())?;
    Some(link)
}

fn source(link: &Value) -> &str {
    link["of"].as_str().unwrap_or_default()
}

/// The translations of a document that are still there: path and language.
pub fn of(ws: &Path, edits: &Edits, rel: &str) -> Vec<(String, Value)> {
    let mut all: Vec<_> = edits
        .documents()
        .filter(|(p, d)| d["translation"]["of"] == *rel && ws.join(p).is_file())
        .map(|(p, d)| (p.clone(), d["translation"]["lang"].clone()))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn language(ws: &Path, rel: &str) -> Result<&'static str, Error> {
    let text = documents::text(ws, rel)?;
    Ok(text.map_or("en", |t| languages::of_file(&t)))
}

/// A document, its source if it is a translation, and the source's other
/// translations: the set a language switch moves between.
pub fn family(ws: &Path, rel: &str) -> Result<Value, Error> {
    let edits = Edits::read(ws)?;
    let root = link(&edits, rel).map_or(rel, source);
    let mut members = vec![json!({"path": root, "lang": language(ws, root)?, "source": true})];
    for (path, lang) in of(ws, &edits, root) {
        members.push(json!({"path": path, "lang": lang, "source": false}));
    }
    Ok(json!({"source": root, "members": members}))
}

fn cv_of(ws: &Path, rel: &str) -> Result<Option<Value>, Error> {
    let text = documents::text(ws, rel)?;
    Ok(match text {
        Some(text) => Some(documents::parse(&text)?.value),
        None => None,
    })
}

/// Where a field of the source is in a translation whose sections were
/// renamed.
fn here(field: &Field, link: &Value) -> Field {
    let mut at = field.clone();
    if at.len() > 2 && at[0] == "cv" && at[1] == "sections" {
        if let Some(name) = at[2].as_str().and_then(|k| link["keys"].get(k)) {
            at[2] = name.clone();
        }
    }
    at
}

/// What the source changed since this translation was last brought up to
/// date, field by field, with what the translation says there now. Null for
/// what is not a translation.
pub fn drift(ws: &Path, rel: &str) -> Result<Value, Error> {
    let edits = Edits::read(ws)?;
    let Some(link) = link(&edits, rel) else {
        return Ok(Value::Null);
    };
    let mut out = json!({
        "of": link["of"], "lang": link["lang"], "from_lang": link["from_lang"],
        "synced_at": link["synced_at"], "missing": false, "changes": [],
    });
    let (src, mine) = (cv_of(ws, source(link)), cv_of(ws, rel));
    let (src, mine) = match (src, mine) {
        (Ok(Some(src)), Ok(Some(mine))) => (src, mine),
        (Ok(None), _) | (_, Ok(None)) => {
            out["missing"] = json!(true);
            return Ok(out);
        }
        // Caught in the middle of an edit: nothing said, rather than
        // something wrong.
        _ => return Ok(out),
    };
    let then = json!({"cv": link["synced"]});
    let mut changes = Vec::new();
    for f in cv_changes(&then, &src)? {
        let (before, after) = (get_at(&then, &f), get_at(&src, &f));
        let here = here(&f, link);
        changes.push(json!({
            "key": key_of(&here),
            "source_key": key_of(&f),
            "where": place_of(&f, &src, &then),
            "kind": kind(before, after),
            "before": brief(before),
            "after": brief(after),
            "translation": brief(get_at(&mine, &here)),
        }));
    }
    out["changes"] = json!(changes);
    Ok(out)
}

/// Say a translation now covers everything its source says.
pub fn mark_current(ws: &Path, rel: &str) -> Result<Value, Error> {
    let mut edits = Edits::read(ws)?;
    let Some(mut link) = link(&edits, rel).cloned() else {
        return Err(Error::Bad(format!("{rel} is not a translation.")));
    };
    let of = source(&link).to_string();
    let Some(src) = cv_of(ws, &of)? else {
        return Err(Error::Bad(format!("There is no document at {of}.")));
    };
    link["synced"] = src["cv"].clone();
    link["synced_at"] = json!(now());
    edits.note(rel, "translation", link);
    edits.write(ws)?;
    Ok(json!({"ok": true, "path": rel, "of": of}))
}

fn text(ws: &Path, rel: &str) -> Result<String, Error> {
    documents::text(ws, rel)?.ok_or_else(|| Error::Bad(format!("There is no document at {rel}.")))
}

fn printable(code: &str) -> Result<&'static str, Error> {
    languages::english(code)
        .ok_or_else(|| Error::Bad(format!("CV Studio cannot print a CV in '{code}'.")))
}

/// Write the scaffold of a CV in another language: its locale set, the
/// section titles CV Studio knows translated, and nothing else changed. What
/// was written, and what is left to do.
pub fn add(ws: &Path, worker: &Worker, rel: &str, code: &str) -> Result<Value, Error> {
    let bad = |why: String| Err(Error::Bad(why));
    let english = printable(code)?;
    let mut edits = Edits::read(ws)?;
    // From the source, not from another translation of it.
    let of_it = link(&edits, rel).map_or(rel, source).to_string();
    let from = text(ws, &of_it)?;
    let lang = languages::of_file(&from);
    if code == lang {
        return bad(format!("{of_it} is already in {english}."));
    }
    if let Some((other, _)) = of(ws, &edits, &of_it).iter().find(|(_, l)| l == code) {
        return bad(format!("{of_it} already has a {english} version: {other}."));
    }
    let Some((stem, ext)) = of_it.rsplit_once('.') else {
        return unsure("a CV with no extension");
    };
    let bare = match stem.rsplit_once('.') {
        Some((bare, l)) if l.len() == 2 && l.bytes().all(|b| b.is_ascii_lowercase()) => bare,
        _ => stem,
    };
    let dest = format!("{bare}.{code}.{ext}");
    if ws.join(&dest).exists() {
        return bad(format!("{dest} already exists."));
    }
    let mut made = worker.call("translate", &json!({"text": from, "code": code}))?;
    let Some(new) = made["text"].as_str() else {
        return unsure("a translation that is not text");
    };
    documents::write(ws, &dest, new)?;
    let synced = documents::parse(&from)?.value["cv"].take();
    let at = now();
    edits.note(
        &dest,
        "translation",
        json!({"of": of_it, "lang": code, "from_lang": lang, "at": at,
               "keys": made["renamed"], "synced": synced, "synced_at": at}),
    );
    edits.write(ws)?;
    let mut out = json!({"path": dest, "of": of_it, "lang": code, "from_lang": lang,
                         "sections_titled": made["renamed"].take(),
                         "sections_to_title": made["kept"].take()});
    if made["font"].is_object() {
        out["font"] = made["font"].take();
    }
    Ok(out)
}

/// Print a CV in another language: its locale, and nothing else. Dates, month
/// names and "present" follow; the text stays as written.
pub fn set_language(ws: &Path, worker: &Worker, rel: &str, code: &str) -> Result<Value, Error> {
    printable(code)?;
    let made = worker.call("locale", &json!({"text": text(ws, rel)?, "code": code}))?;
    let Some(new) = made["text"].as_str() else {
        return unsure("a CV that is not text");
    };
    documents::write(ws, rel, new)?;
    Ok(json!({"path": rel, "lang": code}))
}

/// Who last wrote each field of a document, and how it differs from the one
/// it was copied from. Never written into the file itself.
pub fn marks(ws: &Path, rel: &str, data: &Value) -> Result<Value, Error> {
    let edits = Edits::read(ws)?;
    let mut fields_ = Map::new();
    let (mut last, mut last_ai) = (Value::Null, Value::Null);
    let at = |e: &Value| e["at"].as_f64().unwrap_or_default();
    let log = edits.about(rel)["edits"].as_array();
    for e in log.into_iter().flatten().rev() {
        let Some(found) = edits.refind(e, data)? else {
            continue;
        };
        let key = key_of(&found);
        if fields_.contains_key(&key) {
            continue;
        }
        fields_.insert(
            key,
            json!({"by": e["by"], "at": e["at"], "agent": e["agent"], "tool": e["tool"],
                   "from": e["from"]}),
        );
        let who = json!({"by": e["by"], "at": e["at"], "agent": e["agent"]});
        // The newest by anyone who is not you too: "Claude, an hour ago"
        // stays true after you have typed since.
        if last.is_null() || at(e) > at(&last) {
            last = who.clone();
        }
        if e["by"] != "you" && (last_ai.is_null() || at(e) > at(&last_ai)) {
            last_ai = who;
        }
    }
    let (mut base, mut from_base) = (Value::Null, Vec::new());
    if let Some(path) = edits.base_of(rel) {
        base = json!({"path": path, "at": edits.about(rel)["base"]["at"], "missing": true});
        if let Some(at) = workspace::inside(ws, path)? {
            if let Ok(Some(other)) = cv_of(ws, &at) {
                base["missing"] = json!(false);
                from_base = cv_changes(&other, data)?;
            }
        }
    }
    let from_base: Vec<String> = from_base.iter().map(|f| key_of(f)).collect();
    Ok(
        json!({"fields": fields_, "base": base, "from_base": from_base,
              "last": last, "last_ai": last_ai}),
    )
}

/// The workspace photo as a document has to name it; null when there is none.
pub fn photo_ref(ws: &Path, rel: &str) -> Value {
    if !py::truthy(&workspace::photo(ws)) {
        return Value::Null;
    }
    let up = "../".repeat(rel.matches('/').count());
    json!(format!("{up}{}", workspace::PHOTO))
}
