"""Interview rounds: stored, checked, and kept in step with the one
interview time the calendar, the reminders and an AI client read.

    python checks/roundstest.py
"""

from __future__ import annotations

from app import App, Checks

check = Checks("rounds")


def main() -> int:
    with App() as app:
        j = app.post("/api/jobs", {"company": "Acme", "title": "SRE", "status": "applied"})
        check("a new application has no rounds", j["rounds"] == [])
        update = lambda **what: app.post("/api/jobs/update", {"id": j["id"], **what})

        now = update(interview_at="2026-10-01T10:00:00", interview_tz="Europe/London")
        check("an interview time alone reads as one round",
              len(now["rounds"]) == 1 and now["rounds"][0]["at"] == "2026-10-01T10:00", now["rounds"])

        now = update(rounds=[{"kind": "Recruiter screen", "at": "2026-09-20T15:00", "outcome": "passed"},
                             {"kind": "Technical", "at": "2026-10-01T10:00", "tz": "Europe/London", "with": "Tom"},
                             {"kind": "Team fit"}])
        check("three rounds are kept in order", [r["kind"] for r in now["rounds"]] ==
              ["Recruiter screen", "Technical", "Team fit"])
        check("each has an id", all(r["id"] for r in now["rounds"]))
        when = lambda: (now["interview_at"], now["interview_tz"])
        check("the interview time is the next undecided round",
              when() == ("2026-10-01T10:00:00", "Europe/London"), when())

        rs = now["rounds"]
        rs[1]["outcome"] = "passed"
        rs[2].update(at="2026-10-08T14:00", tz="")
        now = update(rounds=rs)
        check("passing a round moves the interview time on", when() == ("2026-10-08T14:00:00", None), when())

        now = update(interview_at="2026-10-09T09:00:00")
        check("moving the interview time moves that round", now["rounds"][2]["at"] == "2026-10-09T09:00")

        now = update(rounds=[dict(r, outcome="passed") for r in now["rounds"]])
        check("with every round decided, the last one stays the interview time",
              now["interview_at"] == "2026-10-09T09:00:00")
        now = update(interview_at="2026-10-20T11:00:00")
        check("a new interview time after that adds a round",
              len(now["rounds"]) == 4 and now["rounds"][3]["at"] == "2026-10-20T11:00")

        for bad, why in (([{"at": "tomorrow"}], "a date that is not one"),
                         ([{"tz": "Mars/Olympus"}], "a time zone that is not one"),
                         ([{"outcome": "maybe"}], "an outcome not on the list"),
                         ("three rounds", "something that is not a list")):
            check(f"refuses {why}", app.refused("/api/jobs/update", {"id": j["id"], "rounds": bad}))

        csv = app.ask("GET", "/api/jobs/export?format=csv").text
        check("the CSV export lists the rounds", "Recruiter screen 2026-09-20 15:00 (passed)" in csv)

        # "Interview, no outcome" is for a round still waiting for one: once the
        # last has its outcome, the interview time stays on it and needs nothing.
        k = app.post("/api/jobs", {"company": "Initech", "title": "SRE", "status": "interviewing"})
        gone = {"kind": "Screen", "at": "2020-03-02T10:00"}
        waiting = lambda: [a["id"] for a in app.get("/api/alerts")["interview_passed"]]
        app.post("/api/jobs/update", {"id": k["id"], "rounds": [gone]})
        check("an interview gone by with no outcome asks for one", k["id"] in waiting())
        app.post("/api/jobs/update", {"id": k["id"], "rounds": [{**gone, "outcome": "passed"}]})
        check("and stops asking once it has one", k["id"] not in waiting())
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
