//! What a client can read without calling a tool: the pages of the views,
//! the skills, and the user's own CVs, letters and applications, which a
//! client offers them to attach to a message.

use std::collections::BTreeMap;

use cvstudio_core::documents::{self, is_letter};
use cvstudio_core::tracker::lifecycle;
use cvstudio_core::{library, workspace};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::{json, Value};

use crate::session::{at, say, Args, Call, Session, Who};
use crate::words::{line, Done};
use crate::{jobs, skills};

const PAGE: &str = "text/html;profile=mcp-app";
const DOCUMENT: &str = "cvstudio://document/";
const APPLICATION: &str = "cvstudio://application/";
const PATH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'/');

/// How many applications are offered: the ones still going, latest first.
const MOST: usize = 100;

struct View {
    uri: &'static str,
    name: &'static str,
    title: &'static str,
    about: &'static str,
    html: &'static str,
}

const VIEWS: [View; 3] = [
    View {
        uri: "ui://cv-studio/page.html",
        name: "cv-page",
        title: "CV page",
        about: "The rendered page, every page of it; click a block to tell Claude what to \
                change there.",
        html: include_str!("../../../../server/static/mcp-page.html"),
    },
    View {
        uri: "ui://cv-studio/jobs.html",
        name: "cv-jobs",
        title: "Job search",
        about: "How the job search is going, and one application as a card: click through from \
                a number to the applications behind it.",
        html: include_str!("../../../../server/static/mcp-jobs.html"),
    },
    View {
        uri: "ui://cv-studio/studio.html",
        name: "cv-studio-app",
        title: "CV Studio",
        about: "CV Studio itself, beside the chat: the editor, design, history and the \
                applications, the same as the app.",
        html: include_str!("../../../../server/static/mcp-studio.html"),
    },
];

impl View {
    fn meta(&self, s: &Session) -> Value {
        let mut ui = json!({"prefersBorder": false});
        if self.name == "cv-studio-app" {
            // The one page it frames: the app's own, from this computer.
            let from = format!("http://127.0.0.1:{}", s.studio.port);
            ui["csp"] = json!({ "frameDomains": [from] });
        }
        json!({ "ui": ui })
    }
}

fn document_uri(rel: &str) -> String {
    format!("{DOCUMENT}{}", utf8_percent_encode(rel, PATH))
}

fn application_uri(id: &str) -> String {
    format!("{APPLICATION}{}", utf8_percent_encode(id, PATH))
}

fn kind_of(rel: &str) -> &'static str {
    if is_letter(rel) {
        "text/markdown"
    } else {
        "application/yaml"
    }
}

pub fn list(s: &Session) -> Vec<Value> {
    let view = |v: &View| {
        json!({"uri": v.uri, "name": v.name, "title": v.title, "description": v.about,
               "mimeType": PAGE, "_meta": v.meta(s)})
    };
    let mut all: Vec<Value> = VIEWS.iter().map(view).collect();
    // One of these that cannot be read is no reason to show none of them.
    for d in library::list(&s.ws).unwrap_or_default() {
        let Some(rel) = d["path"].as_str() else {
            continue;
        };
        let what = if is_letter(rel) { "Letter" } else { "CV" };
        let label = Some(line(&d["label"], 80)).filter(|l| !l.is_empty());
        all.push(json!({
            "uri": document_uri(rel), "name": rel,
            "title": label.unwrap_or_else(|| rel.into()),
            "description": format!("{what} in CV Studio"), "mimeType": kind_of(rel),
            "annotations": {"audience": ["user", "assistant"]},
        }));
    }
    let jobs = s.here.tracker.list(&s.ws, &Default::default());
    let mut jobs = jobs.unwrap_or_default();
    jobs.retain(|j| !lifecycle::terminal(say(j, "status")));
    jobs.sort_by(|a, b| say(b, "created_at").cmp(say(a, "created_at")));
    for j in jobs.iter().take(MOST) {
        let named = [line(at(j, "company"), 60), line(at(j, "title"), 80)];
        let named: Vec<String> = named.into_iter().filter(|n| !n.is_empty()).collect();
        all.push(json!({
            "uri": application_uri(say(j, "id")), "name": say(j, "id"),
            "title": named.join(", "),
            "description": format!("Application in CV Studio, {}: the posting, notes and dates",
                                   say(j, "status")),
            "mimeType": "application/json",
            "annotations": {"audience": ["user", "assistant"]},
        }));
    }
    all
}

pub fn templates() -> Value {
    json!([
        {"uriTemplate": format!("{DOCUMENT}{{+path}}"), "name": "document",
         "title": "A CV or letter", "description": "By its path in the workspace"},
        {"uriTemplate": format!("{APPLICATION}{{id}}"), "name": "application",
         "title": "An application", "mimeType": "application/json",
         "description": "By its id: the posting, status, notes and dates"},
    ])
}

/// What is at `uri`; None where nothing is.
pub fn read(s: &Session, who: &Who, uri: &str) -> Done<Option<Value>> {
    let text =
        |kind: &str, text: String| Ok(Some(json!({"uri": uri, "mimeType": kind, "text": text})));
    if let Some(v) = VIEWS.iter().find(|v| v.uri == uri) {
        let said = format!("the client fetched {uri}");
        s.views_note(who, &format!("read {uri}"), json!({}), &said);
        return Ok(Some(
            json!({"uri": uri, "mimeType": PAGE, "text": v.html, "_meta": v.meta(s)}),
        ));
    }
    if uri.starts_with("skill://") {
        return match skills::find(uri) {
            Some(skill) => text("text/markdown", skill.text.into()),
            None => Ok(None),
        };
    }
    let named = |rest: &str| percent_decode_str(rest).decode_utf8_lossy().into_owned();
    let call = Call::reading(s, who, "resources/read");
    if let Some(rest) = uri.strip_prefix(DOCUMENT) {
        // Only what is listed as a document: not whatever else is in the
        // folder, or, by a path that climbs out of it, beside it.
        let rel = call.doc_path(&named(rest))?;
        let known = workspace::document_files(&s.ws);
        if !known.iter().any(|(path, _, _)| *path == rel) {
            return Ok(None);
        }
        return match documents::text(&s.ws, &rel)? {
            Some(it) => text(kind_of(&rel), it),
            None => Ok(None),
        };
    }
    if let Some(id) = uri.strip_prefix(APPLICATION).map(named) {
        if call.job(&id).is_err() {
            return Ok(None);
        }
        let args = json!({ "job_id": id });
        let args = Args(args.as_object().cloned().unwrap_or_default());
        let said = jobs::read_job(&call, &args)?;
        let it = said.content.first().and_then(|c| c["text"].as_str());
        return text("application/json", it.unwrap_or_default().into());
    }
    Ok(None)
}

/// When each document and application last changed, to tell a client that is
/// waiting to hear of it.
pub fn stamps(s: &Session) -> BTreeMap<String, u128> {
    let time = |t: std::time::SystemTime| {
        let since = t.duration_since(std::time::UNIX_EPOCH);
        since.map_or(0, |d| d.as_nanos())
    };
    let mut all = BTreeMap::new();
    for (rel, _, _) in workspace::document_files(&s.ws) {
        let changed = std::fs::metadata(s.ws.join(&rel)).and_then(|m| m.modified());
        all.insert(document_uri(&rel), changed.map_or(0, time));
    }
    let folder = std::fs::read_dir(s.ws.join(cvstudio_core::tracker::DIR));
    for file in folder.into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let changed = file.metadata().and_then(|m| m.modified());
        if let (Some(_), Ok(at)) = (name.strip_suffix(".yaml"), changed) {
            all.insert(format!("tracker/{name}"), time(at));
        }
    }
    all
}

/// The resource a changed file is: an application's file is not named by its
/// id alone.
pub fn changed(s: &Session, stamp: &str) -> Option<String> {
    let Some(name) = stamp.strip_prefix("tracker/") else {
        return Some(stamp.into());
    };
    let jobs = s.here.tracker.list(&s.ws, &Default::default()).ok()?;
    let is = |id: &&str| {
        let file = s.here.tracker.file_of(&s.ws, id).ok().flatten();
        file.is_some_and(|f| f.rsplit('/').next() == Some(name))
    };
    let ids = jobs.iter().map(|j| say(j, "id"));
    ids.into_iter().find(is).map(application_uri)
}
