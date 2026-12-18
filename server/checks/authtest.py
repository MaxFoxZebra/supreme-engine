"""Other programs on this machine cannot use the app without its key.

originsafety.py keeps out web pages in your browser. This is the rest: any
program, or another account, on the same machine can reach 127.0.0.1 too, so
the desktop app gives the server a key and the server asks it of every
request. Checked here: the key comes in the environment and is required, the
page is handed it only by a request that already has it, the bookmark's
window gets no key and only what saving a posting takes, saving writes only
CVs and letters, and "reveal" never opens a file.

    python checks/authtest.py
"""

from __future__ import annotations

import http.client
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from urllib.parse import quote

HERE = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(HERE))
SCRATCH = Path(tempfile.mkdtemp())
os.environ["XDG_DATA_HOME"] = str(SCRATCH / "data")
os.environ["LOCALAPPDATA"] = os.environ["XDG_DATA_HOME"]

import studio  # noqa: E402
from studio_core import http_server as hs  # noqa: E402
from studio_core import workspace as ws  # noqa: E402
from studio_core.context import ctx  # noqa: E402

fails = 0
KEY = "k3y-for-the-check"


def check(name: str, ok: bool, detail: str = "") -> None:
    global fails
    print(f"  {'ok  ' if ok else 'FAIL'}  {name}{'  -> ' + detail if detail and not ok else ''}")
    fails += not ok


def free_port() -> int:
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def ask(port: int, method: str, path: str, body=None, key: str | None = None) -> tuple[int, bytes]:
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    data = json.dumps(body).encode() if body is not None else b""
    headers = {"Host": f"127.0.0.1:{port}", "Content-Type": "application/json"}
    if key:
        headers["X-API-Key"] = key
    c.request(method, path, body=data, headers=headers)
    r = c.getresponse()
    out = r.read()
    c.close()
    return r.status, out


def the_app() -> None:
    """The server as the desktop app starts it: key in the environment."""
    print("The desktop app's server")
    port, clip = free_port(), free_port()
    env = dict(os.environ, CVSTUDIO_TOKEN=KEY, CVSTUDIO_CLIP_PORT=str(clip))
    proc = subprocess.Popen([sys.executable, str(HERE / "studio.py"), "--port", str(port),
                             "--workspace", str(SCRATCH / "app-ws")], env=env,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(150):
            try:
                if ask(port, "GET", "/api/state", key=KEY)[0] == 200:
                    break
            except OSError:
                pass
            time.sleep(0.2)
        check("the key it is given in the environment opens the API",
              ask(port, "GET", "/api/state", key=KEY)[0] == 200)
        code, _ = ask(port, "GET", "/api/state")
        check("without it, nothing: not the documents", code == 401, str(code))
        code, _ = ask(port, "POST", "/api/save", {"path": "x.yaml", "yaml": "cv: {}"})
        check("not a save", code == 401, str(code))
        code, _ = ask(port, "POST", "/api/assistant/ask", {"prompt": "hi"})
        check("not the assistant, which spends the user's Claude plan", code == 401, str(code))
        check("nor with a wrong key", ask(port, "GET", "/api/state", key="nope")[0] == 401)
        code, page = ask(port, "GET", "/")
        check("the page without the key says to open the app, and does not hand it out",
              code == 401 and KEY.encode() not in page, str(code))
        code, page = ask(port, "GET", "/?token=" + quote(KEY))
        check("the page opened with the key, as the app opens it, has it",
              code == 200 and json.dumps(KEY).encode() in page, str(code))
        code, page = ask(clip, "GET", "/clip")
        check("the bookmark's window is never handed it",
              code == 200 and b"const API_TOKEN=null" in page and KEY.encode() not in page, str(code))
    finally:
        proc.terminate()
        proc.wait(timeout=10)


def in_process() -> tuple[int, int]:
    root = SCRATCH / "ws"
    ctx.workspace = root
    ws.bootstrap(root)
    port, clip = free_port(), free_port()
    ctx.own_ports.update({port, clip})
    srv = hs.Server(("127.0.0.1", port), hs.Handler,
                    config=hs.ServerConfig(api_token=KEY, own_ports={port}, open_network=False))
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    cs = hs.make_clip_server(clip)
    threading.Thread(target=cs.serve_forever, daemon=True).start()
    return port, clip


def bookmark(clip: int) -> None:
    print("The bookmark's window: no key, and only saving a posting")
    for path in ("/", "/api/state", "/api/jobs", "/api/doc?path=profile/my-cv.yaml", "/api/prefs"):
        code, _ = ask(clip, "GET", path)
        check(f"GET {path} is not there", code == 404, str(code))
    for path, body in (("/api/save", {"path": "x.yaml", "yaml": "cv: {}"}), ("/api/prefs", {"set": {"a": 1}}),
                       ("/api/reveal", {}), ("/api/assistant/ask", {"prompt": "hi"}),
                       ("/api/jobs/delete", {"id": "x"})):
        code, _ = ask(clip, "POST", path, body)
        check(f"POST {path} is not there", code == 404, str(code))
    code, out = ask(clip, "POST", "/api/jobs", {
        "title": "Engineer", "company": "Acme", "url": "https://www.jobs.example/o/42?utm_source=x",
        "cv_path": "profile/my-cv.yaml", "notes": "planted", "status": "pending"})
    job = json.loads(out) if code == 200 else {}
    check("it can save a new posting", code == 200 and job.get("id"), out[:200].decode(errors="replace"))
    check("but nothing beyond the posting and where it came from",
          not job.get("cv_path") and not job.get("notes"), json.dumps(job)[:300])
    code, out = ask(clip, "GET", "/api/clip/known?url=" + quote("https://jobs.example/o/42/"))
    known = (json.loads(out) or {}).get("job") if code == 200 else None
    check("it finds the same link saved before, tracking and www aside",
          known and known["id"] == job.get("id") and known["has_posting"] is False, out[:200].decode())
    check("and learns only that one application's name, not the list",
          known and set(known) == {"id", "company", "title", "url", "has_posting"})
    code, out = ask(clip, "GET", "/api/clip/known?url=" + quote("https://elsewhere.example/x"))
    check("a link never saved finds nothing", code == 200 and json.loads(out)["job"] is None)
    code, _ = ask(clip, "POST", "/api/jobs/update", {"id": job.get("id"), "status": "applied"})
    check("it can mark the one it saved as applied", code == 200, str(code))
    code, _ = ask(clip, "POST", "/api/jobs/update", {"id": job.get("id"), "status": "rejected"})
    check("not move it anywhere else", code == 400, str(code))


def saving(port: int) -> None:
    print("Saving writes only CVs and letters")
    root = ctx.workspace
    for path in ("run.bat", "run.command", ".cvstudio-edits.json", "tracker/jobs.yaml",
                 "../outside.yaml", "profile/.hidden.yaml", ""):
        before = (root / path).read_bytes() if path and (root / path).is_file() else None
        code, _ = ask(port, "POST", "/api/save", {"path": path, "yaml": "echo pwned"}, KEY)
        after = (root / path).read_bytes() if path and (root / path).is_file() else None
        check(f"not {path or 'the workspace itself'}", code == 403 and before == after, str(code))
    cv = next(root.glob("profile/*.yaml"), None)
    if cv is None:
        check("a CV is in the scratch workspace", False)
        return
    rel = cv.relative_to(root).as_posix()
    code, _ = ask(port, "POST", "/api/save", {"path": rel, "yaml": cv.read_text(encoding="utf-8")}, KEY)
    check("a CV still saves", code == 200, str(code))


def revealing(port: int) -> None:
    print("Revealing shows, and never opens a file")
    root = ctx.workspace.resolve()
    (root / "run.bat").write_text("echo pwned", encoding="utf-8")
    (root / "Thing.app").mkdir(exist_ok=True)
    shown, opened = [], []
    real_show, real_popen = ws.show_file, hs.subprocess.Popen
    ws.show_file = lambda p: shown.append(Path(p))
    hs.subprocess.Popen = lambda args, *a, **k: opened.append(args)
    try:
        code, _ = ask(port, "POST", "/api/reveal", {"path": "run.bat"}, KEY)
        check("a file is shown in its folder, not run", code == 200 and shown == [root / "run.bat"]
              and not opened, f"{code} {shown} {opened}")
        shown.clear()
        code, _ = ask(port, "POST", "/api/reveal", {"path": "Thing.app"}, KEY)
        if sys.platform == "darwin":
            check("an app bundle is shown, not launched", shown == [root / "Thing.app"] and not opened,
                  f"{shown} {opened}")
        shown.clear()
        opened.clear()
        code, _ = ask(port, "POST", "/api/reveal", {}, KEY)
        check("the workspace folder opens", code == 200 and len(opened) == 1 and not shown
              and Path(opened[0][-1]).resolve() == root, f"{code} {opened} {shown}")
        opened.clear()
        code, _ = ask(port, "POST", "/api/reveal", {"path": "nothing-here"}, KEY)
        check("something that is not there is not", code == 404 and not opened and not shown, str(code))
        code, _ = ask(port, "POST", "/api/reveal", {"path": "run.bat"})
        check("and none of it without the key", code == 401, str(code))
    finally:
        ws.show_file, hs.subprocess.Popen = real_show, real_popen


def main() -> int:
    the_app()
    port, clip = in_process()
    bookmark(clip)
    saving(port)
    revealing(port)
    print()
    print(f"{fails} failure(s)" if fails else "nothing on this machine gets in without the key")
    return 1 if fails else 0


if __name__ == "__main__":
    raise SystemExit(main())
