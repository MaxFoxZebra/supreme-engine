//! The routes the interface asks, and what they work with.
//!
//! A route does its work in the workspace that is open and says it as JSON,
//! or gives an error, which [`sure`] turns into a refusal in words.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use base64::prelude::{Engine, BASE64_STANDARD as BASE64};
use serde_json::{json, Map, Value};

use crate::documents::Documents;
use crate::history::By;
use crate::provenance::Author;
use crate::router::{Request, Response, Router};
use crate::scans::Scans;
use crate::tracker::{self, Error, Filter, Tracker, TRASH_DAYS};
use crate::worker::Worker;
use crate::{
    applications, backups, claims, clip, desk, diff, documents, drawing, history, languages,
    letters, library, pages, paths, place, prefs, prep, provenance, py, sample, translations,
    workspace, yaml,
};

/// What the routes work with, and the tools of an AI client.
pub struct Here {
    /// The app's data folder.
    pub data: PathBuf,
    pub tracker: Tracker,
    pub worker: Arc<Worker>,
    /// Held while a document is changed: two saves at once would each start
    /// from the text without the other's.
    pub saving: Mutex<()>,
    shown: Shown,
    /// The workspace to go back to from the sample data.
    own: Mutex<Option<PathBuf>>,
    /// What a CV can be drawn with, once the worker has said.
    options: OnceLock<Value>,
}

/// How the interface is being shown.
#[derive(Clone, Default)]
pub struct Shown {
    /// The workspace was made by this start.
    pub first_run: bool,
    /// Over HTTP: where, and the key it takes.
    pub served: Option<(u16, String)>,
    /// The Assistant is there: whoever shows it answers its routes.
    pub assistant: bool,
}

type Body = Map<String, Value>;

/// The app's version: the same for every part of it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 40 MB, as text.
const LONGEST_IMPORT: usize = 56_000_000;

/// Answers a read of the open workspace.
type Read = fn(&Here, &Path, &Request) -> Result<Response, Error>;

/// Makes a change in the open workspace.
type Write = fn(&Here, &Path, &Body) -> Result<Response, Error>;

const READS: [(&str, Read); 31] = [
    ("/", |h, _, _| {
        let prefs = prefs::load(&h.data.join("prefs.json"));
        Ok(pages::with_boot("index.html", None, prefs))
    }),
    ("/api/docs", |_, _, _| Ok(pages::reference())),
    ("/api/openapi.json", |h, _, _| {
        Ok(ok(&pages::openapi(VERSION, h.shown.assistant)))
    }),
    ("/api/clip/known", |h, ws, req| {
        // The one application saved with this link, if any: what the window
        // needs to offer updating it rather than adding it twice.
        let want = clip::link_key(&req.query("url").unwrap_or_default());
        let same = |j: &tracker::Record| {
            let url = j.get("url").and_then(Value::as_str).unwrap_or_default();
            !want.is_empty() && !url.is_empty() && clip::link_key(url) == want
        };
        let jobs = h.tracker.list(ws, &Filter::default())?;
        let known = jobs.iter().find(|j| same(j)).map(|j| {
            let posting = j["description"].as_str().unwrap_or_default();
            json!({"id": j["id"], "company": j["company"], "title": j["title"], "url": j["url"],
                   "has_posting": !py::strip(posting).is_empty()})
        });
        Ok(ok(&json!({"job": known})))
    }),
    // What the app needs to draw itself.
    ("/api/state", |h, ws, _| {
        letters::convert_old(&h.tracker, ws, &h.worker);
        let sample = workspace::is_sample(&h.data, ws);
        let base = provenance::base_cv(ws)?;
        let options = h.options()?;
        let (port, key) = h.shown.served.clone().unzip();
        Ok(ok(&json!({
            "themes": options["themes"],
            "page_sizes": options["page_sizes"],
            "fonts": options["fonts"],
            "first_run": !sample && h.shown.first_run,
            "version": VERSION,
            "platform": match std::env::consts::OS {
                "macos" => "darwin",
                "windows" => "win32",
                os => os,
            },
            "assistant": h.shown.assistant,
            "server_launch": h.worker.call("launch", &json!({}))?,
            "api_token": key,
            "port": port,
            "documents": library::list(ws)?,
            "base": base.map(|b| json!({"path": b.path, "at": b.at, "missing": !b.exists})),
            "languages": languages::catalogue(),
            "photo": workspace::photo(ws),
            "workspace": place::real_path(ws)?.to_string_lossy(),
            "sample": sample,
            "starter": library::starter_untouched(ws),
        })))
    }),
    ("/api/doc", |h, ws, req| {
        Ok(ok(&json!(h.documents(ws).open(&asked(ws, req)?)?)))
    }),
    ("/api/thumb", |_, ws, req| {
        Ok(ok(&drawing::thumb(ws, &asked(ws, req)?)))
    }),
    ("/api/design-schema", |h, _, req| {
        let theme = req.query("theme").unwrap_or_else(|| "classic".into());
        Ok(ok(&h
            .worker
            .call("design_schema", &json!({ "theme": theme }))?))
    }),
    ("/api/posting", |h, _, req| {
        let link = json!({"url": req.query("url").unwrap_or_default()});
        found(422, h.worker.call("read_posting", &link))
    }),
    ("/api/letter/export", |h, ws, req| {
        let rel = asked(ws, req)?;
        let fmt = req.query("format").unwrap_or_else(|| "pdf".into());
        let facts = letters::facts(&h.tracker, ws, &rel);
        let ask = json!({"path": rel, "fmt": fmt, "facts": facts});
        file(h.worker.file("export", &ask))
    }),
    ("/api/pack", |h, ws, req| {
        let of = |k: &str| req.query(k).unwrap_or_default();
        let pack = match letters::Pack::of(&h.tracker, ws, &of("job")) {
            Err(Error::Bad(why)) => return Ok(Response::error(422, &why)),
            pack => pack?,
        };
        if pack.cv.is_none() && pack.letter.is_none() {
            let why = "This application has no CV or letter yet.";
            return Ok(Response::error(422, why));
        }
        let facts = pack.letter.as_ref();
        let facts = facts.map_or(json!({}), |rel| letters::facts(&h.tracker, ws, rel));
        let (zipped, posting) = (of("format") == "zip", of("posting"));
        let posting = matches!(posting.as_str(), "1" | "true");
        file(
            h.worker
                .file("pack", &pack.order(facts, &of("name"), zipped, posting)),
        )
    }),
    ("/api/ai", |h, _, _| {
        Ok(ok(&h.worker.call("clients", &json!({}))?))
    }),
    ("/api/skills", |h, _, _| {
        Ok(ok(&h.worker.call("skills", &json!({}))?))
    }),
    ("/api/asset", |_, ws, req| {
        let rel = asked(ws, req)?;
        let file = ws.join(&rel);
        if !file.is_file() {
            return Ok(Response::error(404, "file not found"));
        }
        Ok(Response {
            status: 200,
            ctype: desk::content_type(&rel).into(),
            body: std::fs::read(file)?,
            filename: None,
        })
    }),
    ("/api/search", |_, ws, req| {
        let q = req.query("q").unwrap_or_default();
        Ok(ok(&json!({"documents": library::search(ws, &q)?})))
    }),
    ("/api/pulse", |h, ws, _| {
        Ok(ok(&library::pulse(&h.tracker, ws, h.scans(ws).stamp())))
    }),
    ("/api/basediff", |_, ws, req| {
        let rel = asked(ws, req)?;
        let mut diff = provenance::base_diff(ws, &rel)?;
        diff["claims"] = claims::of_cv(ws, &rel)?.map_or(json!([]), |c| c.json()["claims"].take());
        Ok(ok(&diff))
    }),
    ("/api/jobs", |h, ws, req| {
        let (status, q, node) = (req.query("status"), req.query("q"), req.query("node"));
        let filter = Filter {
            status: status.as_deref(),
            q: q.as_deref(),
            node: node.as_deref(),
        };
        Ok(ok(&applications::list(&h.tracker, ws, &filter)?))
    }),
    ("/api/alerts", |h, ws, _| Ok(ok(&h.tracker.alerts(ws)?))),
    ("/api/funnel", |h, ws, req| {
        Ok(ok(&h.tracker.funnel(ws, req.query("since").as_deref())?))
    }),
    ("/api/calendar.ics", |h, ws, req| {
        let body = h.tracker.ics(ws, req.query("id").as_deref())?;
        Ok(Response::text("text/calendar; charset=utf-8", body))
    }),
    ("/api/jobs/trash", |h, ws, _| {
        let trash = h.tracker.list_trash(ws)?;
        Ok(ok(&json!({"trash": trash, "days": TRASH_DAYS})))
    }),
    ("/api/jobs/export", |h, ws, req| {
        let csv = req.query("format").as_deref() == Some("csv");
        let ctype = if csv { "text/csv" } else { "application/json" };
        Ok(Response::text(ctype, h.tracker.export(ws, csv)?))
    }),
    ("/api/jobs/prep", |h, ws, req| {
        let id = req.query("id").unwrap_or_default();
        found(404, prep::interview(&h.tracker, ws, &id))
    }),
    ("/api/jobs/draft", |h, ws, req| {
        let id = req.query("id").unwrap_or_default();
        found(404, prep::draft(&h.tracker, ws, &id))
    }),
    ("/api/pack/info", |h, ws, req| {
        let id = req.query("job").unwrap_or_default();
        found(
            422,
            letters::Pack::of(&h.tracker, ws, &id).map(|p| p.json()),
        )
    }),
    ("/api/backups", |h, ws, _| {
        Ok(ok(&json!({
            "backups": backups::listing(&h.data, ws)?,
            "folder": backups::folder(&h.data, ws)?,
            "keep": backups::KEEP,
            "sample": workspace::is_sample(&h.data, ws),
        })))
    }),
    ("/api/scans", |h, ws, _| Ok(ok(&h.scans(ws).state()?))),
    ("/api/history/recent", |h, ws, _| {
        Ok(ok(&json!({"changes": history::recent(&h.history(ws)?)})))
    }),
    ("/api/history", |h, ws, req| {
        let path = match h.versioned(ws, req)? {
            Ok(path) => path,
            Err(refused) => return Ok(refused),
        };
        Ok(ok(&json!({
            "path": path,
            "exists": ws.join(&path).is_file(),
            "versions": history::versions(&h.history(ws)?, &path),
        })))
    }),
    ("/api/history/diff", |h, ws, req| {
        let path = match h.versioned(ws, req)? {
            Ok(path) => path,
            Err(refused) => return Ok(refused),
        };
        let store = h.history(ws)?;
        let id = req.query("id").unwrap_or_default();
        let v = match version_of(&store, &path, &id) {
            Ok(v) => v,
            Err(why) => return Ok(Response::error(400, why)),
        };
        let then = history::text_of(&store, &v["hash"])?;
        let against = req.query("against").unwrap_or_else(|| "before".into());
        let (old, new) = if against == "now" {
            let file = ws.join(&path);
            let now = if file.is_file() {
                String::from_utf8_lossy(&std::fs::read(file)?).into_owned()
            } else {
                String::new()
            };
            (then, now)
        } else {
            (history::text_of(&store, &v["prev"])?, then)
        };
        Ok(ok(&json!({
            "version": v,
            "against": against,
            "lines": diff::lines(&old, &new),
            "summary": diff::summary(&old, &new),
        })))
    }),
];

const WRITES: [(&str, Write); 29] = [
    ("/api/new", |h, ws, body| {
        let given = |k: &str| body.get(k).filter(|v| py::truthy(v)).map(text).transpose();
        let name = given("name")?.unwrap_or("untitled");
        let from = given("from")?;
        let letter = given("kind")? == Some("letter");
        if letter && from.is_none() {
            let name = library::clean_name(name);
            if name.is_empty() {
                return Ok(Response::error(400, "Please give it a name."));
            }
            let mut body = body.clone();
            body.insert("name".into(), json!(name));
            return Ok(ok(&letters::start(&h.tracker, ws, &h.saving, &body)?));
        }
        let _mine = h.my_turn();
        match library::create(ws, name, letter, from) {
            Ok(Value::Null) => {
                let why = "Something with that name already exists.";
                Ok(Response::error(409, why))
            }
            made => done(400, made),
        }
    }),
    ("/api/doc/rename", |h, ws, body| {
        let of = |k: &str| body.get(k).map_or(Ok(""), text);
        let _mine = h.my_turn();
        done(
            409,
            library::rename(&h.tracker, ws, of("path")?, of("name")?),
        )
    }),
    ("/api/doc/delete", |h, ws, body| {
        let path = body.get("path").map_or(Ok(""), text)?;
        let _mine = h.my_turn();
        done(409, library::delete(&h.tracker, ws, path))
    }),
    ("/api/save", |h, ws, body| h.documents(ws).save(body)),
    ("/api/render", |h, ws, body| {
        let rel = documents::named(ws, body.get("path"))?;
        let facts = match documents::is_letter(&rel) {
            true => letters::facts(&h.tracker, ws, &rel),
            false => Value::Null,
        };
        let ask = json!({"path": rel, "facts": facts});
        Ok(ok(&h.worker.call("render", &ask)?))
    }),
    ("/api/photo", |_, ws, body| {
        let data = BASE64.decode(body.get("data").map(py::to_str).unwrap_or_default());
        let saved = drawing::save_photo(ws, &data.unwrap_or_default());
        let photo = match saved {
            Err(Error::Bad(why)) => return Ok(not_ok(&why)),
            photo => photo?,
        };
        let on = body.get("path").filter(|p| py::truthy(p));
        let on = on.map(|p| documents::named(ws, Some(p))).transpose()?;
        let shown = on.map(|rel| translations::photo_ref(ws, &rel));
        Ok(ok(&json!({"ok": true, "photo": photo, "ref": shown})))
    }),
    ("/api/photo/remove", |h, ws, _| {
        Ok(ok(&drawing::remove_photo(&h.documents(ws))?))
    }),
    ("/api/language/add", |h, ws, body| {
        let rel = documents::named(ws, body.get("path"))?;
        let _mine = h.my_turn();
        match translations::add(ws, &h.worker, &rel, &language(body)) {
            Err(Error::Bad(why)) => Ok(not_ok(&why)),
            made => Ok(ok(&and_ok(made?))),
        }
    }),
    ("/api/language/done", |h, ws, body| {
        let rel = documents::named(ws, body.get("path"))?;
        let _mine = h.my_turn();
        Ok(ok(&translations::mark_current(ws, &rel)?))
    }),
    ("/api/language/set", |h, ws, body| {
        let rel = documents::named(ws, body.get("path"))?;
        let _mine = h.my_turn();
        let made = translations::set_language(ws, &h.worker, &rel, &language(body))?;
        Ok(ok(&and_ok(made)))
    }),
    ("/api/import", |h, _, body| {
        let of = |k: &str| body.get(k).map(py::to_str).unwrap_or_default();
        let data = of("data");
        if data.len() > LONGEST_IMPORT {
            return Ok(not_ok(
                "That file is over 40 MB. LinkedIn's basic archive is much smaller: choose \
                 Profile, Positions, Education and Skills when you request it.",
            ));
        }
        let ask = json!({"name": of("name"), "data": data});
        match h.worker.call("import", &ask) {
            Err(Error::Bad(why)) => Ok(not_ok(&why)),
            made => Ok(ok(&made?)),
        }
    }),
    ("/api/ats/fix", |h, ws, body| {
        let rel = documents::named(ws, body.get("path"))?;
        let name = body.get("fix").map(py::to_str).unwrap_or_default();
        let fix = drawing::fix(&name);
        let fix = fix.ok_or_else(|| Error::Bad(format!("Unknown fix: {name}")))?;
        h.documents(ws).edit(&rel, &fix, "save")?;
        Ok(ok(&h.report(ws, body)?))
    }),
    ("/api/review", |h, ws, body| h.documents(ws).resolve(body)),
    ("/api/basediff/revert", |h, ws, body| {
        h.documents(ws).revert(body)
    }),
    ("/api/base", |h, ws, body| h.documents(ws).set_base(body)),
    ("/api/jobs", |h, ws, body| {
        let mut body = body.clone();
        let given = |k: &str| body.get(k).filter(|v| py::truthy(v));
        if let (None, Some(company)) = (given("logo"), given("company")) {
            let logo = workspace::stored_logo(ws, text(company)?);
            body.insert("logo".into(), json!(logo));
        }
        let made = h
            .tracker
            .add(ws, &body, |s| languages::detect(s).map(String::from));
        Ok(ok(&json!(made?)))
    }),
    ("/api/jobs/update", |h, ws, body| {
        Ok(ok(&json!(h.tracker.update(ws, id(body)?, body)?)))
    }),
    ("/api/jobs/delete", |h, ws, body| {
        h.tracker.delete(ws, id(body)?)?;
        Ok(ok(&json!({"ok": true})))
    }),
    ("/api/jobs/restore", |h, ws, body| {
        let back = h.tracker.restore(ws, id(body)?);
        found(404, back.map(|row| json!(row)))
    }),
    ("/api/jobs/prep", |h, ws, body| {
        found(404, prep::save(&h.tracker, ws, id(body)?, body.get("prep")))
    }),
    ("/api/letter/new", |h, ws, body| {
        Ok(ok(&letters::start(&h.tracker, ws, &h.saving, body)?))
    }),
    ("/api/history/restore", |h, ws, body| {
        let raw = body.get("path").map_or(Ok(""), text)?;
        let Some(path) = workspace::inside(ws, raw)? else {
            return Ok(outside());
        };
        let store = h.history(ws)?;
        let v = match version_of(&store, &path, id(body)?) {
            Ok(v) if v["deleted"] == true => {
                Err("That version is the file being deleted. Restore the one before it.")
            }
            v => v,
        };
        let v = match v {
            Ok(v) => v,
            Err(why) => return Ok(Response::error(400, why)),
        };
        let then = history::text_of(&store, &v["hash"])?;
        if path.starts_with(&format!("{}/", tracker::DIR)) {
            h.tracker.put_text(ws, &path, &then)?;
        } else {
            h.documents(ws).restore(&path, &then)?;
        }
        let at = v["at"].as_str().unwrap_or_default();
        let when = py::head(at, 16).replace('T', " ");
        let note = format!("Restored the version of {when}");
        h.note(
            ws,
            &By {
                who: "you",
                tool: Some("restore"),
                note: Some(&note),
                ..By::default()
            },
        );
        Ok(ok(&json!({"ok": true, "path": path, "restored": v})))
    }),
    ("/api/scans/record", |h, ws, body| {
        found(400, h.scans(ws).record(body))
    }),
    ("/api/scans/decide", |h, ws, body| {
        let keys: Vec<String> = match body.get("keys").filter(|k| py::truthy(k)) {
            None => vec![],
            Some(Value::Array(keys)) => keys.iter().map(py::to_str).collect(),
            Some(_) => return Err(Error::Unsure("keys that are not a list".into())),
        };
        let status = body.get("status").map(py::to_str).unwrap_or_default();
        found(400, h.scans(ws).decide(&keys, &status))
    }),
    ("/api/scans/add", |h, ws, body| {
        found(400, h.scans(ws).add(&key(body)))
    }),
    ("/api/scans/undo", |h, ws, body| {
        let job = body.get("job_id").filter(|j| py::truthy(j));
        let job = job.map(text).transpose()?;
        found(400, h.scans(ws).undo(&key(body), job))
    }),
    ("/api/scans/create", |h, ws, _| {
        found(400, h.scans(ws).create())
    }),
    ("/api/backups/new", |h, ws, _| {
        if workspace::is_sample(&h.data, ws) {
            let why = "Sample data is not backed up; it is made fresh each time.";
            return Ok(Response::error(409, why));
        }
        let mut made = backups::make(&h.data, ws, "manual")?;
        made["ok"] = json!(true);
        Ok(ok(&made))
    }),
    ("/api/backups/restore", |h, ws, body| {
        if workspace::is_sample(&h.data, ws) {
            return Ok(Response::error(
                409,
                "Go back to your workspace to restore it.",
            ));
        }
        let name = body.get("name").map_or(Ok(""), text)?;
        match backups::restore(&h.data, ws, name, &h.index()) {
            Ok(mut done) => {
                // One from before the applications were files: what it holds
                // is what was asked for.
                h.tracker.migrate(ws, &h.worker, true)?;
                done["ok"] = json!(true);
                Ok(ok(&done))
            }
            Err(backups::Refused::Gone) => {
                Ok(Response::error(404, "That backup no longer exists."))
            }
            Err(backups::Refused::Unsure(why)) => Err(Error::Unsure(why)),
            // Some files are back and some are not: say so, do not start over.
            Err(backups::Refused::Io(e)) => Err(e.into()),
        }
    }),
];

/// What changes nothing in the workspace, and so is no part of its history.
const ERRANDS: [(&str, Write); 10] = [
    ("/api/preview", |h, ws, body| {
        let ask = json!({"path": documents::named(ws, body.get("path"))?,
                         "text": body.get("yaml"), "patches": body.get("patches")});
        Ok(ok(&h.worker.call("preview", &ask)?))
    }),
    ("/api/theme-preview", |h, ws, body| {
        let ask = json!({"path": documents::named(ws, body.get("path"))?,
                         "theme": body.get("theme").map(py::to_str).unwrap_or_default(),
                         "patches": body.get("patches")});
        Ok(ok(&h.worker.call("theme_preview", &ask)?))
    }),
    ("/api/ats", |h, ws, body| Ok(ok(&h.report(ws, body)?))),
    ("/api/ai/connect", |h, _, body| {
        Ok(ok(&h.worker.call("connect", &client(body))?))
    }),
    ("/api/skills/install", |h, _, body| {
        let client = client(body);
        let said = h.worker.call("install_skills", &client)?;
        if said["state"].is_null() {
            let why = format!("unknown client: {}", py::to_str(&client["client"]));
            return Err(Error::Bad(why));
        }
        Ok(ok(&said))
    }),
    ("/api/skills/package", |h, _, _| {
        Ok(ok(&h.worker.call("package_skills", &json!({}))?))
    }),
    ("/api/sample", |h, ws, body| {
        let mut own = h.own.lock().unwrap_or_else(|e| e.into_inner());
        let there = workspace::is_sample(&h.data, ws);
        if !body.get("on").is_some_and(py::truthy) {
            if let (true, Some(own)) = (there, own.take()) {
                h.worker.open(own);
            }
            return Ok(ok(&json!({"ok": true})));
        }
        let many = body.get("applications").and_then(Value::as_u64);
        let folder = h.data.join("sample");
        let made = sample::build(h, &folder, many.unwrap_or(64))?;
        if !there {
            *own = Some(ws.to_path_buf());
            h.worker.open(folder);
        }
        Ok(ok(&and_ok(made)))
    }),
    ("/api/open", |_, _, body| {
        let link = body.get("url").map(py::to_str).unwrap_or_default();
        if !desk::is_web(&link) {
            return Ok(Response::error(400, "Only web links can be opened."));
        }
        Ok(tried(desk::browse(&link)))
    }),
    ("/api/download", |_, _, body| {
        let of = |k: &str| body.get(k).map(py::to_str).unwrap_or_default();
        let Ok(data) = BASE64.decode(of("data")) else {
            return Ok(Response::error(400, "That file did not arrive whole."));
        };
        let Some(folder) = desk::downloads() else {
            return Ok(Response::error(400, "There is no Downloads folder."));
        };
        let saved = match desk::save(&folder, &of("name"), &data) {
            Ok(saved) => saved,
            Err(Error::Bad(why)) => return Ok(Response::error(400, &why)),
            Err(e) => return Ok(Response::error(500, &e.to_string())),
        };
        // It is saved, whether or not the file manager can show it.
        let _ = desk::show(&saved);
        let name = saved.file_name().unwrap_or_default().to_string_lossy();
        Ok(ok(
            &json!({"ok": true, "name": name, "path": saved.to_string_lossy()}),
        ))
    }),
    ("/api/reveal", |h, ws, body| {
        let given = |k: &str| body.get(k).filter(|v| py::truthy(v));
        let target = if given("logs").is_some() {
            let logs = h.data.join("logs");
            std::fs::create_dir_all(&logs)?;
            logs
        } else if given("scans").is_some() {
            h.scans(ws).folder_made()?
        } else if let Some(path) = given("path") {
            ws.join(documents::named(ws, Some(path))?)
        } else {
            ws.to_path_buf()
        };
        if !target.exists() {
            return Ok(Response::error(404, "file not found"));
        }
        Ok(tried(desk::show(&target)))
    }),
];

fn tried(done: std::io::Result<()>) -> Response {
    match done {
        Ok(()) => ok(&json!({"ok": true})),
        Err(e) => Response::error(500, &e.to_string()),
    }
}

/// Everything the interface asks, answered.
pub fn router(worker: Arc<Worker>, shown: Shown) -> Router {
    let mut r = Router::new();
    let Some(mut here) = Here::open(worker) else {
        return r.route("GET", "/", |_| {
            Response::error(500, "There is no folder for the app's data.")
        });
    };
    here.shown = shown;
    let file = here.data.join("prefs.json");
    let here = Arc::new(here);
    for (path, answer) in READS {
        let h = here.clone();
        r = r.route("GET", path, move |req| {
            // Asked each time: it changes when the sample data is opened.
            let ws = h.worker.workspace();
            sure(path, answer(&h, &ws, req))
        });
    }
    for (path, run) in ERRANDS {
        let h = here.clone();
        r = r.route("POST", path, move |req| {
            let ws = h.worker.workspace();
            match body(req) {
                Some(body) => sure(path, run(&h, &ws, &body)),
                None => Response::error(400, "bad request"),
            }
        });
    }
    for (path, change) in WRITES {
        let h = here.clone();
        r = r.route("POST", path, move |req| {
            let ws = h.worker.workspace();
            let Some(body) = body(req) else {
                return Response::error(400, "bad request");
            };
            // What is found changed before is somebody else's doing, and
            // what is found after is yours.
            h.note(
                &ws,
                &By {
                    who: "elsewhere",
                    ..By::default()
                },
            );
            let reply = sure(path, change(&h, &ws, &body));
            h.note(
                &ws,
                &By {
                    who: "you",
                    tool: path.strip_prefix("/api/"),
                    ..By::default()
                },
            );
            reply
        });
    }

    let h = here.clone();
    r = r.folder("/cvfont/", move |req| {
        let folder = h.options().ok();
        match folder.as_ref().and_then(|o| o["font_folder"].as_str()) {
            Some(folder) => drawing::font(Path::new(folder), &req.path()["/cvfont/".len()..]),
            None => Response::error(404, "not found"),
        }
    });
    r = r.route("GET", "/api/clip", |_| ok(&clip::state()));
    r.route("POST", "/api/prefs", move |req| {
        let Some(body) = body(req) else {
            return Response::error(400, "bad request");
        };
        let (changes, replace) = match (body.get("replace"), body.get("set")) {
            (Some(Value::Object(all)), _) => (all.clone(), true),
            (_, Some(Value::Object(set))) => (set.clone(), false),
            (_, None | Some(Value::Null)) => (Map::new(), false),
            _ => return Response::error(400, "bad request"),
        };
        match prefs::save(&file, changes, replace) {
            Ok(all) => ok(&json!({"ok": true, "prefs": all})),
            Err(e) => Response::error(500, &e.to_string()),
        }
    })
}

/// The answer, or why there is none.
fn sure(path: &str, answer: Result<Response, Error>) -> Response {
    answer.unwrap_or_else(|e| {
        let status = match &e {
            Error::Bad(_) => 400,
            Error::Denied(_) => 403,
            Error::Missing(_) => 404,
            _ => {
                eprintln!("{path}: {e}");
                500
            }
        };
        Response::error(status, &e.to_string())
    })
}

/// What the interface shows beside the thing it asked for, rather than as a
/// request that failed.
fn not_ok(why: &str) -> Response {
    ok(&json!({"ok": false, "error": why}))
}

fn and_ok(mut done: Value) -> Value {
    done["ok"] = json!(true);
    done
}

fn file(made: Result<Response, Error>) -> Result<Response, Error> {
    match made {
        Err(Error::Bad(why)) => Ok(Response::error(422, &why)),
        made => made,
    }
}

/// The document a read is about.
fn asked(ws: &Path, req: &Request) -> Result<String, Error> {
    documents::named(ws, req.query("path").map(Value::String).as_ref())
}

fn language(body: &Body) -> String {
    let code = body.get("language").filter(|c| py::truthy(c));
    code.map(py::to_str).unwrap_or_default()
}

fn client(body: &Body) -> Value {
    json!({"client": body.get("client").map(py::to_str).unwrap_or_default()})
}

fn ok(v: &Value) -> Response {
    Response::json(200, v)
}

/// What was sent, if it is an object; nothing at all is an empty one.
fn body(req: &Request) -> Option<Body> {
    match req.body.as_slice() {
        b"" => Some(Map::new()),
        b => serde_json::from_slice(b).ok(),
    }
}

fn text(v: &Value) -> Result<&str, Error> {
    v.as_str()
        .ok_or_else(|| Error::Unsure("something other than text".into()))
}

fn id(body: &Body) -> Result<&str, Error> {
    body.get("id").map_or(Ok(""), text)
}

fn key(body: &Body) -> String {
    body.get("key").map(py::to_str).unwrap_or_default()
}

/// The answer, or `refused` with why there is none.
fn found(refused: u16, done: Result<Value, Error>) -> Result<Response, Error> {
    match done {
        Err(Error::Bad(why)) => Ok(Response::error(refused, &why)),
        done => Ok(ok(&done?)),
    }
}

/// What became of a document, or `refused` with why nothing did.
fn done(refused: u16, made: Result<Value, library::Refused>) -> Result<Response, Error> {
    use library::Refused;
    Ok(match made {
        Ok(v) => ok(&v),
        Err(Refused::Gone) => Response::error(404, "That document no longer exists."),
        Err(Refused::Outside) => Response::error(403, "path outside the workspace"),
        Err(Refused::No(why)) => Response::error(refused, &why),
        Err(Refused::Failed(e)) => return Err(e),
    })
}

fn outside() -> Response {
    Response::error(400, "path outside the workspace")
}

fn version_of(store: &Path, path: &str, id: &str) -> Result<Value, &'static str> {
    let v = history::version(store, id).ok_or("No such version.")?;
    if v["path"] != *path {
        return Err("That version is of another file.");
    }
    Ok(v)
}

impl Here {
    /// None where there is no folder for the app's data.
    pub fn open(worker: Arc<Worker>) -> Option<Self> {
        // A file the core's own YAML reader is not certain of is read by the
        // worker's, which is the one that decides.
        let ask = Arc::downgrade(&worker);
        yaml::ask_when_unsure(move |text| {
            match ask.upgrade()?.call("yaml", &json!({ "text": text })) {
                Ok(mut said) => Some(Ok(said["value"].take())),
                Err(Error::Bad(why)) => Some(Err(why)),
                Err(_) => None,
            }
        });
        let here = Self::at(paths::app_data_dir()?, worker);
        // Applications from before they were files. Asked for anything about
        // them until that works, the tracker says so.
        let ws = here.worker.workspace();
        if let Err(e) = here.tracker.migrate(&ws, &here.worker, false) {
            eprintln!("applications.db: {e}");
        }
        Some(here)
    }

    /// With the app's own things in `data`.
    pub fn at(data: PathBuf, worker: Arc<Worker>) -> Self {
        Self {
            tracker: Tracker::new(data.join("index")),
            data,
            worker,
            saving: Mutex::default(),
            shown: Shown::default(),
            own: Mutex::default(),
            options: OnceLock::new(),
        }
    }

    /// Where the applications' locks are.
    fn index(&self) -> PathBuf {
        self.data.join("index")
    }

    /// The themes, fonts and page sizes there are: the same for as long as
    /// the app runs.
    pub fn options(&self) -> Result<&Value, Error> {
        if let Some(known) = self.options.get() {
            return Ok(known);
        }
        let said = self.worker.call("options", &json!({}))?;
        Ok(self.options.get_or_init(|| said))
    }

    /// What an applicant tracking system makes of a CV, against the posting
    /// that was pasted or that of the application it is for.
    fn report(&self, ws: &Path, body: &Body) -> Result<Value, Error> {
        let rel = documents::named(ws, body.get("path"))?;
        let id = body.get("job_id").filter(|id| py::truthy(id));
        let id = id.map(py::to_str);
        let job = applications::of_cv(&self.tracker, ws, &rel, id.as_deref())?;
        let ask = json!({"path": rel, "job": job, "posting": body.get("posting")});
        self.worker.call("report", &ask)
    }

    /// Held while documents are changed: one change at a time.
    fn my_turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.saving.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn documents<'a>(&'a self, ws: &'a Path) -> Documents<'a> {
        Documents {
            ws,
            tracker: &self.tracker,
            worker: &self.worker,
            turn: &self.saving,
            by: Author::YOU,
        }
    }

    pub fn scans<'a>(&'a self, ws: &'a Path) -> Scans<'a> {
        Scans {
            ws,
            data: &self.data,
            tracker: &self.tracker,
            worker: &self.worker,
            by: "",
        }
    }

    /// This workspace's history.
    pub fn history(&self, ws: &Path) -> std::io::Result<PathBuf> {
        Ok(self.data.join("history").join(place::key(ws)?))
    }

    /// Look for files that changed and keep their new versions, as `by`'s.
    /// Never what fails the request it sits beside.
    pub fn note(&self, ws: &Path, by: &By) {
        if !ws.is_dir() || workspace::is_sample(&self.data, ws) {
            return;
        }
        let files = workspace::versioned_files(ws);
        let done = self
            .history(ws)
            .and_then(|store| history::sweep(&store, ws, &files, by));
        if let Err(e) = done {
            eprintln!("history: {e}");
        }
    }

    /// The file a history request is about: by its path, or by the
    /// application it holds. The inner error is the reply when there is none.
    fn versioned(&self, ws: &Path, req: &Request) -> Result<Result<String, Response>, Error> {
        let path = match (req.query("path"), req.query("job")) {
            (Some(path), _) => path,
            (None, Some(job)) => match self.tracker.file_of(ws, &job)? {
                Some(file) => file,
                None => return Ok(Err(Response::error(404, "No such application."))),
            },
            (None, None) => String::new(),
        };
        Ok(workspace::inside(ws, &path)?.ok_or_else(outside))
    }
}

/// Start the day's backups of whichever workspace is open.
pub fn start_backups(worker: &Arc<Worker>) {
    if let Some(data) = paths::app_data_dir() {
        backups::daily(data, Arc::downgrade(worker));
    }
}
