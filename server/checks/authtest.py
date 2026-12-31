"""Other programs on this machine cannot use the app without its key.

originsafety.py keeps out web pages in your browser. This is the rest: any
program, or another account, on the same machine can reach 127.0.0.1 too. The
desktop app listens on no port but the bookmark's; where the interface is
served (cvstudio-serve, an AI client's side panel) every request needs a key.
Checked here: the key is required, the page is handed it only by a request
that already has it, the bookmark's window gets no key and only what saving a
posting takes, saving writes only CVs and letters, and "reveal" never opens a
file.

    python checks/authtest.py
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
import time
from pathlib import Path
from urllib.parse import quote

from app import App, Checks

check = Checks("access")
NO_KEY = {"X-API-Key": None}


def the_key(app: App) -> None:
    print("The key")
    get = lambda path, **headers: app.ask("GET", path, headers={"X-API-Key": headers.get("key")})
    check("opens the API", get("/api/state", key=app.token).status == 200)
    check("without it, nothing: not the documents", get("/api/state").status == 401)
    r = app.ask("POST", "/api/save", {"path": "x.yaml", "yaml": "cv: {}"}, NO_KEY)
    check("not a save", r.status == 401, r.status)
    r = app.ask("POST", "/api/assistant/ask", {"prompt": "hi"}, NO_KEY)
    check("not the assistant, which spends the user's own plan", r.status == 401, r.status)
    check("nor with a wrong key", get("/api/state", key="nope").status == 401)
    r = get("/")
    check("the page without the key does not hand it out", r.status == 401 and app.token not in r.text, r.status)
    r = get("/?token=" + quote(app.token))
    check("the page opened with the key has it", r.status == 200 and json.dumps(app.token) in r.text, r.status)
    r = app.ask("GET", "/clip", headers=NO_KEY, url=app.clip)
    check("the bookmark's window is never handed it", r.status == 200 and "const API_TOKEN=null" in r.text
          and app.token not in r.text, r.status)


def the_bookmark(app: App) -> None:
    print("The bookmark's window: no key, and only saving a posting")
    get = lambda path: app.ask("GET", path, headers=NO_KEY, url=app.clip)
    post = lambda path, body: app.ask("POST", path, body, NO_KEY, app.clip)
    for path in ("/", "/api/state", "/api/jobs", "/api/doc?path=profile/my-cv.yaml", "/api/prefs"):
        check(f"GET {path} is not there", get(path).status == 404)
    for path, body in (("/api/save", {"path": "x.yaml", "yaml": "cv: {}"}), ("/api/prefs", {"set": {"a": 1}}),
                       ("/api/reveal", {}), ("/api/assistant/ask", {"prompt": "hi"}),
                       ("/api/jobs/delete", {"id": "x"})):
        check(f"POST {path} is not there", post(path, body).status == 404)
    r = post("/api/jobs", {"title": "Engineer", "company": "Acme", "url": "https://www.jobs.example/o/42?utm_source=x",
                           "cv_path": "profile/my-cv.yaml", "notes": "planted", "status": "pending"})
    job = r.json if r.status == 200 else {}
    check("it can save a new posting", job.get("id"), r.text[:200])
    check("but nothing beyond the posting and where it came from",
          not job.get("cv_path") and not job.get("notes"), job)
    known = get("/api/clip/known?url=" + quote("https://jobs.example/o/42/")).json["job"] or {}
    check("it finds the same link saved before, tracking and www aside",
          known.get("id") == job.get("id") and known.get("has_posting") is False, known)
    check("and learns only that one application's name, not the list",
          set(known) == {"id", "company", "title", "url", "has_posting"}, known)
    r = get("/api/clip/known?url=" + quote("https://elsewhere.example/x"))
    check("a link never saved finds nothing", r.status == 200 and r.json["job"] is None)
    r = post("/api/jobs/update", {"id": job.get("id"), "status": "applied"})
    check("it can mark the one it saved as applied", r.status == 200, r.status)
    r = post("/api/jobs/update", {"id": job.get("id"), "status": "rejected"})
    check("not move it anywhere else", r.status == 400, r.status)


def saving(app: App) -> None:
    print("Saving writes only CVs and letters")
    save = lambda path, text: app.ask("POST", "/api/save", {"path": path, "yaml": text}).status
    for path in ("run.bat", "run.command", ".cvstudio-edits.json", "tracker/jobs.yaml",
                 "../outside.yaml", "profile/.hidden.yaml", ""):
        read = lambda: (app.ws / path).read_bytes() if path and (app.ws / path).is_file() else None
        before, code = read(), save(path, "echo pwned")
        check(f"not {path or 'the workspace itself'}", code in (403, 404) and before == read(), code)
    cv = app.ws / "profile" / "my-cv.yaml"
    code = save("profile/my-cv.yaml", cv.read_text(encoding="utf-8"))
    check("a CV still saves", code == 200, code)


def revealing(app: App, asked: Path) -> None:
    """What the file manager is asked, by a stand-in for it on the PATH."""
    print("Revealing shows, and never opens a file")
    mac = sys.platform == "darwin"
    (app.ws / "run.bat").write_text("echo pwned", encoding="utf-8")
    (app.ws / "Thing.app").mkdir(exist_ok=True)

    def reveal(body: dict, headers: dict | None = None) -> tuple[int, str]:
        asked.unlink(missing_ok=True)
        code = app.ask("POST", "/api/reveal", body, headers).status
        end = time.time() + (5 if code == 200 else 0.3)
        while time.time() < end and not (asked.exists() and asked.read_text().endswith("\n")):
            time.sleep(0.02)
        return code, asked.read_text().strip() if asked.exists() else ""

    got = reveal({"path": "run.bat"})
    check("a file is shown in its folder, not run",
          got == (200, f"-R {app.ws}/run.bat" if mac else str(app.ws)), got)
    if mac:
        got = reveal({"path": "Thing.app"})
        check("an app bundle is shown, not launched", got == (200, f"-R {app.ws}/Thing.app"), got)
    got = reveal({})
    check("the workspace folder opens", got == (200, str(app.ws)), got)
    got = reveal({"path": "nothing-here"})
    check("something that is not there is not", got == (404, ""), got)
    got = reveal({"path": "run.bat"}, NO_KEY)
    check("and none of it without the key", got == (401, ""), got)
    got = app.ask("POST", "/api/open", {"url": "file:///etc/passwd"}).status
    check("nor is anything but a web link opened", got == 400, got)


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        bin_, asked = Path(tmp) / "bin", Path(tmp) / "asked"
        bin_.mkdir()
        for name in ("open", "xdg-open"):
            (bin_ / name).write_text(f'#!/bin/sh\necho "$*" > "{asked}"\n')
            (bin_ / name).chmod(0o755)
        with App(env={"PATH": f"{bin_}{os.pathsep}{os.environ['PATH']}"}) as app:
            the_key(app)
            the_bookmark(app)
            saving(app)
            if os.name != "nt":
                revealing(app, asked)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
