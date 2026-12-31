//! The assistant answered by ChatGPT, on the user's own plan.
//!
//! Each step of a turn is one request to OpenAI's Responses API, which sends
//! back text, or the tools it wants used; those run here, on CV Studio's MCP
//! server, and what they say goes back with the next request. OpenAI is asked
//! to store none of it, so every request carries the whole conversation.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use reqwest::blocking::Response;
use serde_json::{json, Value};

use super::account::{api, Account, Trouble};
use super::tools::{Program, Tools};
use super::{cut, held, Talk, Turn, SYSTEM};

/// Steps one message may take.
const MOST_STEPS: usize = 60;
/// Waits before asking again when ChatGPT is busy.
const AGAIN: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(6)];
/// How long one step may take, all of it written.
const LONGEST_STEP: Duration = Duration::from_secs(900);

const LOST: &str = "The answer was cut off. Try again.";
const BUSY: &str = "ChatGPT is busy. Try again in a moment.";

/// Why a step gave no answer.
enum Failed {
    SignedOut,
    /// The plan's limit is reached.
    Limit,
    Said(String),
}

impl From<Trouble> for Failed {
    fn from(t: Trouble) -> Self {
        match t {
            Trouble::SignedOut => Self::SignedOut,
            Trouble::Other(why) => Self::Said(why),
        }
    }
}

pub fn answer(turn: &Turn, talk: &Talk, account: &Account, server: &Program, prompt: &str) {
    match converse(turn, talk, account, server, prompt) {
        Ok(()) => {}
        // It ended because it was stopped, which the panel knows.
        Err(_) if turn.stopped() => {}
        Err(Failed::SignedOut) => turn.add(json!({
            "kind": "error", "signed_out": true, "text": "You are signed out of ChatGPT."
        })),
        Err(Failed::Limit) => turn.add(json!({
            "kind": "error", "limit": true, "text": "You have reached your ChatGPT plan's limit."
        })),
        Err(Failed::Said(why)) => turn.error(cut(&why, 600)),
    }
}

fn converse(
    turn: &Turn,
    talk: &Talk,
    account: &Account,
    server: &Program,
    prompt: &str,
) -> Result<(), Failed> {
    let kept = account.load();
    let mut token = account.token(false)?;
    let model = account.model(&kept, &account.models());
    if model.is_null() {
        return Err(Failed::Said(
            "ChatGPT did not say which models your plan has. Try again.".into(),
        ));
    }
    let mut tools = Tools::start(server, turn).map_err(Failed::Said)?;
    let functions: Vec<Value> = tools
        .list()
        .map_err(Failed::Said)?
        .iter()
        .map(|t| {
            json!({"type": "function", "name": t["name"], "description": t["description"],
                   "parameters": t["inputSchema"], "strict": false})
        })
        .collect();
    let mut items = held(&talk.items).clone();
    items.push(json!({
        "type": "message", "role": "user", "content": [{"type": "input_text", "text": prompt}]
    }));
    for _ in 0..MOST_STEPS {
        let ask = json!({
            "model": model,
            "instructions": format!("{SYSTEM}\n\n{}", tools.instructions),
            "input": items,
            "tools": [{"type": "namespace", "name": "cv_studio",
                       "description": "The user's CVs, letters and applications in CV Studio.",
                       "tools": functions}],
            "store": false,
            "stream": true,
        });
        let made = step(turn, account, &mut token, &ask)?;
        let calls: Vec<Value> = made
            .iter()
            .filter(|i| i["type"] == "function_call")
            .cloned()
            .collect();
        items.extend(made);
        for call in &calls {
            if turn.stopped() {
                return Ok(());
            }
            let (id, name) = (&call["call_id"], call["name"].as_str().unwrap_or_default());
            let given = call["arguments"].as_str().unwrap_or("{}");
            let said = match serde_json::from_str::<Value>(given) {
                Ok(args) => {
                    turn.tool(id, name, &args);
                    tools.call(name, &args)
                }
                Err(e) => {
                    turn.tool(id, name, &Value::Null);
                    json!({"isError": true, "content": [
                        {"type": "text", "text": format!("The arguments are not JSON: {e}")}]})
                }
            };
            turn.tool_done(id, said["isError"] == true);
            items.push(json!({
                "type": "function_call_output", "call_id": id, "output": output(&said["content"])
            }));
        }
        if turn.stopped() {
            return Ok(());
        }
        // Kept a whole step at a time: a tool asked for without what it said
        // would be refused with the next message.
        *held(&talk.items) = without_pictures(&items);
        if calls.is_empty() {
            tools.close(turn);
            return Ok(());
        }
    }
    Err(Failed::Said(
        "That took more steps than one message may. Say \"continue\" to go on.".into(),
    ))
}

/// What a tool said, as the API takes it.
fn output(content: &Value) -> Value {
    let parts = content.as_array().into_iter().flatten().filter_map(|b| {
        let kind = b["type"].as_str()?;
        Some(match kind {
            "text" => json!({"type": "input_text", "text": b["text"]}),
            "image" => {
                let mime = b["mimeType"].as_str().unwrap_or("image/png");
                let data = b["data"].as_str()?;
                json!({"type": "input_image", "image_url": format!("data:{mime};base64,{data}")})
            }
            _ => json!({"type": "input_text", "text": b.to_string()}),
        })
    });
    json!(parts.collect::<Vec<_>>())
}

/// The conversation as the next message carries it: a page as it looked then
/// is large, and no longer how it looks.
fn without_pictures(items: &[Value]) -> Vec<Value> {
    let mut items = items.to_vec();
    for part in items
        .iter_mut()
        .filter(|i| i["type"] == "function_call_output")
        .filter_map(|i| i["output"].as_array_mut())
        .flatten()
        .filter(|p| p["type"] == "input_image")
    {
        *part = json!({"type": "input_text", "text": "[The page as it looked then.]"});
    }
    items
}

/// One request, and everything the model made in answer to it.
fn step(
    turn: &Turn,
    account: &Account,
    token: &mut String,
    ask: &Value,
) -> Result<Vec<Value>, Failed> {
    let (mut again, mut renewed) = (AGAIN.iter(), false);
    loop {
        let sent = account
            .http
            .post(api("/responses"))
            .bearer_auth(&token)
            .timeout(LONGEST_STEP)
            .json(ask)
            .send();
        if turn.stopped() {
            return Ok(Vec::new());
        }
        let reply = sent.map_err(|_| {
            Failed::Said("OpenAI could not be reached. Check your connection and try again.".into())
        })?;
        let status = reply.status().as_u16();
        let (code, why, heard) = if reply.status().is_success() {
            match listen(turn, reply) {
                Ok(made) => return Ok(made),
                Err(no) => no,
            }
        } else {
            let said = reply.json::<Value>().unwrap_or_default();
            let error = &said["error"];
            let why = error["message"].as_str().or(said["detail"].as_str());
            let code = error["code"].as_str().unwrap_or_default();
            (code.to_string(), why.unwrap_or_default().to_string(), false)
        };
        let is = |end: &str| code.strip_prefix("subscription_sharing_") == Some(end);
        if status == 401 && !renewed && !is("invalid_user") {
            // It may have been taken back early.
            renewed = true;
            *token = account.token(true)?;
        } else if status == 401 || is("invalid_user") {
            return Err(Failed::SignedOut);
        } else if is("usage_limit_exceeded") {
            return Err(Failed::Limit);
        } else if is("user_not_eligible") {
            let why = "Your ChatGPT account cannot be used in other apps yet.";
            return Err(Failed::Said(why.into()));
        } else if status == 503 || is("usage_unavailable") || is("user_unavailable") {
            // Not once the user has read some of it: that would come twice.
            match again.next().filter(|_| !heard) {
                Some(wait) => std::thread::sleep(*wait),
                None => return Err(Failed::Said(BUSY.into())),
            }
        } else if code == "context_length_exceeded" {
            let why = "This conversation is too long. Start a new one.";
            return Err(Failed::Said(why.into()));
        } else if why.is_empty() {
            let why = format!("ChatGPT refused the request ({status}).");
            return Err(Failed::Said(why));
        } else {
            return Err(Failed::Said(why));
        }
        if turn.stopped() {
            return Ok(Vec::new());
        }
    }
}

/// Read an answer as it is written. A failure is its code, what it says, and
/// whether the user has been shown some of the answer already.
fn listen(turn: &Turn, reply: Response) -> Result<Vec<Value>, (String, String, bool)> {
    let (mut made, mut heard) = (Vec::new(), false);
    for line in BufReader::new(reply).lines() {
        let Ok(line) = line else { break };
        if turn.stopped() {
            return Ok(Vec::new());
        }
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let Ok(mut event) = serde_json::from_str::<Value>(data.trim()) else {
            continue;
        };
        let failure = |error: &Value| {
            let text = |k: &str| error[k].as_str().unwrap_or_default().to_string();
            (text("code"), text("message"), heard)
        };
        match event["type"].as_str().unwrap_or_default() {
            "response.output_item.done" => {
                let item = event["item"].take();
                if item["type"] == "message" {
                    for part in item["content"].as_array().into_iter().flatten() {
                        let said = part["text"].as_str().or(part["refusal"].as_str());
                        turn.text(said.unwrap_or_default());
                        heard = true;
                    }
                }
                made.push(item);
            }
            "response.completed" => return Ok(made),
            "response.failed" => return Err(failure(&event["response"]["error"])),
            "error" if event["error"].is_object() => return Err(failure(&event["error"])),
            "error" => return Err(failure(&event)),
            "response.incomplete" => break,
            _ => {}
        }
    }
    Err((String::new(), LOST.into(), heard))
}
