//! Opening and saving a CV or a letter.
//!
//! The text of an edit is made by the worker, whose YAML library keeps the
//! comments of a file it changes: text in, text out (`edit_text` and
//! `resolve_text` in server/studio_core/documents.py, `written` in
//! letters_prep.py). Here it is checked, written whole, once, and noted
//! beside the documents. Everything that can fail comes before the write, so
//! a save that fails has changed nothing.

use std::path::Path;
use std::sync::Mutex;
use std::{fs, io};

use serde_json::{json, Map, Value};

use crate::provenance::{self, unsure, Author, Copied, Edits, Field};
use crate::review::{self, Waiting};
use crate::router::Response;
use crate::tracker::{self, Error, Tracker};
use crate::worker::Worker;
use crate::yaml::{self, Doc};
use crate::{languages, letters, library, paths, py, translations, workspace};

type Body = Map<String, Value>;

pub fn is_letter(rel: &str) -> bool {
    rel.ends_with(".md")
}

/// A document's text, None when there is no such file.
pub fn text(ws: &Path, rel: &str) -> Result<Option<String>, Error> {
    let data = match fs::read(ws.join(rel)) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    match String::from_utf8(data) {
        Ok(text) => Ok(Some(provenance::newlines(&text))),
        Err(_) => Err(Error::Bad(format!(
            "{rel} is not saved as UTF-8. Open it in a text editor and save it as UTF-8."
        ))),
    }
}

pub fn parse(text: &str) -> Result<Doc, Error> {
    Ok(yaml::read_doc(text)?)
}

pub fn write(ws: &Path, rel: &str, text: &str) -> io::Result<()> {
    // As Python has always written them on each system.
    let own = if cfg!(windows) {
        provenance::newlines(text).replace('\n', "\r\n")
    } else {
        text.to_string()
    };
    paths::write_whole(&ws.join(rel), own)
}

/// The `cv` of the CV at a path somebody gave; None when there is no such file
/// in the workspace.
pub fn cv(ws: &Path, path: &str) -> Result<Option<Value>, Error> {
    let Some(rel) = workspace::inside(ws, path)? else {
        return Ok(None);
    };
    let Some(text) = text(ws, &rel)? else {
        return Ok(None);
    };
    let doc = parse(&text)?.value;
    Ok(Some(
        provenance::fields(&doc)
            .get("cv")
            .cloned()
            .unwrap_or_default(),
    ))
}

/// The changes to a document, worked out and not yet made.
struct Change {
    rel: String,
    text: String,
    edits: Option<Edits>,
    /// The fields each step changed.
    changed: Vec<Vec<Field>>,
    /// Its translations, with the design it has now.
    alike: Vec<(String, String)>,
}

impl Change {
    /// Make them. Only the document has to be written for this to have
    /// worked: a lost mark is not worth telling anyone their save failed.
    fn make(&self, ws: &Path) -> Result<(), Error> {
        write(ws, &self.rel, &self.text)?;
        for (rel, text) in &self.alike {
            lost(write(ws, rel, text));
        }
        if let Some(edits) = &self.edits {
            lost(edits.write(ws));
        }
        Ok(())
    }
}

/// What an edit of some fields came to.
#[derive(Debug, Default)]
pub struct Edited {
    pub applied: Vec<Value>,
    pub missed: Vec<Value>,
}

/// What became of the changes somebody was asked about.
#[derive(Debug)]
pub enum Settled {
    Done,
    /// The document changed after the question: nothing was done.
    Moved,
    /// Taking back a document made from nothing is deleting it.
    ToDelete,
}

fn lost<E: std::fmt::Debug>(done: Result<(), E>) {
    if let Err(e) = done {
        eprintln!("bookkeeping: {e:?}");
    }
}

/// The documents of the open workspace, one change at a time.
pub struct Documents<'a> {
    pub ws: &'a Path,
    pub tracker: &'a Tracker,
    pub worker: &'a Worker,
    pub turn: &'a Mutex<()>,
    /// Whose changes these are.
    pub by: Author<'a>,
}

impl Documents<'_> {
    fn my_turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn call(&self, what: &str, args: &Value) -> Result<Value, Error> {
        self.worker.call(what, args)
    }

    /// The changes from the text a document has (None for a new file)
    /// through each step's.
    fn plan(
        &self,
        rel: &str,
        was: Option<&str>,
        steps: &[&str],
        tool: &str,
    ) -> Result<Change, Error> {
        let mut out = Change {
            rel: rel.into(),
            text: steps.last().copied().unwrap_or_default().into(),
            edits: None,
            changed: Vec::new(),
            alike: Vec::new(),
        };
        if is_letter(rel) {
            return Ok(out);
        }
        let mut edits = Edits::read(self.ws)?;
        // A text that cannot be read, half typed or broken by hand, has no
        // fields to compare. It is still the user's to save, or to replace.
        let read = |text: &str| match parse(text) {
            Err(Error::Bad(_)) => Ok(None),
            read => read.map(Some),
        };
        let mut before = read(was.unwrap_or_default())?.unwrap_or_default();
        let design = before.value["design"].clone();
        for step in steps {
            let Some(after) = read(step)? else {
                out.changed.push(Vec::new());
                continue;
            };
            let changed = provenance::cv_changes(&before.value, &after.value)?;
            if !changed.is_empty() {
                edits.add(self.by, rel, &changed, &before.value, &after.value, tool)?;
            }
            out.changed.push(changed);
            before = after;
        }
        if !py::eq(&design, &before.value["design"]) {
            // Every language of one CV prints alike.
            for (other, _) in translations::of(self.ws, &edits, rel) {
                let Some(text) = text(self.ws, &other)? else {
                    continue;
                };
                let args = json!({"text": text, "source": out.text});
                if let Value::String(new) = self.call("design", &args)?["text"].take() {
                    out.alike.push((other, new));
                }
            }
        }
        out.edits = out.changed.iter().any(|c| !c.is_empty()).then_some(edits);
        Ok(out)
    }

    /// A document as the interface opens it. A CV that cannot be read, half
    /// typed or broken by hand, still opens, as text.
    pub fn open(&self, rel: &str) -> Result<Body, Error> {
        let Some(text) = text(self.ws, rel)? else {
            return Err(gone());
        };
        let at = library::changed_at(&self.ws.join(rel));
        // What goes with a document never keeps it from being opened.
        let or = |found: Result<Value, Error>, none: Value| {
            found.unwrap_or_else(|e| {
                eprintln!("{rel}: {e}");
                none
            })
        };
        let review = or(review::payload(self.ws, rel), Value::Null);
        let mut doc = if is_letter(rel) {
            let facts = letters::facts(self.tracker, self.ws, rel);
            let mut doc = self.call("letter_doc", &json!({"text": text, "facts": facts}))?;
            doc["path"] = json!(rel);
            doc
        } else {
            let mut doc = self.call("cv", &json!({ "text": text }))?;
            let none = json!({"fields": {}, "base": null, "from_base": [], "last": null,
                              "last_ai": null});
            doc["prov"] = match py::truthy(&doc["data"]) {
                true => or(translations::marks(self.ws, rel, &doc["data"]), none),
                false => none,
            };
            let alone = json!({"path": rel, "lang": languages::of_file(&text), "source": true});
            let alone = json!({"source": rel, "members": [alone]});
            // The language it is in, the others there are of it, and what
            // its source changed since it was translated.
            doc["family"] = or(translations::family(self.ws, rel), alone);
            doc["drift"] = or(translations::drift(self.ws, rel), Value::Null);
            doc["photo_ref"] = translations::photo_ref(self.ws, rel);
            doc["yaml"] = json!(text);
            doc
        };
        // What tells the editor its own writes from someone else's.
        doc["mtime"] = at;
        doc["review"] = review;
        match doc {
            Value::Object(doc) => Ok(doc),
            _ => unsure("a document that is not a record"),
        }
    }

    /// The document as it is now, put in `said` by `put`.
    fn reply(
        &self,
        rel: &str,
        mut said: Body,
        put: fn(&mut Body, Body),
    ) -> Result<Response, Error> {
        put(&mut said, self.open(rel)?);
        Ok(Response::json(200, &json!(said)))
    }

    fn inside(&self, body: &Body) -> Result<String, Error> {
        named(self.ws, body.get("path"))
    }

    /// The editor's save: a whole text, or fields and entries of it.
    pub fn save(&self, body: &Body) -> Result<Response, Error> {
        let rel = self.inside(body)?;
        savable(&rel)?;
        let _turn = self.my_turn();
        let was = text(self.ws, &rel)?;
        let ok = Body::from_iter([("ok".to_string(), json!(true))]);
        if !self.ws.join(&rel).parent().is_some_and(Path::is_dir) {
            return Err(Error::Missing("There is no such folder.".into()));
        }
        if is_letter(&rel) {
            let new = match body.get("text") {
                Some(given) => json!({ "text": given }),
                None => {
                    let args = json!({"text": was.unwrap_or_default(), "payload": body});
                    self.call("letter", &args)?
                }
            };
            write(self.ws, &rel, string(&new["text"])?)?;
            return self.reply(&rel, ok, |said, doc| said.extend(doc));
        }
        let list = |k: &str| match body.get(k) {
            Some(v @ Value::Array(_)) => Ok(v),
            Some(_) => unsure("edits that are not a list"),
            None => Ok(&Value::Null),
        };
        let given = body.get("yaml").map(string).transpose()?;
        let patches = if given.is_some() {
            &Value::Null
        } else {
            list("patches")?
        };
        let ops = match body.get("ops") {
            Some(v) if py::truthy(v) => list("ops")?,
            _ => &Value::Null,
        };
        // Your own edits go into the text a review compares with too, so they
        // are neither shown as the client's nor taken back by its Undo.
        let entry = review::entry(self.ws, &rel)?.unwrap_or_default();
        let kept = review::kept(&entry)?.filter(|_| !patches.is_null());
        let mut made = json!({"steps": [], "kept": null});
        if !(patches.is_null() && ops.is_null()) {
            let from = given.or(was.as_deref());
            let Some(from) = from else {
                return Err(gone());
            };
            made = self.call(
                "edit",
                &json!({"text": from, "patches": patches, "ops": ops, "kept": kept}),
            )?;
        }
        let edits = made["steps"].as_array().cloned().unwrap_or_default();
        let mut steps: Vec<&str> = given.into_iter().collect();
        for e in edits.iter().filter(|e| !e["text"].is_null()) {
            steps.push(string(&e["text"])?);
        }
        let mut said = ok;
        if given.is_some() || !edits.is_empty() {
            said.insert("changed".into(), json!([]));
        }
        for k in ["applied", "missed"].iter().filter(|_| !edits.is_empty()) {
            let all = edits
                .iter()
                .flat_map(|e| e[k].as_array().into_iter().flatten());
            said.insert((*k).into(), all.cloned().collect());
        }
        if !steps.is_empty() {
            let change = self.plan(&rel, was.as_deref(), &steps, "save")?;
            change.make(self.ws)?;
            said.insert("changed".into(), json!(change.changed.concat()));
            if let Some(now) = made["kept"].as_str().filter(|now| Some(*now) != kept) {
                lost(review::set_before(self.ws, &rel, now));
            }
        }
        self.reply(&rel, said, |said, doc| said.extend(doc))
    }

    /// Keep or undo some of an AI client's changes, or all of them (`*`).
    pub fn settle(
        &self,
        rel: &str,
        ids: &[&str],
        undo: bool,
        sig: Option<&str>,
    ) -> Result<Settled, Error> {
        let _turn = self.my_turn();
        let all = ids.contains(&"*");
        let Some(w) = Waiting::read(self.ws, rel)? else {
            return Ok(Settled::Done);
        };
        if sig.is_some_and(|sig| sig != w.sig()) {
            return Ok(Settled::Moved);
        }
        let known: Vec<&str> = w.units.iter().filter_map(|u| u["id"].as_str()).collect();
        let chosen: Vec<&str> = known
            .iter()
            .copied()
            .filter(|k| all || ids.contains(k))
            .collect();
        let every = chosen.len() == known.len();
        let Some(before) = w.before.as_deref() else {
            if undo {
                return Ok(Settled::ToDelete);
            }
            review::clear(self.ws, rel)?;
            return Ok(Settled::Done);
        };
        if !undo && (all || (every && !known.is_empty())) {
            // Keeping all of it is having nothing left to look at.
            review::clear(self.ws, rel)?;
            return Ok(Settled::Done);
        }
        if chosen.is_empty() {
            return Ok(Settled::Done);
        }
        let made = if every {
            // All of it: the text it had, exactly, comments and all.
            json!({ "text": before })
        } else {
            self.call(
                "resolve",
                &json!({"before": before, "now": w.now, "ids": chosen,
                        "action": if undo { "undo" } else { "keep" }, "letter": is_letter(rel)}),
            )?
        };
        if undo {
            let text = string(&made["text"])?;
            self.plan(rel, Some(&w.now), &[text], "review")?
                .make(self.ws)?;
        } else {
            review::set_before(self.ws, rel, string(&made["kept"])?)?;
        }
        Ok(Settled::Done)
    }

    /// The same, as the interface asks for it.
    pub fn resolve(&self, body: &Body) -> Result<Response, Error> {
        let rel = self.inside(body)?;
        let undo = match body.get("action").and_then(Value::as_str) {
            Some("undo") => true,
            Some("keep") => false,
            _ => return Err(Error::Bad("Keep or undo, nothing else.".into())),
        };
        let sig = body.get("sig").filter(|s| py::truthy(s));
        let sig = sig.map(string).transpose()?;
        match self.settle(&rel, &ids(body)?, undo, sig)? {
            Settled::Done => {
                let review = review::payload(self.ws, &rel)?;
                let said = Body::from_iter([("ok".into(), json!(true)), ("review".into(), review)]);
                self.reply(&rel, said, |said, doc| {
                    said.insert("doc".into(), json!(doc));
                })
            }
            Settled::Moved => {
                let why = "The document changed while you were reviewing it. \
                           The changes are shown again as they are now.";
                let review = review::payload(self.ws, &rel)?;
                Ok(Response::json(
                    409,
                    &json!({"error": why, "review": review}),
                ))
            }
            Settled::ToDelete => {
                let _turn = self.my_turn();
                match library::delete(self.tracker, self.ws, &rel) {
                    Ok(gone) => Ok(Response::json(
                        200,
                        &json!({"ok": true, "review": null, "deleted": gone}),
                    )),
                    Err(library::Refused::Failed(e)) => Err(e),
                    Err(refused) => {
                        let review = review::payload(self.ws, &rel)?;
                        let why = refused.to_string();
                        Ok(Response::json(
                            409,
                            &json!({"error": why, "review": review}),
                        ))
                    }
                }
            }
        }
    }

    /// Put back what the base says for some of the ways a copy differs from it.
    pub fn revert(&self, body: &Body) -> Result<Response, Error> {
        let rel = self.inside(body)?;
        let _turn = self.my_turn();
        let ids = ids(body)?;
        let edits = Edits::read(self.ws)?;
        let Some(base) = edits.base_of(&rel) else {
            return Err(Error::Bad(format!("{rel} is not a copy of another CV.")));
        };
        let Some(two) = Copied::read(self.ws, &rel, base)? else {
            return Err(gone());
        };
        if stale(body, &two.sig())? {
            let why = "The CV or the one it was copied from changed. \
                       The changes are shown again as they are now.";
            let diff = provenance::base_diff(self.ws, &rel)?;
            return Ok(Response::json(409, &json!({"error": why, "diff": diff})));
        }
        let units = two.units()?;
        let known = units.iter().filter_map(|u| u["id"].as_str());
        let chosen: Vec<&str> = known.filter(|k| ids.contains(k)).collect();
        if !chosen.is_empty() {
            let args = json!({"before": two.then, "now": two.now, "ids": chosen, "action": "undo"});
            let made = self.call("resolve", &args)?;
            let text = string(&made["text"])?;
            self.plan(&rel, Some(&two.now), &[text], "revert")?
                .make(self.ws)?;
        }
        let diff = provenance::base_diff(self.ws, &rel)?;
        let said = Body::from_iter([("ok".into(), json!(true)), ("diff".into(), diff)]);
        self.reply(&rel, said, |said, doc| {
            said.insert("doc".into(), json!(doc));
        })
    }

    /// Give a document a whole new text. The fields that changed.
    pub fn replace(&self, rel: &str, new: &str, tool: &str) -> Result<Vec<Field>, Error> {
        let _turn = self.my_turn();
        let was = text(self.ws, rel)?;
        let mut change = self.plan(rel, was.as_deref(), &[new], tool)?;
        change.make(self.ws)?;
        Ok(change.changed.pop().unwrap_or_default())
    }

    /// Write a letter's body, and what is given of its header. How many words
    /// it has now.
    pub fn write_letter(&self, rel: &str, payload: &Value) -> Result<u64, Error> {
        let _turn = self.my_turn();
        let was = text(self.ws, rel)?.unwrap_or_default();
        let new = self.call("letter", &json!({"text": was, "payload": payload}))?;
        write(self.ws, rel, string(&new["text"])?)?;
        Ok(new["words"].as_u64().unwrap_or(0))
    }

    /// Change fields of a CV, and nothing else in it.
    pub fn edit(&self, rel: &str, patches: &Value, tool: &str) -> Result<Edited, Error> {
        let _turn = self.my_turn();
        let Some(was) = text(self.ws, rel)? else {
            return Err(Error::Bad(format!("There is no document at {rel}.")));
        };
        let mut made = self.call("edit", &json!({"text": was, "patches": patches}))?;
        let step = made["steps"][0].take();
        if let Some(new) = step["text"].as_str() {
            self.plan(rel, Some(&was), &[new], tool)?.make(self.ws)?;
        }
        let list = |k: &str| step[k].as_array().cloned().unwrap_or_default();
        Ok(Edited {
            applied: list("applied"),
            missed: list("missed"),
        })
    }

    /// Put a document back as `text`, one of its versions.
    pub fn restore(&self, rel: &str, new: &str) -> Result<(), Error> {
        self.replace(rel, new, "restore").map(|_| ())
    }

    pub fn set_base(&self, body: &Body) -> Result<Response, Error> {
        let _turn = self.my_turn();
        let path = body.get("path").filter(|p| py::truthy(p));
        provenance::set_base(self.ws, path.map(string).transpose()?)?;
        let base = provenance::base_cv(self.ws)?.map(|b| b.json());
        Ok(Response::json(200, &json!({"ok": true, "base": base})))
    }
}

pub fn gone() -> Error {
    Error::Missing("That document no longer exists.".into())
}

/// The path a request gives, as the workspace names it.
pub fn named(ws: &Path, path: Option<&Value>) -> Result<String, Error> {
    let Some(Value::String(raw)) = path.filter(|p| py::truthy(p)) else {
        return Err(gone());
    };
    let outside = || Error::Denied("path outside the workspace".into());
    workspace::inside(ws, raw)?.ok_or_else(outside)
}

/// Only CVs and letters are saved this way: not a script, not the app's own
/// bookkeeping, not an application.
fn savable(rel: &str) -> Result<(), Error> {
    let lower = rel.to_lowercase();
    let kind = is_letter(rel) || lower.ends_with(".yaml") || lower.ends_with(".yml");
    let mut parts = rel.split('/');
    if !kind || rel.split('/').any(|p| p.starts_with('.')) || parts.next() == Some(tracker::DIR) {
        let why = "Only CVs and letters can be saved here.";
        return Err(Error::Denied(why.into()));
    }
    Ok(())
}

fn string(v: &Value) -> Result<&str, Error> {
    match v {
        Value::String(s) => Ok(s),
        _ => unsure("something other than text"),
    }
}

fn ids(body: &Body) -> Result<Vec<&str>, Error> {
    match body.get("ids") {
        Some(Value::Array(ids)) => ids.iter().map(string).collect(),
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(_) => unsure("ids that are not a list"),
    }
}

/// Whether a request was made of a document that has changed since.
fn stale(body: &Body, sig: &str) -> Result<bool, Error> {
    match body.get("sig").filter(|s| py::truthy(s)) {
        Some(asked) => Ok(string(asked)? != sig),
        None => Ok(false),
    }
}
