//! Signing in with ChatGPT, to use the user's own ChatGPT plan.
//!
//! This is OpenAI's "Sign in with ChatGPT" for apps that run on the user's
//! machine (developers.openai.com/siwc/token-sharing-open-source). The user
//! signs in on OpenAI's page in their browser, which comes back to an address
//! on this machine with a code, and the code is exchanged for tokens. The app
//! never sees the password. There is no secret of the app's: the first sign-in
//! registers this copy of it, and OpenAI answers with a client id of its own.
//!
//! The tokens are in one file of the app's data folder that only the user can
//! read, and go nowhere but to OpenAI. No part of them is logged or shown.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD as BASE64};
use cvstudio_core::{desk, place, Request};
use reqwest::blocking::Client;
use reqwest::Url;
use ring::rand::{SecureRandom, SystemRandom};
use ring::{digest, signature};
use serde_json::{json, Map, Value};

use super::held;

const RESOURCE: &str = "https://api.openai.com/v1";
/// Using the plan is the last of them.
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const USE_PLAN: &str = "chatgpt.tokens.use.direct";
/// The client id that asks for one of its own.
const NEW: &str = "dynamic_agent_client";
const BACK: &str = "/auth/callback";
/// The port of OpenAI's own example; another one when it is taken.
const PORT: u16 = 1455;
const SIGN_IN_WAIT: Duration = Duration::from_secs(300);

/// The refusals of a refresh after which only signing in again helps.
const ENDED: [&str; 6] = [
    "invalid_grant",
    "invalid_refresh_token",
    "token_expired",
    "refresh_token_expired",
    "refresh_token_invalidated",
    "refresh_token_reused",
];

type Kept = Map<String, Value>;

/// Why a request to OpenAI could not be made.
#[derive(Debug)]
pub enum Trouble {
    SignedOut,
    Other(String),
}

fn offline(_: impl std::fmt::Display) -> String {
    "OpenAI could not be reached. Check your connection and try again.".into()
}

/// Where OpenAI is, which the checks replace with a stand-in.
fn host(var: &str, real: &str) -> String {
    let own = std::env::var(var).ok().filter(|v| !v.is_empty());
    match own {
        Some(own) if super::available() => own,
        _ => real.into(),
    }
}

fn auth(path: &str) -> String {
    host("CVSTUDIO_OPENAI_AUTH", "https://auth.openai.com") + path
}

pub fn api(path: &str) -> String {
    host("CVSTUDIO_OPENAI_API", RESOURCE) + path
}

/// 32 unpredictable bytes, as text.
fn secret() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    let filled = SystemRandom::new().fill(&mut bytes);
    filled.map_err(|_| "This computer gave no random numbers.")?;
    Ok(BASE64.encode(bytes))
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

fn text<'a>(of: &'a Kept, k: &str) -> &'a str {
    of.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// A sign-in under way: what the browser has to come back with.
struct Asked {
    state: String,
    nonce: String,
    verifier: String,
    back: String,
    /// The client it is for; none when it registers one.
    client: Option<String>,
}

pub struct Account {
    file: PathBuf,
    pub http: Client,
    waiting: Mutex<Option<Arc<tiny_http::Server>>>,
    /// Why the last sign-in did not work.
    trouble: Mutex<Option<String>>,
    /// The models this plan may use, once asked for.
    models: Mutex<Option<Value>>,
}

impl Account {
    pub fn new(data: &Path) -> Self {
        // An error means there is one already, which serves as well.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = Client::builder()
            .user_agent(concat!("cv-studio/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            // Set for each request: an answer may take minutes to write.
            .timeout(None)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("a client with nothing special about it");
        Self {
            file: data.join("assistant.json"),
            http,
            waiting: Mutex::default(),
            trouble: Mutex::default(),
            models: Mutex::default(),
        }
    }

    /// What is kept: who answers, and the ChatGPT sign-in.
    pub fn load(&self) -> Kept {
        let read = std::fs::read(&self.file).ok();
        read.and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// One change at a time, by any copy of the app: a refresh token works
    /// once, so two of them refreshing at once would sign the user out.
    fn turn(&self) -> Result<place::Guard, String> {
        place::lock(&self.file.with_extension("lock")).map_err(|e| e.to_string())
    }

    fn save(&self, kept: &Kept) -> io::Result<()> {
        let tmp = self.file.with_extension("part");
        let _ = std::fs::remove_file(&tmp);
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let mut f = open.open(&tmp)?;
        f.write_all(json!(kept).to_string().as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, &self.file)
    }

    pub fn change(&self, edit: impl FnOnce(&mut Kept)) -> Result<(), String> {
        let _turn = self.turn()?;
        let mut kept = self.load();
        edit(&mut kept);
        self.save(&kept).map_err(|e| e.to_string())
    }

    /// Forget the tokens, and keep which client this is: signing in again is
    /// then the same app to OpenAI, and not one more.
    fn forget(kept: &mut Kept) {
        for k in ["access_token", "refresh_token", "id_token", "expires_at"] {
            kept.remove(k);
        }
    }

    pub fn status(&self, kept: &Kept) -> Value {
        let signed_in = !text(kept, "refresh_token").is_empty();
        let models = if signed_in { self.models() } else { json!([]) };
        json!({
            "signed_in": signed_in,
            "waiting": held(&self.waiting).is_some(),
            "error": *held(&self.trouble),
            "model": self.model(kept, &models),
            "models": models,
            "told": kept.get("told") == Some(&json!(true)),
        })
    }

    /// The model chosen, or the first the plan has.
    pub fn model(&self, kept: &Kept, models: &Value) -> Value {
        let all = models.as_array().map(Vec::as_slice).unwrap_or_default();
        let chosen = all.iter().find(|m| m["id"] == text(kept, "model"));
        chosen
            .or(all.first())
            .map_or(Value::Null, |m| m["id"].clone())
    }

    /// The models the plan may use, as `{id, name}`; none when that cannot be
    /// said now.
    pub fn models(&self) -> Value {
        if let Some(known) = held(&self.models).clone() {
            return known;
        }
        let Ok(token) = self.token(false) else {
            return json!([]);
        };
        let asked = self
            .http
            .get(api("/models"))
            .bearer_auth(token)
            .timeout(Duration::from_secs(10))
            .send()
            .and_then(|r| r.error_for_status()?.json::<Value>());
        let Ok(said) = asked else {
            return json!([]);
        };
        let shown = said["models"].as_array().into_iter().flatten();
        let shown = shown.filter(|m| m["visibility"] == "list" && m["slug"].is_string());
        let all: Vec<Value> = shown
            .map(|m| {
                let name = m["display_name"].as_str().or(m["slug"].as_str());
                json!({"id": m["slug"], "name": name})
            })
            .collect();
        let all = json!(all);
        *held(&self.models) = Some(all.clone());
        all
    }

    /// A token to make a request with, renewed when it is about to end, or
    /// `anyway`.
    pub fn token(&self, anyway: bool) -> Result<String, Trouble> {
        let kept = self.load();
        let before = text(&kept, "access_token").to_string();
        let good = |kept: &Kept| {
            let ends = kept.get("expires_at").and_then(Value::as_u64);
            ends.unwrap_or(0) > now() + 60 && !text(kept, "access_token").is_empty()
        };
        if good(&kept) && !anyway {
            return Ok(before);
        }
        let _turn = self.turn().map_err(Trouble::Other)?;
        let mut kept = self.load();
        // Somebody else's turn was to renew it.
        if good(&kept) && text(&kept, "access_token") != before {
            return Ok(text(&kept, "access_token").into());
        }
        let refresh = text(&kept, "refresh_token").to_string();
        if refresh.is_empty() {
            return Err(Trouble::SignedOut);
        }
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", text(&kept, "client_id")),
            ("refresh_token", &refresh),
            ("resource", RESOURCE),
        ];
        match self.tokens(&form) {
            Ok(new) => {
                keep_tokens(&mut kept, &new);
                self.save(&kept)
                    .map_err(|e| Trouble::Other(e.to_string()))?;
                Ok(text(&kept, "access_token").into())
            }
            Err((code, why)) => {
                if !ENDED.contains(&code.as_str()) {
                    return Err(Trouble::Other(why));
                }
                Self::forget(&mut kept);
                let _ = self.save(&kept);
                Err(Trouble::SignedOut)
            }
        }
    }

    /// Ask for tokens. A refusal is its code, and what to say about it.
    fn tokens(&self, form: &[(&str, &str)]) -> Result<Value, (String, String)> {
        let sent = self
            .http
            .post(auth("/api/accounts/oauth/token"))
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(30))
            .form(form)
            .send()
            .map_err(|e| (String::new(), offline(e)))?;
        let fine = sent.status().is_success();
        let said: Value = sent.json().map_err(|e| (String::new(), offline(e)))?;
        if fine && said["access_token"].is_string() {
            return Ok(said);
        }
        let code = said["error"].as_str().or(said["error"]["code"].as_str());
        let code = code.unwrap_or("no reason given").to_string();
        let why = format!("ChatGPT refused the sign-in: {code}.");
        Err((code, why))
    }

    /// Open OpenAI's sign-in page in the browser, and wait for it to come
    /// back, out of the way.
    pub fn sign_in(self: &Arc<Self>) -> Result<(), String> {
        self.change(|kept| {
            let host = host_id(text(kept, "host"));
            kept.insert("host".into(), json!(host));
        })?;
        let kept = self.load();
        // Only this machine can reach it, and only for this sign-in.
        let open = |port| tiny_http::Server::http(("127.0.0.1", port));
        let server = open(PORT).or_else(|_| open(0));
        let server = Arc::new(server.map_err(|e| e.to_string())?);
        let port = server.server_addr().to_ip().map_or(PORT, |a| a.port());
        let client = Some(text(&kept, "client_id").to_string()).filter(|c| !c.is_empty());
        let asked = Asked {
            state: secret()?,
            nonce: secret()?,
            verifier: secret()?,
            back: format!("http://127.0.0.1:{port}{BACK}"),
            client,
        };
        let page = page(&kept, &asked)?;
        *held(&self.trouble) = None;
        if let Some(before) = held(&self.waiting).replace(server.clone()) {
            before.unblock();
        }
        let account = self.clone();
        std::thread::spawn(move || {
            let done = account.wait(&server, &asked);
            let mut waiting = held(&account.waiting);
            // Another sign-in may have been started since.
            if waiting.as_ref().is_some_and(|w| Arc::ptr_eq(w, &server)) {
                *waiting = None;
                *held(&account.trouble) = done.err();
            }
        });
        // For the checks, which have no browser.
        if let Some(file) = std::env::var_os("CVSTUDIO_SIGN_IN_PAGE") {
            return std::fs::write(file, page).map_err(|e| e.to_string());
        }
        desk::browse(&page).map_err(|e| e.to_string())
    }

    fn wait(&self, server: &tiny_http::Server, asked: &Asked) -> Result<(), String> {
        let end = Instant::now() + SIGN_IN_WAIT;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let got = server.recv_timeout(left).map_err(|e| e.to_string())?;
            let Some(req) = got else {
                return Err("The sign-in was not finished. Try again.".into());
            };
            let back = Request::new("GET", req.url(), Vec::new());
            // Anything else on this machine may knock: only the page that was
            // opened knows the state.
            if back.path() != BACK || back.query("state").as_ref() != Some(&asked.state) {
                let _ = req.respond(tiny_http::Response::empty(404));
                continue;
            }
            let done = self.finish(&back, asked);
            let say = match &done {
                Ok(()) => "You are signed in. You can close this page and go back to CV Studio.",
                Err(why) => why,
            };
            let html = format!(
                "<!doctype html><meta charset=utf-8><title>CV Studio</title>\
                 <body style=\"font:16px system-ui;margin:20vh auto;max-width:28em;padding:0 1em\">\
                 <p>{}</p>",
                say.replace('&', "&amp;").replace('<', "&lt;")
            );
            let kind = "text/html; charset=utf-8";
            let header = tiny_http::Header::from_bytes("Content-Type", kind);
            let reply =
                tiny_http::Response::from_string(html).with_header(header.expect("a plain header"));
            let _ = req.respond(reply);
            return done;
        }
    }

    /// The browser is back: with a code, or a no.
    fn finish(&self, back: &Request, asked: &Asked) -> Result<(), String> {
        if let Some(error) = back.query("error") {
            return Err(if error == "access_denied" {
                "You said no on ChatGPT's page, so nothing was changed.".into()
            } else {
                format!("ChatGPT refused the sign-in: {error}.")
            });
        }
        let incomplete = "ChatGPT's answer to the sign-in was not complete. Try again.";
        let issuer = auth("");
        if back.query("iss").is_some_and(|iss| iss != issuer) {
            return Err(incomplete.into());
        }
        let given = back
            .query("client_id")
            .filter(|c| !c.is_empty() && c != NEW);
        let client = match (&asked.client, given) {
            (None, Some(new)) => new,
            (Some(ours), None) => ours.clone(),
            (Some(ours), Some(given)) if *ours == given => given,
            _ => return Err(incomplete.into()),
        };
        let code = back.query("code").ok_or(incomplete)?;
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", client.as_str()),
            ("code", &code),
            ("code_verifier", &asked.verifier),
            ("redirect_uri", &asked.back),
            ("resource", RESOURCE),
        ];
        let tokens = self.tokens(&form).map_err(|(code, why)| {
            if code == "invalid_client" {
                // It is not known there any more: the next sign-in registers.
                let _ = self.change(|kept| drop(kept.remove("client_id")));
            }
            why
        })?;
        let id_token = tokens["id_token"].as_str().ok_or(incomplete)?;
        let keys = self
            .http
            .get(auth("/.well-known/jwks.json"))
            .timeout(Duration::from_secs(30))
            .send()
            .and_then(|r| r.error_for_status()?.json::<Value>())
            .map_err(offline)?;
        let who = verified(id_token, &keys, &issuer, &client, &asked.nonce).ok_or(incomplete)?;
        let allowed = tokens["scope"].as_str().unwrap_or_default();
        if !allowed.split_whitespace().any(|s| s == USE_PLAN) {
            // The client is registered all the same.
            self.change(|kept| drop(kept.insert("client_id".into(), json!(client))))?;
            return Err(
                "CV Studio was not allowed to use your ChatGPT plan. Sign in again and allow it."
                    .into(),
            );
        }
        *held(&self.models) = None;
        self.change(|kept| {
            kept.insert("client_id".into(), json!(client));
            kept.insert("sub".into(), json!(who));
            kept.insert("use".into(), json!(super::Model::ChatGpt.id()));
            keep_tokens(kept, &tokens);
        })
    }

    /// Sign out here, and tell OpenAI. Whether it was told.
    pub fn sign_out(&self) -> bool {
        let Ok(_turn) = self.turn() else {
            return false;
        };
        let mut kept = self.load();
        let form = [
            ("token", text(&kept, "refresh_token")),
            ("token_type_hint", "refresh_token"),
            ("client_id", text(&kept, "client_id")),
        ];
        let told = form[0].1.is_empty()
            || self
                .http
                .post(auth("/api/accounts/oauth/revoke"))
                .timeout(Duration::from_secs(15))
                .form(&form)
                .send()
                .is_ok_and(|r| r.status().is_success());
        Self::forget(&mut kept);
        *held(&self.models) = None;
        *held(&self.trouble) = None;
        self.save(&kept).is_ok() && told
    }
}

fn keep_tokens(kept: &mut Kept, tokens: &Value) {
    for k in ["access_token", "refresh_token", "id_token"] {
        if tokens[k].is_string() {
            kept.insert(k.into(), tokens[k].clone());
        }
    }
    let lasts = tokens["expires_in"].as_u64().unwrap_or(3600);
    kept.insert("expires_at".into(), json!(now() + lasts));
}

/// What this machine is called to OpenAI, made once and kept: a random UUID,
/// in the form it asks for. It refuses one that is not a URN, which is how
/// the first versions of this kept it.
fn host_id(kept: &str) -> String {
    let id = uuid::Uuid::parse_str(kept).unwrap_or_else(|_| uuid::Uuid::new_v4());
    id.urn().to_string()
}

/// The address of OpenAI's sign-in page, for this sign-in.
fn page(kept: &Kept, asked: &Asked) -> Result<String, String> {
    let challenge = digest::digest(&digest::SHA256, asked.verifier.as_bytes());
    let mut url = Url::parse(&auth("/api/accounts/authorize")).map_err(|e| e.to_string())?;
    let mut q = url.query_pairs_mut();
    q.append_pair("response_type", "code")
        .append_pair("client_id", asked.client.as_deref().unwrap_or(NEW))
        .append_pair("ext_agent_host_id", text(kept, "host"))
        .append_pair("redirect_uri", &asked.back)
        .append_pair("scope", SCOPES)
        .append_pair("resource", RESOURCE)
        .append_pair("state", &asked.state)
        .append_pair("nonce", &asked.nonce)
        .append_pair("code_challenge", &BASE64.encode(challenge))
        .append_pair("code_challenge_method", "S256");
    if asked.client.is_none() {
        q.append_pair("agent_name_hint", "CV Studio");
    }
    drop(q);
    Ok(url.into())
}

/// Whose sign-in an ID token is, once its signature, who made it, for whom,
/// for which sign-in and until when are what they have to be.
fn verified(token: &str, keys: &Value, issuer: &str, client: &str, nonce: &str) -> Option<String> {
    let (signed, sig) = token.rsplit_once('.')?;
    let (head, claims) = signed.split_once('.')?;
    let part = |s: &str| serde_json::from_slice::<Value>(&BASE64.decode(s).ok()?).ok();
    let (head, claims) = (part(head)?, part(claims)?);
    if head["alg"] != "RS256" {
        return None;
    }
    let key = keys["keys"]
        .as_array()?
        .iter()
        .find(|k| k["kty"] == "RSA" && k["kid"] == head["kid"] && k["kid"].is_string())?;
    let number = |k: &str| BASE64.decode(key[k].as_str()?).ok();
    let key = signature::RsaPublicKeyComponents {
        n: number("n")?,
        e: number("e")?,
    };
    let how = &signature::RSA_PKCS1_2048_8192_SHA256;
    key.verify(how, signed.as_bytes(), &BASE64.decode(sig).ok()?)
        .ok()?;
    let ours = match &claims["aud"] {
        Value::String(aud) => aud == client,
        Value::Array(all) => all.contains(&json!(client)) && claims["azp"] == client,
        _ => false,
    };
    let current = claims["exp"].as_u64()? + 5 > now() && claims["iat"].as_u64()? <= now() + 60;
    let good = claims["iss"] == issuer && ours && current && claims["nonce"] == nonce;
    let who = claims["sub"].as_str().filter(|s| !s.is_empty())?;
    good.then(|| who.to_string())
}

#[cfg(test)]
mod tests {
    use super::host_id;

    #[test]
    fn a_machine_is_named_as_openai_asks() {
        let new = host_id("");
        assert!(new.starts_with("urn:uuid:") && new.len() == 45, "{new}");
        assert_eq!(host_id(&new), new);
        // Kept without the prefix by the first versions, and refused.
        assert_eq!(
            host_id("6f1c2d3e4b5a4c6d8e7f0a1b2c3d4e5f"),
            "urn:uuid:6f1c2d3e-4b5a-4c6d-8e7f-0a1b2c3d4e5f"
        );
    }
}
