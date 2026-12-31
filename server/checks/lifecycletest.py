"""The application lifecycle is one table (tracker/lifecycle.rs in the core),
and every place that names a status agrees with it.

    python checks/lifecycletest.py

The table's own rules are the core's tests. Here: the interface has a name, a
colour and a translation for every status there is, and keeps no list of its
own; the view in the chat likewise.
"""

from __future__ import annotations

import re
import sys

from app import SERVER, App, Checks

sys.path.insert(0, str(SERVER / "i18n"))
from catalogue import C  # noqa: E402

check = Checks("lifecycle")


def js_map(src: str, opener: str) -> dict[str, str]:
    """The `key: "value"` pairs of the object literal that follows `opener`."""
    at = src.index(opener) + len(opener)
    return dict(re.findall(r'(\w+)\s*:\s*"([^"]*)"', src[at:src.index("}", at)]))


def main() -> int:
    with App() as app:
        table = app.get("/api/jobs")["lifecycle"]
        labels = {n["label"] for n in app.get("/api/funnel")["nodes"]}
        job = app.post("/api/jobs", {"company": "Acme", "title": "SRE", "status": "applied"})
        now = app.post("/api/jobs/update", {"id": job["id"], "status": "rejected_interviewing"})
        check("a move that is not usual is still saved, with its history",
              [h["status"] for h in now["status_history"]] == ["applied", "rejected_interviewing"], now)
    every, live = set(table["next"]), set(table["live"])

    js = "\n".join(p.read_text(encoding="utf-8") for p in sorted((SERVER / "static" / "js").glob("*.js")))
    pretty = js_map(js, "const map={")
    tone = js_map(js, "const STATUS_TONE={")
    view = js_map((SERVER / "static" / "mcp-jobs.html").read_text(encoding="utf-8"), "const LABEL = {")
    check("the app has a name for every status", set(pretty) == every, every ^ set(pretty))
    check("and a colour", set(tone) == every, every ^ set(tone))
    check("the view in the chat has a name for each too", set(view) == every, every ^ set(view))
    check("nothing over is coloured as in play, and nothing in play as over",
          all((tone[s] in ("waiting", "live", "offer")) == (s in live) for s in every - {"pending"}), tone)
    check("the app keeps no list of its own of what is live or over",
          not re.search(r'(DEAD_ST|LIVE_ST|IV_STATUSES)\s*=\s*new Set\(\[', js))
    check("and reads the lifecycle that comes with the applications", "adoptLifecycle(d)" in js)
    missing = sorted(v for v in {*pretty.values(), *labels} if v not in C)
    check("every name the app shows for one is translated", not missing, missing)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
