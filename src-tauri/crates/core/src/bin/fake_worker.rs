//! A stand-in for server/worker.py in the core's tests: same protocol, no
//! Python. Its calls answer in ways the tests can check:
//!
//! - `echo`      the arguments and the workspace back
//! - `bytes`     four bytes that are not UTF-8, as base64
//! - `download`  a file with a name
//! - `slow`      after `ms` milliseconds
//! - `die`       exits without replying
//! - `noisy`     writes a line that is not a reply first
//! - `cv`        what opening a CV needs, with nothing in it
//! - `refuse`    says why not, in words; any other call fails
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
        say(json!({"id": 0, "ready": true, "version": "test", "pid": std::process::id()}));
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let say = say.clone();
        std::thread::spawn(move || {
            let text = |status: u16, v: Value| json!({"status": status, "ctype": "application/json", "text": v.to_string()});
            let args = &req["args"];
            let mut reply = match req["call"].as_str().unwrap_or_default() {
                "echo" => text(200, json!({"args": args, "ws": req["ws"]})),
                "bytes" => json!({"status": 200, "ctype": "image/png", "b64": "/wD+AQ=="}),
                "download" => json!({"status": 200, "ctype": "text/csv", "text": "a,b\n",
                                     "filename": "jobs \"1\".csv"}),
                "slow" => {
                    std::thread::sleep(Duration::from_millis(args["ms"].as_u64().unwrap()));
                    text(200, json!({"slept": args["ms"]}))
                }
                "die" => std::process::exit(3),
                "noisy" => {
                    say(json!("not a reply"));
                    text(200, json!({}))
                }
                "cv" => text(200, json!({"data": null, "parse_error": null, "lines": {}})),
                "refuse" => text(422, json!({"error": "Not that one."})),
                _ => text(500, json!({"error": "KeyError: call"})),
            };
            reply["id"] = req["id"].clone();
            say(reply);
        });
    }
}
