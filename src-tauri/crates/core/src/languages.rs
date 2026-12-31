//! Which languages a CV can be in, and what language a text is written in.
//! The rest of server/languages.py is about translating a CV and stays there.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};
use unicode_general_category::{get_general_category, GeneralCategory};

/// A language's code, RenderCV's name for it, its own, and the English one.
const LANGS: [(&str, &str, &str, &str); 22] = [
    ("en", "english", "English", "English"),
    ("fr", "french", "Français", "French"),
    ("de", "german", "Deutsch", "German"),
    ("es", "spanish", "Español", "Spanish"),
    ("it", "italian", "Italiano", "Italian"),
    ("pt", "portuguese", "Português", "Portuguese"),
    ("nl", "dutch", "Nederlands", "Dutch"),
    ("da", "danish", "Dansk", "Danish"),
    (
        "nb",
        "norwegian_bokmål",
        "Norsk bokmål",
        "Norwegian (Bokmål)",
    ),
    (
        "nn",
        "norwegian_nynorsk",
        "Norsk nynorsk",
        "Norwegian (Nynorsk)",
    ),
    ("hu", "hungarian", "Magyar", "Hungarian"),
    ("tr", "turkish", "Türkçe", "Turkish"),
    ("ru", "russian", "Русский", "Russian"),
    ("id", "indonesian", "Bahasa Indonesia", "Indonesian"),
    ("vi", "vietnamese", "Tiếng Việt", "Vietnamese"),
    ("hi", "hindi", "हिन्दी", "Hindi"),
    ("ar", "arabic", "العربية", "Arabic"),
    ("he", "hebrew", "עברית", "Hebrew"),
    ("fa", "persian", "فارسی", "Persian"),
    ("ja", "japanese", "日本語", "Japanese"),
    ("ko", "korean", "한국어", "Korean"),
    ("zh", "mandarin_chinese", "中文", "Chinese"),
];

pub fn catalogue() -> Vec<Value> {
    // French CVs say "aujourd'hui"; RenderCV's "présent" reads as translated.
    let present = |code| (code == "fr").then_some("aujourd'hui");
    LANGS
        .iter()
        .map(|(code, name, native, english)| {
            json!({"code": code, "name": name, "native": native, "english": english,
                   "present": present(*code)})
        })
        .collect()
}

/// What a language is called in English, by its code; None for one a CV
/// cannot be printed in.
pub fn english(code: &str) -> Option<&'static str> {
    LANGS.iter().find(|l| l.0 == code).map(|l| l.3)
}

/// A name of RenderCV's, or a code, as a code. An unknown one is English, as
/// it is to RenderCV.
pub fn code_of(language: &str) -> &'static str {
    let said = crate::py::strip(language).to_lowercase();
    let known = |by: fn(&(&'static str, &'static str, &str, &str)) -> &'static str| {
        LANGS.iter().find(|l| by(l) == said).map(|l| l.0)
    };
    known(|l| l.0).or_else(|| known(|l| l.1)).unwrap_or("en")
}

/// A CV's language, read off its text: the list of documents must not parse
/// every one of them to say it.
pub fn of_file(text: &str) -> &'static str {
    static LOCALE: LazyLock<Regex> = LazyLock::new(|| {
        let p = r"(?m)^locale:[ \t]*\n((?:[ \t]+.*\n?|[ \t]*\n)*)";
        Regex::new(p).expect("a pattern")
    });
    static LANGUAGE: LazyLock<Regex> = LazyLock::new(|| {
        let p = r#"(?m)^[ \t]+language:[ \t]*['"]?([^'"\n#]+?)['"]?[ \t]*(?:#.*)?$"#;
        Regex::new(p).expect("a pattern")
    });
    let said = LOCALE.captures(text);
    let said = said.and_then(|m| LANGUAGE.captures(m.get(1)?.as_str()));
    said.map_or("en", |m| code_of(m.get(1).map_or("", |l| l.as_str())))
}

const WORDS: [(&str, &str); 7] = [
    (
        "en",
        "the and of to in for with you we our are is will on as be your this that an at or have",
    ),
    (
        "fr",
        "le la les des et de du en pour un une vous nous notre est sont dans avec sur au aux votre ce qui",
    ),
    (
        "de",
        "der die das und zu den mit für ist sie wir ein eine von auf im dem des nicht unser ihre als",
    ),
    (
        "es",
        "el la los las de y en para con un una que por del es su nuestro somos se al como tu",
    ),
    (
        "it",
        "il la le di e che per con un una del della sono nel si è al dei gli nostro come tua",
    ),
    (
        "pt",
        "o a os as de e do da em para com um uma que por no na é seu nossa você como ao",
    ),
    (
        "nl",
        "de het een en van in op voor met is zijn wij je jouw ons naar bij als dat die",
    ),
];

/// The language, or None when there is too little of it to say.
pub fn detect(text: &str) -> Option<&'static str> {
    let text = text.to_lowercase();
    // Runs of letters: Python's `[^\W\d_]+`.
    let letter = |c: char| {
        crate::place::is_alnum(c) && get_general_category(c) != GeneralCategory::DecimalNumber
    };
    let words: Vec<&str> = text
        .split(|c| !letter(c))
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() < 12 {
        return None;
    }
    let mut scores = WORDS.map(|(code, list)| {
        let list: Vec<&str> = list.split(' ').collect();
        (words.iter().filter(|w| list.contains(w)).count(), code)
    });
    // The first of equals, as they are listed.
    scores.sort_by_key(|s| std::cmp::Reverse(s.0));
    let [(best, code), (next, _), ..] = scores;
    // A clear winner only: a bilingual posting or a list of technologies is
    // better left for the user to say.
    (best >= 4 && best as f64 >= next as f64 * 1.4).then_some(code)
}
