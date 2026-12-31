//! Who is asking, and what every tool works with.
//!
//! A tool is one function. What surrounds it is the same for all of them and
//! is here: the user is told which client did what, every version of a file
//! is kept as whoever's it is, and a document a client changed waits for the
//! user to keep or undo.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use cvstudio_core::api::Here;
use cvstudio_core::documents::{self, Documents};
use cvstudio_core::history::By;
use cvstudio_core::provenance::{self, Author, Edits};
use cvstudio_core::scans::Scans;
use cvstudio_core::tracker::{Filter, Record, DIR};
use cvstudio_core::worker::Worker;
use cvstudio_core::{library, paths, review, workspace};
use serde_json::{json, Map, Value};

use crate::studio::Studio;
use crate::words::{no, Done, Fail, Question};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What passed between a client and the views, for when one does not show:
/// whether the client said it shows views, whether it fetched one, whether a
/// render sent the view its data, and whether the view, once running, asked
/// for its page. Kept in the workspace, per client.
const VIEWS_FILE: &str = ".cvstudio-mcp-views.json";

/// The client a message is from.
#[derive(Clone, Debug, Default)]
pub struct Who {
    /// One of the clients the app knows, when it is one.
    pub id: Option<String>,
    /// What it calls itself.
    pub agent: Option<String>,
    /// Whether it shows views (MCP Apps) in the conversation.
    pub views: bool,
    /// Whether it shows the user a form when a tool has a question.
    pub asks: bool,
}

/// What a client id is called where its changes are listed.
pub fn label(id: &str) -> Option<&'static str> {
    Some(match id {
        "claude" => "Claude Desktop",
        "openai" => "ChatGPT / Codex",
        "hermes" => "Hermes Agent",
        "mistral" => "Mistral Vibe",
        "gemini" => "Gemini CLI",
        "assistant" => "Assistant",
        _ => return None,
    })
}

/// How a client names itself, mapped onto the ids the app uses for the ones
/// it can set up. The app passes --client, since it wrote the client's config;
/// this is for a config somebody wrote by hand.
const NAMES: [(&str, &str); 18] = [
    ("claude-ai", "claude"),
    ("claude-desktop", "claude"),
    ("claude-code", "claude"),
    ("claudecode", "claude"),
    ("claude", "claude"),
    ("codex", "openai"),
    ("codex-cli", "openai"),
    ("chatgpt", "openai"),
    ("openai", "openai"),
    ("openai-codex", "openai"),
    ("vibe", "mistral"),
    ("mistral", "mistral"),
    ("mistral-vibe", "mistral"),
    ("hermes", "hermes"),
    ("hermes-agent", "hermes"),
    ("nous", "hermes"),
    ("gemini", "gemini"),
    ("google-gemini", "gemini"),
];

impl Who {
    /// From what the client said about itself, and `given`, the id it was set
    /// up with.
    pub fn of(given: Option<&str>, info: &Value, capabilities: &Value) -> Self {
        let said = |k: &str| info[k].as_str().unwrap_or_default().trim();
        let name = said("name");
        let key = name.to_lowercase().replace(['_', ' '], "-");
        let known = || {
            let same = NAMES.iter().find(|(n, _)| *n == key);
            let like = || NAMES.iter().find(|(n, _)| key.contains(n));
            Some(same.or_else(like)?.1.to_string())
        };
        let title = if said("title").is_empty() {
            name
        } else {
            said("title")
        };
        let agent = format!("{title} {}", said("version")).trim().to_string();
        let given_label = given.and_then(label).map(String::from);
        Self {
            id: given.map(String::from).or_else(known),
            agent: given_label.or((!agent.is_empty()).then_some(agent)),
            views: capabilities["extensions"][crate::protocol::UI].is_object(),
            // {} is how a client from before there were kinds of it says so.
            // The app's own assistant runs Claude Code where nobody sees its
            // forms, though it says it shows them: every question would come
            // back unanswered.
            asks: given != Some("assistant")
                && capabilities["elicitation"]
                    .as_object()
                    .is_some_and(|e| e.is_empty() || e.contains_key("form")),
        }
    }
}

/// What a tool answers.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub content: Vec<Value>,
    pub structured: Option<Value>,
    pub is_error: bool,
}

fn block(text: impl Into<String>) -> Value {
    json!({"type": "text", "text": text.into()})
}

impl Reply {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![block(text)],
            ..Self::default()
        }
    }

    pub fn failed(text: impl Into<String>) -> Self {
        Self {
            is_error: true,
            ..Self::text(text)
        }
    }

    /// A record, as the JSON of it.
    pub fn record(v: &Value) -> Self {
        Self::text(serde_json::to_string_pretty(v).unwrap_or_default())
    }

    /// A tool whose schema says it returns a `result`.
    pub fn result(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            structured: Some(json!({ "result": text })),
            ..Self::text(text)
        }
    }

    pub fn list(all: Vec<Value>) -> Self {
        let each = |v| block(serde_json::to_string_pretty(v).unwrap_or_default());
        Self {
            content: all.iter().map(each).collect(),
            structured: Some(json!({ "result": all })),
            is_error: false,
        }
    }

    /// Text for the model, and the data of a view for a client with views.
    pub fn view(text: impl Into<String>, view: Value, shown: bool) -> Self {
        Self {
            structured: shown.then_some(view),
            ..Self::text(text)
        }
    }

    /// What the worker made of a page.
    pub fn from_worker(mut said: Value) -> Self {
        Self {
            content: match said["content"].take() {
                Value::Array(all) => all,
                _ => vec![],
            },
            structured: Some(said["structured"].take()).filter(Value::is_object),
            is_error: said["is_error"] == true,
        }
    }
}

/// The arguments of a call, checked against the tool's schema.
#[derive(Clone, Debug, Default)]
pub struct Args(pub Map<String, Value>);

impl Args {
    pub fn get(&self, k: &str) -> &Value {
        self.0.get(k).unwrap_or(&Value::Null)
    }

    /// Text, None when it was not given.
    pub fn text(&self, k: &str) -> Option<&str> {
        self.get(k).as_str()
    }

    /// Text that is there and not empty.
    pub fn some(&self, k: &str) -> Option<&str> {
        self.text(k).filter(|s| !s.is_empty())
    }

    pub fn str(&self, k: &str) -> &str {
        self.text(k).unwrap_or_default()
    }

    pub fn int(&self, k: &str) -> Option<i64> {
        self.get(k).as_i64()
    }

    pub fn yes(&self, k: &str) -> bool {
        self.get(k) == true
    }

    pub fn list(&self, k: &str) -> &[Value] {
        self.get(k).as_array().map(Vec::as_slice).unwrap_or(&[])
    }
}

/// One workspace, served to one client.
pub struct Session {
    pub here: Here,
    pub ws: PathBuf,
    /// The client the app set this up for.
    pub client: Option<String>,
    pub studio: Studio,
    trail: Mutex<Map<String, Value>>,
    /// One change at a time, so that each is told apart from the next.
    changing: Mutex<()>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Session {
    pub fn new(here: Here, ws: PathBuf, client: Option<String>, studio: Studio) -> Self {
        Self {
            here,
            ws,
            client,
            studio,
            trail: Mutex::default(),
            changing: Mutex::default(),
        }
    }

    /// Remember one thing about the views, and say it on stderr, which the
    /// clients that keep a log of a connector keep.
    pub fn views_note(&self, who: &Who, key: &str, what: Value, said: &str) {
        eprintln!("cv-studio views: {said}");
        let mut trail = held(&self.trail);
        if key == "handshake" {
            trail.clear();
        }
        let mut entry = json!({"at": provenance::now()});
        if let (Some(entry), Value::Object(what)) = (entry.as_object_mut(), what) {
            entry.extend(what);
        }
        trail.insert(key.into(), entry);
        let file = self.ws.join(VIEWS_FILE);
        let kept = std::fs::read(&file).ok();
        let kept = kept.and_then(|b| serde_json::from_slice::<Map<String, Value>>(&b).ok());
        let mut kept = kept.unwrap_or_default();
        let mut mine = Map::from_iter([("version".to_string(), json!(VERSION))]);
        mine.extend(trail.clone());
        kept.insert(who.id.clone().unwrap_or_else(|| "ai".into()), mine.into());
        let text = serde_json::to_string_pretty(&kept).unwrap_or_default();
        // The trail is never what fails a call.
        let _ = paths::write_whole(&file, text);
    }

    /// Whether the page view has asked for anything since the last render.
    pub fn view_asked(&self) -> bool {
        let trail = held(&self.trail);
        let at = |k: &str| trail.get(k).and_then(|e| e["at"].as_f64()).unwrap_or(0.0);
        at("asked") > at("render")
    }

    /// What each document says now; None for one that is not text.
    fn documents_now(&self) -> HashMap<String, Option<String>> {
        workspace::document_files(&self.ws)
            .into_iter()
            .filter_map(|(rel, _, _)| match documents::text(&self.ws, &rel) {
                Ok(None) => None,
                text => Some((rel, text.ok().flatten())),
            })
            .collect()
    }

    /// Keep what each document said before this tool changed it, for the user
    /// to look at.
    fn checkpoint(&self, before: &HashMap<String, Option<String>>, who: Author, tool: &str) {
        for (rel, now) in self.documents_now() {
            let was = before.get(&rel);
            if now.is_none() || was.is_some_and(|was| was.is_none() || *was == now) {
                continue;
            }
            let mut prior = was.cloned().flatten();
            let mut base = None;
            if was.is_none() {
                // A copy: compared with what it was copied from as it is now,
                // so a later edit of that is not taken for this client's.
                base = Edits::read(&self.ws)
                    .ok()
                    .and_then(|e| e.base_of(&rel).map(String::from));
                prior = base
                    .as_deref()
                    .and_then(|b| documents::text(&self.ws, b).ok().flatten());
                base = base.filter(|_| prior.is_some());
            }
            let (prior, base) = (prior.as_deref(), base.as_deref());
            if let Err(e) = review::checkpoint(&self.ws, &rel, prior, who, tool, base) {
                eprintln!("review: {e}");
            }
        }
    }

    fn activity(&self, who: &Who, tool: &str, target: Option<&str>, failed: Option<&str>) {
        let mut entry = json!({
            "tool": tool, "path": target, "at": provenance::now(),
            "by": who.id.as_deref().unwrap_or("ai"), "version": VERSION,
        });
        if let Some(agent) = &who.agent {
            entry["agent"] = json!(agent);
        }
        if let Some(why) = failed {
            entry["ok"] = json!(false);
            entry["error"] = json!(why.chars().take(200).collect::<String>());
        }
        library::note_activity(&self.ws, entry);
    }

    /// Run a tool for a client, with the books kept around it. `answers` is
    /// what the user said to the tool's question, when it had one.
    pub fn run(
        &self,
        who: &Who,
        tool: &crate::tools::Tool,
        args: &Args,
        answers: &Value,
    ) -> Done<Reply> {
        use crate::tools::Kind;
        let mut call = Call {
            s: self,
            who,
            tool: tool.name,
            mine: false,
            answers,
        };
        let elsewhere = || {
            let by = By {
                who: "elsewhere",
                ..By::default()
            };
            self.here.note(&self.ws, &by);
        };
        let acts = match tool.kind {
            Kind::Yours => {
                if !who.views {
                    return no(for_views(tool.name));
                }
                true
            }
            // It changes something only for these: the user's move on the
            // card, theirs in the history as a click in the app is.
            Kind::Shown => matches!(args.str("what"), "status" | "round"),
            _ => false,
        };
        if matches!(tool.kind, Kind::Yours | Kind::Shown) {
            // The user's own doing, in a view: neither a change of an AI
            // client to look at, nor its activity.
            call.mine = true;
            if !acts {
                return (tool.run)(&call, args);
            }
            let _one = held(&self.changing);
            elsewhere();
            let done = (tool.run)(&call, args);
            let by = By {
                who: "you",
                tool: Some(tool.name),
                ..By::default()
            };
            self.here.note(&self.ws, &by);
            return done;
        }
        let writes = tool.kind == Kind::Writes;
        let _one = writes.then(|| held(&self.changing));
        let before = writes.then(|| {
            elsewhere();
            self.documents_now()
        });
        let done = (tool.run)(&call, args);
        if let Err(Fail::Ask(_)) = done {
            // Nothing is done yet: it is the user's turn.
            return done;
        }
        if let Some(before) = before {
            self.checkpoint(&before, call.author(), tool.name);
            let by = By {
                who: call.by(),
                agent: who.agent.as_deref(),
                tool: Some(tool.name),
                note: None,
            };
            self.here.note(&self.ws, &by);
        }
        let named = ["path", "name", "company", "job_id", "query"];
        let target = named.iter().find_map(|k| args.some(k));
        let failed = match &done {
            Err(Fail::Said(why)) => Some(why.as_str()),
            _ => None,
        };
        self.activity(who, tool.name, target, failed);
        done
    }
}

pub fn for_views(tool: &str) -> String {
    format!(
        "{tool} is for CV Studio's views in the conversation, and this client does not show them."
    )
}

/// One call of a tool.
pub struct Call<'a> {
    pub s: &'a Session,
    pub who: &'a Who,
    pub tool: &'a str,
    /// The user's own click, in a view.
    pub mine: bool,
    answers: &'a Value,
}

impl<'a> Call<'a> {
    /// To read something with, where no tool was called.
    pub fn reading(s: &'a Session, who: &'a Who, what: &'a str) -> Self {
        Self {
            s,
            who,
            tool: what,
            mine: false,
            answers: &Value::Null,
        }
    }

    pub fn ws(&self) -> &'a Path {
        &self.s.ws
    }

    pub fn worker(&self) -> &'a Worker {
        &self.s.here.worker
    }

    /// Whose doing this is, as an id.
    pub fn by(&self) -> &'a str {
        match (&self.who.id, self.mine) {
            (_, true) => "you",
            (Some(id), _) => id,
            _ => "ai",
        }
    }

    pub fn author(&self) -> Author<'a> {
        Author {
            by: self.by(),
            agent: self.who.agent.as_deref().filter(|_| !self.mine),
        }
    }

    pub fn documents(&self) -> Documents<'a> {
        Documents {
            by: self.author(),
            ..self.s.here.documents(&self.s.ws)
        }
    }

    pub fn scans(&self) -> Scans<'a> {
        Scans {
            by: self.by(),
            ..self.s.here.scans(&self.s.ws)
        }
    }

    pub fn jobs(&self) -> Done<Vec<Record>> {
        Ok(self.s.here.tracker.list(self.ws(), &Filter::default())?)
    }

    pub fn job(&self, id: &str) -> Done<Record> {
        Ok(self.s.here.tracker.get(self.ws(), id)?)
    }

    /// Where a path leads, as the workspace names it.
    pub fn path(&self, raw: &str) -> Done<String> {
        match workspace::inside(self.ws(), raw)? {
            Some(rel) => Ok(rel),
            None => no("path outside the workspace"),
        }
    }

    /// The same for a document a tool may write. Applications are files too,
    /// but a model changes them through the tracking tools, which keep the
    /// history and cannot erase notes; writing the file would do both.
    pub fn doc_path(&self, raw: &str) -> Done<String> {
        let rel = self.path(raw)?;
        let mut parts = rel.split('/');
        if matches!(parts.next(), Some(DIR | ".trash")) {
            return no(format!(
                "{raw} is an application, not a CV. Change it with update_job_tracking."
            ));
        }
        if rel.split('/').any(|p| p.starts_with('.')) && rel != "." {
            return no(format!("{raw} is one of CV Studio's own files."));
        }
        Ok(rel)
    }

    /// The text of a document.
    pub fn read(&self, rel: &str) -> Done<String> {
        match documents::text(self.ws(), rel)? {
            Some(text) => Ok(text),
            None => no(format!("There is no document at {rel}.")),
        }
    }

    /// Ask the user, in the client: Some(what they answered) once they have.
    /// None where the client shows no forms, or the user would not say: the
    /// tool then does what it did before there were any.
    pub fn ask(&self, key: &'static str, message: String, schema: Value) -> Done<Option<&Value>> {
        let said = &self.answers[key];
        if said["action"] == "accept" {
            return Ok(Some(&said["content"]));
        }
        if !self.who.asks || said.is_object() {
            return Ok(None);
        }
        Err(Fail::Ask(Box::new(Question {
            key,
            message,
            schema,
        })))
    }
}

/// A field of a record; null when it is not there.
pub fn at<'a>(rec: &'a Record, k: &str) -> &'a Value {
    rec.get(k).unwrap_or(&Value::Null)
}

/// The same as text; empty when it is not.
pub fn say<'a>(rec: &'a Record, k: &str) -> &'a str {
    at(rec, k).as_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_assistant_has_nobody_to_show_a_form_to() {
        let can = json!({"elicitation": {}});
        let of = |given| Who::of(given, &json!({"name": "claude-code"}), &can);
        assert!(of(Some("claude")).asks && of(None).asks);
        assert!(!of(Some("assistant")).asks);
    }
}
