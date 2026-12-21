//! Dates as the tracker keeps them: local wall-clock text, to the second.

use jiff::{civil, tz::TimeZone, Timestamp, Zoned};

pub fn now() -> String {
    Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn today() -> String {
    Zoned::now().strftime("%Y-%m-%d").to_string()
}

/// A file's time, as the text a record's dates are.
pub fn stamp(t: std::time::SystemTime) -> String {
    match Timestamp::try_from(t) {
        Ok(t) => t
            .to_zoned(TimeZone::system())
            .strftime("%Y-%m-%dT%H:%M:%S")
            .to_string(),
        Err(_) => now(),
    }
}

/// An IANA zone, when the name is one.
pub fn zone(name: &str) -> Option<TimeZone> {
    TimeZone::get(name).ok()
}

/// Date, then time to the minute or second, with one- or two-digit parts, as
/// `strptime` takes them. `sep` is what may stand between the two.
fn parse(s: &str, sep: &[char]) -> Option<civil::DateTime> {
    let (date, time) = match s.find(sep) {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    };
    let num = |p: &str, max: usize| -> Option<i16> {
        (!p.is_empty() && p.len() <= max && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    };
    let d: Vec<&str> = date.split('-').collect();
    let [y, m, day] = d[..] else { return None };
    if y.len() != 4 {
        return None;
    }
    let mut hms = [0i16; 3];
    if let Some(t) = time {
        let parts: Vec<&str> = t.split(':').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        for (slot, p) in hms.iter_mut().zip(parts) {
            *slot = num(p, 2)?;
        }
    }
    civil::DateTime::new(
        num(y, 4)?,
        num(m, 2)? as i8,
        num(day, 2)? as i8,
        hms[0] as i8,
        hms[1] as i8,
        hms[2] as i8,
        0,
    )
    .ok()
}

/// Seconds since the epoch of a local wall-clock time.
fn epoch(t: civil::DateTime) -> Option<f64> {
    let z = t.to_zoned(TimeZone::system()).ok()?;
    Some(z.timestamp().as_second() as f64)
}

/// Whole days from an ISO stamp to now (negative ahead of it), or None if it
/// is not one. Takes a date alone or with a time.
pub fn days_since(stamp: &str) -> Option<i64> {
    let s = stamp.trim();
    let then = [19usize, 16, 10]
        .iter()
        .find_map(|&n| {
            let cut = crate::py::head(s, n);
            // To the second, to the minute (a T only), or the date alone.
            match (n, cut.matches(':').count()) {
                (19, 2) => parse(cut, &['T', ' ']),
                (16, 1) => parse(cut, &['T']),
                (10, 0) => parse(cut, &[]),
                _ => None,
            }
        })
        .and_then(epoch)?;
    let now = Timestamp::now().as_millisecond() as f64 / 1000.0;
    Some(crate::py::round((now - then) / 86400.0))
}

/// Whole days between two stamps to the second.
pub fn days_between(a: &str, b: &str) -> Option<i64> {
    let at = |s: &str| {
        let cut = crate::py::head(s, 19);
        (cut.matches(':').count() == 2)
            .then(|| parse(cut, &['T']))
            .flatten()
            .and_then(epoch)
    };
    Some(crate::py::round((at(b)? - at(a)?) / 86400.0))
}

/// `YYYY-MM-DD`, alone or with a time to the minute or second: what
/// `fromisoformat` takes, minus the compact and week forms nobody types.
pub fn iso(s: &str) -> Option<civil::DateTime> {
    let b = s.as_bytes();
    let shaped = s.is_ascii()
        && matches!(b.len(), 10 | 16 | 19)
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => matches!(c, b'T' | b' '),
            13 | 16 => *c == b':',
            _ => c.is_ascii_digit(),
        });
    shaped.then(|| parse(s, &['T', ' '])).flatten()
}

/// The moment of an interview: its wall-clock time in its own zone, or in
/// this machine's when it has none.
pub fn moment(at: &str, tz: Option<&str>) -> Option<Zoned> {
    let wall = iso(crate::py::head(at, 19))?;
    let tz = match tz {
        Some(name) => zone(name)?,
        None => TimeZone::system(),
    };
    wall.to_zoned(tz).ok()
}

/// An interview's wall-clock time where it is, as this machine's.
pub fn local(at: &str, tz: Option<&str>) -> String {
    match tz.and_then(|_| moment(at, tz)) {
        Some(z) => z
            .with_time_zone(TimeZone::system())
            .strftime("%Y-%m-%dT%H:%M:%S")
            .to_string(),
        None => at.to_string(),
    }
}
