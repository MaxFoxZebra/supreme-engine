//! The app's page, the bookmark's window, the API's reference, and the files
//! they load. They are part of the program; a debug build reads them from the
//! checkout instead, so that a change shows on the next reload.

use std::borrow::Cow;

use serde_json::{json, Map, Value};

use crate::Response;

pub type Data = Cow<'static, [u8]>;

#[cfg(not(debug_assertions))]
fn read(name: &str) -> Option<Data> {
    use include_dir::{include_dir, Dir};
    static FILES: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../../server/static");
    Some(FILES.get_file(name)?.contents().into())
}

#[cfg(debug_assertions)]
use include_dir as _;

#[cfg(debug_assertions)]
fn read(name: &str) -> Option<Data> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../server/static");
    let file = std::path::Path::new(folder).join(name);
    Some(std::fs::read(file).ok()?.into())
}

/// A picture for the sample data: a file in `sample-logos`.
pub fn sample_logo(name: &str) -> Option<Data> {
    read(&format!("sample-logos/{name}"))
}

fn page(name: &str) -> String {
    let data = read(name).expect("part of the program");
    String::from_utf8_lossy(&data).into_owned()
}

fn html(text: String) -> Response {
    Response::text("text/html; charset=utf-8", text)
}

/// A page with what it needs before it asks for anything: the key its
/// requests carry, where there is one, and the preferences.
pub fn with_boot(name: &str, key: Option<&str>, prefs: Option<Map<String, Value>>) -> Response {
    let prefs = json!(prefs).to_string().replace("</", "<\\/");
    let text = page(name).replace("__API_TOKEN__", &json!(key).to_string());
    html(text.replace("__PREFS__", &prefs))
}

/// The API's reference, as a page.
pub fn reference() -> Response {
    html(page("docs.html"))
}

/// And as data. The assistant is in it only where there is one.
pub fn openapi(version: &str, assistant: bool) -> Value {
    let text = page("openapi.json").replace("__VERSION__", version);
    let mut spec: Value = serde_json::from_str(&text).expect("the reference is JSON");
    if let (false, Some(paths)) = (assistant, spec["paths"].as_object_mut()) {
        paths.retain(|p, _| !p.starts_with("/api/assistant"));
    }
    spec
}

/// The bookmark: a script in an address, which a browser would end at "#" and
/// read "%" in as the start of an escape. Both are written escaped.
pub fn bookmarklet(port: u16) -> String {
    let code = page("bookmark.js").replace("__PORT__", &port.to_string());
    let code = code.replace(['\r', '\n'], "");
    format!(
        "javascript:{}",
        code.replace('%', "%25").replace('#', "%23")
    )
}

/// A file one of the pages loads, by what follows `/static/`: a plain name,
/// or one in one folder.
pub fn file(name: &str) -> Response {
    let plain = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric())
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    let known = name.split('/').count() <= 2 && name.split('/').all(plain);
    let Some(data) = known.then(|| read(name)).flatten() else {
        return Response::error(404, "not found");
    };
    let ctype = match name.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "woff2" => "font/woff2",
        "png" => "image/png",
        "js" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        _ => "text/plain; charset=utf-8",
    };
    Response {
        status: 200,
        ctype: ctype.into(),
        body: data.into_owned(),
        filename: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_only_the_pages_own() {
        assert_eq!(
            file("js/core.js").ctype,
            "application/javascript; charset=utf-8"
        );
        for name in [
            "",
            "../server_main.py",
            "js",
            "js/../../dev.py",
            "/etc/hosts",
            ".x",
            "a/b/c",
        ] {
            assert_eq!(file(name).status, 404, "{name}");
        }
    }

    #[test]
    fn preferences_cannot_end_the_script_they_are_in() {
        let prefs = json!({"a": "</script><b>"}).as_object().cloned();
        let r = with_boot("index.html", None, prefs);
        let text = String::from_utf8(r.body).unwrap();
        assert!(text.contains(r#"{"a":"<\/script><b>"}"#));
        assert!(!text.contains("__PREFS__") && !text.contains("__API_TOKEN__"));
    }

    #[test]
    fn the_bookmark_is_one_line_a_browser_keeps_whole() {
        let b = bookmarklet(47899);
        assert!(b.starts_with("javascript:(()=>") && !b.contains('\n') && !b.contains('#'));
        assert!(b.contains("127.0.0.1:47899"));
        assert_eq!(
            b.matches('%').count(),
            b.matches("%25").count() + b.matches("%23").count()
        );
    }

    #[test]
    fn the_reference_has_the_assistant_only_where_there_is_one() {
        let has = |on| {
            openapi("1.2", on)["paths"]
                .get("/api/assistant/ask")
                .is_some()
        };
        assert!(has(true) && !has(false));
        assert_eq!(openapi("1.2", true)["info"]["version"], "1.2");
    }
}
