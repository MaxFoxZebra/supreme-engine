"""Backups: a consistent zip of what cannot be made again, and a way back.

    python checks/backuptest.py
"""

from __future__ import annotations

import zipfile

from app import App, Checks

check = Checks("backup")
KEEP = 14


def main() -> int:
    with App() as app:
        listing = lambda: app.get("/api/backups")["backups"]
        app.post("/api/jobs", {"company": "Acme", "title": "Engineer"})
        cache = app.ws / "assets" / "render-cache" / "page.png"
        cache.parent.mkdir(parents=True, exist_ok=True)
        cache.write_bytes(b"x" * 100)
        app.post("/api/backups/new")
        b = listing()[0]["name"]
        names = zipfile.ZipFile(next(app.data.rglob(b))).namelist()
        check("the applications are in it", any(n.startswith("tracker/") for n in names), names)
        check("the CVs are in it", any(n.startswith("profile/") for n in names))
        check("rendered pages are not", not any(n.startswith("assets/render-cache") for n in names))

        cv = next((app.ws / "profile").glob("*.yaml"))
        original = cv.read_text(encoding="utf-8")
        cv.write_text("broken: [", encoding="utf-8")
        app.post("/api/jobs/delete", {"id": app.jobs()[0]["id"]})
        restore = lambda name: app.ask("POST", "/api/backups/restore", {"name": name})
        r = restore(b)
        check("restoring brings the CV back", r.status == 200 and cv.read_text(encoding="utf-8") == original, r.text)
        check("and the applications", len(app.jobs()) == 1)
        check("what was there is backed up first", any("before-restore" in x["name"] for x in listing()), listing())

        for _ in range(KEEP + 3):
            app.post("/api/backups/new")
        check(f"only the last {KEEP} are kept", len(listing()) == KEEP, len(listing()))
        oldest = listing()[-1]["name"]
        restore(oldest)
        check("restoring the oldest does not clear it away first", oldest in [x["name"] for x in listing()])
        check("a name outside the backups is refused", restore("../../etc/passwd").status == 404)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
