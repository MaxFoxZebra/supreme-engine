"""Sample data: made in its own folder, full, and the real workspace untouched.

    python checks/sampletest.py
"""

from __future__ import annotations

from pathlib import Path

from app import App, Checks

check = Checks("sample")


def main() -> int:
    with App() as app:
        before = sorted(str(p) for p in app.ws.rglob("*"))
        r = app.post("/api/sample", {"on": True})
        state = app.get("/api/state")
        folder = Path(state["workspace"])
        check("switched to the sample folder", state["sample"] and folder != app.ws, folder)
        check("about sixty applications", r["applications"] >= 60, r)
        jobs = app.get("/api/jobs")["jobs"]
        check("as many as it says", len(jobs) == r["applications"], len(jobs))
        check("every status there is", {j["status"] for j in jobs} >= {
            "pending", "applied", "interviewing", "offer", "rejected", "ghosted"},
            {j["status"] for j in jobs})
        check("Spanish and Portuguese applications", {"es", "pt"} <= {j["language"] for j in jobs})
        base = app.get("/api/doc", path="profile/my-cv.yaml")
        langs = {m["lang"] for m in base["family"]["members"] if not m["source"]}
        check("the base CV in fr, es and pt", langs == {"fr", "es", "pt"}, langs)
        french = app.get("/api/doc", path="profile/my-cv.fr.yaml")
        check("a translation that is a little behind", len(french["drift"]["changes"]) == 1, french["drift"])
        check("and is in French", "Ingénieur" in french["yaml"], french["yaml"][:200])
        check("tailored CVs and letters", r["tailored"] >= 4 and r["letters"] >= 3, r)
        bare = sorted({j["company"] for j in jobs if not j["logo_url"]})
        check("every company has its logo", not bare, bare)
        stale = [j["match"]["stale"] for j in jobs if j.get("match")]
        check("matches, one of them out of date", len(stale) > 10 and len([s for s in stale if s]) == 1, stale)
        alerts = app.get("/api/alerts")["counts"]
        check("something needs attention", alerts["followup_due"] + alerts["interview_soon"] > 0, alerts)
        check("jobs to look through", app.get("/api/scans")["counts"]["new"] == 5)
        letter = next((folder / "letters").glob("*.md"))
        drawn = app.post("/api/render", {"path": f"letters/{letter.name}"})
        check("a letter renders", drawn.get("ok"), drawn)
        cv = app.post("/api/render", {"path": "profile/my-cv.yaml"})
        check("the CV renders", cv.get("ok"), cv)
        again = app.post("/api/sample", {"on": True, "applications": 5})
        jobs = app.get("/api/jobs")["jobs"]
        check("opening it again starts over", len(jobs) == again["applications"] == 7, len(jobs))
        app.post("/api/sample", {"on": False})
        state = app.get("/api/state")
        check("back to the real workspace", not state["sample"] and Path(state["workspace"]) == app.ws, state["workspace"])
        check("which was never written to", sorted(str(p) for p in app.ws.rglob("*")) == before)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
