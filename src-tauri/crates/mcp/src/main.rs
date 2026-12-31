//! Started by an AI client, as its config says:
//! `cvstudio-mcp --workspace X --client Y`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cvstudio_core::api::Here;
use cvstudio_core::{library, place, Worker, WorkerSpec};
use cvstudio_mcp::protocol::Server;
use cvstudio_mcp::session::{Session, VERSION};
use cvstudio_mcp::studio::Studio;

struct Given {
    ws: PathBuf,
    client: Option<String>,
}

fn given() -> Option<Given> {
    let mut args = std::env::args_os().skip(1);
    let (mut ws, mut client) = (None, None);
    while let Some(a) = args.next() {
        let a = a.to_string_lossy();
        let (name, value) = match a.split_once('=') {
            Some((name, value)) => (name.to_string(), Some(OsString::from(value))),
            None => (a.to_string(), None),
        };
        let mut value = || value.clone().or_else(|| args.next());
        match name.as_str() {
            "--workspace" | "--career-dir" => ws = value(),
            "--client" => client = value(),
            // What the configs written before this program say.
            _ => {}
        }
    }
    let ws = ws.or_else(|| std::env::var_os("CVSTUDIO_WORKSPACE"));
    let ws = ws.filter(|w| !w.is_empty()).map(PathBuf::from);
    let ws = ws.or_else(|| Some(std::env::home_dir()?.join("Documents").join("CV Studio")))?;
    Some(Given {
        ws: std::path::absolute(&ws).unwrap_or(ws),
        client: client.map(|c| c.to_string_lossy().into_owned()),
    })
}

/// The program that draws pages, which is installed beside this one; or, from
/// a checkout, the Python it is made from.
fn worker() -> Option<WorkerSpec> {
    let name = if cfg!(windows) {
        "cv-studio-server.exe"
    } else {
        "cv-studio-server"
    };
    let here = std::env::current_exe().ok()?;
    let beside = here.parent()?;
    let places = [
        beside.join(name),
        beside.join("cv-studio-server").join(name),
    ];
    let mut spec = match places.into_iter().find(|p| p.is_file()) {
        Some(exe) => WorkerSpec::new(exe),
        None if cfg!(debug_assertions) => {
            let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../server");
            let python = std::env::var_os("CVSTUDIO_PYTHON").unwrap_or("python3".into());
            WorkerSpec::new(python).arg(server.join("server_main.py"))
        }
        None => return None,
    };
    let pid = std::process::id().to_string();
    for a in [
        "--worker",
        "--embedded",
        "--app-version",
        VERSION,
        "--parent-pid",
        &pid,
    ] {
        spec = spec.arg(a);
    }
    Some(spec)
}

fn run() -> Result<(), String> {
    let Given { ws, client } = given().ok_or("There is no home folder to keep CVs in.")?;
    library::bootstrap(&ws).map_err(|e| format!("{}: {e}", ws.display()))?;
    // Not the system's own version, which on Windows starts it with \\?\.
    let ws = place::real_path(&ws).unwrap_or(ws);
    let spec = worker().ok_or("CV Studio is not all here. Reinstall it.")?;
    let here = Here::open(Arc::new(Worker::new(spec.clone(), &ws)));
    let here = here.ok_or("There is no folder for the app's data.")?;
    let session = Session::new(here, ws.clone(), client, Studio::new(spec, ws));
    Server::new(session, std::io::stdout()).serve(std::io::stdin().lock());
    Ok(())
}

fn main() {
    if let Err(why) = run() {
        eprintln!("cv-studio: {why}");
        std::process::exit(1);
    }
}
