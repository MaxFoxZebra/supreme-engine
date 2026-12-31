//! The tools, by name. What each is called, what it says it does and what it
//! takes is in tools.json; what it does is one function each.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;

use crate::session::{Args, Call, Reply};
use crate::words::Done;
use crate::{documents, jobs, pages, studio, views};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Changes nothing. Its use is still worth showing the user.
    Reads,
    /// Watched for the documents it changes, which the user can then keep or
    /// undo.
    Writes,
    /// A view's own, for what the user does in it.
    Yours,
    /// A view's own, for what it shows.
    Shown,
}

pub struct Tool {
    pub name: &'static str,
    pub kind: Kind,
    pub run: fn(&Call, &Args) -> Done<Reply>,
}

const fn tool(name: &'static str, kind: Kind, run: fn(&Call, &Args) -> Done<Reply>) -> Tool {
    Tool { name, kind, run }
}

use Kind::{Reads, Shown, Writes, Yours};

pub const ALL: [Tool; 30] = [
    tool("record_job_scan", Writes, jobs::record_job_scan),
    tool("decide_job_scan", Writes, jobs::decide_job_scan),
    tool("list_jobs", Reads, jobs::list_jobs),
    tool("read_job", Reads, jobs::read_job),
    tool("find_job", Reads, jobs::find_job),
    tool("set_job_status", Writes, jobs::set_job_status),
    tool("update_job_tracking", Writes, jobs::update_job_tracking),
    tool("save_interview_prep", Writes, jobs::save_interview_prep),
    tool("score_job", Writes, jobs::score_job),
    tool("add_job", Writes, jobs::add_job),
    tool("read_posting", Reads, jobs::read_posting),
    tool("read_cv", Reads, documents::read_cv),
    tool("write_cv", Writes, documents::write_cv),
    tool("edit_cv_fields", Writes, documents::edit_cv_fields),
    tool("file_history", Reads, documents::file_history),
    tool("set_base_cv", Writes, documents::set_base_cv),
    tool("create_cv", Writes, documents::create_cv),
    tool("ats_check", Reads, pages::ats_check),
    tool("write_letter", Writes, documents::write_letter),
    tool("translate_cv", Writes, documents::translate_cv),
    tool("workspace_info", Reads, documents::workspace_info),
    tool("job_stats", Reads, views::job_stats),
    tool("show_application", Reads, views::show_application),
    tool("today", Reads, views::today),
    tool("job_view_data", Shown, views::job_view_data),
    tool("render_cv", Reads, pages::render_cv),
    tool("review_change", Yours, pages::review_change),
    tool("page_view_data", Shown, pages::page_view_data),
    tool("edit_on_page", Yours, pages::edit_on_page),
    tool("open_studio", Reads, studio::open_studio),
];

/// Tools that became part of another in 0.51.0. They answer whoever still
/// calls them, but no client is told of them. To be taken out, with
/// retired.json, in the release after.
pub const RETIRED: [Tool; 13] = [
    tool("job_scans", Reads, jobs::job_scans),
    tool("set_company_logo", Writes, jobs::set_company_logo),
    tool("job_alerts", Reads, jobs::job_alerts),
    tool("calendar", Reads, jobs::calendar),
    tool("save_person", Writes, jobs::save_person),
    tool("get_interview_prep", Reads, jobs::get_interview_prep),
    tool("list_cvs", Reads, documents::list_cvs),
    tool("restore_version", Writes, documents::restore_version),
    tool("create_letter", Writes, documents::create_letter),
    tool("add_language", Writes, documents::add_language),
    tool("translation_status", Reads, documents::translation_status),
    tool(
        "mark_translation_current",
        Writes,
        documents::mark_translation_current,
    ),
    tool("design_options", Reads, documents::design_options),
];

/// What a client is told of each tool, in the order it is told.
pub static SAID: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).expect("tools.json"));

/// What the retired ones take, to check a call against.
static TOOK: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("retired.json")).expect("retired.json"));

static BY_NAME: LazyLock<HashMap<&str, (&Tool, &Value)>> = LazyLock::new(|| {
    let said = |name: &str| SAID.iter().chain(TOOK.iter()).find(|t| t["name"] == name);
    ALL.iter()
        .chain(&RETIRED)
        .filter_map(|t| Some((t.name, (t, said(t.name)?))))
        .collect()
});

/// A tool and what is said of it.
pub fn find(name: &str) -> Option<(&'static Tool, &'static Value)> {
    BY_NAME.get(name).copied()
}

/// Whether only the views call it. A client that shows views hides it from
/// its model; one that does not would list it like any other, so it is not
/// told of it.
pub fn for_views(said: &Value) -> bool {
    let visible = said["_meta"]["ui"]["visibility"].as_array();
    visible.is_some_and(|v| v.contains(&"app".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_said_and_every_one_said_is_there() {
        assert_eq!(SAID.len(), ALL.len());
        assert_eq!(TOOK.len(), RETIRED.len());
        for t in &RETIRED {
            assert!(find(t.name).is_some(), "{}", t.name);
            assert!(!SAID.iter().any(|s| s["name"] == t.name), "{}", t.name);
        }
        for t in &ALL {
            let (_, said) = find(t.name).expect(t.name);
            assert_eq!(
                said["annotations"]["readOnlyHint"] == true,
                matches!(t.kind, Kind::Reads) || t.name == "page_view_data",
                "{}",
                t.name
            );
            assert_eq!(
                for_views(said),
                matches!(t.kind, Kind::Yours | Kind::Shown),
                "{}",
                t.name
            );
        }
    }
}
