//! Python's idea of a few things, over JSON values.
//!
//! The tracker's rules were written in Python, and so were the files people
//! have, so "empty", "equal" and "as text" keep meaning what they did there.

use serde_json::Value;
use unicode_general_category::{get_general_category, GeneralCategory};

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

/// `s.splitlines()`: at every kind of line break Python knows.
pub fn lines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let end = rest.find(|c| {
            matches!(
                c,
                '\n' | '\r' | '\x0b' | '\x0c' | '\x1c'
                    ..='\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}'
            )
        });
        let Some(end) = end else {
            out.push(rest);
            break;
        };
        out.push(&rest[..end]);
        let brk = if rest[end..].starts_with("\r\n") {
            2
        } else {
            rest[end..].chars().next().map_or(0, char::len_utf8)
        };
        rest = &rest[end + brk..];
    }
    out
}

/// `s.capitalize()`.
pub fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
        None => String::new(),
    }
}

/// `s.title()`: a capital after anything that is not a letter.
pub fn title(s: &str) -> String {
    let title_case = |c| get_general_category(c) == GeneralCategory::TitlecaseLetter;
    let cased = |c: char| c.is_uppercase() || c.is_lowercase() || title_case(c);
    let mut out = String::new();
    let mut in_word = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // The Greek s that ends a word.
            'Σ' if in_word && !chars.peek().is_some_and(|n| cased(*n)) => out.push('ς'),
            c if in_word => out.extend(c.to_lowercase()),
            // Letters that are two, and Georgian, whose capitals are for
            // whole words.
            'Ǆ'..='ǆ' => out.push('ǅ'),
            'Ǉ'..='ǉ' => out.push('ǈ'),
            'Ǌ'..='ǌ' => out.push('ǋ'),
            'Ǳ'..='ǳ' => out.push('ǲ'),
            'ა'..='ჿ' => out.push(c),
            c => {
                let mut up = c.to_uppercase();
                out.extend(up.next());
                out.extend(up.flat_map(char::to_lowercase));
            }
        }
        in_word = cased(c);
    }
    out
}

/// `s.split()`.
pub fn words(s: &str) -> Vec<&str> {
    s.split(is_space).filter(|w| !w.is_empty()).collect()
}

/// `json.dumps(v, separators=(",", ":"))`, the keys in order when `sorted`.
/// Everything that is not ASCII is escaped, which a fingerprint depends on.
pub fn json(v: &Value, sorted: bool) -> String {
    let mut out = String::new();
    put_json(&mut out, v, sorted);
    out
}

fn put_json(out: &mut String, v: &Value, sorted: bool) {
    let mut sep = "";
    match v {
        Value::String(s) => put_text(out, s),
        Value::Number(n) if n.is_f64() => out.push_str(&float(n.as_f64().unwrap_or_default())),
        Value::Array(a) => {
            out.push('[');
            for x in a {
                out.push_str(std::mem::replace(&mut sep, ","));
                put_json(out, x, sorted);
            }
            out.push(']');
        }
        Value::Object(o) => {
            let mut all: Vec<_> = o.iter().collect();
            if sorted {
                all.sort_by_key(|(k, _)| *k);
            }
            out.push('{');
            for (k, x) in all {
                out.push_str(std::mem::replace(&mut sep, ","));
                put_text(out, k);
                out.push(':');
                put_json(out, x, sorted);
            }
            out.push('}');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn put_text(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                for u in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
        }
    }
    out.push('"');
}

/// `str(v or "").strip()[:n]`, counted in characters.
pub fn cut(v: Option<&Value>, n: usize) -> String {
    head(strip(&text(v)), n).to_string()
}

/// `s[:n]`, counted in characters.
pub fn head(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// `a == b`, where 7 and 7.0 are the same number, and so are 1 and true.
pub fn eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64() == y.as_f64(),
        (Value::Bool(b), Value::Number(n)) | (Value::Number(n), Value::Bool(b)) => {
            n.as_f64() == Some(f64::from(u8::from(*b)))
        }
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
        assert!(eq(&json!(true), &json!(1)) && !eq(&json!(true), &json!(2)));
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
        assert_eq!(lines("a\r\n\nb\rc\u{2028}d\n"), ["a", "", "b", "c", "d"]);
        assert_eq!(
            json(&json!({"b": [1, 2.0, null], "a": "é👍\"\\\n\x7f"}), true),
            r#"{"a":"\u00e9\ud83d\udc4d\"\\\n\u007f","b":[1,2.0,null]}"#
        );
        assert_eq!(capitalize("éTÉ d'A"), "Été d'a");
        assert_eq!(
            title("work_experience d'été ßa 3rd ΟΔΟΣ ǆ").replace('_', " "),
            "Work Experience D'Été Ssa 3Rd Οδος ǅ"
        );
        assert_eq!(words(" a\u{a0}b\n c "), ["a", "b", "c"]);
        assert_eq!(head("héllo", 2), "hé");
        assert_eq!(cut(Some(&json!("  été  ")), 2), "ét");
    }
}
