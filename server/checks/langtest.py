"""Translate a CV the way the app and an AI client do, and check every step.

    python checks/langtest.py

Writes a CV, adds French to it, changes the English one and checks the French
one says what it is missing, changes the design and checks both print alike,
and renders the French one through RenderCV, since a translation RenderCV
refuses is worth nothing.
"""

from __future__ import annotations

from app import SERVER, App, Checks

import sys

sys.path.insert(0, str(SERVER))
import cjkfonts  # noqa: E402
import re  # noqa: E402

check = Checks("language")
EN, FR = "profile/my-cv.yaml", "profile/my-cv.fr.yaml"

CV = """cv:
  name: Alex Moreau
  headline: Staff Engineer
  email: alex@example.com
  sections:
    summary:
      - I build infrastructure other engineers do not have to think about.
    experience:
      - company: Northwind
        position: Staff Engineer
        start_date: 2021-01
        end_date: present
        highlights:
          - Led the migration of 140 services to Kubernetes.
    Side quests:
      - label: Chess
        details: Club champion
design:
  theme: engineeringclassic
"""


def translating(app: App) -> None:
    (app.ws / EN).write_text(CV, encoding="utf-8")
    text = lambda: (app.ws / FR).read_text(encoding="utf-8")
    opened = lambda: app.get("/api/doc", path=FR)
    add = lambda path, lang: app.post("/api/language/add", {"path": path, "language": lang})

    print("Adding French")
    r = add(EN, "fr")
    check("written beside the source as my-cv.fr.yaml", r["path"] == FR)
    check("the locale says French", re.search(r"^locale:\n(?:  .*\n)*?  language: french$", text(), re.M))
    check("an ongoing date reads aujourd'hui", "present: aujourd'hui" in text())
    check("known section titles are translated", r["sections_titled"] ==
          {"summary": "Résumé", "experience": "Expérience professionnelle"}, r["sections_titled"])
    check("an unknown one is left for the translator", r["sections_to_title"] == ["Side quests"])
    check("contact details and dates are untouched", "alex@example.com" in text() and "2021-01" in text())
    d = next(d for d in app.get("/api/state")["documents"] if d["path"] == FR)
    check("the document list knows its language and source", d["lang"] == "fr" and d["translation_of"] == EN, d)
    check("a second French version is refused", not add(EN, "fr")["ok"])
    check("translating the translation translates the source", add(FR, "de")["of"] == EN)
    check("the family is English, French and German",
          sorted(m["lang"] for m in opened()["family"]["members"]) == ["de", "en", "fr"])

    print("Keeping it in step")
    check("nothing is missing yet", opened()["drift"]["changes"] == [])
    change = lambda path, value: app.post("/api/save", {"path": EN, "patches": [{"path": path, "value": value}]})
    change(["cv", "sections", "experience", 0, "highlights", 0],
           "Led the migration of 140 services to Kubernetes with no downtime.")
    d = opened()["drift"]["changes"]
    check("the English change is listed", len(d) == 1, d)
    check("at the French path", d and d[0]["key"] == "cv.sections.Expérience professionnelle.0.highlights.0", d)
    app.post("/api/language/done", {"path": FR})
    check("marking it current clears the list", opened()["drift"]["changes"] == [])

    print("One design")
    change(["design", "theme"], "sb2nov")
    check("a theme change on the source reaches the translation", "theme: sb2nov" in text())
    check("and leaves its locale alone", re.search(r"^locale:\n(?:  .*\n)*?  language: french$", text(), re.M))

    print("Rendering")
    out = app.post("/api/render", {"path": FR})
    check("RenderCV renders the French CV", out.get("ok"), (out.get("log") or "")[-300:])

    print("Postings")
    job = lambda text: app.post("/api/jobs", {"company": "Acme", "title": "x", "description": text}).get("language")
    check("a French posting reads as French", job(
        "Nous recherchons un ingénieur plateforme pour rejoindre notre équipe à Paris. Vous serez "
        "responsable de la fiabilité des services et de la chaîne de déploiement.") == "fr")
    check("an English one as English", job(
        "We are looking for a platform engineer to join our team in London. You will own the "
        "reliability of our services and the deployment pipeline.") == "en")
    check("a list of tools is left alone", not job("Kubernetes Terraform AWS"))


def fonts() -> None:
    print("Fonts a CV's text calls for")
    for text, want in (("Alex Moreau", []), ("김민준", ["ko"]), ("山田 太郎、エンジニア", ["ja"]),
                       ("王伟 工程师", ["zh"]), ("Moreau 김 王", ["ko", "zh"])):
        check(f"{text}: {want or 'none'}", cjkfonts.needed(text) == want, cjkfonts.needed(text))
    check("every cut it can fetch has its hashes",
          all(n in cjkfonts.SHA256 for c in cjkfonts.CUTS for n in cjkfonts._files(c)))


def main() -> int:
    with App() as app:
        translating(app)
    fonts()
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
