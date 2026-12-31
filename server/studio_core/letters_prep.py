"""Cover letters laid out and exported, and an application put in one file.

A letter looks like a CV: the one it names, else the base CV, which only the
core knows. It says so in `facts`: {"base": the base CV's path, "sent": the
day the letter's application went out}, either of them None."""

from __future__ import annotations

import io
import time
import zipfile
from pathlib import Path

import cjkfonts
import letters

from . import documents
from .context import ctx, rel, safe_path, to_plain, yaml_rt

DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document"


def header_of(text: str) -> dict:
    """A letter's header and its body, as an AI client is told them."""
    meta, body = letters.parse(text)
    return {"header": meta, "body": body}


def written(text: str, payload: dict) -> dict:
    """A letter's text with what a save sends put in it, and its length."""
    if "text" in payload:
        text = str(payload["text"])
    else:
        meta, body = letters.parse(text)
        text = letters.dump({**meta, **(payload.get("meta") or {})}, payload.get("body", body))
    return {"text": text, "words": letters.word_count(letters.parse(text)[1])}


def from_legacy(text: str, meta: dict) -> dict:
    """A letter from before 0.40, a CV document with one section, as Markdown.
    `text` is None when it is not one."""
    data = to_plain(yaml_rt.load(text)) or {}
    if not isinstance(data.get("cv"), dict):
        return {"text": None}
    own, body = letters.from_legacy(data)
    return {"text": letters.dump({**own, **meta}, body)}


def letter_cv(meta: dict, facts: dict) -> Path | None:
    """The CV a letter looks like."""
    for cand in (meta.get("looks_like"), facts.get("base")):
        try:
            if cand and (f := safe_path(str(cand))).exists():
                return f
        except (PermissionError, ValueError):
            continue
    return None


def _head(meta: dict, cv: Path | None) -> dict:
    data = {}
    if cv:
        try:
            data = to_plain(yaml_rt.load(cv.read_text(encoding="utf-8"))) or {}
        except Exception:
            pass
    theme = str(((data.get("design") or {}).get("theme")) or "classic")
    head = letters.letterhead(data, documents.design_defaults(theme))
    head["cv"] = rel(cv) if cv else None
    return letters.override_head(head, meta.get("letterhead"))


def _dated(meta: dict, facts: dict) -> dict:
    """"today" on a letter already sent would redate it each export: once its
    application went out, the letter carries the day it was sent."""
    if facts.get("sent") and meta.get("date") in (None, "", "today"):
        return {**meta, "date": facts["sent"]}
    return meta


def _read(path: Path, facts: dict) -> tuple[dict, str, dict, list[Path]]:
    """A letter as it prints: header, body, letterhead, and where its fonts are."""
    meta, body = letters.parse(path.read_text(encoding="utf-8"))
    cv = letter_cv(meta, facts)
    return _dated(meta, facts), body, _head(meta, cv), fonts(path, cv)


def fonts(path: Path, cv: Path | None) -> list[Path]:
    return ([cv.parent / "fonts"] if cv else []) + [path.parent / "fonts"]


def opened(text: str, facts: dict) -> dict:
    """What the editor needs of a letter's text."""
    meta, body = letters.parse(text)
    return {"letter": True, "text": text, "meta": meta, "body": body,
            "head": _head(meta, letter_cv(meta, facts)),
            "date_line": letters.date_line(_dated(meta, facts)), "sent_on": facts.get("sent"),
            "words": letters.word_count(body), "target": letters.WORD_TARGET,
            # Writing prompts still in the body: shown as placeholders, never printed.
            "prompts": letters.prompts_left(body)}


def render(path: Path, facts: dict) -> dict:
    meta, body, head, folders = _read(path, facts)
    cjkfonts.ensure(path.read_text(encoding="utf-8") + head.get("name", ""))
    r = letters.render(meta, body, head, documents.output_dir(path),
                       letters.file_stem(head["name"]), folders)
    if not r.get("ok"):
        return {"ok": False, "error": r.get("log"), "hint": "The letter did not lay out."}
    stamp = int(time.time() * 1000)
    return {"ok": True, "pages": r["pages"], "words": r["words"], "pdf": rel(Path(r["pdf"])),
            "pngs": [f"/api/asset?path={rel(Path(f))}&v={stamp}" for f in r["png_pages"]]}


def page_map(path: Path, facts: dict, prefix: str = "") -> dict | None:
    """Where each paragraph of a rendered letter is on its pages."""
    meta, body, head, folders = _read(path, facts)
    return letters.page_map(meta, body, head, documents.output_dir(path), folders, prefix)


def export(path: Path, fmt: str, facts: dict) -> tuple[bytes, str, str]:
    """(bytes, content type, file name) for a letter in another form."""
    meta, body, head, _ = _read(path, facts)
    name = letters.file_stem(head["name"])
    if fmt == "docx":
        return letters.docx(meta, body, head), DOCX, name + ".docx"
    if fmt == "txt":
        text = letters.plain_text(meta, body, head)
        return text.encode("utf-8"), "text/plain; charset=utf-8", name + ".txt"
    pdf = documents.last_pdf(path)
    if not pdf or pdf.stat().st_mtime < path.stat().st_mtime:
        r = render(path, facts)
        if not r.get("ok"):
            raise ValueError(r.get("error") or "The letter did not lay out.")
        pdf = ctx.workspace / r["pdf"]
    return pdf.read_bytes(), "application/pdf", name + ".pdf"


def pack(cv: Path | None, letter: Path | None, facts: dict, stem: str, person: str,
         zipped: bool, posting: str | None) -> tuple[bytes, str, str]:
    """The CV and the letter for one application as one PDF (CV first) or a
    zip of separate files, each drawn from what is saved now."""
    parts = []
    if cv:
        pdf, failed = documents.current_pdf(cv)
        if pdf is None:
            raise ValueError((failed or {}).get("hint") or "The CV did not render.")
        parts.append(("CV", pdf.read_bytes()))
    if letter:
        parts.append(("Cover-letter", export(letter, "pdf", facts)[0]))
    out = io.BytesIO()
    if zipped:
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
            for label, data in parts:
                z.writestr(f"{person}-{label}.pdf", data)
            if posting:
                z.writestr("posting.md", posting)
        return out.getvalue(), "application/zip", stem + ".zip"
    if len(parts) == 1:
        return parts[0][1], "application/pdf", stem + ".pdf"
    from pypdf import PdfReader, PdfWriter
    w = PdfWriter()
    for _, data in parts:
        w.append(PdfReader(io.BytesIO(data)))
    w.write(out)
    return out.getvalue(), "application/pdf", stem + ".pdf"
