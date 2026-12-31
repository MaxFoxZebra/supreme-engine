//! Whether the desktop app is on this computer, and open now.
//!
//! The app says so in a file beside its preferences. An AI client's server,
//! which is another process, reads it to tell whether the user has the app at
//! all: some have only the connector, and "open it in the app" means nothing
//! to them.

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::paths;

const FILE: &str = "app.json";

/// Say that the app is open, in this process.
pub fn opened(data: &Path, version: &str) {
    let at = crate::provenance::now() as i64;
    let said = json!({"port": null, "version": version, "pid": std::process::id(), "started": at});
    if let Err(e) = paths::write_whole(&data.join(FILE), said.to_string()) {
        eprintln!("app.json: {e}");
    }
}

fn read(data: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(data.join(FILE)).ok()?).ok()
}

/// Say that it closed, unless another copy of it is what is open now.
pub fn closed(data: &Path) {
    if read(data).is_some_and(|v| v["pid"] == std::process::id()) {
        let mut said = read(data).unwrap_or_default();
        said["pid"] = Value::Null;
        let _ = paths::write_whole(&data.join(FILE), said.to_string());
    }
}

/// The app as another process sees it. It can close without a word (a crash,
/// a shutdown), so what the file says is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct App {
    pub installed: bool,
    pub running: bool,
}

pub fn app(data: &Path) -> App {
    let said = read(data);
    let pid = said.as_ref().and_then(|v| v["pid"].as_u64());
    App {
        installed: said.is_some(),
        running: pid.is_some_and(alive),
    }
}

/// Whether a process is running, without disturbing it.
fn alive(pid: u64) -> bool {
    if cfg!(windows) {
        let id = format!("PID eq {pid}");
        let mut ask = Command::new("tasklist");
        ask.args(["/FI", &id, "/NH", "/FO", "CSV"]);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut ask, 0x0800_0000);
        let said = ask.stderr(Stdio::null()).output();
        return said
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")));
    }
    let ask = Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    ask.is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_closed_and_never_there() {
        let data = std::env::temp_dir().join(format!("presence-{}", uuid::Uuid::new_v4()));
        let is = |installed, running| assert_eq!(app(&data), App { installed, running });
        is(false, false);
        opened(&data, "1");
        is(true, true);
        closed(&data);
        is(true, false);
        std::fs::remove_dir_all(&data).unwrap();
    }
}
