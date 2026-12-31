"""Search: what is inside the documents, found the way you would type it.

    python checks/searchtest.py
"""

from __future__ import annotations

from app import App, Checks

check = Checks("search")


def main() -> int:
    with App() as app:
        app.sample()
        search = lambda q: app.get("/api/search", q=q)["documents"]
        hits = search("kubernetes")
        check("words inside a CV are found", len(hits) > 0)
        check("with the line they are on", all("kubernetes" in h["line"].lower() for h in hits), hits[:1])
        check("a list item reads as its words, not its dash", all(not h["line"].startswith("- ") for h in hits))
        check("case does not matter", len(search("KUBERNETES")) == len(hits))
        fr = search("ingenieur plateforme")
        check("accents do not matter, and every word must be there",
              any(h["path"].endswith(".fr.yaml") for h in fr), [h["path"] for h in fr])
        check("a word that is nowhere finds nothing", search("zeppelin") == [])
        check("nothing typed, nothing found", search("   ") == [])
        check("never more than eight", len(search("e")) <= 8)
        letters = search("Dear Hiring Team")
        check("letters are searched too", any(h["path"].endswith(".md") for h in letters),
              [h["path"] for h in letters])
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
