"""CV Studio's Python half: what only Python's libraries can do.

The core (src-tauri/crates/core) is the app: it answers the interface and the
AI clients, reads and writes the documents, and keeps the books. It starts
this as a worker for the rest: laying a CV or a letter out (RenderCV, Typst),
changing a CV's YAML without losing the comments in it (ruamel), reading a PDF
or the posting at a link, and the AI clients' own configs. It asks over a
pipe, one JSON object per line, and nothing here listens on the network.

    request : {"id": 7, "ws": "/the/workspace", "call": "render", "args": {...}}
    reply   : {"id": 7, "status": 200, "text": "...", "ctype": "application/json"}
              a file comes as "b64", with its type and "filename". Refused, in
              words for whoever asked, is status 422; a mistake here is 500.
              The first line out is {"id": 0, "ready": true, ...}.

Each request says which workspace it is about: what runs for one keeps it to
the end, whatever is opened meanwhile. Calls named "text" work on text, and
the core writes what comes of it; those named "path" draw a document.

Requests run on a pool: a slow render does not hold up the next one.
"""

from __future__ import annotations

import argparse
import base64
import io
import json
import os
import sys
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor


def _claim_stdout() -> io.TextIOWrapper:
    """The protocol's own copy of stdout. Descriptor 1 itself is pointed at
    stderr, so nothing else that prints (a library, a subprocess) can put a
    stray line where the core expects a reply."""
    proto = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    return proto


def _parse(argv: list[str] | None) -> argparse.Namespace:
    ap = argparse.ArgumentParser(description="CV Studio's worker for the desktop app")
    ap.add_argument("--app-version", default=None)
    ap.add_argument("--parent-pid", type=int, default=None)
    ap.add_argument("--embedded", action="store_true",
                    help="For an AI client's server: leave the clients' configs alone.")
    return ap.parse_args(argv)


def _log_to_file(version: str) -> None:
    """Send stdout and stderr to a log beside the app's data, when the app has
    no console to show them. Kept under a megabyte: past that, the old one
    becomes server.1.log and a new one starts."""
    import cjkfonts
    log = cjkfonts.app_data_dir() / "logs" / "server.log"
    try:
        log.parent.mkdir(parents=True, exist_ok=True)
        if log.exists() and log.stat().st_size > 1_000_000:
            log.replace(log.with_name("server.1.log"))
        f = open(log, "a", encoding="utf-8", errors="replace", buffering=1)
    except OSError:
        return
    f.write(f"\n--- {time.strftime('%Y-%m-%d %H:%M:%S')} CV Studio {version} ---\n")
    sys.stdout = sys.stderr = f


def _calls() -> dict:
    """What the core can ask for, by name."""
    import importer
    import letters
    import page_view
    import posting
    from studio_core import connectors, documents, letters_prep, logos, old_tracker
    from studio_core.context import ctx, is_letter, safe_path

    def on(fn):
        """`fn` of a document, named by its path in the workspace."""
        return lambda path, **args: fn(safe_path(path), **args)

    def render(path: str, facts: dict | None = None) -> dict:
        p = safe_path(path)
        return letters_prep.render(p, facts or {}) if is_letter(p) else documents.render(p)

    def pack(cv: str | None, letter: str | None, **args) -> tuple:
        return letters_prep.pack(cv and safe_path(cv), letter and safe_path(letter), **args)

    def import_file(name: str, data: str) -> dict:
        try:
            return importer.import_file(name, base64.b64decode(data, validate=False))
        except importer.ImportError_ as exc:
            raise ValueError(str(exc)) from exc

    def posting_at(url: str) -> dict:
        """The posting at a link, or that it could not be read."""
        try:
            return {"read": posting.read(url)}
        except Exception:
            return {"read": None}

    def read_posting(url: str) -> dict:
        """The same, with why when it could not."""
        try:
            return posting.read(url)
        except Exception as exc:
            raise ValueError(str(exc)) from exc

    def options() -> dict:
        return {**documents.options(), "version": ctx.version}

    return {
        # From text to text: what needs ruamel to keep a CV's comments.
        "cv": documents.opened,
        "yaml": documents.read_text,
        "edit": documents.edit_text,
        "resolve": documents.resolve_text,
        "design": documents.design_text,
        "locale": documents.locale_text,
        "translate": documents.translated_text,
        "letter": letters_prep.written,
        "letter_doc": letters_prep.opened,
        "letter_header": letters_prep.header_of,
        "letter_legacy": letters_prep.from_legacy,
        "old_applications": on(old_tracker.rows),
        # What a CV can be drawn with, and a document's pages.
        "options": options,
        "design_schema": documents.design_schema,
        "render": render,
        "preview": on(documents.preview),
        "theme_preview": on(documents.theme_preview),
        "report": on(documents.ats_report),
        "export": on(letters_prep.export),
        "pack": pack,
        # The pages an AI client's conversation shows.
        "page": page_view.render,
        "page_data": page_view.data,
        "page_fields": page_view.fields,
        "page_apply": page_view.apply,
        "ats": page_view.check,
        # What comes from elsewhere. The interface can only ask for a posting.
        "import": import_file,
        "posting": posting_at,
        "read_posting": read_posting,
        "fetch_logo": logos.fetch_logo,
        # The AI clients on this computer.
        "clients": lambda: {"clients": connectors.ai_clients()},
        "connect": connectors.ai_connect,
        "launch": connectors.server_launch,
        "skills": connectors.skills_list,
        "install_skills": connectors.install_skills,
        "package_skills": connectors.package_skills,
    }


def main(argv: list[str] | None = None) -> int:
    proto = _claim_stdout()
    args = _parse(argv)

    import cjkfonts
    from studio_core import connectors
    from studio_core.context import ctx
    calls = _calls()

    if args.app_version:
        ctx.version = args.app_version
    if args.parent_pid and not args.embedded:
        _log_to_file(ctx.version)
    cjkfonts.register()
    if not args.embedded:
        connectors.start_connector_refresh()

    lock = threading.Lock()

    def reply(obj: dict) -> None:
        with lock:
            proto.write(json.dumps(obj, ensure_ascii=False) + "\n")
            proto.flush()

    def answer(req: dict) -> dict:
        ctx.workspace = req["ws"]
        said = calls[req["call"]](**(req.get("args") or {}))
        if isinstance(said, tuple):
            data, ctype, name = said
            return {"b64": base64.b64encode(data).decode("ascii"), "ctype": ctype, "filename": name}
        return {"text": json.dumps(said, default=str)}

    def handle(req: dict) -> None:
        try:
            status, out = 200, answer(req)
        except (ValueError, PermissionError, FileNotFoundError) as exc:
            status, out = 422, {"text": json.dumps({"error": str(exc)})}
        except Exception as exc:  # the pool would swallow it: the core must hear back
            traceback.print_exc()
            status, out = 500, {"text": json.dumps({"error": f"{type(exc).__name__}: {exc}"})}
        reply({"id": req.get("id"), "status": status, "ctype": "application/json", **out})

    pool = ThreadPoolExecutor(max_workers=16, thread_name_prefix="worker")
    reply({"id": 0, "ready": True, "version": ctx.version, "pid": os.getpid()})
    for line in sys.stdin:
        try:
            req = json.loads(line)
        except ValueError:
            continue
        if isinstance(req, dict):
            pool.submit(handle, req)
    # stdin closed: the app has gone. Let what is running finish its write.
    pool.shutdown(wait=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
