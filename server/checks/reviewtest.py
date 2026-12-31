"""Reviewing what an AI client changed, end to end, in a throwaway workspace.

    python checks/reviewtest.py

Writes to a letter and a CV with the MCP tools, then keeps and undoes the
changes one unit at a time and all at once. What must hold: the first write's
"before" survives later writes, a kept change stops being shown, an undone one
is back as it was and nothing else moves, undoing everything gives back the
file byte for byte, a letter the model created can be taken back, and a
request made against a document that has since changed is refused. A CV the
model tailored from the base is reviewed against the base as it copied it,
each change kept or put back as the base has it, and undoing all of it leaves
the copy rather than deleting it.
"""

from __future__ import annotations

import json
import os

from app import App, Checks, Mcp

check = Checks("review")

CV = """cv:
  name: Alex Moreau
  headline: Staff Engineer   # the one I use on LinkedIn
  location: Lyon, France
  sections:
    experience:
      - company: Northwind
        position: Platform Engineer
        start_date: 2021-01
        highlights:
          - Moved payments onto Kubernetes
          - Cut deploy time from 40 to 6 minutes
      - company: Globex
        position: Backend Engineer
        start_date: 2018-01
        end_date: 2020-12
design:
  theme: classic
"""
INITECH = """      - company: Initech
        position: SRE
        start_date: 2020-01
"""

LETTER = """---
company: Northwind
subject: Application for Platform Engineer
language: en
---
Dear Hiring Team,

Northwind moved its payments platform onto Kubernetes.

I would like to help.

Kind regards,
"""
JOB = ["cv", "sections", "experience", 0]


class Doc:
    """A document and its review, as the app shows them."""

    def __init__(self, app: App, rel: str):
        self.app, self.rel, self.file = app, rel, app.ws / rel

    @property
    def text(self) -> str:
        return self.file.read_text(encoding="utf-8")

    @text.setter
    def text(self, now: str) -> None:
        self.file.write_text(now, encoding="utf-8")

    def opened(self) -> dict:
        return self.app.get("/api/doc", path=self.rel)

    def review(self) -> dict | None:
        return self.opened()["review"]

    def ids(self) -> list[str]:
        return [u["id"] for u in (self.review() or {}).get("units", [])]

    def units(self) -> dict:
        return {u["id"]: u for u in self.review()["units"]}

    def tags(self) -> list:
        return sorted((k.split(":")[0], u.get("tag")) for k, u in self.units().items())

    def resolve(self, ids: list[str], action: str, sig: str | None = None):
        sig = sig or self.review()["sig"]
        return self.app.ask("POST", "/api/review", {"path": self.rel, "ids": ids, "action": action, "sig": sig})

    def base(self) -> dict:
        return self.app.get("/api/basediff", path=self.rel)


def edits(*pairs) -> list[dict]:
    return [{"path": p, "value": v} for p, v in pairs]


def main() -> int:
    with App() as app, app.mcp() as ai:
        cv, letter = Doc(app, "profile/my-cv.yaml"), Doc(app, "letters/cover-northwind.md")
        cv.text = CV
        letter.text = LETTER
        a_letter(ai, letter)
        a_cv(ai, cv)
        yours_after(app, ai, cv)
        unreadable(app, ai, cv)
        the_form(app)
        a_section(app, ai)
        not_utf8(app, ai, cv)
        made_by_it(app, ai)
        tailored(app, ai, cv)
        base_moved(app, ai, cv)
        print("Only the AI's writes are reviewed")
        app.post("/api/save", {"path": letter.rel, "meta": {"place": "Nantes"}})
        check("a save from the app is not an AI change", letter.review() is None)
    return check.done()


def a_letter(ai: Mcp, doc: Doc) -> None:
    print("A letter")
    check("nothing to review before any AI write", doc.review() is None)
    ai.call("write_letter", path=doc.rel, subject="Platform Engineer, Northwind",
            body="Dear Hiring Team,\n\nNorthwind moved its payments platform onto Kubernetes, and I led that move."
                 "\n\nI would like to help.\n\n- Six-minute deploys\n- On call for three years\n\nKind regards,")
    r = doc.review()
    check("the changes are waiting, by the client that made them",
          r is not None and r["by"] == "claude" and r["writes"] == 1, r)
    check("the subject, an edited paragraph and an added list",
          doc.tags() == [("body", "chg"), ("body", "ins"), ("meta", None)], doc.tags())
    chg = next(u for u in r["units"] if u.get("tag") == "chg")
    check("the edited paragraph carries both versions",
          "I led that move" in chg["after"] and "I led" not in chg["before"])
    check("unchanged paragraphs are not units",
          not any("I would like to help" in str(u.get("after")) for u in r["units"]))

    ai.call("write_letter", path=doc.rel, body=doc.opened()["body"].replace("three years", "four years"))
    check("a second write keeps the first one's before", doc.review()["writes"] == 2 and "meta:subject" in doc.ids(),
          doc.ids())
    doc.resolve(["meta:subject"], "keep")
    check("a kept change stops being shown", "meta:subject" not in doc.ids(), doc.ids())
    check("and the letter still has it", "subject: Platform Engineer, Northwind" in doc.text)

    ins = next(k for k, u in doc.units().items() if u.get("tag") == "ins")
    doc.resolve([ins], "undo")
    check("an undone paragraph is gone", "Six-minute deploys" not in doc.text)
    check("and the rest of what it wrote stays", "I led that move" in doc.text)
    check("the undone unit is no longer shown", ins not in doc.ids(), doc.ids())
    check("a stale request is refused", doc.resolve(["*"], "undo", "stale0000000").status == 409)
    doc.resolve(["*"], "undo")
    check("undo all goes back to the kept text, keeping what was kept",
          "I led that move" not in doc.text and "subject: Platform Engineer, Northwind" in doc.text, doc.text)
    check("and there is nothing left to review", doc.review() is None)


def a_cv(ai: Mcp, doc: Doc) -> None:
    print("A CV")
    ai.call("edit_cv_fields", path=doc.rel, edits=edits(
        (["cv", "headline"], "Principal Engineer"),
        ([*JOB, "highlights", 1], "Cut deploy time from 40 to 6 minutes across 30 services")))
    at = "      - company: Globex\n"
    ai.call("write_cv", path=doc.rel, content=doc.text.replace(at, INITECH + at))
    u = doc.units()
    check("a header field, a changed entry and an added one",
          doc.tags() == [("cv", None), ("ent", "chg"), ("ent", "ins")], doc.tags())
    added = next(k for k, x in u.items() if x.get("tag") == "ins")
    check("the added entry is named as the outline names it", "Initech" in u[added]["where"], u[added]["where"])
    doc.resolve([added], "undo")
    check("an undone entry is gone, the others stay",
          "Initech" not in doc.text and "30 services" in doc.text and "Principal" in doc.text)
    check("comments survive", "# the one I use on LinkedIn" in doc.text)
    doc.resolve(["cv:headline"], "keep")
    check("kept header field is no longer shown", "cv:headline" not in doc.ids(), doc.ids())
    doc.resolve(["*"], "undo")
    check("undo all keeps what was kept and undoes the rest",
          "Principal Engineer" in doc.text and "30 services" not in doc.text, doc.text)
    check("nothing left", doc.review() is None)
    held = doc.text
    ai.call("write_cv", path=doc.rel, content=CV.replace("Lyon", "Paris"))
    check("a whole-file write is waiting", bool(doc.ids()) and "Paris" in doc.text)
    doc.resolve(["*"], "undo")
    check("undo of a whole-file write gives the file back byte for byte", doc.text == held)


def yours_after(app: App, ai: Mcp, doc: Doc) -> None:
    print("Your own edits after the model's")
    held = doc.text
    ai.call("edit_cv_fields", path=doc.rel, edits=edits(
        (["cv", "headline"], "Lead Engineer"), ([*JOB, "highlights", 0], "Moved payments")))
    app.post("/api/save", {"path": doc.rel, "patches": edits(
        (["cv", "location"], "Nantes, France"), ([*JOB, "position"], "SRE"))})
    check("a field you changed in the app is not shown as the model's",
          "cv:location" not in doc.ids() and "cv:headline" in doc.ids(), doc.ids())
    doc.resolve(["*"], "undo")
    check("and Undo all leaves it, taking back only the model's",
          "Nantes, France" in doc.text and "Lead Engineer" not in doc.text and "Moved payments onto" in doc.text,
          doc.text)
    check("in an entry the model changed, yours goes with that entry", "position: Platform Engineer" in doc.text)
    doc.text = held


def unreadable(app: App, ai: Mcp, doc: Doc) -> None:
    print("What cannot be read never replaces what can")
    held = doc.text
    for name, bad in {"broken YAML": "cv:\n  name: 'A\n", "a list": "- a\n", "no cv block": "name: A\n",
                      "nothing": ""}.items():
        r = ai.call("write_cv", path=doc.rel, content=bad)
        said = r["content"][0]["text"]
        check(f"a client's write of {name} is refused, the file untouched",
              r.get("isError") and "the file is as it was" in said and doc.text == held, said[:160])
    if os.name != "nt":
        os.chmod(doc.file, 0o640)
        app.post("/api/save", {"path": doc.rel, "patches": edits((["cv", "name"], "B"))})
        mode = doc.file.stat().st_mode & 0o777
        check("a save keeps the permissions the file had", mode == 0o640 and doc.text != held, oct(mode))
        doc.text = held


def the_form(app: App) -> None:
    print("A date nobody quoted")
    day, note = Doc(app, "profile/dates.yaml"), Doc(app, "letters/dated.md")
    day.text = ("cv:\n  name: A\n  sections:\n    experience:\n      - company: X\n"
                "        start_date: 2020-01-15\n")
    note.text = "---\nsubject: Hi\ndate: 2026-09-12\n---\nHello\n"
    got = day.opened()["data"]["cv"]["sections"]["experience"][0]["start_date"]
    check("a CV opens, its date as text", got == "2020-01-15", got)
    got = note.opened()["meta"]["date"]
    check("and a letter", got == "2026-09-12", got)
    save = lambda patches: app.post("/api/save", {"path": day.rel, "patches": patches})
    save(edits((["cv", "name"], "B")))
    check("an edit leaves its dates bare", "start_date: 2020-01-15\n" in day.text, day.text)

    print("A save from the form, which sends every field")
    mine = ("cv:\n  name: B  # me\n  sections:\n    experience:\n      - company: X\n"
            "        start_date: 2020-01-15\n        summary: >-\n          Two lines\n          of it.\n"
            "        highlights:\n          - 'one'  # best\n          - two\n\n    skills:\n    - Rust\n")
    day.text = mine
    every = edits((["cv", "name"], "B"), ([*JOB, "company"], "X"), ([*JOB, "start_date"], "2020-01-15"),
                  ([*JOB, "summary"], "Two lines of it."), ([*JOB, "highlights"], ["one", "two"]))
    done = save(every)
    check("with nothing changed, the file is as it was", day.text == mine, day.text)
    check("  and no field counts as missed", not done.get("missed"), done)
    every[1]["value"] = "Y"
    save(every)
    check("with one changed, the others are as they were", all(x in day.text for x in (
        "company: Y\n", "start_date: 2020-01-15\n", "# me", "          Two lines\n          of it.\n",
        "'one'  # best\n          - two\n\n")), day.text)
    for f in (day, note):
        f.file.unlink()


def a_section(app: App, ai: Mcp) -> None:
    print("A section taken out, then put back")
    doc = Doc(app, "profile/sections.yaml")
    app.post("/api/new", {"name": "sections"})
    sections = lambda: list(doc.opened()["data"]["cv"]["sections"])
    order, held = sections(), doc.text
    lines = held.splitlines(keepends=True)
    start = next(i for i, ln in enumerate(lines) if ln.startswith(f"    {order[1]}:"))
    end = next(i for i, ln in enumerate(lines) if ln.startswith(f"    {order[2]}:"))
    ai.call("write_cv", path=doc.rel, content="".join(lines[:start] + lines[end:]))
    gone = next((i for i in doc.ids() if i.startswith("sec:")), None)
    check("a section gone is one unit", gone and order[1] not in sections(), doc.ids())
    doc.resolve([gone], "undo")
    check("goes back where it was, not to the end", sections() == order, sections())


def not_utf8(app: App, ai: Mcp, cv: Doc) -> None:
    print("A document that is not UTF-8")
    bad, held = Doc(app, "profile/ansi.yaml"), cv.text
    bad.file.write_bytes(CV.replace("Alex Moreau", "Développeur").encode("cp1252"))
    listed = [d["path"] for d in app.get("/api/state")["documents"]]
    check("the documents are still listed, it among them", cv.rel in listed and bad.rel in listed, listed)
    ai.call("edit_cv_fields", path=cv.rel, edits=edits((["cv", "headline"], "Ops")))
    check("and a model's change to another is still kept to review", "cv:headline" in cv.ids(), cv.ids())
    waiting = json.loads((app.ws / ".cvstudio-review.json").read_text(encoding="utf-8"))
    check("with no change made up for it", "ansi" not in json.dumps(waiting), list(waiting))
    bad.file.unlink()
    cv.resolve(["*"], "undo")
    check("taken back, the file is as it was", cv.text == held)


def made_by_it(app: App, ai: Mcp) -> None:
    print("A letter the model made, renamed, then taken back")
    job = app.post("/api/jobs", {"company": "Globex", "title": "TAM"})
    before = set(app.ws.glob("letters/*.md"))
    said = ai.text("write_letter", job_id=job["id"])
    made = (set(app.ws.glob("letters/*.md")) - before).pop()
    new = Doc(app, made.relative_to(app.ws).as_posix())
    r = new.review()
    check("a new document is one unit", new.ids() == ["created"] and r["created"], said)
    moved = Doc(app, app.post("/api/doc/rename", {"path": new.rel, "name": "taken-back"})["path"])
    check("renaming carries the review", moved.review() is not None)
    out = moved.resolve(["*"], "undo").json
    check("undoing it moves it to the trash", not moved.file.exists() and out.get("deleted"), out)
    check("and forgets it", "taken-back" not in (app.ws / ".cvstudio-review.json").read_text(encoding="utf-8"))


def tailored(app: App, ai: Mcp, cv: Doc) -> None:
    print("A CV the model tailored from the base")
    cv.text = CV
    app.post("/api/base", {"path": cv.rel})
    doc = Doc(app, "profile/northwind.yaml")
    ai.call("create_cv", name="northwind", copy_from=cv.rel)
    r = doc.review()
    check("a copy not changed yet is a new document", doc.ids() == ["created"] and r["base"] is None, r)
    ai.call("edit_cv_fields", path=doc.rel, edits=edits(
        (["cv", "headline"], "Platform Lead"),
        ([*JOB, "highlights", 0], "Moved payments onto Kubernetes in six months")))
    at = doc.text.index("      - company: Globex")
    ai.call("write_cv", path=doc.rel, content=doc.text[:at] + doc.text[doc.text.index("design:"):])
    r = doc.review()
    check("compared with the base it was copied from, not with nothing", r["created"] and r["base"] == cv.rel
          and doc.tags() == [("cv", None), ("ent", "chg"), ("ent", "del")], doc.tags())
    chg = next(u for u in r["units"] if u.get("tag") == "chg")
    check("a reworded bullet carries what the base said",
          chg["before"]["highlights"][0] == "Moved payments onto Kubernetes"
          and chg["after"]["highlights"][0].endswith("in six months"))
    d = doc.base()
    check("the Changes tab gets the same units", [u["id"] for u in d["units"]] == doc.ids() and d["sig"], d)
    doc.resolve([next(k for k, u in doc.units().items() if u.get("tag") == "del")], "undo")
    check("undoing a removed entry puts the base's back", "Globex" in doc.text)
    doc.resolve(["cv:headline"], "keep")
    check("a kept change stops being shown, the rest still are",
          doc.ids() == [chg["id"]] and not doc.review()["created"], doc.ids())
    revert = lambda sig: app.ask("POST", "/api/basediff/revert", {"path": doc.rel, "ids": [chg["id"]], "sig": sig})
    check("a stale revert is refused", revert("stale0000000").status == 409)
    revert(doc.base()["sig"])
    left = [u["id"] for u in doc.base()["units"]]
    check("reverting to the base puts its bullet back, and keeps the rest",
          "in six months" not in doc.text and "Platform Lead" in doc.text and left == ["cv:headline"], left)
    check("and the comments survive", "# the one I use on LinkedIn" in doc.text)
    check("nothing of the model's is left to review", doc.review() is None)

    other = Doc(app, "profile/globex.yaml")
    ai.call("create_cv", name="globex", copy_from=cv.rel)
    ai.call("edit_cv_fields", path=other.rel, edits=edits((["cv", "location"], "Paris, France")))
    out = other.resolve(["*"], "undo").json
    check("undoing all of a tailored copy puts the base back and keeps the copy",
          not out.get("deleted") and other.text == cv.text, out)
    check("which is then a new document to keep or delete", other.ids() == ["created"])


def base_moved(app: App, ai: Mcp, cv: Doc) -> None:
    print("The base edited after the model copied it")
    doc, held = Doc(app, "profile/initech.yaml"), cv.text
    ai.call("create_cv", name="initech", copy_from=cv.rel)
    ai.call("edit_cv_fields", path=doc.rel, edits=edits((["cv", "headline"], "SRE Lead")))
    cv.text = held.replace("Lyon, France", "Lyon")
    check("the model's changes are against the base as it copied it",
          doc.ids() == ["cv:headline"] and doc.review()["base"] == cv.rel, doc.ids())
    now = sorted(u["id"] for u in doc.base()["units"])
    check("while the Changes tab also shows what the base changed since", now == ["cv:headline", "cv:location"], now)
    cv.text = held


if __name__ == "__main__":
    raise SystemExit(main())
