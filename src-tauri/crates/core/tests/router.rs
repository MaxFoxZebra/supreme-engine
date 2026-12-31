//! The router, and the worker client against a stand-in worker.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cvstudio_core::tracker::Error;
use cvstudio_core::{Request, Response, Router, Worker, WorkerSpec};
use serde_json::{json, Value};

fn spec() -> WorkerSpec {
    let mut s = WorkerSpec::new(env!("CARGO_BIN_EXE_fake-worker"));
    s.ready_timeout = Duration::from_secs(20);
    s.request_timeout = Duration::from_secs(20);
    s
}

fn body(r: &Response) -> Value {
    serde_json::from_slice(&r.body).expect("a JSON body")
}

#[test]
fn asks_for_a_call_about_the_open_workspace() {
    let w = Worker::new(spec(), "/ws");
    let said = w.call("echo", &json!({"x": "é"})).unwrap();
    assert_eq!(said, json!({"args": {"x": "é"}, "ws": "/ws"}));
    w.open("/other");
    assert_eq!(w.call("echo", &json!({})).unwrap()["ws"], "/other");
    // Refused, in words; or broken, which is nobody's to act on.
    let no = w.call("refuse", &json!({}));
    assert!(matches!(no, Err(Error::Bad(why)) if why == "Not that one."));
    let broken = w.call("nothing", &json!({}));
    assert!(matches!(broken, Err(Error::Unsure(_))));
}

#[test]
fn answers_its_routes_and_nothing_else() {
    let said = |r: &Request| Response::json(200, &json!({"path": r.path(), "m": r.method}));
    let router = Router::new()
        .route("GET", "/api/one", said)
        .folder("/fonts/", said);
    let ask = |method: &str, target: &str| router.dispatch(&Request::new(method, target, ""));
    let one = ask("get", "/api/one?q=1");
    assert_eq!((one.status, &body(&one)["path"]), (200, &json!("/api/one")));
    assert_eq!(ask("HEAD", "/api/one").status, 200);
    assert_eq!(
        body(&ask("GET", "/fonts/a/b.ttf"))["path"],
        "/fonts/a/b.ttf"
    );
    for (method, target, status) in [
        ("POST", "/api/one", 404),
        ("POST", "/fonts/a", 404),
        ("GET", "/api/other", 404),
        ("DELETE", "/api/one", 405),
        ("CALL", "edit", 405),
    ] {
        assert_eq!(ask(method, target).status, status, "{method} {target}");
    }
}

#[test]
fn binary_and_downloads_come_whole() {
    let w = Worker::new(spec(), "/ws");
    let r = w.file("bytes", &json!({})).unwrap();
    assert_eq!((r.status, r.ctype.as_str()), (200, "image/png"));
    assert_eq!(r.body, vec![0xff, 0x00, 0xfe, 0x01]);
    let d = w.file("download", &json!({})).unwrap();
    assert_eq!(d.body, b"a,b\n");
    // A quote in the name cannot end the header's value early.
    assert_eq!(
        d.disposition().as_deref(),
        Some("attachment; filename=\"jobs _1_.csv\"")
    );
}

#[test]
fn many_at_once_each_get_their_own_reply() {
    let w = Arc::new(Worker::new(spec(), "/ws"));
    w.start().expect("starts");
    let started = Instant::now();
    let handles: Vec<_> = (0..16)
        .map(|i| {
            let w = w.clone();
            std::thread::spawn(move || {
                // Slowest first: replies come back out of order.
                let ms = 400 - i * 20;
                let r = w.request("slow", &json!({ "ms": ms }));
                (ms, body(&r)["slept"].as_u64())
            })
        })
        .collect();
    for h in handles {
        let (ms, slept) = h.join().unwrap();
        assert_eq!(slept, Some(ms));
    }
    // Run side by side, not one after another (that would be over 4 s).
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_stray_line_is_not_a_reply() {
    let w = Worker::new(spec(), "/ws");
    assert_eq!(w.request("noisy", &json!({})).status, 200);
    assert_eq!(w.request("echo", &json!({})).status, 200);
}

#[test]
fn a_worker_that_dies_is_reported_then_restarted() {
    let w = Arc::new(Worker::new(spec(), "/ws"));
    let first = w.start().expect("starts").pid;
    let waiting = {
        let w = w.clone();
        std::thread::spawn(move || w.request("slow", &json!({"ms": 5000})))
    };
    std::thread::sleep(Duration::from_millis(200));
    // The request that kills it, and the one left waiting, both hear back.
    let r = w.request("die", &json!({}));
    assert_eq!(r.status, 503, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(waiting.join().unwrap().status, 503);
    // The next request starts a new worker.
    let r = w.request("echo", &json!({}));
    assert_eq!(r.status, 200);
    assert_ne!(w.pid(), first);
}

#[test]
fn a_worker_that_never_starts_is_an_error_not_a_hang() {
    let mut s = spec().env("FAKE_WORKER_NO_READY", "1");
    s.ready_timeout = Duration::from_millis(500);
    let w = Worker::new(s, "/ws");
    assert!(w.start().is_err());
    assert_eq!(w.request("echo", &json!({})).status, 503);
    assert_eq!(w.pid(), None);

    let missing = Worker::new(WorkerSpec::new("/no/such/worker"), "/ws");
    assert_eq!(missing.request("echo", &json!({})).status, 503);
}

#[test]
fn a_slow_reply_times_out() {
    let mut s = spec();
    s.request_timeout = Duration::from_millis(300);
    let w = Worker::new(s, "/ws");
    assert_eq!(w.request("slow", &json!({"ms": 2000})).status, 504);
    // And the worker is still there for the next one.
    assert_eq!(w.request("echo", &json!({})).status, 200);
}

#[test]
fn stopping_ends_the_process() {
    let w = Worker::new(spec(), "/ws");
    w.start().unwrap();
    assert!(w.pid().is_some());
    w.stop();
    assert_eq!(w.pid(), None);
}
