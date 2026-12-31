//! The app in a browser, on this machine only: for developing it
//! (server/dev.py) and for the checks. Never shipped.
//!
//! `cvstudio-serve [--port 8722] [--token KEY] [--workspace DIR]`, with the
//! Python of `CVSTUDIO_PYTHON`. It says where it is on its first line, and
//! ends with its stdin when `--until-stdin-ends` is given.

use std::path::PathBuf;
use std::sync::Arc;

use cvstudio_core::{csp, web, Worker};

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut port, mut key, mut ws, mut held) = (8722u16, None, None, false);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--port" => port = value()?.parse().map_err(|_| "--port is a number")?,
            "--token" => key = Some(value()?),
            "--workspace" => ws = Some(PathBuf::from(value()?)),
            "--until-stdin-ends" => held = true,
            _ => return Err(format!("{a} is not something this takes")),
        }
    }
    let key = key.unwrap_or_else(csp::nonce);
    let ws = ws.unwrap_or_else(cvstudio_app::workspace);
    let ws = std::path::absolute(&ws).unwrap_or(ws);
    let python = std::env::var_os("CVSTUDIO_PYTHON").unwrap_or("python3".into());
    let worker = Worker::new(cvstudio_app::worker_of_checkout(python), ws);
    let app = cvstudio_app::open(Arc::new(worker), Some((port, key.clone())))?;
    let router = app.router.clone();
    let secret = key.clone();
    web::listen(port, false, move |ask| {
        web::answer(&router, &secret, port, ask)
    })?;
    println!("http://127.0.0.1:{port}/?token={key}");
    if held {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        app.close();
        return Ok(());
    }
    loop {
        std::thread::park();
    }
}

fn main() {
    if let Err(why) = run() {
        eprintln!("cvstudio-serve: {why}");
        std::process::exit(1);
    }
}
