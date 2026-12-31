//! The bookmark's window over a real connection. What it may ask for is
//! tested in src/clip.rs; here, that it is answered at all.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use cvstudio_core::{clip, Request, Response, Router};

fn ask(port: u16, text: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(text.as_bytes()).unwrap();
    let mut said = String::new();
    s.read_to_string(&mut said).unwrap();
    said
}

#[test]
fn the_window_is_served() {
    // A port that is free now, and still a moment later.
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    std::env::set_var("CVSTUDIO_CLIP_PORT", port.to_string());
    assert_eq!(clip::state()["why"], "not started");
    let app = Router::new().route("POST", "/api/jobs", |r: &Request| {
        Response::text(
            "application/json",
            String::from_utf8(r.body.clone()).unwrap(),
        )
    });
    clip::listen(Arc::new(app));
    assert_eq!(clip::state()["ok"], true);

    let head = "HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n";
    let page = ask(port, &format!("GET /clip {head}\r\n"));
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("Save to CV Studio"));
    assert!(ask(port, &format!("GET /api/state {head}\r\n")).starts_with("HTTP/1.1 404"));
    let body = r#"{"title": "é", "notes": "no"}"#;
    let post = format!(
        "POST /api/jobs {head}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert!(ask(port, &post).ends_with(r#"{"title":"é"}"#));
}
