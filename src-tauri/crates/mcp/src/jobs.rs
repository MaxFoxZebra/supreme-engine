//! The user's applications, the people in them, their interviews, and the
//! jobs a scheduled search found.
//!
//! What a model cannot do here is structural rather than advised. There is
//! no tool that deletes, and none that takes a company or the notes, so a
//! model cannot destroy an application or paint over what the user wrote. A
//! title can be set, but only to the one the posting itself gives.

use cvstudio_core::tracker::{lifecycle, time, Filter, Record, Tracker};
use cvstudio_core::{applications, documents, languages, prep, provenance, py, scans, workspace};
use jiff::{tz::TimeZone, ToSpan, Zoned};
use serde_json::{json, Map, Value};

use crate::session::{at, say, Args, Call, Reply};
use crate::words::{no, s, Done};

type Said = Done<Reply>;

/// A posting runs to a few hundred words. Far fewer is usually a summary a
/// web fetch made of the page, which is no base for a tailored CV.
const THIN: usize = 150;

fn thin(words: usize) -> String {
    format!(
        "The posting saved is only {words} words, which looks like a summary rather than the \
         posting. Read the real one with read_posting on its link, or ask the user to paste it, \
         before tailoring anything to it."
    )
}

fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

fn tracker<'a>(c: &Call<'a>) -> &'a Tracker {
    &c.s.here.tracker
}

fn update(c: &Call, id: &str, data: Value) -> Done<Record> {
    let Value::Object(data) = data else {
        return no("nothing to change");
    };
    Ok(tracker(c).update(c.ws(), id, &data)?)
}

// --- what a scheduled search found --------------------------------------------

pub fn record_job_scan(c: &Call, a: &Args) -> Said {
    if a.list("jobs").is_empty() {
        return no("No jobs given.");
    }
    let r = c.scans().record(&a.0)?;
    let mut out = format!(
        "{} new job(s) waiting for the user in CV Studio; {} were already there and {} are \
         already applications. Saved in {}.",
        r["added"],
        r["already"],
        r["tracked"],
        say_of(&r, "file"),
    );
    let mut scored: Vec<&Value> = r["scored"].as_array().into_iter().flatten().collect();
    scored.sort_by(|a, b| score(b).total_cmp(&score(a)));
    if !scored.is_empty() {
        let each: Vec<String> = scored
            .iter()
            .map(|x| {
                format!(
                    "{}, {}: {:.1} (key {})",
                    say_of(x, "company"),
                    say_of(x, "role"),
                    score(x),
                    say_of(x, "key")
                )
            })
            .collect();
        out += &format!(" Scores: {}.", each.join("; "));
    }
    if r["written"] != true {
        out += " The spreadsheet cannot be written now (open in another program, most likely), \
                so they are queued and written as soon as it can be; the app shows them already.";
    }
    Ok(Reply::result(out))
}

fn score(x: &Value) -> f64 {
    x["score"].as_f64().unwrap_or_default()
}

fn say_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

pub fn job_scans(c: &Call, a: &Args) -> Said {
    let st = c.scans().state()?;
    let n = &st["counts"];
    let mut lines = vec![format!(
        "Scans folder: {}. Waiting: {}; added to applications: {}; passed on: {}.",
        say_of(&st, "folder"),
        n["new"],
        n["added"],
        n["skipped"]
    )];
    let problems = st["problems"].as_array().into_iter().flatten();
    lines.extend(problems.map(|p| format!("Problem: {}", py::to_str(p))));
    let new = st["new"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let limit = a.int("limit").unwrap_or(50).clamp(1, 500) as usize;
    for r in new.iter().take(limit) {
        let who = format!("{}, {}", say_of(r, "company"), say_of(r, "role"));
        let bits = [
            say_of(r, "found"),
            say_of(r, "scan"),
            &who,
            say_of(r, "location"),
            say_of(r, "link"),
        ];
        let bits: Vec<&str> = bits.into_iter().filter(|b| !b.is_empty()).collect();
        let why = match say_of(r, "why") {
            "" => String::new(),
            why => format!(". Why: {why}"),
        };
        let (bits, key) = (bits.join(" · "), say_of(r, "key"));
        lines.push(format!("- {bits}{why} (key {key})"));
    }
    if new.is_empty() {
        lines.push("Nothing is waiting.".into());
    }
    Ok(Reply::result(lines.join("\n")))
}

pub fn decide_job_scan(c: &Call, a: &Args) -> Said {
    let key = a.str("key");
    match a.str("decision") {
        "yes" => {
            let r = c.scans().add(key)?;
            let job = &r["job"];
            let named = format!(
                "{}, {} ({})",
                py::to_str(&job["company"]),
                py::to_str(&job["title"]),
                py::to_str(&job["id"])
            );
            if r["already"] == true {
                return Ok(Reply::result(format!("Already an application: {named}.")));
            }
            let read = match say_of(&r, "posting") {
                "read" => "with the posting read from its link",
                "unread" => "but its link could not be read: ask the user to paste the posting",
                _ => "with no link to read the posting from",
            };
            Ok(Reply::result(format!(
                "Added as an application, {read}: {named}. Next, unless the user only wanted it \
                 tracked: a CV tailored to it and the letter it asks for, as after add_job."
            )))
        }
        "no" => {
            c.scans().decide(&[key.to_string()], scans::SKIPPED)?;
            Ok(Reply::result(
                "Passed on. It stays in the scans folder, marked skipped.",
            ))
        }
        _ => no("decision is \"yes\" or \"no\"."),
    }
}

// --- logos --------------------------------------------------------------------

/// `~` in a path, as whoever wrote it means it.
fn home(path: &str) -> std::path::PathBuf {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    match (path.strip_prefix("~/"), std::env::var_os(var)) {
        (Some(rest), Some(home)) => std::path::PathBuf::from(home).join(rest),
        _ => path.into(),
    }
}

pub fn set_company_logo(c: &Call, a: &Args) -> Said {
    Ok(Reply::result(put_logo(c, a)?))
}

fn put_logo(c: &Call, a: &Args) -> Done<String> {
    let company = a.str("company");
    let (logo, kb) = if let Some(image) = a.some("image_path") {
        let (name, size) = workspace::save_logo(c.ws(), company, &home(image))?;
        let kb = (size as f64 / 1024.0 * 10.0).round() / 10.0;
        (name, py::float(kb))
    } else if let Some(website) = a.some("website") {
        let args = json!({"company": company, "website": website});
        let saved = c.worker().call("fetch_logo", &args)?;
        (say_of(&saved, "logo").to_string(), py::to_str(&saved["kb"]))
    } else {
        return no("Pass the company's website, or an image_path.");
    };
    let n = tracker(c).set_company_logo(c.ws(), company, &logo)?;
    Ok(if n == 0 {
        format!(
            "Saved {logo} ({kb} KB), but no application lists '{company}' yet, so nothing uses it."
        )
    } else {
        format!(
            "{company}: {logo} ({kb} KB), now shown on {n} application{}.",
            s(n)
        )
    })
}

// --- applications -------------------------------------------------------------

/// A document's path, checked before it is written onto an application: the
/// link is text, so nothing later would notice one that points at nothing.
/// Empty text takes the link away, as it does a date.
fn document(c: &Call, path: &str, field: &str) -> Done<Value> {
    if path.is_empty() {
        return Ok(Value::Null);
    }
    let rel = c.path(path)?;
    let file = c.ws().join(&rel);
    if !file.exists() {
        return no(format!("There is no document at {path}."));
    }
    if !(documents::is_letter(&rel) || provenance::is_cv(&file)) {
        return no(format!("{path} is not a CV or cover letter."));
    }
    // Which of the two a document is depends on where it lives, as in the app.
    match (field, rel.starts_with("letters/")) {
        ("cv_path", true) => no(format!("{rel} is a cover letter. Pass it as letter_path.")),
        ("letter_path", false) => no(format!("{rel} is a CV. Pass it as cv_path.")),
        _ => Ok(rel.into()),
    }
}

/// A job as a list needs it. The posting and the whole history are dead
/// weight there; which CV and letter went with it are not.
fn brief(job: &Record) -> Value {
    const KEEP: [&str; 16] = [
        "id",
        "title",
        "company",
        "status",
        "location",
        "url",
        "source",
        "followup_date",
        "interview_at",
        "interview_tz",
        "contact_email",
        "last_contact_at",
        "cv_path",
        "letter_path",
        "updated_at",
        "match",
    ];
    let mut out = Map::new();
    for k in KEEP {
        let v = at(job, k);
        if k == "match" {
            // The score alone, and whether it is out of date: enough to tell
            // which ones to score (again).
            let m = match py::truthy(v) {
                true => json!({"score": v["score"], "stale": py::truthy(&v["stale"])}),
                false => Value::Null,
            };
            out.insert(k.into(), m);
        } else if !v.is_null() {
            out.insert(k.into(), v.clone());
        }
    }
    out.into()
}

/// The status that is none: what the searches found and nobody decided on.
const FOUND: &str = "found";

/// The jobs waiting for the user's yes or no, as list_jobs lists them.
fn waiting(c: &Call, query: Option<&str>) -> Said {
    let st = c.scans().state()?;
    let query = query.map(plain).unwrap_or_default();
    let new = st["new"].as_array().into_iter().flatten().filter(|r| {
        let all = ["company", "role", "scan", "why"].map(|k| say_of(r, k));
        plain(&all.join(" ")).contains(&query)
    });
    let mut out: Vec<Value> = new
        .map(|r| {
            let mut one = json!({"key": r["key"], "status": FOUND, "title": r["role"]});
            for k in ["company", "location", "link", "scan", "found", "why"] {
                if py::truthy(&r[k]) {
                    one[k] = r[k].clone();
                }
            }
            one
        })
        .collect();
    let problems = st["problems"].as_array().into_iter().flatten();
    out.extend(problems.map(|p| json!({ "problem": p })));
    Ok(Reply::list(out))
}

pub fn list_jobs(c: &Call, a: &Args) -> Said {
    if a.some("status") == Some(FOUND) {
        return waiting(c, a.some("query"));
    }
    if let Some(status) = a.some("status") {
        a_status(status)?;
    }
    let filter = Filter {
        status: a.some("status"),
        q: a.some("query"),
        node: None,
    };
    let mut jobs = tracker(c).list(c.ws(), &filter)?;
    applications::mark_stale(c.ws(), &mut jobs)?;
    Ok(Reply::list(jobs.iter().map(brief).collect()))
}

pub fn read_job(c: &Call, a: &Args) -> Said {
    let mut one = [c.job(a.str("job_id"))?];
    applications::mark_stale(c.ws(), &mut one)?;
    let [mut job] = one;
    if a.yes("prep") {
        let its = prep::interview(tracker(c), c.ws(), a.str("job_id"))?;
        job.insert("interview_prep".into(), its);
    }
    Ok(Reply::record(&job.into()))
}

fn plain(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Applications that might be the one, best guess first.
fn candidates(
    c: &Call,
    company: &str,
    title: Option<&str>,
    sender: Option<&str>,
) -> Done<Vec<Record>> {
    let needle = plain(company);
    if needle.is_empty() {
        return Ok(vec![]);
    }
    let mut hits = Vec::new();
    for job in c.jobs()? {
        let name = plain(say(&job, "company"));
        // Either way round: the record says "Acme" and the mail says "Acme
        // Corporation", or the reverse.
        if name.is_empty() || !(name.contains(&needle) || needle.contains(&name)) {
            continue;
        }
        let mut points = if name == needle { 2 } else { 1 };
        let titled = title.map(plain).filter(|t| !t.is_empty());
        if titled.is_some_and(|t| say(&job, "title").to_lowercase().contains(&t)) {
            points += 2;
        }
        let from = sender.map(plain).filter(|e| !e.is_empty());
        if from.is_some_and(|e| plain(say(&job, "contact_email")) == e) {
            points += 3;
        }
        hits.push((points, job));
    }
    hits.sort_by_key(|(points, _)| std::cmp::Reverse(*points));
    Ok(hits.into_iter().map(|(_, job)| job).collect())
}

pub fn find_job(c: &Call, a: &Args) -> Said {
    let mut found = candidates(c, a.str("company"), a.text("title"), a.text("sender_email"))?;
    applications::mark_stale(c.ws(), &mut found)?;
    let note = match found.len() {
        0 => {
            "No application matches that company. Ask the user whether to add one rather than \
             assuming."
        }
        1 => "One match.",
        _ => "Several matches. Ask the user which one before writing.",
    };
    Ok(Reply::record(&json!({
        "candidates": found.iter().map(brief).collect::<Vec<_>>(),
        "confident": found.len() == 1,
        "note": note,
    })))
}

pub fn job_alerts(c: &Call, _: &Args) -> Said {
    let mut data = tracker(c).alerts(c.ws())?;
    let n = |k: &str| data["counts"][k].as_i64().unwrap_or(0);
    let parts: Vec<String> = [
        ("interview_soon", "interview(s) coming up"),
        ("followup_due", "follow-up(s) due"),
        ("interview_passed", "interview(s) with no outcome recorded"),
        ("silent", "application(s) with no reply"),
    ]
    .into_iter()
    .filter(|(k, _)| n(k) > 0)
    .map(|(k, what)| format!("{} {what}", n(k)))
    .collect();
    data["summary"] = json!(if parts.is_empty() {
        "Nothing needs attention.".into()
    } else {
        parts.join(", ")
    });
    Ok(Reply::record(&data))
}

pub fn calendar(c: &Call, a: &Args) -> Said {
    Ok(Reply::record(&ahead(c, a)?))
}

/// The interviews and follow-ups of the days to come.
pub fn ahead(c: &Call, a: &Args) -> Done<Value> {
    let days = match a.int("days_ahead").unwrap_or(14) {
        0 => 14,
        n => n.clamp(1, 90),
    };
    let now = Zoned::now();
    let horizon = now.checked_add(days.days())?;
    let since = now.checked_sub(2.hours())?;
    let (today, last) = (time::today(), horizon.strftime("%Y-%m-%d").to_string());
    let (mut interviews, mut followups) = (Vec::new(), Vec::new());
    for job in c.jobs()? {
        let with = |more: Value| {
            let mut out = json!({"job_id": at(&job, "id"), "company": at(&job, "company"),
                                 "title": at(&job, "title"), "status": at(&job, "status")});
            if let (Some(out), Value::Object(more)) = (out.as_object_mut(), more) {
                out.extend(more);
            }
            out
        };
        let when = say(&job, "interview_at");
        let zone = at(&job, "interview_tz").as_str().filter(|z| !z.is_empty());
        let moment = time::moment(&time::local(when, zone), None);
        if let Some(moment) = moment.filter(|m| *m >= since && *m <= horizon) {
            let minutes = "%Y-%m-%dT%H:%M%:z";
            interviews.push(with(json!({
                "interview_at": when, "interview_tz": at(&job, "interview_tz"),
                "local": moment.strftime(minutes).to_string(),
                "utc": moment.with_time_zone(TimeZone::UTC).strftime(minutes).to_string(),
            })));
        }
        let day = py::head(say(&job, "followup_date"), 10);
        if !day.is_empty() && !lifecycle::terminal(say(&job, "status")) && day <= last.as_str() {
            followups.push(with(json!({"date": day, "overdue": day < today.as_str()})));
        }
    }
    interviews.sort_by_key(|e| say_of(e, "utc").to_string());
    followups.sort_by_key(|e| say_of(e, "date").to_string());
    let late = followups.iter().filter(|f| f["overdue"] == true).count();
    let mut summary = format!(
        "{} interview(s) and {} follow-up(s) in the next {days} days",
        interviews.len(),
        followups.len()
    );
    if late > 0 {
        summary += &format!(", {late} overdue");
    }
    let mut out = json!({"days_ahead": days, "interviews": interviews, "followups": followups,
                         "summary": summary});
    if a.yes("ics") {
        out["ics"] = json!(tracker(c).ics(c.ws(), None)?);
    }
    Ok(out)
}

pub fn set_job_status(c: &Call, a: &Args) -> Said {
    let (id, status) = (a.str("job_id"), a.str("status"));
    // The store takes an empty one as no status, which is a draft.
    a_status(status)?;
    let job = c.job(id)?;
    let was = match say(&job, "status") {
        "" => "pending",
        was => was,
    };
    let was = was.to_string();
    if was != status {
        let question = format!(
            "Move {}, {} from \"{}\" to \"{}\"?",
            say(&job, "company"),
            say(&job, "title"),
            in_words(&was),
            in_words(status)
        );
        agreed(c, a, question, "Yes, move it", "No, leave it")?;
    }
    let mut row = update(
        c,
        id,
        json!({"status": status, "append_note": a.get("append_note")}),
    )?;
    let next = lifecycle::next(say(&row, "status")).unwrap_or(&[]);
    row.insert("next_statuses".into(), json!(next));
    if let Some(note) = lifecycle::unexpected(&was, status) {
        row.insert("note".into(), json!(note));
    }
    Ok(Reply::record(&row.into()))
}

/// The posting at a link, read by the worker.
fn posting(c: &Call, url: &str) -> Done<Value> {
    Ok(c.worker().call("read_posting", &json!({ "url": url }))?)
}

/// The same text, however it is written.
fn same(a: &str, b: &str) -> bool {
    plain(a) == plain(b)
}

pub fn update_job_tracking(c: &Call, a: &Args) -> Said {
    let id = a.str("job_id");
    let mut data = Map::new();
    let link = a.text("url");
    let web = |l: &str| {
        let l = plain(l);
        l.starts_with("http://") || l.starts_with("https://")
    };
    if link.is_some_and(|l| !l.is_empty() && !web(l)) {
        return no("url must start with http:// or https://");
    }
    if let Some(title) = a.text("title") {
        let job = c.job(id)?;
        let link = a.some("url").unwrap_or(say(&job, "url"));
        if link.is_empty() {
            return no(
                "This application has no link, so its title cannot be checked. Ask the user to \
                 rename it in the app.",
            );
        }
        let read = posting(c, link)?;
        let its = say_of(&read, "title");
        if !same(its, title) {
            return no(format!(
                "The posting's title is '{its}', not '{title}'. Only the posting's own title can \
                 be set here."
            ));
        }
        data.insert("title".into(), json!(its));
    }
    let set = |v: &str| if v.is_empty() { Value::Null } else { json!(v) };
    for k in [
        "interview_at",
        "interview_tz",
        "followup_date",
        "last_contact_at",
        "contact_email",
    ] {
        if let Some(v) = a.text(k) {
            data.insert(k.into(), set(v));
        }
    }
    for k in ["url", "location", "source"] {
        if let Some(v) = a.text(k) {
            data.insert(k.into(), set(v.trim()));
        }
    }
    if let Some(text) = a.text("description") {
        let job = c.job(id)?;
        let have = say(&job, "description");
        if !have.is_empty() && have.trim() != text.trim() && !a.yes("replace_posting") {
            let words = format!(
                "{} already has a posting saved ({} words), which you may have edited. Replace it \
                 with the new text ({} words)?",
                say(&job, "company"),
                count_words(have),
                count_words(text)
            );
            if !yes(
                c,
                "replace_posting",
                words,
                "Replace it",
                "Keep the one I have",
            )? {
                return no(
                    "A posting is already saved for this application, and the user may have \
                     edited it. Pass replace_posting=True only if they asked for it to be \
                     replaced.",
                );
            }
        }
        data.insert("description".into(), set(text.trim()));
    }
    for k in ["cv_path", "letter_path"] {
        if let Some(path) = a.text(k) {
            data.insert(k.into(), document(c, path, k)?);
        }
    }
    let mut note = a.some("append_note").map(String::from);
    // What may be refused comes first, so that a call is not half done.
    let person = Some(a.get("person")).and_then(Value::as_object);
    let person = person.map(|p| Args(p.clone()));
    if let Some(p) = &person {
        named(p)?;
    }
    let mut done = Map::new();
    if a.some("company_website").is_some() || a.some("logo_path").is_some() {
        let its = Args(Map::from_iter([
            ("company".to_string(), at(&c.job(id)?, "company").clone()),
            ("website".to_string(), a.get("company_website").clone()),
            ("image_path".to_string(), a.get("logo_path").clone()),
        ]));
        done.insert("logo_note".into(), json!(put_logo(c, &its)?));
    }
    if let Some(outcome) = a.text("round_outcome") {
        let decided = record_round(c, id, outcome, "")?;
        done.insert("rounds".into(), at(&decided, "rounds").clone());
    }
    if let Some(p) = &person {
        done.insert("people".into(), put_person(c, id, p)?);
    }
    if data.is_empty() && note.is_none() {
        if done.is_empty() {
            return no("Nothing to change.");
        }
        let mut job = c.job(id)?;
        job.extend(done);
        return Ok(Reply::record(&job.into()));
    }
    if a.text("interview_at") == Some("") {
        note.get_or_insert("Interview time cleared, no matching calendar event.".into());
    }
    data.insert("append_note".into(), json!(note));
    let mut out = update(c, id, data.into())?;
    if let Some(logo) = done.remove("logo_note") {
        out.insert("logo_note".into(), logo);
    }
    if let Some(words) = a.some("description").map(count_words) {
        if (1..THIN).contains(&words) {
            out.insert("posting_note".into(), json!(thin(words)));
        }
    }
    Ok(Reply::record(&out.into()))
}

/// Refuse what is not one of the statuses.
fn a_status(status: &str) -> Done<()> {
    if lifecycle::known(status) {
        return Ok(());
    }
    let all: Vec<&str> = lifecycle::LIFECYCLE.iter().map(|s| s.0).collect();
    no(format!(
        "'{status}' is not a status. One of: {}.",
        all.join(", ")
    ))
}

/// A status as the app names it to the user.
fn in_words(status: &str) -> &str {
    match status {
        "pending" => "Draft",
        "applied" => "Applied",
        "interviewing" => "Interviewing",
        "offer" => "Offer",
        "accepted" => "Accepted",
        "refused" => "Refused",
        "rejected" => "Rejected",
        "ghosted" => "Ghosted",
        "rejected_interviewing" => "Rejected after interview",
        "ghosted_interviewing" => "Ghosted after interview",
        other => other,
    }
}

/// Go on only once the user has said yes: asked by the client where it can
/// ask, whatever the model says they said; else on the model's word, given as
/// `confirmed`, and it is told what to ask when it has not.
fn agreed(c: &Call, a: &Args, question: String, do_it: &str, leave: &str) -> Done<()> {
    if c.who.asks {
        if yes(c, "agreed", question, do_it, leave)? {
            return Ok(());
        }
        return no("The user did not say yes, so nothing was changed. Leave it as it is.");
    }
    if a.yes("confirmed") {
        return Ok(());
    }
    no(format!(
        "Nothing was changed: this is the user's to decide. Ask them: {question} Once they have \
         said yes to exactly that, call again with confirmed=True."
    ))
}

/// A yes-or-no question for the user, in the client. False where it shows no
/// forms: the tool then says what it says to one that cannot ask.
fn yes(c: &Call, key: &'static str, message: String, do_it: &str, leave: &str) -> Done<bool> {
    let schema = json!({
        "type": "object",
        "properties": {"answer": {
            "type": "string", "title": "Your answer",
            "oneOf": [{"const": "yes", "title": do_it}, {"const": "no", "title": leave}],
        }},
        "required": ["answer"],
    });
    let said = c.ask(key, message, schema)?;
    Ok(said.is_some_and(|said| said["answer"] == "yes"))
}

/// How the round now waiting went: the first one with a time and no outcome,
/// else the first with no outcome.
pub fn record_round(c: &Call, id: &str, outcome: &str, how: &str) -> Done<Record> {
    if !matches!(outcome, "passed" | "failed") {
        return no("A round is \"passed\" or \"failed\".");
    }
    let job = c.job(id)?;
    let mut rounds = at(&job, "rounds").as_array().cloned().unwrap_or_default();
    let open = |r: &&mut Value| !py::truthy(&r["outcome"]);
    let which = rounds
        .iter()
        .position(|r| !py::truthy(&r["outcome"]) && py::truthy(&r["at"]));
    let round = match which {
        Some(i) => rounds.get_mut(i),
        None => rounds.iter_mut().find(open),
    };
    let Some(round) = round else {
        return no("No interview round of this application is waiting for an outcome.");
    };
    round["outcome"] = json!(outcome);
    let kind = round["kind"].as_str().filter(|k| !k.is_empty());
    let kind = kind.unwrap_or("The interview").to_string();
    let went = if outcome == "passed" {
        "passed"
    } else {
        "did not pass"
    };
    let note = format!("{kind}: {went}{how}.");
    update(c, id, json!({"rounds": rounds, "append_note": note}))
}

pub fn save_person(c: &Call, a: &Args) -> Said {
    let id = a.str("job_id");
    named(a)?;
    let people = put_person(c, id, a)?;
    Ok(Reply::record(&json!({"people": people, "id": id})))
}

/// Refuse a person nobody could tell from another.
fn named(a: &Args) -> Done<()> {
    match a.some("name").or(a.some("email")) {
        Some(_) => Ok(()),
        None => no("Give the person at least a name or an email."),
    }
}

/// Add someone to an application, or complete who is there already.
fn put_person(c: &Call, id: &str, a: &Args) -> Done<Value> {
    let (name, email) = (a.some("name"), a.some("email"));
    let job = c.job(id)?;
    let mut people = at(&job, "people").as_array().cloned().unwrap_or_default();
    let known = |k: &str, v: Option<&str>| {
        let v = v?;
        people.iter().position(|p| same(say_of(p, k), v))
    };
    let which = match known("email", email).or_else(|| known("name", name)) {
        Some(i) => i,
        None => {
            people.push(json!({"name": "", "email": "", "role": "", "link": "", "last": ""}));
            people.len() - 1
        }
    };
    for k in ["name", "email", "role", "link"] {
        let Some(v) = a.text(k).map(str::trim).filter(|v| !v.is_empty()) else {
            continue;
        };
        // The same address written differently is the same address.
        if k != "email" || !same(say_of(&people[which], k), v) {
            people[which][k] = json!(v);
        }
    }
    let job = update(c, id, json!({ "people": people }))?;
    Ok(at(&job, "people").clone())
}

// --- interviews and scores ----------------------------------------------------

pub fn get_interview_prep(c: &Call, a: &Args) -> Said {
    Ok(Reply::record(&prep::interview(
        tracker(c),
        c.ws(),
        a.str("job_id"),
    )?))
}

pub fn save_interview_prep(c: &Call, a: &Args) -> Said {
    let or = |v: &Value, other: &str| match py::truthy(v) {
        true => v.clone(),
        false => json!(other),
    };
    let questions = a.list("questions").iter().filter(|q| q.is_object());
    let questions: Vec<Value> = questions
        .map(|x| {
            json!({"q": x["q"], "src": or(&x["src"], "round"), "why": or(&x["why"], ""),
                   "cv": or(&x["cv"], ""), "note": "", "state": ""})
        })
        .collect();
    let mut data = Map::from_iter([("questions".to_string(), json!(questions))]);
    if a.get("stories").is_array() {
        data.insert("stories".into(), a.get("stories").clone());
    }
    if a.get("asks").is_array() {
        let asks = a.list("asks").iter().filter(|q| q.is_string());
        let asks: Vec<Value> = asks.map(|q| json!({"q": q, "keep": true})).collect();
        data.insert("asks".into(), json!(asks));
    }
    let done = prep::write(tracker(c), c.ws(), a.str("job_id"), &data, c.by())?;
    Ok(Reply::record(&done))
}

/// How good a match is, in a word.
fn band(score: f64) -> &'static str {
    match score {
        s if s >= 9.0 => "top",
        s if s >= 7.0 => "strong",
        s if s >= 5.0 => "good",
        s if s >= 3.0 => "fair",
        _ => "weak",
    }
}

pub fn score_job(c: &Call, a: &Args) -> Said {
    let id = a.str("job_id");
    let job = c.job(id)?;
    let posting = say(&job, "description");
    if posting.trim().is_empty() {
        return no(
            "This application has no posting saved to score against. Save it first \
             (update_job_tracking with description, or read_posting on its link).",
        );
    }
    let Some((cv, sig)) = provenance::base_fingerprint(c.ws())? else {
        return no(
            "There is no base CV to score against. Ask the user which CV it is, then set_base_cv.",
        );
    };
    let made = json!({
        "criteria": a.get("criteria"), "summary": a.get("summary"),
        "strengths": a.list("strengths"), "gaps": a.list("gaps"),
        "by": c.by(), "at": time::now(), "cv": cv, "cv_sig": sig.unwrap_or_default(),
        "posting_sig": provenance::fingerprint(posting),
    });
    let saved = update(c, id, json!({ "match": made }))?;
    let mut m = at(&saved, "match").clone();
    m["stale"] = json!([]);
    m["band"] = json!(band(score(&m)));
    Ok(Reply::record(&m))
}

// --- new applications ---------------------------------------------------------

pub fn add_job(c: &Call, a: &Args) -> Said {
    let company = a.str("company");
    let mut title = a.str("title").to_string();
    let status = a.some("status").unwrap_or("pending");
    a_status(status)?;
    let sent = status != "pending";
    let mut asked = false;
    if !a.yes("confirmed_new") {
        let have = candidates(c, company, Some(&title), None)?;
        if !have.is_empty() {
            let listed: Vec<String> = have
                .iter()
                .map(|j| format!("{} ({})", say(j, "title"), say(j, "status")))
                .collect();
            let listed = listed.join("; ");
            // One question, not two: the answer to it covers the status.
            let marked = match sent {
                true => format!(" It would be added as \"{}\".", in_words(status)),
                false => String::new(),
            };
            let question = format!(
                "You already have {company}: {listed}. Is \"{title}\" a different \
                 application?{marked}"
            );
            if !yes(c, "different_job", question, "Yes, add it", "No, leave it")? {
                return no(format!(
                    "{company} already has: {listed}. If this is genuinely a different \
                     application, ask the user, then call again with confirmed_new=True."
                ));
            }
            asked = true;
        }
    }
    if sent && !asked {
        let question = format!("Add {company}, {title} as \"{}\"?", in_words(status));
        agreed(c, a, question, "Yes, add it", "No, leave it")?;
    }
    let mut notes = Map::new();
    let mut note = |k: &str, v: String| notes.insert(k.into(), json!(v));
    let mut description = a.some("description").map(String::from);
    let mut location = a.some("location").map(String::from);
    let mut told = false;
    if let Some(url) = a.some("url") {
        match posting(c, url) {
            // The application matters, reading its link does not.
            Err(why) => {
                let why = why.why();
                note(
                    "posting_note",
                    format!(
                        "Could not read the posting from its link ({why}). The title and text \
                         are the ones you passed."
                    ),
                );
                told = true;
            }
            Ok(read) => {
                let its = say_of(&read, "title").to_string();
                if !same(&its, &title) {
                    note(
                        "title_note",
                        format!("The posting's own title is '{its}'; used instead of '{title}'."),
                    );
                }
                title = its;
                if !say_of(&read, "description").is_empty() {
                    description = Some(say_of(&read, "description").into());
                    let via = say_of(&read, "via");
                    note("posting_note", format!("Posting text read from {via}."));
                    told = true;
                }
                let there = say_of(&read, "location");
                location = location.or((!there.is_empty()).then(|| there.into()));
            }
        }
    }
    let words = count_words(description.as_deref().unwrap_or_default());
    if !told && (1..THIN).contains(&words) {
        note("posting_note", thin(words));
    }
    let body = json!({
        "company": company, "title": title, "status": a.get("status"), "url": a.get("url"),
        "location": location, "source": a.get("source"), "description": description,
        "contact_email": a.get("contact_email"),
        "language": a.some("language").map(languages::code_of),
        // A company has a logo already if an earlier application to it did.
        "logo": workspace::stored_logo(c.ws(), company),
    });
    let Value::Object(body) = body else {
        unreachable!("made as one")
    };
    let detect = |text: &str| languages::detect(text).map(String::from);
    let mut job = tracker(c).add(c.ws(), &body, detect)?;
    let logo = if py::truthy(at(&job, "logo")) {
        format!("Reused the logo already saved for {company}.")
    } else if let Some(website) = a.some("company_website") {
        let args = json!({"company": company, "website": website});
        match c.worker().call("fetch_logo", &args) {
            Ok(saved) => {
                let name = say_of(&saved, "logo");
                tracker(c).set_company_logo(c.ws(), company, name)?;
                job.insert("logo".into(), json!(name));
                format!("Fetched from {}.", say_of(&saved, "from"))
            }
            Err(why) => {
                format!("No logo: {why}. It shows the company's initials instead.")
            }
        }
    } else {
        "No logo. Pass company_website to update_job_tracking to add one.".into()
    };
    job.insert("logo_note".into(), json!(logo));
    job.extend(notes);
    job.insert(
        "next".into(),
        json!(
            "Score it against the base CV with score_job once you have read both. Unless the \
             user asked only to track it: tailor a CV for it (create_cv copying the base CV in \
             the posting's language, edit_cv_fields, render_cv, ats_check with this job_id, then \
             update_job_tracking with cv_path), then the motivation text its form asks for: \
             write_letter with this job_id, a short answer when the form asks a question \
             instead, or none when it has no place for one. Report what you wrote, any gap, and \
             any screening questions you could see on the form."
        ),
    );
    Ok(Reply::record(&job.into()))
}

pub fn read_posting(c: &Call, a: &Args) -> Said {
    Ok(Reply::record(&posting(c, a.str("url"))?))
}
