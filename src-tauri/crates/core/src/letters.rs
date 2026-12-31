//! Starting a cover letter, and what an application would send.
//!
//! Laying a letter out, and putting it and the CV in one PDF, is the worker's
//! (server/studio_core/letters_prep.py): Typst and the PDF tools are there.

use std::path::Path;
use std::sync::{LazyLock, Mutex};

use regex::Regex;
use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

use crate::claims::{self, Checked};
use crate::provenance::{self, fields, unsure};
use crate::tracker::{Error, Filter, Tracker};
use crate::worker::Worker;
use crate::{documents, languages, place, py, workspace, yaml};

type Record = Map<String, Value>;

/// A letter's header, as YAML, and its body. A file with no header is all body.
pub fn split(text: &str) -> (Option<String>, String) {
    static FRONT: LazyLock<Regex> = LazyLock::new(|| {
        let p = r"(?s)\A---[ \t]*\r?\n(.*?)\r?\n---[ \t]*\r?\n?(.*)\z";
        Regex::new(p).expect("a pattern")
    });
    let trim = |s: &str| s.trim_matches('\n').to_string();
    match FRONT.captures(text) {
        Some(m) => (Some(m[1].to_string()), trim(&m[2])),
        None => (None, trim(text)),
    }
}

/// What a letter's header says. One that is not certain to be read as it was
/// meant still says the lines that stand by themselves.
pub fn header(text: &str) -> Record {
    let Some(front) = split(text).0 else {
        return Record::new();
    };
    match documents::parse(&front).map(|d| d.value) {
        Ok(Value::Object(header)) => header,
        Ok(_) => Record::new(),
        Err(_) => {
            let lines = front.lines().filter_map(|l| l.split_once(": "));
            let plain = lines.filter(|(k, _)| ORDER.contains(k));
            plain
                .map(|(k, v)| (k.into(), json!(py::strip(v).trim_matches(['\'', '"']))))
                .collect()
        }
    }
}

pub const ORDER: [&str; 9] = [
    "application",
    "company",
    "looks_like",
    "letterhead",
    "to",
    "place",
    "date",
    "subject",
    "language",
];

/// The letter with each line of its header that says `old` saying `new`, or
/// gone; None when there is no such line.
pub fn renamed(text: &str, old: &str, new: Option<&str>) -> Option<String> {
    let front = format!("{}\n", split(text).0?);
    let mut now = String::new();
    for line in front.split_inclusive('\n') {
        let said = documents::parse(line).map(|d| d.value).unwrap_or_default();
        let named = said.as_object().filter(|m| m.values().any(|v| *v == *old));
        match (named.and_then(|m| m.keys().next()), new) {
            (None, _) => now.push_str(line),
            (Some(_), None) => {}
            (Some(key), Some(new)) => {
                let line = [(key.clone(), json!(new))].into_iter().collect();
                now.push_str(&yaml::dump(&line));
            }
        }
    }
    (now != front).then(|| text.replacen(&front, &now, 1))
}

/// The subject, the greeting and the closing: each language's own
/// conventions, not a translation of the English ones.
fn phrases(lang: &str) -> [&'static str; 3] {
    match lang {
        "fr" => [
            "Candidature au poste de {role}",
            "Madame, Monsieur,",
            "Je vous prie d'agréer, Madame, Monsieur, l'expression de mes salutations distinguées.",
        ],
        "de" => [
            "Bewerbung als {role}",
            "Sehr geehrte Damen und Herren,",
            "Mit freundlichen Grüßen",
        ],
        "es" => [
            "Candidatura al puesto de {role}",
            "Estimado equipo de selección:",
            "Atentamente,",
        ],
        "it" => [
            "Candidatura per la posizione di {role}",
            "Gentile team di selezione,",
            "Cordiali saluti,",
        ],
        "pt" => [
            "Candidatura para {role}",
            "Prezada equipa de recrutamento,",
            "Com os melhores cumprimentos,",
        ],
        "nl" => [
            "Sollicitatie naar de functie van {role}",
            "Geachte heer, mevrouw,",
            "Met vriendelijke groet,",
        ],
        _ => [
            "Application for {role}",
            "Dear Hiring Team,",
            "Kind regards,",
        ],
    }
}

/// What a new letter says where its words go, and the company in it when the
/// letter is for no company in particular.
fn prompts(lang: &str) -> ([&'static str; 3], &'static str) {
    match lang {
        "fr" => (
            [
                "Commencez par ce que vous seul pouvez dire de {company} : un problème \
                 que leur produit laisse deviner, ou un vrai lien avec votre travail.",
                "Puis votre meilleure preuve tirée du CV, avec son vrai chiffre ou une \
                 échelle que vous pouvez chiffrer, et ce que le CV n'avait pas la \
                 place de raconter.",
                "Terminez par ce que vous aimeriez qu'il se passe ensuite.",
            ],
            "l'entreprise",
        ),
        "nl" => (
            [
                "Begin met iets wat alleen jij over {company} kunt schrijven: een \
                 probleem dat hun product doet vermoeden, of een echte band met je werk.",
                "Dan je sterkste bewijs uit je cv, met het echte getal of een omvang \
                 die je kunt tellen, en het deel van het verhaal waar je cv geen ruimte \
                 voor had.",
                "Sluit af met wat je als volgende stap zou willen.",
            ],
            "het bedrijf",
        ),
        _ => (
            [
                "Open with something only you could write about {company}: a problem \
                 their product implies, or a real connection to your work.",
                "Then your strongest matching evidence from the CV, with its real \
                 number or a scope you can count, and the part of the story the CV \
                 had no room for.",
                "Close with what you would like to happen next.",
            ],
            "the company",
        ),
    }
}

/// French and Italian drop the vowel before a vowel: « poste d'ingénieur ».
fn elide(text: &str, lang: &str) -> String {
    static VOWELS: LazyLock<Regex> = LazyLock::new(|| {
        let p = "(de|le|la) ([aeiouyhàâéèêëîïôûAEIOUYHÀÂÉÈÊËÎÏÔÛ])";
        Regex::new(p).expect("a pattern")
    });
    if !matches!(lang, "fr" | "it") {
        return text.into();
    }
    let in_word = |at: usize| {
        let before = text[..at].chars().next_back();
        before.is_some_and(|c| place::is_alnum(c) || c == '_')
    };
    let shorter = VOWELS.replace_all(text, |m: &regex::Captures| {
        let all = m.get(0).expect("the match");
        match in_word(all.start()) {
            true => all.as_str().to_string(),
            false => format!("{}'{}", &m[1][..1], &m[2]),
        }
    });
    shorter.into_owned()
}

/// A letter with everything filled in but the words. The header's keys are in
/// the order every writer of letters gives them.
fn scaffold(header: Record, company: &str, lang: &str) -> Result<String, Error> {
    // Python folds these over lines its own way.
    let odd = |s: &str| s.contains(['\n', '\u{85}', '\u{2028}', '\u{2029}']) || s.len() > 4000;
    if header.values().any(|v| v.as_str().is_some_and(odd)) {
        return unsure("a long header");
    }
    let [_, greeting, closing] = phrases(lang);
    let (asks, anyone) = prompts(lang);
    let company = if company.is_empty() { anyone } else { company };
    let mut body = vec![greeting.to_string()];
    body.extend(asks.map(|p| p.replace("{company}", company)));
    body.push(closing.into());
    let header = yaml::dump(&header);
    Ok(format!("---\n{header}---\n{}\n", body.join("\n\n")))
}

fn said(v: Option<&Value>) -> Result<String, Error> {
    match v {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.clone()),
        _ => unsure("something other than text"),
    }
}

/// Start a letter: from the application, its company, role and language; from
/// its CV (else the base CV), the look and the place it is written from.
/// Linked to the application. `turn` is held while a document is made.
pub fn start(t: &Tracker, ws: &Path, turn: &Mutex<()>, body: &Record) -> Result<Value, Error> {
    let id = said(body.get("job_id"))?;
    let job = match t.get(ws, &id) {
        _ if id.is_empty() => None,
        Err(Error::Bad(_)) => None,
        job => Some(job?),
    };
    let of = |k: &str| said(job.as_ref().and_then(|j| j.get(k)));
    let (company, role) = (of("company")?, of("title")?);
    let mut lang = of("language")?;
    if lang.is_empty() {
        let posting = format!("{role} {}", of("description")?);
        lang = languages::detect(&posting).unwrap_or("en").into();
    }
    let mut looks = of("cv_path")?;
    if looks.is_empty() {
        looks = provenance::base_cv(ws)?.map(|b| b.path).unwrap_or_default();
    }
    let cv = match looks.is_empty() {
        true => None,
        false => documents::cv(ws, &looks)?,
    };
    let from = said(fields(&cv.unwrap_or_default()).get("location"))?;
    let from = py::strip(from.split(',').next().unwrap_or_default());
    let subject = match role.is_empty() {
        true => role,
        false => elide(&phrases(&lang)[0].replace("{role}", &role), &lang),
    };
    let id = if job.is_some() { id.as_str() } else { "" };
    let header = [
        ("application", id),
        ("company", &company),
        ("looks_like", &looks),
        ("place", from),
        ("date", "today"),
        ("subject", &subject),
        ("language", &lang),
    ];
    let header = header.iter().filter(|(_, v)| !v.is_empty());
    let header = header.map(|(k, v)| (k.to_string(), json!(v))).collect();
    let text = scaffold(header, &company, &lang)?;

    let name = match said(body.get("name"))? {
        n if !n.is_empty() => n,
        _ if company.is_empty() => "cover-letter".into(),
        _ => format!("cover-{company}"),
    };
    let name = name.to_lowercase();
    let words = name.split(|c: char| !matches!(c, 'a'..='z' | '0'..='9'));
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let stem = match words.join("-") {
        s if s.is_empty() => "cover-letter".into(),
        s => s,
    };
    let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
    let mut rel = format!("letters/{stem}.md");
    let mut n = 2;
    while ws.join(&rel).exists() {
        rel = format!("letters/{stem}-{n}.md");
        n += 1;
    }
    documents::write(ws, &rel, &text)?;
    if job.is_some() {
        let link = Record::from_iter([("letter_path".to_string(), json!(rel))]);
        if let Err(e) = t.update(ws, id, &link) {
            // Whoever is asked next starts over, so this one goes.
            std::fs::remove_file(ws.join(&rel))?;
            return Err(e);
        }
    }
    Ok(json!({"ok": true, "path": rel}))
}

/// "Alex Moreau", "Mistral AI", "Senior Platform Engineer" ->
/// Alex-Moreau-Mistral-AI-Senior-Platform-Engineer: what a recruiter's
/// download folder can tell apart.
fn file_name(parts: &[&str]) -> String {
    let mut words = Vec::new();
    for p in parts {
        let plain: String = p.nfkd().filter(char::is_ascii).collect();
        let found = plain.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        words.extend(found.filter(|w| !w.is_empty()).map(String::from));
    }
    match words.join("-") {
        s if s.is_empty() => "application".into(),
        s => py::head(&s, 120).into(),
    }
}

/// A CV's `name`, or a letter's: its own, else that of the CV it looks like.
fn letter_name(ws: &Path, rel: &str) -> Result<String, Error> {
    let (header, _) = split(&documents::text(ws, rel)?.unwrap_or_default());
    let header = documents::parse(&header.unwrap_or_default())?.value;
    let none = Value::Null;
    let own = header.get("letterhead").and_then(|l| l.get("name"));
    let own = said(own)?;
    if !py::strip(&own).is_empty() {
        return Ok(py::strip(&own).into());
    }
    let mut looks = said(header.get("looks_like"))?;
    let there = |p: &str| -> Result<bool, Error> {
        let rel = workspace::inside(ws, p)?;
        Ok(rel.is_some_and(|rel| ws.join(rel).exists()))
    };
    if looks.is_empty() || !there(&looks)? {
        looks = provenance::base_cv(ws)?.map(|b| b.path).unwrap_or_default();
    }
    let cv = match looks.is_empty() {
        true => None,
        false => documents::cv(ws, &looks)?,
    };
    let name = said(fields(cv.as_ref().unwrap_or(&none)).get("name"))?;
    Ok(if name.is_empty() {
        "Your Name".into()
    } else {
        name
    })
}

/// What a letter needs that is not in its file: the base CV, which it looks
/// like when it names no other, and the day its application was sent, which
/// is its date from then on.
pub fn facts(t: &Tracker, ws: &Path, rel: &str) -> Value {
    let base = provenance::base_cv(ws).ok().flatten().map(|b| b.path);
    let jobs = t.list(ws, &Filter::default()).unwrap_or_default();
    let job = jobs.iter().find(|j| j["letter_path"] == rel);
    let past = job.and_then(|j| j["status_history"].as_array());
    let sent = past.and_then(|h| h.iter().find(|h| h["status"] == "applied"));
    let sent = sent.map(|h| py::text(h.get("at")).chars().take(10).collect::<String>());
    json!({"base": base, "sent": sent.filter(|s| !s.is_empty())})
}

/// The numbers in a letter that are neither on the CV it goes with nor in the
/// posting it answers. None when there is no CV to hold it to.
pub fn claims(t: &Tracker, ws: &Path, rel: &str) -> Result<Option<Checked>, Error> {
    let Some(text) = documents::text(ws, rel)? else {
        return Ok(None);
    };
    let jobs = t.list(ws, &Filter::default())?;
    let job = jobs.iter().find(|j| j["letter_path"] == rel);
    let of = |k: &str| job.map_or(String::new(), |j| py::text(j.get(k)));
    let there = |p: &String| !p.is_empty() && ws.join(p).is_file();
    let base = || provenance::base_cv(ws).ok().flatten().map(|b| b.path);
    let Some(cv) = Some(of("cv_path")).filter(there).or_else(base) else {
        return Ok(None);
    };
    // The header is the letter's address and date.
    let body = split(&text).1;
    let told = ["title", "company", "description", "notes"]
        .map(of)
        .join("\n");
    claims::of_letter(ws, &cv, &body, &told).map(Some)
}

/// What an application would send.
pub struct Pack {
    pub cv: Option<String>,
    pub letter: Option<String>,
    posting: String,
    /// Whose it is, as a file name; empty when nothing says.
    person: String,
    pub name: String,
}

impl Pack {
    pub fn of(t: &Tracker, ws: &Path, id: &str) -> Result<Self, Error> {
        let job = t.get(ws, id)?;
        let file = |k: &str| -> Result<Option<String>, Error> {
            let path = said(job.get(k))?;
            if path.is_empty() {
                return Ok(None);
            }
            let rel = workspace::inside(ws, &path)?;
            Ok(rel.filter(|rel| ws.join(rel).is_file()))
        };
        let (cv, letter) = (file("cv_path")?, file("letter_path")?);
        let mut person = String::new();
        // A CV with a mistake in it has no name to give, and what is asked
        // for still opens: rendering it is what says so.
        if let Some(cv) = cv.as_ref().and_then(|rel| documents::cv(ws, rel).ok()) {
            person = said(fields(&cv.unwrap_or_default()).get("name"))?;
        }
        if let (true, Some(rel)) = (person.is_empty(), &letter) {
            person = letter_name(ws, rel)?;
        }
        let of = |k: &str| py::text(job.get(k));
        let name = file_name(&[&person, &of("company"), &of("title")]);
        Ok(Self {
            cv,
            letter,
            posting: of("description"),
            person: match person.is_empty() {
                true => person,
                false => file_name(&[&person]),
            },
            name,
        })
    }

    fn has_posting(&self) -> bool {
        !py::strip(&self.posting).is_empty()
    }

    pub fn json(&self) -> Value {
        json!({"name": self.name, "cv": self.cv.is_some(), "letter": self.letter.is_some(),
               "posting": self.has_posting()})
    }

    /// What the worker is asked, to make one file of it: a PDF, or a zip of
    /// one for each, with the posting beside them if that is wanted.
    pub fn order(&self, facts: Value, name: &str, zipped: bool, posting: bool) -> Value {
        let own = py::strip(name);
        let bare = own.to_ascii_lowercase();
        let cut = |ext: &str| bare.ends_with(ext).then(|| own.len() - ext.len());
        let own = &own[..cut(".pdf").or(cut(".zip")).unwrap_or(own.len())];
        let stem = match own.is_empty() {
            true => self.name.clone(),
            false => file_name(&[own]),
        };
        let person = match self.person.as_str() {
            "" => "Application",
            person => person,
        };
        json!({"cv": self.cv, "letter": self.letter, "facts": facts, "stem": stem,
               "person": person, "zipped": zipped,
               "posting": (posting && self.has_posting()).then_some(&self.posting)})
    }
}

/// Letters still written as CVs, as they were before 0.40, made into letters.
/// The old file stays beside the new one as `.bak`, and an application that
/// pointed at it points at the new one.
pub fn convert_old(t: &Tracker, ws: &Path, worker: &Worker) {
    for name in workspace::names(&ws.join("letters"), workspace::is_yaml) {
        let old = format!("letters/{name}");
        if let Err(e) = convert(t, ws, worker, &old) {
            eprintln!("{old}: {e}");
        }
    }
}

fn convert(t: &Tracker, ws: &Path, worker: &Worker, old: &str) -> Result<(), Error> {
    let new = format!("{}.md", old.rsplit_once('.').map_or(old, |(stem, _)| stem));
    let (Some(text), false) = (documents::text(ws, old)?, ws.join(&new).exists()) else {
        return Ok(());
    };
    let jobs = t.list(ws, &Filter::default())?;
    let job = jobs.iter().find(|j| j["letter_path"] == old);
    let base = provenance::base_cv(ws)?.map(|b| b.path);
    let mut meta = json!({ "looks_like": base });
    if let Some(job) = job {
        meta["application"] = job["id"].clone();
        meta["company"] = job["company"].clone();
        if py::truthy(&job["cv_path"]) {
            meta["looks_like"] = job["cv_path"].clone();
        }
    }
    let made = worker.call("letter_legacy", &json!({"text": text, "meta": meta}))?;
    let Some(made) = made["text"].as_str() else {
        return Ok(()); // not a letter
    };
    documents::write(ws, &new, made)?;
    std::fs::rename(ws.join(old), ws.join(format!("{old}.bak")))?;
    if let Some(job) = job {
        let link = Record::from_iter([("letter_path".to_string(), json!(new))]);
        t.update(ws, &py::text(job.get("id")), &link)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vowel_drops_before_a_vowel() {
        let fr = |s: &str| elide(s, "fr");
        assert_eq!(fr("poste de Ingénieur"), "poste d'Ingénieur");
        assert_eq!(fr("aide école, de la école"), "aide école, de l'école");
        assert_eq!(elide("poste de Ingénieur", "es"), "poste de Ingénieur");
    }

    #[test]
    fn a_name_a_download_folder_can_tell_apart() {
        assert_eq!(
            file_name(&["Zoé Moreau", "Mistral AI", "Dév / Ops (H/F)"]),
            "Zoe-Moreau-Mistral-AI-Dev-Ops-H-F"
        );
        assert_eq!(file_name(&["日本", ""]), "application");
    }
}
