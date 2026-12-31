#!/usr/bin/env python3
"""Development loop: run the app in a browser and restart it when code changes.

    python dev.py                 # against ~/Documents/CV Studio
    python dev.py --workspace X   # against any other workspace
    python dev.py --no-open       # do not steal focus with a browser window

This is the whole app but its window: the core (src-tauri/crates) serves the
interface on this machine, and runs the Python here for what only Python can
do. A change to the core builds first; a change to the Python or the interface
takes a second or two. Save, then refresh the browser.
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import time
import webbrowser
from pathlib import Path

HERE = Path(__file__).resolve().parent
CRATES = HERE.parent / "src-tauri"
SKIP_DIRS = {".venv", "__pycache__", "build", "dist", "checks", "i18n", "target"}
WATCH_EXTS = {".py", ".js", ".css", ".html", ".rs", ".toml"}
KEY = "dev"


def _reexec_in_venv() -> None:
    """Re-run under the project venv if this interpreter cannot draw a CV."""
    try:
        import ruamel.yaml  # noqa: F401
        return
    except ImportError:
        pass
    for candidate in (HERE / ".venv" / "Scripts" / "python.exe",
                      HERE / ".venv" / "bin" / "python"):
        if candidate.exists() and str(candidate) != sys.executable:
            proc = subprocess.run([str(candidate), str(HERE / "dev.py"), *sys.argv[1:]])
            raise SystemExit(proc.returncode)
    sys.exit("This interpreter cannot draw a CV: ruamel.yaml is missing and no project venv "
             "was found next to dev.py.\n\nCreate one with:\n"
             "    uv venv .venv --python 3.14\n"
             "    uv pip install --python .venv \"rendercv[full]==2.8\" ruamel.yaml pypdf tzdata")


def stamps() -> dict[Path, float]:
    """When each source file was last changed."""
    out: dict[Path, float] = {}
    for root in (HERE, CRATES / "crates", HERE.parent / "plugin"):
        for folder, dirs, files in os.walk(root):
            dirs[:] = [d for d in dirs if d not in SKIP_DIRS and not d.startswith(".")]
            for f in (Path(folder) / n for n in files):
                if f.suffix in WATCH_EXTS:
                    try:
                        out[f] = f.stat().st_mtime
                    except OSError:
                        pass
    return out


def build() -> bool:
    """The core and the AI clients' server, up to date."""
    if not shutil.which("cargo"):
        sys.exit("cargo is not on the PATH: install Rust from https://rustup.rs")
    return subprocess.run(["cargo", "build", "-p", "cvstudio-app", "-p", "cvstudio-mcp"],
                          cwd=CRATES).returncode == 0


def spawn(args) -> subprocess.Popen:
    exe = CRATES / "target" / "debug" / ("cvstudio-serve" + (".exe" if os.name == "nt" else ""))
    cmd = [str(exe), "--port", str(args.port), "--token", KEY, "--until-stdin-ends"]
    if args.workspace:
        cmd += ["--workspace", args.workspace]
    env = {**os.environ, "CVSTUDIO_PYTHON": sys.executable, "PYTHONUTF8": "1"}
    return subprocess.Popen(cmd, env=env, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)


def stop(proc: subprocess.Popen) -> None:
    proc.stdin.close()
    try:
        proc.wait(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()


def main() -> int:
    _reexec_in_venv()
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--port", type=int, default=8722)
    ap.add_argument("--workspace", default=None)
    ap.add_argument("--no-open", action="store_true")
    args = ap.parse_args()

    url = f"http://127.0.0.1:{args.port}/?token={KEY}"
    if not build():
        return 1
    last = stamps()
    proc = spawn(args)
    print(f"CV Studio dev  -> {url}", flush=True)
    print("save a file to restart; Ctrl+C to stop\n", flush=True)
    if not args.no_open:
        time.sleep(1.2)
        webbrowser.open(url)
    try:
        while True:
            time.sleep(0.6)
            now = stamps()
            changed = [f for f in now.keys() | last.keys() if now.get(f) != last.get(f)]
            if not changed:
                continue
            last = now
            print(f"changed: {', '.join(f.name for f in changed)} -> restarting", flush=True)
            stop(proc)
            if any(f.suffix in (".rs", ".toml") for f in changed) and not build():
                print("it does not build; fix it and save", flush=True)
                continue
            proc = spawn(args)
    except KeyboardInterrupt:
        print("\nstopping", flush=True)
        stop(proc)
    return 0


if __name__ == "__main__":
    sys.exit(main())
