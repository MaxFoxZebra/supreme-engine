//! The Python worker (server/worker.py), spoken to over its stdin and stdout.
//!
//! One JSON object per line each way. Requests carry an id; replies come back
//! with it, in any order, since the worker runs several at once. The first line
//! the worker writes says it is ready. Nothing here listens on a port.
//!
//! The worker is started on the first request, and again on the next request
//! after it dies; requests that were waiting when it died get a 503 rather
//! than hanging. Dropping the [`Worker`] ends the process.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use serde::Deserialize;
use serde_json::json;

use crate::router::Response;
use crate::tracker::Error;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How to start the worker.
#[derive(Clone, Debug)]
pub struct WorkerSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub envs: Vec<(OsString, OsString)>,
    pub cwd: Option<PathBuf>,
    /// How long a first start may take before it counts as failed. A frozen
    /// app unpacks itself the first time, which can be slow.
    pub ready_timeout: Duration,
    /// How long one request may take. A render of a long CV is the slowest.
    pub request_timeout: Duration,
}

impl WorkerSpec {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            envs: Vec::new(),
            cwd: None,
            ready_timeout: Duration::from_secs(300),
            request_timeout: Duration::from_secs(600),
        }
    }

    pub fn arg(mut self, a: impl Into<OsString>) -> Self {
        self.args.push(a.into());
        self
    }

    pub fn env(mut self, k: impl Into<OsString>, v: impl Into<OsString>) -> Self {
        self.envs.push((k.into(), v.into()));
        self
    }
}

/// What the worker says when it is ready.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Ready {
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
}

#[derive(Deserialize)]
struct Line {
    id: u64,
    #[serde(default)]
    ready: bool,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    ctype: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    b64: Option<String>,
    #[serde(default)]
    filename: Option<String>,
}

impl Line {
    fn into_response(self) -> Response {
        let body = match (self.text, self.b64) {
            (Some(t), _) => t.into_bytes(),
            (None, Some(b)) => base64::engine::general_purpose::STANDARD
                .decode(b)
                .unwrap_or_default(),
            (None, None) => Vec::new(),
        };
        Response {
            status: self.status.unwrap_or(500),
            ctype: self.ctype.unwrap_or_else(|| "application/json".into()),
            body,
            filename: self.filename,
        }
    }
}

type Pending = Arc<Mutex<HashMap<u64, Sender<Response>>>>;

struct Live {
    child: Child,
    stdin: ChildStdin,
    pending: Pending,
    alive: Arc<AtomicBool>,
    ready: Ready,
}

impl Live {
    fn start(spec: &WorkerSpec) -> Result<Self, String> {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        for (k, v) in &spec.envs {
            cmd.env(k, v);
        }
        if let Some(dir) = &spec.cwd {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|e| format!("could not start: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let pending: Pending = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let (ready_tx, ready_rx) = mpsc::channel::<Ready>();

        {
            let pending = pending.clone();
            let alive = alive.clone();
            thread::Builder::new()
                .name("worker-reader".into())
                .spawn(move || read_replies(stdout, pending, alive, ready_tx))
                .map_err(|e| e.to_string())?;
        }

        match ready_rx.recv_timeout(spec.ready_timeout) {
            Ok(ready) => Ok(Self {
                child,
                stdin,
                pending,
                alive,
                ready,
            }),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(match e {
                    RecvTimeoutError::Timeout => "did not start in time".into(),
                    RecvTimeoutError::Disconnected => "stopped while starting".into(),
                })
            }
        }
    }

    fn stop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_replies(
    stdout: impl std::io::Read,
    pending: Pending,
    alive: Arc<AtomicBool>,
    ready_tx: Sender<Ready>,
) {
    let mut ready_tx = Some(ready_tx);
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Line>(&line) else {
            continue;
        };
        if msg.id == 0 && msg.ready {
            if let Some(tx) = ready_tx.take() {
                let _ = tx.send(Ready {
                    version: msg.version,
                    pid: msg.pid,
                });
            }
            continue;
        }
        let waiter = pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&msg.id);
        if let Some(tx) = waiter {
            let _ = tx.send(msg.into_response());
        }
    }
    // The pipe closed: the worker has gone. Everyone still waiting hears so.
    alive.store(false, Ordering::SeqCst);
    let waiting: Vec<_> = pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain()
        .collect();
    for (_, tx) in waiting {
        let _ = tx.send(Response::error(503, "The app's worker stopped. Try again."));
    }
}

/// The worker, started when first needed and again after it dies.
pub struct Worker {
    spec: WorkerSpec,
    /// The workspace that is open: each request says which it is about.
    open: Mutex<PathBuf>,
    live: Mutex<Option<Live>>,
    next_id: AtomicU64,
}

impl Worker {
    pub fn new(spec: WorkerSpec, ws: impl Into<PathBuf>) -> Self {
        Self {
            spec,
            open: Mutex::new(ws.into()),
            live: Mutex::new(None),
            next_id: AtomicU64::new(1),
        }
    }

    /// Start the worker now rather than on the first request, and say what
    /// it reported when ready.
    pub fn start(&self) -> Result<Ready, String> {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure(&mut live).map(|l| l.ready.clone())
    }

    fn ensure<'a>(&self, live: &'a mut Option<Live>) -> Result<&'a mut Live, String> {
        let dead = live
            .as_ref()
            .is_none_or(|l| !l.alive.load(Ordering::SeqCst));
        if dead {
            if let Some(mut old) = live.take() {
                old.stop();
            }
            *live = Some(Live::start(&self.spec)?);
        }
        Ok(live.as_mut().expect("just set"))
    }

    /// Send one request and wait for its reply, whatever it is.
    pub fn request(&self, what: &str, args: &serde_json::Value) -> Response {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let line = json!({
            "id": id,
            "ws": self.workspace(),
            "call": what,
            "args": args,
        })
        .to_string()
            + "\n";
        let rx = match self.send(id, &line) {
            Ok(rx) => rx,
            Err(e) => return Response::error(503, &format!("The app's worker {e}.")),
        };
        match rx.recv_timeout(self.spec.request_timeout) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                self.forget(id);
                Response::error(504, "That took too long. Try again.")
            }
            Err(RecvTimeoutError::Disconnected) => {
                Response::error(503, "The app's worker stopped. Try again.")
            }
        }
    }

    /// Have the worker do a piece of work on what it is given: one of the
    /// calls in server/worker.py. What it refuses comes back as why, in words.
    pub fn call(&self, what: &str, args: &serde_json::Value) -> Result<serde_json::Value, Error> {
        let r = self.file(what, args)?;
        serde_json::from_slice(&r.body).map_err(|e| Error::Unsure(e.to_string()))
    }

    /// The same, for work whose result is a file.
    pub fn file(&self, what: &str, args: &serde_json::Value) -> Result<Response, Error> {
        let r = self.request(what, args);
        if r.status == 200 {
            return Ok(r);
        }
        let said = serde_json::from_slice::<serde_json::Value>(&r.body).unwrap_or_default();
        let why = said["error"]
            .as_str()
            .unwrap_or("the worker did not answer");
        match r.status {
            422 => Err(Error::Bad(why.into())),
            _ => Err(Error::Unsure(why.into())),
        }
    }

    fn send(&self, id: u64, line: &str) -> Result<Receiver<Response>, String> {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        // A request that could not be written was never seen, so it is safe
        // to start a new worker and write it once more.
        for attempt in 0..2 {
            let w = self.ensure(&mut live)?;
            let (tx, rx) = mpsc::channel();
            w.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, tx);
            let wrote = w
                .stdin
                .write_all(line.as_bytes())
                .and_then(|_| w.stdin.flush());
            match wrote {
                Ok(()) => return Ok(rx),
                Err(e) => {
                    w.pending
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&id);
                    w.alive.store(false, Ordering::SeqCst);
                    if attempt == 1 {
                        return Err(format!("could not be reached: {e}"));
                    }
                }
            }
        }
        unreachable!()
    }

    fn forget(&self, id: u64) {
        if let Some(l) = self.live.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            l.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        }
    }

    /// End the worker. The next request starts a new one.
    pub fn stop(&self) {
        if let Some(mut l) = self.live.lock().unwrap_or_else(|e| e.into_inner()).take() {
            l.stop();
        }
    }

    /// The workspace that is open now.
    pub fn workspace(&self) -> PathBuf {
        let open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.clone()
    }

    /// Open another one: what is asked from here on is about that.
    pub fn open(&self, ws: impl Into<PathBuf>) {
        *self.open.lock().unwrap_or_else(|e| e.into_inner()) = ws.into();
    }

    /// The running worker's process id, if there is one.
    pub fn pid(&self) -> Option<u32> {
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|l| l.alive.load(Ordering::SeqCst))
            .map(|l| l.child.id())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}
