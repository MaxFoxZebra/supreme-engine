//! A conversation with a client, of today's protocol and of the one before:
//! what each is offered, a question put to the user, and word of a change.
//! What the tools answer is checked by server/checks/mcpclient.py, with the
//! worker they need.

use std::io::{BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cvstudio_core::api::Here;
use cvstudio_core::{Worker, WorkerSpec};
use cvstudio_mcp::protocol::Server;
use cvstudio_mcp::session::Session;
use cvstudio_mcp::studio::Studio;
use serde_json::{json, Value};

/// A pipe, one end in the server.
struct In(Receiver<Vec<u8>>, Vec<u8>);

impl Read for In {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            self.1 = self.0.recv().unwrap_or_default();
        }
        let n = buf.len().min(self.1.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

struct Out(Sender<Value>, Vec<u8>);

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.1.extend(buf);
        while let Some(end) = self.1.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.1.drain(..=end).collect();
            let msg = serde_json::from_slice(&line).expect("a JSON message a line");
            let _ = self.0.send(msg);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Client {
    ws: PathBuf,
    to: Sender<Vec<u8>>,
    from: Receiver<Value>,
    n: Mutex<u64>,
    can: Value,
}

fn client(name: &str, can: Value) -> Client {
    let dir = std::env::temp_dir().join(format!("cvs-mcp-{}-{name}", std::process::id()));
    let ws = dir.join("ws");
    for folder in ["tracker", "profile", "letters"] {
        std::fs::create_dir_all(ws.join(folder)).unwrap();
    }
    std::fs::write(ws.join("profile/me.yaml"), "cv:\n  name: Me\n").unwrap();
    // No test here draws a page, so there is no worker to start.
    let spec = WorkerSpec::new("no-such-program");
    let worker = Arc::new(Worker::new(spec.clone(), &ws));
    let here = Here::at(dir.join("data"), worker);
    let session = Session::new(here, ws.clone(), None, Studio::new(spec, ws.clone()));
    let (to, input) = channel();
    let (output, from) = channel();
    std::thread::spawn(move || {
        let input = BufReader::new(In(input, Vec::new()));
        Server::new(session, Out(output, Vec::new())).serve(input);
    });
    Client {
        ws,
        to,
        from,
        n: Mutex::new(0),
        can,
    }
}

impl Client {
    fn next(&self) -> Value {
        let wait = Duration::from_secs(10);
        self.from.recv_timeout(wait).expect("an answer")
    }

    fn write(&self, msg: Value) {
        self.to.send(format!("{msg}\n").into_bytes()).unwrap();
    }

    fn send(&self, method: &str, params: Value) -> Value {
        let mut n = self.n.lock().unwrap();
        *n += 1;
        self.write(json!({"jsonrpc": "2.0", "id": *n, "method": method, "params": params}));
        json!(*n)
    }

    /// As a client of today: everything it is and can, every time.
    fn ask(&self, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": self.can,
            "io.modelcontextprotocol/clientInfo": {"name": "claude-code", "version": "3"},
        });
        let id = self.send(method, params);
        let said = self.next();
        if said["method"].is_null() {
            assert_eq!(said["id"], id);
        }
        said
    }

    fn call(&self, tool: &str, args: Value, answers: Value) -> Value {
        let params = json!({"name": tool, "arguments": args, "inputResponses": answers});
        self.ask("tools/call", params)["result"].clone()
    }
}

fn text(r: &Value) -> &str {
    r["content"][0]["text"].as_str().unwrap_or_default()
}

#[test]
fn a_client_of_today() {
    let c = client("today", json!({}));
    let said = &c.ask("server/discover", json!({}))["result"];
    assert_eq!(said["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(said["resultType"], "complete");
    assert!(said["capabilities"]["extensions"]["io.modelcontextprotocol/skills"].is_object());

    // The views' own tools are not for a client without views.
    let tools = c.ask("tools/list", json!({}))["result"]["tools"].clone();
    assert_eq!(tools.as_array().unwrap().len(), 26);
    assert_eq!(c.ask("ping", json!({}))["error"]["code"], -32601);

    // A version there is not, and a client that does not say what it can do.
    c.send(
        "tools/list",
        json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2030-01-01"}}),
    );
    let e = c.next()["error"].clone();
    assert_eq!(
        (&e["code"], &e["data"]["requested"]),
        (&json!(-32022), &json!("2030-01-01"))
    );
    c.send(
        "tools/list",
        json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}}),
    );
    assert_eq!(c.next()["error"]["code"], -32602);
}

#[test]
fn a_client_of_before() {
    let c = client("before", json!({}));
    let views = json!({"extensions": {"io.modelcontextprotocol/ui": {}}, "elicitation": {}});
    c.send(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": views,
               "clientInfo": {"name": "claude-ai", "version": "1"}}),
    );
    let said = c.next()["result"].clone();
    assert_eq!(said["protocolVersion"], "2025-06-18");
    c.write(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    c.send("ping", json!({}));
    assert_eq!(c.next()["result"], json!({}));
    c.send("tools/list", json!({}));
    let said = c.next()["result"].clone();
    assert_eq!(said["tools"].as_array().unwrap().len(), 30);
    assert!(said.get("resultType").is_none());
}

#[test]
fn a_question_is_put_to_the_user() {
    let c = client("asks", json!({"elicitation": {"form": {}}}));
    let job = |title: &str| json!({"company": "Acme", "title": title, "status": "applied"});
    let agreed = json!({"agreed": {"action": "accept", "content": {"answer": "yes"}}});
    let r = c.call("add_job", job("SRE"), Value::Null);
    let asked = &r["inputRequests"]["agreed"]["params"]["message"];
    assert_eq!(asked, "Add Acme, SRE as \"Applied\"?");
    let r = c.call("add_job", job("SRE"), agreed.clone());
    assert_eq!(r["isError"], false, "{r}");
    let r = c.call("add_job", job("Dev"), Value::Null);
    assert_eq!(r["resultType"], "input_required");
    let asked = &r["inputRequests"]["different_job"];
    assert_eq!(asked["method"], "elicitation/create");
    assert!(asked["params"]["message"]
        .as_str()
        .unwrap()
        .contains("SRE (applied)"));
    let files = || std::fs::read_dir(c.ws.join("tracker")).unwrap().count();
    let before = files();

    // Not saying is not a yes, and neither is no.
    let says = |answer: Value| json!({ "different_job": answer });
    let no = json!({"action": "accept", "content": {"answer": "no"}});
    for answer in [json!({"action": "decline"}), no] {
        let r = c.call("add_job", job("Dev"), says(answer));
        assert_eq!(r["isError"], true, "{r}");
    }
    assert_eq!(files(), before);
    let yes = json!({"action": "accept", "content": {"answer": "yes"}});
    let r = c.call("add_job", job("Dev"), says(yes));
    assert!(text(&r).contains("\"title\": \"Dev\""), "{r}");

    // A status is moved by the user's yes alone: not by the model saying so.
    let made: Value = serde_json::from_str(text(&r)).unwrap();
    let to = |status: &str| json!({"job_id": made["id"], "status": status, "confirmed": true});
    let r = c.call("set_job_status", to("accepted"), Value::Null);
    let asked = &r["inputRequests"]["agreed"]["params"]["message"];
    assert_eq!(asked, "Move Acme, Dev from \"Applied\" to \"Accepted\"?");
    let no = json!({"agreed": {"action": "decline"}});
    let r = c.call("set_job_status", to("accepted"), no);
    assert_eq!(r["isError"], true, "{r}");
    let read = || {
        let r = c.call("read_job", json!({"job_id": made["id"]}), Value::Null);
        serde_json::from_str::<Value>(text(&r)).unwrap()["status"].clone()
    };
    assert_eq!(read(), "applied");
    // Where it is already is no move.
    let r = c.call("set_job_status", to("applied"), Value::Null);
    assert_eq!(r["isError"], false, "{r}");
    c.call("set_job_status", to("interviewing"), agreed);
    assert_eq!(read(), "interviewing");

    // A client that shows no forms is told to ask in its own words.
    let c = client("no-forms", json!({}));
    let r = c.call("add_job", job("SRE"), Value::Null);
    assert!(text(&r).contains("confirmed=True"), "{r}");
    let mut sure = job("SRE");
    sure["confirmed"] = json!(true);
    let r = c.call("add_job", sure, Value::Null);
    let made: Value = serde_json::from_str(text(&r)).unwrap();
    let r = c.call("add_job", job("Dev"), Value::Null);
    assert!(text(&r).contains("confirmed_new=True"), "{r}");
    let mut to = json!({"job_id": made["id"], "status": "rejected"});
    let r = c.call("set_job_status", to.clone(), Value::Null);
    assert_eq!(r["isError"], true, "{r}");
    assert!(text(&r).contains("Move Acme, SRE from"), "{r}");
    to["confirmed"] = json!(true);
    let r = c.call("set_job_status", to, Value::Null);
    assert!(text(&r).contains("\"status\": \"rejected\""), "{r}");

    // What is not there to filter by is said, not left out.
    let r = c.call("list_jobs", json!({"company": "Acme"}), Value::Null);
    assert!(text(&r).contains("It takes: status, query."), "{r}");
    let r = c.call("list_jobs", json!({"status": "sent"}), Value::Null);
    assert!(text(&r).contains("'sent' is not a status"), "{r}");
}

#[test]
fn what_is_there_to_read() {
    let c = client("reads", json!({}));
    let made = c.call(
        "add_job",
        json!({"company": "Acme", "title": "SRE"}),
        Value::Null,
    );
    let made: Value = serde_json::from_str(text(&made)).unwrap();
    let all = c.ask("resources/list", json!({}))["result"]["resources"].clone();
    let uris: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["uri"].as_str())
        .collect();
    let job = format!("cvstudio://application/{}", made["id"].as_str().unwrap());
    assert!(uris.contains(&"cvstudio://document/profile/me.yaml") && uris.contains(&&*job));
    let read = |uri: &str| c.ask("resources/read", json!({ "uri": uri }));
    let first = |r: Value| {
        r["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(first(read(uris[3])), "cv:\n  name: Me\n");
    assert!(first(read(&job)).contains("Acme"));
    for uri in [
        "cvstudio://document/../data/index",
        "cvstudio://document/..%2Fdata",
        "cvstudio://document/.cvstudio-mcp.json",
        "cvstudio://application/none",
        "file:///etc/passwd",
        "skill://nope/SKILL.md",
    ] {
        assert_eq!(read(uri)["error"]["code"], -32602, "{uri}");
    }

    let skills = c.ask("skills/list", json!({}))["result"]["skills"].clone();
    for s in skills.as_array().unwrap() {
        let it = first(read(s["uri"].as_str().unwrap()));
        assert_eq!(s["resources"][0]["size"], it.len());
        let got = c.ask("skills/get", json!({"uri": s["uri"]}));
        assert_eq!(got["result"]["skill"], *s);
    }
}

#[test]
fn a_change_is_heard_of() {
    let c = client("hears", json!({}));
    let uri = "cvstudio://document/profile/me.yaml";
    let wants = json!({"resourcesListChanged": true, "toolsListChanged": true,
                       "resourceSubscriptions": [uri]});
    let ack = c.ask("subscriptions/listen", json!({ "notifications": wants }));
    assert_eq!(ack["method"], "notifications/subscriptions/acknowledged");
    let id = &ack["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"];
    assert_eq!(*id, 1);
    // The tools do not change, so it is not promised to say when they do.
    let granted = json!({"resourcesListChanged": true, "resourceSubscriptions": [uri]});
    assert_eq!(ack["params"]["notifications"], granted);

    std::thread::sleep(Duration::from_millis(500));
    std::fs::write(c.ws.join("profile/me.yaml"), "cv:\n  name: You\n").unwrap();
    let said = c.next();
    assert_eq!(said["method"], "notifications/resources/updated");
    assert_eq!(said["params"]["uri"], uri);
    std::fs::write(c.ws.join("profile/two.yaml"), "cv:\n  name: Two\n").unwrap();
    assert_eq!(c.next()["method"], "notifications/resources/list_changed");

    c.write(
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}),
    );
    std::fs::write(c.ws.join("profile/three.yaml"), "cv:\n  name: Three\n").unwrap();
    assert!(c.from.recv_timeout(Duration::from_secs(3)).is_err());
}
