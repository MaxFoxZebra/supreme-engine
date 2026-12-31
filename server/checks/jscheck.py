"""Syntax-check every script in the served page with node, before anything runs.

    python checks/jscheck.py

The interface is one HTML string with the scripts inline, so a stray quote in
one of them leaves a page that loads and then does nothing, which no Python
check notices. node --check reads each script the way the browser would.
"""

from __future__ import annotations

import re
import urllib.parse
import subprocess
import sys
import tempfile
from pathlib import Path

from app import SERVER as HERE
from app import App


def main() -> int:
    inline = lambda page: re.findall(r"<script(?![^>]*\ssrc=)[^>]*>(.*?)</script>", page, re.S)
    with App() as app:
        # The interface, the API's reference, and the window of Save to CV
        # Studio with the bookmark that opens it.
        pages = [inline(app.ask("GET", path).text) for path in ("/", "/api/docs")]
        pages.append(inline(app.ask("GET", "/clip", url=app.clip).text))
        bookmark = app.get("/api/clip")["bookmarklet"]
    if not all(pages):
        print("  FAIL  a page came with no script in it")
        return 1
    scripts = [s for page in pages for s in page]
    # The views an AI client shows (MCP Apps): one file each, script inline.
    for view in sorted((HERE / "static").glob("mcp-*.html")):
        scripts += re.findall(r"<script>(.*?)</script>", view.read_text(encoding="utf-8"), re.S)
    scripts.append(urllib.parse.unquote(bookmark[len("javascript:"):]))
    bad = 0
    with tempfile.TemporaryDirectory() as tmp:
        for i, body in enumerate(scripts):
            f = Path(tmp) / f"script-{i}.js"
            f.write_text(body, encoding="utf-8")
            r = subprocess.run(["node", "--check", str(f)], capture_output=True, text=True)
            ok = r.returncode == 0
            print(f"  {'ok  ' if ok else 'FAIL'}  inline script {i + 1} of {len(scripts)}"
                  f" ({len(body) // 1024} KB)")
            if not ok:
                bad += 1
                print("        " + r.stderr.strip().replace("\n", "\n        ")[:1200])
    for f in sorted([*(HERE / "static").glob("*.js"), *(HERE / "static" / "js").glob("*.js")]):
        if f.name.endswith(".min.js"):
            continue
        rel = f.relative_to(HERE).as_posix()
        r = subprocess.run(["node", "--check", str(f)], capture_output=True, text=True)
        print(f"  {'ok  ' if r.returncode == 0 else 'FAIL'}  {rel}")
        bad += r.returncode != 0
    # Verify every linked script in index.html executes cleanly in load order
    # (catches cross-file hoisting / TDZ errors before a browser ever opens).
    load_probe = r"""
const fs = require("fs"), vm = require("vm"), path = require("path");
const staticDir = process.argv[1];
const html = fs.readFileSync(path.join(staticDir, "index.html"), "utf8");
const scripts = [...html.matchAll(/<script\s+src="\/static\/([^"]+)"/g)].map(m => m[1]);
const makeEl = () => new Proxy({
  style: { setProperty(){}, removeProperty(){} }, dataset: {},
  classList: { add(){}, remove(){}, toggle(){}, contains(){ return false } },
  addEventListener(){}, removeEventListener(){}, setAttribute(){}, getAttribute(){ return null },
  querySelector(){ return makeEl() }, querySelectorAll(){ return [] },
  closest(){ return null }, append(){}, prepend(){}, remove(){}, insertAdjacentHTML(){},
  getBoundingClientRect(){ return { left:0, top:0, width:1000, height:800 } },
  children: [], childNodes: [], value: "", textContent: "", innerHTML: "", hidden: false, disabled: false,
}, { get(t, k){ return k in t ? t[k] : undefined } });
function HTMLInputElement() {}
Object.defineProperty(HTMLInputElement.prototype, "value", { get(){ return "" }, set(){}, configurable: true });
const ctx = {
  console, setTimeout: () => 1, clearTimeout(){}, setInterval: () => 1, clearInterval(){},
  requestAnimationFrame: () => 1, cancelAnimationFrame(){}, addEventListener(){}, removeEventListener(){},
  location: { search: "", hash: "", pathname: "/", origin: "http://127.0.0.1:8750", href: "http://127.0.0.1:8750/" },
  history: { replaceState(){}, pushState(){} },
  navigator: { language: "en-US", platform: "MacIntel", userAgent: "Mac" },
  localStorage: { getItem(){ return null }, setItem(){} },
  sessionStorage: { getItem(){ return null }, setItem(){}, removeItem(){} },
  MutationObserver: class { observe(){} disconnect(){} },
  ResizeObserver: class { observe(){} disconnect(){} },
  HTMLInputElement, Node: { ELEMENT_NODE: 1, TEXT_NODE: 3 },
  NodeFilter: { SHOW_ELEMENT: 1, SHOW_TEXT: 4, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 },
  Intl, URL, URLSearchParams, Date, Math, JSON, Object, Array, Map, Set, RegExp, Error, Promise,
  Number, String, Boolean, parseInt, parseFloat, isNaN, encodeURIComponent, decodeURIComponent,
  API_TOKEN: "t", CVS_PREFS: {}, studioError(){},
  document: {
    documentElement: makeEl(), body: makeEl(), head: makeEl(),
    querySelector(){ return makeEl() }, querySelectorAll(){ return [] },
    getElementById(){ return makeEl() }, createElement(){ return makeEl() },
    createTreeWalker(){ return { nextNode(){ return null } } }, addEventListener(){}, hidden: false,
  },
  fetch: () => new Promise(() => {}), matchMedia: () => ({ matches: false, addEventListener(){} }),
};
ctx.window = ctx; ctx.self = ctx; ctx.globalThis = ctx; ctx.parent = ctx;
vm.createContext(ctx);
for (const s of scripts) {
  vm.runInContext(fs.readFileSync(path.join(staticDir, s), "utf8"), ctx, { filename: s });
}
"""
    r = subprocess.run(["node", "-e", load_probe, str(HERE / "static")], capture_output=True, text=True)
    ok = r.returncode == 0
    print(f"  {'ok  ' if ok else 'FAIL'}  static/js load order (all linked scripts)")
    if not ok:
        bad += 1
        print("        " + r.stderr.strip().replace("\n", "\n        ")[:1200])
    print()
    print(f"{bad} script(s) do not parse" if bad else "every script parses")
    return 1 if bad else 0


if __name__ == "__main__":
    raise SystemExit(main())
