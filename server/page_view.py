"""A document's pages as an AI client's conversation shows them.

What the MCP server (src-tauri/crates/mcp) cannot do itself: render a page,
draw what changed on it, read it as an applicant tracking system would, and
write a small edit into a file whose comments it keeps. Which changes are
waiting for the user, and which application a document is for, are the core's
to know: it gives them (`review`, `job`). Nothing here writes a document.
"""

from __future__ import annotations

import base64
import hashlib
import json
import os
import re
import time
from pathlib import Path

import ats
import cjkfonts
import greypng
import letters
import marks
import review as changes_of
from cv_render import render_file
from studio_core import documents, letters_prep
from studio_core.context import ctx, is_cv_yaml, is_letter, rel, safe_path, to_plain, yaml_rt


def _reply(content: list[dict], structured: dict | None = None, is_error: bool = False) -> dict:
    """A tool's answer, as the MCP server passes it on."""
    return {"content": content, "structured": structured, "is_error": is_error}


def _text(text: str) -> dict:
    return {"type": "text", "text": text}


def _image(data: bytes) -> dict:
    return {"type": "image", "data": base64.b64encode(data).decode("ascii"), "mimeType": "image/png"}


def _one_line(text, n: int = 80) -> str:
    """CV text as the view may put it in front of the model: one short line
    of plain text. A label is CV text, which can come from an imported PDF or
    a posting."""
    text = " ".join("".join(ch if ch.isprintable() else " " for ch in str(text or "")).split())
    return text[:n - 1] + "…" if len(text) > n else text


# The last render of each document in this connector's lifetime, which is
# the client's session: what the next render of it is compared with, so the
# view can mark what a change actually changed and show the page before it.
_LAST_RENDER: dict[str, dict] = {}


def _changes(old: dict, new: dict) -> dict | None:
    """Which blocks differ between two versions of a CV, as the view names
    them ({k, name, i}), how many entries went, and whether the design did.
    For a letter, which paragraphs (by where they are now) and whether the
    header did."""
    if "letter" in old or "letter" in new:
        ol, nl = old.get("letter") or {}, new.get("letter") or {}
        bk, ak = ol.get("chunks") or [], nl.get("chunks") or []
        blocks = [{"k": "header", "name": None, "i": None}] if ol.get("meta") != nl.get("meta") else []
        removed = 0
        for tag, bi, ai in changes_of.align(bk, ak, lambda i, j: bk[i] == ak[j]):
            if tag in ("chg", "ins"):
                blocks.append({"k": "para", "name": None, "i": ai})
            elif tag == "del":
                removed += 1
        return {"blocks": blocks, "removed": removed, "design": False} if blocks or removed else None
    oc, nc = old.get("cv") or {}, new.get("cv") or {}
    blocks: list[dict] = []
    if {k: v for k, v in oc.items() if k != "sections"} != \
            {k: v for k, v in nc.items() if k != "sections"}:
        blocks.append({"k": "header", "name": None, "i": None})
    olds, news = oc.get("sections") or {}, nc.get("sections") or {}
    removed = 0
    for name, entries in news.items():
        entries = entries or []
        before = olds.get(name)
        if before is None:
            blocks.append({"k": "section", "name": name, "i": None})
            blocks += [{"k": "entry", "name": name, "i": i} for i in range(len(entries))]
            continue
        blocks += [{"k": "entry", "name": name, "i": i} for i, e in enumerate(entries)
                   if i >= len(before) or before[i] != e]
        removed += max(0, len(before) - len(entries))
    removed += sum(len(v or []) for k, v in olds.items() if k not in news)
    design = old.get("design") != new.get("design") or old.get("locale") != new.get("locale")
    if not (blocks or removed or design):
        return None
    return {"blocks": blocks, "removed": removed, "design": design}


def _flat(value, n: int = 700) -> str:
    """A CV value as the text it prints, for the page view to show what a
    block said before a change: the title line, then the bullets."""
    if value is None:
        return ""
    if isinstance(value, dict):
        head = [str(value[k]) for k in ("company", "institution", "name", "position", "title",
                                         "degree", "area", "label", "location", "date",
                                         "start_date", "end_date") if value.get(k)]
        lines = [" · ".join(head)] if head else []
        for k in ("summary", "details", "bullet"):
            if value.get(k):
                lines.append(str(value[k]))
        lines += ["• " + str(h) for h in value.get("highlights") or []]
        if not lines:
            lines = [f"{k}: {v}" for k, v in value.items() if isinstance(v, (str, int, float))]
        text = "\n".join(lines)
    elif isinstance(value, list):
        text = "\n".join(_flat(v, n) for v in value)
    else:
        text = str(value)
    return text if len(text) <= n else text[:n - 1] + "…"


def _review_units(payload: dict | None) -> dict | None:
    """The changes an AI client made to this document and nobody has kept or
    undone yet, the way the app's review holds them, with the block of the
    page each one is (or None: a removed entry, the design, a letter's
    paragraph) and what it said before."""
    if not payload or not payload.get("units"):
        return None
    out = []
    for u in payload["units"]:
        uid, kind = u.get("id", ""), u.get("kind")
        block = None
        if uid.startswith("cv:") or uid.startswith("meta:"):
            block = {"k": "header", "name": None, "i": None}
        elif kind == "para" and u.get("tag") != "del" and u.get("at") is not None:
            block = {"k": "para", "name": None, "i": u.get("at")}
        elif kind == "section" and u.get("after") is not None:
            block = {"k": "section", "name": u.get("section"), "i": None}
        elif kind == "entry" and u.get("i") is not None:
            block = {"k": "entry", "name": u.get("section"), "i": u.get("i")}
        where = u.get("where")
        value = u.get("after") if u.get("after") is not None else u.get("before")
        if kind == "para":
            words = str(value or "").split()
            where = f"Paragraph {(u.get('at') or 0) + 1} · " + " ".join(words[:6]) + ("…" if len(words) > 6 else "")
        elif kind == "field" and uid.startswith("meta:"):
            where = "Header · " + str(u.get("label") or "")
        if kind == "entry" and isinstance(value, str):
            # A line of text has no title of its own: its first words are its name.
            where = str(u.get("section") or "").replace("_", " ").capitalize() + " · " + \
                " ".join(value.split()[:6]) + ("…" if len(value.split()) > 6 else "")
        out.append({"id": uid, "kind": kind, "tag": u.get("tag"), "label": _one_line(u.get("label"), 40),
                    "where": _one_line(where, 90), "block": block,
                    "before": _flat(u.get("before")), "after": _flat(u.get("after"))})
    return {"units": out, "sig": payload.get("sig"), "agent": _one_line(payload.get("agent"), 40)}


# --- What the page view fetches ----------------------------------------------
#
# A render's pages are kept by content, outside the workspace, so a view can
# fetch the one it is about to show (page_view_data) instead of every page
# arriving inline, and so a conversation opened again next week still has
# them. Beside them, one small record per render: which file and pages it
# was, and what the CV said, so an earlier view of a CV can tell it has been
# rendered again since and fold itself away.

MAX_VIEW_PAGES = 12
_PAGE_ID = re.compile(r"[0-9a-f]{32}")
_RID = re.compile(r"[0-9a-f]{8,24}")
_KEEP_DAYS = 60
_pruned = False


def _views_dir() -> Path:
    return cjkfonts.cache_dir().parent / "views"


def _write(target: Path, data: bytes) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(f".{target.name}.{os.getpid()}.part")
    tmp.write_bytes(data)
    os.replace(tmp, target)


def _keep_page(f: Path) -> str:
    """Store a page image by what it is; its id is what the view asks for."""
    return _keep_bytes(f.read_bytes())


def _keep_bytes(data: bytes) -> str:
    pid = hashlib.sha256(data).hexdigest()[:32]
    target = _views_dir() / "pages" / f"{pid}.png"
    try:
        if target.is_file():
            os.utime(target)   # in use again: not old enough to clear away
        else:
            _write(target, data)
    except OSError:
        pass
    return pid


def _prune_views() -> None:
    """Pages and records nothing has shown for two months, once per run."""
    global _pruned
    if _pruned:
        return
    _pruned = True
    cutoff = time.time() - _KEEP_DAYS * 86400
    for sub in ("pages", "renders"):
        try:
            for f in (_views_dir() / sub).iterdir():
                if f.stat().st_mtime < cutoff:
                    f.unlink(missing_ok=True)
        except OSError:
            pass


def _latest_file() -> Path:
    return _views_dir() / "latest.json"


def _latest() -> dict:
    try:
        return json.loads(_latest_file().read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def _record_render(p: Path, data: dict, shots: list[str]) -> str | None:
    """Note this render as the latest of its file; returns its id."""
    _prune_views()
    rid = f"{time.time_ns():x}"
    try:
        _write(_views_dir() / "renders" / f"{rid}.json",
               json.dumps({"path": str(p), "data": data, "shots": shots}).encode("utf-8"))
        latest = _latest()
        latest[str(p)] = rid
        # A file per CV ever rendered stays small; renamed and deleted ones
        # fall out after their records do.
        latest = {k: v for k, v in latest.items()
                  if (_views_dir() / "renders" / f"{v}.json").is_file()}
        _write(_latest_file(), json.dumps(latest).encode("utf-8"))
    except (OSError, TypeError, ValueError):
        return None
    return rid


def _store_view(rid: str | None, view: dict) -> None:
    """Keep what the view showed with its render: a pinned or full-screen
    view follows the latest render of its file by asking for it."""
    rec = _render_record(rid or "")
    if rec is None:
        return
    try:
        _write(_views_dir() / "renders" / f"{rid}.json", json.dumps({**rec, "view": view}).encode("utf-8"))
    except (OSError, TypeError, ValueError):
        pass


def _render_record(rid: str) -> dict | None:
    if not _RID.fullmatch(rid or ""):
        return None
    try:
        return json.loads((_views_dir() / "renders" / f"{rid}.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def _view_status(path: str, rid: str) -> dict:
    """Whether a view's render is still the latest of its file, and if not,
    how much of the CV has changed since."""
    p = safe_path(path)
    latest = _latest().get(str(p))
    if not latest or latest == rid or not _RID.fullmatch(rid or "") or int(latest, 16) < int(rid, 16):
        return {"current": True}
    old, new = _render_record(rid), _render_record(latest)
    changed = None
    if old and new and old.get("data") and new.get("data"):
        c = _changes(old["data"], new["data"])
        changed = (len({(b["k"], b["name"], b["i"]) for b in c["blocks"]}) + c["removed"]
                   + (1 if c["design"] else 0)) if c else 0
    return {"current": False, "changed": changed}


def _pdf_resource(path: str) -> dict:
    p = safe_path(path)
    if p.suffix.lower() != ".pdf" or not p.is_file():
        raise ValueError("No PDF there. Render the CV again.")
    if p.stat().st_size > 25 * 1024 * 1024:
        raise ValueError("That PDF is too large to hand over here.")
    return {"type": "resource", "resource": {
        "uri": "file:///" + p.name, "mimeType": "application/pdf",
        "blob": base64.b64encode(p.read_bytes()).decode("ascii")}}


# --- What changed, marked on the page (marks.py) ------------------------------

def _mark_rules(payload: dict | None, letter: bool, data: dict, last: dict | None, changes: dict) -> str:
    """Show rules highlighting what is new: against what the review keeps
    when there is a review, else against the last render."""
    pairs: list[tuple[list[str], list[str]]] = []
    for u in (payload or {}).get("units") or []:
        if u.get("after") not in (None, "", []):
            pairs.append((marks.texts(u.get("before")), marks.texts(u.get("after"))))
    # A document made in this conversation has no text before it to review
    # against: what is new is what changed since its last render.
    if not pairs and last and last.get("data"):
        old = last["data"]
        if letter:
            ol, nl = old.get("letter") or {}, data.get("letter") or {}
            for b in changes.get("blocks") or []:
                if b["k"] == "para" and b["i"] is not None and b["i"] < len(nl.get("chunks") or []):
                    pairs.append((ol.get("chunks") or [], [nl["chunks"][b["i"]]]))
                elif b["k"] == "header":
                    pairs.append((marks.texts(ol.get("meta")), marks.texts(nl.get("meta"))))
        else:
            oc, nc = old.get("cv") or {}, data.get("cv") or {}
            os_, ns = oc.get("sections") or {}, nc.get("sections") or {}
            for b in changes.get("blocks") or []:
                if b["k"] == "header":
                    pairs.append((marks.texts({k: v for k, v in oc.items() if k != "sections"}),
                                  marks.texts({k: v for k, v in nc.items() if k != "sections"})))
                elif b["k"] == "entry" and b["i"] < len(ns.get(b["name"]) or []):
                    pairs.append((marks.texts(os_.get(b["name"])), marks.texts(ns[b["name"]][b["i"]])))
    if not pairs:
        return ""
    if letter:
        nl = data.get("letter") or {}
        document = list(nl.get("chunks") or []) + marks.texts(nl.get("meta"))
    else:
        document = marks.texts(data.get("cv"))
    return marks.rules(pairs, document)


def _typst_setup(p: Path, letter: bool, facts: dict) -> tuple[list, dict]:
    """The fonts and packages a document's Typst source compiles with."""
    if letter:
        meta, _ = letters.parse(p.read_text(encoding="utf-8"))
        return letters._font_paths(letters_prep.fonts(p, letters_prep.letter_cv(meta, facts))), {}
    import cv_map
    from rendercv.renderer.pdf_png import get_package_path
    return cv_map._fonts(p.parent), {"package_path": get_package_path()}


# The page image the model gets with a render. Enough to see the layout (a
# heading left at the foot of a page, a near-empty last page, a line that
# wraps badly) and to read the text, at about half the tokens of the view's
# 144 ppi page: an image is paid for by its pixels, every turn it stays in
# the conversation. In sixteen greys, a quarter of the colour page's size: a
# result over about 150,000 characters reaches Claude as a file when code
# execution is on, and its view is then never shown (see greypng). A page
# still over MODEL_IMAGE_MAX in base64 is made again at MODEL_PPI_SMALL.
MODEL_PPI = 96
MODEL_PPI_SMALL = 72
MODEL_IMAGE_MAX = 100_000


def _model_image(p: Path, letter: bool, typ: Path | None, idx: int, full: Path, facts: dict) -> dict:
    """Page `idx` for the model, at MODEL_PPI and in grey; the view's own
    page if the smaller one cannot be made."""
    data = None
    if typ is not None and typ.is_file():
        try:
            import typst
            fonts, extra = _typst_setup(p, letter, facts)
            for ppi in (MODEL_PPI, MODEL_PPI_SMALL):
                out = typst.compile(str(typ), format="png", ppi=ppi, root=str(typ.parent),
                                    font_paths=fonts, **extra)
                out = out if isinstance(out, list) else [out]
                if idx >= len(out):
                    break
                data = greypng.grey16(out[idx]) or out[idx]
                if len(data) * 4 // 3 < MODEL_IMAGE_MAX:
                    break
        except Exception:
            pass
    if data is None:
        data = full.read_bytes()
        data = greypng.grey16(data) or data
    return _image(data)


# The pages the view shows: sharper than the renderer's own PNGs, so the text
# stays crisp on a high-density screen with the page as wide as the chat.
VIEW_PPI = 200


def _view_pages(p: Path, letter: bool, typ: Path | None, count: int, facts: dict) -> list[bytes] | None:
    """Every page at VIEW_PPI, or None to use the renderer's."""
    if typ is None or not typ.is_file():
        return None
    try:
        import typst
        fonts, extra = _typst_setup(p, letter, facts)
        out = typst.compile(str(typ), format="png", ppi=VIEW_PPI, root=str(typ.parent), font_paths=fonts, **extra)
    except Exception:
        return None
    out = out if isinstance(out, list) else [out]
    return out if len(out) == count else None


def _marked_pages(p: Path, letter: bool, typ: Path, count: int, rules: str, facts: dict) -> list[str] | None:
    """The pages again with `rules` applied, kept by id like the pages, or
    None unless every block is exactly where it is on the real page."""
    if not rules or not typ.is_file():
        return None
    import typst
    import cv_map
    src = typ.read_text(encoding="utf-8")
    if letter:
        plain, lit = letters_prep.page_map(p, facts), letters_prep.page_map(p, facts, rules)
        if not plain or not lit:
            return None
        where = lambda m: [(b["k"], b["i"], b["page"], round(b["y0"], 1)) for b in m["bands"]]
        if where(plain) != where(lit):
            return None
    else:
        probed, probes = cv_map._inject(src)
        if not probes:
            return None
        lit_src = probed.replace(cv_map.HELPER, cv_map.HELPER + rules, 1)
        a = cv_map._positions(typ, probed, p.parent)
        b = cv_map._positions(typ, lit_src, p.parent)
        if [(x["n"], x["p"], round(x["y"], 1)) for x in a] != [(x["n"], x["p"], round(x["y"], 1)) for x in b]:
            return None
    fonts, extra = _typst_setup(p, letter, facts)
    scratch = typ.parent / ".cvstudio-marks.typ"
    try:
        scratch.write_text(rules + src, encoding="utf-8")
        out = typst.compile(str(scratch), format="png", ppi=VIEW_PPI,
                            root=str(typ.parent), font_paths=fonts, **extra)
    finally:
        try:
            scratch.unlink()
        except OSError:
            pass
    out = out if isinstance(out, list) else [out]
    if len(out) != count or len(out) > MAX_VIEW_PAGES:
        return None
    return [_keep_bytes(b) for b in out]


def _page_view(path: str, p: Path, pngs: list[Path], page: int, pages: int,
               words, pdf, bands=None, box=None, typ: Path | None = None,
               review: dict | None = None, job: dict | None = None, facts: dict | None = None) -> dict:
    """What the page view shows: every page (up to twelve) by id, where
    each block of the CV landed on them, named the way the outline names it
    so a click can say "Experience · Acme" rather than a position, and what
    changed since the last render of it."""
    labels = {}
    data: dict = {}
    letter = is_letter(p)
    if letter:
        meta, body = letters.parse(p.read_text(encoding="utf-8"))
        data = {"letter": {"meta": {k: meta.get(k) for k in ("to", "place", "date", "subject")},
                           "chunks": [changes_of.chunk_key(c) for c in letters.chunks(body)]}}
    else:
        try:
            data = to_plain(yaml_rt.load(p.read_text(encoding="utf-8"))) or {}
        except Exception:
            data = {}
    cv = data.get("cv") or {}
    sections = cv.get("sections") or {}
    chunks = (data.get("letter") or {}).get("chunks") or []
    for b in bands or []:
        if b["k"] == "para":
            first = (chunks[b["i"]] if b["i"] < len(chunks) else "").split()
            label = f"Paragraph {b['i'] + 1} · " + " ".join(first[:6]) + ("…" if len(first) > 6 else "")
        elif b["k"] == "header" and letter:
            label = "Header · to, date and subject"
        elif b["k"] == "header":
            label = "Header"
        else:
            label = str(b.get("name") or "").replace("_", " ").strip().capitalize()
            if b["k"] == "entry":
                entries = sections.get(b.get("name")) or []
                i = b.get("i") or 0
                label += " · " + (documents.entry_title(entries[i], i) if i < len(entries)
                                  else f"entry {i + 1}")
        labels[f"{b['k']}|{b.get('name')}|{b.get('i')}"] = _one_line(label)
    sharp = _view_pages(p, letter, typ, len(pngs), facts)
    shots = [_keep_bytes(b) for b in sharp[:MAX_VIEW_PAGES]] if sharp else [_keep_page(f) for f in pngs[:MAX_VIEW_PAGES]]
    images = shots
    last = _LAST_RENDER.get(str(p))
    changes = _changes(last["data"], data) if last and data and last.get("data") else None
    # What is waiting for the user to keep or undo outranks what differs
    # from the last render: it is what they can act on, and it survives a
    # restart of the client.
    pending = _review_units(review)
    if pending and all(u["kind"] == "created" for u in pending["units"]):
        # Made in this conversation: all of it is new against the file, so the
        # page marks what changed since its last render, still to keep or undo.
        changes = {**(changes or {"blocks": [], "removed": 0, "design": False}), "review": pending}
    elif pending:
        units = pending["units"]
        changes = {"blocks": [u["block"] for u in units if u["block"]],
                   "removed": sum(1 for u in units if u.get("tag") == "del" or
                                  (u["kind"] == "section" and not u["after"])),
                   "design": any(u["id"].startswith("top:") for u in units),
                   "review": pending}
    if not changes and last and letter and last.get("data") and last.get("images") != images:
        changes = _changes(last["data"], data) or {"blocks": [], "removed": 0, "design": False, "page": True}
    marked = None
    if changes and typ:
        try:
            marked = _marked_pages(p, letter, typ, len(shots), _mark_rules(review, letter, data, last, changes), facts)
        except Exception:
            marked = None
    _LAST_RENDER[str(p)] = {"data": data, "images": images}
    rid = _record_render(p, data, shots)
    first = min(max(page, 1), len(shots)) - 1 if shots else 0
    view = {
        "view": "cv-page", "rid": rid, "path": path, "page": page, "pages": pages,
        "words": words, "pdf": pdf, "letter": letter,
        # Whose CV and for what, which says more than a file name.
        "title": _one_line(cv.get("name"), 60) or None,
        "subtitle": _one_line(cv.get("headline") or cv.get("label"), 90) or None,
        # Each page by its id, fetched by the view as an image of its own.
        # None inline: clients cap the structured part of a result well below
        # what one dense page weighs, and drop all of it when it is over.
        "shots": shots,
        "first": {"id": shots[first]} if shots else None,
        # The same pages with what changed highlighted, laid out identically.
        "marked": marked,
        # The application this document is for, when it is attached to one.
        "job": job,
        "map": [{**b, "label": labels.get(f"{b['k']}|{b.get('name')}|{b.get('i')}")}
                for b in bands or []],
        "box": box,
        "changes": changes,
        "before": last["images"] if changes and last and last.get("images") != images else None,
    }
    _store_view(rid, view)
    return view


def render(path: str, page: int = 1, views: bool = False, review: dict | None = None,
           job: dict | None = None, fresh: bool = False, facts: dict | None = None) -> dict:
    """Render a document and answer with the page as an image and, with
    `views`, what the page view shows. `fresh` forgets the render before it:
    after an undo, what is left to review is the only comparison that means
    anything. `facts` is what the core knows of a letter (letters_prep.py)."""
    p, facts = safe_path(path), facts or {}
    if fresh:
        _LAST_RENDER.pop(str(p), None)

    def failed(text: str) -> dict:
        return _reply([_text(text)], is_error=True)

    if is_letter(p):
        r = letters_prep.render(p, facts)
        if not r.get("ok"):
            return failed(f"RENDER FAILED\n\n{r.get('error')}")
        pngs = [ctx.workspace / u.split("path=")[1].split("&")[0] for u in r["pngs"]]
        idx = max(1, min(page, r["pages"])) - 1
        summary = f"Rendered {path}\nPages: {r['pages']}\nWords: {r['words']}\nPDF: {r['pdf']}"
        view = None
        typs = [f for f in documents.output_dir(p).glob("*.typ")
                if not f.name.startswith(".") and letters.is_output(f)]
        typ = max(typs, key=lambda f: f.stat().st_mtime) if typs else None
        if views:
            try:
                mapped = letters_prep.page_map(p, facts)
            except Exception:
                mapped = None
            view = _page_view(path, p, pngs, idx + 1, r["pages"], r["words"], r["pdf"],
                              (mapped or {}).get("bands"), (mapped or {}).get("box"), typ, review, job, facts)
        return _reply([_text(summary), _model_image(p, True, typ, idx, pngs[idx], facts)], view)

    result = render_file(p, documents.output_dir(p))
    if not result.get("ok"):
        log = (result.get("log") or "render failed")[-2500:]
        hint = documents.friendly(log)
        return failed(f"RENDER FAILED\n\n{('Likely cause: ' + hint) if hint else ''}\n\n{log}")

    pages = result["pages"]
    summary = (
        f"Rendered {path}\n"
        f"Pages: {pages}\n"
        f"Words an ATS reads: {result['ats_word_count']}\n"
        f"PDF: {result['pdf']}"
    )
    content = [_text(summary)]
    pngs = [Path(f) for f in result.get("png_pages") or []]
    idx = max(1, min(page, pages)) - 1
    if pngs:
        content.append(_model_image(p, False, Path(result["typ"]) if result.get("typ") else None, idx, pngs[idx], {}))
    view = None
    if views and pngs:
        mapped, _ = documents.block_map(result, p)
        view = _page_view(path, p, pngs, idx + 1, pages, result["ats_word_count"],
                          rel(Path(result["pdf"])) if result.get("pdf") else None,
                          (mapped or {}).get("bands"), (mapped or {}).get("box"),
                          Path(result["typ"]) if result.get("typ") else None, review, job)
    return _reply(content, view)




def data(what: str, path: str = "", page: str = "", rid: str = "") -> dict:
    """What the page view asks for once it runs. what="page": a page's image
    by its id. what="pdf": the PDF at `path`, to download. what="status":
    whether render `rid` of `path` is still its latest. what="latest": the
    view of the latest render of `path`."""
    if what == "page":
        if not _PAGE_ID.fullmatch(page):
            raise ValueError("not a page id")
        f = _views_dir() / "pages" / f"{page}.png"
        if not f.is_file():
            # Said, not raised: the view tells "gone" from "not answering".
            return _reply([_text("That page is gone. Render the CV again.")], is_error=True)
        return _reply([_image(f.read_bytes())])
    if what == "pdf":
        return _reply([_pdf_resource(path)])
    if what == "latest":
        rec = _render_record(_latest().get(str(safe_path(path))) or "")
        if not rec or not rec.get("view"):
            return _reply([_text("No later render to show.")], is_error=True)
        return _reply([_text("latest")], rec["view"])
    if what == "status":
        st = _view_status(path, rid)
        return _reply([_text(json.dumps(st))], st)
    raise ValueError("what is page, pdf, status, latest or fields")


# --- Small edits on the page -------------------------------------------------
#
# A typo, a date, a word: the user fixes it in the page view, in a form over
# the block, and it is saved as their edit, not an AI client's. Only text
# fields; anything structural is still asked of the model.

HEADER_KEYS = ("name", "headline", "location", "email", "phone", "website")
LETTER_HEAD = ("to", "place", "date", "subject")
_LONG = {"summary", "details", "description", "text"}


def _label(key: str) -> str:
    return {"highlights": "Bullets, one per line", "to": "Addressed to"}.get(
        key, key.replace("_", " ").capitalize())


def fields(text: str, letter: bool, block: dict) -> dict:
    """The text of one block of a document, to edit on the page."""
    k, i = block.get("k"), block.get("i")
    fields: list[dict] = []
    if letter:
        meta, body = letters.parse(text)
        if k == "para":
            ch = letters.chunks(body)
            if not isinstance(i, int) or not 0 <= i < len(ch):
                raise ValueError("That paragraph is no longer there. Render the letter again.")
            fields = [{"key": "text", "label": "Paragraph", "value": ch[i], "multi": True}]
        elif k == "header":
            for key in LETTER_HEAD:
                v = meta.get(key)
                v = "\n".join(map(str, v)) if isinstance(v, list) else ("" if v is None else str(v))
                fields.append({"key": key, "label": _label(key), "value": v, "multi": key == "to"})
    else:
        cv = (to_plain(yaml_rt.load(text)) or {}).get("cv") or {}
        if k == "header":
            for key in HEADER_KEYS:
                if key in cv or key in ("name", "headline"):
                    if not isinstance(cv.get(key), (str, int, float, type(None))):
                        continue
                    fields.append({"key": key, "label": _label(key),
                                   "value": "" if cv.get(key) is None else str(cv[key])})
        elif k == "entry":
            entries = (cv.get("sections") or {}).get(block.get("name")) or []
            if not isinstance(i, int) or not 0 <= i < len(entries):
                raise ValueError("That entry is no longer there. Render the CV again.")
            e = entries[i]
            if isinstance(e, str):
                fields = [{"key": "text", "label": "Text", "value": e, "multi": True}]
            elif isinstance(e, dict):
                for key, v in e.items():
                    if isinstance(v, bool):
                        continue
                    if isinstance(v, (str, int, float)):
                        fields.append({"key": key, "label": _label(key), "value": str(v),
                                       "multi": key in _LONG or len(str(v)) > 70})
                    elif key == "highlights" and isinstance(v, list) and all(isinstance(x, str) for x in v):
                        fields.append({"key": key, "label": _label(key), "value": "\n".join(v),
                                       "multi": True, "list": True})
    if not fields:
        raise ValueError("That part of the page has nothing to edit here: ask Claude instead.")
    return {"fields": fields}


def _typed(old, new: str):
    """A date written as a number stays a number."""
    if isinstance(old, int) and not isinstance(old, bool) and new.strip().lstrip("-").isdigit():
        return int(new)
    return new


def apply(text: str, letter: bool, block: dict, values: dict, like: str | None = None) -> dict:
    """`text` with `values` written into `block`. With `like` (the document
    the block was read from), the block is found in `text` by what it said in
    `like` rather than by position, and only fields that read the same in
    both are written: this is how an edit reaches the review's kept copy
    without touching what an AI client changed. `text` is None if it is not there."""
    k, i = block.get("k"), block.get("i")
    if letter:
        meta, body = letters.parse(text)
        meta = dict(meta)
        if k == "para":
            ch = letters.chunks(body)
            j = i
            if like is not None:
                _, lb = letters.parse(like)
                lch = letters.chunks(lb)
                key = changes_of.chunk_key(lch[i]) if 0 <= i < len(lch) else None
                j = next((n for n, c in enumerate(ch) if changes_of.chunk_key(c) == key), None)
            if j is None or not 0 <= j < len(ch):
                return {"text": None}
            new = str(values.get("text") or "").strip("\n")
            ch = ch[:j] + ([new] if new.strip() else []) + ch[j + 1:]
            return {"text": letters.dump(meta, "\n\n".join(ch))}
        lmeta = letters.parse(like)[0] if like is not None else meta
        for key in LETTER_HEAD:
            if key not in values or lmeta.get(key) != meta.get(key):
                continue
            v = str(values[key])
            if key == "to" and ("\n" in v or isinstance(meta.get("to"), list)):
                meta[key] = [l.strip() for l in v.split("\n") if l.strip()]
            else:
                meta[key] = v.strip() or None
        return {"text": letters.dump(meta, body)}

    import io
    data = yaml_rt.load(text)
    cv = data.get("cv") if data else None
    if cv is None:
        return {"text": None}
    lcv = ((to_plain(yaml_rt.load(like)) or {}).get("cv") or {}) if like is not None else None
    if k == "header":
        for key in HEADER_KEYS:
            if key not in values:
                continue
            if lcv is not None and lcv.get(key) != to_plain(cv.get(key)):
                continue
            v = str(values[key]).strip()
            if v:
                cv[key] = _typed(cv.get(key), v)
            elif key in cv and key != "name":
                del cv[key]
    elif k == "entry":
        entries = (cv.get("sections") or {}).get(block.get("name"))
        if entries is None:
            return {"text": None}
        j = i
        if lcv is not None:
            was = ((lcv.get("sections") or {}).get(block.get("name")) or [])
            if not 0 <= i < len(was):
                return {"text": None}
            j = next((n for n, e in enumerate(entries) if to_plain(e) == was[i]), None)
        if j is None or not 0 <= j < len(entries):
            return {"text": None}
        e = entries[j]
        if isinstance(e, str):
            new = str(values.get("text") or "").strip()
            if not new:
                raise ValueError("To remove it, ask Claude: an empty line would not print.")
            entries[j] = new
        else:
            for key, v in values.items():
                if key not in e:
                    continue
                if key == "highlights":
                    lines = [l.strip() for l in str(v).split("\n") if l.strip()]
                    lines = [l[2:].strip() if l[:2] in ("- ", "• ", "* ") else l for l in lines]
                    e[key] = lines
                elif str(v).strip():
                    e[key] = _typed(e.get(key), str(v).strip())
                else:
                    del e[key]
    else:
        return {"text": None}
    buf = io.StringIO()
    yaml_rt.dump(data, buf)
    return {"text": buf.getvalue()}


# --- What an applicant tracking system reads ----------------------------------

def check(path: str, views: bool = False, job: dict | None = None, review: dict | None = None,
          card: dict | None = None) -> dict:
    """Read a CV's rendered PDF the way an applicant tracking system does,
    against the posting of `job`. With `views`, the page too, with the
    posting's requirements and keywords beside it. `card` is the application
    the CV is attached to, as the page names it."""
    p = safe_path(path)
    # The page first: a render brings the PDF up to date for the check too.
    page = render(path, 1, True, review, card) if views and is_cv_yaml(p) else None
    r = documents.ats_report(p, job=job)
    if not r.get("ok"):
        raise ValueError(r.get("error") or "The check could not run.")
    kw = r.get("keywords")
    report = {
        "pages": r["pages"], "words": r["words"],
        "problems": [{"title": c["title"], "detail": c["detail"]}
                     for c in r["checks"] if c["level"] != "ok"],
        "against": r.get("against"),
        "keywords": None if not kw else {
            "used": f"{len(kw['found'])} of {kw['total']}",
            "found": [t["term"] for t in kw["found"]],
            "missing": [t["term"] for t in kw["missing"]]},
    }
    text = _text(json.dumps(report, indent=2, ensure_ascii=False))
    if page is None or page["is_error"] or not page["structured"]:
        return _reply([text])
    view = dict(page["structured"])
    view["view"] = "cv-match"
    view["match"] = _match_view(p, r, job)
    return _reply([text], view)


def _match_view(p: Path, r: dict, job: dict | None) -> dict:
    """What the match view lists: each keyword with the blocks it is in, or
    the job that should carry it; the posting's requirements; the parsing
    problems. Posting text is shown to the user, so it is cut to one short
    line each: it reaches the model only if they send it."""
    data = to_plain(yaml_rt.load(p.read_text(encoding="utf-8"))) or {}
    cv = data.get("cv") or {}
    blocks: list[tuple[dict, str]] = []
    head = " ".join(str(cv.get(k) or "") for k in ("name", "headline", "location", "label"))
    blocks.append(({"k": "header", "name": None, "i": None}, ats._norm(head)))
    for name, entries in (cv.get("sections") or {}).items():
        for i, e in enumerate(entries or []):
            blocks.append(({"k": "entry", "name": name, "i": i}, ats._norm(_flat(e, 20000))))
    kw = r.get("keywords") or {}
    found, missing = [], []
    for t in kw.get("found") or []:
        where = [b for b, txt in blocks if ats._has(t["key"], txt)]
        found.append({"term": _one_line(t["term"], 40), "key": t["key"], "where": where})
    hits: dict[tuple, int] = {}
    for f in found:
        for b in f["where"]:
            hits[(b["k"], b["name"], b["i"])] = hits.get((b["k"], b["name"], b["i"]), 0) + 1
    # Where a missing keyword would go: the job that already says most of
    # what the posting asks, else the most recent one, else the summary.
    jobs = [b for b, _ in blocks if b["k"] == "entry" and
            re.search(r"experi|work|employ|career|project|emploi|trabajo|trabalho|erfahrung|beruf",
                      str(b["name"]), re.I)]
    best = max(jobs, key=lambda b: (hits.get((b["k"], b["name"], b["i"]), 0), -b["i"]), default=None) \
        or next((b for b, _ in blocks if b["k"] == "entry" and
                 re.search(r"summary|profil|about|resum|perfil|sobre|zusammen", str(b["name"]), re.I)), None) \
        or {"k": "header", "name": None, "i": None}
    for t in kw.get("missing") or []:
        missing.append({"term": _one_line(t["term"], 40), "key": t["key"], "best": best})
    posting = None
    if job and job.get("description"):
        posting = job["description"]
    terms = (kw.get("found") or []) + (kw.get("missing") or [])
    found_keys = {t["key"] for t in kw.get("found") or []}
    reqs = []
    for q in ats.requirements(posting or "", terms):
        reqs.append({"text": _one_line(q["text"], 160), "terms": q["terms"],
                     "found": [k for k in q["terms"] if k in found_keys]})
    against = r.get("against") or {}
    return {"company": _one_line(against.get("company"), 60) or None,
            "title": _one_line(against.get("title"), 80) or None,
            "has_posting": bool(kw), "total": kw.get("total") or 0, "rate": kw.get("rate"),
            "found": found, "missing": missing, "requirements": reqs, "best": best,
            "problems": [_one_line(c["title"], 90) for c in r["checks"] if c["level"] != "ok"]}
