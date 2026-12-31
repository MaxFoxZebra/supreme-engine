"""The assistant beside the app, on a plan the user already pays for.

    python checks/assistanttest.py

No account is on the runner, so both are stand-ins written here. A `claude`
(named by CVSTUDIO_CLAUDE_BIN) answers the way Claude Code does: `auth status
--json`, `auth login`, and `-p` with stream-json out. And a small server is
OpenAI: its sign-in page, tokens, keys, models and Responses API. What is
checked is this side: what the panel is told and never told, the one command a
Claude turn runs, that a ChatGPT sign-in only counts when all of it is right,
that tokens stay in a file of the user's own and are renewed once, what is
sent to the model, and CV Studio's real tools being used by it.
"""

from __future__ import annotations

import base64
import hashlib
import json
import os
import re
import random
import stat
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from app import App, Checks

check = Checks("assistant")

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
    {"type": "tool_use", "id": "t1", "name": "mcp__cv-studio__workspace_info", "input": {}}]}})
out({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]}})
out({"type": "assistant", "message": {"content": [{"type": "text", "text": "You said: " + prompt}]}})
out({"type": "result", "is_error": False, "result": "done", "session_id": "sess-1"})
'''


# --- OpenAI, as far as this asks it --------------------------------------------

def b64(b: bytes) -> str:
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


class Key:
    """An RSA key made for this run: nothing worth keeping is ever signed."""

    def __init__(self):
        def prime(bits: int) -> int:
            while True:
                p = random.getrandbits(bits) | (3 << (bits - 2)) | 1
                if p % 65537 != 1 and all(p % q for q in (3, 5, 7, 11, 13, 17, 19, 23)) \
                        and all(pow(b, p - 1, p) == 1 for b in (2, 3, 5, 7)):
                    return p
        p, q = prime(1024), prime(1024)
        self.n, self.d = p * q, pow(65537, -1, (p - 1) * (q - 1))

    def jwk(self) -> dict:
        return {"kty": "RSA", "kid": "k1", "alg": "RS256", "use": "sig",
                "n": b64(self.n.to_bytes(256, "big")), "e": "AQAB"}

    def token(self, claims: dict) -> str:
        signed = ".".join(b64(json.dumps(x).encode()) for x in ({"alg": "RS256", "kid": "k1"}, claims))
        info = bytes.fromhex("3031300d060960864801650304020105000420") + hashlib.sha256(signed.encode()).digest()
        padded = int.from_bytes(b"\0\1" + b"\xff" * (253 - len(info)) + b"\0" + info, "big")
        return f"{signed}.{b64(pow(padded, self.d, self.n).to_bytes(256, 'big'))}"


class OpenAI:
    """What it was asked, and how it is to answer."""

    def __init__(self):
        self.key, self.forged = Key(), Key()
        self.pages: list[dict] = []        # authorize requests, by their query
        self.forms: list[tuple[str, dict]] = []
        self.asks: list[dict] = []         # inference bodies
        self.bearers: list[str] = []
        self.script: list = []             # one answer a request
        self.claims: dict = {}             # to put a claim wrong
        self.sign = self.key
        self.scope = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct"
        self.refuse = None                 # the token endpoint's next refusal
        self.lasts = 3600
        self.count = 0
        srv = self.server = ThreadingHTTPServer(("127.0.0.1", 0), type("H", (Handler,), {"ai": self}))
        self.url = f"http://127.0.0.1:{srv.server_address[1]}"
        threading.Thread(target=srv.serve_forever, daemon=True).start()

    def tokens(self, form: dict) -> tuple[int, dict]:
        if self.refuse:
            code, self.refuse = self.refuse, None
            return 400, {"error": code}
        self.count += 1
        page = self.pages[-1]
        claims = {"iss": self.url, "aud": form["client_id"], "sub": "user-1", "email": "someone@example.com",
                  "nonce": page["nonce"], "iat": int(time.time()), "exp": int(time.time()) + 600, **self.claims}
        said = {"access_token": f"access-{self.count}", "refresh_token": f"refresh-{self.count}",
                "token_type": "Bearer", "expires_in": self.lasts, "scope": self.scope}
        if form["grant_type"] == "authorization_code":
            said["id_token"] = self.sign.token(claims)
        return 200, said


class Handler(BaseHTTPRequestHandler):
    ai: OpenAI

    def log_message(self, *_):
        pass

    def say(self, status: int, body, ctype="application/json"):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/.well-known/jwks.json":
            return self.say(200, {"keys": [self.ai.key.jwk()]})
        if self.path == "/v1/models":
            return self.say(200, {"models": [
                {"slug": "hidden", "display_name": "Hidden", "visibility": "hide"},
                {"slug": "gpt-big", "display_name": "GPT Big", "visibility": "list"},
                {"slug": "gpt-small", "display_name": "GPT Small", "visibility": "list"}]})
        self.say(404, {})

    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if self.path == "/v1/responses":
            self.ai.asks.append(json.loads(raw))
            self.ai.bearers.append(self.headers.get("Authorization"))
            status, body = self.ai.script.pop(0)
            if status != 200:
                return self.say(status, body)
            events = "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in body)
            return self.say(200, events.encode(), "text/event-stream")
        form = {k: v[0] for k, v in urllib.parse.parse_qs(raw.decode()).items()}
        self.ai.forms.append((self.path, form))
        if self.path == "/api/accounts/oauth/token":
            return self.say(*self.ai.tokens(form))
        if self.path == "/api/accounts/oauth/revoke":
            return self.say(200, b"")
        self.say(404, {})


def says(text: str) -> tuple[int, list]:
    return 200, [{"type": "response.output_item.done", "item": {"type": "message", "role": "assistant", "id": "m1",
                  "content": [{"type": "output_text", "text": text}]}},
                 {"type": "response.completed", "response": {}}]


def uses(*calls: tuple[str, dict]) -> tuple[int, list]:
    made = [{"type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "sealed"}]
    made += [{"type": "function_call", "id": f"fc_{i}", "call_id": f"call_{i}", "namespace": "cv_studio",
              "name": name, "arguments": json.dumps(args)} for i, (name, args) in enumerate(calls)]
    return 200, [*({"type": "response.output_item.done", "item": m} for m in made),
                 {"type": "response.completed", "response": {}}]


# --- this side -----------------------------------------------------------------

class Panel:
    """The panel, as the interface drives it."""

    def __init__(self, app: App):
        self.app = app

    def status(self) -> dict:
        return self.app.get("/api/assistant")

    def ask(self, text: str) -> str:
        return self.app.post("/api/assistant/ask", {"prompt": text})["turn"]

    def wait(self, turn: str, secs: float = 60) -> list[dict]:
        got, n, end = [], 0, time.time() + secs
        while time.time() < end:
            r = self.app.get("/api/assistant/events", turn=turn, after=n)
            got += r["events"]
            n = r["next"]
            if r["done"]:
                return got
            time.sleep(0.05)
        return got + [{"kind": "timeout"}]

    def say(self, text: str) -> list[dict]:
        return self.wait(self.ask(text))

    def refused(self, text: str) -> str:
        return self.app.refused("/api/assistant/ask", {"prompt": text})


def until(what, secs: float = 10):
    end = time.time() + secs
    while time.time() < end:
        if got := what():
            return got
        time.sleep(0.05)
    return None


def flag(argv: list[str], f: str) -> str | None:
    return argv[argv.index(f) + 1] if f in argv else None


def claude(app: App, panel: Panel, d: Path, exe: Path) -> None:
    def last() -> dict:
        files = sorted(d.glob("turn-*.json"), key=lambda f: int(f.stem.split("-")[1]))
        return json.loads(files[-1].read_text())

    print("Finding Claude Code")
    st = panel.status()
    check("not installed says so", not st["claude"]["installed"] and not st["claude"]["signed_in"], st)
    check("and a message is refused", "not installed" in panel.refused("hello"))
    exe.write_text(FAKE.replace("PYTHON", sys.executable), encoding="utf-8")
    exe.chmod(exe.stat().st_mode | stat.S_IXUSR)

    print("Signing in with Claude")
    st = panel.status()["claude"]
    check("installed, signed out", st["installed"] and not st["signed_in"], st)
    app.post("/api/assistant/login", {"with": "claude"})
    st = until(lambda: (s := panel.status())["claude"]["signed_in"] and s) or panel.status()
    check("Claude Code's own sign-in is started, for a Claude plan",
          json.loads((d / "login-args.json").read_text()) == ["auth", "login", "--claudeai"])
    check("then it is signed in, on its plan", st["claude"]["signed_in"] and st["claude"]["plan"] == "max", st)
    check("and the panel is never told the account's email or organisation",
          "example.com" not in json.dumps(st) and "org" not in json.dumps(st).lower(), st)

    print("A turn with Claude")
    evs = panel.say("-- what CVs do I have?")
    run = last()
    argv = run["argv"]
    check("the message goes in on stdin, even one that starts with a dash",
          run["prompt"] == "-- what CVs do I have?" and "-- what CVs do I have?" not in argv)
    check("in the workspace", Path(run["cwd"]).resolve() == app.ws.resolve(), run["cwd"])
    check("an API key in the environment does not reach it", run["api_key"] is False)
    check("no built-in tools", flag(argv, "--tools") == "")
    check("only CV Studio's tools, allowed, and anything else refused without asking",
          "--strict-mcp-config" in argv and flag(argv, "--allowedTools") == "mcp__cv-studio"
          and flag(argv, "--permission-mode") == "dontAsk", argv)
    check("none of the user's own Claude Code settings", flag(argv, "--setting-sources") == "")
    mcp = json.loads(flag(argv, "--mcp-config") or "{}").get("mcpServers", {})
    entry = mcp.get("cv-studio", {})
    check("the MCP server is this workspace's, and knows it is the assistant asking",
          list(mcp) == ["cv-studio"] and "cvstudio-mcp" in entry["command"]
          and entry.get("args") == ["--workspace", str(app.ws), "--client", "assistant"], mcp)
    check("a first message starts a conversation", "--resume" not in argv)
    kinds = [e["kind"] for e in evs]
    check("the stream becomes a tool used, its result, then text", kinds == ["tool", "tool_done", "text"], evs)
    check("the tool is named as CV Studio names it", evs[0].get("name") == "workspace_info", evs[0])
    check("and its text", evs[-1].get("text") == "You said: -- what CVs do I have?", evs[-1])
    st = panel.status()
    check("the conversation is kept to resume", st["has_session"] and not st["busy"], st)
    panel.say("and the next one")
    check("the next message resumes it", flag(last()["argv"], "--resume") == "sess-1")

    print("One at a time, and stopping")
    turn = panel.ask("SLOW please")
    check("a second message while one is answered is refused", "still answering" in panel.refused("another"))
    check("and the panel is told it is busy", panel.status()["busy"])
    until(lambda: "SLOW" in last()["prompt"])
    app.post("/api/assistant/stop")
    evs = panel.wait(turn, 5)
    check("stopping ends the turn and says so", evs and evs[-1]["kind"] == "stopped", evs)

    print("Signed out midway, and a new conversation")
    err = [e for e in panel.say("SIGNEDOUT") if e["kind"] == "error"]
    check("a turn that finds no sign-in says so, for the panel to offer it",
          err and err[0].get("signed_out") is True, err)
    app.post("/api/assistant/reset")
    check("a new conversation forgets the old one", not panel.status()["has_session"])
    panel.say("fresh")
    check("and its first message does not resume", "--resume" not in last()["argv"])
    check("an empty message is refused", panel.refused("   "))
    check("and one that is far too long", "too long" in panel.refused("x" * 9000))


def visit(back: str, **query) -> tuple[int, str]:
    try:
        with urllib.request.urlopen(f"{back}?{urllib.parse.urlencode(query)}", timeout=30) as r:
            return r.status, r.read().decode()
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


def chatgpt(app: App, panel: Panel, ai: OpenAI, page: Path) -> None:
    kept = app.data / "assistant.json"
    file = lambda: json.loads(kept.read_text())

    def start() -> dict:
        page.unlink(missing_ok=True)
        app.post("/api/assistant/login", {"with": "chatgpt"})
        url = urllib.parse.urlsplit(page.read_text())
        q = dict(urllib.parse.parse_qsl(url.query))
        ai.pages.append(q)
        q["at"] = f"{url.scheme}://{url.netloc}{url.path}"
        return q

    def settled() -> dict:
        return until(lambda: (s := panel.status()["chatgpt"]) and not s["waiting"] and s)

    print("Signing in with ChatGPT")
    q = start()
    check("OpenAI's own page is opened", q["at"] == f"{ai.url}/api/accounts/authorize", q["at"])
    check("asking to use the plan, for a client of its own",
          q["client_id"] == "dynamic_agent_client" and q["agent_name_hint"] == "CV Studio"
          and "chatgpt.tokens.use.direct" in q["scope"].split() and q["resource"] == "https://api.openai.com/v1", q)
    # OpenAI refuses the page over anything but a URN here.
    host = q["ext_agent_host_id"]
    check("naming this machine the way OpenAI asks for", bool(re.fullmatch(
        r"urn:uuid:[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}", host)), host)
    check("to come back to this machine only", q["redirect_uri"].startswith("http://127.0.0.1:")
          and q["redirect_uri"].endswith("/auth/callback"), q["redirect_uri"])
    check("with what only it can finish", q["code_challenge_method"] == "S256" and q["state"] and q["nonce"])
    back = q["redirect_uri"]
    check("a visit that does not know the state gets nothing",
          visit(back, code="c", state="guess", client_id="oaiapp_1")[0] == 404 and not ai.forms)
    visit(back, error="access_denied", state=q["state"])
    st = settled()
    check("saying no is said, and signs nothing in", not st["signed_in"] and "said no" in st["error"], st)

    def attempt(client="oaiapp_1") -> dict:
        q = start()
        visit(q["redirect_uri"], code="the-code", state=q["state"], **({"client_id": client} if client else {}))
        return settled()

    for what, wrong in [("for another app", {"aud": "oaiapp_other"}), ("of another sign-in", {"nonce": "old"}),
                        ("from somebody else", {"iss": "https://example.com"}),
                        ("that has ended", {"exp": int(time.time()) - 60})]:
        ai.claims = wrong
        check(f"an ID token {what} is refused", not attempt()["signed_in"])
    ai.claims, ai.sign = {}, ai.forged
    check("and one OpenAI did not sign", not attempt()["signed_in"])
    ai.sign = ai.key
    check("and an answer without a client", not attempt(client=None)["signed_in"])
    full, ai.scope = ai.scope, "openid profile email"
    st = attempt()
    check("without leave to use the plan, it says what to do", not st["signed_in"] and "allow it" in st["error"], st)
    ai.scope = full
    q = start()
    check("the client it was given is used from then on",
          q["client_id"] == "oaiapp_1" and "agent_name_hint" not in q, q)
    check("and this machine is still the same one", q["ext_agent_host_id"] == host, q)
    said = visit(q["redirect_uri"], code="the-code", state=q["state"])[1]
    st = settled()
    check("signed in", st["signed_in"] and not st["error"] and "signed in" in said, st)
    form = ai.forms[-1][1]
    proof = b64(hashlib.sha256(form["code_verifier"].encode()).digest())
    check("proving it is who asked", proof == q["code_challenge"] and form["redirect_uri"] == q["redirect_uri"]
          and form["client_id"] == "oaiapp_1", form)
    check("the plan's models are offered, the first one chosen",
          [m["id"] for m in st["models"]] == ["gpt-big", "gpt-small"] and st["model"] == "gpt-big", st)
    whole = panel.status()
    check("and it is who answers now", whole["use"] == "chatgpt", whole)
    check("no token and no address is ever shown to the page",
          not any(s in json.dumps(whole) for s in ("access-", "refresh-", "example.com", "user-1")), whole)
    if os.name != "nt":
        check("the file with the tokens is the user's alone", stat.S_IMODE(kept.stat().st_mode) == 0o600)

    print("A turn with ChatGPT")
    ai.script = [uses(("workspace_info", {})), says("You have one CV.")]
    evs = panel.say("what CVs do I have?")
    check("a tool, its result, and text",
          [e["kind"] for e in evs] == ["tool", "tool_done", "text"] and evs[0]["name"] == "workspace_info"
          and evs[1]["error"] is False and evs[2]["text"] == "You have one CV.", evs)
    first, second = ai.asks[-2:]
    check("nothing is kept by OpenAI", first["store"] is False and first["stream"] is True)
    check("and nothing sent that a plan may not", not {"temperature", "user", "metadata", "truncation", "top_p",
          "max_output_tokens", "previous_response_id", "conversation"} & set(first), list(first))
    check("on the plan", ai.bearers[-1].startswith("Bearer access-"))
    space = first["tools"][0]
    names = [t["name"] for t in space["tools"]]
    check("CV Studio's tools and nothing else", len(first["tools"]) == 1 and space["type"] == "namespace"
          and {"workspace_info", "write_cv", "add_job"} <= set(names), names)
    check("none that is only for a view", all(t["type"] == "function" and t["parameters"] for t in space["tools"])
          and "page_view" not in names, names)
    kinds = [i["type"] for i in second["input"]]
    check("the next step has all of the one before, its reasoning included",
          kinds == ["message", "reasoning", "function_call", "function_call_output"]
          and second["input"][1]["encrypted_content"] == "sealed", kinds)
    out = second["input"][3]
    check("and what the tool really said", out["call_id"] == "call_0"
          and ".yaml" in json.dumps(out["output"]), out)

    ai.script = [uses(("add_job", {"company": "Acme", "title": "Engineer"}), ("nonsense", {})),
                 says("Added.")]
    evs = panel.say("add Acme")
    check("it changes the user's own applications", [j["company"] for j in app.jobs()] == ["Acme"], evs)
    check("a tool that is not there is an answer, not the end",
          [e.get("error") for e in evs if e["kind"] == "tool_done"] == [False, True] and evs[-1]["text"] == "Added.", evs)
    check("the conversation goes on from before", ai.asks[-2]["input"][0]["content"][0]["text"] == "what CVs do I have?")
    seen = json.loads((app.ws / ".cvstudio-mcp.json").read_text())
    check("credited to the assistant, and not to Claude Desktop",
          {(e["by"], e["agent"]) for e in seen} == {("assistant", "Assistant")}, seen)
    app.post("/api/assistant/choose", {"model": "gpt-small", "told": True})
    ai.script = [says("Small.")]
    panel.say("hello")
    check("another model can be chosen", ai.asks[-1]["model"] == "gpt-small" and panel.status()["chatgpt"]["told"])

    print("When something is wrong")
    was = file()["refresh_token"]
    ai.script = [(401, {"detail": "expired"}), says("Back.")]
    evs = panel.say("again")
    check("a token taken back early is renewed, once, and the message answered",
          evs[-1].get("text") == "Back." and ai.forms[-1][1]["refresh_token"] == was
          and file()["refresh_token"] != was, evs)
    old = file()
    kept.write_text(json.dumps({**old, "expires_at": 0}))
    ai.script = [says("Renewed.")]
    n = ai.count
    check("and one about to end, before it is used", panel.say("x")[-1].get("text") == "Renewed."
          and ai.count == n + 1 and ai.bearers[-1] == f"Bearer access-{ai.count}")
    limit = {"error": {"code": "subscription_sharing_usage_limit_exceeded", "message": "limit"}}
    ai.script = [(429, limit)]
    evs = panel.say("x")
    check("the plan's limit is said as that", evs[-1].get("limit") is True and "limit" in evs[-1]["text"], evs)
    ai.script = [(503, {"error": {"code": "subscription_sharing_usage_unavailable"}}), says("Here.")]
    check("busy is asked again", panel.say("x")[-1].get("text") == "Here.")
    ai.script = [(200, [{"type": "response.failed", "response": {"error": {"code": "server", "message": "It broke."}}}])]
    check("a failure midway is said", panel.say("x")[-1] == {"kind": "error", "text": "It broke."})
    ai.script = [(200, [{"type": "response.created"}])]
    check("and an answer cut off", "cut off" in panel.say("x")[-1]["text"])
    ai.script = [says("Fine.")]
    panel.say("still there?")
    roles = [i["type"] for i in ai.asks[-1]["input"]]
    check("what failed leaves the conversation whole", roles.count("function_call") == roles.count("function_call_output"))
    kept.write_text(json.dumps({**file(), "expires_at": 0}))
    ai.refuse = "invalid_grant"
    evs = panel.say("x")
    check("a sign-in that was ended elsewhere is offered again",
          evs[-1].get("signed_out") is True and not panel.status()["chatgpt"]["signed_in"], evs)
    check("still as the same app", file()["client_id"] == "oaiapp_1")

    print("Signing out")
    attempt(client=None)
    token = file()["refresh_token"]
    check("OpenAI is told", app.post("/api/assistant/logout")["told"] is True
          and ai.forms[-1] == ("/api/accounts/oauth/revoke",
                               {"token": token, "token_type_hint": "refresh_token", "client_id": "oaiapp_1"}))
    check("and nothing to sign in with is left here", not {"access_token", "refresh_token", "id_token"} & set(file())
          and not panel.status()["chatgpt"]["signed_in"], list(file()))


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp).resolve()
        exe, page, ai = d / "claude", d / "page", OpenAI()
        env = {"FAKE_CLAUDE_DIR": str(d), "CVSTUDIO_CLAUDE_BIN": str(exe), "CVSTUDIO_SIGN_IN_PAGE": str(page),
               "CVSTUDIO_OPENAI_AUTH": ai.url, "CVSTUDIO_OPENAI_API": ai.url + "/v1",
               "ANTHROPIC_API_KEY": "sk-ant-not-a-real-key"}
        with App(env=env) as app:
            panel = Panel(app)
            check("a development build has it", app.get("/api/state")["assistant"] is True
                  and any(p.startswith("/api/assistant") for p in app.get("/api/openapi.json")["paths"]))
            claude(app, panel, d, exe)
            chatgpt(app, panel, ai, page)
    page = (Path(__file__).resolve().parent.parent / "static" / "index.html").read_text(encoding="utf-8")
    check("the button starts hidden, for the builds without it", 'id="btn-asst" hidden' in page)
    return check.done()


if __name__ == "__main__":
    sys.exit(main())
