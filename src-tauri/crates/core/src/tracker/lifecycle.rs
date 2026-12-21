//! The application lifecycle: every status, how far an application in it got,
//! whether it can still turn into a job, and the moves expected from it.
//!
//! The same table as `LIFECYCLE` in server/jobs.py, which explains it;
//! checks/coretest.py compares the two while both exist.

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

pub fn known(status: &str) -> bool {
    LIFECYCLE.iter().any(|s| s.0 == status)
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
