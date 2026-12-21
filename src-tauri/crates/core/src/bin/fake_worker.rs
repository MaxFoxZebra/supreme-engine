//! A stand-in for server/worker.py in the core's tests: same protocol, no
//! Python. It answers a few targets in ways the tests can check:
//!
//! - `/echo?...`   the method, target and body back, as JSON
//! - `/bytes`      four bytes that are not UTF-8, as base64
//! - `/download`   a file with a name
//! - `/slow?ms=N`  after N milliseconds
//! - `/die`        exits without replying
//! - `/noisy`      writes a line that is not a reply first
//! - `/open?DIR`   says DIR is the workspace now, as opening the sample does
//!
//! `FAKE_WORKER_NO_READY=1` makes it never say it is ready.

use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

fn main() {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let say = {
        let out = out.clone();
        move |v: Value| {
            let mut o = out.lock().unwrap();
            writeln!(o, "{v}").unwrap();
            o.flush().unwrap();
        }
    };
    if std::env::var_os("FAKE_WORKER_NO_READY").is_none() {
        say(
            json!({"id": 0, "ready": true, "version": "test", "pid": std::process::id(),
                   "ws": std::env::var("FAKE_WORKER_WS").ok()}),
        );
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = req["id"].as_u64().unwrap_or(0);
        let target = req["target"].as_str().unwrap_or("").to_string();
        let path = target.split('?').next().unwrap_or("").to_string();
        let say = say.clone();
        std::thread::spawn(move || {
            let reply = match path.as_str() {
                "/echo" => json!({"id": id, "status": 200, "ctype": "application/json",
                                  "text": json!({"method": req["method"], "target": target,
                                                 "body": req["body"]}).to_string()}),
                "/bytes" => {
                    json!({"id": id, "status": 200, "ctype": "image/png", "b64": "/wD+AQ=="})
                }
                "/download" => json!({"id": id, "status": 200, "ctype": "text/csv",
                                      "text": "a,b\n", "filename": "jobs \"1\".csv"}),
                "/slow" => {
                    let ms = target
                        .split("ms=")
                        .nth(1)
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    std::thread::sleep(Duration::from_millis(ms));
                    json!({"id": id, "status": 200, "ctype": "application/json", "text": format!("{{\"slept\": {ms}}}")})
                }
                "/open" => {
                    json!({"id": id, "status": 200, "ctype": "application/json", "text": "{}",
                                  "ws": target.split_once('?').map(|q| q.1)})
                }
                "/die" => std::process::exit(3),
                "/noisy" => {
                    say(json!("not a reply"));
                    json!({"id": id, "status": 200, "ctype": "application/json", "text": "{}"})
                }
                p if p.starts_with("/api/") => {
                    json!({"id": id, "status": 200, "ctype": "application/json", "text": "\"the worker\""})
                }
                _ => {
                    json!({"id": id, "status": 404, "ctype": "application/json", "text": "{\"error\": \"not found\"}"})
                }
            };
            say(reply);
        });
    }
}
