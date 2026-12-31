//! The app over HTTP, on this machine only.
//!
//! The desktop app needs none of this: its window talks to the core directly.
//! It is for what cannot: the bookmark's window ([`crate::clip`]), CV Studio
//! beside a conversation in an AI client, and the app in a browser while
//! developing it. All but the bookmark's need a key.

use std::io::Read;
use std::net::SocketAddr;
use std::sync::Arc;

use tiny_http::{Header, Server};

use crate::{csp, pages, prefs, Request, Response, Router};

/// The names this machine has for itself.
pub const LOOPBACK: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// A posting's text is a few pages; a photo or a PDF to import a few million
/// bytes.
const LONGEST: u64 = 40_000_000;

/// A request, and what of its headers tells who sent it.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub method: String,
    pub target: String,
    pub host: String,
    pub origin: Option<String>,
    pub ctype: String,
    pub key: Option<String>,
    pub body: Vec<u8>,
}

impl Ask {
    /// Addressed to this machine by name: a name of somebody else's that
    /// leads here is a web page trying to pass for it.
    pub fn addressed_here(&self) -> bool {
        let host = self.host.trim().to_lowercase();
        let name = match host.find(']') {
            Some(end) => &host[..=end],
            None => host.split(':').next().unwrap_or_default(),
        };
        LOOPBACK.contains(&name)
    }

    /// From a page this server gave out, or from no page at all, and as JSON,
    /// which a form on another site cannot send without the browser asking.
    pub fn from_here(&self, port: u16) -> bool {
        let ours = |o: &String| LOOPBACK.iter().any(|h| *o == format!("http://{h}:{port}"));
        let kind = self.ctype.split(';').next().unwrap_or_default().trim();
        self.origin.as_ref().is_none_or(ours) && kind.eq_ignore_ascii_case("application/json")
    }
}

/// Listen on a port of this machine, 0 for any free one: which it is.
/// `framed` is for a page an AI client shows inside its own.
pub fn listen(
    port: u16,
    framed: bool,
    answer: impl Fn(Ask) -> Response + Send + Sync + 'static,
) -> Result<u16, String> {
    let server = Server::http(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    let port = match server.server_addr().to_ip() {
        Some(SocketAddr::V4(a)) => a.port(),
        Some(SocketAddr::V6(a)) => a.port(),
        None => port,
    };
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let answer = answer.clone();
            // Reading a posting or drawing a page takes seconds, and the
            // page's other requests should not wait for it.
            std::thread::spawn(move || reply(req, framed, &*answer));
        }
    });
    Ok(port)
}

fn reply(mut req: tiny_http::Request, framed: bool, answer: &dyn Fn(Ask) -> Response) {
    let header = |name: &'static str| {
        let of = req.headers().iter().find(|h| h.field.equiv(name));
        of.map(|h| h.value.as_str().to_string())
    };
    let mut ask = Ask {
        method: req.method().to_string(),
        target: req.url().to_string(),
        host: header("Host").unwrap_or_default(),
        origin: header("Origin"),
        ctype: header("Content-Type").unwrap_or_default(),
        key: header("X-API-Key"),
        body: Vec::new(),
    };
    let read = req.as_reader().take(LONGEST + 1).read_to_end(&mut ask.body);
    let mut said = match read {
        Ok(n) if n as u64 <= LONGEST => answer(ask),
        _ => Response::error(400, "bad request"),
    };
    let policy = csp::harden(&mut said).map(|p| match framed {
        true => p.replace("; frame-ancestors 'none'", ""),
        false => p,
    });
    let headers = [
        ("Content-Type", Some(said.ctype.clone())),
        ("Content-Disposition", said.disposition()),
        ("Content-Security-Policy", policy),
        ("Cache-Control", Some("no-store".into())),
        ("X-Content-Type-Options", Some("nosniff".into())),
        // The key is in the page's address.
        ("Referrer-Policy", Some("no-referrer".into())),
    ];
    let mut out = tiny_http::Response::from_data(said.body).with_status_code(said.status);
    for (k, v) in headers {
        if let Some(Ok(h)) = v.map(|v| Header::from_bytes(k, v)) {
            out.add_header(h);
        }
    }
    // The page may have been closed meanwhile.
    let _ = req.respond(out);
}

/// What opening the app without its key shows.
const LOCKED: &str = "<!doctype html><meta charset=utf-8><title>CV Studio</title>\
    <p style='font:15px system-ui;margin:40px'>Open CV Studio from its app.</p>";

/// As long to compare whatever is wrong with it.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}

/// Answer for the whole app, to whoever has `key`.
pub fn answer(router: &Router, key: &str, port: u16, ask: Ask) -> Response {
    let none = || Response::error(404, "not found");
    if !ask.addressed_here() || !matches!(ask.method.as_str(), "GET" | "HEAD" | "POST") {
        return none();
    }
    if ask.method == "POST" && !ask.from_here(port) {
        return none();
    }
    let req = Request::new(&ask.method, &ask.target, ask.body);
    let given = ask.key.or_else(|| req.query("token"));
    let known = given.is_some_and(|given| same(&given, key));
    match req.path() {
        "/" if !known => {
            let mut page = Response::text("text/html; charset=utf-8", LOCKED.into());
            page.status = 401;
            page
        }
        // The page is handed the key only because it was opened with it.
        "/" => {
            let prefs = prefs::path().and_then(|p| prefs::load(&p));
            pages::with_boot("index.html", Some(key), prefs)
        }
        path if path.starts_with("/api/") && !known => {
            Response::error(401, "unauthorised: supply X-API-Key")
        }
        _ => router.dispatch(&req),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(method: &str, target: &str, edit: impl Fn(&mut Ask)) -> (u16, String) {
        let router = Router::new()
            .route("GET", "/api/state", |_: &Request| {
                Response::text("a", "state".into())
            })
            .route("POST", "/api/save", |r: &Request| {
                Response::text("a", String::from_utf8(r.body.clone()).unwrap())
            });
        let mut ask = Ask {
            method: method.into(),
            target: target.into(),
            host: "127.0.0.1:5000".into(),
            ctype: "application/json".into(),
            key: Some("secret".into()),
            ..Ask::default()
        };
        edit(&mut ask);
        let r = answer(&router, "secret", 5000, ask);
        (r.status, String::from_utf8_lossy(&r.body).into_owned())
    }

    #[test]
    fn only_with_the_key() {
        assert_eq!(ask("GET", "/api/state", |_| {}), (200, "state".into()));
        assert_eq!(ask("GET", "/api/state", |a| a.key = None).0, 401);
        assert_eq!(
            ask("GET", "/api/state", |a| a.key = Some("secreT".into())).0,
            401
        );
        assert_eq!(
            ask("GET", "/api/state?token=secret", |a| a.key = None).0,
            200
        );
        let (status, page) = ask("GET", "/", |a| a.key = None);
        assert_eq!((status, page.contains("secret")), (401, false));
        assert!(ask("GET", "/?token=secret", |a| a.key = None)
            .1
            .contains("\"secret\""));
        assert_eq!(ask("POST", "/api/save", |a| a.key = None).0, 401);
    }

    #[test]
    fn and_never_from_another_site() {
        let post = |edit: &dyn Fn(&mut Ask)| ask("POST", "/api/save", edit).0;
        assert_eq!(post(&|_| {}), 200);
        assert_eq!(
            post(&|a| a.origin = Some("http://localhost:5000".into())),
            200
        );
        assert_eq!(
            post(&|a| a.origin = Some("http://localhost:5001".into())),
            404
        );
        assert_eq!(
            post(&|a| a.origin = Some("https://evil.example".into())),
            404
        );
        assert_eq!(post(&|a| a.ctype = "text/plain".into()), 404);
        assert_eq!(post(&|a| a.host = "evil.example:5000".into()), 404);
        assert_eq!(ask("DELETE", "/api/state", |_| {}).0, 404);
    }
}
