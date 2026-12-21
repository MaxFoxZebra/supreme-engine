"""The worker the desktop app talks to over a pipe (worker.py).

The app no longer reaches its Python side through a port: the shell starts
`server_main.py --worker` and speaks JSON lines on its stdin and stdout. This
drives it the same way and checks that it answers as the HTTP server did:
the page, the API, binary files, a save, many requests at once, refusals,
nothing stray on the line the shell reads, and exiting when the shell goes.

    python checks/workertest.py
"""

from __future__ import annotations

import base64
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
fails = 0


def check(name: str, ok: bool, detail: str = "") -> None:
    global fails
    print(f"  {'ok  ' if ok else 'FAIL'}  {name}{'  -> ' + detail if detail and not ok else ''}")
    fails += not ok


class Worker:
    def __init__(self, workspace: Path, data: Path):
        env = dict(os.environ, CVSTUDIO_DATA_DIR=str(data), CVSTUDIO_CLIP_PORT="0")
        self.proc = subprocess.Popen(
            [sys.executable, str(HERE / "server_main.py"), "--worker", "--workspace", str(workspace),
             "--parent-pid", str(os.getpid())],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            text=True, encoding="utf-8", env=env)
        self.lines: list[dict] = []
        self.raw: list[str] = []
        self.cv = threading.Condition()
        self.next = 1
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        for line in self.proc.stdout:
            with self.cv:
                self.raw.append(line)
                try:
                    self.lines.append(json.loads(line))
                except ValueError:
                    pass
                self.cv.notify_all()

    def wait(self, rid: int, secs: float = 60) -> dict | None:
        end = time.time() + secs
        with self.cv:
            while time.time() < end:
                hit = next((x for x in self.lines if x.get("id") == rid), None)
                if hit:
                    return hit
                self.cv.wait(0.2)
        return None

    def send(self, method: str, target: str, body=None) -> int:
        rid = self.next
        self.next += 1
        req = {"id": rid, "method": method, "target": target}
        if body is not None:
            req["body"] = body if isinstance(body, str) else json.dumps(body)
        self.proc.stdin.write(json.dumps(req) + "\n")
        self.proc.stdin.flush()
        return rid

    def ask(self, method: str, target: str, body=None) -> dict:
        return self.wait(self.send(method, target, body)) or {}


def main() -> int:
    scratch = Path(tempfile.mkdtemp())
    data = scratch / "data"
    w = Worker(scratch / "ws", data)
    try:
        ready = w.wait(0, 120)
        check("it says it is ready, first", bool(ready and ready.get("ready")), str(ready))
        real = ready.get("ws")
        check("and which workspace is open", Path(real or "").resolve() == (scratch / "ws").resolve(), str(real))
        on = w.ask("POST", "/api/sample", {"on": True, "applications": 3})
        off = w.ask("POST", "/api/sample", {})
        check("which the sample data changes, and closing it changes back",
              on.get("status") == 200 and on.get("ws") not in (None, real) and off.get("ws") == real,
              f"{on} {off}"[:300])

        r = w.ask("GET", "/")
        check("the page", r.get("status") == 200 and "text/html" in r.get("ctype", "")
              and "<html" in r.get("text", "").lower(), str(r)[:200])
        check("handed no key: there is none to hand", "const API_TOKEN=null" in r.get("text", ""))
        r = w.ask("GET", "/api/state")
        state = json.loads(r.get("text") or "{}")
        check("the API", r.get("status") == 200 and isinstance(state.get("documents"), list), str(r)[:200])
        r = w.ask("GET", "/static/brand-mark.png")
        png = base64.b64decode(r.get("b64") or "")
        check("a binary file comes whole, as base64", r.get("status") == 200 and png[:8] == b"\x89PNG\r\n\x1a\n",
              str(r)[:120])
        r = w.ask("GET", "/api/nothing-here")
        check("an unknown route is not found", r.get("status") == 404, str(r)[:120])
        r = w.ask("POST", "/api/save", {"path": "run.bat", "yaml": "echo pwned"})
        check("the save rules still hold", r.get("status") == 403 and not (scratch / "ws" / "run.bat").exists(),
              str(r)[:160])
        r = w.ask("POST", "/api/prefs", {"set": {"checked_by": "workertest"}})
        prefs = json.loads((data / "prefs.json").read_text(encoding="utf-8")) \
            if (data / "prefs.json").exists() else {}
        check("a write goes through", r.get("status") == 200 and prefs.get("checked_by") == "workertest",
              f"{str(r)[:160]} {prefs}")
        r = w.ask("POST", "/api/prefs", "{not json")
        check("a body that is not JSON is a bad request, not a crash", r.get("status") == 400, str(r)[:120])

        w.proc.stdin.write("this is not a request\n\n")
        w.proc.stdin.flush()
        ids = [w.send("GET", "/api/state") for _ in range(12)]
        got = [w.wait(i, 120) for i in ids]
        check("a stray line is ignored, and twelve requests at once all come back",
              all(g and g.get("status") == 200 for g in got), str([g and g.get("status") for g in got]))
        check("every line the worker wrote is a reply",
              all(line.strip().startswith("{") for line in w.raw), str([x[:60] for x in w.raw
                                                                       if not x.strip().startswith("{")]))

        info_file = data / "app.json"
        info = json.loads(info_file.read_text(encoding="utf-8")) if info_file.exists() else {}
        check("it notes the app open, with no port and its own pid",
              info.get("pid") == w.proc.pid and info.get("port") is None, str(info))
        sys.path.insert(0, str(HERE))
        os.environ["CVSTUDIO_DATA_DIR"] = str(data)
        from studio_core import workspace
        check("so a connector can tell the app is running", workspace.app_presence() ==
              {"installed": True, "running": True}, str(workspace.app_presence()))
    finally:
        w.proc.stdin.close()
        try:
            code = w.proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            w.proc.kill()
            code = None
    check("it exits when the shell closes its pipe", code == 0, str(code))
    print()
    print(f"{fails} failure(s)" if fails else "the worker answers as the server did")
    return 1 if fails else 0


if __name__ == "__main__":
    raise SystemExit(main())
