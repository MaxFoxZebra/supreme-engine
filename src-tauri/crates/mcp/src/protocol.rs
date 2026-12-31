//! The Model Context Protocol, over stdin and stdout: one JSON-RPC message a
//! line.
//!
//! Two eras of it are spoken. A client of the 2026-07-28 version says who it
//! is and what it can do in every request; one from before says it once, in
//! `initialize`, and is served by what it said then. What each can do decides
//! what it is offered: views only to a client that shows them, a form only to
//! one that shows the user forms.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde_json::{json, Map, Value};

use crate::session::{Args, Reply, Session, Who, VERSION};
use crate::words::Fail;
use crate::{resources, schema, skills, tools};

/// Views in the conversation (MCP Apps): said by a client that shows them,
/// and by this server that has them.
pub const UI: &str = "io.modelcontextprotocol/ui";
const SKILLS: &str = "io.modelcontextprotocol/skills";

const NOW: &str = "2026-07-28";
const BEFORE: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const SAYS_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const SAYS_CAN: &str = "io.modelcontextprotocol/clientCapabilities";
const SAYS_WHO: &str = "io.modelcontextprotocol/clientInfo";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";
const SUBSCRIPTION: &str = "io.modelcontextprotocol/subscriptionId";

const BAD_PARAMS: i64 = -32602;
const NO_METHOD: i64 = -32601;
const NO_VERSION: i64 = -32022;

/// How often the files are looked at while a client waits to hear of changes.
const LOOK: Duration = Duration::from_secs(2);

/// How long a client may keep what does not change while this runs.
const KEEP_MS: u64 = 300_000;

struct Refused {
    code: i64,
    message: String,
    data: Option<Value>,
}

fn refuse<T>(code: i64, message: impl Into<String>, data: Option<Value>) -> Result<T, Refused> {
    Err(Refused {
        code,
        message: message.into(),
        data,
    })
}

type Said = Result<Value, Refused>;

static ABOUT: LazyLock<Value> = LazyLock::new(|| {
    let mark = include_bytes!("../../../../server/static/brand-mark.png");
    let src = format!("data:image/png;base64,{}", BASE64.encode(mark));
    json!({
        "name": "cv-studio", "title": "CV Studio", "version": VERSION,
        "websiteUrl": "https://github.com/MaxFoxZebra/supreme-engine",
        "icons": [{"src": src, "mimeType": "image/png", "sizes": ["64x64"]}],
    })
});

fn instructions() -> &'static str {
    include_str!("instructions.md").trim_end()
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a client asked to be told of.
struct Waiting {
    id: Value,
    list: bool,
    each: Vec<String>,
}

pub struct Server<W: Write + Send> {
    session: Session,
    out: Mutex<W>,
    /// A client from before: what it said when it connected.
    before: Mutex<Option<Who>>,
    noted: AtomicBool,
    waiting: Mutex<Vec<Waiting>>,
    /// Requests being answered, and those the client no longer wants.
    running: Mutex<HashMap<String, bool>>,
}

impl<W: Write + Send> Server<W> {
    pub fn new(session: Session, out: W) -> Self {
        Self {
            session,
            out: Mutex::new(out),
            before: Mutex::default(),
            noted: AtomicBool::new(false),
            waiting: Mutex::default(),
            running: Mutex::default(),
        }
    }

    /// Answer until the client hangs up. A tool can take a while, so each
    /// request is answered on its own.
    pub fn serve(&self, input: impl BufRead) {
        let over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| self.watch(&over));
            for line in input.lines() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    let error = json!({"code": -32700, "message": "Parse error"});
                    self.send(&json!({"jsonrpc": "2.0", "id": null, "error": error}));
                    continue;
                };
                let Some(method) = msg["method"].as_str().map(String::from) else {
                    continue; // An answer, and nothing was asked.
                };
                let Some(id) = msg.get("id").cloned() else {
                    self.told(&method, &msg["params"]);
                    continue;
                };
                // What comes next is served by what this one says.
                if method == "initialize" || method == "subscriptions/listen" {
                    self.answer(&id, &method, &msg["params"]);
                    continue;
                }
                held(&self.running).insert(id.to_string(), true);
                scope.spawn(move || self.answer(&id, &method, &msg["params"]));
            }
            over.store(true, Ordering::SeqCst);
        });
    }

    fn send(&self, msg: &Value) {
        let mut out = held(&self.out);
        // The client may have gone.
        let _ = writeln!(out, "{msg}").and_then(|()| out.flush());
    }

    fn tell(&self, method: &str, params: Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// A message that wants no answer.
    fn told(&self, method: &str, params: &Value) {
        if method != "notifications/cancelled" {
            return;
        }
        let id = &params["requestId"];
        held(&self.waiting).retain(|w| w.id != *id);
        if let Some(wanted) = held(&self.running).get_mut(&id.to_string()) {
            *wanted = false;
        }
    }

    fn answer(&self, id: &Value, method: &str, params: &Value) {
        let said = self.asked(id, method, params);
        let wanted = held(&self.running).remove(&id.to_string());
        if wanted == Some(false) {
            return;
        }
        let mut msg = json!({"jsonrpc": "2.0", "id": id});
        match said {
            // Told as it happens, rather than answered.
            Ok(Value::Null) => return,
            Ok(result) => msg["result"] = result,
            Err(e) => {
                msg["error"] = json!({"code": e.code, "message": e.message});
                if let Some(data) = e.data {
                    msg["error"]["data"] = data;
                }
            }
        }
        self.send(&msg);
    }

    fn asked(&self, id: &Value, method: &str, params: &Value) -> Said {
        let meta = &params["_meta"];
        let Some(version) = meta[SAYS_VERSION].as_str() else {
            return match method {
                "initialize" => Ok(self.hello(params)),
                "ping" => Ok(json!({})),
                "server/discover" => {
                    refuse(BAD_PARAMS, format!("_meta must carry {SAYS_VERSION}"), None)
                }
                _ => self.on(
                    &held(&self.before).clone().unwrap_or_default(),
                    method,
                    params,
                ),
            };
        };
        if version != NOW {
            let data = json!({"supported": [NOW], "requested": version});
            return refuse(NO_VERSION, "Unsupported protocol version", Some(data));
        }
        if !meta[SAYS_CAN].is_object() {
            return refuse(BAD_PARAMS, format!("_meta must carry {SAYS_CAN}"), None);
        }
        let who = Who::of(
            self.session.client.as_deref(),
            &meta[SAYS_WHO],
            &meta[SAYS_CAN],
        );
        if !self.noted.swap(true, Ordering::SeqCst) {
            self.handshake(&who, version, &meta[SAYS_WHO], &meta[SAYS_CAN]);
        }
        let mut said = match method {
            "server/discover" => json!({
                "supportedVersions": [NOW],
                "capabilities": {
                    "tools": {}, "prompts": {},
                    "resources": {"listChanged": true, "subscribe": true},
                    "extensions": {UI: {}, SKILLS: {}},
                },
                "instructions": instructions(),
            }),
            "subscriptions/listen" => {
                self.listen(id, &params["notifications"]);
                return Ok(Value::Null);
            }
            "skills/list" => {
                let all: Vec<Value> = skills::ALL.iter().map(|s| s.entry()).collect();
                json!({ "skills": all })
            }
            "skills/get" => match params["uri"].as_str().and_then(skills::find) {
                Some(skill) => json!({"skill": skill.entry()}),
                None => return refuse(BAD_PARAMS, "Skill not found", None),
            },
            _ => self.on(&who, method, params)?,
        };
        // The same for as long as this runs, or read again every time.
        let keep = match method {
            "server/discover"
            | "tools/list"
            | "prompts/list"
            | "resources/templates/list"
            | "skills/list"
            | "skills/get" => Some(KEEP_MS),
            "resources/list" => Some(0),
            "resources/read" => {
                let uri = params["uri"].as_str().unwrap_or_default();
                Some(if uri.starts_with("cvstudio:") {
                    0
                } else {
                    KEEP_MS
                })
            }
            _ => None,
        };
        if let Some(ms) = keep {
            said["ttlMs"] = json!(ms);
            said["cacheScope"] = json!("private");
        }
        if said.get("resultType").is_none() {
            said["resultType"] = json!("complete");
        }
        said["_meta"][SERVER] = ABOUT.clone();
        Ok(said)
    }

    /// `initialize`, from a client of before.
    fn hello(&self, params: &Value) -> Value {
        let mut who = Who::of(
            self.session.client.as_deref(),
            &params["clientInfo"],
            &params["capabilities"],
        );
        // A form was then a request of the server's in the middle of a call,
        // which few clients answered.
        who.asks = false;
        let asked = params["protocolVersion"].as_str().unwrap_or_default();
        let version = BEFORE.iter().find(|v| **v == asked).unwrap_or(&BEFORE[0]);
        self.handshake(&who, asked, &params["clientInfo"], &params["capabilities"]);
        *held(&self.before) = Some(who);
        json!({
            "protocolVersion": version,
            "capabilities": {
                "experimental": {},
                "prompts": {"listChanged": false},
                "resources": {"subscribe": false, "listChanged": false},
                "tools": {"listChanged": false},
                "extensions": {UI: {"mimeTypes": ["text/html;profile=mcp-app"]}},
            },
            "serverInfo": *ABOUT,
            "instructions": instructions(),
        })
    }

    /// Note what a client said of itself and of views, as it said it: for
    /// when a view does not show.
    fn handshake(&self, who: &Who, version: &str, info: &Value, can: &Value) {
        let mut caps: Vec<&String> = can.as_object().into_iter().flat_map(Map::keys).collect();
        caps.sort();
        let ui = &can["extensions"][UI];
        let name = [&info["name"], &info["version"]];
        let name: Vec<&str> = name.into_iter().filter_map(Value::as_str).collect();
        let name = match name.join(" ") {
            n if n.trim().is_empty() => "a client".into(),
            n => n,
        };
        let listed: Vec<&str> = caps.iter().map(|c| c.as_str()).collect();
        let said = if ui.is_null() {
            let listed = match listed.is_empty() {
                true => "none".into(),
                false => listed.join(", "),
            };
            format!("does not say it shows views (capabilities: {listed})")
        } else {
            format!("says it shows views: {ui}")
        };
        let what = json!({"client": name, "protocol": version, "capabilities": caps, "views": ui});
        let said = format!("{name} on {version} {said}");
        self.session.views_note(who, "handshake", what, &said);
    }

    /// What both eras ask for.
    fn on(&self, who: &Who, method: &str, params: &Value) -> Said {
        Ok(match method {
            "tools/list" => {
                let shown = |t: &&Value| who.views || !tools::for_views(t);
                let all: Vec<&Value> = tools::SAID.iter().filter(shown).collect();
                json!({ "tools": all })
            }
            "prompts/list" => {
                let all: Vec<Value> = skills::ALL.iter().map(|s| s.prompt()).collect();
                json!({ "prompts": all })
            }
            "prompts/get" => {
                let name = params["name"].as_str().unwrap_or_default();
                let Some(skill) = skills::ALL.iter().find(|s| s.name == name) else {
                    return refuse(BAD_PARAMS, format!("Unknown prompt: {name}"), None);
                };
                let request = &params["arguments"]["request"];
                skill.ask(request.as_str().unwrap_or_default())
            }
            "resources/list" => json!({"resources": resources::list(&self.session)}),
            "resources/templates/list" => json!({"resourceTemplates": resources::templates()}),
            "resources/read" => {
                let uri = params["uri"].as_str().unwrap_or_default();
                match resources::read(&self.session, who, uri) {
                    Ok(Some(it)) => json!({ "contents": [it] }),
                    _ => {
                        let data = json!({ "uri": uri });
                        return refuse(BAD_PARAMS, "Resource not found", Some(data));
                    }
                }
            }
            "tools/call" => self.call(who, params),
            _ => return refuse(NO_METHOD, "Method not found", Some(json!(method))),
        })
    }

    fn call(&self, who: &Who, params: &Value) -> Value {
        let name = params["name"].as_str().unwrap_or_default();
        let r = match tools::find(name) {
            None => Reply::failed(format!("Unknown tool: {name}")),
            Some((tool, said)) => {
                let none = Map::new();
                let given = params["arguments"].as_object().unwrap_or(&none);
                let done = match schema::check(&said["inputSchema"], given) {
                    Err(why) => Err(Fail::Said(why)),
                    Ok(args) => {
                        let answers = &params["inputResponses"];
                        self.session.run(who, tool, &Args(args), answers)
                    }
                };
                match done {
                    Ok(r) => r,
                    Err(Fail::Said(why)) => {
                        Reply::failed(format!("Error executing tool {name}: {why}"))
                    }
                    Err(Fail::Ask(q)) => {
                        // The call is made again with the user's answer in it,
                        // so nothing has to be kept here meanwhile.
                        return json!({
                            "resultType": "input_required",
                            "inputRequests": {q.key: {
                                "method": "elicitation/create",
                                "params": {"mode": "form", "message": q.message,
                                           "requestedSchema": q.schema},
                            }},
                        });
                    }
                }
            }
        };
        let mut said = json!({"content": r.content, "isError": r.is_error});
        if let Some(structured) = r.structured {
            said["structuredContent"] = structured;
        }
        said
    }

    // --- changes --------------------------------------------------------------

    /// Tell a client of what changes from now on. Only documents and
    /// applications do: the tools, prompts and skills are part of this
    /// program.
    fn listen(&self, id: &Value, wants: &Value) {
        let list = wants["resourcesListChanged"] == true;
        let each = wants["resourceSubscriptions"].as_array();
        let each = each.into_iter().flatten().filter_map(Value::as_str);
        let each: Vec<String> = each.map(String::from).collect();
        let mut granted = json!({});
        if list {
            granted["resourcesListChanged"] = json!(true);
        }
        if !each.is_empty() {
            granted["resourceSubscriptions"] = json!(each);
        }
        // First of all it is told, whatever changes meanwhile.
        let mut waiting = held(&self.waiting);
        self.tell(
            "notifications/subscriptions/acknowledged",
            json!({"_meta": {SUBSCRIPTION: id}, "notifications": granted}),
        );
        let id = id.clone();
        waiting.push(Waiting { id, list, each });
    }

    fn watch(&self, over: &AtomicBool) {
        let mut was = None;
        let mut tick = 0;
        while !over.load(Ordering::SeqCst) {
            // Short, so as to stop with the client.
            std::thread::sleep(LOOK / 20);
            tick += 1;
            if held(&self.waiting).is_empty() {
                was = None;
                continue;
            }
            if was.is_some() && tick % 20 != 0 {
                continue;
            }
            let now = resources::stamps(&self.session);
            if let Some(was) = was.replace(now.clone()) {
                self.tell_changes(&was, &now);
            }
        }
    }

    fn tell_changes(
        &self,
        was: &std::collections::BTreeMap<String, u128>,
        now: &std::collections::BTreeMap<String, u128>,
    ) {
        if was == now {
            return;
        }
        let list = !was.keys().eq(now.keys());
        let other = |(k, at): &(&String, &u128)| was.get(*k) != Some(at);
        let changed = now.iter().filter(other);
        let changed: HashSet<String> = changed
            .filter_map(|(k, _)| resources::changed(&self.session, k))
            .collect();
        for w in held(&self.waiting).iter() {
            let meta = json!({SUBSCRIPTION: w.id});
            if w.list && list {
                self.tell(
                    "notifications/resources/list_changed",
                    json!({"_meta": meta}),
                );
            }
            for uri in w.each.iter().filter(|u| changed.contains(*u)) {
                let params = json!({"_meta": meta, "uri": uri});
                self.tell("notifications/resources/updated", params);
            }
        }
    }
}
