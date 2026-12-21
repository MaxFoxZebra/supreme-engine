//! The content policy the app's page is served with.
//!
//! The page may run its own scripts and nothing else: no script from another
//! site, no request to one, nothing framed from one. So even text that got
//! into the page from a job posting or a CV could not send the user's
//! documents anywhere.
//!
//! The page has one inline script, which the worker fills with the user's
//! preferences, so its text changes and a hash of it would not do. Each time
//! the page is served it gets a new nonce, and only scripts carrying it run.
//! Inline styles stay allowed: the interface sets many, and a style cannot
//! send anything out under this policy (images and fonts are the app's own).

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use crate::router::Response;

/// 128 unpredictable bits as hex, from the standard library's RandomState,
/// whose keys come from the operating system's random source.
pub fn nonce() -> String {
    let keys = RandomState::new();
    (0u64..2)
        .map(|i| {
            let mut h = keys.build_hasher();
            h.write_u64(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// The policy for a page whose inline scripts carry `nonce`.
pub fn policy(nonce: &str) -> String {
    [
        "default-src 'self'".to_string(),
        format!("script-src 'self' 'nonce-{nonce}'"),
        "style-src 'self' 'unsafe-inline'".into(),
        "img-src 'self' data: blob:".into(),
        "font-src 'self' data:".into(),
        // The app's own routes, and Tauri's IPC (ipc:// on macOS and Linux,
        // http://ipc.localhost on Windows).
        "connect-src 'self' ipc: http://ipc.localhost".into(),
        "frame-src 'self' blob:".into(),
        "object-src 'none'".into(),
        "base-uri 'none'".into(),
        "form-action 'self'".into(),
        "frame-ancestors 'none'".into(),
    ]
    .join("; ")
}

/// For an HTML reply: give each inline `<script>` the nonce, and return the
/// policy to send with it. Anything else is left alone and gets `None`.
pub fn harden(resp: &mut Response) -> Option<String> {
    if !resp.ctype.starts_with("text/html") {
        return None;
    }
    let n = nonce();
    let page = String::from_utf8_lossy(&resp.body);
    // Only the bare tag: `<script src=...>` loads a file of the app's own,
    // which 'self' already allows, and must not be given the nonce.
    resp.body = page
        .replace("<script>", &format!("<script nonce=\"{n}\">"))
        .into_bytes();
    Some(policy(&n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &str) -> Response {
        Response {
            status: 200,
            ctype: "text/html; charset=utf-8".into(),
            body: html.as_bytes().to_vec(),
            filename: None,
        }
    }

    #[test]
    fn inline_scripts_get_this_load_s_nonce_and_files_do_not() {
        let mut r = page("<script>var a=1</script><script src=\"/static/js/core.js\"></script>");
        let p = harden(&mut r).expect("a page gets a policy");
        let html = String::from_utf8(r.body).unwrap();
        let n = p
            .split("'nonce-")
            .nth(1)
            .and_then(|s| s.split('\'').next())
            .unwrap();
        assert_eq!(n.len(), 32);
        assert!(html.starts_with(&format!("<script nonce=\"{n}\">var a=1")));
        assert!(html.contains("<script src=\"/static/js/core.js\">"));
    }

    #[test]
    fn each_load_gets_a_new_nonce() {
        assert_ne!(nonce(), nonce());
    }

    #[test]
    fn the_policy_keeps_other_sites_out() {
        let p = policy("x");
        for part in [
            "default-src 'self'",
            "script-src 'self' 'nonce-x'",
            "object-src 'none'",
            "base-uri 'none'",
        ] {
            assert!(p.contains(part), "{part} missing from {p}");
        }
        assert!(!p.contains("unsafe-eval"));
        assert!(!p.contains("script-src 'self' 'unsafe-inline'"));
        assert!(!p.contains("https:"));
        assert!(!p.contains('*'));
    }

    #[test]
    fn other_replies_are_left_alone() {
        let mut r = Response::json(200, &serde_json::json!({"html": "<script>"}));
        let before = r.clone();
        assert_eq!(harden(&mut r), None);
        assert_eq!(r, before);
    }
}
