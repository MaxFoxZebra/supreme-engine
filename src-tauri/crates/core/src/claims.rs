//! What a tailored CV or a letter says that the CVs it comes from do not: an
//! employer, a title, a date, a number. A model that tailors can make one up
//! and nothing else here would notice. It is said, never refused: the user
//! may well have just told it something new.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::documents;
use crate::languages;
use crate::provenance::{self, fields, Edits};
use crate::py;
use crate::tracker::Error;

type Set = BTreeSet<String>;

/// One thing a document says that its sources do not.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    /// "employer", "school", "title", "degree", "entry", "date" or "number".
    pub kind: &'static str,
    pub value: String,
    /// The entry it is in; empty where it is in none.
    pub entry: String,
}

/// What a document was compared with, and what it says that they do not.
#[derive(Default)]
pub struct Checked {
    pub from: String,
    pub claims: Vec<Claim>,
}

impl Checked {
    pub fn json(&self) -> Value {
        let all = self.claims.iter();
        let all = all.map(|c| json!({"kind": c.kind, "value": c.value, "entry": c.entry}));
        json!({"from": self.from, "claims": all.collect::<Vec<_>>()})
    }
}

/// Words, lower case, without the marks around them.
fn words(text: &str) -> Vec<String> {
    let split = text.split(|c: char| !(crate::place::is_alnum(c) || matches!(c, '+' | '#')));
    let some = split.filter(|w| !w.is_empty());
    some.map(str::to_lowercase).collect()
}

/// Every word of one is in the other.
fn within(text: &str, known: &Set) -> bool {
    words(text).iter().all(|w| known.contains(w))
}

/// How many a number is, as far as it can be read: "400,000", "400k" and
/// "0.4 million" are one number, and a percentage is not the same as a count.
fn numbers(text: &str) -> Vec<(String, String)> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:https?://|www\.)\S+|\S+@\S+|\b24/7\b").expect("a pattern")
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        let p = concat!(
            r"(?i)(\d{1,3}(?:[,.'’ \u{a0}\u{202f}]\d{3})+(?:[.,]\d{1,2})?|\d+(?:[.,]\d+)?)",
            r"(?:[ \u{a0}\u{202f}]?(%|percent\b|per cent\b|pour cent\b|por ciento\b|por cento\b|",
            r"prozent\b|per cento\b|k\b|m\b|bn\b|thousand\b|millions?\b|billions?\b|",
            r"milliers\b|milliards?\b|mille\b|mil\b|millones\b|milh[õo]es\b|",
            r"mio\b|millionen\b|milliarden?\b))?"
        );
        Regex::new(p).expect("a pattern")
    });
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}+").expect("a pattern"));
    const NAMED: [(&str, u32); 38] = [
        ("two", 2),
        ("three", 3),
        ("four", 4),
        ("five", 5),
        ("six", 6),
        ("seven", 7),
        ("eight", 8),
        ("nine", 9),
        ("ten", 10),
        ("eleven", 11),
        ("twelve", 12),
        ("fifteen", 15),
        ("twenty", 20),
        ("deux", 2),
        ("trois", 3),
        ("quatre", 4),
        ("cinq", 5),
        ("sept", 7),
        ("huit", 8),
        ("neuf", 9),
        ("dix", 10),
        ("onze", 11),
        ("douze", 12),
        ("quinze", 15),
        ("vingt", 20),
        ("dos", 2),
        ("tres", 3),
        ("cuatro", 4),
        ("cinco", 5),
        ("siete", 7),
        ("ocho", 8),
        ("nueve", 9),
        ("diez", 10),
        ("zwei", 2),
        ("drei", 3),
        ("vier", 4),
        ("acht", 8),
        ("zehn", 10),
    ];
    let text = LINK.replace_all(text, " ");
    let mut out = Vec::new();
    for m in NUMBER.captures_iter(&text) {
        let (all, digits) = (m.get(0).expect("it matched"), &m[1]);
        // Part of a name: S3, C++17, v2, 3D.
        let before = text[..all.start()].chars().next_back();
        if before.is_some_and(|c| c.is_alphabetic() || matches!(c, '+' | '#' | '_')) {
            continue;
        }
        let unit = m
            .get(2)
            .map_or(String::new(), |u| u.as_str().to_lowercase());
        let after = text[all.end()..].chars().next();
        if unit.is_empty() && after.is_some_and(|c| c.is_alphabetic() && c != 'x' && c != 'h') {
            continue;
        }
        // Threes of digits are thousands; anything else after a mark is the
        // part of one.
        let grouped = digits.split(|c: char| !c.is_ascii_digit()).skip(1);
        let grouped = grouped.clone().next().is_some_and(|g| g.len() == 3);
        let plain: String = match grouped {
            true => digits.chars().filter(char::is_ascii_digit).collect(),
            false => digits.replace(',', "."),
        };
        let Ok(n) = plain.parse::<f64>() else {
            continue;
        };
        let (times, mark) = match unit.as_str() {
            "" => (1.0, ""),
            "k" | "thousand" | "milliers" | "mille" | "mil" => (1e3, ""),
            "bn" => (1e9, ""),
            u if u.starts_with("milliard") || u.starts_with("billion") => (1e9, ""),
            u if u.starts_with('m') => (1e6, ""),
            _ => (1.0, "%"),
        };
        out.push((format!("{}{mark}", n * times), all.as_str().trim().into()));
    }
    for w in WORD.find_iter(&text) {
        let lower = w.as_str().to_lowercase();
        if let Some((_, n)) = NAMED.iter().find(|(name, _)| *name == lower) {
            out.push((n.to_string(), w.as_str().into()));
        }
    }
    out
}

/// Every text of a value, dates of entries aside.
fn texts<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(all) => all.iter().for_each(|v| texts(v, out)),
        Value::Object(o) => {
            let rest = o.iter().filter(|(k, _)| !DATES.contains(&k.as_str()));
            rest.for_each(|(_, v)| texts(v, out));
        }
        _ => {}
    }
}

const DATES: [&str; 3] = ["start_date", "end_date", "date"];

/// An entry of a CV, with the names it goes by.
struct Entry<'a> {
    name: String,
    /// What it is one of, and the field its title is in.
    kind: &'static str,
    titles: [(&'static str, &'static str); 2],
    of: &'a Value,
}

fn entries(cv: &Value) -> Vec<Entry<'_>> {
    const JOB: [(&str, &str); 2] = [("position", "title"), ("", "")];
    const SCHOOL: [(&str, &str); 2] = [("degree", "degree"), ("area", "degree")];
    let sections = fields(&cv["sections"]).values();
    let all = sections.filter_map(Value::as_array).flatten();
    all.filter_map(|of| {
        let named = |k: &str| {
            let name = py::text(of.get(k));
            (!name.trim().is_empty()).then_some(name)
        };
        let (name, kind, titles) = if let Some(name) = named("company") {
            (name, "employer", JOB)
        } else if let Some(name) = named("institution") {
            (name, "school", SCHOOL)
        } else {
            (named("name")?, "entry", [("", ""); 2])
        };
        Some(Entry {
            name,
            kind,
            titles,
            of,
        })
    })
    .collect()
}

/// A CV a claim may come from.
struct Source {
    cv: Value,
    lang: &'static str,
}

fn read(ws: &Path, rel: &str) -> Result<Option<Source>, Error> {
    // One that cannot be read says nothing, and rendering it is what tells
    // the user so.
    let Some(text) = documents::text(ws, rel)? else {
        return Ok(None);
    };
    Ok(documents::parse(&text).ok().map(|mut doc| Source {
        lang: languages::of_file(&text),
        cv: doc.value["cv"].take(),
    }))
}

/// The CVs a document comes from: what it was copied from, what that is a
/// translation of and its other languages, up to the base CV.
fn sources(ws: &Path, rel: &str) -> Result<Vec<String>, Error> {
    let edits = Edits::read(ws)?;
    let base = provenance::base_cv(ws)?
        .filter(|b| b.exists)
        .map(|b| b.path);
    if base.as_deref() == Some(rel) {
        return Ok(vec![]);
    }
    let up = |rel: &str| {
        let of = edits.about(rel)["translation"]["of"].as_str();
        [of, edits.base_of(rel)].map(|p| p.map(String::from))
    };
    let mut out: Vec<String> = Vec::new();
    let mut next: Vec<String> = up(rel).into_iter().flatten().collect();
    if next.is_empty() {
        next.extend(base.clone());
    }
    while let Some(one) = next.pop() {
        if one == rel || out.contains(&one) {
            continue;
        }
        next.extend(up(&one).into_iter().flatten());
        out.push(one);
    }
    // The same CV in the other languages says the same things.
    let of = |d: &Value| d["translation"]["of"].as_str().map(String::from);
    let more: Vec<String> = edits
        .documents()
        .filter(|(p, d)| *p != rel && of(d).is_some_and(|of| out.contains(&of)))
        .map(|(p, _)| p.clone())
        .filter(|p| !out.contains(p))
        .collect();
    out.extend(more);
    Ok(out)
}

/// The numbers a CV gives anywhere, and the years of its dates.
fn known_numbers(cv: &Value, out: &mut Set) {
    // Not those of the phone number and the like.
    let mut all = Vec::new();
    texts(&cv["headline"], &mut all);
    texts(&cv["sections"], &mut all);
    out.extend(all.iter().flat_map(|t| numbers(t)).map(|(n, _)| n));
    for e in entries(cv) {
        for k in DATES {
            let said = py::text(e.of.get(k));
            out.extend(said.get(..4).map(String::from));
        }
    }
}

/// Whether a date is one of those known: the same, or less exact.
fn dated(date: &str, known: &Set) -> bool {
    known
        .iter()
        .any(|k| k == date || k.starts_with(&format!("{date}-")))
}

/// What a tailored CV says that the CVs it comes from do not. None for the
/// base CV itself, and for one that comes from nothing.
pub fn of_cv(ws: &Path, rel: &str) -> Result<Option<Checked>, Error> {
    let from = sources(ws, rel)?;
    let mut known = Vec::new();
    for one in &from {
        known.extend(read(ws, one)?);
    }
    let (Some(first), Some(mine)) = (from.first(), read(ws, rel)?) else {
        return Ok(None);
    };
    if known.is_empty() {
        return Ok(None);
    }
    Ok(Some(Checked {
        from: first.clone(),
        claims: compare(&mine, &known),
    }))
}

fn compare(mine: &Source, known: &[Source]) -> Vec<Claim> {
    let mut claims = Vec::new();
    // Titles, degrees and the names of projects are translated; employers,
    // dates and numbers are not.
    let same: Vec<&Source> = known.iter().filter(|s| s.lang == mine.lang).collect();
    let theirs: Vec<Entry> = known.iter().flat_map(|s| entries(&s.cv)).collect();
    let spoken: Vec<Entry> = same.iter().flat_map(|s| entries(&s.cv)).collect();
    for e in entries(&mine.cv) {
        if e.kind == "entry" && spoken.is_empty() {
            continue;
        }
        let is = |other: &&Entry| {
            let all: Set = words(&other.name).into_iter().collect();
            !words(&e.name).is_empty() && within(&e.name, &all)
        };
        let mut claim = |kind, value: String| {
            let entry = e.name.clone();
            claims.push(Claim { kind, value, entry });
        };
        let there: Vec<&Entry> = theirs.iter().filter(is).collect();
        if there.is_empty() {
            claim(e.kind, e.name.clone());
            continue;
        }
        let spoken: Vec<&Entry> = spoken.iter().filter(is).collect();
        for (field, kind) in e.titles {
            let said = py::text(e.of.get(field));
            if field.is_empty() || said.is_empty() || spoken.is_empty() {
                continue;
            }
            // A degree is often written in the other's field.
            let of = |o: &&Entry| {
                let all = e.titles.iter().filter(|(f, _)| !f.is_empty());
                let all = all.flat_map(|(f, _)| words(&py::text(o.of.get(*f))));
                all.collect::<Vec<_>>()
            };
            let all: Set = spoken.iter().flat_map(of).collect();
            if !within(&said, &all) {
                claim(kind, said);
            }
        }
        for field in DATES {
            let said = py::text(e.of.get(field));
            let mut all = Set::new();
            for o in &there {
                all.extend(DATES.map(|k| py::text(o.of.get(k))));
                // One with a start and no end is still going on.
                if o.of.get("end_date").is_none_or(Value::is_null) {
                    all.insert("present".into());
                }
            }
            if !said.is_empty() && !dated(&said, &all) {
                claim("date", said);
            }
        }
    }
    let mut numbered = Set::new();
    known
        .iter()
        .for_each(|s| known_numbers(&s.cv, &mut numbered));
    let mut seen = Set::new();
    let mut count = |v: &Value, entry: &str| {
        let mut all = Vec::new();
        texts(v, &mut all);
        for (n, said) in all.iter().flat_map(|t| numbers(t)) {
            if !numbered.contains(&n) && seen.insert(n) {
                let (value, entry) = (said, entry.to_string());
                claims.push(Claim {
                    kind: "number",
                    value,
                    entry,
                });
            }
        }
    };
    count(&mine.cv["headline"], "");
    for (section, all) in fields(&mine.cv["sections"]) {
        for (i, entry) in all.as_array().into_iter().flatten().enumerate() {
            let name = match entry {
                Value::Object(_) => provenance::title(entry, i),
                _ => section.clone(),
            };
            count(entry, &name);
        }
    }
    claims
}

/// The numbers in a letter that are on no CV it can come from, nor in the
/// posting it answers.
pub fn of_letter(ws: &Path, cv: &str, body: &str, posting: &str) -> Result<Checked, Error> {
    let mut from = vec![cv.to_string()];
    from.extend(sources(ws, cv)?);
    let mut known: Set = numbers(posting).into_iter().map(|(n, _)| n).collect();
    let mut any = false;
    for one in &from {
        if let Some(s) = read(ws, one)? {
            known_numbers(&s.cv, &mut known);
            any = true;
        }
    }
    let mut out = Checked {
        from: cv.into(),
        claims: vec![],
    };
    for (n, value) in numbers(body) {
        if any && known.insert(n) {
            out.claims.push(Claim {
                kind: "number",
                value,
                entry: String::new(),
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const BASE: &str = r#"cv:
  name: A
  headline: Staff Engineer
  phone: +33-6-12-34-56-78
  sections:
    Summary:
      - Engineer with nine years of it.
    Experience:
      - company: Northwind Logistics
        position: Staff Platform Engineer (previously Senior)
        start_date: 2022-03
        end_date: present
        highlights:
          - Moved 140 services and cut the bill by 31%.
          - A game with 400,000 daily players, 2 million rows.
      - company: Fabrikam
        position: Backend Engineer
        start_date: 2019-01
        end_date: 2022-02
    Education:
      - institution: INSA Lyon
        area: Computer Science
        degree: MSc
        date: 2016
"#;

    fn said(ws: &Path, rel: &str) -> Vec<(&'static str, String)> {
        let all = of_cv(ws, rel).unwrap().unwrap().claims;
        all.into_iter().map(|c| (c.kind, c.value)).collect()
    }

    #[test]
    fn what_the_base_does_not_say_is_told() {
        let ws = std::env::temp_dir().join(format!("cvs-claims-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(ws.join("profile")).unwrap();
        let write = |name: &str, text: &str| fs::write(ws.join(name), text).unwrap();
        write("profile/a.yaml", BASE);
        write("profile/b.yaml", BASE);
        write(
            provenance::EDITS_FILE,
            r#"{"docs": {"profile/b.yaml": {"base": {"path": "profile/a.yaml"}},
                "profile/a.fr.yaml": {"translation": {"of": "profile/a.yaml"}}}}"#,
        );
        assert!(of_cv(&ws, "profile/a.yaml").unwrap().is_none());
        assert_eq!(said(&ws, "profile/b.yaml"), []);

        // Said another way, or less exactly, is not something new.
        let same = BASE
            .replace("nine years", "9 years")
            .replace("400,000", "400k")
            .replace("2 million", "2M")
            .replace("by 31%", "by 31 percent on S3 and C++17, 24/7")
            .replace("(previously Senior)", "")
            .replace("2019-01", "2019")
            .replace("Northwind Logistics", "Northwind");
        write("profile/b.yaml", &same);
        assert_eq!(said(&ws, "profile/b.yaml"), []);

        let new = BASE
            .replace("company: Fabrikam", "company: Google")
            .replace("Staff Platform Engineer", "Principal Platform Engineer")
            .replace("2022-03", "2020-03")
            .replace("MSc", "PhD")
            .replace("31%", "45%")
            .replace("140 services", "31 services");
        write("profile/b.yaml", &new);
        let want = [
            ("title", "Principal Platform Engineer (previously Senior)"),
            ("date", "2020-03"),
            ("employer", "Google"),
            ("degree", "PhD"),
            // A share is not a count, whichever of the two is on the base.
            ("number", "31"),
            ("number", "45%"),
        ];
        assert_eq!(
            said(&ws, "profile/b.yaml"),
            want.map(|(k, v)| (k, v.to_string()))
        );

        // A title is the one held there, not one held elsewhere.
        write(
            "profile/b.yaml",
            &BASE.replace("Backend Engineer", "Staff Platform Engineer"),
        );
        assert_eq!(said(&ws, "profile/b.yaml").len(), 1);

        // A translation says its titles in its own words.
        let french = BASE
            .replace("Backend Engineer", "Ingénieur back-end")
            .replace("400,000", "400 000")
            .replace("31%", "31 %")
            .replace("Computer Science", "Informatique")
            .replace("nine", "neuf")
            .replace("company: Fabrikam", "company: Google")
            + "locale:\n  language: french\n";
        write("profile/a.fr.yaml", &french);
        assert_eq!(
            said(&ws, "profile/a.fr.yaml"),
            [("employer", "Google".into())]
        );

        let letter = "I moved 140 services in 11 minutes for your 60 engineers.";
        let all = of_letter(&ws, "profile/a.yaml", letter, "We are 60 engineers.").unwrap();
        assert_eq!(all.claims.len(), 1);
        assert_eq!(all.claims[0].value, "11");
        fs::remove_dir_all(ws).unwrap();
    }
}
