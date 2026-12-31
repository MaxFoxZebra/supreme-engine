//! A workspace full of made-up data, to see what the app looks like in use.
//!
//! Settings > Workspace > Sample data shows a separate folder in the app's
//! data folder, made from scratch each time: a base CV, its French, Spanish
//! and Brazilian Portuguese translations (a little behind the English one, so
//! the drift shows), CVs tailored for the applications furthest along, a few
//! cover letters, and about sixty applications spread over five months in
//! every status, with postings, notes, follow-ups and interviews coming up.
//! Dates are relative to today, so the funnel's weeks and the alerts always
//! have something current to show. Your own workspace is never written to.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use jiff::civil::{Date, DateTime, Weekday};
use jiff::{ToSpan, Zoned};
use serde::Deserialize;
use serde_json::{json, Value};
use unicode_normalization::UnicodeNormalization;

use crate::api::Here;
use crate::provenance::{self, fingerprint, unsure};
use crate::scans::Scans;
use crate::tracker::{self, Error, Record};
use crate::{documents, letters, library, py, translations, workspace};

const BASE: &str = "profile/my-cv.yaml";
const CV: &str = include_str!("sample/cv.yaml");
/// The two postings in English, by the kind of role, and one for each other
/// language.
const POSTINGS: [(&str, &str); 5] = [
    ("platform", include_str!("sample/posting-platform.md")),
    ("sre", include_str!("sample/posting-sre.md")),
    ("fr", include_str!("sample/posting-fr.md")),
    ("es", include_str!("sample/posting-es.md")),
    ("pt", include_str!("sample/posting-pt.md")),
];
const LETTERS: [(&str, &str); 4] = [
    ("en", include_str!("sample/letter-en.md")),
    ("fr", include_str!("sample/letter-fr.md")),
    ("es", include_str!("sample/letter-es.md")),
    ("pt", include_str!("sample/letter-pt.md")),
];

type Words = BTreeMap<String, Vec<String>>;

/// The names and the words, in sample/data.json. Every company there has a
/// logo in static/sample-logos: its mark from Simple Icons (CC0,
/// simpleicons.org) on a tile in its brand colour.
#[derive(Deserialize)]
struct Data {
    companies: Vec<Company>,
    zones: HashMap<String, String>,
    titles: Vec<String>,
    sources: Vec<Source>,
    notes: Vec<String>,
    first_names: Words,
    last_names: Words,
    scans: Vec<Found>,
    #[serde(rename = "match")]
    matches: Match,
    translations: BTreeMap<String, Translation>,
}

#[derive(Deserialize)]
struct Company {
    name: String,
    city: String,
    language: String,
}

#[derive(Deserialize)]
struct Source {
    name: String,
    weight: u64,
    interview_odds: f64,
}

#[derive(Deserialize)]
struct Found {
    scan: String,
    company: String,
    role: String,
    location: String,
    days_ago: i64,
    top_pick: bool,
    why: String,
    ratings: [i64; 5],
}

/// What an AI client said of each criterion, high, middling and low.
#[derive(Deserialize)]
struct Match {
    why: HashMap<String, [String; 3]>,
    summaries: [String; 4],
    strengths: Vec<String>,
    gaps: Vec<String>,
}

#[derive(Deserialize)]
struct Translation {
    headline: String,
    summary: String,
}

/// Chance, the same each time: what is made up does not change under the user
/// from one opening to the next. (SplitMix64.)
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn odds(&mut self, of: f64) -> bool {
        self.unit() < of
    }

    fn from(&mut self, low: i64, high: i64) -> i64 {
        low + (self.next() % (high - low + 1) as u64) as i64
    }

    fn pick<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[(self.next() % all.len() as u64) as usize]
    }

    fn some(&mut self, all: &[String], n: usize) -> Vec<String> {
        let mut left: Vec<&String> = all.iter().collect();
        let mut take = || left.remove((self.next() % left.len() as u64) as usize);
        (0..n).map(|_| take().clone()).collect()
    }
}

fn iso(t: DateTime) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%S").to_string()
}

fn minute(t: DateTime) -> String {
    t.strftime("%Y-%m-%dT%H:%M").to_string()
}

/// Interviews fall on working days: a Saturday or Sunday moves to Monday.
fn working(day: Date) -> Date {
    match day.weekday() {
        Weekday::Saturday => day.saturating_add(2.days()),
        Weekday::Sunday => day.saturating_add(1.days()),
        _ => day,
    }
}

fn days(t: DateTime, n: i64) -> DateTime {
    t.saturating_add(n.days())
}

fn age(t: DateTime, now: DateTime) -> i64 {
    let since = now.since(t).map(|s| s.get_days());
    since.map_or(0, i64::from)
}

/// How an application went: each status, and since when.
struct Course(Vec<(&'static str, DateTime)>);

impl Course {
    fn since(&self, status: &str) -> Option<DateTime> {
        self.0.iter().find(|s| s.0 == status).map(|s| s.1)
    }

    fn last(&self) -> (&'static str, DateTime) {
        *self.0.last().expect("it was saved, first")
    }

    fn json(&self) -> Value {
        let step = |s: &(&str, DateTime)| json!({"status": s.0, "at": iso(s.1)});
        self.0.iter().map(step).collect()
    }

    fn made_up(d: &mut Dice, odds: f64, start: DateTime, now: DateTime) -> Self {
        let mut all = vec![("pending", start)];
        let sent = days(start, d.from(0, 3)).saturating_add(d.from(1, 8).hours());
        if d.odds(0.9) && sent < now {
            all.push(("applied", sent));
            let waited = age(sent, now);
            if d.odds(odds) && waited > 5 {
                let met = days(sent, d.from(3, 16));
                all.push(("interviewing", met));
                let r = d.unit();
                if age(met, now) > 10 {
                    if r < 0.3 {
                        let offer = days(met, d.from(17, 24));
                        all.push(("offer", offer));
                        // Answered within a fortnight; only a recent one is
                        // still open.
                        if d.odds(0.6) || age(offer, now) > 12 {
                            let answer = *d.pick(&["accepted", "refused", "refused"]);
                            all.push((answer, days(offer, 4)));
                        }
                    } else if r < 0.7 {
                        all.push(("rejected_interviewing", days(met, d.from(9, 16))));
                    } else if r < 0.8 {
                        all.push(("ghosted_interviewing", days(met, 21)));
                    }
                }
            } else if waited > 6 {
                let r = d.unit();
                if r < 0.45 {
                    all.push(("rejected", days(sent, d.from(2, 20))));
                } else if r < 0.8 && waited > 21 {
                    all.push(("ghosted", days(sent, 21)));
                }
            }
        }
        all.retain(|s| s.1 <= now);
        Self(all)
    }
}

struct Maker {
    data: Data,
    dice: Dice,
    now: DateTime,
    logos: HashMap<String, String>,
}

impl Maker {
    /// Who you would know at an application by now: whoever brought it to
    /// you, a recruiter once they replied, the manager and an engineer once
    /// you interviewed.
    fn people(&mut self, company: &Company, source: &str, went: &Course) -> Result<Value, Error> {
        let (interviewed, sent) = (went.since("interviewing"), went.since("applied"));
        let heard = interviewed.or(went.since("rejected")).is_some();
        let mut roles = Vec::new(); // role, email, link, wrote
        let d = &mut self.dice;
        if source == "Referral" {
            roles.push(("Referral", d.odds(0.5), true, true));
        }
        if source == "Recruiter" || (heard && d.odds(0.7)) {
            roles.push(("Recruiter", true, false, true));
        }
        if interviewed.is_some() {
            if d.odds(0.75) {
                roles.push(("Hiring manager", d.odds(0.6), false, d.odds(0.5)));
            }
            if d.odds(0.4) {
                roles.push(("Interviewer", false, true, false));
            }
        }
        let plain = |s: &str| -> String {
            let s = s.to_lowercase();
            s.nfkd().filter(char::is_ascii_alphanumeric).collect()
        };
        let (firsts, lasts) = (
            &self.data.first_names[&company.language],
            &self.data.last_names[&company.language],
        );
        let mut out: Vec<Value> = Vec::new();
        for (role, email, link, wrote) in roles {
            let (first, last) = (d.pick(firsts), d.pick(lasts));
            let name = format!("{first} {last}");
            if out.iter().any(|p| p["name"] == *name) {
                continue;
            }
            let (first, last) = (plain(first), plain(last));
            let site = format!("{}.example", plain(&company.name));
            let mail = format!("{first}.{last}@{site}");
            let page = format!("https://www.linkedin.com/in/{first}-{last}-example");
            let wrote = sent.filter(|_| wrote).map(|sent| {
                let part = age(sent, self.now) as f64 * (0.2 + 0.7 * d.unit());
                days(sent, part as i64).date().to_string()
            });
            out.push(json!({
                "name": name, "role": role,
                "email": if email { mail } else { String::new() },
                "link": if link { page } else { String::new() },
                "last": wrote.unwrap_or_default(),
            }));
        }
        Ok(json!(tracker::clean_people(&json!(out))?))
    }

    /// The interview rounds an application at this point would have had: a
    /// screen first, then the rounds that led to where it is now. The next
    /// one, when there is an interview booked, is that interview.
    fn rounds(&self, went: &Course, people: &Value, next: Option<(DateTime, &str)>) -> Value {
        let Some(met) = went.since("interviewing") else {
            return json!([]);
        };
        let who = |role: &str| {
            let people = people.as_array().into_iter().flatten();
            let mut name = people
                .filter(|p| p["role"] == role)
                .map(|p| p["name"].clone());
            name.next_back().unwrap_or(json!(""))
        };
        let round = |n: usize, kind: &str, at: String, with: Value, outcome: &str| {
            json!({"id": format!("r{n}"), "kind": kind, "at": at, "tz": "", "with": with,
                   "outcome": outcome, "note": ""})
        };
        // A screen is booked in working hours. Past rounds are in your own
        // time: that is the clock the history keeps.
        let first = working(met.date()).at(15, 0, 0, 0);
        let then = working(days(first, 6).date()).at(15, 0, 0, 0);
        let last = working(days(then, 5).date()).at(15, 0, 0, 0);
        let screen = round(
            1,
            "Recruiter screen",
            minute(first),
            who("Recruiter"),
            "passed",
        );
        let boss = who("Hiring manager");
        let technical = |at, outcome| round(2, "Technical", at, boss.clone(), outcome);
        match went.last().0 {
            "interviewing" => {
                let at = next.map(|n| minute(n.0)).unwrap_or_default();
                let mut second = technical(at, "");
                second["tz"] = json!(next.map(|n| n.1).unwrap_or_default());
                json!([screen, second])
            }
            "rejected_interviewing" => json!([screen, technical(minute(then), "failed")]),
            "ghosted_interviewing" => json!([screen, technical(minute(then), "")]),
            _ => json!([
                screen,
                technical(minute(then), "passed"),
                round(3, "Final", minute(last), json!(""), "passed")
            ]),
        }
    }

    /// An application with everything the tracker keeps of one.
    fn job(&self, went: &Course, people: Value, rounds: Value, said: Value) -> Record {
        let mut job: Record = tracker::stored().map(|k| (k.into(), Value::Null)).collect();
        let company = py::to_str(&said["company"]);
        let site = company.to_lowercase().replace(' ', "-");
        let mail = people.as_array().into_iter().flatten();
        let mail = mail.map(|p| &p["email"]).find(|e| py::truthy(e)).cloned();
        let all = json!({
            "id": uuid::Uuid::new_v4().simple().to_string(),
            "url": format!("https://example.com/jobs/{site}"),
            "salary_currency": if said["location"] == "London" { "GBP" } else { "EUR" },
            "logo": self.logos.get(&company),
            "status": went.last().0,
            "status_history": went.json(),
            "created_at": iso(went.0[0].1),
            "updated_at": iso(went.last().1),
            "contact_email": mail.unwrap_or(json!("")),
            "people": people,
            "rounds": rounds,
        });
        for v in [all, said] {
            job.extend(v.as_object().cloned().unwrap_or_default());
        }
        job
    }

    /// One at random.
    fn chance(&mut self) -> Result<Record, Error> {
        let company = self.dice.pick(&self.data.companies);
        let company = Company {
            name: company.name.clone(),
            city: company.city.clone(),
            language: company.language.clone(),
        };
        let now = self.now;
        let weights: Vec<usize> = (0..self.data.sources.len())
            .flat_map(|i| vec![i; self.data.sources[i].weight as usize])
            .collect();
        let d = &mut self.dice;
        let title = d.pick(&self.data.titles).clone();
        let source = &self.data.sources[*d.pick(&weights)];
        let (source, odds) = (source.name.clone(), source.interview_odds);
        let start = days(now, -d.from(1, 150)).saturating_sub(d.from(0, 10).hours());
        let went = Course::made_up(d, odds, start, now);
        let status = went.last().0;
        // Most French companies post in French; the Spanish and Brazilian
        // ones here always post in their language.
        let lang = match company.language.as_str() {
            own @ ("es" | "pt") => own,
            "fr" if d.odds(0.6) => "fr",
            _ => "en",
        };
        let mut said = json!({
            "company": company.name, "title": title, "source": source, "location": company.city,
            "score": d.from(2, 5), "language": lang,
        });
        if d.odds(0.5) {
            let sre = title.contains("Reliability");
            let kind = match lang {
                "en" if sre => "sre",
                "en" => "platform",
                lang => lang,
            };
            said["description"] = json!(in_language(&POSTINGS, kind));
        }
        if d.odds(0.3) {
            said["notes"] = json!(d.pick(&self.data.notes));
        }
        if status == "applied" && d.odds(0.6) {
            // Some follow-ups already due, some coming.
            let day = working(days(now, d.from(-6, 8)).date());
            said["followup_date"] = json!(day.to_string());
        }
        let mut next = None;
        if status == "interviewing" && d.odds(0.7) {
            let day = working(days(now, d.from(1, 9)).date());
            let at = day.at(*d.pick(&[10, 11, 14, 16]), 0, 0, 0);
            // The time as the invitation gave it, in the employer's zone.
            let zone = self.data.zones.get(&company.city);
            said["interview_at"] = json!(iso(at));
            said["interview_tz"] = json!(zone);
            next = Some((at, zone.map_or("", String::as_str).to_string()));
        }
        if matches!(status, "offer" | "accepted" | "refused") {
            said["salary_offered"] = json!(d.pick(&[68000, 72000, 78000, 85000]));
        }
        let people = self.people(&company, &source, &went)?;
        let next = next.as_ref().map(|(at, zone)| (*at, zone.as_str()));
        let rounds = self.rounds(&went, &people, next);
        Ok(self.job(&went, people, rounds, said))
    }

    /// Two interviews abroad, so the time zones show: London is an hour
    /// behind Paris, São Paulo four or five.
    fn abroad(&self, london: bool) -> Result<Record, Error> {
        let (company, title, city, ahead, hour) = match london {
            true => ("Monzo", "Site Reliability Engineer", "London", 2, 10),
            false => ("Nubank", "Senior Platform Engineer", "São Paulo", 5, 14),
        };
        let (recruiter, manager) = match london {
            true => ("Sarah Okafor", "Tom Reid"),
            false => ("Mariana Lima", "Rafael Souza"),
        };
        let sent = days(self.now, -18);
        let went = Course(vec![
            ("pending", days(sent, -1)),
            ("applied", sent),
            ("interviewing", days(self.now, -6)),
        ]);
        let mail = recruiter.to_lowercase().replace(' ', ".");
        let people = json!(tracker::clean_people(&json!([
            {"name": recruiter, "role": "Recruiter", "last": days(self.now, -9).date().to_string(),
             "email": format!("{mail}@{}.example", company.to_lowercase())},
            {"name": manager, "role": "Hiring manager"},
        ]))?);
        let at = working(days(self.now, ahead).date()).at(hour, 0, 0, 0);
        let zone = &self.data.zones[city];
        let mut rounds = self.rounds(&went, &people, Some((at, zone)));
        if london {
            // One more, still to be set.
            rounds[1]["kind"] = json!("System design");
            let last = json!({"id": "r3", "kind": "Team fit", "at": "", "tz": "", "with": "",
                              "outcome": "", "note": ""});
            rounds.as_array_mut().expect("made as one").push(last);
        }
        let said = json!({
            "company": company, "title": title, "location": city, "score": 4,
            "source": if london { "Recruiter" } else { "LinkedIn" },
            "language": if london { "en" } else { "pt" },
            "description": in_language(&POSTINGS, if london { "sre" } else { "pt" }),
            "interview_at": iso(at), "interview_tz": zone,
            "notes": "Second round: system design, 60 minutes, video call.",
        });
        Ok(self.job(&went, people, rounds, said))
    }

    /// A plausible match, from five ratings: for requirements, experience,
    /// skills, domain and practicalities.
    fn matched(&mut self, ratings: [i64; 5]) -> Value {
        let said = &self.data.matches;
        let keys = [
            "requirements",
            "experience",
            "skills",
            "domain",
            "practical",
        ];
        let criteria: Vec<Value> = keys
            .iter()
            .zip(ratings)
            .map(|(k, r)| {
                let how = if r >= 4 { 0 } else { usize::from(r < 3) + 1 };
                json!({"key": k, "rating": r, "why": said.why[*k][how]})
            })
            .collect();
        let score = tracker::match_score(&criteria);
        let steps = [8.0, 6.5, 5.0];
        let summary = steps.iter().position(|s| score >= *s).unwrap_or(3);
        let strengths = self
            .dice
            .some(&said.strengths, if score < 6.5 { 2 } else { 3 });
        let gaps = self.dice.some(&said.gaps, if score >= 8.0 { 1 } else { 2 });
        json!({"criteria": criteria, "summary": said.summaries[summary],
               "strengths": strengths, "gaps": gaps})
    }
}

fn in_language<'a>(all: &[(&str, &'a str)], lang: &str) -> &'a str {
    let own = all.iter().find(|t| t.0 == lang);
    own.unwrap_or(&all[0]).1
}

/// Make the sample folder afresh and fill it. `applications` is how many to
/// make at random, beside the two interviews abroad: more shows how the app
/// holds up with a long search behind it.
pub fn build(h: &Here, ws: &Path, applications: u64) -> Result<Value, Error> {
    if !workspace::is_sample(&h.data, ws) {
        return unsure("a folder that is not the sample data's");
    }
    if ws.exists() {
        std::fs::remove_dir_all(ws)?;
    }
    for folder in ["profile", "applications", "tracker", "letters", "assets"] {
        std::fs::create_dir_all(ws.join(folder))?;
    }
    let data: Data = serde_json::from_str(include_str!("sample/data.json"))
        .map_err(|e| Error::Unsure(e.to_string()))?;
    let mut logos = HashMap::new();
    for c in &data.companies {
        if let Some(logo) = workspace::sample_logo(ws, &c.name)? {
            logos.insert(c.name.clone(), logo);
        }
    }
    let now = Zoned::now().datetime();
    let mut m = Maker {
        data,
        dice: Dice(20260923),
        now: now.date().at(now.hour(), now.minute(), now.second(), 0),
        logos,
    };

    let bases = cvs(h, ws, &m.data.translations)?;
    let mut jobs = Vec::new();
    for _ in 0..applications.clamp(1, 2000) {
        jobs.push(m.chance()?);
    }
    jobs.push(m.abroad(true)?);
    jobs.push(m.abroad(false)?);
    let tailored = tailor(h, ws, &bases, &mut jobs)?;
    score(ws, &mut m, &mut jobs)?;
    h.tracker.put_all(ws, &jobs)?;

    let written = tailored.iter().take(4);
    for &i in written.clone() {
        write_letter(h, ws, &jobs[i])?;
    }
    Ok(json!({
        "applications": jobs.len(),
        "tailored": tailored.len(),
        "letters": written.len(),
        "translations": m.data.translations.len(),
        "scans": found(h, ws, &mut m)?,
    }))
}

/// The base CV and its translations, by language.
fn cvs(
    h: &Here,
    ws: &Path,
    all: &BTreeMap<String, Translation>,
) -> Result<HashMap<String, String>, Error> {
    documents::write(ws, BASE, CV)?;
    provenance::set_base(ws, Some(BASE))?;
    let mut bases = HashMap::from([("en".to_string(), BASE.to_string())]);
    for (lang, words) in all {
        let made = translations::add(ws, &h.worker, BASE, lang)?;
        let rel = py::to_str(&made["path"]);
        let Some(text) = documents::text(ws, &rel)? else {
            return Err(documents::gone());
        };
        let patches = json!([
            {"path": ["cv", "headline"], "value": words.headline},
            {"path": ["cv", "sections", "summary", 0], "value": words.summary},
        ]);
        let ask = json!({"text": text, "patches": patches});
        let made = h.worker.call("edit", &ask)?;
        let Some(text) = made["steps"][0]["text"].as_str() else {
            return unsure("a translation with nothing translated in it");
        };
        documents::write(ws, &rel, text)?;
        translations::mark_current(ws, &rel)?;
        bases.insert(lang.clone(), rel);
    }
    // Then the English one moves on, so each has something to catch up on.
    headline(h, ws, BASE, "Senior Platform Engineer · Kubernetes, Go")?;
    Ok(bases)
}

fn headline(h: &Here, ws: &Path, rel: &str, now: &str) -> Result<(), Error> {
    let patch = json!([{"path": ["cv", "headline"], "value": now}]);
    h.documents(ws).edit(rel, &patch, "save").map(|_| ())
}

/// CVs for the applications furthest along: every one that reached an
/// interview was sent with one, and so were a few only awaiting a reply.
/// Which have one made for them, in that order.
fn tailor(
    h: &Here,
    ws: &Path,
    bases: &HashMap<String, String>,
    jobs: &mut [Record],
) -> Result<Vec<usize>, Error> {
    let rank = |j: &Record| match j["status"].as_str().unwrap_or_default() {
        "offer" => Some(0),
        "accepted" => Some(1),
        "interviewing" => Some(2),
        "refused" | "rejected_interviewing" | "ghosted_interviewing" => Some(3),
        "applied" => Some(4),
        _ => None,
    };
    let mut live: Vec<usize> = (0..jobs.len())
        .filter(|i| rank(&jobs[*i]).is_some())
        .collect();
    live.sort_by_key(|i| rank(&jobs[*i]));
    // One per language first, so every flag has a CV behind it.
    let mut order: Vec<usize> = ["en", "fr", "es", "pt"]
        .iter()
        .filter_map(|l| live.iter().copied().find(|i| jobs[*i]["language"] == *l))
        .collect();
    live.retain(|i| !order.contains(i));
    order.extend(live);
    let mut sent: HashMap<String, String> = HashMap::new();
    let mut tailored = Vec::new();
    for i in order {
        let (company, waiting) = (
            py::text(jobs[i].get("company")),
            jobs[i]["status"] == "applied",
        );
        if let Some(rel) = sent.get(&company) {
            // Two roles at one company: the CV made for the first went to both.
            if !waiting {
                jobs[i]["cv_path"] = json!(rel);
            }
            continue;
        }
        if waiting && tailored.len() >= 5 {
            continue;
        }
        let lang = py::text(jobs[i].get("language"));
        let from = bases.get(&lang).map_or(BASE, String::as_str);
        let site = company.to_lowercase().replace(' ', "-");
        let rel = match from == BASE {
            true => format!("profile/cv-{site}.yaml"),
            false => format!("profile/cv-{site}.{lang}.yaml"),
        };
        let text = documents::text(ws, from)?.ok_or_else(documents::gone)?;
        documents::write(ws, &rel, &text)?;
        library::lineage(ws, &rel, from)?;
        if from == BASE {
            headline(h, ws, &rel, &format!("Platform Engineer for {company}"))?;
        }
        jobs[i]["cv_path"] = json!(rel);
        sent.insert(company, rel);
        tailored.push(i);
    }
    Ok(tailored)
}

/// How each application with a posting matches the base CV, as an AI client
/// scored it: the Match column. One is out of date, the CV having moved on
/// since; the ones without a posting are not scored.
fn score(ws: &Path, m: &mut Maker, jobs: &mut [Record]) -> Result<(), Error> {
    let (cv, sig) = provenance::base_fingerprint(ws)?.unzip();
    let posted = jobs.iter_mut().filter(|j| py::truthy(&j["description"]));
    for (i, j) in posted.enumerate() {
        let fit = j["score"].as_i64().unwrap_or(3);
        let d = &mut m.dice;
        let ratings = [0; 5].map(|_| (fit + d.pick(&[-1, 0, 0, 1])).clamp(0, 5));
        let at = days(m.now, -d.from(0, 20));
        let mut made = m.matched(ratings);
        made["by"] = json!("claude");
        made["at"] = json!(iso(at));
        made["cv"] = json!(cv);
        made["cv_sig"] = match i {
            3 => json!("0".repeat(12)),
            _ => json!(sig),
        };
        made["posting_sig"] = json!(fingerprint(&py::text(j.get("description"))));
        j["match"] = tracker::clean_match(&made)?;
    }
    Ok(())
}

fn write_letter(h: &Here, ws: &Path, job: &Record) -> Result<(), Error> {
    let of = |k: &str| py::text(job.get(k));
    let ask = Record::from_iter([("job_id".to_string(), job["id"].clone())]);
    let made = letters::start(&h.tracker, ws, &h.saving, &ask)?;
    let rel = py::to_str(&made["path"]);
    let text = documents::text(ws, &rel)?.ok_or_else(documents::gone)?;
    let (Some(header), _) = letters::split(&text) else {
        return unsure("a letter without a header");
    };
    let body = in_language(&LETTERS, &of("language"));
    let body = body.replace("{title}", &of("title"));
    let body = body.replace("{company}", &of("company"));
    documents::write(ws, &rel, &format!("---\n{header}\n---\n\n{body}"))?;
    Ok(())
}

/// What two morning searches found and nobody has looked at yet: the cards in
/// Applications > Review.
fn found(h: &Here, ws: &Path, m: &mut Maker) -> Result<usize, Error> {
    let all = std::mem::take(&mut m.data.scans);
    let now = m.now;
    let day = |n: i64| days(now, -n).date().to_string();
    let mut jobs = Vec::new();
    for f in &all {
        let words = format!("{} {}", f.company, f.role).to_lowercase();
        let words = words.split(|c: char| !c.is_ascii_alphanumeric());
        let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
        let details = match f.top_pick {
            true => json!({"Top pick": true}),
            false => json!({}),
        };
        jobs.push(json!({
            "company": f.company, "role": f.role, "location": f.location, "scan": f.scan,
            "link": format!("https://example.com/scans/{}", words.join("-")),
            "posted": day(f.days_ago), "found": day(i64::from(f.days_ago >= 4)),
            "why": f.why, "details": details, "match": m.matched(f.ratings),
        }));
    }
    let scans = Scans {
        by: "claude",
        ..h.scans(ws)
    };
    scans.record(&Record::from_iter([("jobs".to_string(), json!(jobs))]))?;
    Ok(all.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_has_what_they_need() {
        let data: Data = serde_json::from_str(include_str!("sample/data.json")).unwrap();
        for c in &data.companies {
            assert!(data.first_names.contains_key(&c.language), "{}", c.name);
            assert!(data.last_names.contains_key(&c.language), "{}", c.name);
        }
    }

    #[test]
    fn chance_is_the_same_each_time_and_in_bounds() {
        let (mut a, mut b) = (Dice(1), Dice(1));
        for _ in 0..200 {
            let n = a.from(-3, 4);
            assert!((-3..=4).contains(&n) && n == b.from(-3, 4));
        }
        let words: Vec<String> = ["a", "b", "c"].map(String::from).into();
        let mut two = a.some(&words, 3);
        two.sort();
        assert_eq!(two, words);
    }

    #[test]
    fn interviews_are_on_working_days() {
        for (day, on) in [
            ("2026-10-02", "2026-10-02"),
            ("2026-10-03", "2026-10-05"),
            ("2026-10-04", "2026-10-05"),
        ] {
            assert_eq!(working(day.parse().unwrap()).to_string(), on);
        }
    }
}
