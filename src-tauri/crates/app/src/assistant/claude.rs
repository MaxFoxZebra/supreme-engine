//! The assistant answered by the user's own Claude Code.
//!
//! The app never sees their password or a token. Signing in runs Claude
//! Code's own `claude auth login --claudeai`, which opens Anthropic's page in
//! the browser, and every turn is a `claude -p` that uses whatever login
//! Claude Code holds.
//!
//! Each turn is one process, given CV Studio's own MCP server and nothing
//! else: no built-in tools (no shell, no file edits), no other MCP servers,
//! none of the user's Claude Code settings, hooks or plugins.
//!
//! Usage on a subscription through `claude -p` is programmatic use as
//! Anthropic counts it, and Anthropic has not said that a third-party app may
//! start this sign-in: see [`super::available`].

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::tools::Program;
use super::{cut, held, quiet, Talk, Turn, SYSTEM};

const KEY: &str = "cv-studio";

/// Signs that the person is not signed in to Claude, as Claude Code reports
/// them on a turn.
const SIGNED_OUT: [&str; 6] = [
    "not logged in",
    "please run /login",
    "invalid api key",
    "authentication_error",
    "oauth token has expired",
    "login expired",
];

const STATUS_WAIT: Duration = Duration::from_secs(20);

/// The `claude` program, when Claude Code is installed. `CVSTUDIO_CLAUDE_BIN`
/// names another one (the checks use a stand-in).
pub fn find() -> Option<PathBuf> {
    if let Some(own) = std::env::var_os("CVSTUDIO_CLAUDE_BIN").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(own)).filter(|p| p.is_file());
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    };
    // An app opened from the Dock or the Start menu does not get the PATH a
    // terminal has, so that alone misses the native installer's ~/.local/bin
    // and Homebrew.
    let home = std::env::home_dir().unwrap_or_default();
    let mut folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
    folders.push(home.join(".local/bin"));
    if cfg!(windows) {
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
        folders.push(roaming.unwrap_or(home.join("AppData/Roaming")).join("npm"));
    } else {
        folders.push(home.join(".claude/local"));
        folders.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    }
    let all = folders
        .iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)));
    all.into_iter().find(|p| p.is_file())
}

/// Claude Code, to be run. An API key in the environment would win over the
/// Claude sign-in and bill the Console instead of the plan the user signed in
/// with here, so it is left out.
fn command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    for k in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDECODE"] {
        cmd.env_remove(k);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let own = exe.parent().map(PathBuf::from);
    let folders = own.into_iter().chain(std::env::split_paths(&path));
    if let Ok(path) = std::env::join_paths(folders) {
        cmd.env("PATH", path);
    }
    quiet(&mut cmd);
    cmd
}

/// What a short command prints, if it ends in time.
fn output(mut cmd: Command, wait: Duration) -> Option<String> {
    let cmd = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.read_to_string(&mut text);
        text
    });
    let end = Instant::now() + wait;
    while child.try_wait().ok()?.is_none() {
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    reader.join().ok()
}

/// Signing in, while Claude Code's own sign-in runs.
#[derive(Default)]
pub struct Login(Mutex<Option<Child>>);

impl Login {
    pub fn status(&self) -> Value {
        let Some(exe) = find() else {
            return json!({"installed": false, "signed_in": false, "plan": null});
        };
        let mut ask = command(&exe);
        ask.args(["auth", "status", "--json"]);
        let said = output(ask, STATUS_WAIT);
        let Some(said) = said.and_then(|s| serde_json::from_str::<Value>(&s).ok()) else {
            return json!({"installed": true, "signed_in": false, "plan": null,
                          "error": "Claude Code did not say whether it is signed in."});
        };
        let plan = ["subscriptionType", "planTier"].map(|k| &said[k]);
        json!({
            "installed": true,
            "signed_in": said["loggedIn"] == true,
            "plan": plan.into_iter().find(|p| p.is_string()),
        })
    }

    /// Start Claude Code's own sign-in. The panel asks for the status again
    /// until it says signed in.
    pub fn start(&self) -> Result<(), String> {
        let exe = find().ok_or("Claude Code is not installed.")?;
        let mut running = held(&self.0);
        if let Some(child) = running.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return Ok(());
            }
        }
        let child = command(&exe)
            .args(["auth", "login", "--claudeai"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Claude Code could not be started: {e}"))?;
        *running = Some(child);
        Ok(())
    }
}

/// One turn: CV Studio's MCP server and nothing else.
pub fn answer(turn: &Turn, talk: &Talk, exe: &Path, server: &Program, prompt: &str) {
    let servers = json!({"mcpServers": {KEY: server.entry()}}).to_string();
    let allowed = format!("mcp__{KEY}");
    let mut cmd = command(exe);
    cmd.args(["-p", "--output-format", "stream-json", "--verbose"])
        .args(["--mcp-config", &servers, "--strict-mcp-config"])
        .args(["--tools", "", "--allowedTools", &allowed])
        .args(["--permission-mode", "dontAsk", "--setting-sources", ""])
        .args(["--append-system-prompt", SYSTEM]);
    if let Some(session) = held(&talk.session).as_ref() {
        cmd.args(["--resume", session]);
    }
    cmd.current_dir(&server.ws)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => return turn.error(&format!("Claude Code could not be started: {e}")),
    };
    let (input, out, err) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    if !turn.run_by(child) {
        return;
    }
    let errors = std::thread::spawn(move || {
        let mut last = VecDeque::new();
        for line in err.into_iter().flat_map(|e| BufReader::new(e).split(b'\n')) {
            let Ok(line) = line else { break };
            last.push_back(String::from_utf8_lossy(&line).trim_end().to_string());
            if last.len() > 3 {
                last.pop_front();
            }
        }
        Vec::from(last).join(" ")
    });
    // The message goes in on stdin, not as an argument: one that starts with
    // a dash would otherwise be read as a flag.
    if let Some(mut input) = input {
        let _ = input.write_all(prompt.as_bytes());
    }
    let mut ended = false;
    for line in out.into_iter().flat_map(|o| BufReader::new(o).split(b'\n')) {
        let Ok(line) = line else { break };
        if let Ok(msg) = serde_json::from_slice::<Value>(&line) {
            ended |= msg["type"] == "result";
            hear(turn, talk, &msg);
        }
    }
    let code = turn.waited();
    if code != Some(0) && !ended {
        failed(
            turn,
            &errors.join().unwrap_or_default(),
            "Claude Code stopped.",
        );
    }
}

fn failed(turn: &Turn, why: &str, otherwise: &str) {
    let low = why.to_lowercase();
    if SIGNED_OUT.iter().any(|s| low.contains(s)) {
        turn.add(json!({"kind": "error", "signed_out": true, "text": "Claude is not signed in."}));
    } else {
        turn.error(if why.trim().is_empty() {
            otherwise
        } else {
            cut(why, 600)
        });
    }
}

/// One line of Claude Code's stream, as what the panel shows.
fn hear(turn: &Turn, talk: &Talk, msg: &Value) {
    let kind = msg["type"].as_str().unwrap_or_default();
    if matches!(kind, "system" | "result") {
        if let Some(id) = msg["session_id"].as_str() {
            *held(&talk.session) = Some(id.into());
        }
    }
    let blocks = || msg["message"]["content"].as_array().into_iter().flatten();
    match kind {
        "system" if msg["subtype"] == "init" => {
            let servers = msg["mcp_servers"].as_array().into_iter().flatten();
            let ours = servers.into_iter().find(|s| s["name"] == KEY);
            let state = ours.and_then(|s| s["status"].as_str());
            if state.is_some_and(|s| !matches!(s, "connected" | "pending")) {
                turn.error("CV Studio's tools did not start for the assistant.");
            }
        }
        "assistant" => {
            for b in blocks() {
                if b["type"] == "text" {
                    turn.text(b["text"].as_str().unwrap_or_default());
                } else if b["type"] == "tool_use" {
                    // read_cv, not mcp__cv-studio__read_cv.
                    let name = b["name"].as_str().unwrap_or_default();
                    let name = name.rsplit("__").next().unwrap_or_default();
                    turn.tool(&b["id"], name, &b["input"]);
                }
            }
        }
        "user" => {
            for b in blocks().filter(|b| b["type"] == "tool_result") {
                turn.tool_done(&b["tool_use_id"], b["is_error"] == true);
            }
        }
        "result" if msg["is_error"] == true => {
            let why = msg["result"].as_str().unwrap_or_default();
            failed(turn, why, "Claude stopped with an error.");
        }
        _ => {}
    }
}
