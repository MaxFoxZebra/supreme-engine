"""Keeping or undoing part of what an AI client changed in a document.

The core (src-tauri/crates/core/src/review.rs) keeps the text a document had
before the client started, compares the two, and shows the differences as
units a person would decide about: a paragraph of a letter, a line of its
header, one entry of a CV, one field of its header, a section added or
removed. Here the chosen units are moved across, in text whose comments
survive: undoing one puts the document back for that unit only, and keeping
one folds it into the kept text, so it stops being shown. Units are aligned
here exactly as they are there, since an id is a place in the alignment.
"""

from __future__ import annotations

import copy
import difflib
import io
import json
import re


def align(bkeys: list, akeys: list, same) -> list[tuple[str, int | None, int | None]]:
    """(tag, before index, after index) for every item of either side, in
    order. tag is eq, chg, ins or del. Items are matched on their key; a
    matched pair whose content differs is chg, and a replaced run is paired
    off item by item, so an edited paragraph reads as edited rather than as
    one deleted and another added."""
    ops: list = []
    sm = difflib.SequenceMatcher(None, bkeys, akeys, autojunk=False)
    for tag, i1, i2, j1, j2 in sm.get_opcodes():
        if tag == "equal":
            for k in range(i2 - i1):
                ops.append(("eq" if same(i1 + k, j1 + k) else "chg", i1 + k, j1 + k))
        elif tag == "replace":
            n = min(i2 - i1, j2 - j1)
            for k in range(n):
                ops.append(("chg", i1 + k, j1 + k))
            for k in range(i1 + n, i2):
                ops.append(("del", k, None))
            for k in range(j1 + n, j2):
                ops.append(("ins", None, k))
        elif tag == "delete":
            for k in range(i1, i2):
                ops.append(("del", k, None))
        else:
            for k in range(j1, j2):
                ops.append(("ins", None, k))
    return ops


def _rebuild(ops, before: list, after: list, chosen: set, side: str) -> list:
    """One side of an aligned list with the chosen units moved across.

    side "doc": the document, with the chosen units undone.
    side "base": the kept text, with the chosen units kept.
    """
    out = []
    for n, (tag, bi, ai) in enumerate(ops):
        pick = n in chosen
        if side == "doc":
            if tag == "eq" or (tag == "chg" and not pick) or (tag == "ins" and not pick):
                out.append(after[ai])
            elif tag in ("chg", "del") and pick:
                out.append(before[bi])
        else:
            if tag == "eq" or (tag == "chg" and not pick) or (tag == "del" and not pick):
                out.append(before[bi])
            elif tag in ("chg", "ins") and pick:
                out.append(after[ai])
    return out


# --------------------------------------------------------------------------
# Letters
# --------------------------------------------------------------------------

def _chunks(body: str) -> list[str]:
    return [c.strip("\n") for c in re.split(r"\n\s*\n", (body or "").strip()) if c.strip()]


def chunk_key(chunk: str) -> str:
    """A paragraph as the page prints it: its line breaks are not a change."""
    lines = [l.strip() for l in chunk.split("\n") if l.strip()]
    if all(re.match(r"^[-*•]\s+", l) for l in lines):
        return "\n".join("- " + re.sub(r"^[-*•]\s+", "", l) for l in lines)
    return " ".join(lines)


def letter_resolve(letters, before: str, now: str, ids: set, action: str) -> tuple[str, str]:
    """(new document text, new kept text) with `ids` kept or undone."""
    bm, bb = letters.parse(before)
    am, ab = letters.parse(now)
    bm, am = dict(bm), dict(am)
    for uid in ids:
        if uid.startswith("meta:"):
            k = uid[5:]
            if action == "undo":
                am[k] = copy.deepcopy(bm.get(k))
            else:
                bm[k] = copy.deepcopy(am.get(k))
    bc, ac = _chunks(bb), _chunks(ab)
    bk, ak = [chunk_key(c) for c in bc], [chunk_key(c) for c in ac]
    ops = align(bk, ak, lambda i, j: bk[i] == ak[j])
    chosen = {int(u[5:]) for u in ids if u.startswith("body:")}
    if action == "undo":
        ac = _rebuild(ops, bc, ac, chosen, "doc")
    else:
        bc = _rebuild(ops, bc, ac, chosen, "base")
    return (letters.dump(am, "\n\n".join(ac)), letters.dump(bm, "\n\n".join(bc)))


# --------------------------------------------------------------------------
# CVs
# --------------------------------------------------------------------------

def _entry_key(entry, i: int, entry_title) -> str:
    if isinstance(entry, dict):
        return "t:" + entry_title(entry, i)
    return "s:" + json.dumps(entry, sort_keys=True, default=str)


def _sections(data) -> dict:
    cv = (data or {}).get("cv") or {}
    s = cv.get("sections") if isinstance(cv, dict) else None
    return s if isinstance(s, dict) else {}


def _entry_ops(bl: list, al: list, entry_title):
    bk = [_entry_key(e, i, entry_title) for i, e in enumerate(bl)]
    ak = [_entry_key(e, i, entry_title) for i, e in enumerate(al)]
    return align(bk, ak, lambda i, j: bl[i] == al[j])


def _set(mapping, key, value, order=None) -> None:
    """Set or remove `key`. One put back goes where it stood in `order`,
    the side it comes from: after the nearest key before it that is still
    there, not at the end (a section undone would move below the others)."""
    if value is None:
        if key in mapping:
            del mapping[key]
        return
    keys = list(order or [])
    if key in mapping or key not in keys or not hasattr(mapping, "insert"):
        mapping[key] = copy.deepcopy(value)
        return
    here = list(mapping)
    pos = next((here.index(k) + 1 for k in reversed(keys[:keys.index(key)]) if k in here), 0)
    mapping.insert(pos, key, copy.deepcopy(value))


def cv_resolve(yaml_rt, to_plain, entry_title, before: str, now: str, ids: set,
               action: str) -> tuple[str, str]:
    """(new document text, new kept text), through ruamel so the comments in
    both survive."""
    doc = yaml_rt.load(now)
    base = yaml_rt.load(before)
    src, dst = (base, doc) if action == "undo" else (doc, base)
    pdoc, pbase = to_plain(doc), to_plain(base)
    by_section: dict[str, set] = {}
    for uid in ids:
        kind, _, rest = uid.partition(":")
        if kind == "top":
            _set(dst, rest, src.get(rest), src)
        elif kind == "cv":
            _set(dst["cv"], rest, (src.get("cv") or {}).get(rest), src.get("cv"))
        elif kind == "sec":
            if dst["cv"].get("sections") is None:
                dst["cv"]["sections"] = {}
            _set(dst["cv"]["sections"], rest, _sections(src).get(rest), _sections(src))
        elif kind == "ent":
            name, _, n = rest.rpartition(":")
            by_section.setdefault(name, set()).add(int(n))
    for name, chosen in by_section.items():
        bl, al = _sections(pbase).get(name) or [], _sections(pdoc).get(name) or []
        ops = _entry_ops(bl, al, entry_title)
        rb, ra = list(_sections(base).get(name) or []), list(_sections(doc).get(name) or [])
        side = "doc" if action == "undo" else "base"
        items = [copy.deepcopy(x) for x in _rebuild(ops, rb, ra, chosen, side)]
        target = doc if action == "undo" else base
        seq = _sections(target).get(name)
        if seq is None:
            continue
        del seq[:]
        seq.extend(items)
        # A section with nothing in it cannot be typed, so it does not render.
        if not len(seq):
            del target["cv"]["sections"][name]

    def dump(d) -> str:
        buf = io.StringIO()
        yaml_rt.dump(d, buf)
        return buf.getvalue()
    return dump(doc), dump(base)
