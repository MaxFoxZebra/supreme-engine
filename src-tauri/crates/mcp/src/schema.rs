//! The arguments a tool was called with, checked against its input schema.
//!
//! Models get small things wrong that are plain to put right: a list sent as
//! the JSON text of one, a number in quotes. Those are taken as meant. What
//! is left is refused in words that say which argument, so that the next try
//! can be the right one.

use serde_json::{Map, Number, Value};

/// The arguments with the defaults filled in, or everything wrong with them.
pub fn check(schema: &Value, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut wrong = Vec::new();
    let out = object(schema, schema, given, "", &mut wrong);
    if wrong.is_empty() {
        Ok(out)
    } else {
        Err(wrong.join(" "))
    }
}

fn object(
    root: &Value,
    schema: &Value,
    given: &Map<String, Value>,
    at: &str,
    wrong: &mut Vec<String>,
) -> Map<String, Value> {
    let name = |k: &str| match at {
        "" => k.to_string(),
        at => format!("{at}.{k}"),
    };
    let none = Map::new();
    let props = schema["properties"].as_object().unwrap_or(&none);
    let mut out = Map::new();
    for (k, s) in props {
        match given.get(k) {
            Some(v) => {
                out.insert(k.clone(), value(root, s, v, &name(k), wrong));
            }
            None => {
                let needed = schema["required"].as_array();
                if needed.is_some_and(|all| all.iter().any(|r| r == k)) {
                    wrong.push(format!("{} is required.", name(k)));
                } else if let Some(d) = s.get("default") {
                    out.insert(k.clone(), d.clone());
                }
            }
        }
    }
    // Keys the schema does not list are kept where it says it takes any, as
    // an application's extra details do. Elsewhere they are refused: a filter
    // that is dropped answers a question nobody asked.
    match &schema["additionalProperties"] {
        Value::Bool(true) => {
            let more = given.iter().filter(|(k, _)| !props.contains_key(*k));
            out.extend(more.map(|(k, v)| (k.clone(), v.clone())));
        }
        of @ Value::Object(_) => {
            for (k, v) in given.iter().filter(|(k, _)| !props.contains_key(*k)) {
                out.insert(k.clone(), value(root, of, v, &name(k), wrong));
            }
        }
        _ if props.is_empty() && !at.is_empty() => out = given.clone(),
        _ => {
            let takes: Vec<&str> = props.keys().map(String::as_str).collect();
            let takes = match takes.is_empty() {
                true => "It takes no arguments".into(),
                false => format!("It takes: {}", takes.join(", ")),
            };
            for k in given.keys().filter(|k| !props.contains_key(*k)) {
                wrong.push(format!("There is no {} here. {takes}.", name(k)));
            }
        }
    }
    out
}

fn value(root: &Value, schema: &Value, v: &Value, at: &str, wrong: &mut Vec<String>) -> Value {
    if let Some(name) = schema["$ref"].as_str() {
        let of = name.trim_start_matches('#');
        return match root.pointer(of) {
            Some(schema) => value(root, schema, v, at, wrong),
            None => v.clone(),
        };
    }
    if let Some(any) = schema["anyOf"].as_array() {
        let mut first = Vec::new();
        // As it is before as it may have been meant: "5" is text where text
        // is one of the kinds.
        for same in [true, false] {
            for s in any {
                if same && !is(root, s, v) {
                    continue;
                }
                let mut tried = Vec::new();
                let got = value(root, s, v, at, &mut tried);
                if tried.is_empty() {
                    return got;
                }
                if first.is_empty() {
                    first = tried;
                }
            }
        }
        wrong.extend(first);
        return v.clone();
    }
    let kind = schema["type"].as_str().unwrap_or_default();
    // A list or an object sent as the text of one.
    let parsed = match (kind, v) {
        ("array" | "object", Value::String(text)) => serde_json::from_str(text).ok(),
        _ => None,
    };
    let v = parsed.as_ref().unwrap_or(v);
    let got = match (kind, v) {
        ("string", Value::String(_)) | ("boolean", Value::Bool(_)) | ("null", Value::Null) => {
            Some(v.clone())
        }
        ("integer", _) => whole(v).map(Value::from),
        ("number", Value::Number(_)) => Some(v.clone()),
        ("number", Value::String(s)) => {
            let n = s.trim().parse().ok().and_then(Number::from_f64);
            n.map(Value::Number)
        }
        ("boolean", Value::String(s)) => match s.to_lowercase().as_str() {
            "true" => Some(true.into()),
            "false" => Some(false.into()),
            _ => None,
        },
        ("array", Value::Array(all)) => Some(
            (0..)
                .zip(all)
                .map(|(i, v)| value(root, &schema["items"], v, &format!("{at}[{i}]"), wrong))
                .collect(),
        ),
        ("object", Value::Object(o)) => Some(object(root, schema, o, at, wrong).into()),
        ("", _) => Some(v.clone()),
        _ => None,
    };
    let Some(got) = got else {
        let kind = match kind {
            "string" => "text",
            "integer" => "a whole number",
            "number" => "a number",
            "boolean" => "true or false",
            "array" => "a list",
            "object" => "an object",
            _ => "left out",
        };
        let such = schema["examples"][0].to_string();
        let such = match such.as_str() {
            "null" => String::new(),
            such => format!(", such as {such}"),
        };
        wrong.push(format!("{at} has to be {kind}{such}."));
        return v.clone();
    };
    if let Some(n) = got.as_f64() {
        let (low, high) = (schema["minimum"].as_f64(), schema["maximum"].as_f64());
        if low.is_some_and(|l| n < l) || high.is_some_and(|h| n > h) {
            let end = |v: &Value| v.to_string();
            let (low, high) = (end(&schema["minimum"]), end(&schema["maximum"]));
            wrong.push(format!("{at} has to be from {low} to {high}."));
        }
    }
    if let Some(of) = schema["enum"].as_array().filter(|of| !of.contains(&got)) {
        let of: Vec<String> = of.iter().map(Value::to_string).collect();
        wrong.push(format!("{at} has to be one of {}.", of.join(", ")));
    }
    got
}

/// Whether a value is of a schema's kind as it stands.
fn is(root: &Value, schema: &Value, v: &Value) -> bool {
    let schema = match schema["$ref"].as_str() {
        Some(name) => root.pointer(name.trim_start_matches('#')).unwrap_or(schema),
        None => schema,
    };
    match schema["type"].as_str() {
        Some("string") => v.is_string(),
        Some("integer") => v.is_i64() || v.is_u64(),
        Some("number") => v.is_number(),
        Some("boolean") => v.is_boolean(),
        Some("array") => v.is_array(),
        Some("object") => v.is_object(),
        Some("null") => v.is_null(),
        _ => true,
    }
}

fn whole(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn with(given: Value) -> Result<Value, String> {
        let schema = json!({
            "properties": {
                "name": {"type": "string"},
                "n": {"type": "integer", "default": 3, "minimum": 0, "maximum": 5},
                "ids": {"type": "array", "items": {"type": "string"}, "default": []},
                "more": {"anyOf": [{"$ref": "#/$defs/More"}, {"type": "null"}], "default": null},
            },
            "required": ["name"],
            "$defs": {"More": {
                "type": "object",
                "properties": {"why": {"type": "string"}},
                "required": ["why"],
            }},
        });
        check(&schema, given.as_object().unwrap()).map(Value::Object)
    }

    #[test]
    fn what_is_meant_is_taken() {
        assert_eq!(
            with(json!({"name": "a", "n": "4", "ids": "[\"x\"]"})),
            Ok(json!({"name": "a", "n": 4, "ids": ["x"], "more": null}))
        );
        assert_eq!(
            with(json!({"name": "a", "more": {"why": "b"}})).unwrap()["more"],
            json!({"why": "b"})
        );
    }

    #[test]
    fn what_is_wrong_is_named() {
        assert_eq!(with(json!({})), Err("name is required.".into()));
        let said = with(json!({"name": 1, "n": 9, "ids": [2], "more": {}})).unwrap_err();
        assert_eq!(
            said,
            "name has to be text. n has to be from 0 to 5. ids[0] has to be text. \
             more.why is required."
        );
        assert_eq!(
            with(json!({"name": "a", "company": "b", "more": {"why": "c", "how": "d"}})),
            Err("There is no more.how here. It takes: why. \
                 There is no company here. It takes: name, n, ids, more."
                .into())
        );
        let none = json!({"type": "object", "properties": {}});
        let said = check(&none, json!({"status": "x"}).as_object().unwrap());
        assert_eq!(
            said,
            Err("There is no status here. It takes no arguments.".into())
        );
    }
}
