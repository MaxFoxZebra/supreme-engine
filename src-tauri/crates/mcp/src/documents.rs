//! The user's CVs and letters: read, written, copied, translated, and put
//! back as they were.

use std::collections::{HashMap, HashSet};

use cvstudio_core::documents::{is_letter, parse};
use cvstudio_core::history::{self, By};
use cvstudio_core::tracker::Error;
use cvstudio_core::{
    claims, diff, languages, letters, library, place, presence, provenance, py, translations,
    workspace,
};
use serde_json::{json, Value};

use crate::session::{say, Args, Call, Reply};
use crate::words::{minute, no, Done};

type Said = Done<Reply>;

pub fn list_cvs(c: &Call, _: &Args) -> Said {
    Ok(Reply::list(library::list(c.ws())?))
}

pub fn read_cv(c: &Call, a: &Args) -> Said {
    let rel = c.path(a.str("path"))?;
    Ok(Reply::result(c.read(&rel)?))
}

/// A path a document may be written to.
fn writable(c: &Call, raw: &str) -> Done<String> {
    let rel = c.doc_path(raw)?;
    let lower = rel.to_lowercase();
    if is_letter(&rel) || lower.ends_with(".yaml") || lower.ends_with(".yml") {
        return Ok(rel);
    }
    no(format!(
        "{raw} is neither a CV (.yaml) nor a letter (letters/*.md)."
    ))
}

/// Refuse text that is not a CV before it replaces one.
fn a_cv(text: &str) -> Done<()> {
    match parse(text) {
        Err(why) => no(format!(
            "Not written, the file is as it was: the YAML cannot be read. {why}"
        )),
        Ok(doc) if !doc.value["cv"].is_object() => {
            no("Not written, the file is as it was: a CV is YAML with a `cv:` block at the top.")
        }
        Ok(_) => Ok(()),
    }
}

/// What a document says that the CVs it comes from do not, for the model to
/// settle with the user; empty when there is nothing to say. Never a reason
/// for a call to fail: what it was called for is done by then.
pub fn unsourced(c: &Call, rel: &str) -> String {
    let checked = match is_letter(rel) {
        true => letters::claims(&c.s.here.tracker, c.ws(), rel),
        false => claims::of_cv(c.ws(), rel),
    };
    let Ok(Some(checked)) = checked else {
        return String::new();
    };
    let all = &checked.claims;
    if all.is_empty() {
        return String::new();
    }
    let mut each: Vec<String> = all
        .iter()
        .take(12)
        .map(|c| match c.entry.as_str() {
            entry if entry.is_empty() || entry == c.value => {
                format!("  - {}: {}", c.kind, c.value)
            }
            entry => format!("  - {}: {} (in {entry})", c.kind, c.value),
        })
        .collect();
    if all.len() > each.len() {
        each.push(format!("  - and {} more", all.len() - each.len()));
    }
    format!(
        "CHECK WITH THE USER: {} thing(s) here are not in {}:\n{}\nUnless the user told you these \
         themselves, take them out. If they did, ask whether to add them to {} too. Say so \
         either way.",
        all.len(),
        checked.from,
        each.join("\n"),
        checked.from
    )
}

/// What was done, and what in it has to be checked with the user.
fn with_claims(c: &Call, rel: &str, done: String) -> Said {
    let warned = unsourced(c, rel);
    Ok(Reply::text(match warned.is_empty() {
        true => done,
        false => format!("{done}\n\n{warned}"),
    }))
}

const CV_FIELDS: [&str; 10] = [
    "name",
    "headline",
    "location",
    "email",
    "photo",
    "phone",
    "website",
    "social_networks",
    "custom_connections",
    "sections",
];

const ENTRY_FIELDS: [&str; 22] = [
    "company",
    "position",
    "institution",
    "area",
    "degree",
    "name",
    "date",
    "start_date",
    "end_date",
    "location",
    "summary",
    "highlights",
    "label",
    "details",
    "bullet",
    "number",
    "reversed_number",
    "title",
    "authors",
    "doi",
    "url",
    "journal",
];

/// The fields a value would add at a place in a CV that no CV has: a
/// `highlight` prints nothing, and nothing says so.
fn misnamed(at: &[Value], v: &Value, out: &mut Vec<(String, &'static [&'static str])>) {
    let mut key = |k: &str, of: &'static [&'static str]| {
        if !of.contains(&k) {
            out.push((k.to_string(), of));
        }
    };
    match at {
        [] | [_] => {
            let cv = if at.is_empty() { &v["cv"] } else { v };
            if at.first().is_some_and(|k| k != "cv") {
                return;
            }
            for (k, v) in provenance::fields(cv) {
                misnamed(&[json!("cv"), json!(k)], v, out);
            }
        }
        [cv, ..] if cv != "cv" => {}
        [_, sections] if sections == "sections" => {
            for entry in provenance::fields(v).values() {
                misnamed(&[at, &[json!("")]].concat(), entry, out);
            }
        }
        [_, k] => key(&py::to_str(k), &CV_FIELDS),
        [_, sections, ..] if sections != "sections" => {}
        [_, _, _] => {
            for entry in v.as_array().into_iter().flatten() {
                misnamed(&[at, &[json!(0)]].concat(), entry, out);
            }
        }
        [_, _, _, _] => provenance::fields(v)
            .keys()
            .for_each(|k| key(k, &ENTRY_FIELDS)),
        [_, _, _, _, k, ..] => key(&py::to_str(k), &ENTRY_FIELDS),
    }
}

/// Every key a document already has: one the user added for a template of
/// their own is no mistake of the model's.
fn keys_in(v: &Value, out: &mut HashSet<String>) {
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                out.insert(k.clone());
                keys_in(v, out);
            }
        }
        Value::Array(all) => all.iter().for_each(|v| keys_in(v, out)),
        _ => {}
    }
}

/// Why a value cannot go where it is meant to, when a field of it is not one.
fn no_such_field(at: &[Value], v: &Value, there: &HashSet<String>) -> Option<String> {
    let mut wrong = Vec::new();
    misnamed(at, v, &mut wrong);
    wrong.retain(|(k, _)| !there.contains(k));
    let (k, of) = wrong.first()?;
    Some(format!(
        "'{k}' is not a field here. The fields are: {}",
        of.join(", ")
    ))
}

/// The keys of the document as it is; none when there is none to read.
fn there(c: &Call, rel: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let text = cvstudio_core::documents::text(c.ws(), rel).ok().flatten();
    if let Some(doc) = text.and_then(|t| parse(&t).ok()) {
        keys_in(&doc.value, &mut out);
    }
    out
}

pub fn write_cv(c: &Call, a: &Args) -> Said {
    let (path, text) = match (a.text("content"), a.some("version_id")) {
        (Some(text), None) => (a.str("path"), text),
        (None, Some(_)) => return restore_version(c, a),
        _ => {
            return no(
                "Pass either content, the whole new text, or version_id, an earlier version \
                 from file_history.",
            )
        }
    };
    let rel = writable(c, path)?;
    if !is_letter(&rel) {
        a_cv(text)?;
        let doc = parse(text).map(|doc| doc.value).unwrap_or_default();
        if let Some(why) = no_such_field(&[], &doc, &there(c, &rel)) {
            return no(format!("Not written, the file is as it was: {why}."));
        }
        // A CV written whole says nothing of what it was tailored from. The
        // one there was alone until now is still the base.
        if !c.ws().join(&rel).exists() {
            provenance::keep_base(c.ws())?;
        }
    }
    let changed = c.documents().replace(&rel, text, "write_cv")?;
    let done = format!(
        "Wrote {} characters to {path}. {} field(s) changed.",
        text.chars().count(),
        changed.len()
    );
    with_claims(c, &rel, done)
}

pub fn edit_cv_fields(c: &Call, a: &Args) -> Said {
    let path = a.str("path");
    let rel = writable(c, path)?;
    let there = there(c, &rel);
    let (mut edits, mut refused) = (Vec::new(), Vec::new());
    for e in a.list("edits") {
        let at = e["path"].as_array().map_or(&[][..], Vec::as_slice);
        match no_such_field(at, &e["value"], &there).filter(|_| !at.is_empty()) {
            Some(why) => refused.push(json!({"path": at, "why": why})),
            None => edits.push(e.clone()),
        }
    }
    let mut done = match edits.is_empty() && !refused.is_empty() {
        true => Default::default(),
        false => c.documents().edit(&rel, &json!(edits), "edit_cv_fields")?,
    };
    done.missed.extend(refused);
    let mut lines = vec![format!(
        "{} of {} edit(s) applied to {path}.",
        done.applied.len(),
        a.list("edits").len()
    )];
    // A path that is not there is skipped. Said as a success, that is how a
    // wrong index gets believed.
    for miss in &done.missed {
        let steps = miss["path"].as_array().into_iter().flatten();
        let steps: Vec<String> = steps.map(py::to_str).collect();
        let why = py::to_str(&miss["why"]);
        lines.push(format!("  NOT APPLIED: {} -- {why}", steps.join(".")));
    }
    if !done.missed.is_empty() {
        lines.push("Read the file before retrying: those paths do not exist.".into());
    }
    with_claims(c, &rel, lines.join("\n"))
}

// --- versions -----------------------------------------------------------------

fn store(c: &Call) -> Done<std::path::PathBuf> {
    Ok(c.s.here.history(c.ws())?)
}

/// A version of the file at `rel`.
fn version(c: &Call, rel: &str, id: &str) -> Done<Value> {
    match history::version(&store(c)?, id) {
        None => no("That version is no longer kept."),
        Some(v) if v["path"] != rel => no("That version is of another file."),
        Some(v) => Ok(v),
    }
}

/// Every version of a file, newest first, and what each changed.
fn versions(c: &Call, rel: &str, limit: usize) -> Done<String> {
    let store = store(c)?;
    let all = history::versions(&store, rel);
    let there = c.ws().join(rel).is_file();
    let gone = if there {
        ""
    } else {
        " The file no longer exists."
    };
    let mut lines = vec![format!(
        "{rel}: {} version(s), newest first.{gone}",
        all.len()
    )];
    // Each text is the older side of one version and the newer of another.
    let mut texts: HashMap<String, Option<String>> = HashMap::new();
    let mut text = |hash: &Value| {
        let read = || history::text_of(&store, hash).ok();
        texts.entry(hash.to_string()).or_insert_with(read).clone()
    };
    for (i, v) in all.iter().enumerate().take(limit) {
        let before = all.get(i + 1).map_or(&v["prev"], |older| &older["hash"]);
        let who = v["who"].as_str().unwrap_or_default();
        let by = match who {
            "start" => "as it was when history began".into(),
            "you" => "by you".into(),
            "elsewhere" => "by outside CV Studio".into(),
            who => format!("by {}", v["agent"].as_str().unwrap_or(who)),
        };
        let what = match (text(before), text(&v["hash"])) {
            _ if v["deleted"] == true => "deleted".into(),
            _ if who == "start" => String::new(),
            (Some(old), Some(new)) => {
                let n = diff::summary(&old, &new);
                format!("+{} -{} lines", n["added"], n["removed"])
            }
            _ => String::new(),
        };
        let id = v["id"].as_str().unwrap_or_default();
        let mut line = format!("- {id}  {}  {by}", minute(&v["at"]));
        if let Some(tool) = v["tool"].as_str() {
            line += &format!(" ({tool})");
        }
        if !what.is_empty() {
            line += &format!(", {what}");
        }
        if let Some(note) = v["note"].as_str() {
            line += &format!(". {note}");
        }
        lines.push(line);
    }
    Ok(lines.join("\n"))
}

pub fn file_history(c: &Call, a: &Args) -> Said {
    let rel = match (a.some("path"), a.some("job_id")) {
        (Some(path), _) => c.path(path)?,
        (_, Some(id)) => match c.s.here.tracker.file_of(c.ws(), id)? {
            Some(file) => file,
            None => return no("No application with that id."),
        },
        _ => return no("Give a path or a job_id."),
    };
    let Some(id) = a.some("version_id") else {
        let limit = a.int("limit").unwrap_or(30).clamp(1, 300) as usize;
        return Ok(Reply::result(versions(c, &rel, limit)?));
    };
    let v = version(c, &rel, id)?;
    let store = store(c)?;
    let old = history::text_of(&store, &v["prev"])?;
    let new = history::text_of(&store, &v["hash"])?;
    let n = diff::summary(&old, &new);
    let mut out = vec![format!(
        "Version {id} of {rel}, {}: +{} -{} lines against the version before.",
        minute(&v["at"]),
        n["added"],
        n["removed"]
    )];
    let lines = diff::lines(&old, &new);
    out.extend(lines.as_array().into_iter().flatten().map(|l| {
        let mark = match l["t"].as_str() {
            Some("add") => "+ ",
            Some("del") => "- ",
            Some("skip") => "  ... ",
            _ => "  ",
        };
        format!("{mark}{}", py::to_str(&l["text"]))
    }));
    Ok(Reply::result(out.join("\n")))
}

pub fn restore_version(c: &Call, a: &Args) -> Said {
    let rel = c.doc_path(a.str("path"))?;
    let v = version(c, &rel, a.str("version_id"))?;
    if v["deleted"] == true {
        return no("That version is the file being deleted. Restore the one before it.");
    }
    let text = history::text_of(&store(c)?, &v["hash"])?;
    c.documents().replace(&rel, &text, "restore_version")?;
    let when = minute(&v["at"]);
    let note = format!("Restored the version of {when}");
    let by = By {
        who: c.by(),
        agent: c.who.agent.as_deref(),
        tool: Some("restore_version"),
        note: Some(&note),
    };
    c.s.here.note(c.ws(), &by);
    Ok(Reply::result(format!(
        "Restored {rel} to its version of {when}. Call render_cv to show it."
    )))
}

// --- new documents ------------------------------------------------------------

pub fn set_base_cv(c: &Call, a: &Args) -> Said {
    let rel = c.doc_path(a.str("path"))?;
    provenance::set_base(c.ws(), Some(&rel))?;
    Ok(Reply::result(format!(
        "{rel} is the base CV now. Tailor by copying it: \
         create_cv(name=..., copy_from='{rel}')."
    )))
}

pub fn create_cv(c: &Call, a: &Args) -> Said {
    let keep = |x: &char| place::is_alnum(*x) || matches!(x, '-' | '_' | ' ');
    let name: String = a.str("name").chars().filter(keep).collect();
    let name = name.trim();
    if name.is_empty() {
        return no("Give it a name.");
    }
    let here = &c.s.here;
    match a.str("kind") {
        "cv" => {}
        // write_letter starts one for an application; this, one for nothing
        // in particular.
        "letter" => {
            let body = json!({ "name": name });
            let body = body.as_object().expect("made as one");
            let made = letters::start(&here.tracker, c.ws(), &here.saving, body)?;
            let path = py::to_str(&made["path"]);
            return Ok(Reply::result(format!(
                "Created {path}. Write it with write_letter."
            )));
        }
        _ => return no("kind must be \"cv\" or \"letter\"."),
    }
    let from = a.some("copy_from");
    if from.is_some_and(is_letter) {
        return no("That is a cover letter. Copy a CV, or start a letter with write_letter.");
    }
    let made = library::create(c.ws(), name, false, from)?;
    let Some(path) = made["path"].as_str() else {
        return no(format!("profile/{name}.yaml already exists."));
    };
    Ok(Reply::result(match from {
        Some(from) => format!(
            "Created {path}, tailored from {from}. The app will mark every field that differs \
             from it."
        ),
        None => format!("Created {path}"),
    }))
}

pub fn create_letter(c: &Call, a: &Args) -> Said {
    let here = &c.s.here;
    let id = a.str("job_id");
    c.job(id)?;
    let body = json!({ "job_id": id });
    let body = body.as_object().expect("made as one");
    let made = letters::start(&here.tracker, c.ws(), &here.saving, body)?;
    let path = py::to_str(&made["path"]);
    let said = c
        .worker()
        .call("letter_header", &json!({"text": c.read(&path)?}))?;
    Ok(Reply::record(&json!({
        "path": path, "header": said["header"], "body": said["body"],
        "next": "Write the letter with write_letter, then render_cv to look at it. Aim for \
                 about 250 words, never more than one page. Every achievement, title, date, \
                 number and level in it is already on the CV it goes with; the context around \
                 them comes from the user.",
    })))
}

pub fn write_letter(c: &Call, a: &Args) -> Said {
    let mut path = a.str("path").to_string();
    if path.is_empty() {
        let Some(id) = a.some("job_id") else {
            return no("Give the letter's path, or the job_id of the application it is for.");
        };
        // The one the application has; else one is started for it.
        path = say(&c.job(id)?, "letter_path").into();
        let started = path.is_empty() || !c.ws().join(&path).is_file();
        if started && a.some("body").is_none() {
            return create_letter(c, a);
        }
        if started {
            let body = json!({ "job_id": id });
            let body = body.as_object().expect("made as one");
            let here = &c.s.here;
            let made = letters::start(&here.tracker, c.ws(), &here.saving, body)?;
            path = py::to_str(&made["path"]);
        }
    }
    let path = path.as_str();
    let rel = c.doc_path(path)?;
    if !is_letter(&rel) {
        return no(format!(
            "{path} is not a cover letter. Letters are letters/*.md."
        ));
    }
    if a.some("body").is_none() {
        return Ok(Reply::record(
            &json!({"path": rel, "text": c.read(&rel)?, "next": "Pass body to replace its text."}),
        ));
    }
    let mut payload = json!({"body": a.str("body")});
    if let Some(subject) = a.text("subject") {
        payload["meta"] = json!({ "subject": subject });
    }
    let words = c.documents().write_letter(&rel, &payload)?;
    let done = format!("Wrote {path}: {words} words. render_cv it to see the page.");
    with_claims(c, &rel, done)
}

// --- languages ----------------------------------------------------------------

/// A translation from start to finish: made, compared with its source, and
/// marked as saying what the source says.
pub fn translate_cv(c: &Call, a: &Args) -> Said {
    match (a.some("language").is_some(), a.yes("done")) {
        (true, true) => no(
            "Pass language to start a translation, or done=True once it is \
                            brought up to date, not both.",
        ),
        (true, _) => add_language(c, a),
        (_, true) => mark_translation_current(c, a),
        _ => translation_status(c, a),
    }
}

pub fn add_language(c: &Call, a: &Args) -> Said {
    let language = a.str("language");
    let code = languages::code_of(language);
    let english = matches!(language.trim().to_lowercase().as_str(), "en" | "english");
    if code == "en" && !english {
        let all: Vec<String> = languages::catalogue()
            .iter()
            .filter_map(|l| languages::english(l["code"].as_str()?))
            .map(String::from)
            .collect();
        return no(format!(
            "CV Studio cannot print a CV in '{language}'. It can in: {}",
            all.join(", ")
        ));
    }
    let rel = c.doc_path(a.str("path"))?;
    Ok(Reply::record(&translations::add(
        c.ws(),
        c.worker(),
        &rel,
        code,
    )?))
}

pub fn translation_status(c: &Call, a: &Args) -> Said {
    let path = a.str("path");
    let drift = translations::drift(c.ws(), &c.path(path)?)?;
    if drift.is_null() {
        return no(format!(
            "{path} is not a translation. To make one of it, pass a language. workspace_info shows \
             each CV's `translation_of`."
        ));
    }
    Ok(Reply::record(&drift))
}

pub fn mark_translation_current(c: &Call, a: &Args) -> Said {
    let rel = c.path(a.str("path"))?;
    Ok(Reply::record(&translations::mark_current(c.ws(), &rel)?))
}

// --- the workspace ------------------------------------------------------------

pub fn design_options(c: &Call, _: &Args) -> Said {
    Ok(Reply::record(&designs(c)?))
}

/// The themes, fonts and page sizes there are.
fn designs(c: &Call) -> Done<Value> {
    let mut all = c.worker().call("options", &json!({}))?;
    all["note"] = json!(
        "Set these under design.theme, design.typography.font_family.body and design.page.size."
    );
    Ok(all)
}

/// A CV or a letter as a list needs it: what is not so is left out.
fn listed(it: &Value) -> Value {
    const KEEP: [&str; 6] = [
        "path",
        "lang",
        "base",
        "translation_of",
        "looks_like",
        "letter",
    ];
    let kept = KEEP.iter().filter(|k| py::truthy(&it[**k]));
    let mut out: serde_json::Map<String, Value> =
        kept.map(|k| (k.to_string(), it[*k].clone())).collect();
    if py::truthy(&it["review"]) {
        out.insert("changes_to_review".into(), json!(true));
    }
    out.into()
}

/// Whether the user has the app, and what that means for what to say.
pub fn app_note(c: &Call) -> (Value, &'static str) {
    let app = presence::app(&c.s.here.data);
    let note = if app.running {
        "The user has the CV Studio app open now."
    } else if app.installed {
        "The user has the CV Studio app; it is not open now."
    } else {
        "The user has not used the CV Studio app on this computer, perhaps only this connector. \
         Where a tool says something is done in the app, say the app does it and what you can do \
         here instead; never tell them to open an app they may not have as if they had it."
    };
    (
        json!({"installed": app.installed, "running": app.running}),
        note,
    )
}

pub fn workspace_info(c: &Call, a: &Args) -> Said {
    let base = match provenance::base_cv(c.ws()) {
        Err(Error::Unsure(_)) => None,
        base => base?,
    };
    let photo = workspace::photo(c.ws());
    let (app, app_note) = app_note(c);
    let cvs = library::list(c.ws())?;
    let mut out = json!({
        "workspace": c.ws().to_string_lossy(),
        "documents": cvs.iter().map(listed).collect::<Vec<_>>(),
        "cv_count": cvs.len(),
        "job_count": c.jobs()?.len(),
        // What every tailored CV starts from: the first thing worth knowing
        // before writing one here.
        "base_cv": base.as_ref().map(|b| &b.path),
        "base_cv_note": if base.is_some_and(|b| b.exists) {
            "Tailor by copying it: create_cv(name=..., copy_from=<base_cv>). The app then marks \
             every field that differs from it."
        } else {
            "The user has not chosen one, so there is nothing to tailor from yet. Ask which CV it \
             is rather than picking one for them, then record their answer with set_base_cv."
        },
        "photo": if photo.is_null() {
            "None. The user adds one in the app, under Design, Photo.".into()
        } else {
            format!(
                "{} at the workspace root. A CV shows it when cv.photo is its path relative to \
                 that CV (../photo.jpg for one in profile/), and hides it when cv.photo is null. \
                 Only turn it on or off when the user asks; the photo itself is theirs to change.",
                workspace::PHOTO
            )
        },
        "storage": "CVs are plain YAML files the user owns. Applications are too, one file each \
                    in tracker/; change them through the tools, which keep the status history \
                    and the app in step. They also export to JSON and CSV.",
        "app": app,
        "app_note": app_note,
    });
    if a.yes("design") {
        out["design"] = designs(c)?;
    }
    Ok(Reply::record(&out))
}
