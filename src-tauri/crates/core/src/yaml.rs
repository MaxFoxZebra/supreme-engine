//! The tracker's YAML, read and written the way ruamel.yaml does it.
//!
//! These files are the user's: edited by hand, synced between computers, and
//! written by it for years. So this follows ruamel's own rules (YAML 1.2 core
//! types, plus dates) rather than a crate's, and where it cannot be certain of
//! giving ruamel's answer it asks ruamel ([`ask_when_unsure`]) instead of
//! guessing.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use saphyr_parser::{Event, Parser, ScalarStyle};
use serde_json::{Map, Number, Value};
use unicode_general_category::{get_general_category, GeneralCategory as G};

/// Not read: why, and whether ruamel cannot read it either.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsure(pub String, pub bool);

fn unsure<T>(why: impl Into<String>) -> Result<T, Unsure> {
    Err(Unsure(why.into(), false))
}

/// What ruamel makes of a text: the value, or why it is not YAML. None when
/// it could not be asked.
pub type Second = Option<Result<Value, String>>;

type Ask = Box<dyn Fn(&str) -> Second + Send + Sync>;

static SECOND: OnceLock<Ask> = OnceLock::new();

/// Who to ask about a text this is not certain of. The first one given stays.
pub fn ask_when_unsure(ask: impl Fn(&str) -> Second + Send + Sync + 'static) {
    let _ = SECOND.set(Box::new(ask));
}

fn or_ask(text: &str, own: Result<Value, Unsure>) -> Result<Value, Unsure> {
    let Err(why) = own else { return own };
    match SECOND.get().and_then(|ask| ask(text)) {
        Some(Ok(value)) => Ok(value),
        Some(Err(why)) => Err(Unsure(why, true)),
        None => Err(why),
    }
}

const MAX_DEPTH: usize = 64;

/// One document as JSON values. Dates become ISO text.
pub fn load(text: &str) -> Result<Value, Unsure> {
    or_ask(text, read(text).map(|b| b.value))
}

/// A document to compare with another version of itself.
#[derive(Debug, Default)]
pub struct Doc {
    pub value: Value,
    /// The dates in it, and the quoted text that looks like one.
    dates: HashSet<String>,
    quoted: HashSet<String>,
}

/// One document, for comparing.
pub fn read_doc(text: &str) -> Result<Doc, Unsure> {
    match read(text) {
        Ok(b) if !b.seen.time => Ok(Doc {
            value: b.value,
            dates: b.seen.dates,
            quoted: b.seen.quoted,
        }),
        own => {
            let own = own.and_then(|_| unsure("a time, which Python writes its own way"));
            Ok(Doc {
                value: or_ask(text, own)?,
                ..Doc::default()
            })
        }
    }
}

impl Doc {
    /// Whether what is equal in both here is equal to Python in the header of
    /// a letter, where it has a date for `2026-09-12` and text for
    /// `'2026-09-12'`. In a CV it has the text for both.
    pub fn comparable(&self, other: &Doc) -> Result<(), Unsure> {
        let quoted = |s: &String| self.quoted.contains(s) || other.quoted.contains(s);
        if self.dates.iter().chain(&other.dates).any(quoted) {
            return unsure("a date and the same as text");
        }
        Ok(())
    }
}

#[derive(Default)]
struct Seen {
    dates: HashSet<String>,
    quoted: HashSet<String>,
    time: bool,
}

struct Loaded {
    value: Value,
    seen: Seen,
}

fn read(text: &str) -> Result<Loaded, Unsure> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    // Characters ruamel refuses, or counts as line ends where the parser
    // here does not.
    if let Some(c) = text.chars().find(|&c| {
        (c < ' ' && c != '\n' && c != '\t')
            || ('\x7f'..='\u{9f}').contains(&c)
            || matches!(
                c,
                '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
            )
    }) {
        return unsure(format!("character {:?}", c));
    }
    // A directive can ask for YAML 1.1, where `no` is false.
    if text.lines().any(|l| l.starts_with('%')) {
        return unsure("a directive");
    }
    let mut events = Vec::new();
    // Where text is kept as typed: in quotes and in blocks.
    let mut verbatim = Vec::new();
    for ev in Parser::new_from_str(&text) {
        match ev {
            Ok((e, span)) => {
                if matches!(&e, Event::Scalar(_, style, ..) if *style != ScalarStyle::Plain) {
                    verbatim.push(span.start.index()..span.end.index());
                }
                events.push(e);
            }
            Err(e) => return unsure(e.to_string()),
        }
    }
    // Anywhere else ruamel takes a tab for a mistake, and refuses the file.
    if text.contains('\t') {
        let chars: Vec<char> = text.chars().collect();
        let fine = |i: usize| {
            verbatim.iter().any(|v| {
                let block = matches!(chars.get(v.start), Some('|' | '>'));
                v.contains(&i) && !(block && !chars[v.start..i].contains(&'\n'))
            })
        };
        if (0..chars.len()).any(|i| chars[i] == '\t' && !fine(i)) {
            return unsure("a tab");
        }
    }
    let docs = events
        .iter()
        .filter(|e| matches!(e, Event::DocumentStart(_)))
        .count();
    if docs == 0 {
        return Ok(Loaded {
            value: Value::Null,
            seen: Seen::default(),
        });
    }
    if docs > 1 {
        return unsure("more than one document");
    }
    let start = events
        .iter()
        .position(|e| matches!(e, Event::DocumentStart(_)))
        .expect("counted above");
    let mut b = Builder {
        events: &events,
        at: start + 1,
        anchors: HashMap::new(),
        seen: Seen::default(),
    };
    let value = b.node(0)?;
    Ok(Loaded {
        value,
        seen: b.seen,
    })
}

struct Builder<'a> {
    events: &'a [Event<'a>],
    at: usize,
    anchors: HashMap<usize, Value>,
    seen: Seen,
}

impl Builder<'_> {
    fn next(&mut self) -> Result<&Event<'_>, Unsure> {
        let e = self.events.get(self.at);
        self.at += 1;
        e.ok_or_else(|| Unsure("the document ends early".into(), false))
    }

    fn node(&mut self, depth: usize) -> Result<Value, Unsure> {
        if depth > MAX_DEPTH {
            return unsure("nested too deep");
        }
        let (anchor, value) = match self.next()? {
            Event::Alias(id) => {
                let id = *id;
                return match self.anchors.get(&id) {
                    Some(v) => Ok(v.clone()),
                    None => unsure("an alias to nothing yet"),
                };
            }
            Event::Scalar(_, _, _, Some(_))
            | Event::SequenceStart(_, Some(_))
            | Event::MappingStart(_, Some(_)) => return unsure("a tag"),
            Event::Scalar(s, style, anchor, None) => {
                let (anchor, text) = (*anchor, s.to_string());
                let bare = *style == ScalarStyle::Plain;
                (anchor, self.scalar(text, bare)?)
            }
            Event::SequenceStart(anchor, None) => {
                let anchor = *anchor;
                let mut out = Vec::new();
                while !matches!(self.events.get(self.at), Some(Event::SequenceEnd)) {
                    out.push(self.node(depth + 1)?);
                }
                self.at += 1;
                (anchor, Value::Array(out))
            }
            Event::MappingStart(anchor, None) => {
                let anchor = *anchor;
                let mut out = Map::new();
                while !matches!(self.events.get(self.at), Some(Event::MappingEnd)) {
                    let key = self.key()?;
                    let v = self.node(depth + 1)?;
                    if out.insert(key, v).is_some() {
                        return unsure("the same key twice");
                    }
                }
                self.at += 1;
                (anchor, Value::Object(out))
            }
            _ => return unsure("an unexpected event"),
        };
        if anchor != 0 {
            self.anchors.insert(anchor, value.clone());
        }
        Ok(value)
    }

    fn scalar(&mut self, s: String, bare: bool) -> Result<Value, Unsure> {
        if !bare {
            if matches!(plain(&s), Ok((_, Kind::Date))) {
                self.seen.quoted.insert(s.clone());
            }
            return Ok(Value::String(s));
        }
        let (v, kind) = plain(&s)?;
        match kind {
            Kind::Date => {
                self.seen.dates.insert(s);
            }
            Kind::DateTime => self.seen.time = true,
            Kind::Text | Kind::Other => {}
        }
        Ok(v)
    }

    /// A key as text, as Python's `str()` has it.
    fn key(&mut self) -> Result<String, Unsure> {
        match self.next()? {
            Event::Scalar(s, style, 0, None) => {
                if *style != ScalarStyle::Plain {
                    return Ok(s.to_string());
                }
                let (v, kind) = plain(s)?;
                match (v, kind) {
                    (Value::String(s), Kind::Text | Kind::Date) => Ok(s),
                    (Value::Number(n), _) if n.is_i64() => Ok(n.to_string()),
                    (Value::Bool(true), _) => Ok("True".into()),
                    (Value::Bool(false), _) => Ok("False".into()),
                    (Value::Null, _) => Ok("None".into()),
                    _ => unsure("an unusual key"),
                }
            }
            _ => unsure("a key that is not plain text"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Date,
    DateTime,
    Other,
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// What an unquoted scalar is.
fn plain(s: &str) -> Result<(Value, Kind), Unsure> {
    match s {
        "" | "~" | "null" | "Null" | "NULL" => return Ok((Value::Null, Kind::Other)),
        "true" | "True" | "TRUE" => return Ok((Value::Bool(true), Kind::Other)),
        "false" | "False" | "FALSE" => return Ok((Value::Bool(false), Kind::Other)),
        "<<" | "=" => return unsure("a merge or value key"),
        _ => {}
    }
    let first = s.as_bytes()[0];
    if !(first.is_ascii_digit() || matches!(first, b'+' | b'-' | b'.')) {
        return Ok((Value::String(s.into()), Kind::Text));
    }
    if is_float(s) {
        let clean = s.replace('_', "");
        return match clean.parse::<f64>().ok().and_then(Number::from_f64) {
            Some(n) => Ok((Value::Number(n), Kind::Other)),
            None => unsure("a number JSON cannot hold"),
        };
    }
    if is_int(s) {
        return match int(s) {
            Some(n) => Ok((Value::Number(n.into()), Kind::Other)),
            None => unsure("a very large number"),
        };
    }
    timestamp(s)
}

fn unsigned(s: &str) -> &str {
    s.strip_prefix(['+', '-']).unwrap_or(s)
}

fn is_float(s: &str) -> bool {
    let u = unsigned(s);
    if matches!(u, ".inf" | ".Inf" | ".INF") || matches!(s, ".nan" | ".NaN" | ".NAN") {
        return true;
    }
    let (mantissa, exp) = match u.find(['e', 'E']) {
        Some(i) => (&u[..i], Some(&u[i + 1..])),
        None => (u, None),
    };
    let run = |s: &str| s.bytes().all(|b| b.is_ascii_digit() || b == b'_');
    let exp_ok = exp.is_none_or(|e| digits(unsigned(e)));
    match mantissa.split_once('.') {
        // `.5e3` needs a sign in its exponent; `1.5e3` does not.
        Some(("", frac)) => {
            !frac.is_empty() && run(frac) && exp_ok && exp.is_none_or(|e| e.starts_with(['+', '-']))
        }
        Some((whole, frac)) => {
            whole.as_bytes()[0].is_ascii_digit() && run(whole) && run(frac) && exp_ok
        }
        None => {
            exp.is_some()
                && mantissa.bytes().next().is_some_and(|b| b.is_ascii_digit())
                && run(mantissa)
                && exp_ok
        }
    }
}

fn is_int(s: &str) -> bool {
    let u = unsigned(s);
    let all = |t: &str, f: fn(u8) -> bool| !t.is_empty() && t.bytes().all(|b| b == b'_' || f(b));
    all(u, |b| b.is_ascii_digit())
        || u.strip_prefix("0b")
            .is_some_and(|t| all(t, |b| b == b'0' || b == b'1'))
        || u.strip_prefix("0o")
            .is_some_and(|t| all(t, |b| (b'0'..=b'7').contains(&b)))
        || u.strip_prefix("0x")
            .is_some_and(|t| all(t, |b| b.is_ascii_hexdigit()))
}

fn int(s: &str) -> Option<i64> {
    let clean = s.replace('_', "");
    let u = unsigned(&clean);
    let (body, base) = if let Some(t) = u.strip_prefix("0b") {
        (t, 2)
    } else if let Some(t) = u.strip_prefix("0o") {
        (t, 8)
    } else if let Some(t) = u.strip_prefix("0x") {
        (t, 16)
    } else {
        (u, 10)
    };
    let n = i64::from_str_radix(body, base).ok()?;
    Some(if clean.starts_with('-') { -n } else { n })
}

/// A date (`2026-09-12`), a date and time, or, being neither, text.
fn timestamp(s: &str) -> Result<(Value, Kind), Unsure> {
    let txt = || Ok((Value::String(s.into()), Kind::Text));
    let mut parts = s.splitn(3, '-');
    let (Some(y), Some(m), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return txt();
    };
    if y.len() != 4 || !digits(y) || !digits(m) || m.len() > 2 {
        return txt();
    }
    let dlen = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if dlen == 0 || dlen > 2 {
        return txt();
    }
    let (d, tail) = rest.split_at(dlen);
    if tail.is_empty() {
        if m.len() != 2 || d.len() != 2 {
            return txt();
        }
        return match format!("{y}-{m}-{d}").parse::<jiff::civil::Date>() {
            Ok(_) if y != "0000" => Ok((Value::String(s.into()), Kind::Date)),
            _ => unsure("a date that does not exist"),
        };
    }
    // The separator, then h:mm:ss.
    let time = match tail.as_bytes()[0] {
        b'T' | b't' => &tail[1..],
        b' ' | b'\t' => tail.trim_start_matches([' ', '\t']),
        _ => return txt(),
    };
    let hlen = time.bytes().take_while(|b| b.is_ascii_digit()).count();
    let t = time.as_bytes();
    let shape = (1..=2).contains(&hlen)
        && t.len() >= hlen + 6
        && t[hlen] == b':'
        && t[hlen + 3] == b':'
        && [1, 2, 4, 5].iter().all(|i| t[hlen + i].is_ascii_digit());
    if !shape {
        return txt();
    }
    if t.len() > hlen + 6 {
        // Fractions and time zones: rare, and full of corners.
        return unsure("a time with a fraction or a zone");
    }
    let iso = format!("{y}-{m:0>2}-{d:0>2}T{:0>2}{}", &time[..hlen], &time[hlen..]);
    match iso.parse::<jiff::civil::DateTime>() {
        // Second 60 is not a time to Python.
        Ok(_) if y != "0000" && !iso.ends_with(":60") => Ok((Value::String(iso), Kind::DateTime)),
        _ => unsure("a time that does not exist"),
    }
}

// --- writing -----------------------------------------------------------------

/// Python's `str.isprintable`, for one character.
fn printable(c: char) -> bool {
    c == ' '
        || !matches!(
            get_general_category(c),
            G::Control
                | G::Format
                | G::Surrogate
                | G::PrivateUse
                | G::Unassigned
                | G::LineSeparator
                | G::ParagraphSeparator
                | G::SpaceSeparator
        )
}

/// A mapping as a document: two spaces a level, lists set in under their key,
/// text with line breaks as a block.
pub fn dump(map: &Map<String, Value>) -> String {
    let mut out = String::new();
    write_map(&mut out, map, 0, false);
    // A block that keeps its last blank lines runs to the end of the file, so
    // the end is marked.
    if ends_open(map.values().next_back()) {
        out.push_str("...\n");
    }
    out
}

fn ends_open(last: Option<&Value>) -> bool {
    match last {
        Some(Value::String(s)) => (s == "\n" || s.ends_with("\n\n")) && is_block(s),
        Some(Value::Object(m)) => ends_open(m.values().next_back()),
        Some(Value::Array(a)) => ends_open(a.last()),
        _ => false,
    }
}

/// Whether text is written as an indented block rather than one quoted line.
fn is_block(s: &str) -> bool {
    s.contains('\n') && s.chars().all(|c| c == '\n' || c == '\t' || printable(c))
}

fn pad(out: &mut String, n: usize) {
    out.extend(std::iter::repeat_n(' ', n));
}

fn write_map(out: &mut String, map: &Map<String, Value>, indent: usize, mut inline: bool) {
    for (k, v) in map {
        if !std::mem::take(&mut inline) {
            pad(out, indent);
        }
        if k.contains('\n') {
            quoted(out, k);
        } else {
            scalar(out, k);
        }
        out.push(':');
        write_value(out, v, indent);
    }
}

/// A value after `key:` or `-`, with its line end. `indent` is where the key
/// or the dash's contents start.
fn write_value(out: &mut String, v: &Value, indent: usize) {
    match v {
        Value::Null => out.push('\n'),
        Value::Bool(b) => out.push_str(if *b { " true\n" } else { " false\n" }),
        Value::Number(_) => {
            out.push(' ');
            out.push_str(&crate::py::to_str(v));
            out.push('\n');
        }
        Value::String(s) if is_block(s) => literal(out, s, indent + 2),
        Value::String(s) => {
            out.push(' ');
            scalar(out, s);
            out.push('\n');
        }
        Value::Object(m) if m.is_empty() => out.push_str(" {}\n"),
        Value::Array(a) if a.is_empty() => out.push_str(" []\n"),
        Value::Object(m) => {
            out.push('\n');
            write_map(out, m, indent + 2, false);
        }
        Value::Array(a) => {
            out.push('\n');
            write_list(out, a, indent + 2, false);
        }
    }
}

/// `indent` is where the dashes go.
fn write_list(out: &mut String, list: &[Value], indent: usize, mut inline: bool) {
    for item in list {
        if !std::mem::take(&mut inline) {
            pad(out, indent);
        }
        out.push('-');
        match item {
            Value::Object(m) if !m.is_empty() => {
                out.push(' ');
                write_map(out, m, indent + 2, true);
            }
            Value::Array(a) if !a.is_empty() => {
                pad(out, 3);
                write_list(out, a, indent + 4, true);
            }
            Value::Null => out.push_str(" \n"),
            other => write_value(out, other, indent),
        }
    }
}

fn literal(out: &mut String, s: &str, indent: usize) {
    out.push_str(" |");
    if s.starts_with([' ', '\n']) {
        out.push('2');
    }
    if !s.ends_with('\n') {
        out.push('-');
    } else if s == "\n" || s.ends_with("\n\n") {
        out.push('+');
    }
    out.push('\n');
    let body = s.strip_suffix('\n').unwrap_or(s);
    for line in body.split('\n') {
        if !line.is_empty() {
            pad(out, indent);
            out.push_str(line);
        }
        out.push('\n');
    }
}

fn scalar(out: &mut String, s: &str) {
    if plain_ok(s) && matches!(plain(s), Ok((_, Kind::Text))) {
        out.push_str(s);
    } else if single_ok(s) {
        out.push('\'');
        out.push_str(s);
        out.push('\'');
    } else {
        quoted(out, s);
    }
}

/// Characters that may be written as they are (outside double quotes).
fn yaml_printable(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{a0}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
        && !matches!(c, '\u{feff}' | '\u{2028}' | '\u{2029}')
}

fn plain_ok(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    let Some(&first) = chars.first() else {
        return false;
    };
    let space_after = |i: usize| chars.get(i + 1).is_none_or(|c| *c == ' ');
    if s.starts_with("---")
        || s.starts_with("...")
        || first == ' '
        || s.ends_with(' ')
        || "#,[]{}&*!|>'\"%@`".contains(first)
        || ("?:-".contains(first) && space_after(0))
    {
        return false;
    }
    chars.iter().enumerate().all(|(i, &c)| {
        yaml_printable(c)
            && !(c == ':' && space_after(i))
            && !(c == '#' && i > 0 && chars[i - 1] == ' ')
    })
}

/// ruamel writes text holding an apostrophe in double quotes rather than
/// doubling it.
fn single_ok(s: &str) -> bool {
    !s.contains('\'') && s.chars().all(yaml_printable)
}

fn quoted(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            '\x1b' => out.push_str("\\e"),
            '\u{85}' => out.push_str("\\N"),
            '\u{2028}' => out.push_str("\\L"),
            '\u{2029}' => out.push_str("\\P"),
            c if yaml_printable(c) => out.push(c),
            c if (c as u32) <= 0xff => out.push_str(&format!("\\x{:02X}", c as u32)),
            c if (c as u32) <= 0xffff => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push_str(&format!("\\U{:08X}", c as u32)),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(s: &str) -> Value {
        load(&format!("v: {s}\n")).unwrap()["v"].clone()
    }

    #[test]
    fn unquoted_values_are_what_ruamel_says() {
        for (s, v) in [
            ("yes", json!("yes")),
            ("no", json!("no")),
            ("True", json!(true)),
            ("~", json!(null)),
            ("", json!(null)),
            ("010", json!(10)),
            ("0o10", json!(8)),
            ("0x1F", json!(31)),
            ("1_000", json!(1000)),
            ("-3", json!(-3)),
            ("1.50", json!(1.5)),
            ("1e3", json!(1000.0)),
            ("+33 6 12", json!("+33 6 12")),
            ("1.2.3", json!("1.2.3")),
            ("10:30", json!("10:30")),
            ("2026-09-12", json!("2026-09-12")),
            ("2026-9-2 8:05:00", json!("2026-09-02T08:05:00")),
            ("2026-9-2", json!("2026-9-2")),
            ("2026-09-12T10:00", json!("2026-09-12T10:00")),
        ] {
            assert_eq!(one(s), v, "{s}");
        }
    }

    #[test]
    fn what_it_cannot_be_sure_of_it_says() {
        for s in [
            "a: 1\na: 2\n",
            "a: !!str 1\n",
            "a: [unclosed\n",
            "a: 2026-02-30\n",
            "a: 2026-09-12T10:00:00Z\n",
            "a: 1\n---\nb: 2\n",
            "%YAML 1.1\n---\na: no\n",
            "a: .nan\n",
            "a: 99999999999999999999\n",
            "\ta: 1\n",
        ] {
            assert!(load(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        let v = json!({
            "date": "2026-09-12", "num": "42", "bool": "true", "yes": "yes", "empty": "",
            "colon": "a: b", "hash": "a # b", "quote": "it's", "both": "it's \"so\"",
            "dash": "- x", "nbsp": "a\u{a0}b", "emoji": "ok 👍", "sep": "a\u{2028}b",
            "block": "one\n  two\n\nthree", "lead": "  one\ntwo\n", "tail": "one\n\n\n",
            "nl": "\n", "blank": "\n\n a\n", "tab": "a\tb\nc", "n": 7.0, "neg": -3, "t": true, "z": null,
            "list": ["a", "x\ny", 3, [], {}, {"k": "v", "l": ["w"]}],
            "map": {"a": {"b": "c\nd\n"}}, "2026-01-01": "k", "": "nokey",
        });
        let text = dump(v.as_object().unwrap());
        assert_eq!(load(&text).unwrap(), v, "{text}");
    }
}
