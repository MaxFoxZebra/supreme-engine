"""Applications as files: readable, editable by hand, safe in a synced folder.

    python checks/trackertest.py

One YAML file per application in tracker/. This checks what that promises:
the file reads like the application, an edit made outside the app shows up,
a sync client's conflicted copy does not show twice, the app and an AI client
writing at once lose nothing, the index outside the workspace is only ever a
copy, and a workspace that still has applications.db (this computer's, or a
second one's that has not synced yet) moves out of it without bringing back
the deleted or putting an old status over a new one.
"""

from __future__ import annotations

import json
import shutil
import sqlite3
import tempfile
import time
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from app import App, Checks

check = Checks("tracker")


def tick() -> None:
    # Timestamps are to the second; a test that orders two writes waits one.
    time.sleep(1.05)


# The schema applications.db had, to make one the way the app used to.
OLD_SCHEMA = """
CREATE TABLE jobs (
  id TEXT PRIMARY KEY, title TEXT NOT NULL, company TEXT NOT NULL, location TEXT,
  country TEXT, description TEXT, url TEXT, source TEXT, score INTEGER,
  status TEXT NOT NULL DEFAULT 'pending', notes TEXT, followup_date TEXT,
  interview_at TEXT, interview_tz TEXT, contact_email TEXT, last_contact_at TEXT,
  salary_expected INTEGER, salary_offered INTEGER, salary_currency TEXT NOT NULL DEFAULT 'EUR',
  status_history TEXT NOT NULL DEFAULT '[]', cv_path TEXT, letter_path TEXT, logo TEXT,
  language TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
  people TEXT, rounds TEXT, prep TEXT);
CREATE TABLE trash (id TEXT PRIMARY KEY, data TEXT NOT NULL, deleted_at TEXT NOT NULL);
"""


def old_db(ws: Path, rows: list[dict], trash: list[dict] = ()) -> None:
    con = sqlite3.connect(ws / "applications.db")
    con.execute("PRAGMA journal_mode=WAL")
    con.executescript(OLD_SCHEMA)
    for r in rows:
        con.execute(f"INSERT INTO jobs ({', '.join(r)}) VALUES ({', '.join('?' * len(r))})", list(r.values()))
    for t in trash:
        con.execute("INSERT INTO trash VALUES (?,?,?)", (t["id"], json.dumps(t), t["deleted_at"]))
    con.commit()
    con.close()


def old_row(id_: str, company: str, status: str, updated: str, **kw) -> dict:
    return {"id": id_ * 32, "title": "Engineer", "company": company, "status": status,
            "status_history": json.dumps([{"status": "applied", "at": "2026-08-01T09:00:00"}]
                                         + ([{"status": status, "at": updated}] if status != "applied" else [])),
            "created_at": "2026-08-01T09:00:00", "updated_at": updated, **kw}


def by_id(app: App) -> dict:
    return {j["id"]: j for j in app.jobs()}


def file_format(app: App) -> None:
    print("The file")
    tracker = app.ws / "tracker"
    notes = "  Indented first line\nRecruiter: Sarah # not a comment\n\nAsked about Go.\n"
    j = app.post("/api/jobs", {"company": "Société Générale", "title": "Backend Engineer", "status": "applied",
                               "notes": notes, "score": 4, "followup_date": "2026-09-12",
                               "url": "https://example.com/jobs/1"})
    files = list(tracker.glob("*.yaml"))
    check("an application is one file in tracker/", len(files) == 1, files)
    f = files[0]
    check("named after the company and the role", f.name.startswith("societe-generale-backend-engineer-"), f.name)
    text = f.read_text(encoding="utf-8")
    check("the company comes first", text.startswith("company: Société Générale\n"), text[:40])
    check("notes are a block, not one quoted line", "notes: |" in text)
    check("empty fields are left out", "salary_offered" not in text and "letter_path" not in text)
    back = app.job(j["id"])
    check("it reads back as it was written", back["notes"] == notes and back["score"] == 4
          and back["followup_date"] == "2026-09-12" and back["company"] == "Société Générale", back)
    check("every field is there, empty ones as None", "salary_offered" in back and back["salary_offered"] is None)
    tick()
    app.post("/api/jobs/update", {"id": j["id"], "letter_path": "", "salary_offered": None, "score": 4})
    check("writing back nothing changes nothing", app.job(j["id"])["updated_at"] == back["updated_at"])

    pulse = app.get("/api/pulse")
    tick()
    f.write_text(text.replace("status: applied", "status: interviewing")
                 .replace("followup_date: '2026-09-12'", "followup_date: 2026-09-20"), encoding="utf-8")
    after = app.job(j["id"])
    check("an edit made in another editor shows up", after["status"] == "interviewing", after["status"])
    check("an unquoted date reads as the same text", after["followup_date"] == "2026-09-20", after["followup_date"])
    check("and the open app is told", app.get("/api/pulse") != pulse)

    (tracker / "by-hand.yaml").write_text("company: Acme\ntitle: SRE\nstatus: applied\n", encoding="utf-8")
    (tracker / "broken.yaml").write_text("company: [unclosed\n", encoding="utf-8")
    rows = app.jobs()
    hand = next((r for r in rows if r["company"] == "Acme"), None)
    check("a file written by hand is an application", hand is not None and hand["created_at"])
    check("a broken file is skipped, not fatal", len(rows) == 2, len(rows))
    app.post("/api/jobs/update", {"id": hand["id"], "status": "interviewing"})
    check("saving one written by hand keeps its file and gives it an id",
          f"id: {hand['id']}" in (tracker / "by-hand.yaml").read_text(encoding="utf-8"))
    with app.mcp() as ai:
        held = f.read_text(encoding="utf-8")
        r = ai.call("write_cv", path=f"tracker/{f.name}", content="cv: {name: A}")
        check("an AI client cannot write one with the CV tools",
              r.get("isError") and f.read_text(encoding="utf-8") == held, r)


def an_index(root: Path) -> None:
    print("The index")
    with App(root=root) as app:
        seen = [(j["id"], j["status"], j["updated_at"]) for j in app.jobs()]
        index = app.data / "index"
        check("is kept outside the workspace", index.is_dir(), sorted(p.name for p in app.data.iterdir()))
    shutil.rmtree(index)
    with App(root=root) as app:
        check("is only a copy: delete it and nothing is lost",
              seen and [(j["id"], j["status"], j["updated_at"]) for j in app.jobs()] == seen)


def sync_conflict(app: App) -> None:
    print("A sync client's conflicted copy")
    j = app.post("/api/jobs", {"company": "Initrode", "title": "SRE", "status": "applied"})
    f = next((app.ws / "tracker").glob("initrode-*.yaml"))
    copy = f.with_name(f.stem + " (Max's conflicted copy 2026-10-04).yaml")
    shutil.copy(f, copy)
    tick()
    app.post("/api/jobs/update", {"id": j["id"], "status": "interviewing"})
    rows = [r for r in app.jobs() if r["company"] == "Initrode"]
    check("shows once", len(rows) == 1, len(rows))
    check("as the newer of the two", rows[0]["status"] == "interviewing", rows[0]["status"])
    check("and the other file is left where it is", copy.is_file() and f.is_file())


def two_writers(app: App) -> None:
    print("The app and an AI client writing at once")
    n = 15
    j = app.post("/api/jobs", {"company": "Hooli", "title": "SRE", "status": "applied"})
    with app.mcp() as ai, ThreadPoolExecutor(2) as pool:
        def theirs() -> None:
            for i in range(n):
                ai.call("set_job_status", job_id=j["id"], append_note=f"ai {i}", confirmed=True,
                        status="interviewing" if i % 2 else "applied")
        done = pool.submit(theirs)
        for i in range(n):
            app.post("/api/jobs/update", {"id": j["id"], "append_note": f"app {i}"})
        done.result()
    lines = (app.job(j["id"])["notes"] or "").splitlines()
    check("every note from both is kept", len(lines) == 2 * n, f"{len(lines)} of {2 * n}")
    left = [p.name for p in (app.ws / "tracker").iterdir() if p.name.startswith(".")]
    check("no temporary files left behind", not left, left)


def migration(root: Path) -> None:
    print("Moving out of applications.db")
    ws = root / "one" / "ws"
    ws.mkdir(parents=True)
    old_db(ws, [old_row("a", "Acme", "interviewing", "2026-09-10T10:00:00", notes="Line one\nLine two",
                        people=json.dumps([{"id": "p1", "name": "Sarah", "role": "", "email": "s@acme.example",
                                            "link": "", "last": ""}])),
                old_row("b", "Globex", "applied", "2026-08-01T09:00:00", contact_email="hr@globex.example")],
           trash=[{"id": "c" * 32, "title": "PM", "company": "Initech", "status": "applied",
                   "status_history": "[]", "created_at": "2026-07-01T09:00:00",
                   "updated_at": "2026-07-01T09:00:00", "deleted_at": time.strftime("%Y-%m-%dT%H:%M:%S")}])
    ws2 = root / "two" / "ws"
    with App(root=root / "one") as app:
        rows = by_id(app)
        check("every application comes across", set(rows) == {"a" * 32, "b" * 32}, list(rows))
        a = rows.get("a" * 32, {})
        check("with its history, people and notes", len(a.get("status_history") or []) == 2
              and a["people"][0]["name"] == "Sarah" and a["notes"] == "Line one\nLine two", a)
        check("an old single contact still reads as a person",
              rows.get("b" * 32, {}).get("people", [{}])[0].get("email") == "hr@globex.example")
        trash = [t["id"] for t in app.get("/api/jobs/trash")["trash"]]
        check("the trash comes across", trash == ["c" * 32], trash)
        check("the database goes to .trash",
              not (ws / "applications.db").exists() and any((ws / ".trash").glob("*-applications.db")))
        check("and its journal files with it",
              not (ws / "applications.db-wal").exists() and not (ws / "applications.db-shm").exists())
        # This computer moves Acme on to an offer and deletes Globex...
        app.post("/api/jobs/update", {"id": "a" * 32, "status": "offer"})
        app.post("/api/jobs/delete", {"id": "b" * 32})

    print("A second computer that still has the database")
    shutil.copytree(ws, ws2)
    # ...then the other one, not yet synced, opens with its old database.
    old_db(ws2, [old_row("a", "Acme", "interviewing", "2026-09-10T10:00:00"),
                 old_row("b", "Globex", "applied", "2026-08-01T09:00:00"),
                 old_row("d", "Hooli", "applied", "2026-09-01T09:00:00")])
    with App(root=root / "two") as app:
        rows = by_id(app)
    check("a newer status is not put back to the old one", rows.get("a" * 32, {}).get("status") == "offer", rows)
    check("a deleted application does not come back", "b" * 32 not in rows)
    check("one only the database had comes across", "d" * 32 in rows)


def old_backup(app: App) -> None:
    print("Restoring a backup from before")
    scratch = app.root / "scratch"
    scratch.mkdir()
    old_db(scratch, [old_row("e", "Umbrella", "applied", "2026-09-01T09:00:00")])
    con = sqlite3.connect(scratch / "applications.db")
    con.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    con.close()
    app.post("/api/backups/new")
    made = app.get("/api/backups")["backups"][0]["name"]
    name = "20260101-000000000-daily.zip"
    with zipfile.ZipFile(next(app.data.rglob(made)).with_name(name), "w") as z:
        z.write(scratch / "applications.db", "applications.db")
    since = app.post("/api/jobs", {"company": "Wayne", "title": "CTO"})
    # Umbrella was moved on since the backup, in a file of its own.
    (app.ws / "tracker" / "umbrella-engineer-eeeeeeee.yaml").write_text(
        f"company: Umbrella\ntitle: Engineer\nstatus: rejected\nid: {'e' * 32}\n"
        "updated_at: '2026-09-20T09:00:00'\n", encoding="utf-8")
    before = by_id(app).get("e" * 32, {}).get("status")
    r = app.ask("POST", "/api/backups/restore", {"name": name})
    rows = by_id(app)
    check("the backup's applications are what it had", before == "rejected"
          and rows.get("e" * 32, {}).get("status") == "applied", f"{before} {r.text[:200]}")
    check("and one made since is left alone", since["id"] in rows)


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        with App(root=root / "app") as app:
            file_format(app)
            sync_conflict(app)
            two_writers(app)
            old_backup(app)
        an_index(root / "app")
        migration(root)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
