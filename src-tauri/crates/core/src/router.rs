//! Where every request from the app goes.
//!
//! Every route is answered here; what needs one of Python's libraries, the
//! route asks of the worker ([`crate::worker`]) itself.

use std::collections::HashMap;
use std::sync::Arc;

use crate::pages;

/// A request, as the interface made it.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    /// Path and query, e.g. `/api/doc?path=cv.yaml`.
    pub target: String,
    pub body: Vec<u8>,
}

impl Request {
    pub fn new(method: &str, target: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            method: method.to_ascii_uppercase(),
            target: target.to_string(),
            body: body.into(),
        }
    }

    pub fn path(&self) -> &str {
        self.target.split(['?', '#']).next().unwrap_or("/")
    }

    /// The first value of a query parameter; an empty one counts as absent.
    pub fn query(&self, name: &str) -> Option<String> {
        let q = self.target.split('#').next()?.split_once('?')?.1;
        q.split('&')
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (unquote(k), unquote(v)))
            .find(|(k, v)| k == name && !v.is_empty())
            .map(|(_, v)| v)
    }
}

/// `+` and `%XX` back to what they stand for.
pub(crate) fn unquote(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: Option<&u8>| c.and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 2;
            }
            (b'+', ..) => out.push(b' '),
            (c, ..) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A reply. `filename` makes it a download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub ctype: String,
    pub body: Vec<u8>,
    pub filename: Option<String>,
}

impl Response {
    pub fn json(status: u16, value: &serde_json::Value) -> Self {
        Self {
            status,
            ctype: "application/json".into(),
            body: value.to_string().into_bytes(),
            filename: None,
        }
    }

    pub fn text(ctype: &str, body: String) -> Self {
        Self {
            status: 200,
            ctype: ctype.into(),
            body: body.into_bytes(),
            filename: None,
        }
    }

    pub fn error(status: u16, msg: &str) -> Self {
        Self::json(status, &serde_json::json!({ "error": msg }))
    }

    /// The `Content-Disposition` header a download needs, if this is one.
    pub fn disposition(&self) -> Option<String> {
        self.filename.as_ref().map(|f| {
            let safe: String = f
                .chars()
                .map(|c| {
                    if c == '"' || c == '\\' || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            format!("attachment; filename=\"{safe}\"")
        })
    }
}

/// Answers a request.
pub type Handler = Arc<dyn Fn(&Request) -> Response + Send + Sync>;

/// The routes, by method and path, and those that are a whole folder.
#[derive(Default)]
pub struct Router {
    routes: HashMap<(String, String), Handler>,
    folders: Vec<(String, Handler)>,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn route(
        mut self,
        method: &str,
        path: &str,
        handler: impl Fn(&Request) -> Response + Send + Sync + 'static,
    ) -> Self {
        let route = (method.to_ascii_uppercase(), path.to_string());
        self.routes.insert(route, Arc::new(handler));
        self
    }

    /// Answer every GET of what starts with `path`.
    pub fn folder(
        mut self,
        path: &str,
        handler: impl Fn(&Request) -> Response + Send + Sync + 'static,
    ) -> Self {
        self.folders.push((path.to_string(), Arc::new(handler)));
        self
    }

    pub fn dispatch(&self, req: &Request) -> Response {
        if !matches!(req.method.as_str(), "GET" | "POST" | "HEAD") {
            return Response::error(405, "method not allowed");
        }
        let path = req.path();
        if let Some(answer) = self.routes.get(&(method(req).into(), path.into())) {
            return answer(req);
        }
        if method(req) == "GET" {
            if let Some(name) = path.strip_prefix("/static/") {
                return pages::file(name);
            }
            if let Some((_, answer)) = self.folders.iter().find(|(p, _)| path.starts_with(p)) {
                return answer(req);
            }
        }
        Response::error(404, "not found")
    }
}

/// HEAD is answered as GET, as the HTTP server did; the transport drops the
/// body.
fn method(req: &Request) -> &str {
    match req.method.as_str() {
        "HEAD" => "GET",
        m => m,
    }
}
