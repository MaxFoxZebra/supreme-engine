//! Every version of every CV, letter and application, and who made it.
//!
//! The daily backup keeps a day; the review keeps what a document said before an
//! AI client's change until someone keeps or undoes it. Neither answers "what did
//! my CV say on Tuesday, before Claude rewrote it, and can I have that back":
//! this does. Each time a file in the workspace is seen to have changed, its new
//! text is kept, with when, who (you, Claude, Codex, or something outside CV
//! Studio) and through what (a tool, a save, a restore). A version is never
//! deleted to make another; restoring one is a version of its own.
//!
//! It is not a hook on every place that writes, of which there are many: the app
//! and the MCP server each look at the files before and after anything that may
//! write (`sweep`), and a change found before is somebody else's, one found
//! after is theirs. A change made in another editor is caught the next time
//! either looks. The first look at a workspace keeps every file as it is then.
//!
//! It lives beside the backups, outside the workspace: the workspace may be in
//! OneDrive or iCloud, which copy a store like this one badly mid-write. Each
//! text is kept once, compressed, by its hash, so a hundred saves of a CV that
//! went back and forth cost what its distinct versions cost.
//!
//! Your own saves of one file within a few minutes are one version: the editor
//! saves as you type, and a version per keystroke would bury the ones that
//! matter. An AI client's every call stays a version of its own.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use jiff::{Timestamp, Zoned};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::{diff, paths, place, py};

const LOG: &str = "log.jsonl";
const SEEN: &str = "seen.json";
const OBJECTS: &str = "objects";
/// Your own saves of a file this close together are one version.
const MERGE_MINUTES: f64 = 10.0;
/// A CV or an application is a few kilobytes.
const MAX_FILE: u64 = 4 * 1024 * 1024;
/// How many versions of one file, and how many changes, are listed.
const VERSIONS: usize = 300;
const RECENT: usize = 100;

type Entry = Map<String, Value>;

/// Whose doing a change is, and through what.
#[derive(Clone, Copy, Debug, Default)]
pub struct By<'a> {
    pub who: &'a str,
    pub agent: Option<&'a str>,
    pub tool: Option<&'a str>,
    pub note: Option<&'a str>,
}

fn now() -> String {
    Zoned::now().strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

fn age_minutes(stamp: Option<&Value>) -> f64 {
    stamp
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<Timestamp>().ok())
        .map_or(f64::INFINITY, |t| {
            (Timestamp::now().as_millisecond() - t.as_millisecond()) as f64 / 60_000.0
        })
}

/// Keep a text, once. Its hash.
fn put(store: &Path, data: &[u8]) -> io::Result<String> {
    let h = place::hex(&Sha256::digest(data));
    let p = store.join(OBJECTS).join(&h[..2]).join(&h);
    if !p.exists() {
        let mut z = ZlibEncoder::new(Vec::new(), Compression::new(6));
        z.write_all(data)?;
        paths::write_whole(&p, z.finish()?)?;
    }
    Ok(h)
}

/// The text of a version, by its hash; nothing for a file that was not there.
pub fn text_of(store: &Path, hash: &Value) -> io::Result<String> {
    if !py::truthy(hash) {
        return Ok(String::new());
    }
    let h = hash
        .as_str()
        .filter(|h| h.len() == 64 && h.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a version"))?;
    let f = File::open(store.join(OBJECTS).join(&h[..2]).join(h))?;
    let mut data = Vec::new();
    ZlibDecoder::new(io::BufReader::new(f)).read_to_end(&mut data)?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

/// The log, oldest first. A line cut short by a crash is left out.
fn entries(store: &Path) -> Vec<Entry> {
    let log = fs::read(store.join(LOG)).unwrap_or_default();
    log.split(|c| *c == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

fn rel_of(root: &Path, f: &Path) -> io::Result<Option<String>> {
    let real = place::real_path(f)?;
    let Ok(rel) = real.strip_prefix(root) else {
        return Ok(None);
    };
    let parts: Option<Vec<&str>> = rel.iter().map(|p| p.to_str()).collect();
    Ok(parts.map(|p| p.join("/")))
}

/// Keep the new version of every file in `files` that changed since the last
/// look, and mark the ones gone; all of it as `by`'s doing. On the first
/// look, everything as it is, as where history begins. The number of versions
/// kept.
pub fn sweep(store: &Path, ws: &Path, files: &[PathBuf], by: &By) -> io::Result<usize> {
    let _held = place::lock(&store.join("lock"))?;
    let seen = fs::read(store.join(SEEN))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let first = seen.is_null();
    let mut seen = match seen {
        Value::Null => Map::new(),
        Value::Object(m) => m,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, SEEN)),
    };
    let had = seen.clone();
    let root = place::real_path(ws)?;
    let now = now();
    let entry = |rel: &str, hash: Option<&str>, size: usize, prev: Value| -> Entry {
        let who = |v: Option<&str>| if first { Value::Null } else { json!(v) };
        let v = json!({
            "id": &uuid::Uuid::new_v4().simple().to_string()[..12], "at": now, "path": rel,
            "hash": hash, "size": size, "who": if first { "start" } else { by.who },
            "agent": who(by.agent), "tool": who(by.tool), "note": who(by.note), "prev": prev,
        });
        let Value::Object(e) = v else { unreachable!() };
        e
    };
    let mut new: Vec<Entry> = Vec::new();
    let mut present = HashSet::new();
    for f in files {
        let (Ok(Some(rel)), Ok(m)) = (rel_of(&root, f), fs::metadata(f)) else {
            continue;
        };
        let was = seen.get(&rel).and_then(Value::as_array).cloned();
        present.insert(rel.clone());
        let mtime = m
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let sig = [json!(mtime), json!(m.len())];
        if was.as_ref().is_some_and(|w| w.starts_with(&sig)) || m.len() > MAX_FILE {
            continue;
        }
        let Ok(data) = fs::read(f) else { continue };
        let h = put(store, &data)?;
        let [t, size] = sig;
        seen.insert(rel.clone(), json!([t, size, h]));
        let prev = was.as_ref().and_then(|w| w.get(2)).cloned();
        if prev.as_ref().is_some_and(|p| *p == *h) {
            continue; // touched, not changed
        }
        let prev = prev.unwrap_or(Value::Null);
        new.push(entry(&rel, Some(&h), data.len(), prev));
    }
    if !first {
        let gone: Vec<String> = seen
            .keys()
            .filter(|k| !present.contains(*k))
            .cloned()
            .collect();
        for rel in gone {
            let was = seen.shift_remove(&rel).unwrap_or_default();
            let prev = was.get(2).cloned().unwrap_or_default();
            new.push(entry(&rel, None, 0, prev));
        }
    }
    let kept = new.len();
    if kept > 0 {
        write_log(store, new, first, by)?;
    }
    if first || seen != had {
        paths::write_whole(&store.join(SEEN), Value::Object(seen).to_string())?;
    }
    Ok(kept)
}

/// Add to the log. Your own saves of a file a few minutes apart become one
/// version, which means writing the log again without the one before.
fn write_log(store: &Path, mut new: Vec<Entry>, first: bool, by: &By) -> io::Result<()> {
    let is = |e: &Entry, k: &str, v: Option<&str>| e.get(k).and_then(Value::as_str) == v;
    let mut merged = false;
    let mut log = Vec::new();
    if !first && by.who == "you" {
        log = entries(store);
        let mut last: HashMap<String, usize> = HashMap::new();
        for (n, e) in log.iter().enumerate() {
            last.insert(py::text(e.get("path")), n);
        }
        let mut drop = HashSet::new();
        for e in new.iter_mut().filter(|e| !e["hash"].is_null()) {
            let Some(&n) = last.get(&py::text(e.get("path"))) else {
                continue;
            };
            let prev = &log[n];
            if is(prev, "who", Some("you"))
                && is(prev, "tool", by.tool)
                && age_minutes(prev.get("at")) < MERGE_MINUTES
            {
                e["prev"] = prev.get("prev").cloned().unwrap_or_default();
                let since = [prev.get("since"), prev.get("at")];
                let since = since.into_iter().flatten().find(|v| py::truthy(v));
                e.insert("since".into(), since.cloned().unwrap_or_default());
                drop.insert(n);
            }
        }
        merged = !drop.is_empty();
        let mut n = 0;
        log.retain(|_| {
            n += 1;
            !drop.contains(&(n - 1))
        });
    }
    let text = |all: &[Entry]| -> String {
        all.iter()
            .map(|e| serde_json::to_string(e).expect("JSON") + "\n")
            .collect()
    };
    let path = store.join(LOG);
    if merged {
        log.append(&mut new);
        return paths::write_whole(&path, text(&log));
    }
    let mut lines = text(&new);
    // After a line cut short by a crash, start on one of our own.
    if fs::read(&path).is_ok_and(|b| b.last().is_some_and(|c| *c != b'\n')) {
        lines.insert(0, '\n');
    }
    let mut f = File::options().append(true).create(true).open(&path)?;
    f.write_all(lines.as_bytes())
}

/// An entry as the interface has it.
fn shown((n, e): (usize, &Entry)) -> Value {
    let mut v = json!({"id": e.get("id").filter(|v| py::truthy(v)).cloned()
        .unwrap_or_else(|| json!(n.to_string()))});
    for k in [
        "at", "since", "path", "hash", "size", "who", "agent", "tool", "note", "prev",
    ] {
        v[k] = e.get(k).cloned().unwrap_or_default();
    }
    v["deleted"] = json!(v["hash"].is_null());
    v
}

/// Every version of one file, newest first, each with how many lines it
/// moved.
pub fn versions(store: &Path, rel: &str) -> Vec<Value> {
    let log = entries(store);
    let mut out: Vec<Value> = log
        .iter()
        .enumerate()
        .filter(|(_, e)| e.get("path").is_some_and(|p| *p == *rel))
        .map(shown)
        .collect();
    out.reverse();
    out.truncate(VERSIONS);
    for i in 0..out.len() {
        let older = out.get(i + 1).map(|v| &v["hash"]);
        let older = older.filter(|h| py::truthy(h)).unwrap_or(&out[i]["prev"]);
        let texts = text_of(store, older).and_then(|a| Ok((a, text_of(store, &out[i]["hash"])?)));
        let lines = texts.map_or(Value::Null, |(a, b)| diff::summary(&a, &b));
        out[i]["lines"] = lines;
    }
    out
}

/// The latest changes across the workspace, newest first; where history began
/// is left out. An application's is labelled with its company and role, read
/// from the version itself, since its file name says little.
pub fn recent(store: &Path) -> Vec<Value> {
    let log = entries(store);
    let mut out: Vec<Value> = log
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| e.get("who").is_none_or(|w| w != "start"))
        .take(RECENT)
        .map(shown)
        .collect();
    let find = |k: &str| {
        regex::Regex::new(&format!(r#"(?m)^{k}:\s*['"]?(.+?)['"]?\s*$"#)).expect("a pattern")
    };
    let fields = [find("company"), find("title")];
    let mut names: HashMap<String, Value> = HashMap::new();
    for c in &mut out {
        let path = py::text(c.get("path"));
        if !path.starts_with("tracker/") {
            continue;
        }
        let label = names.entry(path).or_insert_with(|| {
            let h = if py::truthy(&c["hash"]) {
                &c["hash"]
            } else {
                &c["prev"]
            };
            let text = text_of(store, h).unwrap_or_default();
            let said: Vec<&str> = fields
                .iter()
                .filter_map(|f| Some(f.captures(&text)?.get(1)?.as_str()))
                .collect();
            if said.is_empty() {
                Value::Null
            } else {
                json!(said.join(", "))
            }
        });
        c["label"] = label.clone();
    }
    out
}

/// One version, by its id.
pub fn version(store: &Path, id: &str) -> Option<Value> {
    let log = entries(store);
    let mut all = log.iter().enumerate().map(shown);
    all.find(|v| py::to_str(&v["id"]) == id)
}
