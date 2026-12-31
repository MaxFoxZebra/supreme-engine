"""The app, running for a check: `cvstudio-serve` on a port of its own, with a
home, a data folder and a workspace that are thrown away afterwards, so that
nothing of the real app's is read or written.

    from app import App
    with App() as app:
        app.post("/api/jobs", {"company": "Acme", "title": "SRE"})

Build it first: cargo build --workspace, in src-tauri. CVSTUDIO_SERVE names
another one.

Run by itself, it says where a check in JavaScript finds all this, as JSON:
the environment, `cvstudio-mcp`, and with --sample a workspace of sample data
(--long adds a CV of two pages). Whoever asked deletes `root` when done.
"""

from __future__ import annotations

import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

SERVER = Path(__file__).resolve().parent.parent
TARGET = SERVER.parent / "src-tauri" / "target"
EXE = ".exe" if os.name == "nt" else ""


def program(name: str) -> Path:
    """A program of ours: the one the environment names, else the development
    build. A release build looks for the packaged Python beside it instead."""
    given = os.environ.get(name.upper().replace("-", "_"))
    if given:
        return Path(given)
    built = TARGET / "debug" / (name + EXE)
    if not built.is_file():
        raise SystemExit(f"{name} is not built: cargo build --workspace, in src-tauri")
    return built


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def sandbox(root: Path) -> dict:
    """An environment in which everything ours is under `root`."""
    home = root / "home"
    home.mkdir(parents=True, exist_ok=True)
    env = {k: v for k, v in os.environ.items() if not k.startswith("CVSTUDIO_")}
    env.update(HOME=str(home), USERPROFILE=str(home), APPDATA=str(home / "AppData" / "Roaming"),
               LOCALAPPDATA=str(home / "AppData" / "Local"), XDG_DATA_HOME=str(home / ".local" / "share"),
               XDG_CONFIG_HOME=str(home / ".config"), CVSTUDIO_DATA_DIR=str(root / "data"),
               CVSTUDIO_PYTHON=sys.executable, CVSTUDIO_CLIP_PORT=str(free_port()),
               PYTHONUTF8="1")
    return env


class Reply:
    def __init__(self, status: int, headers, body: bytes):
        self.status, self.headers, self.body = status, headers, body

    @property
    def text(self) -> str:
        return self.body.decode("utf-8")

    @property
    def json(self):
        return json.loads(self.body)


class App:
    def __init__(self, ws: Path | None = None, root: Path | None = None, env: dict | None = None):
        """`root` keeps the home and the data folder from one App to the
        next; whoever gives it deletes it."""
        self._own = root is None
        self.root = Path(root or tempfile.mkdtemp(prefix="cvstudio-check-")).resolve()
        self.ws = Path(ws) if ws else self.root / "ws"
        self.data = self.root / "data"
        self.home = self.root / "home"
        self.env = {**sandbox(self.root), **(env or {})}
        self.clip = f"http://127.0.0.1:{self.env['CVSTUDIO_CLIP_PORT']}"
        self.port, self.token = free_port(), "check-key"
        self.url = f"http://127.0.0.1:{self.port}"
        self.proc = subprocess.Popen(
            [str(program("cvstudio-serve")), "--port", str(self.port), "--token", self.token,
             "--workspace", str(self.ws), "--until-stdin-ends"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=self.env, text=True)
        if not self.proc.stdout.readline().startswith("http"):
            raise SystemExit("the app did not start")

    def __enter__(self) -> App:
        return self

    def __exit__(self, *_) -> None:
        self.close()

    def close(self) -> None:
        self.proc.stdin.close()
        try:
            self.proc.wait(20)
        except subprocess.TimeoutExpired:
            self.proc.kill()
        self.proc.stdout.close()
        if self._own:
            shutil.rmtree(self.root, ignore_errors=True)

    def ask(self, method: str, target: str, body=None, headers: dict | None = None,
            url: str | None = None) -> Reply:
        """The reply, whatever its status."""
        data = body if isinstance(body, bytes) or body is None else json.dumps(body).encode()
        sent = {"X-API-Key": self.token, "Content-Type": "application/json", **(headers or {})}
        req = urllib.request.Request((url or self.url) + target, data=data, method=method,
                                     headers={k: v for k, v in sent.items() if v is not None})
        try:
            with urllib.request.urlopen(req, timeout=300) as r:
                return Reply(r.status, r.headers, r.read())
        except urllib.error.HTTPError as e:
            return Reply(e.code, e.headers, e.read())

    def get(self, route: str, /, **query):
        """What a read says, which has to work."""
        q = urllib.parse.urlencode({k: v for k, v in query.items() if v is not None})
        r = self.ask("GET", route + (f"?{q}" if q else ""))
        if r.status != 200:
            raise RuntimeError(f"GET {route}: {r.status} {r.text[:400]}")
        return r.json

    def post(self, path: str, body: dict | None = None):
        r = self.ask("POST", path, body or {})
        if r.status != 200:
            raise RuntimeError(f"POST {path}: {r.status} {r.text[:400]}")
        return r.json


    def refused(self, path: str, body: dict | None = None) -> str:
        """Why a write was refused; nothing when it was not."""
        r = self.ask("POST", path, body or {})
        return "" if r.status == 200 else r.json.get("error") or str(r.status)

    def sample(self, applications: int | None = None) -> Path:
        """The sample data, opened: its folder."""
        self.post("/api/sample", {"on": True, **({"applications": applications} if applications else {})})
        return Path(self.get("/api/state")["workspace"])

    def jobs(self) -> list[dict]:
        return self.get("/api/jobs")["jobs"]

    def job(self, id: str) -> dict:
        return next(j for j in self.jobs() if j["id"] == id)

    def mcp(self, client: str = "claude", ws: Path | None = None, views: bool = False) -> Mcp:
        return Mcp(self.env, ws or self.ws, client, views)


class Mcp:
    """An AI client of the same workspace, through `cvstudio-mcp`."""

    def __init__(self, env: dict, ws: Path, client: str = "claude", views: bool = False):
        from mcpclient import Client
        self.c = Client(str(program("cvstudio-mcp")), ["--workspace", str(ws), "--client", client], env)
        shows = {"extensions": {"io.modelcontextprotocol/ui": {"mimeTypes": ["text/html;profile=mcp-app"]}}}
        self.hello = self.c.send("initialize", {
            "protocolVersion": "2025-06-18", "capabilities": shows if views else {},
            "clientInfo": {"name": "claude-ai", "version": "1"}})
        self.c.send("notifications/initialized", {}, notify=True)

    def __enter__(self) -> Mcp:
        return self

    def __exit__(self, *_) -> None:
        self.c.close()

    def tools(self) -> dict:
        return {t["name"]: t for t in self.c.send("tools/list", {})["result"]["tools"]}

    def call(self, tool: str, /, **args) -> dict:
        r = self.c.send("tools/call", {"name": tool, "arguments": args})
        return r.get("result") or {"isError": True, "content": [{"text": r["error"]["message"]}]}

    def text(self, tool: str, /, **args) -> str:
        return self.call(tool, **args)["content"][0]["text"]


class Checks:
    """Counts what fails, and says each as it goes."""

    def __init__(self, what: str):
        self.what, self.fails = what, 0

    def __call__(self, name: str, ok, detail: object = "") -> None:
        print(f"  {'ok  ' if ok else 'FAIL'}  {name}{'  -> ' + str(detail) if detail and not ok else ''}")
        self.fails += not ok

    def done(self) -> int:
        print()
        print(f"{self.fails} failure(s)" if self.fails else f"every {self.what} check passes")
        return 1 if self.fails else 0


def where(sample: bool, long: bool) -> dict:
    root = Path(tempfile.mkdtemp(prefix="cvstudio-check-")).resolve()
    ws = root / "ws"
    if sample:
        with App(root=root) as app:
            ws = app.sample(12)
    if long:
        sys.path.insert(0, str(SERVER))
        from studio_core.context import yaml_rt
        data = yaml_rt.load(sorted((ws / "profile").glob("cv-*.yaml"))[0].read_text(encoding="utf-8"))
        jobs = data["cv"]["sections"]["experience"]
        jobs.extend([json.loads(json.dumps(j)) for _ in range(2) for j in list(jobs)])
        with open(ws / "profile" / "preview-two-pages.yaml", "w", encoding="utf-8") as f:
            yaml_rt.dump(data, f)
    return {"root": str(root), "ws": str(ws), "env": sandbox(root), "mcp": str(program("cvstudio-mcp"))}


if __name__ == "__main__":
    print(json.dumps(where("--sample" in sys.argv, "--long" in sys.argv)))
