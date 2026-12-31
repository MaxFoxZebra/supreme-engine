//! A document's page: rendered for the model to look at, and for the user to
//! click, edit and review in the conversation. The worker draws it; what is
//! the user's to decide is settled here.

use cvstudio_core::documents::is_letter;
use cvstudio_core::documents::Settled;
use cvstudio_core::tracker::Record;
use cvstudio_core::{letters, place, py, review};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::documents::unsourced;
use crate::session::{at, Args, Call, Reply};
use crate::views::logo_uri;
use crate::words::{line, no, or_null, Done};

type Said = Done<Reply>;

/// The application a document is for: the one named, else the one it is
/// attached to.
fn job_for(c: &Call, rel: &str, id: Option<&str>) -> Done<Option<Record>> {
    let is = |j: &Record| match id {
        Some(id) => at(j, "id") == id,
        None => at(j, "cv_path") == rel,
    };
    Ok(c.jobs()?.into_iter().find(is))
}

/// The application as the page names it.
fn card(c: &Call, rel: &str) -> Value {
    match job_for(c, rel, None) {
        Ok(Some(j)) => json!({
            "id": at(&j, "id"), "company": or_null(line(at(&j, "company"), 60)),
            "title": or_null(line(at(&j, "title"), 80)), "logo": logo_uri(c, &j),
        }),
        _ => Value::Null,
    }
}

/// `fresh` forgets the render before: after an undo, what is left to review
/// is the only comparison that means anything.
fn draw(c: &Call, path: &str, page: i64, views: bool, fresh: bool) -> Said {
    let rel = c.path(path)?;
    if !c.ws().join(&rel).is_file() {
        return no(format!("There is no document at {path}."));
    }
    let mut args = json!({"path": rel, "page": page, "views": views, "fresh": fresh,
                          "facts": letters::facts(&c.s.here.tracker, c.ws(), &rel)});
    if views {
        args["review"] = review::payload(c.ws(), &rel).unwrap_or_default();
        args["job"] = card(c, &rel);
    }
    Ok(Reply::from_worker(c.worker().call("page", &args)?))
}

pub fn render_cv(c: &Call, a: &Args) -> Said {
    let path = a.str("path");
    let r = draw(c, path, a.int("page").unwrap_or(1), c.who.views, false)?;
    let sent = r.structured.is_some();
    let what = if r.is_error {
        "failed"
    } else if sent {
        "sent the page view its data"
    } else {
        "sent no data for a view, as the client did not say it shows views"
    };
    let note = json!({"path": path, "data": sent});
    c.s.views_note(
        c.who,
        "render",
        note,
        &format!("render_cv of {path} {what}"),
    );
    Ok(warned(c, &c.path(path)?, r))
}

pub fn ats_check(c: &Call, a: &Args) -> Said {
    let rel = c.path(a.str("path"))?;
    let views = c.who.views;
    let mut args = json!({"path": rel, "views": views,
                          "job": job_for(c, &rel, a.some("job_id"))?});
    if views {
        args["review"] = review::payload(c.ws(), &rel).unwrap_or_default();
        args["card"] = card(c, &rel);
    }
    let r = Reply::from_worker(c.worker().call("ats", &args)?);
    Ok(warned(c, &rel, r))
}

/// A reply, and what in the document has to be checked with the user.
fn warned(c: &Call, rel: &str, mut r: Reply) -> Reply {
    let said = unsourced(c, rel);
    if !r.is_error && !said.is_empty() {
        r.content.push(json!({"type": "text", "text": said}));
    }
    r
}

pub fn review_change(c: &Call, a: &Args) -> Said {
    let path = a.str("path");
    let rel = c.doc_path(path)?;
    let undo = match a.str("action") {
        "undo" => true,
        "keep" => false,
        _ => return no("Keep or undo, nothing else."),
    };
    let ids: Vec<&str> = a.list("ids").iter().filter_map(Value::as_str).collect();
    let ids = &ids[..ids.len().min(200)];
    match c.documents().settle(&rel, ids, undo, a.some("sig"))? {
        Settled::Done => draw(c, path, a.int("page").unwrap_or(1), true, true),
        Settled::Moved => no(
            "The document changed while you were reviewing it. The changes are shown again as \
             they are now.",
        ),
        Settled::ToDelete => {
            no("Undoing all of a new document is deleting it: do that in the app.")
        }
    }
}

pub fn page_view_data(c: &Call, a: &Args) -> Said {
    let what = a.str("what");
    if !c.s.view_asked() {
        let said = format!("the page view is running in the chat: it asked for {what}");
        c.s.views_note(c.who, "asked", json!({ "what": what }), &said);
    }
    if what == "fields" {
        let rel = c.doc_path(a.str("path"))?;
        let text = c.read(&rel)?;
        let block = Some(a.get("block")).filter(|b| b.is_object());
        let args = json!({"text": text, "letter": is_letter(&rel),
                          "block": block.unwrap_or(&json!({}))});
        let mut f = c.worker().call("page_fields", &args)?;
        f["src"] = json!(signature(&text));
        return Ok(Reply::view("fields", f, true));
    }
    let args = json!({"what": what, "path": a.str("path"), "page": a.str("page"),
                      "rid": a.str("rid")});
    Ok(Reply::from_worker(c.worker().call("page_data", &args)?))
}

/// What a page was drawn from, so that an edit of an older one is refused.
fn signature(text: &str) -> String {
    place::hex(&Sha256::digest(text.as_bytes()))[..16].into()
}

/// A typo, a date, a word: fixed by the user in a form over the page, and
/// saved as theirs, not as an AI client's.
pub fn edit_on_page(c: &Call, a: &Args) -> Said {
    let (path, page) = (a.str("path"), a.int("page").unwrap_or(1));
    let rel = c.doc_path(path)?;
    let text = c.read(&rel)?;
    if signature(&text) != a.str("src") {
        return no("The document changed since this page was drawn. Edit it on the latest page.");
    }
    let put = |into: &str, like: Option<&str>| -> Done<Option<String>> {
        let args = json!({"text": into, "letter": is_letter(&rel), "block": a.get("block"),
                          "values": a.get("values"), "like": like});
        let said = c.worker().call("page_apply", &args)?;
        Ok(said["text"].as_str().map(String::from))
    };
    let Some(new) = put(&text, None)? else {
        return no("That part is no longer there. Render it again.");
    };
    if new == text {
        return draw(c, path, page, true, false);
    }
    // What an AI client changed can still be taken back; the user's own words
    // never become part of that.
    let entry = review::entry(c.ws(), &rel)?.unwrap_or_default();
    let kept = review::kept(&entry)?.map(String::from);
    let mirrored = kept
        .as_deref()
        .and_then(|kept| put(kept, Some(&text)).ok().flatten())
        .filter(|m| Some(m) != kept.as_ref());
    if let Some(mirrored) = &mirrored {
        review::set_before(c.ws(), &rel, mirrored)?;
    }
    c.documents().replace(&rel, &new, "page")?;
    let done = draw(c, path, page, true, false);
    let why = match done {
        Ok(r) if !r.is_error => return Ok(r),
        Ok(r) => r
            .content
            .first()
            .map(|c| py::to_str(&c["text"]))
            .unwrap_or_default(),
        Err(e) => e.why(),
    };
    // Nothing half saved: the file goes back, and the page with it.
    c.documents().replace(&rel, &text, "page")?;
    if let Some(kept) = kept.filter(|_| mirrored.is_some()) {
        review::set_before(c.ws(), &rel, &kept)?;
    }
    let _ = draw(c, path, page, true, false);
    let why = why.replace("RENDER FAILED", "");
    let why: String = why.trim().chars().take(600).collect();
    no(format!(
        "Not saved: with that change the page does not render. {why}"
    ))
}
