//! The application lifecycle: every status, how far an application in it got,
//! whether it can still turn into a job, and the moves expected from it.
//!
//! A stage is only ever gained, which is what makes the funnel cumulative.
//! Adding a status is a row here, then whatever the tests below and
//! server/checks/lifecycletest.py list.

/// name, stage (0 not sent, 1 sent, 2 interviewed, 3 an offer), live, next.
pub const LIFECYCLE: [(&str, u8, bool, &[&str]); 10] = [
    ("pending", 0, false, &["applied"]),
    ("applied", 1, true, &["interviewing", "rejected", "ghosted"]),
    (
        "interviewing",
        2,
        true,
        &["offer", "rejected_interviewing", "ghosted_interviewing"],
    ),
    ("offer", 3, true, &["accepted", "refused"]),
    ("accepted", 3, false, &[]),
    ("refused", 3, false, &[]),
    ("rejected", 1, false, &[]),
    ("ghosted", 1, false, &["interviewing", "rejected"]),
    ("rejected_interviewing", 2, false, &[]),
    (
        "ghosted_interviewing",
        2,
        false,
        &["offer", "rejected_interviewing"],
    ),
];

pub fn next(status: &str) -> Option<&'static [&'static str]> {
    LIFECYCLE.iter().find(|s| s.0 == status).map(|s| s.3)
}

/// What to tell whoever made a move the lifecycle does not expect; None for
/// one of the usual ones. Said, never refused.
pub fn unexpected(was: &str, to: &str) -> Option<String> {
    let was = if was.is_empty() { "pending" } else { was };
    let usual = next(was)?;
    if was == to || usual.contains(&to) {
        return None;
    }
    let usual = match usual.join(", ") {
        s if s.is_empty() => "none, it is closed".into(),
        s => s,
    };
    Some(format!(
        "Saved, but {was} to {to} is not a usual move (from {was}: {usual}). \
         If it was a mistake, set it back."
    ))
}

pub fn known(status: &str) -> bool {
    LIFECYCLE.iter().any(|s| s.0 == status)
}

/// It can still turn into a job.
pub fn live(status: &str) -> bool {
    LIFECYCLE.iter().any(|s| s.0 == status && s.2)
}

/// Sent, and nothing more is expected to happen.
pub fn terminal(status: &str) -> bool {
    LIFECYCLE.iter().any(|s| s.0 == status && s.1 > 0 && !s.2)
}

/// The statuses of an application that got at least this far.
pub fn reached(stage: u8) -> Vec<&'static str> {
    LIFECYCLE
        .iter()
        .filter(|s| s.1 >= stage)
        .map(|s| s.0)
        .collect()
}

/// Each node of the funnel: its id, its label, and the statuses in it. Nodes
/// are cumulative, so the chart shows progress and not only where things sit.
pub fn nodes() -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    vec![
        ("all", "All applications", reached(0)),
        ("pending", "Draft", vec!["pending"]),
        ("applied_s", "Applied", reached(1)),
        ("awaiting", "Awaiting reply", vec!["applied"]),
        ("interview_s", "Interviewed", reached(2)),
        ("still_iv", "Interviewing", vec!["interviewing"]),
        ("offer_s", "Offers", reached(3)),
        ("deciding", "Offer pending", vec!["offer"]),
        ("accepted", "Accepted", vec!["accepted"]),
        ("refused", "Declined by me", vec!["refused"]),
        ("rejected", "Rejected", vec!["rejected"]),
        ("ghosted", "Ghosted", vec!["ghosted"]),
        (
            "rejected_iv",
            "Rejected after interview",
            vec!["rejected_interviewing"],
        ),
        (
            "ghosted_iv",
            "Ghosted after interview",
            vec!["ghosted_interviewing"],
        ),
    ]
}

/// Source and target of each flow. What flows along it is what the target
/// node holds.
pub const FLOWS: [(&str, &str); 13] = [
    ("all", "pending"),
    ("all", "applied_s"),
    ("applied_s", "awaiting"),
    ("applied_s", "interview_s"),
    ("applied_s", "rejected"),
    ("applied_s", "ghosted"),
    ("interview_s", "still_iv"),
    ("interview_s", "offer_s"),
    ("interview_s", "rejected_iv"),
    ("interview_s", "ghosted_iv"),
    ("offer_s", "deciding"),
    ("offer_s", "accepted"),
    ("offer_s", "refused"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn all() -> BTreeSet<&'static str> {
        reached(0).into_iter().collect()
    }

    #[test]
    fn every_status_is_reached_and_none_goes_back() {
        let stage = |s: &str| LIFECYCLE.iter().find(|l| l.0 == s).unwrap().1;
        let (mut seen, mut todo) = (BTreeSet::from(["pending"]), vec!["pending"]);
        while let Some(s) = todo.pop() {
            for to in next(s).unwrap() {
                assert!(known(to) && *to != s, "{s} to {to}");
                assert!(stage(to) >= stage(s), "{s} to {to} goes back");
                if seen.insert(to) {
                    todo.push(to);
                }
            }
        }
        assert_eq!(seen, all());
        for (s, stage, live, next) in LIFECYCLE {
            assert_eq!(stage == 0, s == "pending");
            assert!(!live || !next.is_empty(), "{s} has nowhere to go");
            // Only giving up on a reply can be taken back.
            assert_eq!(terminal(s) && !next.is_empty(), s.starts_with("ghosted"));
        }
    }

    #[test]
    fn the_funnel_holds_every_status_once() {
        let nodes = nodes();
        let of = |id: &str| nodes.iter().find(|n| n.0 == id).unwrap().2.clone();
        for (from, to) in FLOWS {
            assert!(
                of(to).iter().all(|s| of(from).contains(s)),
                "{from} to {to}"
            );
        }
        let leaves = nodes.iter().filter(|n| FLOWS.iter().all(|f| f.0 != n.0));
        let mut held: Vec<&str> = leaves.flat_map(|n| n.2.clone()).collect();
        held.sort();
        assert_eq!(held, all().into_iter().collect::<Vec<_>>());
    }

    #[test]
    fn an_unusual_move_is_said() {
        let said = unexpected("applied", "rejected_interviewing").unwrap();
        assert!(said.contains("interviewing, rejected, ghosted"), "{said}");
        assert_eq!(unexpected("applied", "interviewing"), None);
        assert_eq!(unexpected("offer", "offer"), None);
        assert_eq!(unexpected("", "applied"), None);
    }
}
