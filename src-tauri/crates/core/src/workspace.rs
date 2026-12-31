//! The files of a workspace: which are documents, which are logos, and where
//! a path the interface gives leads.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::tracker;
use crate::{pages, paths, place};

pub const PHOTO: &str = "photo.jpg";

/// A name's place in the order Python sorts paths in.
fn order(name: &str) -> String {
    if cfg!(windows) {
        name.to_lowercase()
    } else {
        name.to_string()
    }
}

/// The names in a folder that `keep` says yes to, sorted, without hidden ones.
pub(crate) fn names(dir: &Path, keep: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && keep(&order(n)))
        .collect();
    out.sort_by_cached_key(|n| order(n));
    out
}

/// `*.y*ml`.
pub fn is_yaml(name: &str) -> bool {
    name.strip_suffix("ml").is_some_and(|n| n.contains(".y"))
}

/// The YAML files among your own CVs.
pub fn profile_files(ws: &Path) -> Vec<PathBuf> {
    let dir = ws.join("profile");
    names(&dir, is_yaml).iter().map(|n| dir.join(n)).collect()
}

/// What history keeps every version of: the documents and the applications.
pub fn versioned_files(ws: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut add = |dir: PathBuf, keep: fn(&str) -> bool| {
        out.extend(names(&dir, keep).into_iter().map(|n| dir.join(n)));
    };
    add(ws.join("profile"), is_yaml);
    add(ws.join("letters"), is_yaml);
    add(ws.join("letters"), |n| n.ends_with(".md"));
    let apps = ws.join("applications");
    let folders = fs::read_dir(&apps).into_iter().flatten().flatten();
    let mut folders: Vec<_> = folders.map(|e| e.file_name()).collect();
    folders.sort_by_cached_key(|n| std::cmp::Reverse(order(&n.to_string_lossy())));
    for f in folders {
        add(apps.join(f), is_yaml);
    }
    add(ws.join(tracker::DIR), |n| n.ends_with(".yaml"));
    out
}

/// Every file that may be a document, as (path, label, group). Deciding which
/// really are means reading them, too much for what is asked every few seconds.
pub fn document_files(ws: &Path) -> Vec<(String, String, &'static str)> {
    let mut out = Vec::new();
    let mut add = |folder: &str, keep: fn(&str) -> bool, group, label: Option<&str>| {
        for n in names(&ws.join(folder), keep) {
            let stem = n.rfind('.').map_or(n.as_str(), |at| &n[..at]);
            let label = label.unwrap_or(stem).to_string();
            out.push((format!("{folder}/{n}"), label, group));
        }
    };
    add("profile", is_yaml, "My CVs", None);
    add("letters", is_yaml, "Cover letters", None);
    add("letters", |n| n.ends_with(".md"), "Cover letters", None);
    let folders = fs::read_dir(ws.join("applications"));
    let folders = folders.into_iter().flatten().flatten();
    let mut folders: Vec<String> = folders
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    folders.sort_by_cached_key(|n| std::cmp::Reverse(order(n)));
    for f in folders {
        add(
            &format!("applications/{f}"),
            is_yaml,
            "Applications",
            Some(&f),
        );
    }
    out
}

/// The photo CVs can show, and where the interface can load it from. The time
/// in the address is what makes a new photo show at once.
pub fn photo(ws: &Path) -> serde_json::Value {
    let Ok(m) = fs::metadata(ws.join(PHOTO)) else {
        return serde_json::Value::Null;
    };
    let at = m.modified().ok();
    let at = at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let at = at.map_or(0, |t| t.as_millis());
    serde_json::json!({
        "path": PHOTO, "bytes": m.len(), "url": format!("/api/asset?path={PHOTO}&v={at}"),
    })
}

/// Where a path the interface gives leads, as the workspace names it; None
/// outside the workspace.
pub fn inside(ws: &Path, raw: &str) -> io::Result<Option<String>> {
    let root = place::real_path(ws)?;
    let full = place::real_path(&root.join(raw))?;
    let Ok(rel) = full.strip_prefix(&root) else {
        return Ok(None);
    };
    let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
    Ok(Some(if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }))
}

/// Whether this is the sample data, which is made fresh every time: it has
/// neither backups nor history.
pub fn is_sample(data: &Path, ws: &Path) -> bool {
    match (place::real_path(ws), place::real_path(&data.join("sample"))) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

const LOGO_DIR: &str = "assets/logos";
const LOGO_TYPES: [&str; 7] = ["png", "jpg", "jpeg", "svg", "webp", "gif", "ico"];

/// Whether a file name is that of an image a logo can be.
fn is_logo(name: &str) -> bool {
    let ext = Path::new(name).extension().and_then(|e| e.to_str());
    ext.is_some_and(|e| LOGO_TYPES.contains(&e.to_lowercase().as_str()))
}

/// The logos there are, by file name.
pub fn logos(ws: &Path) -> Vec<String> {
    let dir = ws.join(LOGO_DIR);
    let mut all: Vec<String> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_logo(n) && dir.join(n).is_file())
        .collect();
    all.sort();
    all
}

/// Where a logo an application names is, if there is such a one.
pub fn logo(ws: &Path, name: &str) -> Option<String> {
    let name = Path::new(name).file_name()?.to_str()?;
    let file = format!("{LOGO_DIR}/{name}");
    (is_logo(name) && ws.join(&file).is_file()).then_some(file)
}

/// The name a company's logo is saved under.
fn logo_stem(company: &str) -> String {
    let lower = company.to_lowercase();
    let keep = |c: &char| place::is_alnum(*c) || matches!(c, '-' | '_');
    match lower.chars().filter(keep).collect::<String>() {
        s if s.is_empty() => "logo".into(),
        s => s,
    }
}

/// Copy an image on this machine into the workspace, as a company's logo: its
/// name there and its size. The workspace stays whole, wherever it is moved.
pub fn save_logo(ws: &Path, company: &str, from: &Path) -> Result<(String, u64), String> {
    if !from.is_file() {
        return Err(format!("No file at {}", from.display()));
    }
    let ext = from.extension().unwrap_or_default().to_string_lossy();
    let ext = ext.to_lowercase();
    if !LOGO_TYPES.contains(&ext.as_str()) {
        let kinds = LOGO_TYPES.join(", ");
        return Err(format!(
            "That is not an image type this can show. Use one of: {kinds}"
        ));
    }
    let data = fs::read(from).map_err(|e| e.to_string())?;
    let size = data.len() as u64;
    let name = format!("{}.{ext}", logo_stem(company));
    put_logo(ws, &name, &data).map_err(|e| e.to_string())?;
    Ok((name, size))
}

fn put_logo(ws: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    paths::write_whole(&ws.join(LOGO_DIR).join(name), data)
}

/// The logo of one of the sample data's companies, saved as any other is.
pub fn sample_logo(ws: &Path, company: &str) -> io::Result<Option<String>> {
    let name = format!("{}.svg", logo_stem(company));
    let Some(data) = pages::sample_logo(&name) else {
        return Ok(None);
    };
    put_logo(ws, &name, &data)?;
    Ok(Some(name))
}

/// A logo already saved for this company, by the name saving it gives it.
pub fn stored_logo(ws: &Path, company: &str) -> Option<String> {
    let stem = logo_stem(company);
    logos(ws)
        .into_iter()
        .find(|n| n.rsplit_once('.').is_some_and(|(s, _)| s == stem))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_counts_as_yaml() {
        for (name, yes) in [
            ("a.yaml", true),
            ("a.yml", true),
            ("a.fr.yaml", true),
            ("a.y.html", true),
            ("yaml", false),
            ("a.yaml.bak", false),
            (".yml", true),
        ] {
            assert_eq!(is_yaml(name), yes, "{name}");
        }
    }
}
