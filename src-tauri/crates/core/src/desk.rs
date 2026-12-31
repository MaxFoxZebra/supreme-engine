//! The user's own computer around the app: their browser, their file manager
//! and their Downloads folder.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::py;
use crate::tracker::Error;

/// What the app exports, and so all it puts in Downloads: this writes outside
/// the workspace.
const EXPORTS: [&str; 8] = [
    ".pdf", ".docx", ".txt", ".md", ".zip", ".csv", ".json", ".ics",
];

/// Whether a link is one for the browser or the mail program.
pub fn is_web(link: &str) -> bool {
    let scheme = link.split_once(':').map_or("", |(s, _)| s).to_lowercase();
    matches!(scheme.as_str(), "http" | "https" | "mailto")
}

/// Open a link in the user's browser.
pub fn browse(link: &str) -> std::io::Result<()> {
    debug_assert!(is_web(link));
    if cfg!(windows) {
        run("rundll32", &["url.dll,FileProtocolHandler", link])
    } else if cfg!(target_os = "macos") {
        run("open", &[link])
    } else {
        run("xdg-open", &[link])
    }
}

/// Show a file selected in its folder, or open a folder. A file is never
/// opened, since opening a script is running it; nor is what macOS takes for
/// an app, which is a folder with a suffix.
pub fn show(path: &Path) -> std::io::Result<()> {
    let as_app = cfg!(target_os = "macos") && path.extension().is_some();
    let select = !path.is_dir() || as_app;
    let name = path.to_string_lossy();
    if cfg!(windows) {
        return explore(path, select);
    }
    match (cfg!(target_os = "macos"), select) {
        (true, true) => run("open", &["-R", &name]),
        (true, false) => run("open", &[&name]),
        (false, true) => run(
            "xdg-open",
            &[&path.parent().unwrap_or(path).to_string_lossy()],
        ),
        (false, false) => run("xdg-open", &[&name]),
    }
}

#[cfg(windows)]
fn explore(path: &Path, select: bool) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let mut explorer = Command::new("explorer");
    if select {
        // Explorer reads /select,"path" itself, and the quotes put around a
        // whole argument would break it.
        explorer.raw_arg(format!("/select,\"{}\"", path.display()));
    } else {
        explorer.arg(path);
    }
    reap(explorer)
}

#[cfg(not(windows))]
fn explore(_: &Path, _: bool) -> std::io::Result<()> {
    unreachable!("asked for on Windows only")
}

fn run(program: &str, args: &[&str]) -> std::io::Result<()> {
    let mut c = Command::new(program);
    c.args(args);
    reap(c)
}

/// Start it, and see it out without waiting for it here.
fn reap(mut c: Command) -> std::io::Result<()> {
    let mut child = c.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The Downloads folder, wherever this computer has it: on Windows it can be
/// on another drive, or in OneDrive.
pub fn downloads() -> Option<PathBuf> {
    match std::env::var_os("CVSTUDIO_DOWNLOADS").filter(|v| !v.is_empty()) {
        Some(set) => Some(set.into()),
        None => dirs::download_dir().or_else(|| Some(dirs::home_dir()?.join("Downloads"))),
    }
}

/// Put an export in a folder under its name, or `name (2)` and on when that
/// is taken: where a browser would have put it, had the page been in one.
pub fn save(folder: &Path, name: &str, data: &[u8]) -> Result<PathBuf, Error> {
    let mut clean = String::new();
    for c in name.chars() {
        let odd = c < ' ' || r#"\/:*?"<>|"#.contains(c);
        match (odd, clean.ends_with('\0')) {
            (true, false) => clean.push('\0'),
            (true, true) => {}
            (false, _) => clean.push(c),
        }
    }
    let clean = clean.replace('\0', "_");
    let clean = match clean.trim_matches([' ', '.']) {
        "" => "export",
        name => name,
    };
    let (stem, ext) = match clean.rfind('.') {
        Some(at) if at > 0 => clean.split_at(at),
        _ => (clean, ""),
    };
    if !EXPORTS.contains(&ext.to_lowercase().as_str()) {
        let what = if ext.is_empty() { "that" } else { ext };
        return Err(Error::Bad(format!(
            "CV Studio only saves its own exports, not {what} files."
        )));
    }
    fs::create_dir_all(folder)?;
    for n in 1..1000 {
        let to = folder.join(match n {
            1 => clean.to_string(),
            n => format!("{stem} ({n}){ext}"),
        });
        match File::create_new(&to) {
            Ok(mut f) => {
                f.write_all(data)?;
                return Ok(to);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Bad(format!(
        "Downloads already has a thousand files called {clean}."
    )))
}

/// What kind of file a name says it is, for serving it.
pub fn content_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    match py::strip(ext).to_lowercase().as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/vnd.microsoft.icon",
        "html" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "json" => "application/json",
        "md" => "text/markdown",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_take_nothing_already_there() {
        let folder = std::env::temp_dir().join(format!("cvs-desk-{}", uuid::Uuid::new_v4()));
        let put = |name: &str| match save(&folder, name, b"x") {
            Ok(p) => p.file_name().unwrap().to_string_lossy().into_owned(),
            Err(e) => e.to_string(),
        };
        assert_eq!(put("CV.pdf"), "CV.pdf");
        assert_eq!(put("CV.pdf"), "CV (2).pdf");
        assert_eq!(put("../../a:?b.PDF"), "_.._a_b.PDF");
        assert_eq!(
            put("run.sh"),
            "CV Studio only saves its own exports, not .sh files."
        );
        assert_eq!(
            put(".pdf"),
            "CV Studio only saves its own exports, not that files."
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_web_links() {
        for (link, web) in [
            ("https://a.b", true),
            ("MAILTO:a@b", true),
            ("file:///etc/passwd", false),
            ("javascript:x", false),
            ("-a", false),
            ("", false),
        ] {
            assert_eq!(is_web(link), web, "{link}");
        }
    }
}
