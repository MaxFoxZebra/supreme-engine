//! CV Studio as an app: what opening it does, whether in its own window
//! (src-tauri/src/main.rs) or in a browser while developing it
//! (src/bin/serve.rs).

pub mod assistant;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use assistant::Assistant;
use cvstudio_core::api::{self, Shown, VERSION};
use cvstudio_core::{clip, library, paths, presence, Router, Worker, WorkerSpec};

/// The app, open.
pub struct App {
    pub router: Arc<Router>,
    worker: Arc<Worker>,
    assistant: Option<Arc<Assistant>>,
}

/// The folder everybody's CVs are in, or the one the environment names.
pub fn workspace() -> PathBuf {
    let set = std::env::var_os("CVSTUDIO_WORKSPACE").filter(|w| !w.is_empty());
    let home = || std::env::home_dir().unwrap_or_default();
    let ws = set.map_or_else(|| home().join("Documents/CV Studio"), PathBuf::from);
    std::path::absolute(&ws).unwrap_or(ws)
}

/// The worker as the app starts it.
pub fn worker(spec: WorkerSpec) -> WorkerSpec {
    let pid = std::process::id().to_string();
    let args = ["--worker", "--parent-pid", &pid, "--app-version", VERSION];
    args.into_iter().fold(spec, WorkerSpec::arg)
}

/// The worker of this checkout, run by `python`.
pub fn worker_of_checkout(python: impl Into<PathBuf>) -> WorkerSpec {
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../server");
    let mut spec = WorkerSpec::new(python).arg(server.join("server_main.py"));
    spec.cwd = Some(server);
    worker(spec)
}

/// Open the app on the worker's workspace, made if it is not there. `served`
/// is the port and the key, where it is shown over HTTP.
pub fn open(worker: Arc<Worker>, served: Option<(u16, String)>) -> Result<App, String> {
    let ws = worker.workspace();
    let first_run = library::bootstrap(&ws).map_err(|e| format!("{}: {e}", ws.display()))?;
    worker
        .start()
        .map_err(|e| format!("The renderer could not start: it {e}."))?;
    api::start_backups(&worker);
    let data = paths::app_data_dir();
    let assistant = data
        .as_ref()
        .filter(|_| assistant::available())
        .map(|data| Arc::new(Assistant::new(worker.clone(), data)));
    let shown = Shown {
        first_run,
        served,
        assistant: assistant.is_some(),
    };
    let mut router = api::router(worker.clone(), shown);
    if let Some(assistant) = &assistant {
        router = assistant.route(router);
    }
    let router = Arc::new(router);
    clip::listen(router.clone());
    if let Some(data) = data {
        presence::opened(&data, VERSION);
    }
    Ok(App {
        router,
        worker,
        assistant,
    })
}

impl App {
    pub fn close(&self) {
        if let Some(assistant) = &self.assistant {
            assistant.stop();
        }
        self.worker.stop();
        if let Some(data) = paths::app_data_dir() {
            presence::closed(&data);
        }
    }
}
