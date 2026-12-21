//! The router and the worker client, against a stand-in worker.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cvstudio_core::{Request, Response, Router, Worker, WorkerSpec};
use serde_json::Value;

fn spec() -> WorkerSpec {
    let mut s = WorkerSpec::new(env!("CARGO_BIN_EXE_fake-worker"));
    s.ready_timeout = Duration::from_secs(20);
    s.request_timeout = Duration::from_secs(20);
    s
}

fn json(r: &Response) -> Value {
    serde_json::from_slice(&r.body).expect("a JSON body")
}

#[test]
fn forwards_what_it_does_not_own() {
    let router = Router::new(Some(Arc::new(Worker::new(spec()))));
    let r = router.dispatch(&Request::new("post", "/echo?x=1", b"{\"a\": 1}".to_vec()));
    assert_eq!(r.status, 200);
    let v = json(&r);
    assert_eq!(v["method"], "POST");
    assert_eq!(v["target"], "/echo?x=1");
    assert_eq!(v["body"], "{\"a\": 1}");
}

#[test]
fn answers_its_own_routes_without_the_worker() {
    // No worker at all: a native route still answers, anything else is 404.
    let router = Router::new(None).route("GET", "/api/native", |req| {
        Response::json(200, &serde_json::json!({ "path": req.path() }))
    });
    assert!(router.is_native("get", "/api/native"));
    let r = router.dispatch(&Request::new("GET", "/api/native?q=1", Vec::new()));
    assert_eq!(
        (r.status, json(&r)["path"].as_str()),
        (200, Some("/api/native"))
    );
    assert_eq!(
        router
            .dispatch(&Request::new("POST", "/api/native", Vec::new()))
            .status,
        404
    );
    assert_eq!(
        router
            .dispatch(&Request::new("GET", "/api/other", Vec::new()))
            .status,
        404
    );
}

#[test]
fn head_is_get_and_other_methods_are_refused() {
    let router = Router::new(Some(Arc::new(Worker::new(spec()))));
    let r = router.dispatch(&Request::new("HEAD", "/echo", Vec::new()));
    assert_eq!(json(&r)["method"], "GET");
    assert_eq!(
        router
            .dispatch(&Request::new("DELETE", "/echo", Vec::new()))
            .status,
        405
    );
}

#[test]
fn binary_and_downloads_come_whole() {
    let w = Worker::new(spec());
    let r = w.request("GET", "/bytes", b"");
    assert_eq!((r.status, r.ctype.as_str()), (200, "image/png"));
    assert_eq!(r.body, vec![0xff, 0x00, 0xfe, 0x01]);
    let d = w.request("GET", "/download", b"");
    assert_eq!(d.body, b"a,b\n");
    // A quote in the name cannot end the header's value early.
    assert_eq!(
        d.disposition().as_deref(),
        Some("attachment; filename=\"jobs _1_.csv\"")
    );
}

#[test]
fn many_at_once_each_get_their_own_reply() {
    let w = Arc::new(Worker::new(spec()));
    w.start().expect("starts");
    let started = Instant::now();
    let handles: Vec<_> = (0..16)
        .map(|i| {
            let w = w.clone();
            std::thread::spawn(move || {
                // Slowest first: replies come back out of order.
                let ms = 400 - i * 20;
                let r = w.request("GET", &format!("/slow?ms={ms}"), b"");
                (ms, json(&r)["slept"].as_u64())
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
    let w = Worker::new(spec());
    assert_eq!(w.request("GET", "/noisy", b"").status, 200);
    assert_eq!(w.request("GET", "/echo", b"").status, 200);
}

#[test]
fn a_worker_that_dies_is_reported_then_restarted() {
    let w = Arc::new(Worker::new(spec()));
    let first = w.start().expect("starts").pid;
    let waiting = {
        let w = w.clone();
        std::thread::spawn(move || w.request("GET", "/slow?ms=5000", b""))
    };
    std::thread::sleep(Duration::from_millis(200));
    // The request that kills it, and the one left waiting, both hear back.
    let r = w.request("GET", "/die", b"");
    assert_eq!(r.status, 503, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(waiting.join().unwrap().status, 503);
    // The next request starts a new worker.
    let r = w.request("GET", "/echo", b"");
    assert_eq!(r.status, 200);
    assert_ne!(w.pid(), first);
}

#[test]
fn a_worker_that_never_starts_is_an_error_not_a_hang() {
    let mut s = spec().env("FAKE_WORKER_NO_READY", "1");
    s.ready_timeout = Duration::from_millis(500);
    let w = Worker::new(s);
    assert!(w.start().is_err());
    assert_eq!(w.request("GET", "/echo", b"").status, 503);
    assert_eq!(w.pid(), None);

    let missing = Worker::new(WorkerSpec::new("/no/such/worker"));
    assert_eq!(missing.request("GET", "/echo", b"").status, 503);
}

#[test]
fn a_slow_reply_times_out() {
    let mut s = spec();
    s.request_timeout = Duration::from_millis(300);
    let w = Worker::new(s);
    assert_eq!(w.request("GET", "/slow?ms=2000", b"").status, 504);
    // And the worker is still there for the next one.
    assert_eq!(w.request("GET", "/echo", b"").status, 200);
}

#[test]
fn stopping_ends_the_process() {
    let w = Worker::new(spec());
    w.start().unwrap();
    assert!(w.pid().is_some());
    w.stop();
    assert_eq!(w.pid(), None);
}
