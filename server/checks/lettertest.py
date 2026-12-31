"""Cover letters, end to end, in a throwaway workspace.

    python checks/lettertest.py

Converts a letter written the old way (as a RenderCV document), writes a new
one for an application, renders both through Typst, and exports each as PDF,
Word and plain text. Text a person would plausibly type -- a C# job, a $ sign,
an email address, an underscore -- has to reach the page as typed, because
every one of those is markup to Typst.
"""

from __future__ import annotations

import datetime as dt
import io
import sys
import tempfile
import zipfile
from pathlib import Path

import pypdf

from app import SERVER, App, Checks

sys.path.insert(0, str(SERVER))
import letters  # noqa: E402

check = Checks("letter")

CV = """cv:
  name: Alex Moreau
  headline: Staff Engineer
  location: Lyon, France
  email: alex@example.com
  social_networks:
    - network: LinkedIn
      username: alex-moreau
  sections:
    summary:
      - I build infrastructure.
design:
  theme: classic
  page:
    size: a4
"""

LEGACY = """cv:
  name: Alex Moreau
  sections:
    Re Platform Engineer at Northwind:
      - Dear Hiring Team,
      - I would like to apply.
      - Kind regards,
      - Alex Moreau
"""

MARKDOWN = (
    "# Why Northwind\n\nDear team,\\\nwith **bold**, *it*, ~~old~~, `code`, [a link](https://x.io), "
    "C# and 5 * 3.\n\n## What I bring\n- one\n   - nested **two**\n\n1. first\n2. second\n\n"
    "> A quote\n\n---\n\n| Skill | Years |\n|:--|--:|\n| Go | 6 |\n\n```\nmake deploy\n```\n\nKind regards,")


class Letter:
    """One letter, as the app has it."""

    def __init__(self, app: App, rel: str):
        self.app, self.rel, self.file = app, rel, app.ws / rel

    def read(self) -> tuple[dict, str]:
        return letters.parse(self.file.read_text(encoding="utf-8"))

    def opened(self) -> dict:
        return self.app.get("/api/doc", path=self.rel)

    def head(self) -> dict:
        return self.opened()["head"]

    def save(self, **changes) -> None:
        self.app.post("/api/save", {"path": self.rel, **changes})

    def render(self) -> dict:
        return self.app.post("/api/render", {"path": self.rel})

    def printed(self) -> str:
        """The words on its pages."""
        r = self.render()
        check("Typst lays it out", r.get("ok"), r.get("error"))
        return words(self.app.ws / r["pdf"])

    def export(self, fmt: str):
        return self.app.ask("GET", f"/api/letter/export?path={self.rel}&format={fmt}")

    def text(self) -> str:
        return self.export("txt").text

    def word(self) -> str:
        z = zipfile.ZipFile(io.BytesIO(self.export("docx").body))
        return z.read("word/document.xml").decode("utf-8")


def words(pdf: Path) -> str:
    return "\n".join(p.extract_text() for p in pypdf.PdfReader(pdf).pages)


def from_before(app: App) -> Letter:
    print("A letter from before")
    app.get("/api/state")      # opening the page does it
    old = Letter(app, "letters/old.md")
    meta, body = old.read()
    check("converted to Markdown, the old file kept beside it", (app.ws / "letters" / "old.yaml.bak").exists())
    check("the section title became the subject", meta.get("subject") == "Platform Engineer at Northwind", meta)
    check("the name line went, the rest is the body",
          body == "Dear Hiring Team,\n\nI would like to apply.\n\nKind regards,", repr(body))
    check("it looks like the base CV", meta.get("looks_like") == "profile/my-cv.yaml", meta)
    check("listed as a letter", any(d["path"] == old.rel and d.get("letter")
                                    for d in app.get("/api/state")["documents"]))
    return old


def printing(old: Letter) -> None:
    print("Rendering")
    meta, body = old.read()
    old.file.write_text(letters.dump(meta, body + "\n\n- C# and **Go**, $120k, a_b@example.com #1\n"
                                     "- [a link](https://example.com)"), encoding="utf-8")
    text = old.printed()
    r = old.render()
    check("one page, a PNG of it", r.get("pages") == 1 and len(r.get("pngs") or []) == 1, r)
    for want in ("Alex Moreau", "Staff Engineer", "linkedin.com/in/alex-moreau", "C#", "$120k",
                 "a_b@example.com", "#1", "Platform Engineer at Northwind"):
        check(f"prints {want!r}", want in text)
    check("the markup itself does not print", "**" not in text and "](" not in text)
    r = old.app.ask("GET", f"/api/thumb?path={old.rel}")
    check("the thumbnail finds it", r.status == 200 and r.json.get("png"), r.text[:200])

    print("Exports")
    r = old.export("docx")
    check("a .docx with the letter in it", "I would like to apply." in old.word()
          and ".docx" in r.headers["Content-Disposition"], r.headers["Content-Disposition"])
    check("bold survives into Word", "<w:b/>" in old.word())
    text = old.text()
    check("plain text, markup gone", "Go" in text and "**" not in text and text.startswith("Dear"), text)
    r = old.export("pdf")
    check("the PDF", r.body[:4] == b"%PDF" and r.headers["Content-Type"] == "application/pdf")

    print("Markdown, all of it")
    kinds = [b["t"] for b in letters.parse_md(MARKDOWN)]
    check("every block is read",
          kinds == ["h", "p", "h", "ul", "ol", "quote", "hr", "table", "code", "p"], kinds)
    old.save(body=MARKDOWN)
    text = old.printed()
    for want in ("Why Northwind", "What I bring", "nested two", "first", "A quote", "Skill", "make deploy", "5 * 3"):
        check(f"the page has {want!r}", want in text)
    check("and none of the markup", not any(m in text for m in ("**", "~~", "##", "](", "|:-")))
    check("Word has the table, the struck word and the code",
          all(w in old.word() for w in ("<w:tbl>", "<w:strike/>", "Consolas")))
    text = old.text()
    check("plain text keeps the structure",
          all(w in text for w in ("1. first", "   • nested two", "> A quote", "Skill | Years")), repr(text[:200]))
    old.save(body=body)


def letterhead(app: App, old: Letter) -> None:
    print("A letterhead of its own")
    head = old.head()
    check("from the CV until told otherwise", head["name"] == head["signature"] == "Alex Moreau"
          and head["overridden"] == [], head)
    old.save(meta={"letterhead": {"headline": "Platform Engineer", "contact": "Paris • alex@example.com",
                                  "signature": "Alex M."}})
    head = old.head()
    check("this letter's headline, contact line and signature",
          (head["headline"], head["contact"], head["signature"]) ==
          ("Platform Engineer", ["Paris", "alex@example.com"], "Alex M."), head)
    check("the CV's are still known, to go back to", head["from_cv"]["headline"] == "Staff Engineer"
          and sorted(head["overridden"]) == ["contact", "headline", "signature"], head)
    check("the CV itself is untouched",
          "Staff Engineer" in (app.ws / "profile" / "my-cv.yaml").read_text(encoding="utf-8"))
    check("plain text signs with it", old.text().rstrip().endswith("Alex M."))
    told = lambda text: "Alex M." in text and "Platform Engineer" in text and "Staff Engineer" not in text
    check("so does Word, with the new headline", told(old.word()))
    check("and the page", told(old.printed()))
    # Long enough for each address to meet the end of a line, whichever it is.
    links = [f"linkedin.com/in/{'x' * n}-alex-moreau-example" for n in range(8, 22)]
    old.save(meta={"letterhead": {"contact": " | ".join(links)}})
    text = old.printed()
    check("an address on it is never broken at its hyphens", all(x in text for x in links), text[:600])
    old.save(meta={"letterhead": {"headline": ""}})
    check("an empty headline means none", old.head()["headline"] == "")
    old.save(meta={"letterhead": None})
    head = old.head()
    check("back to the CV's", head["headline"] == "Staff Engineer" and head["overridden"] == []
          and "letterhead" not in old.file.read_text(encoding="utf-8"), head)


def for_an_application(app: App) -> None:
    print("Write one, for an application")
    job = app.post("/api/jobs", {
        "company": "Doctolib", "title": "Ingénieur plateforme", "status": "pending",
        "description": "Nous recherchons un ingénieur plateforme pour rejoindre notre équipe à Paris. Vous "
                       "serez responsable de la fiabilité des services et de la chaîne de déploiement."})
    new = Letter(app, app.post("/api/letter/new", {"job_id": job["id"]})["path"])
    meta, body = new.read()
    check("named after the company", new.rel == "letters/cover-doctolib.md", new.rel)
    check("in the posting's language", meta.get("language") == "fr", meta)
    check("with its subject and greeting", meta.get("subject") == "Candidature au poste d'Ingénieur plateforme"
          and body.startswith("Madame, Monsieur,"), meta)
    check("written from the CV's town", meta.get("place") == "Lyon", meta)
    check("linked to the application", app.job(job["id"]).get("letter_path") == new.rel)
    check("it renders", new.render().get("ok"))
    doc = new.opened()
    check("its writing prompts are known as prompts", len(doc["prompts"]) == 3, doc["prompts"])
    check("and are not counted as words", doc["words"] < 20, doc["words"])
    text = new.text()
    check("nor exported", "Commencez" not in text and text.startswith("Madame"), repr(text[:60]))
    new.save(body=body.replace("Terminez par", "Je terminerai par"))
    check("a prompt written over is the letter's", len(new.opened()["prompts"]) == 2)


def twins(app: App) -> None:
    # Both render to assets/<name>: a letter's render used to delete the
    # CV's pages, and the newest PDF there went out as either.
    print("A CV and a letter of one name")
    cv = "profile/platform-acme.yaml"
    (app.ws / cv).write_text(CV, encoding="utf-8")
    twin = Letter(app, app.post("/api/letter/new", {"name": "platform-acme"})["path"])
    check("they share a name", twin.rel == "letters/platform-acme.md", twin.rel)
    r = app.post("/api/render", {"path": cv})
    pages = [app.ask("GET", png) for png in r["pngs"]]
    check("the CV renders", r.get("ok") and pages and all(p.status == 200 for p in pages), r)
    letter = twin.render()
    check("the letter's render leaves the CV's pages", letter.get("ok") and (app.ws / r["pdf"]).exists()
          and all(app.ask("GET", png).status == 200 for png in r["pngs"]), letter)
    check("and each has its own PDF", r["pdf"] != letter["pdf"]
          and "I build infrastructure." in words(app.ws / r["pdf"])
          and "I build infrastructure." not in words(app.ws / letter["pdf"]), (r["pdf"], letter["pdf"]))


def dates() -> None:
    print("Dates")
    day = dt.date(2026, 9, 23)
    for lang, want in (("en", "Lyon, 23 September 2026"), ("fr", "Lyon, le 23 septembre 2026"),
                       ("de", "Lyon, 23. September 2026"), ("es", "Lyon, 23 de septiembre de 2026")):
        got = letters.date_line({"place": "Lyon", "date": "today", "language": lang}, day)
        check(f"{lang}: {want}", got == want, got)
    check("a date written by hand prints as written",
          letters.date_line({"place": "Lyon", "date": "end of September"}) == "Lyon, end of September")


def main() -> int:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        root = Path(tmp).resolve()
        ws = root / "ws"
        (ws / "profile").mkdir(parents=True)
        (ws / "letters").mkdir()
        (ws / "profile" / "my-cv.yaml").write_text(CV, encoding="utf-8")
        (ws / "letters" / "old.yaml").write_text(LEGACY, encoding="utf-8")
        with App(ws, root) as app:
            old = from_before(app)
            printing(old)
            letterhead(app, old)
            for_an_application(app)
            twins(app)

            print("A file that is not a CV")
            # Empty, comments only, or read while another program was writing it.
            blank = ws / "profile" / "blank.yaml"
            blank.write_text("# nothing yet\n", encoding="utf-8")
            r = app.ask("POST", "/api/save", {"path": "profile/blank.yaml", "patches": [
                {"path": ["cv", "name"], "value": "X"}]})
            check("an edit to it is reported as not made, and the file is left as it was",
                  (r.status != 200 or (not r.json["applied"] and r.json["missed"]))
                  and blank.read_text(encoding="utf-8") == "# nothing yet\n", r.text[:300])

            print("Paths")
            beside = root / "ws backup"
            beside.mkdir()
            (beside / "x.yaml").write_text(CV, encoding="utf-8")
            r = app.ask("GET", "/api/doc?path=../ws%20backup/x.yaml")
            check("a folder beside the workspace whose name starts the same is outside it", r.status == 403, r.text)
    dates()
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
