"""The assistant beside the app: the user's own Claude Code, driven from here.

    python checks/assistanttest.py

Claude Code is not on the runner and no account is, so a stand-in `claude`
(written here, named by CVSTUDIO_CLAUDE_BIN) answers the way the real one
does: `auth status --json`, `auth login`, and `-p` with stream-json out. What
is checked is this side: the status the panel gets, the sign-in started, the
one command a turn runs (CV Studio's tools and nothing else), what the stream
becomes, one turn at a time, stopping, a new conversation, an API key in the
environment never reaching the turn, and released builds not having it at all.
"""

from __future__ import annotations

import json
import os
import stat
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(HERE))
SCRATCH = Path(tempfile.mkdtemp())
os.environ["XDG_DATA_HOME"] = str(SCRATCH / "data")
os.environ["LOCALAPPDATA"] = os.environ["XDG_DATA_HOME"]

import studio  # noqa: E402,F401
from studio_core import assistant as A  # noqa: E402
from studio_core import connectors as C  # noqa: E402
from studio_core import http_server as H  # noqa: E402
from studio_core import openapi as O  # noqa: E402
from studio_core.context import ctx  # noqa: E402

fails = 0


def check(name: str, ok: bool, detail: str = "") -> None:
    global fails
    print(f"  {'ok  ' if ok else 'FAIL'}  {name}{'  -> ' + detail if detail and not ok else ''}")
    fails += not ok


FAKE = r'''#!PYTHON
import json, os, sys, time
from pathlib import Path
d = Path(os.environ["FAKE_CLAUDE_DIR"])
state = d / "signed-in"
a = sys.argv[1:]
if a[:2] == ["auth", "status"]:
    print(json.dumps({"loggedIn": state.exists(), "authMethod": "claude.ai" if state.exists() else "none",
                      "subscriptionType": "max" if state.exists() else None,
                      "email": "someone@example.com", "orgName": "Someone's org"}))
    sys.exit(0)
if a[:2] == ["auth", "login"]:
    (d / "login-args.json").write_text(json.dumps(a))
    state.write_text("yes")
    sys.exit(0)
prompt = sys.stdin.read()
n = len(list(d.glob("turn-*.json")))
(d / f"turn-{n}.json").write_text(json.dumps({"argv": a, "prompt": prompt,
    "api_key": "ANTHROPIC_API_KEY" in os.environ, "cwd": os.getcwd()}))
out = lambda m: (print(json.dumps(m)), sys.stdout.flush())
if "SIGNEDOUT" in prompt:
    out({"type": "result", "is_error": True, "result": "Not logged in · Please run /login", "session_id": None})
    sys.exit(1)
out({"type": "system", "subtype": "init", "session_id": "sess-1",
     "mcp_servers": [{"name": "cv-studio", "status": "connected"}]})
if "SLOW" in prompt:
    time.sleep(30)
out({"type": "assistant", "message": {"content": [
    {"type": "tool_use", "id": "t1", "name": "mcp__cv-studio__list_cvs", "input": {}}]}})
out({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]}})
out({"type": "assistant", "message": {"content": [{"type": "text", "text": "You said: " + prompt}]}})
out({"type": "result", "is_error": False, "result": "done", "session_id": "sess-1"})
'''


def wait(turn_id: str, secs: float = 20) -> list[dict]:
    got, n, t0 = [], 0, time.time()
    while time.time() - t0 < secs:
        r = A.events(turn_id, n)
        got += r["events"]
        n = r["next"]
        if r["done"]:
            return got
        time.sleep(0.1)
    return got + [{"kind": "timeout"}]


def last_turn(d: Path) -> dict:
    files = sorted(d.glob("turn-*.json"), key=lambda f: int(f.stem.split("-")[1]))
    return json.loads(files[-1].read_text())


def main() -> int:
    d = SCRATCH / "fake"
    d.mkdir()
    exe = d / "claude"
    exe.write_text(FAKE.replace("PYTHON", sys.executable), encoding="utf-8")
    exe.chmod(exe.stat().st_mode | stat.S_IXUSR)
    os.environ["FAKE_CLAUDE_DIR"] = str(d)
    ctx.workspace = SCRATCH / "ws"
    ctx.workspace.mkdir()

    print("Finding Claude Code")
    os.environ["CVSTUDIO_CLAUDE_BIN"] = str(d / "nowhere")
    st = A.status()
    check("not installed says so", st["installed"] is False and st["signed_in"] is False, str(st))
    try:
        A.ask("hello")
        check("and a message is refused", False)
    except ValueError as e:
        check("and a message is refused", "not installed" in str(e), str(e))
    os.environ["CVSTUDIO_CLAUDE_BIN"] = str(exe)

    print("Signing in")
    st = A.status()
    check("installed, signed out", st["installed"] and not st["signed_in"], str(st))
    A.login()
    for _ in range(50):
        if A.status()["signed_in"]:
            break
        time.sleep(0.1)
    st = A.status()
    check("Claude Code's own sign-in is started, for a Claude plan",
          json.loads((d / "login-args.json").read_text()) == ["auth", "login", "--claudeai"])
    check("then it is signed in, on its plan", st["signed_in"] and st["plan"] == "max", str(st))
    check("and the panel is never told the account's email or organisation",
          "email" not in json.dumps(st) and "org" not in json.dumps(st).lower(), str(st))

    print("A turn")
    os.environ["ANTHROPIC_API_KEY"] = "sk-ant-not-a-real-key"
    turn = A.ask("-- what CVs do I have?")["turn"]
    evs = wait(turn)
    run = last_turn(d)
    argv = run["argv"]
    check("the message goes in on stdin, even one that starts with a dash",
          run["prompt"] == "-- what CVs do I have?" and "-- what CVs do I have?" not in argv)
    check("in the workspace", Path(run["cwd"]).resolve() == ctx.workspace.resolve(), run["cwd"])
    check("an API key in the environment does not reach it", run["api_key"] is False)
    flag = lambda f: argv[argv.index(f) + 1] if f in argv else None
    check("no built-in tools", flag("--tools") == "")
    check("only CV Studio's tools, allowed, and anything else refused without asking",
          "--strict-mcp-config" in argv and flag("--allowedTools") == f"mcp__{C.MCP_KEY}"
          and flag("--permission-mode") == "dontAsk", " ".join(argv))
    check("none of the user's own Claude Code settings", flag("--setting-sources") == "")
    mcp = json.loads(flag("--mcp-config") or "{}").get("mcpServers", {})
    entry = mcp.get(C.MCP_KEY, {})
    check("the MCP server is this workspace's",
          list(mcp) == [C.MCP_KEY] and entry.get("args", [])[-4:] ==
          ["--workspace", str(ctx.workspace), "--client", C.ASSISTANT_ID], json.dumps(mcp))
    check("as the assistant, so its changes are credited to it and not to Claude Desktop",
          C.ASSISTANT_ID not in C.AI_CLIENTS and C.client_label(C.ASSISTANT_ID) == "Assistant"
          and C.client_label("claude") == "Claude Desktop")
    check("a first message starts a conversation", "--resume" not in argv)
    kinds = [e["kind"] for e in evs]
    check("the stream becomes a tool used, its result, then text",
          kinds == ["tool", "tool_done", "text"], str(kinds))
    check("the tool is named as CV Studio names it", evs[0].get("name") == "list_cvs", str(evs[0]))
    check("and its text", evs[-1].get("text") == "You said: -- what CVs do I have?", str(evs[-1]))
    st = A.status()
    check("the conversation is kept to resume", st["has_session"] and not st["busy"], str(st))
    del os.environ["ANTHROPIC_API_KEY"]

    turn = A.ask("and the next one")["turn"]
    wait(turn)
    check("the next message resumes it", flag_of(last_turn(d)["argv"], "--resume") == "sess-1")

    print("One at a time, and stopping")
    turn = A.ask("SLOW please")["turn"]
    time.sleep(0.5)
    try:
        A.ask("another")
        check("a second message while one is answered is refused", False)
    except ValueError as e:
        check("a second message while one is answered is refused", "still answering" in str(e), str(e))
    check("and the panel is told it is busy", A.status()["busy"])
    A.stop()
    evs = wait(turn, 10)
    check("stopping ends the turn and says so", evs and evs[-1]["kind"] == "stopped", str(evs))

    print("Signed out mid-way, and a new conversation")
    evs = wait(A.ask("SIGNEDOUT")["turn"])
    err = [e for e in evs if e["kind"] == "error"]
    check("a turn that finds no sign-in says so, for the panel to offer it",
          err and err[0].get("signed_out") is True, str(evs))
    A.reset()
    check("a new conversation forgets the old one", not A.status()["has_session"])
    wait(A.ask("fresh")["turn"])
    check("and its first message does not resume", "--resume" not in last_turn(d)["argv"])
    try:
        A.ask("   ")
        check("an empty message is refused", False)
    except ValueError:
        check("an empty message is refused", True)

    print("Credited to the assistant")
    os.environ["CVSTUDIO_CLAUDE_CONFIG"] = str(SCRATCH / "claude_desktop_config.json")
    ctx.client_id, ctx.client_agent = C.ASSISTANT_ID, C.client_label(C.ASSISTANT_ID)
    try:
        studio.note_mcp_activity("list_cvs", "")
    finally:
        ctx.client_id = ctx.client_agent = None
    seen = C.mcp_activity().get("seen") or {}
    check("a call it makes is noted as the assistant's",
          (seen.get(C.ASSISTANT_ID) or {}).get("agent") == "Assistant", json.dumps(seen))
    check("and does not make Claude Desktop look connected",
          "claude" not in seen and C.ai_status("claude")["last_seen"] is None, json.dumps(seen))

    print("Not in a released build")
    import http.client
    srv = H.start_embedded_server(0, "k")
    port = srv.server_address[1]
    srv.config.own_ports.add(port)

    def ask(method: str, path: str) -> tuple[int, dict]:
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
        c.request(method, path, body=b"{}" if method == "POST" else None,
                  headers={"X-API-Key": "k", "Content-Type": "application/json"})
        r = c.getresponse()
        return r.status, json.loads(r.read() or b"{}")

    routes = [("GET", "/api/assistant"), ("GET", "/api/assistant/events"), ("POST", "/api/assistant/login"),
              ("POST", "/api/assistant/ask"), ("POST", "/api/assistant/stop"), ("POST", "/api/assistant/reset")]
    check("a source checkout has it", ask("GET", "/api/state")[1].get("assistant") is True
          and ask("GET", "/api/assistant")[0] == 200)
    sys.frozen = True
    try:
        got = {f"{m} {p}": ask(m, p)[0] for m, p in routes}
        shown = ask("GET", "/api/state")[1].get("assistant")
        listed = [p for p in O.openapi_spec()["paths"] if p.startswith("/api/assistant")]
    finally:
        del sys.frozen
        srv.shutdown()
    check("a frozen one answers none of its routes", set(got.values()) == {404}, json.dumps(got))
    check("tells the page to leave its button hidden", shown is False, str(shown))
    check("and does not list it in the reference", listed == [], str(listed))
    page = (Path(__file__).resolve().parent.parent / "static" / "index.html").read_text(encoding="utf-8")
    check("the button starts hidden", 'id="btn-asst" hidden' in page)

    print("Launching from a source checkout")
    launch = C.server_launch()
    if sys.prefix != sys.base_prefix:
        check("inside a virtualenv the venv's own python is kept, not the one it links to",
              launch["command"] == str(Path(sys.executable).absolute()), launch["command"])
    else:
        print("  skip  not in a virtualenv")

    print("every assistant check passes" if not fails else f"{fails} failed")
    return 1 if fails else 0


def flag_of(argv: list[str], f: str) -> str | None:
    return argv[argv.index(f) + 1] if f in argv else None


if __name__ == "__main__":
    sys.exit(main())
