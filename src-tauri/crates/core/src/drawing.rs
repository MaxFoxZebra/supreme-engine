//! What a document looks like: its pages, its photo, its fonts. Drawing them
//! is the worker's; which file is which, and what the interface is given of
//! them, is said here.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::documents::{self, is_letter, Documents};
use crate::router::{unquote, Response};
use crate::tracker::Error;
use crate::{library, paths, workspace};

const PHOTO_MAX: usize = 20 * 1024 * 1024;

/// Where a document's pages land: `output_dir` in documents.py.
fn out_dir(rel: &str) -> String {
    let (folder, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    match folder.rsplit('/').next().unwrap_or_default() {
        "profile" | "letters" => format!("assets/{stem}"),
        _ if folder.is_empty() => "output".into(),
        _ => format!("{folder}/output"),
    }
}

/// The first page as it was last drawn, and whether that is still true. A CV
/// and a letter of the same name share a folder, so each takes its own kind.
///
/// Read rather than drawn, because the base CV's card asks each time the app
/// opens. An older page is still given, since it is the right shape while the
/// new one is made, but marked.
pub fn thumb(ws: &Path, rel: &str) -> Value {
    let dir = out_dir(rel);
    let mine = |n: &str| {
        let stem = n.strip_suffix(".pdf");
        stem.is_some_and(|s| s.ends_with("_Cover_Letter") == is_letter(rel))
    };
    let at = |rel: &str| library::changed_at(&ws.join(rel)).as_f64();
    let pdfs = workspace::names(&ws.join(&dir), mine);
    let newest = pdfs.iter().max_by(|a, b| {
        let at = |n: &str| at(&format!("{dir}/{n}")).unwrap_or_default();
        at(a).total_cmp(&at(b))
    });
    let first = newest.map(|n| format!("{dir}/{}_1.png", n.trim_end_matches(".pdf")));
    let made = first.as_ref().and_then(|f| at(f));
    let (Some(first), Some(made)) = (first, made) else {
        return json!({"png": null, "fresh": false});
    };
    json!({
        "png": format!("/api/asset?path={first}&v={}", (made * 1000.0) as i64),
        "fresh": at(rel).is_some_and(|written| made >= written),
    })
}

/// The one setting of the design that mends each thing an applicant tracking
/// system can trip on.
pub fn fix(name: &str) -> Option<Value> {
    let connections = ["design", "header", "connections"];
    let (path, value) = match name {
        "icons" => ([&connections[..], &["show_icons"]].concat(), json!(false)),
        "urls" => (
            [&connections[..], &["display_urls_instead_of_usernames"]].concat(),
            json!(true),
        ),
        "hyphens" => (
            vec!["design", "typography", "alignment"],
            json!("justified-with-no-hyphenation"),
        ),
        _ => return None,
    };
    Some(json!([{"path": path, "value": value}]))
}

/// Keep a photo for CVs to show.
pub fn save_photo(ws: &Path, data: &[u8]) -> Result<Value, Error> {
    let bad = |why: &str| Err(Error::Bad(why.into()));
    if !data.starts_with(&[0xff, 0xd8]) {
        return bad("The photo has to arrive as a JPEG.");
    }
    if data.len() > PHOTO_MAX {
        return bad("That photo is too large. Crop it again.");
    }
    paths::write_whole(&ws.join(workspace::PHOTO), data)?;
    Ok(workspace::photo(ws))
}

/// Delete the photo, and take it off every CV that showed it: one that names
/// a photo that is not there cannot be drawn.
pub fn remove_photo(docs: &Documents) -> Result<Value, Error> {
    let mut cleared = Vec::new();
    for (rel, _, _) in workspace::document_files(docs.ws) {
        let shown = documents::cv(docs.ws, &rel).ok().flatten();
        let shown = shown.as_ref().and_then(|cv| cv.get("photo")?.as_str());
        let Some(shown) = shown else { continue };
        let folder = rel.rsplit_once('/').map_or("", |(folder, _)| folder);
        let named = format!("{folder}/{shown}");
        let named = workspace::inside(docs.ws, named.trim_start_matches('/'))?;
        if named.as_deref() != Some(workspace::PHOTO) {
            continue;
        }
        let none = json!([{"path": ["cv", "photo"], "value": null}]);
        docs.edit(&rel, &none, "photo")?;
        cleared.push(rel);
    }
    match fs::remove_file(docs.ws.join(workspace::PHOTO)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(json!({"ok": true, "cleared": cleared})),
    }
}

/// A font a CV can be printed in, for the page to show it in its own letters:
/// `Lato.css`, or one of the files that names.
pub fn font(root: &Path, name: &str) -> Response {
    let none = || Response::error(404, "not found");
    let name = unquote(&name.replace('+', "%2B"));
    let family = |name: &str| -> Option<PathBuf> {
        let plain = !name.is_empty() && !name.starts_with(['_', '.']);
        let one = plain && !name.contains(['/', '\\']);
        Some(root.join(name)).filter(|d| one && d.is_dir())
    };
    let css = |text: String| Response::text("text/css; charset=utf-8", text);
    if let Some(name) = name.strip_suffix(".css") {
        let Some(dir) = family(name) else {
            return css(String::new());
        };
        let files = workspace::names(&dir, |n| kind(n).is_some());
        let rules = files.iter().map(|file| face(name, file));
        return css(rules.collect::<Vec<_>>().join("\n"));
    }
    let Some((dir, file)) = name.split_once('/') else {
        return none();
    };
    let (Some(dir), Some(ctype), false) = (family(dir), kind(file), file.contains(['/', '\\']))
    else {
        return none();
    };
    match fs::read(dir.join(file)) {
        Ok(body) => Response {
            status: 200,
            ctype: ctype.into(),
            body,
            filename: None,
        },
        Err(_) => none(),
    }
}

fn kind(file: &str) -> Option<&'static str> {
    match file.rsplit_once('.')?.1 {
        "ttf" => Some("font/ttf"),
        "otf" => Some("font/otf"),
        _ => None,
    }
}

fn face(family: &str, file: &str) -> String {
    let n = file.to_lowercase();
    let weight = if n.contains("bold") && !n.contains("semi") {
        700
    } else if n.contains("semibold") {
        600
    } else if n.contains("medium") {
        500
    } else if n.contains("light") {
        300
    } else {
        400
    };
    let style = match n.contains("italic") {
        true => "italic",
        false => "normal",
    };
    let part = |s: &str| {
        percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
    };
    format!(
        "@font-face{{font-family:'{family}';src:url('/cvfont/{}/{}');font-weight:{weight};\
         font-style:{style}}}",
        part(family),
        part(file)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_land_where_the_worker_puts_them() {
        assert_eq!(out_dir("profile/my.fr.yaml"), "assets/my.fr");
        assert_eq!(out_dir("letters/a.md"), "assets/a");
        assert_eq!(out_dir("applications/x/cv.yaml"), "applications/x/output");
        assert_eq!(out_dir("cv.yaml"), "output");
    }

    #[test]
    fn only_fonts_are_given_out() {
        let root = std::env::temp_dir().join(format!("fonts-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("Open Sans")).unwrap();
        fs::write(root.join("Open Sans/OpenSans-SemiBoldItalic.ttf"), "ttf").unwrap();
        fs::write(root.join("Open Sans/OFL.txt"), "text").unwrap();
        fs::write(root.join("setup.py"), "py").unwrap();
        let css = String::from_utf8(font(&root, "Open%20Sans.css").body).unwrap();
        assert!(css.contains("/cvfont/Open%20Sans/OpenSans%2DSemiBoldItalic%2Ettf"));
        assert!(css.contains("font-weight:600;font-style:italic") && !css.contains("OFL"));
        let file = font(&root, "Open%20Sans/OpenSans%2DSemiBoldItalic%2Ettf");
        assert_eq!(
            (file.ctype.as_str(), file.body),
            ("font/ttf", b"ttf".to_vec())
        );
        for name in [
            "Open%20Sans/OFL.txt",
            "../setup.py",
            "Open Sans/../../x.ttf",
            "",
            "/a.ttf",
        ] {
            assert_eq!(font(&root, name).status, 404, "{name}");
        }
        assert!(font(&root, "..css").body.is_empty());
        fs::remove_dir_all(&root).unwrap();
    }
}
