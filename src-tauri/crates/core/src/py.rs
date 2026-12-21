//! Python's idea of a few things, over JSON values.
//!
//! The tracker's rules were written in Python and its files are still read by
//! Python (the MCP server) while the move to Rust is under way, so "empty",
//! "equal" and "as text" have to mean the same on both sides.

use serde_json::Value;

/// Python truthiness: null, false, 0, "" and empty lists and objects are not.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `str(v or "")`: the value as text, nothing for anything empty.
pub fn text(v: Option<&Value>) -> String {
    match v {
        Some(v) if truthy(v) => to_str(v),
        _ => String::new(),
    }
}

/// `str(v)`.
pub fn to_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => n.as_f64().map_or_else(|| n.to_string(), float),
        },
        other => other.to_string(),
    }
}

/// `repr(x)`: like Rust's shortest form, but with an exponent from 1e16 up and
/// below 1e-4, written `1e+16` and `1e-05`.
pub fn float(x: f64) -> String {
    let a = x.abs();
    if a != 0.0 && !(1e-4..1e16).contains(&a) {
        let s = format!("{x:e}");
        let (m, e) = s.split_once('e').expect("exponent form");
        let (sign, e) = match e.strip_prefix('-') {
            Some(e) => ('-', e),
            None => ('+', e),
        };
        return format!("{m}e{sign}{e:0>2}");
    }
    format!("{x:?}")
}

/// `s.strip()`. Python also counts the four separator controls as space.
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `str(v or "").strip()[:n]`, counted in characters.
pub fn cut(v: Option<&Value>, n: usize) -> String {
    head(strip(&text(v)), n).to_string()
}

/// `s[:n]`, counted in characters.
pub fn head(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// `a == b`, where 7 and 7.0 are the same number.
pub fn eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, p)| y.get(k).is_some_and(|q| eq(p, q)))
        }
        _ => a == b,
    }
}

/// `round(x)`: halves go to the even neighbour.
pub fn round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_and_equal_as_python_has_them() {
        for v in [
            json!(null),
            json!(0),
            json!(""),
            json!([]),
            json!({}),
            json!(false),
        ] {
            assert!(!truthy(&v), "{v}");
        }
        assert!(eq(&json!({"a": [1, 2.0]}), &json!({"a": [1.0, 2]})));
        assert!(!eq(&json!("1"), &json!(1)));
        assert_eq!((round(0.5), round(1.5), round(2.5)), (0, 2, 2));
        assert_eq!(
            [1e16, 1e-5, 0.0001, 7.0, 1.5e300, 123456789.25].map(float),
            [
                "1e+16",
                "1e-05",
                "0.0001",
                "7.0",
                "1.5e+300",
                "123456789.25"
            ]
        );
        assert_eq!(head("héllo", 2), "hé");
        assert_eq!(cut(Some(&json!("  été  ")), 2), "ét");
    }
}
