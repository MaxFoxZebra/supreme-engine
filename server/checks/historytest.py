"""History: every version of every CV, letter and application, who made it,
and a way back to any of them.

    python checks/historytest.py
"""

from __future__ import annotations

import os
import time
from pathlib import Path

from app import App, Checks, Mcp

check = Checks("history")
CV = "profile/my-cv.yaml"


def outside(p: Path, text: str) -> None:
    """A change made in another program, seen even on a file system that keeps
    times coarsely."""
    p.write_text(text, encoding="utf-8")
    t = time.time() + 5
    os.utime(p, (t, t))


def main() -> int:
    with App() as app, app.mcp() as ai:
        the_app(app, ai)
        an_ai_client(app, ai)
        samples(app)
    return check.done()


def the_app(app: App, ai: Mcp) -> None:
    cv = app.ws / CV
    read = lambda: cv.read_text(encoding="utf-8")
    of = lambda rel=CV: app.get("/api/history", path=rel)
    who = lambda rel=CV: [(v["who"], v.get("tool")) for v in of(rel)["versions"]]
    name = lambda n: app.post("/api/save", {"path": CV, "patches": [{"path": ["cv", "name"], "value": n}]})
    diff = lambda v, **q: app.get("/api/history/diff", path=CV, id=v["id"], **q)
    lines = lambda d, t: [ln["text"] for ln in d["lines"] if ln["t"] == t]

    print("Who changed what")
    r = ai.call("edit_cv_fields", path=CV, edits=[{"path": ["cv", "name"], "value": "Alex M."}])
    check("an AI client's edit goes through", not r.get("isError"), r)
    name("Alex Moreau")
    name("A. Moreau")
    check("its change is its own version, named", ("claude", "edit_cv_fields") in who(), who())
    check("your saves a moment apart are one version", [w for w, _ in who()].count("you") == 1, who())
    check("newest first", who()[0][0] == "you" and who()[-1][0] == "start", who())
    check("it is kept outside the workspace", (app.data / "history").is_dir() and not list(app.ws.rglob("history*")))
    mine = of()["versions"][0]
    check("and it says when it began", bool(mine.get("since")), mine)
    check("and how many lines it moved", mine["lines"] == {"added": 1, "removed": 1}, mine["lines"])
    outside(cv, read().replace("A. Moreau", "Alexandre Moreau"))
    name("Alexandre Moreau!")
    check("a change made outside CV Studio is kept as such", [w for w, _ in who()][:2] == ["you", "elsewhere"], who())

    print("What a version changed")
    theirs = next(v for v in of()["versions"] if v["who"] == "claude")
    d = diff(theirs)
    check("against the version before it", any("Alex M." in x for x in lines(d, "add"))
          and any("Your Name" in x for x in lines(d, "del")), d)
    check("long unchanged runs are cut short", any(ln["t"] == "skip" for ln in d["lines"]))
    d = diff(theirs, against="now")
    check("and against the file now", any("Alexandre Moreau!" in x for x in lines(d, "add")), d)

    print("Restoring")
    restore = lambda rel, v: app.ask("POST", "/api/history/restore", {"path": rel, "id": v})
    restore(CV, theirs["id"])
    check("puts the file back as that version", "Alex M." in read() and "Moreau" not in read())
    vs = of()["versions"]
    check("is a version of its own, saying so", vs[0]["tool"] == "restore"
          and "Restored the version of" in (vs[0]["note"] or ""), vs[0])
    check("and loses nothing in between", any(v["who"] == "elsewhere" for v in vs))
    check("an unknown version is refused", restore(CV, "nope").status == 400, restore(CV, "nope").status)

    print("Deleted, and back")
    letter = app.post("/api/letter/new", {"name": "plain"})["path"]
    app.post("/api/save", {"path": letter, "body": "A sentence worth keeping."})
    app.post("/api/doc/delete", {"path": letter})
    vs = of(letter)["versions"]
    check("a deleted file says so", vs[0]["deleted"] and not of(letter)["exists"], vs[0])
    restore(letter, vs[1]["id"])
    check("and its last version brings it back", (app.ws / letter).is_file()
          and "worth keeping" in (app.ws / letter).read_text(encoding="utf-8"))

    print("Applications")
    ai.call("add_job", company="Scaleway", title="AI Evangelist")
    job = app.jobs()[0]
    app.post("/api/jobs/update", {"id": job["id"], "status": "applied", "notes": "Sent on Monday"})
    path = next(f"tracker/{p.name}" for p in (app.ws / "tracker").glob("scaleway-*.yaml"))
    check("each change to an application is kept", [w for w, _ in who(path)] == ["you", "claude"], who(path))
    recent = app.get("/api/history/recent")["changes"]
    label = next((c.get("label") for c in recent if c["path"] == path), None)
    check("recent changes name it by company and role", label == "Scaleway, AI Evangelist", label)
    restore(path, of(path)["versions"][1]["id"])
    back = app.job(job["id"])
    check("and one can be restored", back["status"] == "pending" and not back.get("notes"), back)


def an_ai_client(app: App, ai: Mcp) -> None:
    print("Through an AI client")
    tools = ai.tools()
    check("the history tools are listed", {"file_history", "write_cv"} <= set(tools))
    check("file_history only reads",
          (tools.get("file_history", {}).get("annotations") or {}).get("readOnlyHint") is True)
    text = ai.text("file_history", path=CV)
    check("it sees its own changes", "edit_cv_fields" in text, text)
    vid = next(line.split()[1] for line in text.splitlines() if "as it was when history began" in line)
    theirs = next(line.split()[1] for line in text.splitlines() if "edit_cv_fields" in line)
    diff = ai.text("file_history", path=CV, version_id=theirs)
    check("a version's changes can be read", "lines against the version before" in diff, diff[:200])
    r = ai.call("write_cv", path=CV, version_id=vid)
    check("a CV can be restored", not r.get("isError")
          and "Your Name" in (app.ws / CV).read_text(encoding="utf-8"), r)
    path = next(f"tracker/{p.name}" for p in (app.ws / "tracker").glob("*.yaml"))
    vid = ai.text("file_history", path=path).splitlines()[1].split()[1]
    r = ai.call("write_cv", path=path, version_id=vid)
    check("an application is not restored by a model", bool(r.get("isError")), r)


def samples(app: App) -> None:
    print("Sample data")
    app.sample(3)
    app.post("/api/save", {"path": CV, "patches": [{"path": ["cv", "name"], "value": "Somebody"}]})
    check("is not kept", app.get("/api/history", path=CV)["versions"] == [])


if __name__ == "__main__":
    raise SystemExit(main())
