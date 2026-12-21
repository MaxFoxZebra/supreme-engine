//! The preferences file, prefs.json in the app's data folder.
//!
//! The Python side reads it (the page is served with it); only this writes it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

use crate::paths;

const MAX_CHARS: usize = 256 * 1024;

pub fn path() -> Option<PathBuf> {
    paths::app_data_dir().map(|d| d.join("prefs.json"))
}

/// The saved preferences, or None before anything was ever saved.
pub fn load(path: &Path) -> Option<Map<String, Value>> {
    match serde_json::from_str(&std::fs::read_to_string(path).ok()?) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Merge `changes` into the saved preferences, or replace them all. Two
/// changes a moment apart come on two threads; one at a time, or the second
/// writes over the first.
pub fn save(
    path: &Path,
    changes: Map<String, Value>,
    replace: bool,
) -> Result<Map<String, Value>, String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut data = if replace {
        Map::new()
    } else {
        load(path).unwrap_or_default()
    };
    data.extend(changes.into_iter().filter(|(k, _)| k.chars().count() <= 64));
    let raw = pretty(&data);
    if raw.chars().count() > MAX_CHARS {
        return Err("Preferences are too large.".into());
    }
    paths::write_whole(path, &raw).map_err(|e| e.to_string())?;
    Ok(data)
}

/// One space a level, as the file has always been.
fn pretty(data: &Map<String, Value>) -> String {
    let mut out = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
    serde::Serialize::serialize(data, &mut ser).expect("a map of JSON values");
    String::from_utf8(out).expect("JSON is UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn merges_replaces_and_keeps_to_its_limits() {
        let dir = std::env::temp_dir().join(format!("cvs-{}", uuid::Uuid::new_v4().simple()));
        let f = dir.join("prefs.json");
        assert_eq!(load(&f), None);
        save(&f, map(json!({"a": 1, "é": "ü"})), false).unwrap();
        save(&f, map(json!({"b": [2], "x".repeat(65): 1})), false).unwrap();
        assert_eq!(load(&f).unwrap(), map(json!({"a": 1, "é": "ü", "b": [2]})));
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with("{\n \"a\": 1,\n \"é\": \"ü\""), "{text}");
        save(&f, map(json!({"c": 3})), true).unwrap();
        assert_eq!(load(&f).unwrap(), map(json!({"c": 3})));
        let big = json!({"big": "x".repeat(MAX_CHARS)});
        assert!(save(&f, map(big), false).is_err());
        assert_eq!(load(&f).unwrap(), map(json!({"c": 3})));
        std::fs::write(&f, "[1]").unwrap();
        assert_eq!(load(&f), None);
        // Nothing left behind beside it.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_threads_lose_nothing() {
        let dir = std::env::temp_dir().join(format!("cvs-{}", uuid::Uuid::new_v4().simple()));
        let f = dir.join("prefs.json");
        std::thread::scope(|s| {
            for i in 0..12 {
                let f = &f;
                s.spawn(move || save(f, map(json!({format!("k{i}"): i})), false).unwrap());
            }
        });
        assert_eq!(load(&f).unwrap().len(), 12);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
