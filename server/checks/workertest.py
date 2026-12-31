"""The worker the app talks to over a pipe (worker.py).

The core starts `server_main.py` and asks it by name for what only Python can
do, a JSON object per line. This drives it the same way: it says when it is
ready, works on the workspace each request names, answers many at once, tells
a refusal from a mistake, sends a file whole, puts nothing stray on the line
the core reads, listens on no port, and goes when the core goes.

    python checks/workertest.py
"""

from __future__ import annotations

import base64
import json
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

from app import SERVER, Checks, sandbox

check = Checks("worker")
CV = "cv:\n  name: Alex  # as on the passport\n  headline: Engineer\ndesign:\n  theme: classic\n"


class Worker:
    def __init__(self, root: Path):
        self.proc = subprocess.Popen(
            [sys.executable, str(SERVER / "server_main.py"), "--app-version", "9.9.9", "--embedded"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            text=True, encoding="utf-8", env=sandbox(root))
        self.replies: dict[int, dict] = {}
        self.stray: list[str] = []
        self.new = threading.Condition()
        self.last = 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        for line in self.proc.stdout:
            with self.new:
                try:
                    r = json.loads(line)
                    self.replies[r["id"]] = r
                except (ValueError, KeyError, TypeError):
                    self.stray.append(line)
                self.new.notify_all()

    def wait(self, id: int, secs: float = 90) -> dict:
        with self.new:
            self.new.wait_for(lambda: id in self.replies, secs)
            return self.replies.get(id) or {}

    def send(self, ws: Path, call: str, **args) -> int:
        self.last += 1
        self.write(json.dumps({"id": self.last, "ws": str(ws), "call": call, "args": args}))
        return self.last

    def write(self, line: str) -> None:
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()

    def ask(self, ws: Path, call: str, **args) -> dict:
        r = self.wait(self.send(ws, call, **args))
        return {**r, "said": json.loads(r["text"])} if r.get("text") else r


def main() -> int:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        root = Path(tmp).resolve()
        one, two = root / "one", root / "two"
        for ws, name in ((one, "One"), (two, "Two")):
            (ws / "profile").mkdir(parents=True)
            (ws / "profile" / "my-cv.yaml").write_text(CV.replace("Alex", name), encoding="utf-8")
        w = Worker(root)
        try:
            ready = w.wait(0, 120)
            check("it says it is ready, first", ready.get("ready") and ready["version"] == "9.9.9", ready)
            r = w.ask(one, "edit", text=CV, patches=[{"path": ["cv", "headline"], "value": "SRE"}])
            check("an edit keeps the comments, and writes nothing itself",
                  "headline: SRE" in r["text"] and "as on the passport" in r["text"]
                  and "Engineer" in (one / "profile" / "my-cv.yaml").read_text(encoding="utf-8"), r)
            r = w.ask(one, "options")
            check("what a CV can be drawn with", r["said"].get("themes") and r["said"]["version"] == "9.9.9")

            r = w.ask(one, "render", path="../two/profile/my-cv.yaml")
            check("a path outside the workspace is refused, in words", r["status"] == 422 and r["said"]["error"], r)
            r = w.ask(one, "no_such_call")
            check("what it does not know is a mistake, not a crash", r["status"] == 500, r)

            w.write("this is not a request\n")
            ids = [(ws, w.send(ws, "preview", path="profile/my-cv.yaml")) for ws in (one, two) * 3]
            got = [(ws, w.wait(i)) for ws, i in ids]
            check("a stray line is ignored, and six requests at once all come back",
                  all(r.get("status") == 200 for _, r in got), [r.get("text", "")[:200] for _, r in got])
            r = w.wait(w.send(one, "pack", cv="profile/my-cv.yaml", letter=None, facts={},
                              stem="Acme", person="One", zipped=True, posting="# SRE"))
            data = base64.b64decode(r.get("b64") or "")
            check("a file comes whole, as base64, with its name", data[:2] == b"PK" and r.get("filename"), str(r)[:300])
            check("every line it wrote is a reply", not w.stray, w.stray[:3])
            check("it listens on nothing", not listening(w.proc.pid), listening(w.proc.pid))
        finally:
            w.proc.stdin.close()
            try:
                code = w.proc.wait(timeout=30)
            except subprocess.TimeoutExpired:
                w.proc.kill()
                code = None
        check("it exits when the core closes its pipe", code == 0, code)
    return check.done()


def listening(pid: int) -> str:
    """The ports a program listens on, as lsof has them; nothing where there
    is no lsof."""
    try:
        r = subprocess.run(["lsof", "-a", "-p", str(pid), "-iTCP", "-sTCP:LISTEN", "-P", "-n"],
                           capture_output=True, text=True)
    except FileNotFoundError:
        return ""
    return r.stdout


if __name__ == "__main__":
    raise SystemExit(main())
