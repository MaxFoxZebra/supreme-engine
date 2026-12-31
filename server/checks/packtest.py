"""Application pack: the CV and the letter as one PDF, or a zip. And an
export saved where the desktop app puts it, since its webview downloads
nothing itself.

    python checks/packtest.py
"""

from __future__ import annotations

import base64
import io
import tempfile
import zipfile
from pathlib import Path
from urllib.parse import urlencode

from app import App, Checks
from pypdf import PdfReader

check = Checks("pack")


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp, App(env={"CVSTUDIO_DOWNLOADS": tmp}) as app:
        ws = app.sample()
        exported(app, ws)
        downloaded(app, Path(tmp).resolve())
    return check.done()


def exported(app: App, ws: Path) -> None:
    def pack(id: str, **how):
        r = app.ask("GET", "/api/pack?" + urlencode({"job": id, **how}))
        name = (r.headers.get("Content-Disposition") or "").partition('filename="')[2].rstrip('"')
        return r, r.headers.get("Content-Type"), name

    pages = lambda data: len(PdfReader(io.BytesIO(data)).pages)
    jobs = app.jobs()
    both = next(j for j in jobs if j.get("cv_path") and j.get("letter_path"))
    info = app.get("/api/pack/info", job=both["id"])
    check("it knows there is a CV and a letter", info["cv"] and info["letter"], info)
    check("the name says whose, where and what",
          info["name"].startswith("Alex-Moreau-") and "Engineer" in info["name"], info["name"])

    r, ctype, name = pack(both["id"])
    cv = app.post("/api/render", {"path": both["cv_path"]})
    cv_pages = pages((ws / cv["pdf"]).read_bytes())
    check("one PDF holds the CV and then the letter", ctype == "application/pdf" and pages(r.body) == cv_pages + 1,
          f"{pages(r.body)} pages, CV {cv_pages}")
    check("named for the application", name == info["name"] + ".pdf", name)

    r, ctype, name = pack(both["id"], format="zip", name="My file.zip", posting=1)
    names = zipfile.ZipFile(io.BytesIO(r.body)).namelist()
    check("a zip keeps them apart", ctype == "application/zip"
          and "Alex-Moreau-CV.pdf" in names and "Alex-Moreau-Cover-letter.pdf" in names, names)
    check("with the posting when asked and there is one", ("posting.md" in names) == info["posting"], names)
    check("a chosen name is kept, made safe", name == "My-file.zip", name)

    cv_only = next(j for j in jobs if j.get("cv_path") and not j.get("letter_path"))
    r, ctype, _ = pack(cv_only["id"])
    check("just a CV comes out as that CV", ctype == "application/pdf" and r.body[:4] == b"%PDF")

    bare = next(j for j in jobs if not j.get("cv_path") and not j.get("letter_path"))
    r, _, _ = pack(bare["id"])
    check("nothing to export is said so", r.status == 422 and "no CV or letter" in r.text, r.text[:200])


def downloaded(app: App, down: Path) -> None:
    print("Saved for the desktop app")

    def save(name: str, data: bytes):
        return app.ask("POST", "/api/download", {"name": name, "data": base64.b64encode(data).decode()})

    save("Alex Moreau CV.pdf", b"%PDF-1")
    first = down / "Alex Moreau CV.pdf"
    check("an export goes to Downloads under its own name", first.is_file() and first.read_bytes() == b"%PDF-1")
    save("Alex Moreau CV.pdf", b"%PDF-2")
    second = down / "Alex Moreau CV (2).pdf"
    check("a second one takes the next name and leaves the first alone",
          second.is_file() and first.read_bytes() == b"%PDF-1")
    save("..\\../a:b*c?.CSV", b"x")
    check("a name cannot leave the folder or carry characters Windows refuses",
          (down / "_.._a_b_c_.CSV").is_file(), [p.name for p in down.iterdir()])
    for bad in ("run.exe", "start.bat", "noext"):
        check(f"{bad} is refused: only the app's own kinds of export", save(bad, b"x").status == 400)
    names = sorted(f.name for f in down.iterdir())
    check("nothing but the exports was written",
          names == ["Alex Moreau CV (2).pdf", "Alex Moreau CV.pdf", "_.._a_b_c_.CSV"], names)


if __name__ == "__main__":
    raise SystemExit(main())
