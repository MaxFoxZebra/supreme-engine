"""CV Studio's own pages inside an AI client's conversation (open_studio).

    python checks/bridgetest.py

The MCP server serves the interface itself, on a loopback port with a key of
its own. Checked here: the key never reaches the model, the page and its
files are served and nothing else is without the key, what the AI changes is
the AI's and what you change in the page is yours, in the edits and in the
history, and it all stops with the connector.
"""

from __future__ import annotations

import json
import time
import urllib.parse

from app import App, Checks

check = Checks("side panel")
CV = "profile/my-cv.yaml"


def main() -> int:
    with App() as app:
        with app.mcp(views=True) as ai:
            view = ai.c.send("resources/read", {"uri": "ui://cv-studio/studio.html"})["result"]["contents"][0]
            frames = view["_meta"]["ui"]["csp"]["frameDomains"]
            check("the view may frame one address on this computer", len(frames) == 1, frames)
            r = ai.call("open_studio", path=CV)
            url = (r.get("structuredContent") or {}).get("url") or ""
            check("open_studio opens it", not r.get("isError") and url, r)
            check("the key stays out of what the model reads", "token=" not in json.dumps(r["content"]), r["content"])
            at = urllib.parse.urlsplit(url)
            origin, key = f"{at.scheme}://{at.netloc}", urllib.parse.parse_qs(at.query)["token"][0]
            check("at the address it said", origin == frames[0], origin)

            ask = lambda method, path, body=None, key=None: app.ask(
                method, path, body, {"X-API-Key": key, "Origin": origin}, origin)
            r = ask("GET", "/api/state")
            check("without the key, nothing", r.status == 401, r.status)
            r = app.ask("GET", url.removeprefix(origin), headers={"X-API-Key": None}, url=origin)
            check("the page", r.status == 200 and "/static/js/core.js" in r.text, r.status)
            got = [ask("GET", f"/static/{f}").status for f in ("css/tokens.css", "js/core.js")]
            check("and its styles and scripts", got == [200, 200], got)

            r = ai.call("edit_cv_fields", path=CV, edits=[{"path": ["cv", "headline"], "value": "Staff Engineer"}])
            check("the AI edits the CV", not r.get("isError"), r)
            r = ask("POST", "/api/save", {"path": CV, "patches": [
                {"path": ["cv", "location"], "value": "Paris, France"}]}, key)
            check("and you do, in the page", r.status == 200, r.text[:300])
            edits = json.loads((app.ws / ".cvstudio-edits.json").read_text(encoding="utf-8"))["docs"][CV]["edits"]
            by = {".".join(map(str, e["field"])): e["by"] for e in edits}
            check("each edit has its author", by.get("cv.headline") == "claude" and by.get("cv.location") == "you", by)
            whos = [v["who"] for v in ask("GET", f"/api/history?path={CV}", key=key).json["versions"]]
            check("and each version", {"claude", "you"} <= set(whos), whos)

        gone = False
        for _ in range(40):
            try:
                app.ask("GET", "/api/pulse", url=origin)
                time.sleep(0.1)
            except OSError:
                gone = True
                break
        check("it goes when the client closes its connector", gone)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
