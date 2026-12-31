"""The match: how well the base CV fits a posting, scored by an AI client.

    python checks/matchtest.py

The rules (every criterion rated, the score worked out here, the bands) are
the core's own tests. Here: stored on an application and read back, out of
date once the base CV or the posting moves on; then a job a scan found, scored
before it is an application and carried onto it.
"""

from __future__ import annotations

import csv
import io
import json
import re

from app import App, Checks, Mcp

check = Checks("match")

KEYS = ("requirements", "experience", "skills", "domain", "practical")
POSTING = ("## What you will do\n\n- Run our Kubernetes clusters across two regions\n"
           "- Own on-call for the payment systems\n")


def rated(*ratings) -> list[dict]:
    return [{"key": k, "rating": r, "why": f"{k} because"} for k, r in zip(KEYS, ratings)]


def main() -> int:
    with App() as app, app.mcp() as ai:
        on_an_application(app, ai)
        from_a_scan(app, ai)
    return check.done()


def on_an_application(app: App, ai: Mcp) -> None:
    print("On an application")
    tools = ai.tools()
    check("score_job is listed, and is not read-only", "score_job" in tools
          and not (tools["score_job"].get("annotations") or {}).get("readOnlyHint"))
    bare = app.post("/api/jobs", {"company": "Initech", "title": "SRE"})

    def score(id: str, *ratings, **said) -> dict:
        r = ai.call("score_job", job_id=id, criteria=rated(*ratings), **{"summary": "Close", **said})
        text = r["content"][0]["text"]
        return {"refused": text} if r.get("isError") else json.loads(text)

    m = score(bare["id"], 4, 4, 4, 4, 4)
    check("a posting is needed to score against", "posting" in m.get("refused", ""), m)
    made = json.loads(ai.text("add_job", company="Acme", title="SRE", description=POSTING, confirmed_new=True))
    check("add_job says to score it next", "score_job" in made.get("next", ""), made.get("next"))
    listed = lambda: next(j for j in ai.call("list_jobs")["structuredContent"]["result"] if j["id"] == made["id"])
    check("list_jobs shows it has no match yet", listed().get("match") is None, listed())
    m = score(made["id"], 4, 4, 4, 4, 5, strengths=["Kubernetes"], gaps=["Payments"])
    check("score_job scores it out of 10 and names the band", m.get("score") == 9.1 and m["band"] == "top", m)
    check("and list_jobs shows the score, current", listed().get("match") == {"score": 9.1, "stale": False},
          listed().get("match"))
    row = json.loads(ai.text("read_job", job_id=made["id"]))
    check("read_job has the reasons", row["match"]["gaps"] == ["Payments"] and row["match"]["stale"] == [])
    check("half a rating is refused", "refused" in score(made["id"], 4, 4))
    check("and one that is not from 0 to 5", "refused" in score(made["id"], 4, 4, 4, 4, 6))

    match = lambda: app.job(made["id"])["match"]
    check("the app has who scored it and against which CV", match()["by"] == "claude"
          and match()["cv"] == "profile/my-cv.yaml" and match()["stale"] == [], match())
    text = next((app.ws / "tracker").glob("acme-*.yaml")).read_text(encoding="utf-8")
    check("it is in the application's own file", "match:" in text and "requirements" in text)
    cv = app.ws / "profile" / "my-cv.yaml"
    cv.write_text(cv.read_text(encoding="utf-8") + "\n# edited\n", encoding="utf-8")
    check("out of date once the base CV is edited", match()["stale"] == ["cv"], match())
    app.post("/api/jobs/update", {"id": made["id"], "description": POSTING + "- And on weekends\n"})
    check("and once the posting changes", match()["stale"] == ["cv", "posting"], match())
    m = score(made["id"], 3, 3, 3, 3, 3)
    check("scoring again replaces it, current again", m["score"] == 7.2 and match()["stale"] == [], m)
    out = list(csv.DictReader(io.StringIO(app.ask("GET", "/api/jobs/export?format=csv").text)))
    scores = {r["company"]: r["match"] for r in out}
    check("the export carries the score", scores == {"Acme": "7.2", "Initech": ""}, scores)
    app.post("/api/jobs/update", {"id": made["id"], "match": None})
    check("and it can be cleared", match() is None)


def from_a_scan(app: App, ai: Mcp) -> None:
    print("From a scan")
    said = ai.text("record_job_scan", scan="Morning search", jobs=[
        {"company": "Hooli", "role": "Platform Engineer", "link": "http://127.0.0.1:9/hooli",
         "description": POSTING, "match": {"criteria": rated(5, 5, 4, 4, 4), "summary": "Close",
                                           "strengths": ["Kubernetes"], "gaps": ["Payments"]}},
        {"company": "Globex", "role": "TAM", "link": "http://127.0.0.1:9/globex"}])
    check("a scored job comes back with its score and the key to add it by",
          re.search(r"Hooli, Platform Engineer: 9\.6 \(key [^)]+\)", said) and "Globex, TAM:" not in said, said)
    st = {x["company"]: x for x in app.get("/api/scans")["new"]}
    check("its card shows the match, and not as a column",
          st["Hooli"]["match"]["score"] == 9.6 and "Score" not in st["Hooli"]["details"]
          and "match" not in st["Globex"], st["Hooli"])
    added = app.post("/api/scans/add", {"key": st["Hooli"]["key"]})["job"]
    m = app.job(added["id"])["match"] or {}
    check("a yes carries the match onto the application",
          m.get("score") == 9.6 and m["by"] == "claude" and m["stale"] == [] and m["gaps"] == ["Payments"], m)
    r = ai.call("record_job_scan", jobs=[{"company": "Bad", "role": "X", "link": "http://127.0.0.1:9/bad",
                                          "match": {"criteria": rated(9, 9, 9, 9, 9)}}])
    check("a match that does not add up is refused", bool(r.get("isError")), r)


if __name__ == "__main__":
    raise SystemExit(main())
