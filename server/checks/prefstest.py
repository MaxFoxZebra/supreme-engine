"""Preferences: kept in a file beside the app, and handed to the page.

    python checks/prefstest.py
"""

from __future__ import annotations

import json

from app import App, Checks

check = Checks("preference")


def main() -> int:
    with App() as app:
        file = app.data / "prefs.json"
        prefs = lambda: json.loads(file.read_text(encoding="utf-8"))
        page = lambda: app.ask("GET", f"/?token={app.token}").text
        check("nothing saved yet", not file.exists() and "var _p=null" in page())
        app.post("/api/prefs", {"set": {"appearance": "dark", "tz": "Europe/Paris"}})
        app.post("/api/prefs", {"set": {"notify": True}})
        check("changes merge", prefs() == {"appearance": "dark", "tz": "Europe/Paris", "notify": True}, prefs())
        app.post("/api/prefs", {"replace": {"ui_lang": "fr"}})
        check("replace swaps them all", prefs() == {"ui_lang": "fr"}, prefs())
        check("the page carries them", 'var _p={"ui_lang":' in page())
        app.post("/api/prefs", {"set": {"x": "</script><b>"}})
        check("a value cannot close the script", "</script><b>" not in page())
        check("nothing of them is in the workspace", not list(app.ws.rglob("prefs*")))
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
