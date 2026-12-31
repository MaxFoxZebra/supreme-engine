//! CV Studio itself beside the conversation: the app's own page, served from
//! this computer, with a key, to the view that frames it.
//!
//! What the user does there is theirs, as in the app: the requests go through
//! the app's own router, which knows nothing of the client. It has a worker of
//! its own, since opening the sample data there changes its workspace, and
//! must not change the tools'.

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cvstudio_core::documents::is_letter;
use cvstudio_core::{
    api::{self, Shown},
    library, web, Worker, WorkerSpec,
};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::json;

use crate::documents::app_note;
use crate::session::{at, say, Args, Call, Reply};
use crate::words::{line, no, Done};

const PART: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');
const PATH: &AsciiSet = &PART.remove(b'/');

/// Where it is, and how it is started when first asked for.
pub struct Studio {
    /// Chosen at the start, since the view has to declare it.
    pub port: u16,
    key: String,
    spec: WorkerSpec,
    ws: PathBuf,
    up: Mutex<bool>,
}

fn free_port() -> u16 {
    let at = TcpListener::bind(("127.0.0.1", 0)).and_then(|l| l.local_addr());
    at.map(|a| a.port()).unwrap_or(8723)
}

impl Studio {
    pub fn new(spec: WorkerSpec, ws: PathBuf) -> Self {
        Self {
            port: free_port(),
            key: cvstudio_core::csp::nonce(),
            spec,
            ws,
            up: Mutex::new(false),
        }
    }

    fn start(&self) -> Done<()> {
        let mut up = self.up.lock().unwrap_or_else(|e| e.into_inner());
        if *up {
            return Ok(());
        }
        let worker = Arc::new(Worker::new(self.spec.clone(), &self.ws));
        let (key, port) = (self.key.clone(), self.port);
        let shown = Shown {
            served: Some((port, key.clone())),
            ..Shown::default()
        };
        let router = api::router(worker, shown);
        web::listen(port, true, move |ask| web::answer(&router, &key, port, ask))?;
        *up = true;
        Ok(())
    }
}

pub fn open_studio(c: &Call, a: &Args) -> Done<Reply> {
    let (place, label) = if let Some(path) = a.some("path") {
        let rel = c.doc_path(path)?;
        if !c.ws().join(&rel).is_file() {
            return no(format!("There is no document at {path}."));
        }
        let kind = if is_letter(&rel) { "letter" } else { "doc" };
        let known = library::list(c.ws())?;
        let label = known.iter().find(|d| d["path"] == rel);
        let label = label.and_then(|d| d["label"].as_str()).unwrap_or(&rel);
        let there = utf8_percent_encode(&rel, PATH);
        (format!("#/{kind}/{there}"), label.to_string())
    } else if let Some(id) = a.some("job_id") {
        let job = c.job(id)?;
        let named = [line(at(&job, "company"), 60), line(at(&job, "title"), 80)];
        let named: Vec<String> = named.into_iter().filter(|n| !n.is_empty()).collect();
        let there = utf8_percent_encode(say(&job, "id"), PART);
        (format!("#/jobs/{there}"), named.join(", "))
    } else {
        ("#/jobs".into(), "Your applications".into())
    };
    if !c.who.views {
        return Ok(Reply::text(format!(
            "This client does not show views, so CV Studio cannot open beside the chat. {}",
            app_note(c).1
        )));
    }
    let studio = &c.s.studio;
    studio.start()?;
    let url = format!(
        "http://127.0.0.1:{}/?token={}{place}",
        studio.port, studio.key
    );
    let said = format!(
        "CV Studio is open beside the chat, on {label}. What the user does there is saved to the \
         same files these tools read."
    );
    // The key is the view's alone: it never reaches the model.
    Ok(Reply::view(
        said,
        json!({"view": "studio", "label": label, "url": url}),
        true,
    ))
}
