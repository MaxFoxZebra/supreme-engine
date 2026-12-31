"""CVs as the worker handles them: their YAML edited with its comments kept,
their pages drawn, and what an applicant tracking system reads on those.

The core (src-tauri/crates/core) decides which document, writes the files and
keeps the books. The functions that edit go from text to text."""

from __future__ import annotations

import io
import json
import re
import threading
import time
from pathlib import Path

from ruamel.yaml.comments import CommentedMap

import ats
import cjkfonts
import cv_map
import languages
import letters
import review
import themes
from cv_render import render_file

from .context import PAGE_SIZES, THEMES, ctx, is_letter, rel, to_plain, yaml_rt

_DEFAULTS: dict = {}


def design_defaults(theme: str) -> dict:
    """A theme's own value for every design setting, keyed "colors.name"."""
    if theme not in _DEFAULTS:
        out = {}
        for g in design_schema(theme).get("groups", []):
            for f in g["fields"]:
                out[".".join(map(str, f["path"]))] = f.get("default")
        _DEFAULTS[theme] = out
    return _DEFAULTS[theme]


# --------------------------------------------------------------------------
# documents
# --------------------------------------------------------------------------

def _loads(text: str) -> str:
    """`text`, once it is certain to read back: an edit that cannot be read
    again is refused before the file is touched, not found out after."""
    try:
        yaml_rt.load(text)
    except Exception as exc:
        raise ValueError("Not saved: with that change the file could not be read.") from exc
    return text


def line_map(doc, text: str) -> dict:
    """Where each block of the document sits in the YAML source.

    The selection is the thread through every view, and the YAML tab was the one
    place it could not follow because nothing knew which lines an entry occupied.
    ruamel keeps the position of every node it parsed, so this is exact rather
    than a search for a matching string.

    Returns {"header": [start, end], "<section>": [...], "<section>/<i>": [...]}
    with 0-based, end-exclusive line numbers.
    """
    try:
        cv = doc["cv"]
    except Exception:
        return {}
    total = len(text.splitlines())
    out: dict[str, list[int]] = {}

    sections = cv.get("sections") if hasattr(cv, "get") else None
    # The header is everything in `cv` before the sections block begins.
    try:
        head_start = cv.lc.line
        head_end = sections.lc.line - 1 if sections is not None else total
        out["header"] = [head_start, max(head_start + 1, head_end)]
    except Exception:
        pass
    if sections is None:
        return out

    names = list(sections)
    for n, name in enumerate(names):
        try:
            key_line = sections.lc.key(name)[0]
        except Exception:
            continue
        nxt = sections.lc.key(names[n + 1])[0] if n + 1 < len(names) else total
        out[name] = [key_line, nxt]
        entries = sections[name] or []
        # An entry runs to the start of the next one, or to the end of the section.
        starts = []
        for i in range(len(entries)):
            try:
                starts.append(entries.lc.item(i)[0])
            except Exception:
                starts.append(None)
        for i, s in enumerate(starts):
            if s is None:
                continue
            follow = next((x for x in starts[i + 1:] if x is not None), None)
            out[f"{name}/{i}"] = [s, follow if follow is not None else nxt]
    return out


def _dumped(data) -> str:
    buf = io.StringIO()
    yaml_rt.dump(data, buf)
    return buf.getvalue()


def _with_ops(text: str, ops: list[dict]) -> tuple:
    """`text` with `ops` made in it: (before, after, new text, applied,
    missed). The new text is None when there is no CV to make them in."""
    data = yaml_rt.load(text)
    before = to_plain(data)
    applied: list[dict] = []
    missed: list[dict] = []
    cv = data.get("cv") if hasattr(data, "get") else None
    if cv is None:
        return before, before, None, [], [{"op": o, "why": "no cv in this file"} for o in ops]
    for op in ops:
        kind = op.get("op")
        if cv.get("sections") is None:
            cv["sections"] = {}
        sections = cv["sections"]
        try:
            if kind == "add_section":
                name = op["name"]
                if name in sections:
                    missed.append({"op": op, "why": "that section already exists"})
                    continue
                sections[name] = op["value"]
            elif kind == "remove_section":
                del sections[op["name"]]
            elif kind == "add_entry":
                seq = sections[op["section"]]
                at = op.get("at")
                at = len(seq) if at is None else max(0, min(int(at), len(seq)))
                seq.insert(at, op["value"])
            elif kind == "remove_entry":
                name = op["section"]
                seq = sections[name]
                seq.pop(int(op["at"]))
                if not len(seq):
                    del sections[name]
            else:
                missed.append({"op": op, "why": "unknown operation"})
                continue
            applied.append(op)
        except (KeyError, IndexError, ValueError, TypeError) as exc:
            missed.append({"op": op, "why": f"{type(exc).__name__}: {exc}"})
    return before, to_plain(data), _dumped(data), applied, missed


def _same(a, b) -> bool:
    """The same value of the same type: 1 is not true, nor "1"."""
    return json.dumps(a, default=str) == json.dumps(b, default=str)


def _patch_data(data, patches: list[dict]) -> tuple[list, list]:
    """Write `patches` into loaded YAML: (applied paths, missed).

    The form sends every field it shows. One that already has the value is
    left as it was written: its quotes, its line breaks and its comments are
    the user's."""
    applied: list[list] = []
    missed: list[dict] = []
    for patch in patches:
        keys, value = patch.get("path") or [], patch.get("value")
        if not keys:
            missed.append({"path": keys, "why": "no path given"})
            continue
        node, ok = data, True
        for k in keys[:-1]:
            try:
                node = node[int(k)] if isinstance(node, list) else node[k]
            except (KeyError, IndexError, ValueError, TypeError):
                # A design setting belongs to a group the document may never
                # have written -- a starter CV has no `design.header` at all --
                # and the Design screen offers every one. Those groups are made
                # on the way down. Everywhere else a missing parent still means
                # a wrong path, and is reported rather than invented.
                if keys[0] == "design" and isinstance(node, dict) and isinstance(k, str):
                    node[k] = CommentedMap()
                    node = node[k]
                    continue
                ok = False
                break
        if not ok or node is None:
            missed.append({"path": keys, "why": "no such field"})
            continue
        last = keys[-1]
        try:
            at = int(last) if isinstance(node, list) else last
            if isinstance(node, list) or at in node:
                if _same(to_plain(node[at]), value):
                    applied.append(keys)
                    continue
            node[at] = value
        except (KeyError, IndexError, ValueError, TypeError):
            missed.append({"path": keys, "why": "no such field"})
            continue
        applied.append(keys)
    return applied, missed


def _mirrored(pre: str, kept: str, done: list[dict]) -> str | None:
    """`kept`, the text a review compares with, with the patches of `done`
    that land on something it still says as `pre` did. None for none."""
    try:
        data = yaml_rt.load(kept)
        was = to_plain(yaml_rt.load(pre))
    except Exception:
        return None
    if not isinstance(data, dict) or not isinstance(was, dict):
        return None
    then = to_plain(data)
    missing = object()

    def at(d, keys):
        for k in keys:
            try:
                d = d[int(k)] if isinstance(d, list) else d[k]
            except (KeyError, IndexError, ValueError, TypeError):
                return missing
        return d

    def anchor(keys):
        return keys[:4] if len(keys) > 4 and list(keys[:2]) == ["cv", "sections"] else keys

    same = [p for p in done if at(was, anchor(p["path"])) == at(then, anchor(p["path"]))]
    if not same:
        return None
    _patch_data(data, same)
    return _dumped(data)


def _with_patches(text: str, patches: list[dict]) -> tuple:
    """`text` with `patches` made in it, as _with_ops has it."""
    data = yaml_rt.load(text)
    if not isinstance(data, dict):
        # Empty, comments only, or caught mid-write by another program:
        # writing it back would replace the file with `null`.
        return None, None, None, [], [{"path": p.get("path") or [], "why": "no cv in this file"}
                                      for p in patches]
    before = to_plain(data)
    applied, missed = _patch_data(data, patches)
    after = to_plain(data)
    return before, after, text if _same(before, after) else _dumped(data), applied, missed


def entry_title(entry, i: int) -> str:
    """What the outline calls an entry. Kept in step with entryTitle() in the UI.

    Every RenderCV entry type keeps its headline under a different key, so this
    is a preference order rather than one lookup.
    """
    if not isinstance(entry, dict):
        return " ".join(str(entry or "").split()[:4]) or f"entry {i + 1}"
    for k in ("company", "institution", "name", "title", "label", "position",
              "bullet"):
        if entry.get(k):
            return str(entry[k])
    return f"entry {i + 1}"


def edit_text(text: str, patches: list[dict] | None = None, ops: list[dict] | None = None,
              kept: str | None = None) -> dict:
    """The edits a save asks for, made in a CV's text and nowhere else: the
    core (src-tauri/crates/core) does the reading, the writing and the
    bookkeeping. {steps: [{text, applied, missed}], kept}: a step for the
    patches and one for the ops, each from the text before it, and what a
    review should now compare with, None when that does not change."""
    steps, now = [], None
    for wanted, make in ((patches, _with_patches), (ops, _with_ops)):
        if wanted is None:
            continue
        _, _, new, applied, missed = make(text, wanted)
        steps.append({"text": new, "applied": applied if new is not None else [], "missed": missed})
        if make is _with_patches and kept is not None and applied:
            now = _mirrored(text, kept, [p for p in patches if (p.get("path") or []) in applied])
        text = text if new is None else new
    return {"steps": steps, "kept": now}


def resolve_text(before: str, now: str, ids: list[str], action: str, letter: bool = False) -> dict:
    """A document and the text its review compares with, once the units `ids`
    are kept or undone: {text, kept}."""
    if letter:
        text, kept = review.letter_resolve(letters, before, now, set(ids), action)
    else:
        text, kept = review.cv_resolve(yaml_rt, to_plain, entry_title, before, now, set(ids), action)
        _loads(text if action == "undo" else kept)
    return {"text": text, "kept": kept}


def opened(text: str) -> dict:
    """What the editor needs of a CV's text: what it says, or why it cannot
    be read, and where each block of it is."""
    try:
        data, error = yaml_rt.load(text), None
    except Exception as exc:
        data, error = None, str(exc)
    return {"data": to_plain(data) if data else None, "parse_error": error,
            "lines": line_map(data, text) if data else {}}


def read_text(text: str) -> dict:
    """What a YAML text says, for one the core's own reader is not certain
    of. Raises when it cannot be read."""
    try:
        return {"value": to_plain(yaml_rt.load(text))}
    except Exception as exc:
        raise ValueError(str(exc)) from exc


def design_text(text: str, source: str) -> dict:
    """`text` with the design block of `source`; None if it has it already."""
    data, design = yaml_rt.load(text), yaml_rt.load(source).get("design")
    if to_plain(data.get("design")) == to_plain(design):
        return {"text": None}
    data["design"] = design
    return {"text": _dumped(data)}


def locale_text(text: str, code: str) -> dict:
    """`text` printed in another language: its locale, and nothing else."""
    data = yaml_rt.load(text)
    loc = data.get("locale")
    if not isinstance(loc, dict):
        loc = data["locale"] = CommentedMap()
    loc["language"] = languages.LANGS[code][0]
    if code in languages.PRESENT:
        loc["present"] = languages.PRESENT[code]
    else:
        # Left behind from another language it would print in that one, and
        # empty RenderCV refuses the file.
        loc.pop("present", None)
    return {"text": _dumped(data)}


def translated_text(text: str, code: str) -> dict:
    """The scaffold of a translation: the locale set, the section titles
    known in that language translated, and nothing else changed. {text,
    renamed: {from: to}, kept: [titles left to translate], font}."""
    data = yaml_rt.load(text)
    cv = data.get("cv") or {}
    renamed, kept = {}, []
    secs = cv.get("sections")
    if isinstance(secs, dict):
        fresh = CommentedMap()
        for key, val in secs.items():
            title = languages.section_title(str(key), code)
            if title and title != key:
                renamed[str(key)] = title
            elif not title:
                kept.append(str(key))
            fresh[title or key] = val
        cv["sections"] = fresh
    loc = data["locale"] = CommentedMap()
    loc["language"] = languages.LANGS[code][0]
    if code in languages.PRESENT:
        loc["present"] = languages.PRESENT[code]
    out = {"text": _dumped(data), "renamed": renamed, "kept": kept, "font": None}
    # Fetched now rather than at the first render, so it is usually there by
    # the time the copy is translated.
    if cjkfonts.fetch([code]):
        _, name, mb = cjkfonts.CUTS[code]
        out["font"] = {"language": name, "mb": mb}
    return out


# Error text from RenderCV is precise but not friendly. These are the failures
# real users actually hit, with an explanation of what to do about it.
HINTS = (
    # Typst fetches a theme's icon and font packages the first time it lays
    # one out, and caches them. Offline, or behind a proxy, that first time
    # fails with a trace that says nothing a person can act on.
    ("failed to download package",
     "The page needs a font or icon package it downloads once, the first time a "
     "theme is used, and it could not be downloaded. Check your internet "
     "connection, then try again. Your CV is saved; you can keep editing it in Form "
     "or YAML meanwhile."),
    ("mapping values are not allowed",
     "A line of text contains a colon followed by a space, which YAML reads as a "
     "new field. Wrap that text in a >- block, or put it in quotes."),
    ("not a valid phone number",
     "Phone numbers are checked against real numbering plans, not just their shape. "
     "Use the full international form (e.g. +33-6-12-34-56-78) and make sure it is "
     "a number that could actually be dialled in that country."),
    # The same colon mistake inside a list of strings produces a *valid* YAML
    # dict rather than a syntax error, so it surfaces as a type complaint
    # instead. This is the form users hit most, because bullets get written
    # naturally as "Did the thing: with this result".
    ("input should be a valid string",
     "A bullet probably contains a colon followed by a space, so YAML turned it into "
     "a field instead of text. Put that bullet in quotes, or reword it to avoid the "
     "colon (an en dash reads well)."),
    ("entry type of this section",
     "The entries in this section are not all the same shape. Every entry in one "
     "section must be the same type. Look for a bullet that accidentally became "
     "a field."),
    ("not a valid email", "That email address is malformed. Check the @ and the domain."),
    ("could not find", "A referenced file is missing. Check the paths in your YAML."),
)


def friendly(error: str) -> str | None:
    """Match a hint against RenderCV's error output.

    The output is a box-drawn table, so a message is wrapped across lines and
    padded with spaces and border glyphs. Matching the raw text fails for any
    phrase long enough to wrap -- which is all the useful ones -- so flatten it
    to a single spaced line first.
    """
    flat = re.sub(r"[─-╿|]", " ", error)
    flat = re.sub(r"\s+", " ", flat).strip().lower()
    for needle, hint in HINTS:
        if needle in flat:
            return hint
    return None


def outline_of(data: dict | None) -> list[tuple[str, int]]:
    """A document's sections as (key, entry count), in the order they render."""
    cv = (data or {}).get("cv") or {}
    sections = cv.get("sections") or {}
    return [(k, len(v or [])) for k, v in sections.items()]


def block_map(result: dict, source: Path) -> tuple[dict | None, str | None]:
    """Where each section and entry of a render landed on the page.

    Best effort by design: this only makes the preview clickable, so anything
    that goes wrong -- no Typst, a source shaped unexpectedly by some theme --
    costs the click targets and nothing else. The render itself has already
    succeeded by the time this runs.
    """
    if not result.get("typ"):
        return None, "the render produced no Typst source to read"
    reasons: list = []
    try:
        outline = outline_of(to_plain(yaml_rt.load(
            source.read_text(encoding="utf-8"))))
        if not outline:
            return None, "the document has no sections to map"
        built = cv_map.build_map(Path(result["typ"]), outline, source.parent,
                                 reasons)
        if built:
            return built, None
        return None, reasons[0] if reasons else "the render could not be mapped"
    except Exception as exc:
        # Still best effort -- this costs the click targets and nothing else --
        # but it says so now rather than leaving a dead page and no trace.
        return None, f"{type(exc).__name__}: {exc}"


def _shape(result: dict, source: Path) -> dict:
    if not result.get("ok"):
        log = (result.get("log") or "render failed")[-3000:]
        return {"ok": False, "error": log, "hint": friendly(log)}
    stamp = int(time.time() * 1000)
    shaped = {
        "ok": True,
        "pages": result.get("pages"),
        "ats_words": result.get("ats_word_count"),
        "pdf": rel(Path(result["pdf"])) if result.get("pdf") else None,
        "pngs": [f"/api/asset?path={rel(Path(p))}&v={stamp}"
                 for p in result.get("png_pages", [])],
    }
    blocks, why = block_map(result, source)
    if why:
        # The page is still shown, it just cannot be clicked. Saying so beats
        # a preview that quietly stops responding.
        shaped["map_why"] = why
    if blocks and blocks.get("bands"):
        shaped["map"] = blocks["bands"]
        # The column the text sits in, so a click target can hug the writing
        # rather than stretch across the sheet.
        if blocks.get("box"):
            shaped["map_box"] = blocks["box"]
    return shaped


def output_dir(path: Path) -> Path:
    """Where a document's render lands: one place, whether the app or an AI
    client asked for it. The core knows it too (pages_of in drawing.rs)."""
    if path.parent.name in ("profile", "letters"):
        return ctx.workspace / "assets" / path.stem
    return path.parent / "output"


def render(path: Path) -> dict:
    return _shape(render_file(path, output_dir(path)), path)


def last_pdf(path: Path) -> Path | None:
    """The newest PDF in this document's output folder, whatever its age.

    A CV and a letter of the same name share the folder (profile/x.yaml and
    letters/x.md both render to assets/x), so each takes only its own kind.
    """
    out = output_dir(path)
    letter = is_letter(path)
    pdfs = [f for f in out.glob("*.pdf") if letters.is_output(f) == letter]
    return max(pdfs, key=lambda f: f.stat().st_mtime, default=None)


def current_pdf(path: Path) -> tuple[Path | None, dict | None]:
    """The PDF for this document as it now stands, rendering it if the one on
    disk is older than the YAML. Returns (pdf, None) or (None, failed render)."""
    pdf = last_pdf(path)
    if pdf and pdf.stat().st_mtime >= path.stat().st_mtime:
        return pdf, None
    r = render(path)
    if not r.get("ok"):
        return None, r
    return ctx.workspace / r["pdf"], None


def ats_report(path: Path, job: dict | None = None, posting: str | None = None) -> dict:
    """What an ATS reads from this CV's PDF, and how it meets a posting.

    The posting is the one pasted, else that of `job`, the application the CV
    is checked for. No posting is not an error: the parsing checks stand on
    their own.
    """
    pdf, failed = current_pdf(path)
    if pdf is None:
        return {"ok": False, "error": (failed or {}).get("hint") or
                "The CV did not render, so there is no PDF to read."}
    try:
        pages = ats.pdf_text(pdf)
    except Exception as exc:
        return {"ok": False, "error": f"Could not read the PDF: {exc}"}
    data = to_plain(yaml_rt.load(path.read_text(encoding="utf-8"))) or {}
    text = "\n".join(pages)
    out = {"ok": True, "pdf": rel(pdf), "pages": len(pages),
           "words": len(text.split()), "text": text[:8000],
           "checks": ats.parse_checks(pages, data), "against": None,
           "keywords": None}
    # An empty posting is a choice ("check it against nothing"), not an
    # absence, so only None falls back to the application.
    if posting is not None:
        source, company = posting.strip(), None
        if source:
            out["against"] = {"pasted": True, "has_posting": True}
    else:
        source, company = (job or {}).get("description"), (job or {}).get("company")
        if job:
            out["against"] = {"job_id": job["id"], "company": company,
                              "title": job.get("title"), "has_posting": bool(source)}
    if source:
        out["keywords"] = ats.match(ats.keywords(source, company), text)
    # Where the job is does not depend on which posting it is checked against.
    if job and (data.get("cv") or {}).get("photo") and photo_unusual(job):
        out["checks"].append({
            "id": "photo", "level": "warn",
            "title": "A photo, for a posting where CVs usually have none",
            "detail": "This application is in the UK, the US or Ireland, where "
                      "recruiters usually ask for CVs without a photo, and some "
                      "systems set aside CVs that have one. Turn it off for this "
                      "CV with the Photo chip in the editor."})
    return out


# Where recruiters usually ask for CVs without a photo, read from where the
# job is. Only the application's own location fields: a posting that merely
# mentions London is not evidence.
PHOTO_UNUSUAL = re.compile(
    r"(?i)\b(united kingdom|uk|u\.k\.|england|scotland|wales|northern ireland|"
    r"london|manchester|edinburgh|glasgow|bristol|cambridge, uk|united states|usa|"
    r"u\.s\.a?\.?|us|new york|san francisco|seattle|boston|austin|chicago|"
    r"los angeles|ireland|dublin|cork)\b")


def photo_unusual(job: dict) -> bool:
    where = " ".join(str(job.get(k) or "") for k in ("country", "location"))
    return bool(PHOTO_UNUSUAL.search(where))


def _empty(folder: Path) -> None:
    for stale in folder.iterdir() if folder.is_dir() else ():
        try:
            stale.unlink()
        except OSError:     # a folder, or open in another program
            pass


# One preview at a time, and one theme tile: each run writes the same scratch
# file and clears the same folder, so one landing while another waited for
# the renderer took the other's file, or its pages, from under it.
_PREVIEW_LOCK = threading.Lock()
_THEME_LOCK = threading.Lock()


def _draw(path: Path, name: str, text: str, out: Path, shape):
    """Render `text` as if it were in `path`, in a scratch file beside it:
    RenderCV looks for a `fonts/` folder relative to the file it is given, and
    anywhere else a custom font would silently be dropped. What was in `out`
    is cleared first, or stale pages would stay for anything that looks."""
    tmp = path.parent / (name + path.suffix)
    try:
        tmp.write_text(text, encoding="utf-8")
        _empty(out)
        return shape(render_file(tmp, out), tmp)
    finally:
        tmp.unlink(missing_ok=True)


def _patched(path: Path, text: str | None, patches: list[dict] | None) -> str:
    text = path.read_text(encoding="utf-8") if text is None else text
    return (_with_patches(text, patches)[2] or text) if patches else text


def preview(path: Path, text: str | None = None, patches: list[dict] | None = None) -> dict:
    """Render unsaved editor content without writing to the user's file: the
    YAML tab sends its text, the form its edits to the saved one."""
    with _PREVIEW_LOCK:
        return _draw(path, ".cvstudio-preview", _patched(path, text, patches),
                     ctx.workspace / "assets" / ".preview", _shape)


def theme_preview(path: Path, theme: str, patches: list[dict] | None = None) -> dict:
    """Page one of this document in another theme, for the Design screen.

    The theme picker shows the document you are designing rather than a sample,
    so each tile is a real render. It gets its own folder per theme: the live
    preview clears its scratch folder on every run, and a tile that shared it
    would take the page you are looking at down with it.
    """
    if theme not in available_themes():
        raise ValueError(f"Unknown theme: {theme}")
    text = _patched(path, None, [*(patches or []), {"path": ["design", "theme"], "value": theme}])
    stem = re.sub(r"[^A-Za-z0-9_-]+", "-", path.stem) or "doc"
    with _THEME_LOCK:
        result = _draw(path, ".cvstudio-theme", text,
                       ctx.workspace / "assets" / ".themes" / stem / theme, lambda r, _: r)
    pngs = result.get("png_pages") or []
    if not result.get("ok") or not pngs:
        return {"ok": False, "theme": theme}
    return {"ok": True, "theme": theme, "pages": result.get("pages"),
            "png": f"/api/asset?path={rel(Path(pngs[0]))}&v={int(time.time() * 1000)}"}


def available_themes() -> list[str]:
    """Themes RenderCV actually ships, asked at runtime rather than hardcoded.

    The docs list five; v2.8 ships nine. Reading the real list means the app
    does not go stale when RenderCV adds one.
    """
    try:
        from rendercv.schema.models.design.built_in_design import available_themes as at
        builtin = list(at)
    except Exception:
        builtin = list(THEMES)
    # CV Studio's own themes first: they are the ones made to look finished.
    return [t for t in themes.DEFAULTS if t not in builtin and t not in themes.HIDDEN] + builtin


def _unwrap(spec: dict) -> dict:
    """Collapse Optional[...] / anyOf into the one meaningful variant."""
    for v in spec.get("anyOf", [spec]):
        if v.get("type") != "null":
            return v
    return spec


def _describe(spec: dict, defs: dict, path: list, group: str, depth: int = 0) -> list[dict]:
    """Turn one schema property into UI field descriptors.

    Nested models (font_family, font_size) are flattened one level so every
    setting reachable in the YAML is reachable in the interface.
    """
    v = _unwrap(spec)
    default = spec.get("default", v.get("default"))
    ref = v.get("$ref")
    target = defs.get(ref.split("/")[-1], {}) if ref else {}
    name = ref.split("/")[-1] if ref else ""

    if target.get("enum") or v.get("enum"):
        return [{"path": path, "kind": "enum",
                 "options": target.get("enum") or v.get("enum"), "default": default}]
    if "TypstDimension" in name:
        return [{"path": path, "kind": "dimension", "default": default}]
    if target.get("properties") and depth < 1:
        out = []
        for k, sub in target["properties"].items():
            out += _describe(sub, defs, path + [k], group, depth + 1)
        return out
    t = v.get("type") or target.get("type")
    if t == "boolean":
        return [{"path": path, "kind": "bool", "default": bool(default)}]
    if t == "array":
        return [{"path": path, "kind": "list", "default": default or []}]
    if group == "colors" or (isinstance(default, str) and default.startswith("rgb(")):
        return [{"path": path, "kind": "color", "default": default}]
    if t in ("integer", "number"):
        return [{"path": path, "kind": "number", "default": default}]
    return [{"path": path, "kind": "text", "default": default}]


def design_schema(theme: str) -> dict:
    """Every design option for a theme, described well enough to build a UI from."""
    try:
        if theme in themes.DEFAULTS:
            # One of CV Studio's: classic's options, with the theme's own
            # defaults, so they do not read as changes you made.
            sch = themes.theme_classes()[theme].model_json_schema()
        else:
            from rendercv.schema.models.design.built_in_design import built_in_design_adapter
            sch = built_in_design_adapter.json_schema()
    except Exception as exc:
        return {"groups": [], "themes": available_themes(), "error": str(exc)}

    defs = sch.get("$defs", {})
    branch = sch if theme in themes.DEFAULTS else None
    for b in sch.get("oneOf", []) if branch is None else []:
        model = defs.get(b.get("$ref", "").split("/")[-1], {})
        if (model.get("properties", {}).get("theme", {}) or {}).get("const") == theme:
            branch = model
            break
    if branch is None:
        return {"groups": [], "themes": available_themes()}

    groups = []
    for gname, gspec in branch.get("properties", {}).items():
        if gname == "theme":
            continue
        v = _unwrap(gspec)
        ref = v.get("$ref")
        model = defs.get(ref.split("/")[-1], {}) if ref else {}
        fields = []
        for fname, fspec in (model.get("properties") or {}).items():
            fields += _describe(fspec, defs, [gname, fname], gname)
        # Forced off at render time (cv_render.FORCED), so a switch for it
        # would be a control that does nothing.
        fields = [f for f in fields if f["path"] != ["page", "show_top_note"]]
        own = themes.DEFAULTS.get(theme)
        for f in fields if own else []:
            node = own
            for k in f["path"]:
                node = node.get(k) if isinstance(node, dict) else None
            if node is not None and not isinstance(node, dict):
                f["default"] = node
        if fields:
            groups.append({"name": gname, "fields": fields})
    return {"groups": groups, "themes": available_themes()}


def _font_folder() -> Path | None:
    try:
        import rendercv_fonts
        return Path(rendercv_fonts.__file__).resolve().parent
    except Exception:
        return None


def options() -> dict:
    """What a CV can be drawn with. The core serves the font files itself, for
    the form's font picker to show each in its own letters."""
    folder = _font_folder()
    # Font Awesome is an icon set used for the contact-line glyphs, not a
    # body typeface -- offering it in a font picker would only produce an
    # unreadable CV.
    names = sorted(d.name for d in folder.iterdir() if d.is_dir() and not d.name.startswith("_")
                   and "awesome" not in d.name.lower()) if folder else []
    return {"themes": available_themes(), "page_sizes": PAGE_SIZES,
            "fonts": names or ["Source Sans 3", "Lato", "Open Sans", "Roboto", "EB Garamond"],
            "font_folder": str(folder) if folder else None}
