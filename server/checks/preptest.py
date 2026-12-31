"""Interview prep: made here from the posting and the CV, saved with your
notes, and rewritten by an AI client without losing them.

    python checks/preptest.py
"""

from __future__ import annotations

from app import App, Checks

check = Checks("prep")

POSTING = """## What you will do

- Run and improve our Kubernetes clusters across two regions
- Own on-call for payment systems
- Improve incident response and SLOs
"""
CV = """cv:
  name: Alex Moreau
  sections:
    experience:
      - company: Northwind
        position: Engineer
        highlights:
          - Moved 140 services from VMs to Kubernetes with no downtime
          - Led the incident review practice; pages per week fell from 14 to 3
    skills:
      - label: Infrastructure
        details: Kubernetes, Terraform, Go
"""


def main() -> int:
    with App() as app:
        (app.ws / "profile" / "sent.yaml").write_text(CV, encoding="utf-8")
        job = app.post("/api/jobs", {"company": "Acme", "title": "SRE", "status": "interviewing",
                                     "language": "en", "description": POSTING})
        app.post("/api/jobs/update", {"id": job["id"], "cv_path": "profile/sent.yaml",
                                      "rounds": [{"kind": "System design"}]})
        prep = lambda id: app.get("/api/jobs/prep", id=id)
        p = prep(job["id"])
        check("three posting questions", sum(q["src"] == "posting" for q in p["questions"]) == 3, p["questions"])
        check("CV claims with numbers become questions",
              any(q["src"] == "cv" and "140" in q["q"] for q in p["questions"]), p["questions"])
        check("round questions for the kind", any("ten times" in q["q"] for q in p["questions"]))
        proof = {s["req"]: s["proof"] for s in p["stories"]}
        check("Kubernetes is backed by the CV",
              "Kubernetes" in proof["Run and improve our Kubernetes clusters across two regions"], proof)
        check("payment on-call has no proof", proof["Own on-call for payment systems"] == "", proof)
        check("asks, two kept", len(p["asks"]) == 3 and sum(a["keep"] for a in p["asks"]) == 2)
        fr = app.post("/api/jobs", {"company": "Acme", "title": "SRE", "language": "fr", "description": POSTING})
        check("French questions", prep(fr["id"])["questions"][0]["q"].startswith("Le poste demande"))

        # An AI client's questions keep the user's notes on the same question.
        first = p["questions"][0]
        first.update(note="my story", state="got")
        p["questions"].append({"id": "x", "q": "My own question", "src": "you", "why": "", "cv": "", "note": "",
                               "state": ""})
        app.post("/api/jobs/prep", {"id": job["id"], "prep": p})
        with app.mcp() as ai:
            ai.call("save_interview_prep", job_id=job["id"], questions=[
                {"q": first["q"], "src": "posting"}, {"q": "Something new", "src": "round"}], asks=[])
        qs = {q["q"]: q for q in prep(job["id"])["questions"]}
        check("note kept on a question asked again", qs[first["q"]]["note"] == "my story", qs)
        check("rehearsal mark kept", qs[first["q"]]["state"] == "got")
        check("own question kept", "My own question" in qs)
        check("new question added", "Something new" in qs)

        app.post("/api/jobs/prep", {"id": job["id"], "prep": {"questions": [{"q": "", "src": "bad"}], "asks": "no"}})
        kept = app.job(job["id"])["prep"]
        check("junk is cleaned", kept["questions"] == [] and kept["asks"] == [], kept)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
