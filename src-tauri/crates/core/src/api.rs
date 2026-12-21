//! The routes the core answers itself.
//!
//! Each does what the route of the same name in
//! server/studio_core/http_server.py does, and hands the request on to the
//! worker (by returning None) when it cannot be certain of giving its answer.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::router::{Request, Response, Router};
use crate::tracker::{Error, Tracker, TRASH_DAYS};
use crate::worker::Worker;
use crate::{paths, prefs};

/// Where the app keeps its own things, and who answers the rest.
pub fn router(worker: Arc<Worker>) -> Router {
    let mut r = Router::new(Some(worker.clone()));
    // Without a data folder there are no locks to share and no preferences
    // file: the worker, which has its own fallback, does it all.
    let Some(data) = paths::app_data_dir() else {
        return r;
    };
    let tracker = Arc::new(Tracker::new(data.join("index")));

    // The tracker's reads. Its writes stay with the worker until history,
    // which notes what the folder was before and after each, is here too.
    type Answer = fn(&Tracker, &PathBuf, &Request) -> Result<Response, Error>;
    let reads: [(&str, Answer); 5] = [
        ("/api/alerts", |t, ws, _| Ok(ok(&t.alerts(ws)?))),
        ("/api/funnel", |t, ws, req| {
            Ok(ok(&t.funnel(ws, req.query("since").as_deref())?))
        }),
        ("/api/calendar.ics", |t, ws, req| {
            let body = t.ics(ws, req.query("id").as_deref())?;
            Ok(Response::text("text/calendar; charset=utf-8", body))
        }),
        ("/api/jobs/trash", |t, ws, _| {
            Ok(ok(&json!({"trash": t.list_trash(ws)?, "days": TRASH_DAYS})))
        }),
        ("/api/jobs/export", |t, ws, req| {
            let csv = req.query("format").as_deref() == Some("csv");
            let ctype = if csv { "text/csv" } else { "application/json" };
            Ok(Response::text(ctype, t.export(ws, csv)?))
        }),
    ];
    for (path, answer) in reads {
        let (tracker, worker) = (tracker.clone(), worker.clone());
        r = r.route("GET", path, move |req| {
            // The open workspace is the worker's to say: it changes when the
            // sample data is opened.
            let ws = worker.workspace()?;
            answer(&tracker, &ws, req).ok()
        });
    }

    let file = data.join("prefs.json");
    r.route("POST", "/api/prefs", move |req| {
        let body = match req.body.as_slice() {
            b"" => b"{}",
            b => b,
        };
        let Ok(Value::Object(body)) = serde_json::from_slice(body) else {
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
            Err(e) => Response::error(500, &format!("ValueError: {e}")),
        }
    })
}

fn ok(v: &Value) -> Response {
    Response::json(200, v)
}
