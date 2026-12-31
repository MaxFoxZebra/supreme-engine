//! Save to CV Studio: the bookmark's window, on a port of its own.
//!
//! That window opens in the user's own browser, from a job site, so it cannot
//! be handed a key without the job site seeing it too. It gets none, and only
//! what saving a posting takes instead. Any program on this machine can do
//! the same, so it is kept to that: no documents, no list of applications, no
//! settings. A web page elsewhere cannot do even that much: a request has to
//! be addressed to this machine by name, and come from the window's own page.

use std::sync::{Arc, OnceLock};

use serde_json::{json, Map, Value};

use crate::web::{self, Ask};
use crate::{pages, Request, Response, Router};

const READS: [&str; 2] = ["/api/posting", "/api/clip/known"];
const NEW: [&str; 7] = [
    "title",
    "company",
    "location",
    "source",
    "url",
    "description",
    "status",
];
const UPDATE: [&str; 5] = ["id", "url", "description", "title", "status"];

/// Why the bookmark cannot reach the app, once that is known; empty when it
/// can.
static WHY: OnceLock<String> = OnceLock::new();

/// Where the window is: the same on every computer, since it is written into
/// the bookmark.
pub fn port() -> u16 {
    let set = std::env::var("CVSTUDIO_CLIP_PORT").ok();
    set.and_then(|p| p.parse().ok()).unwrap_or(47811)
}

/// What Settings says of it.
pub fn state() -> Value {
    let why = WHY.get().map_or("not started", String::as_str);
    json!({"port": port(), "ok": why.is_empty(), "why": why, "bookmarklet": pages::bookmarklet(port())})
}

/// Start listening. Where the port is taken, by another copy of the app or by
/// something else, the bookmark does not work, and nothing else changes.
pub fn listen(router: Arc<Router>) {
    let answers = move |ask| answer(&router, ask, port());
    let why = match web::listen(port(), false, answers) {
        Ok(_) => String::new(),
        Err(e) => format!("port {} is in use ({e})", port()),
    };
    let _ = WHY.set(why);
}

fn answer(router: &Router, ask: Ask, port: u16) -> Response {
    let none = || Response::error(404, "not found");
    // A site can point its own name at this machine to read what is here as
    // its own: then the name is not one of this machine's.
    if !ask.addressed_here() {
        return none();
    }
    // A form on another site can be sent here without the browser asking, but
    // not as JSON, and not without saying where it is from.
    let from_here = ask.from_here(port);
    let req = Request::new(&ask.method, &ask.target, ask.body);
    let path = req.path();
    if req.method == "GET" {
        return match path.strip_prefix("/static/") {
            Some(file) => pages::file(file),
            None if path == "/clip" => pages::with_boot("clip.html", None, None),
            None if READS.contains(&path) => router.dispatch(&req),
            None => none(),
        };
    }
    let keep: &[&str] = match (req.method.as_str(), path) {
        ("POST", "/api/jobs") => &NEW,
        ("POST", "/api/jobs/update") => &UPDATE,
        _ => return none(),
    };
    if !from_here {
        return none();
    }
    let Ok(Value::Object(sent)) = serde_json::from_slice(&req.body) else {
        return Response::error(400, "bad request");
    };
    let sent = sent.into_iter().filter(|(k, _)| keep.contains(&k.as_str()));
    let sent: Map<String, Value> = sent.collect();
    // A new one starts as pending, and the window may mark it applied.
    if !matches!(&sent.get("status"), None | Some(Value::Null))
        && !matches!(sent["status"].as_str(), Some("pending" | "applied"))
    {
        return Response::error(400, "bad request");
    }
    router.dispatch(&Request::new("POST", path, json!(sent).to_string()))
}

/// A posting's link as the window compares it (`norm` in clip.html): no
/// tracking, no fragment, no www, no slash at the end.
pub fn link_key(url: &str) -> String {
    let link = crate::py::strip(url);
    let rest = match link.split_once("//") {
        Some((scheme, rest)) if scheme.is_empty() || scheme.ends_with(':') => rest,
        _ => return url.to_lowercase(),
    };
    let rest = rest.split('#').next().unwrap_or_default();
    let (at, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = at.split_at(at.find('/').unwrap_or(at.len()));
    if host.is_empty() {
        return url.to_lowercase();
    }
    let noise = ["utm_", "ref", "trk", "tracking", "src", "source", "from"];
    let says = |kv: &&str| {
        let kv = kv.to_lowercase();
        !kv.is_empty() && !noise.iter().any(|n| kv.starts_with(n))
    };
    let query: Vec<&str> = query.split('&').filter(says).collect();
    let query = match query.is_empty() {
        true => String::new(),
        false => format!("?{}", query.join("&")),
    };
    let host = host.strip_prefix("www.").unwrap_or(host);
    format!("{host}{}{query}", path.trim_end_matches('/')).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything the window's port lets through is said back.
    fn ask(method: &str, target: &str, edit: impl Fn(&mut Ask)) -> (u16, String) {
        let mut router = Router::new();
        for path in ["/api/posting", "/api/clip/known", "/api/state", "/"] {
            router = router.route("GET", path, |r: &Request| {
                Response::text("a", r.target.clone())
            });
        }
        for path in [
            "/api/jobs",
            "/api/jobs/update",
            "/api/jobs/delete",
            "/api/save",
        ] {
            router = router.route("POST", path, |r: &Request| {
                Response::text("a", String::from_utf8(r.body.clone()).unwrap())
            });
        }
        let mut ask = Ask {
            method: method.into(),
            target: target.into(),
            host: "127.0.0.1:47811".into(),
            ctype: "application/json".into(),
            ..Ask::default()
        };
        edit(&mut ask);
        let r = answer(&router, ask, 47811);
        (r.status, String::from_utf8_lossy(&r.body).into_owned())
    }

    #[test]
    fn only_what_saving_a_posting_takes() {
        for path in [
            "/",
            "/api/state",
            "/api/jobs",
            "/api/doc?path=x",
            "/static/../dev.py",
        ] {
            assert_eq!(ask("GET", path, |_| {}).0, 404, "{path}");
        }
        for path in ["/api/save", "/api/jobs/delete", "/clip"] {
            assert_eq!(
                ask("POST", path, |a| a.body = b"{}".into()).0,
                404,
                "{path}"
            );
        }
        assert_eq!(ask("PUT", "/api/jobs", |_| {}).0, 404);
        assert!(ask("GET", "/clip", |_| {})
            .1
            .contains("cvstudio-clip-ready"));
        assert_eq!(
            ask("GET", "/api/posting?url=x", |_| {}).1,
            "/api/posting?url=x"
        );
        assert_eq!(ask("GET", "/static/js/core.js", |_| {}).0, 200);
    }

    #[test]
    fn and_only_the_fields_of_one() {
        let send = |path: &str, body: &str| ask("POST", path, |a| a.body = body.into());
        let (_, new) = send("/api/jobs", r#"{"title": "a", "cv_path": "b", "id": "c"}"#);
        assert_eq!(new, r#"{"title":"a"}"#);
        let (_, old) = send(
            "/api/jobs/update",
            r#"{"id": "c", "status": "applied", "notes": ""}"#,
        );
        assert_eq!(old, r#"{"id":"c","status":"applied"}"#);
        for body in [r#"{"status": "offer"}"#, r#"{"status": 1}"#, "[]", "{", ""] {
            assert_eq!(send("/api/jobs", body).0, 400, "{body}");
        }
    }

    #[test]
    fn not_from_another_site() {
        let from = |edit: &dyn Fn(&mut Ask)| {
            ask("POST", "/api/jobs", |a| {
                a.body = b"{}".into();
                edit(a);
            })
            .0
        };
        assert_eq!(
            from(&|a| a.origin = Some("http://127.0.0.1:47811".into())),
            200
        );
        assert_eq!(from(&|a| a.host = "[::1]:47811".into()), 200);
        assert_eq!(from(&|a| a.host = "LocalHost".into()), 200);
        for origin in [
            "https://evil.example",
            "null",
            "http://127.0.0.1:80",
            "http://localhost",
        ] {
            assert_eq!(from(&|a| a.origin = Some(origin.into())), 404, "{origin}");
        }
        for host in ["evil.example", "127.0.0.1.evil.example:47811", ""] {
            assert_eq!(from(&|a| a.host = host.into()), 404, "{host}");
        }
        assert_eq!(from(&|a| a.ctype = "text/plain".into()), 404);
    }

    #[test]
    fn links_are_one_link_without_their_tracking() {
        let same = "jobs.example/o/42?id=7";
        for url in [
            "https://www.jobs.example/o/42/?utm_source=x&id=7&refId=2#top",
            " http://Jobs.example/o/42?id=7&from=mail ",
            "//jobs.example/o/42?id=7",
        ] {
            assert_eq!(link_key(url), same, "{url}");
        }
        assert_eq!(link_key("Not a link"), "not a link");
    }
}
