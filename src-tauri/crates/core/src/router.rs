//! Where every request from the app goes.
//!
//! A route the core owns is answered here, in Rust; any other goes to the
//! Python worker. Routes move from the second kind to the first as they are
//! ported, without the interface noticing: same paths, same JSON.

use std::collections::HashMap;
use std::sync::Arc;

use crate::worker::Worker;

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
fn unquote(s: &str) -> String {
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

/// Answers a request, or leaves it to the worker.
pub type Handler = Arc<dyn Fn(&Request) -> Option<Response> + Send + Sync>;

/// The routes the core answers itself, and the worker for the rest.
pub struct Router {
    native: HashMap<(String, String), Handler>,
    worker: Option<Arc<Worker>>,
}

impl Router {
    pub fn new(worker: Option<Arc<Worker>>) -> Self {
        Self {
            native: HashMap::new(),
            worker,
        }
    }

    /// Answer `method path` here instead of in the worker. A handler that
    /// returns None leaves that request to the worker after all.
    pub fn route<R: Into<Option<Response>>>(
        mut self,
        method: &str,
        path: &str,
        handler: impl Fn(&Request) -> R + Send + Sync + 'static,
    ) -> Self {
        self.native.insert(
            (method.to_ascii_uppercase(), path.to_string()),
            Arc::new(move |req| handler(req).into()),
        );
        self
    }

    /// Whether the core answers this route itself.
    pub fn is_native(&self, method: &str, path: &str) -> bool {
        self.native
            .contains_key(&(method.to_ascii_uppercase(), path.to_string()))
    }

    pub fn dispatch(&self, req: &Request) -> Response {
        if !matches!(req.method.as_str(), "GET" | "POST" | "HEAD") {
            return Response::error(405, "method not allowed");
        }
        // HEAD is answered as GET, as the HTTP server did; the transport
        // drops the body.
        let method = if req.method == "HEAD" {
            "GET"
        } else {
            &req.method
        };
        let own = self
            .native
            .get(&(method.to_string(), req.path().to_string()));
        if let Some(answer) = own.and_then(|h| h(req)) {
            return answer;
        }
        match &self.worker {
            Some(w) => w.request(method, &req.target, &req.body),
            None => Response::error(404, "not found"),
        }
    }
}
