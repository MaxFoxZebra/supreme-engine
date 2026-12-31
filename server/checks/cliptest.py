"""Save to CV Studio: the bookmark finds the app at a fixed address, and says
so when it cannot.

    python checks/cliptest.py
"""

from __future__ import annotations

import re

from app import App, Checks

check = Checks("bookmark")


def main() -> int:
    with App() as app:
        clip = app.get("/api/clip")
        bm = clip["bookmarklet"]
        check("the bookmark is one line of script", bm.startswith("javascript:") and "\n" not in bm)
        check("with nothing a browser would cut it at", "#" not in bm and not re.search(r"%(?![0-9A-F]{2})", bm))
        check("pointing at the fixed port", app.clip.removeprefix("http://") in bm)
        check("reading the job the page describes", "JobPosting" in bm and "ld+json" in bm)
        check("the app listens there", clip["ok"], clip)
        page = app.ask("GET", "/clip", url=app.clip).text
        check("and serves the bookmark's window", "Save to CV Studio" in page and "cvstudio-clip-ready" in page)
        check("with nothing left to fill in", "__API_TOKEN__" not in page and "__PREFS__" not in page)
        check("which reads the posting from its link when the page gives little",
              "/api/posting?url=" in page and "words<120" in page)
        with App(env={"CVSTUDIO_CLIP_PORT": app.env["CVSTUDIO_CLIP_PORT"]}) as second:
            clip = second.get("/api/clip")
            check("a second copy says the port is taken", not clip["ok"] and "in use" in clip["why"], clip)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
