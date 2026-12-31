//! Job scans: what a scheduled search found, as a spreadsheet in the workspace.
//!
//! A daily search for postings (an AI client's scheduled task, or a person with a
//! browser) leaves one row per job it found in `Job scans/Job scans.xlsx`: the
//! day it was found, which scan found it, the company, the role, where, the link,
//! why it fits, when it was posted, and a Status that says what became of it:
//! New until it is added to the tracker or skipped. The app lists the New rows
//! that are not tracked yet, one click to add or skip each; an AI client reads
//! the same list with `list_jobs` and writes to it with `record_job_scan`.
//!
//! It is a spreadsheet because that is the one file everyone can open, sort and
//! annotate without this app, and a scheduled task can write one with any tool.
//! So this reads what a person or another program put there, whatever its
//! columns are called, in English or French: any .xlsx, .csv or .tsv in the
//! folder counts. It writes only its own file, and keeps columns it does not know.
//!
//! What it cannot read it says and leaves alone: a damaged sheet is never written
//! over, and rows added meanwhile wait beside it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use jiff::civil::date;
use jiff::ToSpan;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

use crate::provenance;
use crate::sheets::{self, Cell, Look, MAX_ROWS};
use crate::tracker::{self, time, Error, Filter, Record, Tracker};
use crate::worker::Worker;
use crate::{languages, paths, place, prefs, py, workspace};

const DEFAULT_FOLDER: &str = "Job scans";
const FILE_NAME: &str = "Job scans.xlsx";
const SHEET: &str = "Job scans";
/// Changes that wait for the sheet to be free, and what an AI client made of
/// each job against the base CV: beside the sheet.
const PENDING: &str = ".cvstudio-pending.json";
const MATCHES: &str = ".cvstudio-matches.json";
/// The column a match's score is in.
const SCORE: &str = "Score";
/// The workspace's folders that are CV Studio's own.
const OWN_FOLDERS: [&str; 5] = ["profile", "applications", "tracker", "letters", "assets"];

const NEW: &str = "New";
const ADDED: &str = "Added";
pub const SKIPPED: &str = "Skipped";

/// The sheet's columns, in order: the name, the field and the width.
const COLUMNS: [(&str, &str, u32); 11] = [
    ("Found", "found", 12),
    ("Scan", "scan", 22),
    ("Company", "company", 22),
    ("Role", "role", 40),
    ("Location", "location", 22),
    ("Link", "link", 46),
    ("Why it fits", "why", 60),
    ("Posted", "posted", 12),
    ("Status", "status", 10),
    ("Notes", "notes", 40),
    ("Description", "description", 60),
];

/// What a person or another program may have written in a status column. Any
/// other value is still to look at.
const STATUS_WORDS: [(&str, &[&str]); 2] = [
    (
        ADDED,
        &[
            "added",
            "applied",
            "imported",
            "tracked",
            "in cv studio",
            "ajoute",
            "ajoutee",
            "postule",
            "postulee",
            "candidature envoyee",
            "agregado",
            "aplicado",
            "adicionado",
            "candidatado",
        ],
    ),
    (
        SKIPPED,
        &[
            "skipped",
            "skip",
            "not interested",
            "no",
            "pass",
            "passed",
            "rejected",
            "declined",
            "ignored",
            "nope",
            "not for me",
            "pas interesse",
            "pas interessee",
            "non",
            "ignore",
            "refuse",
            "no me interesa",
            "descartado",
            "nao",
            "sem interesse",
        ],
    ),
];

/// What a sheet written somewhere else may call each column, folded, in the
/// order they are tried in.
const NAMES: [(&str, &[&str]); 11] = [
    (
        "link",
        &[
            "link",
            "url",
            "job link",
            "job url",
            "posting",
            "posting link",
            "lien",
            "lien de l annonce",
            "annonce",
            "offre",
            "apply",
            "application link",
        ],
    ),
    (
        "role",
        &[
            "role",
            "title",
            "job title",
            "job",
            "position",
            "poste",
            "intitule",
            "intitule du poste",
            "titre",
            "role title",
        ],
    ),
    (
        "company",
        &[
            "company",
            "employer",
            "entreprise",
            "societe",
            "organisation",
            "organization",
            "company name",
            "employeur",
        ],
    ),
    (
        "location",
        &[
            "location",
            "lieu",
            "ville",
            "city",
            "place",
            "localisation",
            "where",
            "remote",
        ],
    ),
    (
        "posted",
        &[
            "posted",
            "posted on",
            "date posted",
            "publication",
            "publiee le",
            "date de publication",
            "published",
            "age",
        ],
    ),
    (
        "found",
        &[
            "found",
            "found on",
            "date found",
            "date",
            "day",
            "jour",
            "trouve le",
            "date trouvee",
            "scan date",
            "run date",
            "first seen",
        ],
    ),
    (
        "why",
        &[
            "why it fits",
            "why",
            "fit",
            "reason",
            "pourquoi",
            "match",
            "why it matches",
        ],
    ),
    ("status", &["status", "statut", "state", "etat"]),
    (
        "notes",
        &[
            "notes",
            "note",
            "comment",
            "comments",
            "commentaire",
            "commentaires",
            "remarks",
        ],
    ),
    (
        "scan",
        &[
            "scan", "search", "sector", "secteur", "source", "board", "via", "site",
        ],
    ),
    (
        "description",
        &[
            "description",
            "posting text",
            "job description",
            "details",
            "texte",
        ],
    ),
];

fn unsure(why: &str) -> Error {
    Error::Unsure(why.into())
}

/// A job a search found: a row of the sheet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Job {
    found: String,
    scan: String,
    company: String,
    role: String,
    location: String,
    link: String,
    why: String,
    posted: String,
    status: String,
    notes: String,
    description: String,
    /// What the sheet says in columns of other names.
    extra: Map<String, Value>,
    /// The file it was read from.
    file: String,
    /// It is in the file CV Studio writes, or it goes there.
    own: bool,
    recorded: bool,
    #[serde(skip)]
    key: String,
}

impl Job {
    fn field(&mut self, name: &str) -> &mut String {
        match name {
            "found" => &mut self.found,
            "scan" => &mut self.scan,
            "company" => &mut self.company,
            "role" => &mut self.role,
            "location" => &mut self.location,
            "link" => &mut self.link,
            "why" => &mut self.why,
            "posted" => &mut self.posted,
            "status" => &mut self.status,
            "notes" => &mut self.notes,
            "description" => &mut self.description,
            name => unreachable!("no field {name}"),
        }
    }

    fn get(&self, name: &str) -> &str {
        match name {
            "found" => &self.found,
            "scan" => &self.scan,
            "company" => &self.company,
            "role" => &self.role,
            "location" => &self.location,
            "link" => &self.link,
            "why" => &self.why,
            "posted" => &self.posted,
            "status" => &self.status,
            "notes" => &self.notes,
            "description" => &self.description,
            "file" => &self.file,
            "key" => &self.key,
            name => unreachable!("no field {name}"),
        }
    }
}

// --- the same job -------------------------------------------------------------

/// A text without its accents, case and punctuation.
fn fold(s: &str) -> String {
    let plain: String = s
        .nfkd()
        .filter(char::is_ascii)
        .map(|c| match c.to_ascii_lowercase() {
            c if c.is_ascii_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_tracking(name: &str) -> bool {
    static TRACKING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(utm_.*|gclid|fbclid|mc_[a-z]+|ref|refid|trk|trackingid|src)$")
            .expect("a pattern")
    });
    TRACKING.is_match(name)
}

/// A link as the same posting: scheme, case, www., a trailing slash, the
/// fragment and tracking parameters do not make it another job. Empty when
/// it leads nowhere.
fn norm_link(url: &str) -> String {
    address(url).unwrap_or_default()
}

/// Taken apart the way Python's urlparse does, so both give a job one key.
fn address(url: &str) -> Option<String> {
    let url = url.trim_matches(|c: char| py::is_space(c) || c <= ' ');
    let url = url.replace(['\t', '\r', '\n'], "");
    let (scheme, rest) = url.split_once(':')?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return None;
    }
    let rest = rest.strip_prefix("//")?;
    let (place, rest) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let rest = rest.split('#').next().unwrap_or("");
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let host = host(place)?;
    let host = host.strip_prefix("www.").unwrap_or(&host);
    // What follows a semicolon in the last part is not the path.
    let last = path.rfind('/').unwrap_or(0);
    let path = match path[last..].find(';') {
        Some(i) => &path[..last + i],
        None => path,
    };
    let path = path.trim_end_matches('/');
    let path = if path.is_empty() { "/" } else { path };
    let kept: Vec<String> = query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| p.split_once('=').unwrap_or((p, "")))
        .map(|(k, v)| (unquoted(k), unquoted(v)))
        .filter(|(k, _)| !is_tracking(k))
        .map(|(k, v)| format!("{}={}", quoted(&k), quoted(&v)))
        .collect();
    let query = kept.join("&");
    let mark = if query.is_empty() { "" } else { "?" };
    Some(format!("https://{host}{path}{mark}{query}"))
}

fn host(place: &str) -> Option<String> {
    if !place.is_ascii() {
        // A character that stands for one that would change the address.
        let shown: String = place
            .chars()
            .filter(|c| !matches!(c, '@' | ':' | '#' | '?'))
            .collect();
        let same: String = shown.nfkc().collect();
        if same != shown && same.contains(['/', '?', '#', '@', ':']) {
            return None;
        }
    }
    let name = place.rsplit('@').next()?;
    let name = if place.contains(['[', ']']) {
        // An IPv6 address, and at most a port after it.
        let (name, port) = name.strip_prefix('[')?.split_once(']')?;
        name.split('%').next()?.parse::<std::net::Ipv6Addr>().ok()?;
        (port.is_empty() || port.starts_with(':')).then_some(name)?
    } else {
        name.split(':').next()?
    };
    (!name.is_empty()).then(|| caseless::default_case_fold_str(&name.to_lowercase()))
}

/// `parse_qsl`'s reading of a name or a value, and `urlencode`'s writing.
fn unquoted(s: &str) -> String {
    percent_decode_str(&s.replace('+', " "))
        .decode_utf8_lossy()
        .into_owned()
}

fn quoted(s: &str) -> String {
    const KEEP: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'_')
        .remove(b'.')
        .remove(b'-')
        .remove(b'~')
        .remove(b' ');
    utf8_percent_encode(s, KEEP).to_string().replace(' ', "+")
}

fn key_of(link: &str, company: &str, role: &str) -> String {
    let link = norm_link(link);
    if !link.is_empty() {
        return link;
    }
    match (fold(company), fold(role)) {
        (co, role) if co.is_empty() && role.is_empty() => String::new(),
        (co, role) => format!("job:{co}|{role}"),
    }
}

/// The links, and the companies and roles, already in the tracker.
struct Tracked {
    links: HashSet<String>,
    pairs: HashSet<(String, String)>,
}

fn link_of(job: &Record) -> String {
    norm_link(&py::text(job.get("url")))
}

fn pair_of(job: &Record) -> (String, String) {
    let folded = |k| fold(&py::text(job.get(k)));
    (folded("company"), folded("title"))
}

impl Tracked {
    fn of(jobs: &[Record]) -> Self {
        Self {
            links: jobs.iter().map(link_of).filter(|l| !l.is_empty()).collect(),
            pairs: jobs.iter().map(pair_of).collect(),
        }
    }

    fn has(&self, r: &Job) -> bool {
        if self.links.contains(&norm_link(&r.link)) {
            return true;
        }
        let pair = (fold(&r.company), fold(&r.role));
        !pair.0.is_empty() && !pair.1.is_empty() && self.pairs.contains(&pair)
    }
}

/// Rows whose job is in the tracker now say Added, however it got there.
fn settle(rows: &mut [Job], tracked: &Tracked) {
    for r in rows {
        if r.status == NEW && tracked.has(r) {
            r.status = ADDED.into();
        }
    }
}

// --- reading ------------------------------------------------------------------

/// Which column holds which field: an exact name first, then a name that
/// contains one as a word, and each field once, so "Scan" and "Sector" side
/// by side are the scan and a column of its own.
fn columns(cells: &[Cell]) -> HashMap<usize, &'static str> {
    let (mut exact, mut loose) = (Vec::new(), Vec::new());
    for (i, c) in cells.iter().enumerate() {
        let name = fold(&c.text);
        if name.is_empty() {
            continue;
        }
        let words = format!(" {name} ");
        if let Some((f, _)) = NAMES.iter().find(|(_, n)| n.contains(&name.as_str())) {
            exact.push((i, *f));
        } else if let Some((f, _)) = NAMES.iter().find(|(_, n)| {
            n.iter()
                .any(|n| n.len() >= 3 && words.contains(&format!(" {n} ")))
        }) {
            loose.push((i, *f));
        }
    }
    let mut taken = HashSet::new();
    let all = exact.into_iter().chain(loose);
    all.filter(|(_, f)| taken.insert(*f)).collect()
}

fn status_of(said: &str) -> &'static str {
    let said = fold(said);
    let known = STATUS_WORDS
        .iter()
        .find(|(_, w)| w.contains(&said.as_str()));
    known.map_or(NEW, |(status, _)| status)
}

/// Excel's day numbers as dates; anything else as written.
fn day_of(s: &str) -> String {
    let (whole, part) = s.split_once('.').unwrap_or((s, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if whole.len() == 5 && digits(whole) && digits(part) {
        let n: i64 = whole.parse().expect("five digits");
        let zero = part.bytes().all(|b| b == b'0');
        if (20000..80000).contains(&n) && !(n == 20000 && zero) {
            return (date(1899, 12, 30) + n.days()).to_string();
        }
    }
    s.into()
}

fn records(sheet: &str, rows: &[sheets::Row], out: &mut Vec<Job>) {
    let head = rows.iter().take(10).enumerate().find_map(|(i, r)| {
        let found = columns(r);
        let any = |f: &&str| matches!(*f, "link" | "role" | "company");
        (found.len() >= 2 && found.values().any(any)).then_some((i, found))
    });
    let link_in = |c: &Cell| -> Option<String> {
        let to = Some(c.link.as_str()).filter(|l| !l.is_empty());
        to.or_else(|| sheets::url(&c.text)).map(String::from)
    };
    let Some((head, fields)) = head else {
        // No header anyone could read: a row is a job if it has a link.
        out.extend(rows.iter().filter_map(|r| {
            Some(Job {
                link: r.iter().find_map(link_in)?,
                scan: sheet.into(),
                status: NEW.into(),
                ..Job::default()
            })
        }));
        return;
    };
    for r in &rows[head + 1..] {
        let mut job = Job::default();
        let mut has_scan = false;
        for (i, c) in r.iter().enumerate() {
            let said = py::strip(&c.text);
            match fields.get(&i).copied() {
                Some("link") => job.link = link_in(c).unwrap_or_else(|| said.into()),
                Some(f) => {
                    *job.field(f) = match f {
                        "found" | "posted" => day_of(said),
                        _ => said.into(),
                    };
                    has_scan |= f == "scan";
                    // A role or company linked to the posting is the link too.
                    if matches!(f, "role" | "company") && job.link.is_empty() {
                        job.link.clone_from(&c.link);
                    }
                }
                None => {
                    let name = rows[head].get(i).map_or("", |c| c.text.as_str());
                    if !said.is_empty() && !name.is_empty() {
                        job.extra.insert(name.into(), json!(said));
                    }
                }
            }
        }
        if job.link.is_empty() && job.role.is_empty() && job.company.is_empty() {
            continue;
        }
        let folded = caseless::default_case_fold_str;
        if !has_scan && folded(sheet) != folded(SHEET) {
            job.scan = sheet.into();
        }
        job.status = status_of(&job.status).into();
        out.push(job);
    }
}

fn read_file(path: &Path) -> Result<Vec<Job>, Error> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut out = Vec::new();
    for sheet in sheets::read(path, |r| columns(r).len())? {
        records(&sheet.name, &sheet.rows, &mut out);
    }
    for r in &mut out {
        r.file = name.to_string();
    }
    Ok(out)
}

// --- the folder ---------------------------------------------------------------

/// A change that waits for the sheet to be free.
#[derive(Serialize, Deserialize)]
struct Op {
    op: String,
    #[serde(default)]
    rows: Vec<Job>,
    #[serde(default)]
    keys: Vec<String>,
    #[serde(default)]
    status: String,
}

struct Loaded {
    rows: Vec<Job>,
    own: PathBuf,
    files: Vec<Value>,
    problems: Vec<String>,
    /// The own file is there and cannot be read, so must not be replaced.
    damaged: bool,
    waiting: Vec<Op>,
}

fn readable(folder: &Path) -> Vec<PathBuf> {
    let known = |n: &str| {
        let ext = Path::new(n).extension().and_then(|e| e.to_str());
        let ext = ext.unwrap_or("").to_lowercase();
        matches!(ext.as_str(), "xlsx" | "csv" | "tsv") && !n.starts_with("~$")
    };
    let names = workspace::names(folder, known);
    let paths = names.iter().map(|n| folder.join(n));
    paths.filter(|p| p.is_file()).collect()
}

/// The file CV Studio writes: `Job scans.xlsx`, or the only .xlsx in the
/// folder when someone made one for it (an empty one included).
fn own_file(folder: &Path) -> PathBuf {
    let mine = folder.join(FILE_NAME);
    if mine.exists() {
        return mine;
    }
    let is_xlsx = |p: &PathBuf| {
        let ext = p.extension().and_then(|e| e.to_str());
        ext.is_some_and(|e| e.to_lowercase() == "xlsx")
    };
    let mut books = readable(folder).into_iter().filter(is_xlsx);
    match (books.next(), books.next()) {
        (Some(only), None) => only,
        _ => mine,
    }
}

/// A file of JSON beside the sheet; None when there is none that reads.
fn kept(folder: &Path, name: &str) -> Option<Value> {
    let text = fs::read_to_string(folder.join(name)).ok()?;
    serde_json::from_str(&text).ok()
}

fn waiting(folder: &Path) -> Result<Vec<Op>, Error> {
    match kept(folder, PENDING) {
        Some(ops @ Value::Array(_)) => {
            serde_json::from_value(ops).map_err(|e| Error::Unsure(e.to_string()))
        }
        _ => Ok(vec![]),
    }
}

fn queue(folder: &Path, mut ops: Vec<Op>, op: Op) -> Result<(), Error> {
    ops.push(op);
    let text = serde_json::to_vec_pretty(&ops).map_err(|e| Error::Unsure(e.to_string()))?;
    Ok(paths::write_whole(&folder.join(PENDING), text)?)
}

fn matches(folder: &Path) -> Map<String, Value> {
    match kept(folder, MATCHES) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

fn apply(rows: &mut Vec<Job>, ops: &[Op]) {
    let key = |r: &Job| key_of(&r.link, &r.company, &r.role);
    let mut at: HashMap<String, usize> = HashMap::new();
    for (i, r) in rows.iter().enumerate() {
        at.insert(key(r), i);
    }
    let status = |op: &Op| {
        if op.status.is_empty() {
            NEW
        } else {
            &op.status
        }
        .to_string()
    };
    for op in ops {
        match op.op.as_str() {
            "add" => {
                for r in &op.rows {
                    let k = key(r);
                    if !k.is_empty() && !at.contains_key(&k) {
                        at.insert(k, rows.len());
                        rows.push(r.clone());
                    }
                }
            }
            "status" => {
                for k in &op.keys {
                    if let Some(i) = at.get(k) {
                        rows[*i].status = status(op);
                        continue;
                    }
                    for r in op.rows.iter().filter(|r| key(r) == *k) {
                        at.insert(k.clone(), rows.len());
                        rows.push(Job {
                            status: status(op),
                            ..r.clone()
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

/// Every row in the folder, own file first; the same job from two files once,
/// with the own file's status.
fn load(folder: &Path) -> Result<Loaded, Error> {
    let own = own_file(folder);
    let (mut files, mut rows) = (Vec::new(), Vec::<Job>::new());
    let (mut problems, mut damaged) = (Vec::new(), false);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut paths = readable(folder);
    paths.sort_by_key(|p| *p != own);
    for p in &paths {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let got = match fs::metadata(p) {
            Ok(m) if m.len() == 0 => Ok(vec![]),
            _ => read_file(p),
        };
        let got = match got {
            Ok(got) => got,
            // One odd file does not hide what the others hold.
            Err(why) => {
                problems.push(format!("{name}: could not be read ({why})."));
                damaged |= *p == own;
                continue;
            }
        };
        files.push(json!({"name": name, "rows": got.len(), "own": *p == own}));
        for mut r in got {
            let k = key_of(&r.link, &r.company, &r.role);
            if k.is_empty() {
                continue;
            }
            if let Some(i) = seen.get(&k) {
                // A job seen in the own file keeps its status; another file
                // may fill in what it left empty.
                let have = &mut rows[*i];
                for f in [
                    "role",
                    "company",
                    "location",
                    "why",
                    "posted",
                    "found",
                    "description",
                ] {
                    if have.get(f).is_empty() {
                        *have.field(f) = std::mem::take(r.field(f));
                    }
                }
                continue;
            }
            r.own = *p == own;
            seen.insert(k, rows.len());
            rows.push(r);
        }
    }
    for e in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // An empty one made for it has nothing to read.
        if name.ends_with(".xls") && fs::metadata(e.path()).is_ok_and(|m| m.len() > 0) {
            problems.push(format!(
                "{name} is in the old Excel format. Save it as .xlsx (or .csv) to have it read."
            ));
        }
    }
    let waiting = waiting(folder)?;
    apply(&mut rows, &waiting);
    for r in &mut rows {
        r.key = key_of(&r.link, &r.company, &r.role);
    }
    Ok(Loaded {
        rows,
        own,
        files,
        problems,
        damaged,
        waiting,
    })
}

/// The table as a workbook, every row of it.
fn write(path: &Path, rows: &[&Job]) -> Result<(), Error> {
    let mut extra: Vec<&str> = Vec::new();
    for k in rows.iter().flat_map(|r| r.extra.keys()) {
        if !extra.contains(&k.as_str()) && COLUMNS.iter().all(|c| c.0 != k) {
            extra.push(k);
        }
    }
    let columns: Vec<sheets::Column> = COLUMNS
        .iter()
        .map(|c| (c.0, c.2))
        .chain(extra.iter().map(|e| (*e, 20)))
        .collect();
    let cells = |r: &&Job| -> Vec<(String, Look)> {
        let own = COLUMNS.iter().map(|(_, f, _)| {
            let v = r.get(f);
            let look = match *f {
                "link" if !norm_link(v).is_empty() => Look::Link,
                "why" | "notes" => Look::Wrapped,
                _ => Look::Plain,
            };
            (v.to_string(), look)
        });
        let more = extra
            .iter()
            .map(|e| (py::text(r.extra.get(*e)), Look::Plain));
        own.chain(more).collect()
    };
    let table: Vec<_> = rows.iter().map(cells).collect();
    let table: Vec<Vec<_>> = table
        .iter()
        .map(|r| r.iter().map(|(v, look)| (v.as_str(), *look)).collect())
        .collect();
    sheets::write(path, SHEET, &columns, &table)
}

/// Write the own file with every row, newest day first. False when it cannot
/// be replaced (open in Excel, most likely).
fn save(folder: &Path, rows: &[Job]) -> Result<bool, Error> {
    let own = own_file(folder);
    let mut keep: Vec<&Job> = rows
        .iter()
        .filter(|r| r.own || r.recorded || r.status != NEW)
        .collect();
    keep.sort_by(|a, b| b.found.cmp(&a.found));
    match write(&own, &keep) {
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::PermissionDenied => return Ok(false),
        done => done?,
    }
    let _ = fs::remove_file(folder.join(PENDING));
    Ok(true)
}

/// A job as the interface shows it.
fn shown(r: &Job, matches: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for k in [
        "key", "found", "scan", "company", "role", "location", "link", "why", "posted", "status",
        "notes", "file",
    ] {
        out.insert(k.into(), json!(r.get(k)));
    }
    let mut details = r.extra.clone();
    details.retain(|_, v| py::truthy(v));
    let mut matched = None;
    if let Some(m) = matches.get(&r.key).filter(|m| m["score"].is_number()) {
        details.shift_remove(SCORE); // shown as the match instead
        let criteria = m["criteria"].as_array();
        let score = criteria.and_then(|c| tracker::rescored(c));
        matched = Some(json!({
            "score": score.map_or_else(|| m["score"].clone(), |s| json!(s)),
            "summary": m["summary"], "strengths": m["strengths"], "gaps": m["gaps"],
        }));
    }
    out.insert("details".into(), json!(details));
    let described = !py::strip(&r.description).is_empty();
    out.insert("has_description".into(), json!(described));
    if let Some(m) = matched {
        out.insert("match".into(), m);
    }
    json!(out)
}

/// Newest day first; within a day, a search's top picks first, then the most
/// recently posted.
fn order(r: &Job) -> (String, bool, String) {
    static TOP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\btop\b|priorit").expect("a pattern"));
    static DAY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?-u:\d{4}-\d\d-\d\d)").expect("a pattern"));
    let yes = |v: &Value| {
        let said = py::to_str(v);
        let said = py::strip(&said).to_lowercase();
        ["yes", "y", "true", "oui", "si", "sim", "x", "1"].contains(&said.as_str())
    };
    let top = r
        .extra
        .iter()
        .any(|(k, v)| yes(v) && TOP.is_match(&fold(k)));
    let posted = if DAY.is_match(&r.posted) {
        r.posted.clone()
    } else {
        String::new()
    };
    (r.found.clone(), top, posted)
}

/// `Path(s)`: without what does not count, "." and doubled slashes.
fn tidy(p: &Path) -> PathBuf {
    p.components().collect()
}

/// The first of these that says something, as text.
fn first(j: &Record, names: &[&str]) -> Result<String, Error> {
    let given = names.iter().filter_map(|k| j.get(*k));
    match given.into_iter().find(|v| !v.is_null() && **v != "") {
        Some(Value::Array(_) | Value::Object(_)) => Err(unsure("a list where text goes")),
        Some(v) => Ok(py::strip(&py::to_str(v)).into()),
        None => Ok(String::new()),
    }
}

/// What a scan says beyond the columns (a sector, a top pick): a column each,
/// a few short ones.
fn details(d: Option<&Value>) -> Result<Map<String, Value>, Error> {
    let mut out = Map::new();
    for (k, v) in d.and_then(Value::as_object).into_iter().flatten() {
        let name = py::words(k).join(" ");
        let name = py::head(&name, 40);
        let folded = caseless::default_case_fold_str(name);
        let own = COLUMNS.iter().any(|c| c.0.to_lowercase() == folded);
        let empty = v.is_null() || *v == "" || py::eq(v, &json!(false));
        if name.is_empty() || own || empty {
            continue;
        }
        let said = match v {
            Value::Bool(true) => "Yes".to_string(),
            Value::Array(_) | Value::Object(_) => return Err(unsure("a list for a detail")),
            v => py::cut(Some(&json!(py::to_str(v))), 500),
        };
        out.insert(name.into(), json!(said));
        if out.len() == 8 {
            break;
        }
    }
    Ok(out)
}

/// The scans folder of the open workspace.
pub struct Scans<'a> {
    pub ws: &'a Path,
    /// The app's data folder.
    pub data: &'a Path,
    pub tracker: &'a Tracker,
    pub worker: &'a Worker,
    /// Which AI client this is for; empty in the app.
    pub by: &'a str,
}

impl Scans<'_> {
    fn setting(&self) -> Result<String, Error> {
        let prefs = prefs::load(&self.data.join("prefs.json")).unwrap_or_default();
        match prefs.get("scan_folder").filter(|v| py::truthy(v)) {
            None => Ok(String::new()),
            Some(Value::String(s)) => Ok(s.clone()),
            Some(_) => Err(unsure("a folder that is not text")),
        }
    }

    /// Settings > Job scans, else `Job scans` in the workspace. The sample
    /// data keeps its own, wherever yours is.
    fn folder(&self) -> Result<PathBuf, Error> {
        let setting = self.setting()?;
        let setting = py::strip(&setting);
        if setting.is_empty() || workspace::is_sample(self.data, self.ws) {
            return Ok(self.ws.join(DEFAULT_FOLDER));
        }
        let Some(rest) = setting.strip_prefix('~') else {
            return Ok(tidy(&self.ws.join(tidy(Path::new(setting)))));
        };
        let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let home = std::env::var_os(var).filter(|h| !h.is_empty());
        match home {
            Some(home) if rest.is_empty() || rest.starts_with(std::path::is_separator) => {
                let rest = rest.trim_start_matches(std::path::is_separator);
                Ok(tidy(&PathBuf::from(home).join(rest)))
            }
            // Somebody else's home, which only a shell knows.
            _ => Ok(tidy(&self.ws.join(setting))),
        }
    }

    /// The workspace's own folders a scan could write to: not CV Studio's.
    fn choices(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(self.ws)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with(['.', '_']) && !OWN_FOLDERS.contains(&n.as_str()))
            .collect();
        out.sort_by_cached_key(|n| caseless::default_case_fold_str(n));
        out
    }

    /// One change of the sheet at a time, here and in an AI client: each
    /// reads it whole and writes it whole, so of two at once the first would
    /// be lost.
    fn alone(&self, folder: &Path) -> Result<place::Guard, Error> {
        let name = format!("{}.lock", place::key(folder)?);
        Ok(place::lock(&self.data.join("index").join(name))?)
    }

    fn jobs(&self) -> Result<Vec<Record>, Error> {
        self.tracker.list(self.ws, &Filter::default())
    }

    /// The folder, for showing it: made if there is none yet.
    pub fn folder_made(&self) -> Result<PathBuf, Error> {
        let folder = self.folder()?;
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    /// A fingerprint of the folder, so that a morning's search shows up in
    /// the open app by itself.
    pub fn stamp(&self) -> Option<String> {
        let folder = self.folder().ok()?;
        let mut files = readable(&folder);
        files.push(folder.join(PENDING));
        let mut parts = Vec::new();
        for f in files {
            let Ok(m) = fs::metadata(&f) else { continue };
            let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH);
            let name = f.file_name().unwrap_or_default().to_string_lossy();
            parts.push(format!("{name}:{}:{}", m.len(), at.ok()?.as_nanos()));
        }
        Some(place::sha1_hex(&parts.join("|"))[..16].to_string())
    }

    /// What the folder holds, and the jobs in it still to look at: New, not
    /// in the tracker. Reads only; statuses catch up on the next change.
    pub fn state(&self) -> Result<Value, Error> {
        let folder = self.folder()?;
        let data = load(&folder)?;
        let matches = matches(&folder);
        let tracked = Tracked::of(&self.jobs()?);
        let (mut new, mut added, mut skipped) = (Vec::new(), 0, 0);
        for r in &data.rows {
            match r.status.as_str() {
                NEW if tracked.has(r) => added += 1,
                NEW => new.push(r),
                ADDED => added += 1,
                SKIPPED => skipped += 1,
                _ => {}
            }
        }
        new.sort_by_cached_key(|r| std::cmp::Reverse(order(r)));
        let mut scans = Map::new();
        for r in &new {
            let n = scans.entry(r.scan.clone()).or_insert(json!(0));
            *n = json!(n.as_i64().unwrap_or(0) + 1);
        }
        let scans: Vec<Value> = scans
            .into_iter()
            .map(|(name, n)| json!({"name": name, "new": n}))
            .collect();
        let path = folder.to_str().ok_or_else(|| unsure("a folder not text"))?;
        Ok(json!({
            "folder": path,
            "exists": folder.is_dir(),
            "file": data.own.file_name().unwrap_or_default().to_string_lossy(),
            "file_exists": data.own.exists(),
            "files": data.files,
            "problems": data.problems,
            "rows": data.rows.len(),
            "new": new.iter().map(|r| shown(r, &matches)).collect::<Vec<_>>(),
            "counts": {"new": new.len(), "added": added, "skipped": skipped},
            "scans": scans,
            "latest": new.iter().map(|r| r.found.as_str()).max().unwrap_or(""),
            "pending": !data.waiting.is_empty(),
            "setting": self.setting()?,
            "default": DEFAULT_FOLDER,
            "choices": self.choices(),
        }))
    }

    /// Add what a scan found: one row per job not already in the sheet. A job
    /// handed over with a match is scored as an application would be: the
    /// score in the sheet's Score column, the reasons beside it.
    pub fn record(&self, body: &Record) -> Result<Value, Error> {
        let jobs = body.get("jobs").and_then(Value::as_array);
        let jobs: Option<Vec<&Record>> =
            jobs.and_then(|all| all.iter().map(Value::as_object).collect());
        let Some(jobs) = jobs else {
            return Err(Error::Bad(
                "jobs is a list of jobs, each with a company, a role and a link.".into(),
            ));
        };
        let said = |k: &str| match body.get(k).filter(|v| py::truthy(v)) {
            None => Ok(""),
            Some(Value::String(s)) => Ok(s.as_str()),
            Some(_) => Err(unsure("something other than text")),
        };
        let (scan, day) = (py::strip(said("scan")?), said("found")?);
        let today = time::today();
        let day = if day.is_empty() { &today } else { day };
        let (mut found, mut scored) = (Vec::new(), Vec::new());
        let mut matches = Map::new();
        for j in jobs {
            let mut r = Job {
                found: first(j, &["found"])?,
                scan: first(j, &["scan"])?,
                company: first(j, &["company"])?,
                role: first(j, &["role", "title"])?,
                location: first(j, &["location"])?,
                link: first(j, &["link", "url"])?,
                why: first(j, &["why", "fit", "why_it_fits"])?,
                posted: first(j, &["posted"])?,
                notes: first(j, &["notes"])?,
                description: first(j, &["description"])?,
                status: NEW.into(),
                own: true,
                recorded: true,
                ..Job::default()
            };
            if r.found.is_empty() {
                r.found = day.to_string();
            }
            r.found = py::head(&r.found, 10).into();
            if r.scan.is_empty() {
                r.scan = scan.into();
            }
            let mut more = j.get("details").and_then(Value::as_object).cloned();
            if let Some(m) = j.get("match").filter(|m| py::truthy(m)) {
                let Value::Object(m) = m else {
                    return Err(unsure("a match that is not a record"));
                };
                let mut m = m.clone();
                m.insert("by".into(), json!(self.by));
                m.insert("at".into(), json!(time::now()));
                let m = tracker::clean_match(&json!(m))?;
                let given = |a: &str, b: &str| {
                    let one = |k: &str| j.get(k).filter(|v| py::truthy(v)).cloned();
                    one(a).or(one(b)).unwrap_or(json!(""))
                };
                let (company, role) = (given("company", "company"), given("role", "title"));
                let Value::String(link) = given("link", "url") else {
                    return Err(unsure("a link that is not text"));
                };
                let key = key_of(&link, &py::text(Some(&company)), &py::text(Some(&role)));
                if !key.is_empty() {
                    let score = m["score"].as_f64().unwrap_or_default();
                    more.get_or_insert_default()
                        .insert(SCORE.into(), json!(format!("{score:.1}")));
                    scored.push(
                        json!({"key": key, "company": company, "role": role, "score": m["score"]}),
                    );
                    matches.insert(key, m);
                }
            }
            r.extra = details(more.map(Value::Object).as_ref())?;
            r.key = key_of(&r.link, &r.company, &r.role);
            found.push(r);
        }
        let folder = self.folder()?;
        let tracked = Tracked::of(&self.jobs()?);
        let _alone = self.alone(&folder)?;
        let mut data = load(&folder)?;
        let mut have: HashSet<String> = data.rows.iter().map(|r| r.key.clone()).collect();
        let (mut already, mut known) = (0, 0);
        let before = data.rows.len();
        for mut r in found {
            if r.key.is_empty() {
                continue;
            }
            if !have.insert(r.key.clone()) {
                already += 1;
                continue;
            }
            if tracked.has(&r) {
                r.status = ADDED.into();
                known += 1;
            }
            data.rows.push(r);
        }
        let new = data.rows.len() - before;
        settle(&mut data.rows, &tracked);
        let written = new == 0 || (!data.damaged && save(&folder, &data.rows)?);
        if !written {
            let op = Op {
                op: "add".into(),
                rows: data.rows[before..].to_vec(),
                keys: vec![],
                status: String::new(),
            };
            queue(&folder, data.waiting, op)?;
        }
        if !matches.is_empty() {
            let mut all = self::matches(&folder);
            all.extend(matches);
            let old = all.len().saturating_sub(MAX_ROWS);
            let all: Map<String, Value> = all.into_iter().skip(old).collect();
            paths::write_whole(&folder.join(MATCHES), json!(all).to_string())?;
        }
        Ok(json!({
            "ok": true, "added": new - known, "already": already, "tracked": known,
            "file": own_file(&folder), "written": written, "scored": scored,
        }))
    }

    /// Mark rows Added, Skipped, or New again. A row from another file is
    /// copied into the own file with its new status, so the other file is
    /// never rewritten.
    pub fn decide(&self, keys: &[String], status: &str) -> Result<Value, Error> {
        if ![NEW, ADDED, SKIPPED].contains(&status) {
            return Err(Error::Bad(
                "A job a scan found is New, Added or Skipped.".into(),
            ));
        }
        let folder = self.folder()?;
        let tracked = Tracked::of(&self.jobs()?);
        let _alone = self.alone(&folder)?;
        let mut data = load(&folder)?;
        let at: HashMap<String, usize> = (0..)
            .zip(&data.rows)
            .map(|(i, r)| (r.key.clone(), i))
            .collect();
        let wanted: Vec<usize> = keys.iter().filter_map(|k| at.get(k)).copied().collect();
        if wanted.is_empty() {
            return Err(Error::Bad(
                "None of those rows is in the scans folder.".into(),
            ));
        }
        for i in &wanted {
            data.rows[*i].status = status.into();
        }
        settle(&mut data.rows, &tracked);
        let written = !data.damaged && save(&folder, &data.rows)?;
        if !written {
            let rows: Vec<Job> = wanted.iter().map(|i| data.rows[*i].clone()).collect();
            let op = Op {
                op: "status".into(),
                keys: rows.iter().map(|r| r.key.clone()).collect(),
                rows,
                status: status.into(),
            };
            queue(&folder, data.waiting, op)?;
        }
        Ok(json!({
            "ok": true, "changed": wanted.len(), "written": written, "file": own_file(&folder),
        }))
    }

    /// Yes to a job a scan found: it becomes an application, with the
    /// posting's own title and text when its link can be read, and the scan's
    /// reason in its notes.
    pub fn add(&self, key: &str) -> Result<Value, Error> {
        let folder = self.folder()?;
        let row = load(&folder)?.rows.into_iter().find(|r| r.key == key);
        let Some(row) = row else {
            return Err(Error::Bad(
                "That job is no longer in the scans folder.".into(),
            ));
        };
        let keys = [key.to_string()];
        let jobs = self.jobs()?;
        if Tracked::of(&jobs).has(&row) {
            let link = norm_link(&row.link);
            let pair = (fold(&row.company), fold(&row.role));
            let have = jobs
                .iter()
                .find(|j| !link.is_empty() && link_of(j) == link)
                .or_else(|| jobs.iter().find(|j| pair_of(j) == pair));
            self.decide(&keys, ADDED)?;
            return Ok(json!({"ok": true, "job": have, "already": true, "posting": "none"}));
        }
        // All that could be left to Python is looked at before anything is
        // added.
        let kept = match matches(&folder).get(key).filter(|m| py::truthy(m)) {
            None => None,
            Some(Value::Object(m)) => Some(m.clone()),
            Some(_) => return Err(unsure("a match that is not a record")),
        };
        let base = match kept {
            Some(_) => provenance::base_fingerprint(self.ws)?,
            None => None,
        };
        let (how, read) = self.posting(&row.link)?;
        let or = |k: &str, own: &str| match py::text(read.get(k)) {
            s if s.is_empty() => own.to_string(),
            s => s,
        };
        let and = |own: &str, k: &str| match own {
            "" => py::text(read.get(k)),
            own => own.to_string(),
        };
        let company = and(&row.company, "company");
        let description = or("description", &row.description);
        let notes: Vec<&str> = [row.why.as_str(), row.notes.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        let some = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
        let logo = match company.as_str() {
            "" => None,
            company => workspace::stored_logo(self.ws, company),
        };
        let given = json!({
            "company": company, "title": or("title", &row.role), "url": some(&row.link),
            "location": some(&and(&row.location, "location")),
            "source": if row.scan.is_empty() { "Job scan" } else { &row.scan },
            "description": some(&description), "notes": some(&notes.join("\n")), "logo": logo,
        });
        let given = given.as_object().expect("an object above");
        let detect = |s: &str| languages::detect(s).map(String::from);
        let mut job = self.tracker.add(self.ws, given, detect)?;
        self.decide(&keys, ADDED)?;
        // The score the scan gave it comes along, fingerprinted against the
        // posting as saved now. No posting or no base CV: it stays here.
        if let (Some(kept), Some((cv, sig))) = (kept, base) {
            if !py::strip(&description).is_empty() {
                let mut m = Map::new();
                for k in ["criteria", "summary", "strengths", "gaps"] {
                    if let Some(v) = kept.get(k) {
                        m.insert(k.into(), v.clone());
                    }
                }
                let posting = provenance::fingerprint(&py::text(job.get("description")));
                m.insert("by".into(), json!(py::text(kept.get("by"))));
                m.insert("at".into(), json!(time::now()));
                m.insert("cv".into(), json!(cv));
                m.insert("cv_sig".into(), json!(sig.unwrap_or_default()));
                m.insert("posting_sig".into(), json!(posting));
                let id = py::text(job.get("id"));
                let change = Map::from_iter([("match".to_string(), Value::Object(m))]);
                match self.tracker.update(self.ws, &id, &change) {
                    Ok(mut saved) => {
                        let mut m = saved["match"].take();
                        m["stale"] = json!([]);
                        job.insert("match".into(), m);
                    }
                    // The application matters, its score does not.
                    Err(e) => eprintln!("scans: {e}"),
                }
            }
        }
        Ok(json!({"ok": true, "job": job, "already": false, "posting": how}))
    }

    /// What the posting at a link says, read by the worker, and how that
    /// went.
    fn posting(&self, link: &str) -> Result<(&'static str, Value), Error> {
        if link.is_empty() {
            return Ok(("none", Value::Null));
        }
        let said = self.worker.call("posting", &json!({ "url": link }));
        Ok(match said.unwrap_or_default()["read"].take() {
            Value::Null => ("unread", Value::Null),
            got => ("read", got),
        })
    }

    /// Take a yes or a no back: the application a yes made goes to the trash,
    /// and the job is waiting again.
    pub fn undo(&self, key: &str, job: Option<&str>) -> Result<Value, Error> {
        if let Some(id) = job {
            // Before the application goes: a folder that cannot be read is
            // left to Python whole.
            load(&self.folder()?)?;
            self.tracker.delete(self.ws, id)?;
        }
        self.decide(&[key.to_string()], NEW)
    }

    /// The own file, with its header row, if it does not exist yet (or is the
    /// empty file someone made for it).
    pub fn create(&self) -> Result<Value, Error> {
        let folder = self.folder()?;
        let _alone = self.alone(&folder)?;
        let own = own_file(&folder);
        if fs::metadata(&own).map_or(0, |m| m.len()) == 0 {
            write(&own, &[])?;
        }
        Ok(json!({"ok": true, "file": own}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_posting() {
        for (link, key) in [
            ("https://www.X.com/a/?utm_source=b#c", "https://x.com/a"),
            ("http://x.com", "https://x.com/"),
            ("HTTPS://u:p@x.com:81/a;b?q=1&ref=2", "https://x.com/a?q=1"),
            ("https://x.com/a;b/c", "https://x.com/a;b/c"),
            (
                "https://x.com/?a=%C3%A9+b&c",
                "https://x.com/?a=%C3%A9+b&c=",
            ),
            (" https://x.com/a b ", "https://x.com/a b"),
            ("http://[::1]:80/a", "https://::1/a"),
            ("http://[x", ""),
            ("https://x.com\u{ff0f}a", ""),
            ("ftp://x.com/a", ""),
            ("x.com/a", ""),
            ("https:///a", ""),
        ] {
            assert_eq!(norm_link(link), key, "{link}");
        }
        assert_eq!(key_of("", "Éclair & Co", "SRE"), "job:eclair co|sre");
        assert_eq!(key_of("n/a", "", ""), "");
    }

    #[test]
    fn days() {
        for (said, day) in [
            ("46000", "2025-12-09"),
            ("46000.75", "2025-12-09"),
            ("20000", "20000"),
            ("20000.5", "1954-10-03"),
            ("80000", "80000"),
            ("46000.", "46000."),
            ("2 days ago", "2 days ago"),
        ] {
            assert_eq!(day_of(said), day);
        }
    }

    #[test]
    fn names_are_kept_folded() {
        let words = STATUS_WORDS.iter().chain(&NAMES);
        for w in words.flat_map(|(_, w)| *w) {
            assert_eq!(fold(w), *w);
        }
    }

    #[test]
    fn columns_by_name() {
        let named = |names: &[&str]| {
            let cell = |t: &&str| Cell {
                text: t.to_string(),
                ..Cell::default()
            };
            let cells: Vec<Cell> = names.iter().map(cell).collect();
            let found = columns(&cells);
            let name = |i| found.get(&i).copied().unwrap_or("");
            (0..names.len()).map(name).collect::<Vec<_>>()
        };
        assert_eq!(
            named(&["Date posted", "Scan", "Sector", "Société", "My status"]),
            ["posted", "scan", "", "company", "status"]
        );
    }
}
