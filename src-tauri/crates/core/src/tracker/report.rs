//! What the applications add up to: the alerts, the funnel, a calendar file,
//! an export.

use std::fmt::Write as _;

use jiff::{tz::TimeZone, SignedDuration, Timestamp, Zoned};
use serde_json::{json, Map, Value};

use super::record::{waiting_round, Record, FIELDS};
use super::{lifecycle, time, Error};
use crate::py;

/// A week: the horizon over which you can still prepare.
const INTERVIEW_SOON_DAYS: i64 = 7;
/// A fortnight: most employers that intend to answer have by then.
const SILENT_DAYS: i64 = 14;

fn set<'a>(r: &'a Record, k: &str) -> Option<&'a str> {
    r.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn over(r: &Record) -> bool {
    set(r, "status").is_some_and(lifecycle::terminal)
}

/// The things about an application worth interrupting for. The same answer
/// for the panel, the digest an AI client reads out and the notification.
pub fn alerts(jobs: &[Record]) -> Value {
    let today = time::today();
    let mut out = [
        ("followup_due", Vec::new()),
        ("interview_soon", Vec::new()),
        ("interview_passed", Vec::new()),
        ("silent", Vec::new()),
    ];
    for job in jobs.iter().filter(|j| !over(j)) {
        let brief = |more: &[(&str, Value)]| -> Value {
            let mut m: Record = ["id", "title", "company", "status"]
                .iter()
                .map(|k| (k.to_string(), job[*k].clone()))
                .collect();
            m.extend(more.iter().map(|(k, v)| (k.to_string(), v.clone())));
            Value::Object(m)
        };
        if let Some(d) = set(job, "followup_date").filter(|d| *d <= today.as_str()) {
            out[0].1.push(brief(&[("followup_date", json!(d))]));
        }
        let age = set(job, "interview_at")
            .and_then(|at| time::days_since(&time::local(at, set(job, "interview_tz"))));
        if let Some(age) = age {
            let entry = || {
                brief(&[
                    ("interview_at", job["interview_at"].clone()),
                    ("interview_tz", job["interview_tz"].clone()),
                ])
            };
            if (-INTERVIEW_SOON_DAYS..=0).contains(&age) {
                out[1].1.push(entry());
            } else if age > 0 && job["status"] == "interviewing" && waiting_round(job) {
                // Been and gone, and nothing was recorded: it needs an
                // outcome, or it moved in a calendar nobody has re-read.
                out[2].1.push(entry());
            }
        }
        if job["status"] == "applied" {
            // The later of the two: an acknowledgement that changed no status
            // still means they are not silent.
            let last = set(job, "last_contact_at").max(applied_at(job));
            if let Some(quiet) = last.and_then(time::days_since).filter(|q| *q > SILENT_DAYS) {
                out[3].1.push(brief(&[("silent_days", json!(quiet))]));
            }
        }
    }
    let counts: Record = out
        .iter()
        .map(|(k, v)| (k.to_string(), json!(v.len())))
        .collect();
    let total: usize = out.iter().map(|(_, v)| v.len()).sum();
    let mut m: Record = out
        .into_iter()
        .map(|(k, v)| (k.to_string(), Value::Array(v)))
        .collect();
    m.insert("counts".into(), Value::Object(counts));
    m.insert("total".into(), json!(total));
    Value::Object(m)
}

fn history(job: &Record) -> impl Iterator<Item = &Record> {
    job["status_history"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

fn applied_at(job: &Record) -> Option<&str> {
    history(job)
        .find(|e| set(e, "status") == Some("applied"))
        .and_then(|e| set(e, "at"))
}

/// Days between applying and the first thing that happened next. Only a real
/// answer counts: not one still waiting, nor one you gave up on (ghosted).
fn reply_days(job: &Record) -> Option<i64> {
    let mut applied = None;
    for e in history(job) {
        let Some(at) = set(e, "at") else { continue };
        let status = set(e, "status").unwrap_or_default();
        if status == "applied" {
            applied = Some(at);
        } else if let Some(applied) = applied {
            if status.starts_with("ghosted") {
                return None;
            }
            return time::days_between(applied, at).map(|d| d.max(0));
        }
    }
    None
}

fn median(mut v: Vec<i64>) -> Option<i64> {
    v.sort_unstable();
    let mid = v.len() / 2;
    match v.len() {
        0 => None,
        n if n % 2 == 1 => Some(v[mid]),
        _ => Some(py::round((v[mid - 1] + v[mid]) as f64 / 2.0)),
    }
}

pub fn funnel(mut rows: Vec<Record>, since: Option<&str>) -> Value {
    if let Some(s) = since.filter(|s| !s.is_empty()) {
        rows.retain(|r| py::text(r.get("created_at")).as_str() >= s);
    }
    let mut by_status: Map<String, Value> = Map::new();
    for r in &rows {
        let n = by_status
            .entry(py::text(r.get("status")))
            .or_insert(json!(0));
        *n = json!(n.as_u64().unwrap_or(0) + 1);
    }
    let nodes = lifecycle::nodes();
    let held = |statuses: &[&str]| -> u64 {
        statuses
            .iter()
            .filter_map(|s| by_status.get(*s)?.as_u64())
            .sum()
    };
    let node = |id: &str| -> u64 { nodes.iter().find(|n| n.0 == id).map_or(0, |n| held(&n.2)) };
    let rate = |a: u64, b: u64| match b {
        0 => 0,
        _ => py::round(a as f64 / b as f64 * 100.0),
    };
    let links: Vec<Value> = lifecycle::FLOWS
        .iter()
        .map(|(from, to)| (from, to, node(to)))
        .filter(|(_, _, n)| *n > 0)
        .map(|(from, to, n)| json!({"source": from, "target": to, "value": n}))
        .collect();
    let replies: Vec<i64> = rows.iter().filter_map(reply_days).collect();
    let (applied, interviewed, offers) = (node("applied_s"), node("interview_s"), node("offer_s"));
    json!({
        "nodes": nodes.iter()
            .map(|(id, label, s)| json!({"id": id, "label": label, "count": held(s)}))
            .collect::<Vec<_>>(),
        "links": links,
        "totals": {
            "total": rows.len(), "applied": applied, "interviewed": interviewed, "offers": offers,
            "interview_rate": rate(interviewed, applied),
            "offer_rate": rate(offers, interviewed),
            "accept_rate": rate(node("accepted"), offers),
            "median_reply_days": median(replies.clone()),
            "replied": replies.len(),
        },
        "by_status": by_status,
        "since": since,
    })
}

/// Interviews and follow-ups as iCalendar. An interview carries its moment in
/// UTC, from the zone the invitation gave; a follow-up is all day. Nothing is
/// sent anywhere: this is a file to import.
pub fn ics(jobs: &[Record], only: Option<&str>) -> Result<String, Error> {
    let esc = |v: &str| {
        v.replace('\\', "\\\\")
            .replace(';', "\\;")
            .replace(',', "\\,")
            .replace('\n', "\\n")
    };
    let utc = |z: &Zoned| {
        z.with_time_zone(TimeZone::UTC)
            .strftime("%Y%m%dT%H%M%SZ")
            .to_string()
    };
    let stamp = utc(&Timestamp::now().to_zoned(TimeZone::UTC));
    let mut out: Vec<String> = [
        "BEGIN:VCALENDAR",
        "VERSION:2.0",
        "PRODID:-//CV Studio//Calendar//EN",
        "CALSCALE:GREGORIAN",
        "X-WR-CALNAME:CV Studio",
    ]
    .map(String::from)
    .to_vec();
    for job in jobs {
        let id = py::text(job.get("id"));
        if only.is_some_and(|o| !o.is_empty() && o != id) {
            continue;
        }
        let Some(company) = job["company"].as_str() else {
            return Err(Error::Unsure("an application without a company".into()));
        };
        let what = format!("{company} · {}", py::to_str(&job["title"]));
        let interview = set(job, "interview_at")
            .and_then(|at| time::moment(at, set(job, "interview_tz")))
            .and_then(|z| {
                Some((
                    utc(&z),
                    utc(&z.checked_add(SignedDuration::from_hours(1)).ok()?),
                ))
            });
        if let Some((start, end)) = interview {
            let notes = set(job, "notes").map_or(String::new(), |n| format!("\n{n}"));
            out.extend([
                "BEGIN:VEVENT".into(),
                format!("UID:{id}-interview@cv-studio"),
                format!("DTSTAMP:{stamp}"),
                format!("DTSTART:{start}"),
                format!("DTEND:{end}"),
                format!("SUMMARY:{}", esc(&format!("Interview · {company}"))),
                format!("DESCRIPTION:{}", esc(&(what.clone() + &notes))),
                format!("LOCATION:{}", esc(set(job, "location").unwrap_or_default())),
                "END:VEVENT".into(),
            ]);
        }
        let day = set(job, "followup_date")
            .filter(|_| !over(job))
            .and_then(|d| time::iso(py::head(d, 10)))
            .and_then(|d| Some((d.date(), d.date().tomorrow().ok()?)));
        if let Some((day, next)) = day {
            out.extend([
                "BEGIN:VEVENT".into(),
                format!("UID:{id}-followup@cv-studio"),
                format!("DTSTAMP:{stamp}"),
                format!("DTSTART;VALUE=DATE:{}", day.strftime("%Y%m%d")),
                format!("DTEND;VALUE=DATE:{}", next.strftime("%Y%m%d")),
                format!("SUMMARY:{}", esc(&format!("Follow up · {company}"))),
                format!("DESCRIPTION:{}", esc(&what)),
                "END:VEVENT".into(),
            ]);
        }
    }
    out.push("END:VCALENDAR".into());
    Ok(out.join("\r\n") + "\r\n")
}

pub fn csv(rows: &[Record]) -> String {
    let cols: Vec<&str> = std::iter::once("id")
        .chain(FIELDS)
        .chain(["match", "people", "rounds", "created_at", "updated_at"])
        .collect();
    let line = |cells: Vec<String>| {
        let quoted: Vec<String> = cells
            .into_iter()
            .map(|c| match c.contains([',', '"', '\r', '\n']) {
                true => format!("\"{}\"", c.replace('"', "\"\"")),
                false => c,
            })
            .collect();
        quoted.join(",") + "\r\n"
    };
    // One cell a spreadsheet can show: "Name (Role) <email>; ...".
    let list = |r: &Record, k: &str, parts: &dyn Fn(&Record) -> [String; 3]| -> String {
        r[k].as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .map(|d| {
                let p = parts(d);
                let p: Vec<&str> = p
                    .iter()
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .collect();
                p.join(" ")
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    let wrapped = |d: &Record, k: &str, a: char, b: char| {
        set(d, k).map_or(String::new(), |v| format!("{a}{v}{b}"))
    };
    let mut out = line(cols.iter().map(|c| c.to_string()).collect());
    for r in rows {
        out += &line(
            cols.iter()
                .map(|c| match *c {
                    "match" => r["match"].get("score").map_or(String::new(), cell),
                    "people" => list(r, "people", &|p| {
                        [
                            py::text(p.get("name")),
                            wrapped(p, "role", '(', ')'),
                            wrapped(p, "email", '<', '>'),
                        ]
                    }),
                    "rounds" => list(r, "rounds", &|d| {
                        [
                            set(d, "kind").unwrap_or("Interview").to_string(),
                            py::text(d.get("at")).replace('T', " "),
                            wrapped(d, "outcome", '(', ')'),
                        ]
                    }),
                    c => cell(&r[c]),
                })
                .collect(),
        );
    }
    out
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        v => py::to_str(v),
    }
}

/// `json.dumps(rows, indent=2)`: two spaces a level, everything past ASCII
/// escaped, numbers as Python writes them.
pub fn json(rows: &[Record]) -> String {
    struct Ascii(serde_json::ser::PrettyFormatter<'static>);
    impl serde_json::ser::Formatter for Ascii {
        fn write_string_fragment<W: ?Sized + std::io::Write>(
            &mut self,
            w: &mut W,
            s: &str,
        ) -> std::io::Result<()> {
            let mut out = String::with_capacity(s.len());
            for c in s.chars() {
                if (' '..='~').contains(&c) {
                    out.push(c);
                } else {
                    for u in c.encode_utf16(&mut [0; 2]) {
                        let _ = write!(out, "\\u{u:04x}");
                    }
                }
            }
            w.write_all(out.as_bytes())
        }
        fn write_f64<W: ?Sized + std::io::Write>(
            &mut self,
            w: &mut W,
            v: f64,
        ) -> std::io::Result<()> {
            w.write_all(py::float(v).as_bytes())
        }
        fn begin_array<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
            self.0.begin_array(w)
        }
        fn end_array<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
            self.0.end_array(w)
        }
        fn begin_array_value<W: ?Sized + std::io::Write>(
            &mut self,
            w: &mut W,
            first: bool,
        ) -> std::io::Result<()> {
            self.0.begin_array_value(w, first)
        }
        fn end_array_value<W: ?Sized + std::io::Write>(
            &mut self,
            w: &mut W,
        ) -> std::io::Result<()> {
            self.0.end_array_value(w)
        }
        fn begin_object<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
            self.0.begin_object(w)
        }
        fn end_object<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
            self.0.end_object(w)
        }
        fn begin_object_key<W: ?Sized + std::io::Write>(
            &mut self,
            w: &mut W,
            first: bool,
        ) -> std::io::Result<()> {
            self.0.begin_object_key(w, first)
        }
        fn begin_object_value<W: ?Sized + std::io::Write>(
            &mut self,
            w: &mut W,
        ) -> std::io::Result<()> {
            self.0.begin_object_value(w)
        }
        fn end_object_value<W: ?Sized + std::io::Write>(
            &mut self,
            w: &mut W,
        ) -> std::io::Result<()> {
            self.0.end_object_value(w)
        }
    }
    let mut out = Vec::new();
    let fmt = Ascii(serde_json::ser::PrettyFormatter::with_indent(b"  "));
    let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
    serde::Serialize::serialize(rows, &mut ser).expect("JSON values");
    String::from_utf8(out).expect("JSON is UTF-8")
}
