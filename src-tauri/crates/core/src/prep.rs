//! Interview prep made on this computer, and what an email about an
//! application can say without asking.
//!
//! Prep comes from three things the app already has: the posting's requirement
//! lines, the CV that was sent, and the kind of round coming up. It gives the
//! likely questions (each saying where it comes from), the stories (what the
//! posting asks for, next to the line of the CV that shows it, or nothing), and
//! a few questions to ask them. An AI client can replace all three with better
//! ones; the notes stay yours.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::provenance::{self, fields};
use crate::tracker::{time, Error, Tracker};
use crate::{documents, place, py};

type Record = Map<String, Value>;

/// The posting, the CV and the round, in the application's language.
struct Asked {
    posting: &'static str,
    cv: &'static str,
    why: &'static str,
}

const EN: Asked = Asked {
    posting: "The role asks you to “{req}”. Where have you done that, and what came of it?",
    cv:
        "Your CV says “{line}”. Walk us through it: what did you do, and how do you know it worked?",
    why: "Why this role, and why now?",
};
const FR: Asked = Asked {
    posting: "Le poste demande de « {req} ». Où l'avez-vous déjà fait, et avec quel résultat ?",
    cv: "Votre CV dit « {line} ». Racontez-nous : qu'avez-vous fait, et comment savez-vous que ça a marché ?",
    why: "Pourquoi ce poste, et pourquoi maintenant ?",
};
const ES: Asked = Asked {
    posting: "El puesto pide «{req}». ¿Dónde lo has hecho ya, y con qué resultado?",
    cv: "Tu CV dice «{line}». Cuéntanos: ¿qué hiciste y cómo sabes que funcionó?",
    why: "¿Por qué este puesto, y por qué ahora?",
};
const PT: Asked = Asked {
    posting: "A vaga pede “{req}”. Onde você já fez isso, e com que resultado?",
    cv: "Seu CV diz “{line}”. Conte para nós: o que você fez e como sabe que funcionou?",
    why: "Por que esta vaga, e por que agora?",
};

/// Two questions each kind of round tends to bring, and three to ask in it.
fn round(lang: &str, kind: &str) -> ([&'static str; 2], [&'static str; 3]) {
    match (lang, kind) {
        ("fr", "System design") => (
            [
                "Concevez le parcours principal de ce produit. Que mesureriez-vous en premier ?",
                "Où votre conception casse-t-elle en premier à dix fois la charge ?",
            ],
            [
                "Quelle est la partie la plus difficile du système actuel ?",
                "Comment les astreintes sont-elles partagées ?",
                "Qu'attendez-vous de cette personne au bout de six mois ?",
            ],
        ),
        ("fr", _) => (
            [
                "Présentez-vous.",
                "De quoi êtes-vous le plus fier dans votre dernier poste ?",
            ],
            [
                "Qu'attendez-vous de cette personne au bout de six mois ?",
                "À quoi ressemble une semaine difficile dans l'équipe ?",
                "Quelle est la suite du processus, et quand aurai-je un retour ?",
            ],
        ),
        ("es", _) => (
            [
                "Háblanos de ti.",
                "¿De qué estás más orgulloso en tu último puesto?",
            ],
            [
                "¿Qué esperáis de esta persona a los seis meses?",
                "¿Cómo es una semana difícil en el equipo?",
                "¿Qué viene después de esta ronda, y cuándo tendré noticias?",
            ],
        ),
        ("pt", _) => (
            [
                "Fale um pouco sobre você.",
                "Do que você mais se orgulha no seu último cargo?",
            ],
            [
                "O que vocês esperam desta pessoa depois de seis meses?",
                "Como é uma semana difícil no time?",
                "Qual é o próximo passo, e quando terei um retorno?",
            ],
        ),
        (_, "Recruiter screen") => (
            [
                "Walk me through your background in two minutes.",
                "What are you looking for in your next role, and what is your notice period?",
            ],
            [
                "What does the rest of the process look like, and how long does it take?",
                "What made the last person in this role successful?",
                "Why is the role open now?",
            ],
        ),
        (_, "Technical") => (
            [
                "Take a recent problem you solved end to end: what was hard about it?",
                "How do you decide something is ready to ship?",
            ],
            [
                "What does a normal week look like for the team?",
                "How are technical decisions made and written down?",
                "What would you want changed after six months?",
            ],
        ),
        (_, "System design") => (
            [
                "Design the core flow of this product. What would you measure first?",
                "Where does your design fail first at ten times the load?",
            ],
            [
                "What is the hardest part of the current system?",
                "How is on-call shared, and how often does it page?",
                "What would you want this person to have changed after six months?",
            ],
        ),
        (_, "Take-home") => (
            [
                "Walk us through your solution: what did you leave out, and why?",
                "What would you change with another day?",
            ],
            [
                "What did the strongest submissions have in common?",
                "Who will I work with most closely?",
                "What comes after this round, and when will I hear?",
            ],
        ),
        (_, "Team fit") => (
            [
                "Tell us about a disagreement with a colleague and how it ended.",
                "How do you like to receive feedback?",
            ],
            [
                "What does the team do well that you would not want to lose?",
                "How do people here grow?",
                "What is a hard week like on this team?",
            ],
        ),
        (_, "Final") => (
            [
                "Why this company, and not the others you are talking to?",
                "What would you do in your first ninety days?",
            ],
            [
                "What would make this hire a success a year from now?",
                "What is the biggest risk the team faces this year?",
                "What comes next, and by when do you decide?",
            ],
        ),
        _ => (
            [
                "Tell us about yourself.",
                "What are you proudest of in your last role?",
            ],
            [
                "What would you want this person to have changed after six months?",
                "What does a hard week look like on this team?",
                "What comes after this round, and when will I hear?",
            ],
        ),
    }
}

static STOP: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "a an and are as at be by for from in into is it of on or our the their to we with you your \
     this that will who what how have has more than across around about all any each \
     le la les de des du un une et en au aux pour par sur dans avec nos vos votre notre est sont \
     el los las del un una y en con por para nuestro nuestra su sus es son \
     o os as do da dos das um uma e em com por para nosso nossa seu sua"
        .split_whitespace()
        .collect()
});

fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("a pattern")
}

/// Without the Markdown that makes words bold or code.
fn unmarked(s: &str) -> String {
    s.replace(['*', '_', '`'], "")
}

/// A posting's bullet lines, as written.
fn bullets(posting: &str) -> impl Iterator<Item = String> + '_ {
    static BULLET: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?m)^[\s\x1c-\x1f]*[-*•][\s\x1c-\x1f]+(.+)$"));
    BULLET
        .captures_iter(posting)
        .map(|m| py::strip(&unmarked(&m[1])).to_string())
}

/// What the posting asks for, a line each.
fn requirements(posting: &str) -> Vec<String> {
    bullets(posting)
        .map(|l| l.trim_end_matches(['.', ';']).to_string())
        .filter(|l| (8..=200).contains(&l.chars().count()))
        .take(6)
        .collect()
}

/// Plural and singular alike: "reviews" meets "review".
fn stem(w: &str) -> &str {
    let w = w.trim_end_matches('.');
    match w.strip_suffix('s') {
        Some(one) if !one.ends_with('s') && w.chars().count() > 4 => one,
        _ => w,
    }
}

fn is_number(w: &str) -> bool {
    !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit())
}

fn words(line: &str) -> HashSet<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"[a-zà-ÿ0-9+#.]{2,}"));
    WORD.find_iter(&line.to_lowercase())
        .map(|m| m.as_str())
        .filter(|w| !STOP.contains(w) && !is_number(w))
        .map(|w| stem(w).to_string())
        .collect()
}

/// Each word of a requirement, weighted: a name (Prometheus, SLOs, Go) or
/// anything with a digit or symbol counts double, a plain word once.
fn weights(req: &str) -> HashMap<String, u32> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"[A-Za-zÀ-ÿ0-9+#.]{2,}"));
    let mut out = HashMap::new();
    for (k, m) in WORD.find_iter(req).enumerate() {
        let w = m.as_str();
        let low = w.to_lowercase();
        let low = stem(&low);
        if STOP.contains(low) || is_number(low) {
            continue;
        }
        let named = w.chars().enumerate().any(|(i, c)| {
            (c.is_uppercase() && (i > 0 || k > 0)) || c.is_ascii_digit() || matches!(c, '+' | '#')
        });
        let weight = out.entry(low.to_string()).or_default();
        *weight = std::cmp::max(*weight, if named { 2 } else { 1 });
    }
    out
}

/// A line of the CV, and where in it that is.
struct Line {
    text: String,
    place: String,
    words: HashSet<String>,
}

fn list(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Every highlight and skill of a CV.
fn cv_lines(cv: &Value) -> Vec<Line> {
    let mut out = Vec::new();
    let mut add = |text: String, place: &str| {
        if !py::strip(&text).is_empty() {
            let text = py::strip(&unmarked(&text)).to_string();
            out.push(Line {
                words: words(&text),
                place: place.to_string(),
                text,
            });
        }
    };
    for (title, entries) in fields(fields(cv).get("sections").unwrap_or(&Value::Null)) {
        let title = py::title(&title.replace('_', " "));
        for e in list(Some(entries)) {
            let e = match e {
                Value::String(s) => {
                    add(s.clone(), &title);
                    continue;
                }
                Value::Object(e) => e,
                _ => continue,
            };
            let named = ["company", "institution", "name", "label"]
                .iter()
                .find_map(|k| e.get(*k).filter(|v| py::truthy(v)));
            let place = match named {
                Some(v) => py::to_str(v),
                None => title.clone(),
            };
            for h in list(e.get("highlights")) {
                add(py::to_str(h), &place);
            }
            let (label, details) = (py::text(e.get("label")), py::text(e.get("details")));
            if !label.is_empty() && !details.is_empty() {
                add(format!("{label}: {details}"), &title);
            }
        }
    }
    out
}

/// The CV line that best backs a requirement, if any really does: two plain
/// words in common, or one name. Something you did wins a tie over a skill
/// you only list.
fn backing<'a>(req: &str, lines: &'a [Line]) -> Option<&'a Line> {
    static LISTED: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A[^:]{1,40}:[\s\x1c-\x1f]"));
    let want = weights(req);
    // Counted in halves.
    let (mut best, mut score) = (None, 0);
    for line in lines {
        let shared = want.iter().filter(|(w, _)| line.words.contains(*w));
        let n = shared.map(|(_, n)| 2 * n).sum::<u32>() + u32::from(!LISTED.is_match(&line.text));
        if n > score {
            (best, score) = (Some(line), n);
        }
    }
    best.filter(|_| score >= 4)
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// Questions, stories and asks for the next round, made here.
fn build(job: &Record, cv: &Value, kind: &str) -> Result<[(&'static str, Vec<Value>); 3], Error> {
    let lang = job["language"].as_str().unwrap_or_default();
    let tx = match lang {
        "fr" => FR,
        "es" => ES,
        "pt" => PT,
        _ => EN,
    };
    let reqs = requirements(&py::text(job.get("description")));
    let lines = cv_lines(cv);
    let question = |src: &str, q: String, why: &str, cv: &str| json!({"id": new_id(), "q": q, "src": src, "why": why, "cv": cv, "note": "", "state": ""});
    let mut questions = Vec::new();
    for r in reqs.iter().take(3) {
        let mut rest = r.chars();
        let first = rest.next().map(|c| c.to_lowercase().to_string());
        let req = first.unwrap_or_default() + rest.as_str();
        let proof = backing(r, &lines).map_or("", |l| &l.text);
        questions.push(question(
            "posting",
            tx.posting.replace("{req}", &req),
            r,
            proof,
        ));
    }
    // Claims with a number in them are the ones an interviewer tests.
    static DIGIT: LazyLock<Regex> = LazyLock::new(|| pattern(r"\d"));
    let claims = lines
        .iter()
        .filter(|l| DIGIT.is_match(&l.text) && !py::head(&l.text, 24).contains(':'));
    for l in claims.take(2) {
        questions.push(question(
            "cv",
            tx.cv.replace("{line}", l.text.trim_end_matches('.')),
            "",
            &format!("{} · {}", l.text, l.place),
        ));
    }
    let (asked, asks) = round(lang, kind);
    for q in asked.iter().chain([&tx.why]) {
        questions.push(question("round", q.to_string(), "", ""));
    }
    let stories = reqs.iter().map(|r| {
        let l = backing(r, &lines);
        json!({"req": r, "proof": l.map_or("", |l| &l.text), "where": l.map_or("", |l| &l.place)})
    });
    let asks = asks.iter().enumerate();
    let asks = asks.map(|(i, a)| json!({"id": new_id(), "q": a, "keep": i < 2}));
    Ok([
        ("questions", questions),
        ("stories", stories.collect()),
        ("asks", asks.collect()),
    ])
}

/// A question's words, however it is spaced and punctuated.
fn plain(q: Option<&Value>) -> String {
    let low = py::text(q).to_lowercase();
    let words = low.split(|c| !place::is_alnum(c) && c != '_');
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// The CV of an application: the one it was sent with, else the base CV.
/// Each is tried in turn until `take` finds what it is after.
fn from_cv<T>(
    ws: &Path,
    job: &Record,
    take: impl Fn(&Value) -> Result<Option<T>, Error>,
) -> Result<Option<T>, Error> {
    let own = py::text(job.get("cv_path"));
    if !own.is_empty() {
        if let Some(cv) = documents::cv(ws, &own)? {
            if let Some(found) = take(&cv)? {
                return Ok(Some(found));
            }
        }
    }
    let base = provenance::base_cv(ws)?;
    match base.map(|b| documents::cv(ws, &b.path)).transpose()? {
        Some(Some(cv)) => take(&cv),
        _ => Ok(None),
    }
}

/// The prep for an application's next round: what was saved (by you or an AI
/// client), else made here from the posting, the CV sent and the round.
pub fn interview(t: &Tracker, ws: &Path, id: &str) -> Result<Value, Error> {
    let job = t.get(ws, id)?;
    // The round being prepared for: the first one without an outcome.
    let rounds = job["rounds"].as_array().into_iter().flatten();
    let round = rounds
        .into_iter()
        .find(|r| !r.get("outcome").is_some_and(py::truthy))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let stored = job["prep"].as_object().filter(|p| !p.is_empty());
    let given = |k: &str| stored.and_then(|s| s.get(k)).filter(|v| py::truthy(v));
    let mut out = stored.cloned().unwrap_or_default();
    let local = given("questions").is_none();
    if local {
        let cv = from_cv(ws, &job, |cv| Ok(Some(cv.clone())))?.unwrap_or_default();
        let kind = py::text(round.get("kind"));
        for (part, mut made) in build(&job, &cv, &kind)? {
            // What you already did with it survives: the asks you kept, the
            // stories when the posting is gone.
            if part == "asks" {
                let old = list(given("asks"));
                for a in &mut made {
                    let q = plain(a.get("q"));
                    let same = old.iter().rfind(|o| plain(o.get("q")) == q);
                    if let Some(keep) = same.and_then(|o| o.get("keep")) {
                        a["keep"] = keep.clone();
                    }
                }
            }
            let made = match given(part) {
                Some(old) if made.is_empty() => old.clone(),
                _ => made.into(),
            };
            out.insert(part.into(), made);
        }
        if stored.is_none() {
            out.extend(["by", "at"].map(|k| (k.to_string(), json!(""))));
        }
        out.entry("cv_read").or_insert(json!(false));
    }
    out.insert("local".into(), json!(local));
    out.insert("round".into(), round);
    Ok(out.into())
}

/// Store the prep whole, as the app saves your notes.
pub fn save(t: &Tracker, ws: &Path, id: &str, prep: Option<&Value>) -> Result<Value, Error> {
    // Whatever cannot be answered here shows before anything is written.
    interview(t, ws, id)?;
    let prep = prep.filter(|p| py::truthy(p)).cloned();
    let data = Record::from_iter([("prep".to_string(), prep.unwrap_or_else(|| json!({})))]);
    t.update(ws, id, &data)?;
    interview(t, ws, id)
}

/// New questions from an AI client, stored as `by`'s, keeping what the user
/// wrote: the notes and rehearsal marks on a question asked again, and their
/// own questions.
pub fn write(t: &Tracker, ws: &Path, id: &str, new: &Record, by: &str) -> Result<Value, Error> {
    // What the user sees now, whether it was saved or made here.
    let shown = interview(t, ws, id)?;
    let mut prep = shown.as_object().cloned().unwrap_or_default();
    prep.remove("local");
    prep.remove("round");
    let old = |k: &str| list(shown.get(k)).to_vec();
    let (mine, asked) = (old("questions"), old("asks"));
    let mut questions = Vec::new();
    for q in list(new.get("questions")) {
        let mut q = q.clone();
        let same = plain(q.get("q"));
        if let Some(prev) = mine.iter().rfind(|p| plain(p.get("q")) == same) {
            q["id"] = prev["id"].clone();
            for k in ["note", "state"] {
                q[k] = prev.get(k).cloned().unwrap_or_else(|| json!(""));
            }
        }
        questions.push(q);
    }
    let seen: Vec<String> = questions.iter().map(|q| plain(q.get("q"))).collect();
    questions.extend(mine.into_iter().filter(|q| {
        (q["src"] == "you" || py::truthy(&q["note"])) && !seen.contains(&plain(q.get("q")))
    }));
    let given = |k: &str| new.get(k).filter(|v| py::truthy(v));
    let mut asks = match given("asks") {
        Some(a) => list(Some(a)).to_vec(),
        None => asked.clone(),
    };
    for a in &mut asks {
        let same = plain(a.get("q"));
        let kept = asked.iter().rfind(|o| plain(o.get("q")) == same);
        let kept = kept.and_then(|o| o.get("keep")).cloned();
        let own = a.get("keep").cloned().unwrap_or(json!(false));
        a["keep"] = kept.unwrap_or(own);
    }
    if let Some(stories) = given("stories") {
        prep.insert("stories".into(), stories.clone());
    }
    prep.insert("questions".into(), json!(questions));
    prep.insert("asks".into(), json!(asks));
    prep.entry("stories").or_insert(json!([]));
    prep.entry("cv_read").or_insert(json!(false));
    prep.insert("by".into(), json!(by));
    prep.insert("at".into(), json!(time::today()));
    let data = Record::from_iter([("prep".to_string(), json!(prep))]);
    t.update(ws, id, &data)?;
    interview(t, ws, id)
}

/// What an email about an application can say without asking: whose name to
/// sign, when you applied and met, and the posting's first duties.
pub fn draft(t: &Tracker, ws: &Path, id: &str) -> Result<Value, Error> {
    let job = t.get(ws, id)?;
    let you = from_cv(ws, &job, |cv| {
        Ok(Some(py::text(fields(cv).get("name"))).filter(|n| !n.is_empty()))
    })?;
    let history = job["status_history"].as_array().into_iter().flatten();
    let history: Vec<&Value> = history.collect();
    let when = |status: &str| {
        let first = history
            .iter()
            .find(|h| h.get("status").is_some_and(|s| s == status));
        first.map(|h| py::head(&py::text(h.get("at")), 10).to_string())
    };
    let duties: Vec<String> = bullets(&py::text(job.get("description")))
        .map(|d| d.trim_end_matches('.').to_string())
        .take(2)
        .collect();
    Ok(
        json!({"you": you.unwrap_or_default(), "applied": when("applied"),
              "interviewed": when("interviewing"), "duties": duties}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        Line {
            text: text.into(),
            place: "x".into(),
            words: words(text),
        }
    }

    #[test]
    fn a_requirement_finds_the_line_that_shows_it() {
        let cv = [
            line("Infrastructure: Kubernetes, Terraform, Go"),
            line("Moved 140 services from VMs to Kubernetes with no downtime"),
            line("Led the incident review practice"),
        ];
        let found = |r: &str| backing(r, &cv).map(|l| l.text.as_str());
        assert_eq!(found("Run our Kubernetes clusters"), Some(&*cv[1].text));
        assert_eq!(found("Improve incident reviews"), Some(&*cv[2].text));
        assert_eq!(found("Terraform at scale"), None, "first words are capital");
        assert_eq!(found("Write Terraform"), Some(&*cv[0].text));
        assert_eq!(found("Own on-call for payments"), None);
    }

    #[test]
    fn what_a_posting_asks_for() {
        let posting = "Intro\n\n- Run **our** `clusters`;\n  * short\n•\tOwn on-call.\nnot - this one\n-\n\n next line down";
        assert_eq!(
            requirements(posting),
            ["Run our clusters", "Own on-call", "next line down"]
        );
    }
}
