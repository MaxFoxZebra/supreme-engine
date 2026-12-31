//! CV Studio's tools, as the assistant gets them: the MCP server an AI client
//! is given, started for one turn.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

use cvstudio_core::Worker;
use serde_json::{json, Map, Value};

use super::{held, quiet, Turn, CLIENT};

/// How the server is started, for this workspace.
pub struct Program {
    command: String,
    args: Vec<String>,
    pub ws: PathBuf,
}

impl Program {
    pub fn of(worker: &Worker, ws: &Path) -> Result<Self, String> {
        let launch = worker
            .call("launch", &json!({}))
            .map_err(|e| e.to_string())?;
        let own = launch["args"].as_array().into_iter().flatten();
        let mut args: Vec<String> = own.filter_map(|a| a.as_str().map(String::from)).collect();
        let folder = ws.to_string_lossy().into_owned();
        args.extend([
            "--workspace".into(),
            folder,
            "--client".into(),
            CLIENT.into(),
        ]);
        Ok(Self {
            command: launch["command"].as_str().unwrap_or_default().into(),
            args,
            ws: ws.into(),
        })
    }

    /// As an entry in an MCP client's config.
    pub fn entry(&self) -> Value {
        // Claude Code gives a server only some of the environment.
        let env: Map<String, Value> = std::env::vars()
            .filter(|(k, _)| k.starts_with("CVSTUDIO_"))
            .map(|(k, v)| (k, json!(v)))
            .collect();
        json!({"type": "stdio", "command": self.command, "args": self.args, "env": env})
    }
}

/// The server, running.
pub struct Tools {
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    asked: u64,
    /// How to work with the tools, in the server's own words.
    pub instructions: String,
}

const GONE: &str = "CV Studio's tools did not start for the assistant.";

impl Tools {
    /// Start it, to end with the turn.
    pub fn start(program: &Program, turn: &Turn) -> Result<Self, String> {
        let mut cmd = Command::new(&program.command);
        cmd.args(&program.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = quiet(&mut cmd).spawn().map_err(|_| GONE)?;
        let to = child.stdin.take().ok_or(GONE)?;
        let from = BufReader::new(child.stdout.take().ok_or(GONE)?);
        if !turn.run_by(child) {
            return Err(GONE.into());
        }
        let mut tools = Self {
            to,
            from,
            asked: 0,
            instructions: String::new(),
        };
        let hello = tools.ask(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "cv-studio-assistant", "version": env!("CARGO_PKG_VERSION")},
            }),
        )?;
        tools.instructions = hello["instructions"].as_str().unwrap_or_default().into();
        tools.say(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(tools)
    }

    fn say(&mut self, msg: &Value) -> Result<(), String> {
        let sent = writeln!(self.to, "{msg}").and_then(|_| self.to.flush());
        sent.map_err(|_| GONE.into())
    }

    /// One question and its answer. What the server says in between is not
    /// for this, and what it asks is refused: there is nobody to ask here.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.asked += 1;
        let id = json!(self.asked);
        self.say(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.from.read_line(&mut line).unwrap_or(0) == 0 {
                return Err(GONE.into());
            }
            let Ok(mut msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if msg["method"].is_string() {
                if !msg["id"].is_null() {
                    let no = json!({"code": -32601, "message": "Method not found"});
                    self.say(&json!({"jsonrpc": "2.0", "id": msg["id"], "error": no}))?;
                }
            } else if msg["id"] == id {
                return match msg["error"]["message"].as_str() {
                    Some(why) => Err(why.into()),
                    None => Ok(msg["result"].take()),
                };
            }
        }
    }

    /// The tools that are for a model, and not only for a view.
    pub fn list(&mut self) -> Result<Vec<Value>, String> {
        let (mut all, mut cursor) = (Vec::new(), Value::Null);
        loop {
            let params = match &cursor {
                Value::Null => json!({}),
                c => json!({"cursor": c}),
            };
            let mut page = self.ask("tools/list", params)?;
            if let Value::Array(tools) = page["tools"].take() {
                all.extend(tools);
            }
            cursor = page["nextCursor"].take();
            if cursor.is_null() {
                break;
            }
        }
        all.retain(|t| {
            let seen = t["_meta"]["ui"]["visibility"].as_array();
            seen.is_none_or(|v| v.contains(&json!("model")))
        });
        Ok(all)
    }

    /// What a tool answers, a failure included.
    pub fn call(&mut self, name: &str, args: &Value) -> Value {
        match self.ask("tools/call", json!({"name": name, "arguments": args})) {
            Ok(said) => said,
            Err(why) => json!({"isError": true, "content": [{"type": "text", "text": why}]}),
        }
    }

    /// Let it end by itself, having nothing more to read.
    pub fn close(self, turn: &Turn) {
        drop(self.to);
        // Out of the slot first, so that stopping meanwhile waits for nothing.
        let child = held(&turn.child).take();
        if let Some(mut child) = child {
            let _ = child.wait();
        }
    }
}
