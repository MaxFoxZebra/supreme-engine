//! The assistant beside the app: a conversation inside CV Studio, answered on
//! a plan the user already pays for.
//!
//! The connector puts CV Studio inside an AI client's chat. This is the other
//! way round, and there are two of it: the Claude Code the user installed and
//! signed in to themselves ([`claude`]), and ChatGPT, on the user's ChatGPT
//! plan ([`chatgpt`]). Either works only through CV Studio's own MCP server,
//! so what it changes is marked as the model's and reviewed in the app like
//! any other client's.
//!
//! It is a prototype, and released builds do not have it: see [`available`].

mod account;
mod chatgpt;
mod claude;
mod tools;

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use cvstudio_core::{Request, Response, Router, Worker};
use serde_json::{json, Map, Value};

use account::Account;

/// Whether this copy of the app has the assistant at all. Only a development
/// build does: Anthropic does not let a third-party product offer the
/// claude.ai sign-in without its approval, and a release is what goes to other
/// people. No setting turns it on. Once approved, this is the one place to
/// change.
pub const fn available() -> bool {
    cfg!(debug_assertions)
}

/// What the model is told. Short: the tool descriptions already say how each
/// one is used.
const SYSTEM: &str = "You are the assistant inside CV Studio, a desktop app for CVs, cover \
    letters and job applications. The user is talking to you from inside the app. Work only \
    through the cv-studio tools: read before you write, keep changes to what was asked, and say \
    in a sentence what you changed. The app shows every change you make for the user to keep or \
    undo. Answer in the user's language.";

/// How the MCP server is told whose changes these are.
const CLIENT: &str = "assistant";

/// Events kept for a turn, which is a few dozen of them.
const MOST_EVENTS: usize = 400;
/// One block of the model's text, as kept for the panel.
const LONGEST_TEXT: usize = 20_000;
/// What the user can send in one message.
const LONGEST_MESSAGE: usize = 8_000;

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The first `n` characters.
fn cut(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// A command that opens no window of its own on Windows.
fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, 0x0800_0000);
    cmd
}

/// Who answers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Claude,
    ChatGpt,
}

impl Model {
    fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::ChatGpt => "chatgpt",
        }
    }

    fn named(id: &str) -> Option<Self> {
        [Self::Claude, Self::ChatGpt]
            .into_iter()
            .find(|m| m.id() == id)
    }
}

/// One message and everything that came back for it.
struct Turn {
    id: String,
    log: Mutex<Log>,
    over: AtomicBool,
    /// The program answering, to stop it: Claude Code, or the MCP server.
    child: Mutex<Option<Child>>,
}

#[derive(Default)]
struct Log {
    events: Vec<Value>,
    done: bool,
}

impl Turn {
    fn new() -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            log: Mutex::default(),
            over: AtomicBool::new(false),
            child: Mutex::default(),
        }
    }

    fn add(&self, event: Value) {
        let mut log = held(&self.log);
        if !log.done && log.events.len() < MOST_EVENTS {
            log.events.push(event);
        }
    }

    fn text(&self, text: &str) {
        if !text.trim().is_empty() {
            self.add(json!({"kind": "text", "text": cut(text, LONGEST_TEXT)}));
        }
    }

    fn tool(&self, id: &Value, name: &str, input: &Value) {
        self.add(json!({"kind": "tool", "id": id, "name": name, "detail": brief(input)}));
    }

    fn tool_done(&self, id: &Value, failed: bool) {
        self.add(json!({"kind": "tool_done", "id": id, "error": failed}));
    }

    fn error(&self, text: &str) {
        self.add(json!({"kind": "error", "text": text}));
    }

    fn done(&self) -> bool {
        held(&self.log).done
    }

    fn finish(&self) {
        held(&self.log).done = true;
        self.over.store(true, Ordering::SeqCst);
    }

    /// Whether to go no further: it was stopped.
    fn stopped(&self) -> bool {
        self.over.load(Ordering::SeqCst)
    }

    /// Keep the program answering, unless the turn is stopped already.
    fn run_by(&self, mut child: Child) -> bool {
        let mut slot = held(&self.child);
        if self.stopped() {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        *slot = Some(child);
        true
    }

    /// End it. What it already changed stays, for review.
    fn stop(&self) {
        self.add(json!({"kind": "stopped"}));
        self.finish();
        if let Some(child) = held(&self.child).as_mut() {
            let _ = child.kill();
        }
    }

    /// The program's exit code, once it has ended.
    fn waited(&self) -> Option<i32> {
        let child = held(&self.child).take();
        child?.wait().ok()?.code()
    }
}

/// One line of what a tool was called with, for the panel.
fn brief(input: &Value) -> String {
    ["path", "job_id", "company", "name", "query", "status"]
        .iter()
        .filter_map(|k| input[k].as_str())
        .find(|v| !v.is_empty())
        .map(|v| cut(v, 80).to_string())
        .unwrap_or_default()
}

/// A conversation, which is with one model about one workspace.
struct Talk {
    with: Model,
    ws: PathBuf,
    /// Claude Code keeps the conversation itself, and gives a name for it.
    session: Mutex<Option<String>>,
    /// ChatGPT is sent all of it each time.
    items: Mutex<Vec<Value>>,
}

impl Talk {
    fn begun(&self) -> bool {
        held(&self.session).is_some() || !held(&self.items).is_empty()
    }
}

#[derive(Default)]
struct State {
    turn: Option<Arc<Turn>>,
    talk: Option<Arc<Talk>>,
}

pub struct Assistant {
    worker: Arc<Worker>,
    claude: claude::Login,
    chatgpt: Arc<Account>,
    state: Mutex<State>,
}

type Said = Result<Value, String>;

impl Assistant {
    /// `data` is the app's data folder, where the ChatGPT sign-in is kept.
    pub fn new(worker: Arc<Worker>, data: &Path) -> Self {
        Self {
            worker,
            claude: claude::Login::default(),
            chatgpt: Arc::new(Account::new(data)),
            state: Mutex::default(),
        }
    }

    /// Its routes, added to the app's.
    pub fn route(self: &Arc<Self>, mut router: Router) -> Router {
        type Read = fn(&Assistant, &Request) -> Value;
        type Write = fn(&Assistant, &Map<String, Value>) -> Said;
        let reads: [(&str, Read); 2] = [
            ("/api/assistant", |a, _| a.status()),
            ("/api/assistant/events", |a, req| {
                let after = req.query("after").and_then(|n| n.parse().ok());
                a.events(&req.query("turn").unwrap_or_default(), after.unwrap_or(0))
            }),
        ];
        let writes: [(&str, Write); 6] = [
            ("/api/assistant/login", |a, body| a.login(a.meant(body))),
            ("/api/assistant/logout", |a, _| {
                a.reset();
                Ok(json!({"told": a.chatgpt.sign_out()}))
            }),
            ("/api/assistant/choose", |a, body| a.choose(body)),
            ("/api/assistant/ask", |a, body| {
                a.ask(body.get("prompt").and_then(Value::as_str).unwrap_or(""))
            }),
            ("/api/assistant/stop", |a, _| {
                a.stop();
                Ok(json!({"stopped": true}))
            }),
            ("/api/assistant/reset", |a, _| {
                a.reset();
                Ok(json!({"reset": true}))
            }),
        ];
        for (path, answer) in reads {
            let a = self.clone();
            router = router.route("GET", path, move |req| {
                Response::json(200, &answer(&a, req))
            });
        }
        for (path, run) in writes {
            let a = self.clone();
            router = router.route("POST", path, move |req| {
                let body = match serde_json::from_slice(&req.body) {
                    Ok(Value::Object(body)) => body,
                    _ if req.body.is_empty() => Map::new(),
                    _ => return Response::error(400, "bad request"),
                };
                match run(&a, &body) {
                    Ok(said) => Response::json(200, &said),
                    Err(why) => Response::error(400, &why),
                }
            });
        }
        router
    }

    fn meant(&self, body: &Map<String, Value>) -> Model {
        let named = body.get("with").and_then(Value::as_str);
        named.and_then(Model::named).unwrap_or(self.uses())
    }

    /// Who answers: whoever was chosen last.
    fn uses(&self) -> Model {
        let kept = self.chatgpt.load();
        let named = kept.get("use").and_then(Value::as_str);
        named.and_then(Model::named).unwrap_or(Model::Claude)
    }

    /// Who can answer. Only what the panel needs: never an account's email or
    /// organisation.
    fn status(&self) -> Value {
        let kept = self.chatgpt.load();
        let ws = self.worker.workspace();
        let state = held(&self.state);
        let busy = state.turn.as_ref().is_some_and(|t| !t.done());
        let begun = |t: &Arc<Talk>| t.ws == ws && t.begun();
        let has_session = state.talk.as_ref().is_some_and(begun);
        drop(state);
        json!({
            "use": self.uses().id(),
            "busy": busy,
            "has_session": has_session,
            "claude": self.claude.status(),
            "chatgpt": self.chatgpt.status(&kept),
        })
    }

    fn login(&self, with: Model) -> Said {
        match with {
            Model::Claude => self.claude.start()?,
            Model::ChatGpt => self.chatgpt.sign_in()?,
        }
        Ok(json!({"started": true}))
    }

    /// Whom to talk to, with which of ChatGPT's models, and that the user has
    /// read whose plan it runs on.
    fn choose(&self, body: &Map<String, Value>) -> Said {
        let text = |k: &str| body.get(k).and_then(Value::as_str);
        let with = match text("use") {
            Some(id) => Some(Model::named(id).ok_or("bad request")?),
            None => None,
        };
        if with.is_some_and(|m| m != self.uses()) {
            self.reset();
        }
        self.chatgpt.change(|kept| {
            if let Some(m) = with {
                kept.insert("use".into(), json!(m.id()));
            }
            if let Some(model) = text("model") {
                kept.insert("model".into(), json!(model));
            }
            if body.get("told") == Some(&json!(true)) {
                kept.insert("told".into(), json!(true));
            }
        })?;
        Ok(json!({"ok": true}))
    }

    /// Send one message. The answer arrives as [`Self::events`]; one turn at a
    /// time.
    fn ask(&self, prompt: &str) -> Said {
        let prompt = prompt.trim().to_string();
        if prompt.is_empty() {
            return Err("Write a message first.".into());
        }
        if prompt.chars().count() > LONGEST_MESSAGE {
            return Err("That message is too long.".into());
        }
        let with = self.uses();
        let claude = match with {
            Model::Claude => Some(claude::find().ok_or("Claude Code is not installed.")?),
            Model::ChatGpt => None,
        };
        let ws = self.worker.workspace();
        let server = tools::Program::of(&self.worker, &ws)?;
        let mut state = held(&self.state);
        if state.turn.as_ref().is_some_and(|t| !t.done()) {
            return Err("The assistant is still answering.".into());
        }
        let same = |t: &Arc<Talk>| t.with == with && t.ws == ws;
        let talk = state.talk.take().filter(same).unwrap_or_else(|| {
            Arc::new(Talk {
                with,
                ws,
                session: Mutex::default(),
                items: Mutex::default(),
            })
        });
        let turn = Arc::new(Turn::new());
        state.talk = Some(talk.clone());
        state.turn = Some(turn.clone());
        drop(state);

        let said = json!({"turn": turn.id});
        let account = self.chatgpt.clone();
        std::thread::spawn(move || {
            match claude {
                Some(exe) => claude::answer(&turn, &talk, &exe, &server, &prompt),
                None => chatgpt::answer(&turn, &talk, &account, &server, &prompt),
            }
            turn.finish();
        });
        Ok(said)
    }

    /// What a turn has produced since `after`, and whether it is over.
    fn events(&self, id: &str, after: usize) -> Value {
        let state = held(&self.state);
        let Some(turn) = state.turn.as_ref().filter(|t| t.id == id) else {
            return json!({"events": [], "next": after, "done": true});
        };
        let log = held(&turn.log);
        let new = log.events.get(after..).unwrap_or_default();
        json!({"events": new, "next": after.max(log.events.len()), "done": log.done})
    }

    /// Stop the turn under way.
    pub fn stop(&self) {
        let turn = held(&self.state).turn.clone();
        if let Some(turn) = turn.filter(|t| !t.done()) {
            turn.stop();
        }
    }

    /// Start a new conversation: the next message does not follow this one.
    fn reset(&self) {
        self.stop();
        held(&self.state).talk = None;
    }
}
