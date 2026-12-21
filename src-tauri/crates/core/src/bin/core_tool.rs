//! The core's functions over stdin and stdout, for server/checks/coretest.py,
//! which asks Python the same things and compares. Not part of the app.
//!
//! One JSON object per line: `{"op": "list", "ws": "...", ...}` in, and out
//! `{"ok": ...}`, `{"unsure": "why"}` (left to Python) or `{"bad": "why"}`
//! (refused, in words for the user). `start` starts a worker and `ask` sends
//! it a request the way the app does, through the router.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

use cvstudio_core::tracker::{self, lifecycle, Error, Filter, Record, Tracker};
use cvstudio_core::{api, paths, yaml, Request, Router, Worker, WorkerSpec};
use serde_json::{json, Value};

fn main() {
    let tracker = Tracker::here().expect("a data folder");
    let mut app: Option<Router> = None;
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let req: Value = serde_json::from_str(&line).expect("a JSON object");
        let done = match req["op"].as_str() {
            Some("start") => {
                start(&req).map(|r| json!(app.insert(r).is_native("GET", "/api/funnel")))
            }
            Some("ask") => Ok(ask(app.as_ref().expect("started"), &req)),
            _ => run(&tracker, &req),
        };
        let reply = match done {
            Ok(v) => json!({ "ok": v }),
            Err(Error::Unsure(e)) => json!({ "unsure": e }),
            Err(Error::Bad(e)) => json!({ "bad": e }),
            Err(Error::Io(e)) => json!({ "io": e.to_string() }),
        };
        writeln!(out, "{reply}").expect("stdout");
        out.flush().expect("stdout");
    }
}

fn start(req: &Value) -> Result<Router, Error> {
    let mut spec = WorkerSpec::new(req["program"].as_str().expect("a program"));
    for a in req["args"].as_array().into_iter().flatten() {
        spec = spec.arg(a.as_str().expect("text"));
    }
    let worker = Arc::new(Worker::new(spec));
    worker.start().map_err(Error::Bad)?;
    Ok(api::router(worker))
}

fn ask(app: &Router, req: &Value) -> Value {
    let s = |k: &str| req[k].as_str().unwrap_or_default();
    let r = app.dispatch(&Request::new(s("method"), s("target"), s("body")));
    json!({"status": r.status, "ctype": r.ctype, "text": String::from_utf8_lossy(&r.body)})
}

fn run(t: &Tracker, req: &Value) -> Result<Value, Error> {
    let s = |k: &str| req[k].as_str();
    let ws = PathBuf::from(s("ws").unwrap_or_default());
    let id = s("id").unwrap_or_default();
    let empty = Record::new();
    let data = req["data"].as_object().unwrap_or(&empty);
    let ws = ws.as_path();
    Ok(match s("op").unwrap_or_default() {
        "yaml_load" => yaml::load(s("text").unwrap_or_default()).map_err(|e| Error::Unsure(e.0))?,
        "yaml_dump" => json!(yaml::dump(data)),
        "data_dir" => json!(paths::app_data_dir()),
        "lifecycle" => json!({
            "table": lifecycle::LIFECYCLE.map(|(n, stage, live, next)| json!([n, stage, live, next])),
            "nodes": lifecycle::nodes(),
            "flows": lifecycle::FLOWS,
        }),
        "scores" => {
            let all = req["all"].as_array().expect("a list");
            all.iter()
                .map(|c| tracker::match_score(c.as_array().expect("criteria")))
                .collect::<Vec<_>>()
                .into()
        }
        "list" => {
            let f = Filter {
                status: s("status"),
                q: s("q"),
                node: s("node"),
            };
            json!(t.list(ws, &f)?)
        }
        "conflicts" => json!(t.conflicts(ws)?),
        "stamp" => json!(t.stamp(ws)?),
        "trash" => json!(t.list_trash(ws)?),
        "alerts" => t.alerts(ws)?,
        "funnel" => t.funnel(ws, s("since"))?,
        "ics" => json!(t.ics(ws, s("id"))?),
        "export" => json!(t.export(ws, s("format") == Some("csv"))?),
        "add" => json!(t.add(ws, data, |_| s("language").map(String::from))?),
        "update" => json!(t.update(ws, id, data)?),
        "set_stored" => json!(t.set_stored(ws, id, data)?),
        "logo" => json!(t.set_company_logo(
            ws,
            s("company").unwrap_or_default(),
            s("logo").unwrap_or_default()
        )?),
        "delete" => json!(t.delete(ws, id)?),
        "restore" => json!(t.restore(ws, id)?),
        op => panic!("no such op: {op}"),
    })
}
