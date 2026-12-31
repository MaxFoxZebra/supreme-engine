//! Text as the tools say it.

use serde_json::Value;
use unicode_general_category::{get_general_category, GeneralCategory as G};

/// Why a tool did not do what was asked, in words for the model; or, first,
/// what the user has to be asked.
#[derive(Debug)]
pub enum Fail {
    Said(String),
    Ask(Box<Question>),
}

impl Fail {
    /// The reason; empty when it was only a question.
    pub fn why(self) -> String {
        match self {
            Fail::Said(why) => why,
            Fail::Ask(_) => String::new(),
        }
    }
}

/// A form for the user to fill in, in the client.
#[derive(Debug)]
pub struct Question {
    pub key: &'static str,
    pub message: String,
    pub schema: Value,
}

pub type Done<T> = Result<T, Fail>;

impl<E: std::fmt::Display> From<E> for Fail {
    fn from(e: E) -> Self {
        Fail::Said(e.to_string())
    }
}

pub fn no<T>(why: impl Into<String>) -> Done<T> {
    Err(Fail::Said(why.into()))
}

/// Text of a CV or a posting, as it may be put in front of a model: one short
/// line of plain text. It can come from an imported PDF or a web page.
pub fn one_line(text: &str, n: usize) -> String {
    let shown = |c: char| {
        !matches!(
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
    };
    let text: String = text
        .chars()
        .map(|c| if shown(c) { c } else { ' ' })
        .collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= n {
        return text;
    }
    text.chars().take(n - 1).chain(['…']).collect()
}

/// A field of a record as one line; empty when there is none.
pub fn line(v: &Value, n: usize) -> String {
    match v {
        Value::String(s) => one_line(s, n),
        Value::Null => String::new(),
        v => one_line(&v.to_string(), n),
    }
}

/// Null rather than nothing, for a view.
pub fn or_null(s: String) -> Value {
    if s.is_empty() {
        Value::Null
    } else {
        s.into()
    }
}

/// A date and time as a person reads it: to the minute, with a space.
pub fn minute(at: &Value) -> String {
    let at = at.as_str().unwrap_or_default();
    at.chars().take(16).collect::<String>().replace('T', " ")
}

/// "s" for any number but one.
pub fn s(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_plain_and_short() {
        assert_eq!(one_line(" a\u{200b}b\n\tc\u{202e} d ", 80), "a b c d");
        assert_eq!(one_line("abcdef", 6), "abcdef");
        assert_eq!(one_line("abcdefg", 6), "abcde…");
    }
}
