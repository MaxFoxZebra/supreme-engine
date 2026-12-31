//! The job search in the conversation: how it is going, one application, and
//! what needs the user today.
//!
//! Each answers a short text, which is what the model reasons about, and the
//! data of a view (server/static/mcp-jobs.html), which only a client that
//! shows views is sent. The view asks for more through job_view_data, hidden
//! from the model; a status moved there is the user's own doing.

use std::collections::{HashMap, HashSet};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use cvstudio_core::tracker::report::{
    applied_at, median, reply_days, INTERVIEW_SOON_DAYS, SILENT_DAYS,
};
use cvstudio_core::tracker::{lifecycle, time, waiting_round, Record};
use cvstudio_core::{py, review, workspace};
use jiff::{civil::Date, ToSpan, Zoned};
use serde_json::{json, Map, Value};

use crate::jobs::record_round;
use crate::session::{at, for_views, label, say, Args, Call, Reply};
use crate::words::{line, no, or_null, s, Done};

type Said = Done<Reply>;

/// How far an application can get, and the name of each stage.
const STAGES: [(&str, &str); 5] = [
    ("applied", "Applied"),
    ("replied", "Replied"),
    ("interviewed", "Interviewed"),
    ("offer", "Offer"),
    ("accepted", "Accepted"),
];

const OUTCOMES: [(&str, &str); 9] = [
    ("applied", "Waiting for a reply"),
    ("rejected", "Rejected before an interview"),
    ("ghosted", "No reply, gave up"),
    ("interviewing", "Interviewing now"),
    ("rejected_interviewing", "Rejected after interviews"),
    ("ghosted_interviewing", "No reply after interviews"),
    ("offer", "Offer to decide on"),
    ("accepted", "Accepted"),
    ("refused", "Offer declined"),
];

/// Where an application stopped, between each stage and the next.
const STOPPED: [&[(&str, &str)]; 4] = [
    &[("applied", "waiting"), ("ghosted", "no reply")],
    &[("rejected", "rejected")],
    &[
        ("interviewing", "still interviewing"),
        ("rejected_interviewing", "rejected"),
        ("ghosted_interviewing", "no reply"),
    ],
    &[("offer", "deciding"), ("refused", "declined")],
];

/// How many of a list a view is given.
const MOST: usize = 80;

fn status_label(status: &str) -> &str {
    match status {
        "pending" => "Not sent yet",
        "applied" => "Applied",
        "interviewing" => "Interviewing",
        "offer" => "Offer",
        "accepted" => "Accepted",
        "refused" => "Declined",
        "rejected" => "Rejected",
        "ghosted" => "No reply",
        "rejected_interviewing" => "Rejected after interviews",
        "ghosted_interviewing" => "No reply after interviews",
        other => other,
    }
}

/// Whether an application in this status got to a stage.
fn got_to(stage: usize, status: &str) -> bool {
    match stage {
        1 => got_to(0, status) && !matches!(status, "applied" | "ghosted"),
        4 => status == "accepted",
        n => lifecycle::reached([1, 1, 2, 3][n]).contains(&status),
    }
}

/// 0 sent, 1 replied, 2 interviewed, 3 an offer, 4 accepted.
fn reached(status: &str) -> usize {
    (0..5).rev().find(|n| got_to(*n, status)).unwrap_or(0)
}

/// The day it was sent, or, for one that was added as sent, the day it was
/// added.
fn applied_on(job: &Record) -> Option<&str> {
    if let Some(at) = applied_at(job).filter(|at| !at.is_empty()) {
        return Some(py::head(at, 10));
    }
    let added = py::head(say(job, "created_at"), 10);
    (say(job, "status") != "pending" && !added.is_empty()).then_some(added)
}

fn date(text: &str) -> Option<Date> {
    py::head(text, 10).parse().ok()
}

/// Whole days since a day; negative when it is ahead.
fn days_ago(day: Date) -> i64 {
    let ago = day.until(Zoned::now().date());
    ago.map_or(0, |s| s.get_days().into())
}

fn row(job: &Record) -> Value {
    json!({"id": at(job, "id"), "company": line(at(job, "company"), 60),
           "title": line(at(job, "title"), 80), "status": at(job, "status"),
           "applied": applied_on(job)})
}

fn rows<'a>(jobs: impl Iterator<Item = &'a &'a Record>) -> Vec<Value> {
    jobs.take(MOST).map(|j| row(j)).collect()
}

/// A share in whole percents.
fn percent(part: usize, of: usize) -> Option<i64> {
    (of > 0).then(|| py::round(100.0 * part as f64 / of as f64))
}

/// A company's logo, inline, when it is small enough to carry.
pub fn logo_uri(c: &Call, job: &Record) -> Option<String> {
    let rel = workspace::logo(c.ws(), say(job, "logo"))?;
    let ext = rel.rsplit_once('.')?.1.to_lowercase();
    let kind = match ext.as_str() {
        "svg" => "svg+xml",
        "jpg" => "jpeg",
        "png" | "jpeg" | "webp" | "gif" => &ext,
        _ => return None,
    };
    let data = std::fs::read(c.ws().join(rel)).ok()?;
    let small = data.len() < 80_000;
    small.then(|| format!("data:image/{kind};base64,{}", BASE64.encode(data)))
}

// --- how it is going ----------------------------------------------------------

struct Source {
    name: String,
    count: usize,
    replied: usize,
}

/// One or two plain sentences on where the search is losing applications,
/// worked out from the numbers: the view opens with them, and the model is
/// there to say more.
fn insight(counts: &[usize; 5], sources: &[Source], sent: &[&Record]) -> Vec<String> {
    let n = sent.len();
    if n < 3 {
        return vec![format!(
            "Too early to read much: {n} application{} so far.",
            s(n)
        )];
    }
    let mut out = Vec::new();
    // Each step counts only what has an outcome there: an application still
    // waiting, or an interview still going, is not lost.
    let now = |status: &str| sent.iter().filter(|j| say(j, "status") == status).count();
    let still = [0, now("applied"), 0, now("interviewing")];
    let worst = (1..4)
        .filter(|i| counts[i - 1] >= still[*i] + 3)
        .map(|i| (counts[i] as f64 / (counts[i - 1] - still[i]) as f64, i))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match worst {
        Some((_, 1)) => out.push(format!(
            "Most of what is lost is lost early: {} of {} applications have had no answer. \
             Tailoring each one, and following up, is where to work.",
            counts[0] - counts[1],
            counts[0]
        )),
        Some((_, 2)) => out.push(format!(
            "Your applications get answers ({}% replied), but {} of {} replies were rejections \
             before an interview: the CV is read, and not yet convincing for these roles.",
            percent(counts[1], n).unwrap_or(0),
            counts[1] - counts[2],
            counts[1]
        )),
        Some(_) => out.push(format!(
            "You reach interviews ({} so far) but {}: interview preparation is where to look.",
            counts[2],
            if counts[3] == 0 {
                "no offer yet"
            } else {
                "few offers"
            }
        )),
        None => {}
    }
    let good: Vec<&Source> = sources
        .iter()
        .filter(|r| r.count >= 2 && r.name != UNKNOWN)
        .collect();
    let rate = |r: &Source| r.replied as f64 / r.count as f64;
    let mut best: Option<&Source> = None;
    for r in &good {
        let better = |b: &Source| (rate(r), r.count) > (rate(b), b.count);
        if best.is_none_or(better) {
            best = Some(r);
        }
    }
    if let Some(best) = best.filter(|_| good.len() >= 2) {
        let (replied, all) = good
            .iter()
            .fold((0, 0), |(r, c), s| (r + s.replied, c + s.count));
        if rate(best) > replied as f64 / all as f64 + 0.1 {
            out.push(format!(
                "{} works best: {} of {} replied.",
                best.name, best.replied, best.count
            ));
        }
    }
    out
}

/// Where a job was found, when nobody said.
const UNKNOWN: &str = "Not recorded";

/// Applications per week, Monday to Sunday, or per month, from the first one:
/// empty months before the search began say nothing.
fn series(sent: &[&Record], by_month: bool) -> Vec<Value> {
    let days: Vec<Date> = sent.iter().filter_map(|j| date(applied_on(j)?)).collect();
    let start = |d: Date| match by_month {
        true => d.first_of_month(),
        false => d
            .checked_sub(i64::from(d.weekday().to_monday_zero_offset()).days())
            .unwrap_or(d),
    };
    let mut counts: HashMap<Date, usize> = HashMap::new();
    for d in &days {
        *counts.entry(start(*d)).or_default() += 1;
    }
    let mut out = Vec::new();
    let mut at = counts.keys().min().copied();
    let today = Zoned::now().date();
    while let Some(d) = at.filter(|d| *d <= today) {
        let key = d.strftime(if by_month { "%Y-%m" } else { "%Y-%m-%d" });
        out.push(json!({"key": key.to_string(), "count": counts.get(&d).unwrap_or(&0)}));
        let step = if by_month { 1.month() } else { 7.days() };
        at = d.checked_add(step).ok();
    }
    out
}

fn stats(c: &Call, days: Option<i64>) -> Done<Value> {
    let jobs = c.jobs()?;
    let days = days.filter(|d| *d > 0);
    let since = match days {
        Some(d) => {
            let from = Zoned::now().date().checked_sub(d.min(100_000).days())?;
            Some(from.to_string())
        }
        None => None,
    };
    let sent: Vec<&Record> = jobs
        .iter()
        .filter(|j| say(j, "status") != "pending")
        .filter(|j| {
            applied_on(j).is_some_and(|on| since.as_deref().is_none_or(|since| on >= since))
        })
        .collect();
    let in_status = |status: &'static str| {
        let same = move |j: &&&Record| say(j, "status") == status;
        sent.iter().filter(same)
    };
    let mut counts = [0; 5];
    let mut stages = Vec::new();
    for (i, (key, label)) in STAGES.iter().enumerate() {
        let there = || sent.iter().filter(|j| got_to(i, say(j, "status")));
        counts[i] = there().count();
        let before = i.checked_sub(1).and_then(|p| percent(counts[i], counts[p]));
        stages.push(json!({"key": key, "label": label, "count": counts[i],
                           "of_previous": before, "jobs": rows(there())}));
    }
    let part = |(key, label): &(&'static str, &'static str)| {
        let n = in_status(key).count();
        let part = json!({"key": key, "label": label, "count": n, "jobs": rows(in_status(key))});
        (n > 0).then_some(part)
    };
    let outcomes: Vec<Value> = OUTCOMES.iter().filter_map(part).collect();
    let drops: Vec<Vec<Value>> = STOPPED
        .iter()
        .map(|between| between.iter().filter_map(part).collect())
        .collect();
    let mut sources: Vec<Source> = Vec::new();
    for j in &sent {
        let name = match line(at(j, "source"), 40) {
            n if n.is_empty() => UNKNOWN.into(),
            n => n,
        };
        let i = match sources.iter().position(|r| r.name == name) {
            Some(i) => i,
            None => {
                sources.push(Source {
                    name,
                    count: 0,
                    replied: 0,
                });
                sources.len() - 1
            }
        };
        sources[i].count += 1;
        sources[i].replied += usize::from(got_to(1, say(j, "status")));
    }
    sources.sort_by_key(|r| std::cmp::Reverse(r.count));
    sources.truncate(8);
    let mut dots: Vec<Value> = sent
        .iter()
        .map(|j| {
            let mut dot = row(j);
            dot["reached"] = json!(reached(say(j, "status")));
            dot
        })
        .collect();
    dots.sort_by_key(|d| py::to_str(&d["applied"]));
    dots.drain(..dots.len().saturating_sub(400));
    let by_month = days.is_none_or(|d| d > 180);
    let replies: Vec<i64> = sent.iter().filter_map(|j| reply_days(j)).collect();
    let drafts = jobs
        .iter()
        .filter(|j| say(j, "status") == "pending")
        .count();
    let n = sent.len();
    let listed: Vec<Value> = sources
        .iter()
        .map(|r| json!({"source": r.name, "count": r.count, "replied": r.replied}))
        .collect();
    Ok(json!({
        "view": "job-stats", "days": days, "since": since,
        "insight": insight(&counts, &sources, &sent), "drops": drops, "dots": dots,
        "totals": {
            "applications": n, "replied": counts[1], "reply_rate": percent(counts[1], n),
            "interviewed": counts[2], "interview_rate": percent(counts[2], n),
            "offers": counts[3], "median_reply_days": median(replies), "drafts": drafts,
        },
        "stages": stages, "outcomes": outcomes,
        "series": {"by": if by_month { "month" } else { "week" }, "points": series(&sent, by_month)},
        "sources": listed,
    }))
}

fn each(v: &Value, one: impl Fn(&Value) -> String) -> String {
    let all: Vec<String> = v.as_array().into_iter().flatten().map(one).collect();
    all.join(", ")
}

/// The numbers for the model, without the lists.
fn stats_text(st: &Value) -> String {
    let t = &st["totals"];
    let over = match st["days"].as_i64() {
        Some(d) => format!("last {d} days"),
        None => "all time".into(),
    };
    let name = |v: &Value| v["label"].as_str().unwrap_or_default().to_string();
    let funnel = each(&st["stages"], |s| {
        let share = s["of_previous"].as_i64();
        let share = share.map_or(String::new(), |p| format!(" ({p}%)"));
        format!("{} {}{share}", name(s), s["count"])
    });
    let median = match t["median_reply_days"].as_i64() {
        Some(d) => d.to_string(),
        None => "no replies yet".into(),
    };
    let mut lines = vec![
        format!(
            "Job search, {over}: {} applications sent, {} drafts not sent.",
            t["applications"], t["drafts"]
        ),
        format!("Funnel: {}.", funnel.replace(", ", " → ")),
        format!("Median days to a reply: {median}."),
        format!(
            "Where they stand: {}.",
            each(&st["outcomes"], |o| format!(
                "{} {}",
                name(o).to_lowercase(),
                o["count"]
            ))
        ),
        format!(
            "By source (sent, replied): {}.",
            each(&st["sources"], |r| format!(
                "{} {}/{}",
                py::to_str(&r["source"]),
                r["count"],
                r["replied"]
            ))
        ),
    ];
    let insight = st["insight"].as_array().into_iter().flatten();
    let insight: Vec<&str> = insight.filter_map(Value::as_str).collect();
    if !insight.is_empty() {
        lines.push(format!("The view opens with: {}", insight.join(" ")));
    }
    lines.join("\n")
}

pub fn job_stats(c: &Call, a: &Args) -> Said {
    let st = stats(c, a.int("days"))?;
    Ok(Reply::view(stats_text(&st), st, c.who.views))
}

// --- one application ----------------------------------------------------------

/// The one thing to do about an application now, if any.
fn next_step(job: &Record) -> Value {
    let status = say(job, "status");
    let due = say(job, "followup_date");
    if !due.is_empty() && due <= time::today().as_str() && !lifecycle::terminal(status) {
        return json!({"kind": "followup", "text": format!("Follow-up due since {due}")});
    }
    let when = say(job, "interview_at");
    let zone = at(job, "interview_tz").as_str().filter(|z| !z.is_empty());
    let age = time::days_since(&time::local(when, zone));
    if let Some(age) = age.filter(|a| (-INTERVIEW_SOON_DAYS..=0).contains(a)) {
        let rounds = at(job, "rounds").as_array().into_iter().flatten();
        let mut open = rounds.filter(|r| !py::truthy(&r["outcome"]) && py::truthy(&r["at"]));
        let round = open.next().cloned().unwrap_or_default();
        let minute = py::head(when, 16);
        let said = match time::iso(minute) {
            Some(t) => format!(
                "{} {} {} at {}",
                t.strftime("%a"),
                t.day(),
                t.strftime("%b"),
                t.strftime("%H:%M")
            ),
            None => minute.replace('T', " at "),
        };
        let what = match line(&round["kind"], 40) {
            k if k.is_empty() => "Interview".into(),
            k => k,
        };
        let who = line(&round["with"], 60);
        let with = match who.as_str() {
            "" => String::new(),
            who => format!(", with {who}"),
        };
        // The parts too, so a view can say the date in the chat's language.
        return json!({"kind": "interview", "text": format!("{what} on {said}{with}"),
                      "in_days": -age, "what": what, "who": or_null(who), "at": minute});
    }
    if age.is_some_and(|a| a > 0) && status == "interviewing" && waiting_round(job) {
        return json!({"kind": "outcome", "text": "The interview has passed: how did it go?"});
    }
    match status {
        "applied" => {
            let heard = at(job, "last_contact_at").as_str();
            let last = heard.into_iter().chain(applied_on(job)).max();
            let quiet = last.and_then(time::days_since);
            match quiet {
                Some(q) if q > SILENT_DAYS => json!({
                    "kind": "silent", "text": format!("No reply in {q} days: worth a follow-up"),
                }),
                Some(q) if q != 0 => json!({
                    "kind": "wait", "text": format!("Waiting for a reply ({q} days so far)"),
                }),
                _ => json!({"kind": "wait", "text": "Waiting for a reply"}),
            }
        }
        "offer" => json!({"kind": "decide", "text": "An offer to decide on"}),
        "pending" => json!({"kind": "send", "text": "Not sent yet"}),
        _ => Value::Null,
    }
}

/// An application's way through the stages, with the day it reached each, and
/// where it stopped if it did.
fn track(job: &Record) -> Value {
    let status = say(job, "status");
    let mut first: [Option<&str>; 5] = [None; 5];
    let mut applied = None;
    for h in at(job, "status_history").as_array().into_iter().flatten() {
        let of = h["status"].as_str().unwrap_or_default();
        let on = py::head(h["at"].as_str().unwrap_or_default(), 10);
        if of == "applied" && applied.is_none() {
            applied = Some(on);
        }
        if of.starts_with("ghosted") {
            continue;
        }
        for day in &mut first[1..=reached(of)] {
            day.get_or_insert(on);
        }
    }
    first[0] = applied.or_else(|| applied_on(job));
    let stopped = match status {
        "rejected" | "rejected_interviewing" => json!("Rejected"),
        "ghosted" | "ghosted_interviewing" => json!("No reply"),
        "refused" => json!("Declined"),
        _ => Value::Null,
    };
    let steps = STAGES.iter().zip(first);
    let steps: Vec<Value> = steps
        .map(|((_, label), date)| json!({"label": label, "date": date}))
        .collect();
    let got = match status {
        "pending" => -1,
        status => reached(status) as i64,
    };
    json!({"steps": steps, "reached": got, "stopped": stopped})
}

fn card(c: &Call, id: &str) -> Done<Value> {
    let job = &c.job(id)?;
    let days = reply_days(job);
    let others: Vec<i64> = c.jobs()?.iter().filter_map(reply_days).collect();
    let faster = days.filter(|_| others.len() >= 4).and_then(|mine| {
        let slower = others.iter().filter(|d| **d > mine).count();
        percent(slower, others.len())
    });
    let status = say(job, "status");
    let filled = |k: &str| match at(job, k) {
        v if py::truthy(v) => v.clone(),
        _ => Value::Null,
    };
    let all = |k: &str| at(job, k).as_array().cloned().unwrap_or_default();
    let mut history: Vec<Value> = all("status_history")
        .iter()
        .map(|h| {
            let of = h["status"].as_str().unwrap_or_default();
            let on = py::head(h["at"].as_str().unwrap_or_default(), 10);
            json!({"status": h["status"], "label": status_label(of), "at": on})
        })
        .collect();
    history.drain(..history.len().saturating_sub(12));
    let people: Vec<Value> = all("people")
        .iter()
        .take(6)
        .map(|p| {
            json!({"name": line(&p["name"], 60), "role": line(&p["role"], 60),
                   "email": line(&p["email"], 120)})
        })
        .collect();
    let rounds: Vec<Value> = all("rounds")
        .iter()
        .take(8)
        .map(|r| {
            json!({"kind": line(&r["kind"], 40), "at": r["at"].as_str().unwrap_or_default(),
                   "with": line(&r["with"], 80),
                   "outcome": r["outcome"].as_str().unwrap_or_default()})
        })
        .collect();
    let moves: Vec<Value> = lifecycle::next(status)
        .unwrap_or(&[])
        .iter()
        .map(|to| json!({"status": to, "label": status_label(to)}))
        .collect();
    let contact = py::head(say(job, "last_contact_at"), 10);
    Ok(json!({
        "view": "job-card", "id": at(job, "id"),
        "company": line(at(job, "company"), 80), "title": line(at(job, "title"), 120),
        "status": status, "status_label": status_label(status),
        "location": or_null(line(at(job, "location"), 80)), "url": filled("url"),
        "source": or_null(line(at(job, "source"), 40)), "logo": logo_uri(c, job),
        "applied": applied_on(job), "last_contact": or_null(contact.into()),
        "followup": filled("followup_date"),
        "reply_days": days, "faster_than": faster,
        "next": next_step(job), "track": track(job), "moves": moves, "history": history,
        "people": people, "rounds": rounds,
        "cv": filled("cv_path"), "letter": filled("letter_path"),
        "has_posting": py::truthy(at(job, "description")),
    }))
}

fn card_text(c: &Value) -> String {
    let of = |k: &str| c[k].as_str().unwrap_or_default();
    let mut bits = vec![format!(
        "{}, {} ({}): {}",
        of("company"),
        of("title"),
        of("id"),
        of("status_label")
    )];
    if !of("applied").is_empty() {
        bits.push(format!("applied {}", of("applied")));
    }
    if let Some(days) = c["reply_days"].as_i64() {
        bits.push(format!("replied in {days} days"));
    }
    if let Some(next) = c["next"]["text"].as_str() {
        bits.push(format!("next: {next}"));
    }
    bits.join("; ") + "."
}

pub fn show_application(c: &Call, a: &Args) -> Said {
    let card = card(c, a.str("job_id"))?;
    Ok(Reply::view(card_text(&card), card, c.who.views))
}

// --- what needs the user ------------------------------------------------------

struct Items<'a> {
    c: &'a Call<'a>,
    jobs: &'a [Record],
    seen: HashSet<(String, &'static str)>,
    all: Vec<(f64, Value)>,
}

impl Items<'_> {
    /// Add something about an application, once of each kind. `order` is how
    /// pressing it is, the least first.
    fn add(&mut self, order: f64, kind: &'static str, id: &str, more: Value) {
        let Some(job) = self.jobs.iter().find(|j| say(j, "id") == id) else {
            return;
        };
        if !self.seen.insert((id.into(), kind)) {
            return;
        }
        let mut item = row(job);
        item["kind"] = json!(kind);
        item["text"] = Value::Null;
        item["when"] = Value::Null;
        item["action"] = Value::Null;
        item["logo"] = json!(logo_uri(self.c, job));
        item["order"] = json!(order);
        if let (Some(item), Value::Object(more)) = (item.as_object_mut(), more) {
            item.extend(more);
        }
        self.all.push((order, item));
    }

    fn count(&self, kind: &str) -> usize {
        self.seen.iter().filter(|(_, k)| *k == kind).count()
    }
}

/// What needs the user now, most pressing first, each with what to do about
/// it: the tracker's own alerts, and what an AI client changed in what is
/// about to be sent.
fn needs(c: &Call) -> Done<Value> {
    let alerts = c.s.here.tracker.alerts(c.ws())?;
    let jobs = c.jobs()?;
    let mut items = Items {
        c,
        jobs: &jobs,
        seen: HashSet::new(),
        all: Vec::new(),
    };
    let ids = |k: &str| alerts[k].as_array().cloned().unwrap_or_default();
    let id_of = |a: &Value| py::to_str(&a["id"]);

    let waiting = review::pending(c.ws()).unwrap_or_default();
    for j in &jobs {
        for (k, what) in [("cv_path", "the CV"), ("letter_path", "the cover letter")] {
            let Some(r) = waiting.get(say(j, k)) else {
                continue;
            };
            let by = r["by"].as_str().unwrap_or_default();
            let who = r["agent"].as_str().filter(|a| !a.is_empty());
            let who = who.or_else(|| label(by)).unwrap_or("Claude");
            // After an interview in the next three days, before the rest, as
            // the app ranks it.
            let text = format!("{who} changed {what}: look before you send it");
            let more = json!({"text": text, "action": "Show me the changes"});
            items.add(2.5, "review", say(j, "id"), more);
        }
    }
    for a in ids("interview_soon") {
        let id = id_of(&a);
        let job = jobs.iter().find(|j| say(j, "id") == id);
        let next = job.map(next_step).unwrap_or_default();
        let days = next["in_days"].as_i64();
        let when = days.map(|d| match d {
            0 => "Today".into(),
            1 => "Tomorrow".into(),
            d => format!("In {d} days"),
        });
        let text = next["text"].as_str().unwrap_or("Interview coming up");
        let mut more = json!({"text": text, "when": when, "action": "Prepare me for it"});
        for k in ["what", "who", "at"] {
            if py::truthy(&next[k]) {
                more[k] = next[k].clone();
            }
        }
        items.add(days.unwrap_or(9) as f64, "interview", &id, more);
    }
    for a in ids("interview_passed") {
        let more = json!({"text": "The interview has passed: how did it go?"});
        items.add(20.0, "outcome", &id_of(&a), more);
    }
    for j in jobs.iter().filter(|j| say(j, "status") == "offer") {
        let more = json!({"text": "An offer to decide on", "action": "Help me weigh it"});
        items.add(30.0, "offer", say(j, "id"), more);
    }
    for a in ids("followup_due") {
        let due = a["followup_date"].as_str().and_then(date);
        let text = match due.map(days_ago) {
            Some(late) if late != 0 => {
                format!("A follow-up was due {late} day{} ago", s(late as usize))
            }
            _ => "A follow-up is due today".into(),
        };
        let more = json!({"text": text, "when": "Due", "action": "Draft a follow-up"});
        items.add(40.0, "followup", &id_of(&a), more);
    }
    for a in ids("silent") {
        let days = a["silent_days"].as_i64().unwrap_or(0);
        let more = json!({"text": format!("No reply in {days} days: worth a follow-up"),
                          "when": format!("{days} days"), "action": "Draft a follow-up"});
        let order = 50.0 + days.min(99) as f64 / 100.0;
        items.add(order, "silent", &id_of(&a), more);
    }
    // A draft left more than three days; after a month it is no plan any more.
    for j in jobs.iter().filter(|j| say(j, "status") == "pending") {
        let days = date(say(j, "created_at")).map_or(0, days_ago);
        if !(4..=30).contains(&days) {
            continue;
        }
        let (text, action) = if py::truthy(at(j, "cv_path")) {
            (
                format!("A draft for {days} days: the CV is ready"),
                Some("Show me what I'm sending"),
            )
        } else {
            let posting = py::truthy(at(j, "description"));
            (
                format!("A draft for {days} days, no tailored CV yet"),
                posting.then_some("Tailor my CV to it"),
            )
        };
        let more = json!({"text": text, "when": format!("{days} days"), "action": action});
        items.add(60.0 + days as f64 / 100.0, "draft", say(j, "id"), more);
    }

    items.all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let drafts = jobs
        .iter()
        .filter(|j| say(j, "status") == "pending")
        .count();
    let found = c.scans().state().ok();
    let found = found.map_or(json!(0), |st| st["counts"]["new"].clone());
    let kinds = [
        "review",
        "interview",
        "outcome",
        "offer",
        "followup",
        "silent",
        "draft",
    ];
    let counts: Map<String, Value> = kinds
        .iter()
        .map(|k| (k.to_string(), json!(items.count(k))))
        .collect();
    let n = |k: &str| items.count(k);
    let bits = [
        (n("interview"), "interview", " coming up"),
        (n("outcome") + n("offer"), "decision", " to record"),
        (n("followup") + n("silent"), "", "to follow up"),
        (n("review"), "", "to review"),
        (n("draft"), "draft", " to send"),
    ];
    let bits: Vec<String> = bits
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, thing, rest)| match thing {
            "" => format!("{n} {rest}"),
            thing => format!("{n} {thing}{}{rest}", s(n)),
        })
        .collect();
    let headline = match bits.is_empty() {
        true => "Nothing needs you today.".into(),
        false => bits.join(", ") + ".",
    };
    let all: Vec<Value> = items.all.into_iter().map(|(_, item)| item).collect();
    Ok(
        json!({"view": "job-today", "date": time::today(), "headline": headline, "items": all,
              "drafts": drafts, "scans": found, "counts": counts}),
    )
}

fn needs_text(t: &Value) -> String {
    let of = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let mut lines = vec![format!("Today: {}", of(t, "headline"))];
    for i in t["items"].as_array().into_iter().flatten() {
        lines.push(format!(
            "- {}, {} ({}): {}",
            of(i, "company"),
            of(i, "title"),
            of(i, "id"),
            of(i, "text")
        ));
    }
    if t["drafts"] != 0 {
        lines.push(format!(
            "{} draft application(s) not sent yet.",
            t["drafts"]
        ));
    }
    if t["scans"] != 0 {
        lines.push(format!(
            "{} new job(s) from the user's searches are waiting: list_jobs with status \"found\" \
             lists them, and decide_job_scan records the user's yes or no.",
            t["scans"]
        ));
    }
    lines.join("\n")
}

pub fn today(c: &Call, a: &Args) -> Said {
    let t = needs(c)?;
    let mut text = needs_text(&t);
    // The dates themselves, for whoever asks how far ahead to look.
    if a.int("days_ahead").is_some() || a.yes("ics") {
        let ahead = serde_json::to_string_pretty(&crate::jobs::ahead(c, a)?)?;
        text += &format!("\n\nAhead:\n{ahead}");
    }
    Ok(Reply::view(text, t, c.who.views))
}

// --- what the views ask for ---------------------------------------------------

pub fn job_view_data(c: &Call, a: &Args) -> Said {
    let (id, status) = (a.str("job_id"), a.str("status"));
    match a.str("what") {
        "stats" => {
            let st = stats(c, a.int("days"))?;
            return Ok(Reply::view(stats_text(&st), st, true));
        }
        "today" => {
            let t = needs(c)?;
            return Ok(Reply::view(needs_text(&t), t, true));
        }
        "card" => {}
        // Only a view may move something as the user does.
        "status" | "round" if !c.who.views => return no(for_views(c.tool)),
        "status" => {
            let job = c.job(id)?;
            let usual = lifecycle::next(say(&job, "status")).unwrap_or(&[]);
            if !usual.contains(&status) {
                return no("That is not a next step for this application.");
            }
            let to = status_label(status).to_lowercase();
            let data = json!({"status": status,
                              "append_note": format!("Moved to {to} on the card in the chat.")});
            let data = data.as_object().expect("made as one");
            c.s.here.tracker.update(c.ws(), id, data)?;
        }
        "round" => {
            record_round(c, id, status, " (on the card in the chat)")?;
        }
        _ => return no("what is stats, card, status, round or today"),
    }
    let card = card(c, id)?;
    Ok(Reply::view(card_text(&card), card, true))
}
