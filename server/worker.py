"""The app's Python half, spoken to over a pipe instead of a port.

The desktop app used to start this side as an HTTP server on 127.0.0.1, which
any program on the machine could reach. Now the shell (src-tauri, via
crates/core) starts it as a worker: requests come in on stdin and replies go
out on stdout, one JSON object per line, and nothing listens on the network
for the app (the bookmark's own listener aside, which has its own narrow
rules). The webview reaches it through the shell's cvs:// protocol.

The requests are the HTTP server's own: the same routes, run by the same
handler (studio_core/http_server.py), so history, actor attribution, errors
and the deferred reply after a save all behave exactly as they did. Only the
socket is gone. As the Rust core takes routes over, fewer of them arrive here.

    request : {"id": 7, "method": "GET", "target": "/api/doc?path=...", "body": "..."}
    reply   : {"id": 7, "status": 200, "ctype": "application/json", "text": "..."}
              binary bodies come as "b64" instead of "text"; a download adds
              "filename". The first line out is {"id": 0, "ready": true, ...}.
              Every line says which workspace is open ("ws"), because opening
              the sample data changes it and the Rust side reads it too.

Requests run on a pool, as the HTTP server ran each on its own thread: a
slow render does not hold up the next request.
"""

from __future__ import annotations

import argparse
import base64
import http.client
import io
import json
import os
import sys
import threading
import traceback
from concurrent.futures import ThreadPoolExecutor

# Bodies that travel as text rather than base64: everything the interface
# reads as text. Anything else (PDFs, images, fonts) is base64.
TEXT_TYPES = ("application/json", "text/", "application/javascript", "image/svg+xml")


def _claim_stdout() -> io.TextIOWrapper:
    """The protocol's own copy of stdout. Descriptor 1 itself is pointed at
    stderr, so nothing else that prints (a library, a subprocess) can put a
    stray line where the shell expects a reply."""
    proto = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    return proto


def _parse(argv: list[str] | None) -> argparse.Namespace:
    ap = argparse.ArgumentParser(description="CV Studio's worker for the desktop app")
    ap.add_argument("--workspace", "--career-dir", dest="workspace", default=None)
    ap.add_argument("--app-version", default=None)
    ap.add_argument("--parent-pid", type=int, default=None)
    ap.add_argument("--spawned-at", type=int, default=None)
    args = ap.parse_args(argv)
    args.embedded = False
    return args


def main(argv: list[str] | None = None) -> int:
    proto = _claim_stdout()
    args = _parse(argv)

    import studio
    from studio_core import http_server as hs
    from studio_core import letters_prep, workspace
    from studio_core.context import ctx

    class _Server:
        """What the routes read off the server: its address and config. The
        shell has already decided who may ask, so nothing is refused here."""
        server_address = ("127.0.0.1", 0)
        config = hs.ServerConfig(api_token=None, own_ports={0}, open_network=True)

    class Call(hs.Handler):
        """The HTTP server's handler, minus the socket: the request comes from
        the pipe and the reply is kept rather than written."""

        def __init__(self, method: str, target: str, body: bytes):  # noqa: D401 - no super(): no socket
            self.command = method
            self.path = target
            self.server = _Server()
            self.headers = http.client.HTTPMessage()
            self.headers["Host"] = "127.0.0.1"
            self.headers["Content-Type"] = "application/json"
            self.headers["Content-Length"] = str(len(body))
            self.rfile = io.BytesIO(body)
            self.result: tuple[int, str, bytes, str | None] | None = None

        def _send(self, code: int, body: bytes, ctype: str = "application/json") -> None:
            if getattr(self, "_defer_send", False):
                self._deferred = (code, body, ctype)
                return
            self.result = (code, ctype, body, None)

        def _attachment(self, data: bytes, ctype: str, fname: str) -> None:
            self.result = (200, ctype, data, fname)

        def run(self) -> tuple[int, str, bytes, str | None]:
            if self.command == "POST":
                self.do_POST()
            else:
                self.do_GET()
            return self.result or (500, "application/json", b'{"error": "no reply"}', None)

    studio.boot(args)
    letters_prep.start_clip_listener()
    if args.parent_pid:
        workspace.note_app_open(None)
        import atexit
        atexit.register(workspace.clear_app_open)

    lock = threading.Lock()

    def reply(obj: dict) -> None:
        # The workspace is read inside the lock: the last line written always
        # has the current one.
        with lock:
            line = json.dumps({**obj, "ws": str(ctx.workspace)}, ensure_ascii=False)
            proto.write(line + "\n")
            proto.flush()

    def handle(req: dict) -> None:
        rid = req.get("id")
        try:
            body = str(req.get("body") or "").encode("utf-8")
            code, ctype, data, fname = Call(str(req.get("method") or "GET").upper(),
                                            str(req.get("target") or "/"), body).run()
            out = {"id": rid, "status": code, "ctype": ctype}
            if ctype.startswith(TEXT_TYPES):
                out["text"] = data.decode("utf-8", errors="replace")
            else:
                out["b64"] = base64.b64encode(data).decode("ascii")
            if fname:
                out["filename"] = fname
            reply(out)
        except Exception as exc:  # the pool would swallow it: the shell must hear back
            traceback.print_exc()
            reply({"id": rid, "status": 500, "ctype": "application/json",
                   "text": json.dumps({"error": f"{type(exc).__name__}: {exc}"})})

    pool = ThreadPoolExecutor(max_workers=16, thread_name_prefix="worker")
    reply({"id": 0, "ready": True, "version": ctx.version, "pid": os.getpid()})
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except ValueError:
            continue
        if isinstance(req, dict):
            pool.submit(handle, req)
    # stdin closed: the shell has gone. Let what is running finish its write.
    pool.shutdown(wait=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
