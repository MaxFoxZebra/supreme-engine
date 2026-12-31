"""Drawing a page on a computer that has never drawn one, and is offline.

Typst downloads the packages it lacks and keeps them, so a machine that has
drawn a CV before hides that a new one cannot. This starts the worker in an
empty home, with a proxy that refuses everything and writes down who asked,
and draws a CV in RenderCV's theme and in ours, its clickable map, the picture
an AI client gets, and a letter.

    python checks/offlinetest.py
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from app import SERVER, Checks, sandbox

check = Checks("offline")
CV = """cv:
  name: Alex Moreau
  email: alex@example.com
  phone: "+33 6 12 34 56 78"
  social_networks:
    - network: LinkedIn
      username: alexmoreau
  sections:
    experience:
      - company: Acme
        position: Engineer
        start_date: 2020-01
        end_date: 2022-12
        highlights:
          - Shipped it
design:
  theme: {theme}
"""
LETTER = "---\ncompany: Acme\nposition: Engineer\n---\n\nDear Acme,\n\nHello.\n"


def main() -> int:
    asked: list[str] = []

    class Refuse(BaseHTTPRequestHandler):
        def refuse(self):
            asked.append(self.path)
            self.send_error(502)

        do_CONNECT = do_GET = do_POST = do_HEAD = refuse

        def log_message(self, *_):
            pass

    proxy = ThreadingHTTPServer(("127.0.0.1", 0), Refuse)
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    at = f"http://127.0.0.1:{proxy.server_address[1]}"

    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        root = Path(tmp).resolve()
        ws = root / "ws"
        for folder in ("profile", "letters"):
            (ws / folder).mkdir(parents=True)
        for theme in ("classic", "studio"):
            (ws / "profile" / f"{theme}.yaml").write_text(CV.format(theme=theme), encoding="utf-8")
        (ws / "letters" / "acme.md").write_text(LETTER, encoding="utf-8")
        env = {k: v for k, v in sandbox(root).items() if k.lower() != "no_proxy"}
        for name in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"):
            env[name] = env[name.lower()] = at

        def worker(*asks: tuple[str, dict]) -> list[dict]:
            """The replies of a worker started for these alone."""
            p = subprocess.Popen(
                [sys.executable, str(SERVER / "server_main.py"), "--worker", "--embedded"],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                text=True, encoding="utf-8", env=env, cwd=os.fspath(SERVER))
            p.stdout.readline()
            out = []
            for i, (call, args) in enumerate(asks, 1):
                p.stdin.write(json.dumps({"id": i, "ws": str(ws), "call": call, "args": args}) + "\n")
                p.stdin.flush()
                r = json.loads(p.stdout.readline())
                out.append({**json.loads(r["text"]), "status": r["status"]})
            p.stdin.close()
            p.wait(30)
            return out

        for theme in ("classic", "studio"):
            r, = worker(("render", {"path": f"profile/{theme}.yaml"}))
            check(f"a CV in {theme} is drawn", bool(r.get("ok")), str(r.get("error"))[-300:])
            check("and can be clicked", bool(r.get("map")), r.get("map_why"))
        r, = worker(("page", {"path": "profile/studio.yaml"}))
        check("an AI client gets its picture, from a worker that has drawn nothing yet",
              '"type": "image"' in json.dumps(r), str(r)[:300])
        r, = worker(("render", {"path": "letters/acme.md"}))
        check("a letter is drawn", bool(r.get("ok")), str(r.get("error"))[-300:])
        check("nobody was asked for anything", not asked, asked)
    proxy.shutdown()
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
