//! The list of applications as the interface shows it: what the tracker
//! holds, with each one's logo, the language its posting seems to be in, and
//! whether its match still describes it.

use std::path::Path;

use serde_json::{json, Map, Value};

use crate::tracker::{lifecycle, Error, Filter, Record, Tracker};
use crate::{languages, provenance, py, workspace};

/// A base CV's path and the fingerprint of its text.
type Base = Option<(String, Option<String>)>;

/// The application a CV is for: the one named, else the one it is attached to.
pub fn of_cv(
    tracker: &Tracker,
    ws: &Path,
    rel: &str,
    id: Option<&str>,
) -> Result<Option<Record>, Error> {
    let is = |j: &Record| match id {
        Some(id) => j["id"] == id,
        None => j["cv_path"] == rel,
    };
    let jobs = tracker.list(ws, &Filter::default())?;
    Ok(jobs.into_iter().find(is))
}

/// Each match marked with why it is out of date.
pub fn mark_stale(ws: &Path, jobs: &mut [Record]) -> Result<(), Error> {
    let matched = |j: &Record| j.get("match").is_some_and(py::truthy);
    if !jobs.iter().any(matched) {
        return Ok(());
    }
    let base = provenance::base_fingerprint(ws)?;
    for j in jobs.iter_mut().filter(|j| matched(j)) {
        let why = stale(j, &base);
        j["match"]["stale"] = json!(why);
    }
    Ok(())
}

pub fn list(tracker: &Tracker, ws: &Path, filter: &Filter) -> Result<Value, Error> {
    let mut jobs = tracker.list(ws, filter)?;
    mark_stale(ws, &mut jobs)?;
    for j in &mut jobs {
        if !j.get("language").is_some_and(py::truthy) {
            let (title, posting) = (py::text(j.get("title")), py::text(j.get("description")));
            let guess = languages::detect(&format!("{title} {posting}"));
            j.insert("language_guess".into(), json!(guess));
        }
        j.insert("logo_url".into(), json!(logo_url(ws, j.get("logo"))?));
    }
    let nodes = lifecycle::nodes();
    let by_node = |f: fn(&(&str, &str, Vec<&str>)) -> Value| -> Map<String, Value> {
        nodes.iter().map(|n| (n.0.to_string(), f(n))).collect()
    };
    let sorted = |keep: fn(&str) -> bool| {
        let mut out = lifecycle::reached(0);
        out.retain(|s| keep(s));
        out.sort_unstable();
        out
    };
    let next: Map<String, Value> = lifecycle::LIFECYCLE
        .iter()
        .map(|s| (s.0.to_string(), json!(s.3)))
        .collect();
    Ok(json!({
        "jobs": jobs,
        "statuses": lifecycle::reached(0),
        "nodes": by_node(|n| json!(n.2)),
        "labels": by_node(|n| json!(n.1)),
        "lifecycle": {
            "next": next,
            "live": sorted(lifecycle::live),
            "terminal": sorted(lifecycle::terminal),
        },
        "logos": workspace::logos(ws),
    }))
}

fn logo_url(ws: &Path, name: Option<&Value>) -> Result<Option<String>, Error> {
    let name = name.and_then(Value::as_str).filter(|n| !n.is_empty());
    let Some(file) = name.and_then(|n| workspace::logo(ws, n)) else {
        return Ok(None);
    };
    let rel = workspace::inside(ws, &file)?;
    Ok(rel.map(|rel| format!("/api/asset?path={rel}")))
}

/// Why a match no longer describes the application: the base CV is another
/// one or was edited ("cv"), or the posting changed ("posting").
fn stale(job: &Record, base: &Base) -> Vec<&'static str> {
    let Some(m) = job["match"].as_object() else {
        return vec![];
    };
    let kept = |k: &str| m.get(k).filter(|v| py::truthy(v));
    let mut why = Vec::new();
    if let Some((path, sig)) = base {
        let edited = match (sig, kept("cv_sig")) {
            (Some(now), Some(then)) => *then != **now,
            _ => false,
        };
        if m.get("cv").is_none_or(|cv| *cv != **path) || edited {
            why.push("cv");
        }
    }
    let posting = provenance::fingerprint(&py::text(job.get("description")));
    if kept("posting_sig").is_some_and(|then| *then != *posting) {
        why.push("posting");
    }
    why
}
