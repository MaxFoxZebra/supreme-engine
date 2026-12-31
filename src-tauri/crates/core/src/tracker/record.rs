//! One application: what its fields are, how it reads back, and what may be
//! stored in the parts with a shape of their own (people, rounds, prep,
//! match).

use serde_json::{json, Map, Value};

use super::{lifecycle, time, Error};
use crate::py;

pub type Record = Map<String, Value>;

/// The order a file's keys are written in: what you look for first at the
/// top, the long text at the bottom, the bookkeeping last. Keys someone added
/// by hand are kept, after these.
pub const ORDER: [&str; 30] = [
    "company",
    "title",
    "status",
    "location",
    "country",
    "url",
    "source",
    "language",
    "score",
    "salary_expected",
    "salary_offered",
    "salary_currency",
    "followup_date",
    "interview_at",
    "interview_tz",
    "contact_email",
    "last_contact_at",
    "cv_path",
    "letter_path",
    "logo",
    "people",
    "rounds",
    "status_history",
    "prep",
    "match",
    "notes",
    "description",
    "id",
    "created_at",
    "updated_at",
];

pub const FIELDS: [&str; 22] = [
    "title",
    "company",
    "location",
    "country",
    "description",
    "url",
    "source",
    "score",
    "status",
    "notes",
    "followup_date",
    "interview_at",
    "interview_tz",
    "contact_email",
    "last_contact_at",
    "salary_expected",
    "salary_offered",
    "salary_currency",
    "cv_path",
    "letter_path",
    "logo",
    "language",
];

const NUMBERS: [&str; 3] = ["score", "salary_expected", "salary_offered"];

/// Everything a list returns, in its order.
pub fn stored() -> impl Iterator<Item = &'static str> {
    std::iter::once("id").chain(FIELDS).chain([
        "people",
        "rounds",
        "prep",
        "match",
        "status_history",
        "created_at",
        "updated_at",
    ])
}

fn is_empty(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Object(o)) => o.is_empty(),
        _ => false,
    }
}

/// Equal as stored: an empty field is not written, so "" and null and [] are
/// the same nothing.
pub fn same(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (is_empty(a), is_empty(b)) {
        (true, true) => true,
        (false, false) => py::eq(a.unwrap(), b.unwrap()),
        _ => false,
    }
}

/// The file's text: known keys in their order, then anyone's own.
pub fn to_yaml(rec: &Record) -> String {
    let known = ORDER.iter().filter_map(|k| rec.get_key_value(*k));
    let extra = rec.iter().filter(|(k, _)| !ORDER.contains(&k.as_str()));
    let out: Record = known
        .chain(extra)
        .filter(|(_, v)| !is_empty(Some(v)))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    crate::yaml::dump(&out)
}

/// Whether the record has the types everything here expects.
/// One typed by hand may not, a date of "next week" or a company that is a
/// list: see [`mend`].
pub fn expected_shape(rec: &Record) -> Result<(), String> {
    let string = |v: Option<&Value>| matches!(v, None | Some(Value::Null | Value::String(_)));
    let odd = |k: &str| Err(format!("{k} is not what it usually is"));
    for k in FIELDS
        .iter()
        .chain(&["created_at", "updated_at", "deleted_at"])
    {
        let ok = if NUMBERS.contains(k) {
            !matches!(rec.get(*k), Some(Value::Array(_) | Value::Object(_)))
        } else {
            string(rec.get(*k))
        };
        if !ok {
            return odd(k);
        }
    }
    for k in ["followup_date", "interview_at"] {
        let v = py::text(rec.get(k));
        let (n, like) = match k {
            "followup_date" => (10, "2026-03-15"),
            _ => (19, "2026-03-15T14:00"),
        };
        if !v.is_empty() && time::iso(py::head(&v, n)).is_none() {
            return Err(format!("{k} is a date, written like {like}, not \"{v}\""));
        }
    }
    let dicts = |k: &str| -> Vec<Option<&Record>> {
        match rec.get(k) {
            Some(Value::Array(a)) => a.iter().map(Value::as_object).collect(),
            _ => Vec::new(),
        }
    };
    for k in ["status_history", "people", "rounds"] {
        for d in dicts(k) {
            let Some(d) = d else { return odd(k) };
            if !d.values().all(|v| string(Some(v)))
                || (k == "rounds" && d.get("at").is_some_and(Value::is_null))
            {
                return odd(k);
            }
        }
    }
    if let Some(Value::Object(m)) = rec.get("match") {
        if let Some(Value::Array(cs)) = m.get("criteria") {
            if cs.iter().any(|c| rated(c).is_none()) {
                return odd("match");
            }
        }
    }
    Ok(())
}

/// Give a record typed by hand the types everything here expects, losing
/// nothing somebody wrote: a list where text goes becomes text, and a date
/// that is not one ("next week") moves to the notes.
pub fn mend(rec: &mut Record) {
    if expected_shape(rec).is_ok() {
        return;
    }
    let as_text = |v: &Value| match v {
        Value::Array(all) => {
            let all: Vec<String> = all.iter().map(py::to_str).collect();
            all.join(", ")
        }
        v => py::to_str(v),
    };
    let plain = |v: &Value| matches!(v, Value::Null | Value::String(_));
    for k in FIELDS
        .iter()
        .chain(&["created_at", "updated_at", "deleted_at"])
    {
        let Some(v) = rec.get_mut(*k) else { continue };
        let number = NUMBERS.contains(k) && !matches!(v, Value::Array(_) | Value::Object(_));
        if !number && !plain(v) {
            *v = json!(as_text(v));
        }
    }
    for (k, n) in [("followup_date", 10), ("interview_at", 19)] {
        let v = py::text(rec.get(k));
        if v.is_empty() || time::iso(py::head(&v, n)).is_some() {
            continue;
        }
        rec.insert(k.into(), Value::Null);
        let mut notes = py::text(rec.get("notes"));
        if !notes.is_empty() {
            notes.push('\n');
        }
        notes.push_str(&format!("{}: {v}", k.replace('_', " ")));
        rec.insert("notes".into(), json!(notes));
    }
    for k in ["status_history", "people", "rounds"] {
        let Some(Value::Array(all)) = rec.get_mut(k) else {
            continue;
        };
        all.retain(Value::is_object);
        for d in all.iter_mut().filter_map(Value::as_object_mut) {
            for (field, v) in d.iter_mut() {
                if !plain(v) || (k == "rounds" && field == "at" && v.is_null()) {
                    *v = json!(if v.is_null() {
                        String::new()
                    } else {
                        as_text(v)
                    });
                }
            }
        }
    }
    // A score somebody edited into something else is worked out again.
    if let Some(Value::Array(cs)) = rec.get("match").and_then(|m| m.get("criteria")) {
        if cs.iter().any(|c| rated(c).is_none()) {
            rec.insert("match".into(), Value::Null);
        }
    }
}

/// A stored application as everything else reads it: every field there, empty
/// ones as null, the lists as lists.
pub fn row(rec: &Record) -> Record {
    let mut d: Record = stored()
        .map(|k| (k.to_string(), rec.get(k).cloned().unwrap_or(Value::Null)))
        .collect();
    for (k, default) in [("status", "pending"), ("salary_currency", "EUR")] {
        if !py::truthy(&d[k]) {
            d[k] = json!(default);
        }
    }
    for k in ["status_history", "people", "rounds"] {
        if !d[k].is_array() {
            d[k] = json!([]);
        }
    }
    for k in ["prep", "match"] {
        if !d[k].is_object() {
            d[k] = Value::Null;
        }
    }
    let score = match &d["match"] {
        Value::Object(m) => m
            .get("criteria")
            .and_then(Value::as_array)
            .map(|c| match_score(c)),
        _ => None,
    };
    if let Some(s) = score {
        d["match"]["score"] = json!(s);
    }
    // Before people, an application had one contact email. It is the first
    // person until someone is added.
    if !py::truthy(&d["people"]) && py::truthy(&d["contact_email"]) {
        d["people"] = json!([{"id": "contact", "name": "", "role": "",
                              "email": d["contact_email"], "link": "", "last": ""}]);
    }
    // Before rounds, one interview time. It is the first round until the
    // rounds are written.
    if !py::truthy(&d["rounds"]) && py::truthy(&d["interview_at"]) {
        let at = py::text(d.get("interview_at"));
        d["rounds"] = json!([{"id": "iv", "kind": "", "at": py::head(&at, 16),
                              "tz": py::text(d.get("interview_tz")), "with": "",
                              "outcome": "", "note": ""}]);
    }
    d
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

fn id_or_new(v: Option<&Value>) -> String {
    match py::text(v) {
        s if s.is_empty() => new_id(),
        s => s,
    }
}

/// Whether `s` is like `pattern`, where 0 stands for any digit.
fn like(s: &str, pattern: &str) -> bool {
    s.len() == pattern.len()
        && s.bytes().zip(pattern.bytes()).all(|(c, p)| {
            if p == b'0' {
                c.is_ascii_digit()
            } else {
                c == p
            }
        })
}

pub fn valid_tz(name: &str) -> Result<(), Error> {
    if name.is_empty() || time::zone(name).is_some() {
        return Ok(());
    }
    Err(Error::Bad(format!(
        "Unknown time zone: '{name}'. Use an IANA name such as Europe/London or America/Sao_Paulo."
    )))
}

fn cut_all(d: &Record, fields: &[(&str, usize)]) -> Record {
    fields
        .iter()
        .map(|(k, n)| (k.to_string(), json!(py::cut(d.get(*k), *n))))
        .collect()
}

/// The rounds as they may be stored: known fields, a date and time or
/// nothing, a real time zone, an outcome from the short list; twelve at most.
pub fn clean_rounds(rounds: &Value) -> Result<Vec<Value>, Error> {
    let Value::Array(rounds) = rounds else {
        return Err(Error::Bad("Rounds must be a list.".into()));
    };
    let mut out = Vec::new();
    for r in rounds.iter().take(12).filter_map(Value::as_object) {
        let mut q = cut_all(
            r,
            &[
                ("kind", 60),
                ("at", 16),
                ("tz", 64),
                ("with", 120),
                ("outcome", 8),
                ("note", 400),
            ],
        );
        let at = py::text(q.get("at"));
        if !at.is_empty() && !like(&at, "0000-00-00T00:00") {
            return Err(Error::Bad(format!(
                "{at} is not a date and time (YYYY-MM-DDTHH:MM)."
            )));
        }
        valid_tz(&py::text(q.get("tz")))?;
        let outcome = py::text(q.get("outcome"));
        if !matches!(outcome.as_str(), "" | "passed" | "failed") {
            return Err(Error::Bad(format!(
                "Unknown outcome: {outcome}. Use passed, failed or nothing."
            )));
        }
        q.insert("id".into(), json!(id_or_new(r.get("id"))));
        out.push(Value::Object(q));
    }
    Ok(out)
}

fn has(r: &Value, k: &str) -> bool {
    r.get(k).is_some_and(py::truthy)
}

/// Whether a round has a time and no outcome yet.
pub fn waiting_round(job: &Record) -> bool {
    job["rounds"]
        .as_array()
        .is_some_and(|rs| rs.iter().any(|r| has(r, "at") && !has(r, "outcome")))
}

/// The one interview time everything else reads: the first round not decided
/// yet that has a time, else the last round that had one.
pub fn interview_of(rounds: &[Value]) -> (Value, Value) {
    let timed = || rounds.iter().filter(|r| has(r, "at"));
    match timed()
        .find(|r| !has(r, "outcome"))
        .or_else(|| timed().next_back())
    {
        Some(r) => {
            let tz = py::text(r.get("tz"));
            (
                json!(py::text(r.get("at")) + ":00"),
                if tz.is_empty() {
                    Value::Null
                } else {
                    json!(tz)
                },
            )
        }
        None => (Value::Null, Value::Null),
    }
}

fn items<'a>(d: &'a Record, k: &str, max: usize) -> impl Iterator<Item = &'a Record> {
    d.get(k)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .take(max)
        .filter_map(Value::as_object)
}

fn one_of(v: Option<&Value>, allowed: &[&str], other: &str) -> String {
    match v.and_then(Value::as_str) {
        Some(s) if allowed.contains(&s) => s.into(),
        _ => other.into(),
    }
}

/// Interview prep as it may be stored: the likely questions, the stories that
/// back the posting's asks, and the questions to ask them.
pub fn clean_prep(prep: &Value) -> Value {
    let Value::Object(prep) = prep else {
        return Value::Null;
    };
    let short_id = |d: &Record| match py::cut(d.get("id"), 16) {
        s if s.is_empty() => new_id(),
        s => s,
    };
    let flag = |v: Option<&Value>| v.is_some_and(py::truthy);
    let questions: Vec<Value> = items(prep, "questions", 40)
        .filter(|q| !py::cut(q.get("q"), 400).is_empty())
        .map(|q| {
            json!({"id": short_id(q), "q": py::cut(q.get("q"), 400),
                   "src": one_of(q.get("src"), &["posting", "cv", "round", "you"], "you"),
                   "why": py::cut(q.get("why"), 400), "cv": py::cut(q.get("cv"), 400),
                   "note": py::cut(q.get("note"), 2000),
                   "state": one_of(q.get("state"), &["work", "got"], "")})
        })
        .collect();
    let stories: Vec<Value> = items(prep, "stories", 20)
        .filter(|s| !py::cut(s.get("req"), 200).is_empty())
        .map(|s| {
            json!({"req": py::cut(s.get("req"), 200), "proof": py::cut(s.get("proof"), 300),
                   "where": py::cut(s.get("where"), 80)})
        })
        .collect();
    let asks: Vec<Value> = items(prep, "asks", 12)
        .filter(|a| !py::cut(a.get("q"), 300).is_empty())
        .map(|a| json!({"id": short_id(a), "q": py::cut(a.get("q"), 300), "keep": flag(a.get("keep"))}))
        .collect();
    json!({"questions": questions, "stories": stories, "asks": asks,
           "by": py::cut(prep.get("by"), 60), "at": py::cut(prep.get("at"), 10),
           "cv_read": flag(prep.get("cv_read"))})
}

/// How well the base CV matches a posting: five criteria rated 0 to 5,
/// weighted in percent. The score out of 10 is worked out here rather than by
/// the client that judged it, so two clients' scores mean the same thing.
const MATCH_CRITERIA: [(&str, f64); 5] = [
    ("requirements", 35.0),
    ("experience", 25.0),
    ("skills", 20.0),
    ("domain", 10.0),
    ("practical", 10.0),
];
const RATING_POINTS: [f64; 6] = [0.0, 2.5, 5.0, 7.2, 9.0, 10.0];

fn rated(c: &Value) -> Option<(f64, usize)> {
    let key = c.get("key")?.as_str()?;
    let weight = MATCH_CRITERIA.iter().find(|m| m.0 == key)?.1;
    let rating = c.get("rating")?.as_i64().filter(|r| (0..=5).contains(r))?;
    Some((weight, rating as usize))
}

/// The score out of 10, to one decimal, that the ratings add up to.
pub fn match_score(criteria: &[Value]) -> f64 {
    let total: f64 = criteria
        .iter()
        .filter_map(rated)
        .map(|(w, r)| w * RATING_POINTS[r])
        .sum();
    format!("{:.1}", total / 100.0)
        .parse()
        .expect("a number just written")
}

/// The score, when there is a rating behind every criterion.
pub fn rescored(criteria: &[Value]) -> Option<f64> {
    let all = criteria.iter().all(|c| rated(c).is_some());
    all.then(|| match_score(criteria))
}

/// `int(v)`, for a rating.
fn whole(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Bool(b) => Some(*b as i64),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(s) => py::strip(s).parse().ok(),
        _ => None,
    }
}

/// The match as it may be stored: every criterion rated once, the score
/// worked out from them, short lists of strengths and gaps. Nothing clears it.
pub fn clean_match(m: &Value) -> Result<Value, Error> {
    if !py::truthy(m) {
        return Ok(Value::Null);
    }
    let Value::Object(m) = m else {
        return Err(Error::Bad("A match must be an object.".into()));
    };
    let names: Vec<&str> = MATCH_CRITERIA.iter().map(|c| c.0).collect();
    let mut by_key: Record = Map::new();
    let given = m.get("criteria").and_then(Value::as_array);
    for c in given.into_iter().flatten() {
        let key = c.get("key").and_then(Value::as_str).unwrap_or_default();
        if !names.contains(&key) {
            let said = if c.is_object() {
                c.get("key").unwrap_or(&Value::Null)
            } else {
                c
            };
            return Err(Error::Bad(format!(
                "Unknown criterion: {}. Use {}.",
                py::to_str(said),
                names.join(", ")
            )));
        }
        let Some(rating) = whole(c.get("rating")) else {
            return Err(Error::Bad(format!(
                "Rate {key} with a whole number from 0 to 5."
            )));
        };
        if !(0..=5).contains(&rating) {
            return Err(Error::Bad(format!("Rate {key} from 0 to 5, not {rating}.")));
        }
        by_key.insert(
            key.into(),
            json!({"key": key, "rating": rating, "why": py::cut(c.get("why"), 300)}),
        );
    }
    let missing: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| !by_key.contains_key(*n))
        .collect();
    if !missing.is_empty() {
        return Err(Error::Bad(format!(
            "Rate every criterion; missing {}.",
            missing.join(", ")
        )));
    }
    let criteria: Vec<Value> = names.iter().map(|n| by_key[*n].clone()).collect();
    let lines = |k: &str| -> Vec<String> {
        m.get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|x| py::cut(Some(x), 200))
            .filter(|x| !x.is_empty())
            .take(6)
            .collect()
    };
    Ok(
        json!({"score": match_score(&criteria), "criteria": criteria,
              "summary": py::cut(m.get("summary"), 400),
              "strengths": lines("strengths"), "gaps": lines("gaps"),
              "by": py::cut(m.get("by"), 60), "at": py::cut(m.get("at"), 19),
              "cv": py::cut(m.get("cv"), 300), "cv_sig": py::cut(m.get("cv_sig"), 16),
              "posting_sig": py::cut(m.get("posting_sig"), 16)}),
    )
}

/// Something, one @, and a dot with something each side after it.
fn is_email(s: &str) -> bool {
    let Some((who, host)) = s.split_once('@') else {
        return false;
    };
    let dotted = host
        .char_indices()
        .any(|(i, c)| c == '.' && i > 0 && i + 1 < host.len());
    !who.is_empty() && !host.contains('@') && !s.contains(py::is_space) && dotted
}

/// The people on an application as they may be stored: known fields, an email
/// that looks like one, a web link, a date; nobody without a name or an
/// email; twenty at most.
pub fn clean_people(people: &Value) -> Result<Vec<Value>, Error> {
    let Value::Array(people) = people else {
        return Err(Error::Bad("People must be a list.".into()));
    };
    let mut out = Vec::new();
    for p in people.iter().take(20).filter_map(Value::as_object) {
        let mut q = cut_all(
            p,
            &[
                ("name", 120),
                ("role", 80),
                ("email", 200),
                ("link", 400),
                ("last", 10),
            ],
        );
        let email = py::text(q.get("email"));
        if !email.is_empty() && !is_email(&email) {
            return Err(Error::Bad(format!("{email} is not an email address.")));
        }
        let link = py::text(q.get("link"));
        if !link.is_empty() && !link.starts_with("http://") && !link.starts_with("https://") {
            q["link"] = json!(format!("https://{link}"));
        }
        if !like(&py::text(q.get("last")), "0000-00-00") {
            q["last"] = json!("");
        }
        if email.is_empty() && !py::truthy(&q["name"]) {
            continue;
        }
        q.insert("id".into(), json!(id_or_new(p.get("id"))));
        out.push(Value::Object(q));
    }
    Ok(out)
}

pub fn known_status(status: &str) -> Result<(), Error> {
    if lifecycle::known(status) {
        Ok(())
    } else {
        Err(Error::Bad(format!("Unknown status: {status}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails() {
        for ok in ["a@b.co", "é@x.y.z", "a@b..c"] {
            assert!(is_email(ok), "{ok}");
        }
        for bad in ["a", "@b.co", "a@b", "a@.b", "a@b.", "a b@c.de", "a@b@c.de"] {
            assert!(!is_email(bad), "{bad}");
        }
    }

    #[test]
    fn an_empty_link_stays_empty_and_a_bare_one_gets_a_scheme() {
        let p = clean_people(
            &json!([{"name": "Ana"}, {"name": "Bo", "link": "x.io"}, {"role": "CEO"}]),
        )
        .unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(
            (&p[0]["link"], &p[1]["link"]),
            (&json!(""), &json!("https://x.io"))
        );
    }
}
