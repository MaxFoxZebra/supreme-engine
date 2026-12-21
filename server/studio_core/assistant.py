"""The assistant beside the app: the user's own Claude Code, driven from here.

The connector puts CV Studio inside an AI client's chat. This is the other way
round: a conversation inside CV Studio, answered by the Claude Code the user
installed and signed in to themselves. The app never sees their password or a
token. Signing in runs Claude Code's own `claude auth login --claudeai`, which
opens Anthropic's page in the browser, and every turn is a `claude -p` that
uses whatever login Claude Code holds.

Each turn is one process, given CV Studio's own MCP server and nothing else:
no built-in tools (no shell, no file edits), no other MCP servers, none of the
user's Claude Code settings, hooks or plugins. What it changes, it changes
through the same tools an AI client uses, so the changes are marked as the
model's and reviewed in the app like any other client's.

Usage on a subscription through `claude -p` is programmatic use as Anthropic
counts it, and Anthropic has not said that a third-party app may start this
sign-in. That is why this is a prototype, and why released builds do not have
it: see available().
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import threading
import time
import uuid
from pathlib import Path

from . import connectors as _conn
from .context import ctx

# What the model is told on top of Claude Code's own prompt. Short: the tool
# descriptions already say how each one is used.
SYSTEM = (
    "You are the assistant inside CV Studio, a desktop app for CVs, cover letters "
    "and job applications. The user is talking to you from inside the app. Work "
    "only through the cv-studio tools: read before you write, keep changes to what "
    "was asked, and say in a sentence what you changed. The app shows every change "
    "you make for the user to keep or undo. Answer in the user's language."
)

# Signs that the person is not signed in to Claude, as Claude Code reports
# them on a turn. Lower case.
SIGNED_OUT = ("not logged in", "please run /login", "invalid api key", "authentication_error",
              "oauth token has expired", "login expired")

STATUS_TIMEOUT = 20
EVENTS_KEEP = 400          # per turn; a turn is a few dozen events
TEXT_MAX = 20_000          # one block of the model's text, as kept for the panel
INPUT_MAX = 8_000          # what the user can send in one message

_lock = threading.Lock()
_state: dict = {"session": None, "turn": None, "login": None}


def available() -> bool:
    """Whether this copy of the app has the assistant at all. Only a source
    checkout does: Anthropic does not let a third-party product offer the
    claude.ai sign-in without its approval, and a frozen build is one that
    goes to other people. No setting turns it on. Once approved, this is the
    one place to change."""
    return not getattr(sys, "frozen", False)


class Turn:
    """One message and everything that came back for it."""

    def __init__(self, prompt: str):
        self.id = uuid.uuid4().hex[:12]
        self.prompt = prompt
        self.events: list[dict] = []
        self.done = False
        self.proc: subprocess.Popen | None = None
        self.stopped = False
        self.started = time.time()
        self.lock = threading.Lock()

    def add(self, ev: dict) -> None:
        with self.lock:
            if len(self.events) < EVENTS_KEEP:
                self.events.append(ev)


# ---- finding Claude Code ---------------------------------------------------

def _candidates() -> list[Path]:
    """Where Claude Code is usually installed. An app opened from the Dock or
    the Start menu does not get the PATH a terminal has, so `which` alone
    misses the native installer's ~/.local/bin and Homebrew."""
    home = Path.home()
    if sys.platform == "win32":
        appdata = Path(os.environ.get("APPDATA") or home / "AppData" / "Roaming")
        return [home / ".local" / "bin" / "claude.exe", appdata / "npm" / "claude.cmd"]
    return [home / ".local" / "bin" / "claude", home / ".claude" / "local" / "claude",
            Path("/opt/homebrew/bin/claude"), Path("/usr/local/bin/claude")]


def find_claude() -> str | None:
    """The `claude` executable, or None when Claude Code is not installed.
    CVSTUDIO_CLAUDE_BIN names another one (the checks use a stand-in)."""
    override = os.environ.get("CVSTUDIO_CLAUDE_BIN")
    if override:
        return override if Path(override).is_file() else None
    found = shutil.which("claude")
    if found:
        return found
    return next((str(p) for p in _candidates() if p.is_file()), None)


def _env() -> dict:
    """Claude Code's environment for a turn. An API key in the environment
    would win over the Claude sign-in and bill the Console instead of the
    plan the user signed in with here, so it is left out."""
    env = {k: v for k, v in os.environ.items()
           if k not in ("ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDECODE")}
    bin_dir = str(Path(find_claude() or "").parent)
    if bin_dir and bin_dir not in env.get("PATH", "").split(os.pathsep):
        env["PATH"] = bin_dir + os.pathsep + env.get("PATH", "")
    return env


def _no_window() -> dict:
    return {"creationflags": subprocess.CREATE_NO_WINDOW} if sys.platform == "win32" else {}


# ---- signing in ------------------------------------------------------------

def status() -> dict:
    """Whether Claude Code is there and signed in, and with what. Only what
    the panel needs: never the account's email or organisation."""
    exe = find_claude()
    turn = _state["turn"]
    out = {"installed": bool(exe), "signed_in": False, "method": None, "plan": None,
           "busy": bool(turn and not turn.done),
           "has_session": bool(_state["session"])}
    if not exe:
        return out
    try:
        r = subprocess.run([exe, "auth", "status", "--json"], capture_output=True, text=True,
                           timeout=STATUS_TIMEOUT, env=_env(), stdin=subprocess.DEVNULL,
                           **_no_window())
        data = json.loads(r.stdout or "{}")
    except (OSError, subprocess.SubprocessError, ValueError):
        out["error"] = "Claude Code did not say whether it is signed in."
        return out
    out["signed_in"] = bool(data.get("loggedIn"))
    out["method"] = data.get("authMethod")
    out["plan"] = data.get("subscriptionType") or data.get("planTier")
    return out


def login() -> dict:
    """Start Claude Code's own sign-in, which opens Anthropic's page in the
    browser. The panel asks status() again until it says signed in."""
    exe = find_claude()
    if not exe:
        raise ValueError("Claude Code is not installed.")
    prev = _state["login"]
    if prev is not None and prev.poll() is None:
        return {"started": True}
    _state["login"] = subprocess.Popen(
        [exe, "auth", "login", "--claudeai"], stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=_env(), **_no_window())
    return {"started": True}


# ---- a turn ----------------------------------------------------------------

def command(exe: str, session: str | None) -> list[str]:
    """The `claude -p` for one turn: CV Studio's MCP server and nothing else."""
    entry = _conn.ai_entry(_conn.ASSISTANT_ID)
    mcp = json.dumps({"mcpServers": {_conn.MCP_KEY: {"type": "stdio", **entry}}})
    cmd = [exe, "-p", "--output-format", "stream-json", "--verbose",
           "--mcp-config", mcp, "--strict-mcp-config",
           "--tools", "",
           "--allowedTools", f"mcp__{_conn.MCP_KEY}",
           "--permission-mode", "dontAsk",
           "--setting-sources", "",
           "--append-system-prompt", SYSTEM]
    if session:
        cmd += ["--resume", session]
    return cmd


def _tool_name(name: str) -> str:
    """read_cv, not mcp__cv-studio__read_cv."""
    return name.split("__")[-1] if name.startswith("mcp__") else name


def _brief(inp) -> str:
    """One line of what a tool was called with, for the panel."""
    if not isinstance(inp, dict):
        return ""
    for k in ("path", "job_id", "company", "name", "query", "status"):
        if inp.get(k):
            return str(inp[k])[:80]
    return ""


def _translate(turn: Turn, msg: dict) -> None:
    """One line of Claude Code's stream as what the panel shows."""
    kind = msg.get("type")
    if kind == "system" and msg.get("subtype") == "init":
        if msg.get("session_id"):
            _state["session"] = msg["session_id"]
        for srv in msg.get("mcp_servers") or []:
            if srv.get("name") == _conn.MCP_KEY and srv.get("status") not in ("connected", None):
                turn.add({"kind": "error", "text": "CV Studio's tools did not start for the assistant."})
    elif kind == "assistant":
        for block in (msg.get("message") or {}).get("content") or []:
            if block.get("type") == "text" and block.get("text", "").strip():
                turn.add({"kind": "text", "text": block["text"][:TEXT_MAX]})
            elif block.get("type") == "tool_use":
                turn.add({"kind": "tool", "id": block.get("id"), "name": _tool_name(block.get("name", "")),
                          "detail": _brief(block.get("input"))})
    elif kind == "user":
        for block in (msg.get("message") or {}).get("content") or []:
            if isinstance(block, dict) and block.get("type") == "tool_result":
                turn.add({"kind": "tool_done", "id": block.get("tool_use_id"),
                          "error": bool(block.get("is_error"))})
    elif kind == "result":
        if msg.get("session_id"):
            _state["session"] = msg["session_id"]
        text = str(msg.get("result") or "")
        if msg.get("is_error"):
            signed_out = any(s in text.lower() for s in SIGNED_OUT)
            turn.add({"kind": "error", "signed_out": signed_out,
                      "text": "Claude is not signed in." if signed_out else (text[:600] or "Claude stopped with an error.")})


def _run(turn: Turn, cmd: list[str]) -> None:
    err_tail: list[str] = []
    try:
        proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True, encoding="utf-8",
                                errors="replace", cwd=str(ctx.workspace), env=_env(),
                                **_no_window())
    except OSError as exc:
        turn.add({"kind": "error", "text": f"Claude Code could not be started: {exc}"})
        turn.done = True
        return
    turn.proc = proc

    def drain_err():
        for line in proc.stderr:
            err_tail.append(line.rstrip())
            del err_tail[:-20]
    threading.Thread(target=drain_err, daemon=True).start()
    # The message goes in on stdin, not as an argument: one that starts with
    # a dash would otherwise be read as a flag.
    try:
        proc.stdin.write(turn.prompt)
        proc.stdin.close()
    except OSError:
        pass
    saw_result = False
    for line in proc.stdout:
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        saw_result = saw_result or msg.get("type") == "result"
        _translate(turn, msg)
    code = proc.wait()
    if turn.stopped:
        turn.add({"kind": "stopped"})
    elif code and not saw_result:
        text = " ".join(err_tail[-3:])
        signed_out = any(s in text.lower() for s in SIGNED_OUT)
        turn.add({"kind": "error", "signed_out": signed_out,
                  "text": "Claude is not signed in." if signed_out else (text[:600] or "Claude Code stopped.")})
    turn.done = True


def ask(prompt: str) -> dict:
    """Send one message. The answer arrives as events(); one turn at a time."""
    prompt = str(prompt or "").strip()
    if not prompt:
        raise ValueError("Write a message first.")
    if len(prompt) > INPUT_MAX:
        raise ValueError("That message is too long.")
    exe = find_claude()
    if not exe:
        raise ValueError("Claude Code is not installed.")
    with _lock:
        cur = _state["turn"]
        if cur is not None and not cur.done:
            raise ValueError("Claude is still answering.")
        turn = Turn(prompt)
        _state["turn"] = turn
        cmd = command(exe, _state["session"])
    threading.Thread(target=_run, args=(turn, cmd), daemon=True, name="assistant-turn").start()
    return {"turn": turn.id}


def events(turn_id: str, after: int = 0) -> dict:
    """What a turn has produced since `after`, and whether it is over."""
    turn = _state["turn"]
    if turn is None or turn.id != turn_id:
        return {"events": [], "next": after, "done": True}
    with turn.lock:
        new = turn.events[after:]
        n = len(turn.events)
    return {"events": new, "next": n, "done": turn.done and n == after + len(new)}


def stop() -> dict:
    """Stop the turn under way. What it already changed stays, for review."""
    turn = _state["turn"]
    if turn is not None and not turn.done and turn.proc is not None:
        turn.stopped = True
        turn.proc.terminate()
    return {"stopped": True}


def reset() -> dict:
    """Start a new conversation: the next message does not resume this one."""
    stop()
    _state["session"] = None
    return {"reset": True}
