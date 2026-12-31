//! The routes the core answers itself, with a stand-in worker behind them.
//! What they do with a real one is for the checks in server/checks; here,
//! about which workspace, and what is refused.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cvstudio_core::api::{self, Shown};
use cvstudio_core::{Request, Response, Router, Worker, WorkerSpec};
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

fn worker(ws: &Path) -> Arc<Worker> {
    scratch();
    let mut s = WorkerSpec::new(env!("CARGO_BIN_EXE_fake-worker"));
    s.ready_timeout = Duration::from_secs(20);
    Arc::new(Worker::new(s, ws))
}

fn app(ws: &Path) -> Router {
    api::router(worker(ws), Shown::default())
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
    let worker = worker(&one);
    let r = api::router(worker.clone(), Shown::default());
    let first = |r: &Router| body(&get(r, "/api/jobs/export"))[0]["company"].clone();
    assert_eq!(first(&r), "Acme");
    worker.open(&two);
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
fn refuses_what_it_is_not_sure_of_and_changes_nothing() {
    let ws = workspace("odd", "Acme");
    let r = app(&ws);
    let why = |r: &Response| body(r)["error"].as_str().unwrap_or_default().to_string();
    assert_eq!(get(&r, "/api/alerts").status, 200);
    // A file nobody could tell what it says is named, and not taken for no
    // file: a list without it would look like an application was deleted.
    std::fs::write(ws.join("tracker/b.yaml"), "company: [unclosed\n").unwrap();
    let broken = get(&r, "/api/alerts");
    assert_eq!(broken.status, 500);
    assert!(why(&broken).contains("b.yaml"), "{}", why(&broken));
    std::fs::remove_file(ws.join("tracker/b.yaml")).unwrap();
    assert_eq!(get(&r, "/api/alerts").status, 200);
    let odd = r#"{"company": ["a"], "title": "b"}"#;
    assert_eq!(post(&r, "/api/jobs", odd).status, 500);
    assert_eq!(post(&r, "/api/jobs/update", "[]").status, 400);
    assert_eq!(post(&r, "/api/jobs", r#"{"company": "A"}"#).status, 400);
    assert_eq!(std::fs::read_dir(ws.join("tracker")).unwrap().count(), 1);
    // This worker cannot edit a CV's text, so nothing is saved, or noted.
    let cv = ws.join("profile/cv.yaml");
    std::fs::create_dir_all(ws.join("profile")).unwrap();
    std::fs::write(&cv, "cv:\n  name: A\n").unwrap();
    let save =
        r#"{"path": "profile/cv.yaml", "patches": [{"path": ["cv", "name"], "value": "B"}]}"#;
    assert_eq!(post(&r, "/api/save", save).status, 500);
    for (odd, status) in [
        ("tracker/a.yaml", 403),
        ("../x.yaml", 403),
        (".cvstudio-edits.json", 403),
        ("profile/no.yaml", 200),
    ] {
        let save = json!({"path": odd, "yaml": "cv: {}"}).to_string();
        let done = post(&r, "/api/save", &save);
        assert_eq!(done.status, status, "{odd}: {}", why(&done));
    }
    assert_eq!(std::fs::read_to_string(&cv).unwrap(), "cv:\n  name: A\n");
    for target in ["/api/doc?path=../x.yaml", "/api/thumb?path=/etc/hosts"] {
        assert_eq!(get(&r, target).status, 403, "{target}");
    }
    for target in ["/api/doc?path=profile/gone.yaml", "/api/doc", "/api/other"] {
        assert_eq!(get(&r, target).status, 404, "{target}");
    }
    let doc = body(&get(&r, "/api/doc?path=profile/cv.yaml"));
    assert_eq!(doc["yaml"], "cv:\n  name: A\n");
    assert_eq!(doc["prov"]["base"], Value::Null);
}

#[test]
fn every_change_is_in_the_history_with_a_way_back() {
    let ws = workspace("kept", "Acme");
    let r = app(&ws);
    let made = post(
        &r,
        "/api/jobs",
        r#"{"company": "Beta", "title": "SRE", "description": "the and of to in for with you we our are is"}"#,
    );
    let made = body(&made);
    assert_eq!(made["language"], "en");
    let job = |id: &Value| format!("/api/history?job={}", id.as_str().unwrap());
    let h = body(&get(&r, &job(&made["id"])));
    assert_eq!(h["versions"].as_array().unwrap().len(), 1);
    assert_eq!(h["versions"][0]["who"], "you");
    assert_eq!(h["versions"][0]["tool"], "jobs");
    let first = h["versions"][0]["id"].clone();
    // A change in another editor is not yours.
    let file = ws.join(h["path"].as_str().unwrap());
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("Beta", "Gamma Ltd")).unwrap();
    let update = json!({"id": made["id"], "status": "applied"}).to_string();
    assert_eq!(
        body(&post(&r, "/api/jobs/update", &update))["company"],
        "Gamma Ltd"
    );
    let h = body(&get(&r, &job(&made["id"])));
    let who: Vec<&Value> = (0..3).map(|i| &h["versions"][i]["who"]).collect();
    assert_eq!(who, ["you", "elsewhere", "you"]);
    // Back to the first.
    let back = json!({"path": h["path"], "id": first}).to_string();
    assert_eq!(body(&post(&r, "/api/history/restore", &back))["ok"], true);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    let recent = body(&get(&r, "/api/history/recent"));
    assert_eq!(recent["changes"][0]["label"], "Beta, SRE");
    assert_eq!(recent["changes"][0]["tool"], "restore");
    let diff = format!(
        "/api/history/diff?path={}&id={}",
        h["path"].as_str().unwrap(),
        recent["changes"][0]["id"].as_str().unwrap()
    );
    assert!(body(&get(&r, &diff))["summary"]["added"].as_u64().unwrap() > 0);
    // Deleted, and back from the trash.
    let id = json!({"id": made["id"]}).to_string();
    assert_eq!(
        body(&post(&r, "/api/jobs/delete", &id)),
        json!({"ok": true})
    );
    assert_eq!(get(&r, &job(&made["id"])).status, 404);
    assert_eq!(body(&post(&r, "/api/jobs/restore", &id))["company"], "Beta");
    assert_eq!(post(&r, "/api/jobs/restore", &id).status, 404);
    for (target, status) in [
        ("/api/history?path=../../etc/passwd", 400),
        ("/api/history/diff?path=tracker/a.yaml&id=nope", 400),
        ("/api/history?job=nope", 404),
    ] {
        assert_eq!(get(&r, target).status, status, "{target}");
    }
}

#[test]
fn backs_up_and_restores() {
    let ws = workspace("backed", "Acme");
    let r = app(&ws);
    let name = body(&post(&r, "/api/backups/new", ""))["name"].clone();
    std::fs::remove_file(ws.join("tracker/a.yaml")).unwrap();
    let ask = json!({"name": name}).to_string();
    let done = body(&post(&r, "/api/backups/restore", &ask));
    assert_eq!((&done["ok"], &done["restored"]), (&json!(true), &name));
    assert!(ws.join("tracker/a.yaml").exists());
    let list = body(&get(&r, "/api/backups"));
    assert_eq!(list["backups"].as_array().unwrap().len(), 2);
    assert_eq!(list["sample"], false);
    assert_eq!(
        post(&r, "/api/backups/restore", r#"{"name": "x"}"#).status,
        404
    );
}

#[test]
fn prepares_an_interview_and_starts_a_letter() {
    let ws = workspace("prep", "Acme");
    std::fs::create_dir_all(ws.join("profile")).unwrap();
    std::fs::write(ws.join("profile/me.yaml"), "cv:\n  name: Alex\n").unwrap();
    let r = app(&ws);
    let job = body(&get(&r, "/api/jobs"))["jobs"][0]["id"].clone();
    let id = job.as_str().unwrap();
    let prep = body(&get(&r, &format!("/api/jobs/prep?id={id}")));
    assert_eq!(prep["local"], true);
    let mut notes = prep.clone();
    notes["questions"][0]["note"] = json!("my story");
    let sent = json!({"id": id, "prep": notes}).to_string();
    let saved = body(&post(&r, "/api/jobs/prep", &sent));
    assert_eq!(saved["questions"][0]["note"], "my story");
    assert_eq!(saved["local"], false);
    for (target, status) in [
        ("/api/jobs/prep?id=x", 404),
        ("/api/jobs/draft?id=x", 404),
        ("/api/pack/info?job=x", 422),
    ] {
        assert_eq!(get(&r, target).status, status, "{target}");
    }
    let ask = json!({"job_id": id}).to_string();
    let path = |r: &cvstudio_core::Response| body(r)["path"].as_str().unwrap().to_string();
    assert_eq!(
        path(&post(&r, "/api/letter/new", &ask)),
        "letters/cover-acme.md"
    );
    // A second one stands beside the first, and is the application's now.
    let second = path(&post(&r, "/api/letter/new", &ask));
    assert_eq!(second, "letters/cover-acme-2.md");
    let pack = body(&get(&r, &format!("/api/pack/info?job={id}")));
    assert_eq!(
        (&pack["letter"], &pack["cv"]),
        (&json!(true), &json!(false))
    );
    assert!(pack["name"].as_str().unwrap().starts_with("Alex-Acme"));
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
