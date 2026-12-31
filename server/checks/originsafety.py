"""Other websites cannot reach the app through your browser.

What listens is on your own machine, so the one way in from the outside is a
web page you have open: it can point its domain at 127.0.0.1 (DNS rebinding)
to read the app as its own, or send a form-style request that a browser lets
through without asking. Both are refused, even with the key; the app's own
pages, the bookmark's window and scripts are not.

    python checks/originsafety.py
"""

from __future__ import annotations

import http.client
import json
from urllib.parse import urlsplit

from app import App, Checks

check = Checks("origin")
JSON = {"Content-Type": "application/json"}


def main() -> int:
    with App() as app:
        def ask(method: str, path: str, headers: dict, body: dict | None = None, clip: bool = False) -> int:
            """Exactly these headers, Host and all."""
            c = http.client.HTTPConnection("127.0.0.1", urlsplit(app.clip if clip else app.url).port, timeout=20)
            data = json.dumps(body).encode() if body is not None else b""
            c.putrequest(method, path, skip_host=True, skip_accept_encoding=True)
            for k, v in {"X-API-Key": app.token, "Content-Length": str(len(data)), **headers}.items():
                c.putheader(k, v)
            c.endheaders(data)
            r = c.getresponse()
            r.read()
            c.close()
            return r.status

        here, clip = f"127.0.0.1:{app.port}", app.clip.removeprefix("http://")
        port, clip_port = app.port, clip.split(":")[1]
        pref = {"set": {"x": 1}}
        opens = lambda host, path="/": ask("GET", path, {"Host": host})
        check("the app's page opens", opens(here) == 200)
        check("and by localhost", opens(f"localhost:{port}") == 200)
        check("a rebound domain gets nothing", opens(f"evil.example:{port}") == 404)
        check("nor the API", opens(f"evil.example:{port}", "/api/state") == 404)
        check("nor the bookmark's window",
              ask("GET", "/clip", {"Host": f"attacker.example:{clip_port}"}, clip=True) == 404)

        writes = lambda **headers: ask("POST", "/api/prefs", {"Host": here, **JSON, **headers}, pref)
        check("the app's own page can write", writes(Origin=f"http://{here}") == 200)
        window = {"Host": clip, "Origin": app.clip, **JSON}
        job = {"title": "Engineer", "company": "Acme"}
        check("the bookmark's window can save a posting", ask("POST", "/api/jobs", window, job, True) == 200)
        check("and nothing else (authtest.py has the rest)", ask("POST", "/api/prefs", window, pref, True) == 404)
        check("a script can write", writes() == 200)
        check("another site's page cannot", writes(Origin="https://evil.example") == 404)
        check("nor another program's page on this machine", writes(Origin="http://127.0.0.1:3000") == 404)
        check("a form-style post is refused, whoever sends it", writes(**{"Content-Type": "text/plain"}) == 404)
        check("a sandboxed page (Origin: null) cannot", writes(Origin="null") == 404)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
