"""A company's logo, from its own website, when an AI client asks for it."""

from __future__ import annotations

import re
import urllib.request
from html.parser import HTMLParser
from urllib.parse import urljoin, urlparse

from .context import ctx, rel

# Fetching one is shaped so that it tells nobody anything new: it goes to the
# company's own website, which the model was given, and to wherever that page
# says its icon lives (often the company's own CDN) -- no logo service, no
# search engine, nothing that would learn the list of places you are applying
# to. The app's interface never calls it; only the MCP server
# does, when a model asks.
def _logo_stem(company: str) -> str:
    return "".join(c for c in company.lower() if c.isalnum() or c in "-_") or "logo"


def _store_logo(company: str, data: bytes, ext: str) -> dict:
    dest = ctx.workspace / "assets" / "logos" / f"{_logo_stem(company)}{ext}"
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(data)
    return {"ok": True, "logo": dest.name, "path": rel(dest),
            "kb": round(dest.stat().st_size / 1024, 1)}


LOGO_MAX = 512 * 1024
PAGE_MAX = 1536 * 1024
UA = "Mozilla/5.0 (compatible; CV Studio logo fetch)"


def _site(website: str) -> str:
    raw = (website or "").strip()
    if not raw:
        raise ValueError("No website given.")
    u = urlparse(raw if "://" in raw else "https://" + raw)
    host = (u.hostname or "").lower()
    if u.scheme not in ("http", "https") or "." not in host:
        raise ValueError(f"{website!r} is not a website.")
    return f"{u.scheme}://{host}{f':{u.port}' if u.port else ''}/"


def _fetch(url: str, limit: int) -> bytes:
    if urlparse(url).scheme not in ("http", "https"):
        raise ValueError("not http")
    req = urllib.request.Request(url, headers={"User-Agent": UA, "Accept": "*/*"})
    with urllib.request.urlopen(req, timeout=8) as r:  # noqa: S310 -- scheme checked
        body = r.read(limit + 1)
    if len(body) > limit:
        raise ValueError("too large")
    return body


def _image_ext(data: bytes) -> str | None:
    """What an image is, from its bytes. A server's Content-Type is a guess."""
    if data.startswith(b"\x89PNG\r\n\x1a\n"):
        return ".png"
    if data.startswith(b"\xff\xd8\xff"):
        return ".jpg"
    if data[:6] in (b"GIF87a", b"GIF89a"):
        return ".gif"
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return ".webp"
    if data[:4] == b"\x00\x00\x01\x00":
        return ".ico"
    head = data[:2048].lstrip().lower()
    if head.startswith(b"<svg") or (head.startswith(b"<?xml") and b"<svg" in head):
        # Drawn in an <img>, where a script cannot run, but also reachable as
        # a page in its own right. Refuse anything that could do something.
        low = data.lower()
        if re.search(rb"<script|<foreignobject|\son[a-z]+\s*=|javascript:", low):
            return None
        return ".svg"
    return None


def _icon_links(html: str, root: str) -> list[tuple[int, str]]:
    """Every icon the page declares, scored so the best logo comes first."""
    found: list[tuple[int, str]] = []

    class P(HTMLParser):
        def handle_starttag(self, tag, attrs):
            if tag != "link":
                return
            a = {k: (v or "") for k, v in attrs}
            rel_ = a.get("rel", "").lower()
            href = a.get("href")
            if not href or "icon" not in rel_ or "mask" in rel_:
                return
            sizes = [int(x) for x in re.findall(r"(\d+)x\d+", a.get("sizes", ""))]
            if href.lower().split("?")[0].endswith(".svg") or "svg" in a.get("type", ""):
                score = 1000
            elif "apple-touch-icon" in rel_:
                score = max(sizes or [180])
            else:
                score = max(sizes or [32])
            found.append((score, urljoin(root, href)))

    try:
        P().feed(html)
    except Exception:
        pass
    return found


def fetch_logo(company: str, website: str) -> dict:
    """Find the company's icon on its own website and store it as its logo."""
    root = _site(website)
    tried: list[str] = []
    candidates: list[tuple[int, str]] = []
    try:
        page = _fetch(root, PAGE_MAX).decode("utf-8", errors="replace")
        candidates += _icon_links(page, root)
    except Exception as exc:
        tried.append(f"{root} ({type(exc).__name__})")
    candidates += [(150, root + "apple-touch-icon.png"), (16, root + "favicon.ico")]
    seen: set[str] = set()
    for _, url in sorted(candidates, key=lambda c: -c[0]):
        if url in seen:
            continue
        seen.add(url)
        try:
            data = _fetch(url, LOGO_MAX)
        except Exception as exc:
            tried.append(f"{url} ({type(exc).__name__})")
            continue
        ext = _image_ext(data)
        if ext:
            saved = _store_logo(company, data, ext)
            saved["from"] = url
            return saved
        tried.append(f"{url} (not an image)")
    raise ValueError(f"No usable logo on {urlparse(root).hostname}. Tried: " +
                     "; ".join(tried[:6]))
