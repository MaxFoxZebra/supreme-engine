"""People on an application: kept clean, mirrored for mail matching, and
added by an AI client without duplicates.

    python checks/peopletest.py
"""

from __future__ import annotations

from app import App, Checks

check = Checks("people")


def main() -> int:
    with App() as app:
        ws = app.sample()
        monzo = next(j for j in app.jobs() if j["company"] == "Monzo" and len(j.get("people") or []) == 2)
        check("their first email is the contact the mail matching reads",
              monzo["contact_email"] == monzo["people"][0]["email"], monzo["people"])

        j = next(x for x in app.jobs() if not x.get("people") and not x.get("contact_email"))
        got = app.post("/api/jobs/update", {"id": j["id"], "people": [
            {"name": "  Camille Laurent ", "role": "Recruiter", "email": "camille@acme.example",
             "link": "acme.example/c"}, {"name": "", "email": ""}, {"junk": 1}]})
        ps = got["people"]
        check("names are trimmed, the empty are dropped", len(ps) == 1 and ps[0]["name"] == "Camille Laurent", ps)
        check("a bare link becomes a web link", ps[0]["link"] == "https://acme.example/c", ps[0]["link"])
        check("each gets an id", bool(ps[0]["id"]))
        check("and the contact email follows", got["contact_email"] == "camille@acme.example")
        why = app.refused("/api/jobs/update", {"id": j["id"], "people": [{"name": "X", "email": "not an email"}]})
        check("a broken email is refused", "not an email address" in why, why)

        with app.mcp(ws=ws) as ai:
            ai.call("update_job_tracking", job_id=j["id"],
                    person={"email": "CAMILLE@acme.example", "role": "Hiring manager"})
        after = app.job(j["id"])["people"]
        check("an AI client completes the same person by email, not a second one",
              len(after) == 1 and after[0]["role"] == "Hiring manager" and after[0]["name"] == "Camille Laurent",
              after)

        legacy = next(x for x in app.jobs() if not x.get("people"))
        app.post("/api/jobs/update", {"id": legacy["id"], "contact_email": "old@firm.example"})
        back = app.job(legacy["id"])["people"]
        check("an old single contact shows as a person",
              len(back) == 1 and back[0]["email"] == "old@firm.example", back)

        about = app.get("/api/jobs/draft", id=monzo["id"])
        check("a draft knows whose name to sign", about["you"] == "Alex Moreau", about)
        check("and when you applied and met", bool(about["applied"]) and bool(about["interviewed"]), about)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
