//! The routes the core answers itself, with a stand-in worker behind them.
//! What the answers hold is checked against Python by server/checks/coretest.py;
//! here, who answers, about which workspace, and what is refused.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cvstudio_core::{api, Request, Response, Router, Worker, WorkerSpec};
use serde_json::{json, Value};

/// One folder for the whole run: the data folder is found through the
/// environment, which every test shares.
fn scratch() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("cvs-api-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::env::set_var("CVSTUDIO_DATA_DIR", d.join("data"));
        d
    })
    .clone()
}

fn workspace(name: &str, company: &str) -> PathBuf {
    let ws = scratch().join(name);
    std::fs::create_dir_all(ws.join("tracker")).unwrap();
    let text = format!("company: {company}\ntitle: SRE\nstatus: applied\n");
    std::fs::write(ws.join("tracker/a.yaml"), text).unwrap();
    ws
}

fn app(ws: &Path) -> Router {
    scratch();
    let mut s = WorkerSpec::new(env!("CARGO_BIN_EXE_fake-worker")).env("FAKE_WORKER_WS", ws);
    s.ready_timeout = Duration::from_secs(20);
    let worker = Arc::new(Worker::new(s));
    worker.start().unwrap();
    api::router(worker)
}

fn get(r: &Router, target: &str) -> Response {
    r.dispatch(&Request::new("GET", target, Vec::new()))
}

fn post(r: &Router, target: &str, body: &str) -> Response {
    r.dispatch(&Request::new("POST", target, body))
}

fn body(r: &Response) -> Value {
    serde_json::from_slice(&r.body).expect("a JSON body")
}

#[test]
fn reads_the_tracker_of_the_open_workspace() {
    let (one, two) = (workspace("one", "Acme"), workspace("two", "Beta"));
    let r = app(&one);
    let first = |r: &Router| body(&get(r, "/api/jobs/export"))[0]["company"].clone();
    assert_eq!(first(&r), "Acme");
    get(&r, &format!("/open?{}", two.display()));
    assert_eq!(first(&r), "Beta");
    let csv = get(&r, "/api/jobs/export?format=csv");
    assert_eq!(csv.ctype, "text/csv");
    assert!(String::from_utf8(csv.body).unwrap().contains("Beta"));
    assert_eq!(body(&get(&r, "/api/funnel?since="))["totals"]["applied"], 1);
    assert_eq!(
        body(&get(&r, "/api/funnel?since=2999"))["totals"]["applied"],
        0
    );
    assert_eq!(
        body(&get(&r, "/api/jobs/trash")),
        json!({"trash": [], "days": 30})
    );
    assert_eq!(body(&get(&r, "/api/alerts"))["total"], 0);
    assert!(get(&r, "/api/calendar.ics")
        .ctype
        .starts_with("text/calendar"));
}

#[test]
fn leaves_to_the_worker_what_it_is_not_sure_of() {
    let ws = workspace("odd", "Acme");
    let r = app(&ws);
    assert_ne!(body(&get(&r, "/api/alerts")), "the worker");
    std::fs::write(ws.join("tracker/b.yaml"), "company: [unclosed\n").unwrap();
    assert_eq!(body(&get(&r, "/api/alerts")), "the worker");
    std::fs::remove_file(ws.join("tracker/b.yaml")).unwrap();
    assert_ne!(body(&get(&r, "/api/alerts")), "the worker");
    // Writing is still the worker's.
    assert_eq!(body(&post(&r, "/api/jobs/trash", "{}")), "the worker");
    assert_eq!(body(&post(&r, "/api/jobs", "{}")), "the worker");
    // With no worker running, nobody knows which workspace is open.
    get(&r, "/die");
    assert_eq!(body(&get(&r, "/api/alerts")), "the worker");
}

#[test]
fn saves_preferences() {
    let r = app(&workspace("prefs", "Acme"));
    let a = post(&r, "/api/prefs", r#"{"set": {"theme": "dark", "n": 1}}"#);
    assert_eq!(
        body(&a),
        json!({"ok": true, "prefs": {"theme": "dark", "n": 1}})
    );
    let b = post(&r, "/api/prefs", r#"{"set": {"n": 2}}"#);
    assert_eq!(body(&b)["prefs"], json!({"theme": "dark", "n": 2}));
    let c = post(&r, "/api/prefs", r#"{"replace": {"x": null}}"#);
    assert_eq!(body(&c)["prefs"], json!({"x": null}));
    assert_eq!(
        body(&post(&r, "/api/prefs", ""))["prefs"],
        json!({"x": null})
    );
    for bad in ["[]", "{", r#"{"set": 3}"#] {
        assert_eq!(post(&r, "/api/prefs", bad).status, 400, "{bad}");
    }
    let big = json!({"set": {"big": "x".repeat(300_000)}}).to_string();
    let refused = post(&r, "/api/prefs", &big);
    assert_eq!(refused.status, 500);
    assert!(body(&refused)["error"]
        .as_str()
        .unwrap()
        .contains("too large"));
    assert!(scratch().join("data/prefs.json").exists());
}

#[test]
fn queries_are_read_as_python_reads_them() {
    let q = |t: &str| Request::new("GET", t, Vec::new()).query("a");
    assert_eq!(q("/x?a=1&a=2").as_deref(), Some("1"));
    assert_eq!(q("/x?b=1&a=x+y%20z%C3%A9%2").as_deref(), Some("x y zé%2"));
    assert_eq!(q("/x?a=&a=2").as_deref(), Some("2"));
    assert_eq!((q("/x?a"), q("/x"), q("/x?b=a")), (None, None, None));
}
