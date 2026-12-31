"""Speak MCP over stdio exactly as Claude Desktop does: spawn the configured
command, handshake, list the tools, call them, and check what comes back.

    python checks/mcpclient.py [command --workspace a-scratch-folder ...]

With no command it is cvstudio-mcp as last built, on a workspace thrown away
afterwards. A command needs a scratch --workspace: the check writes in it."""
import json, subprocess, sys, threading, queue, base64, time, pathlib


class Client:
    def __init__(self, command, args, env=None):
        self.p = subprocess.Popen([command, *args], env=env, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                  bufsize=0)
        self.q, self.n = queue.Queue(), 0
        threading.Thread(target=self._read, daemon=True).start()
        self.err = []
        threading.Thread(target=self._read_err, daemon=True).start()

    def _read(self):
        for line in self.p.stdout:
            line = line.strip()
            if line:
                try:
                    self.q.put(json.loads(line))
                except ValueError:
                    self.err.append(b"non-json on stdout: " + line[:200])

    def _read_err(self):
        for line in self.p.stderr:
            self.err.append(line.rstrip())

    def send(self, method, params=None, notify=False):
        msg = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        if not notify:
            self.n += 1
            msg["id"] = self.n
        self.p.stdin.write((json.dumps(msg) + "\n").encode())
        self.p.stdin.flush()
        if notify:
            return None
        deadline = time.time() + 120
        while time.time() < deadline:
            try:
                m = self.q.get(timeout=1)
            except queue.Empty:
                if self.p.poll() is not None:
                    raise RuntimeError(f"server exited {self.p.returncode}: "
                                       + b"\n".join(self.err[-6:]).decode(errors="replace"))
                continue
            if m.get("id") == self.n:
                return m
        raise RuntimeError("timed out waiting for " + method)

    def close(self):
        try:
            self.p.stdin.close(); self.p.wait(timeout=5)
        except Exception:
            self.p.kill()


fails = []
def check(name, ok, detail=""):
    print(f"  {'ok  ' if ok else 'FAIL'}  {name}" + (f"  -> {detail}" if detail else ""))
    if not ok:
        fails.append(name)


if __name__ == "__main__":
    command, *args = sys.argv[1:] or [None]
    # It creates, edits and deletes, so never in the folder a connector picks by
    # itself, which is the user's own, nor with their app data.
    if command and "--workspace" not in args:
        sys.exit("name a scratch folder: mcpclient.py <command> --workspace <folder>")
    import atexit, shutil, tempfile
    from app import program, sandbox
    root = pathlib.Path(tempfile.mkdtemp()).resolve()
    atexit.register(shutil.rmtree, root, ignore_errors=True)
    env = sandbox(root)
    if command:
        env.pop("CVSTUDIO_PYTHON")      # a packaged one draws with what is beside it
    else:
        command, args = str(program("cvstudio-mcp")), ["--workspace", str(root / "ws"), "--client", "claude"]
    c = Client(command, args, env)

    r = c.send("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                              "clientInfo": {"name": "claude-ai", "version": "1"}})
    res = r.get("result", {})
    check("initialize handshake", "capabilities" in res,
          res.get("serverInfo", {}).get("name", ""))
    check("server sends its usage instructions",
          "render_cv" in (res.get("instructions") or ""))
    c.send("notifications/initialized", {}, notify=True)

    r = c.send("tools/list")
    tools = {t["name"]: t for t in r["result"]["tools"]}
    documents = {"read_cv", "write_cv", "edit_cv_fields", "create_cv", "render_cv",
                 "ats_check", "workspace_info", "translate_cv", "write_letter",
                 "file_history", "record_job_scan", "decide_job_scan", "set_base_cv",
                 "open_studio"}
    applications = {"list_jobs", "read_job", "find_job", "set_job_status",
                    "update_job_tracking", "add_job", "save_interview_prep", "score_job",
                    "read_posting", "job_stats", "show_application", "today"}
    # Claude Code cuts what is longer than this short.
    check("the instructions are short enough to be read whole",
          len(res.get("instructions") or "") < 4000, str(len(res.get("instructions") or "")))
    # The views' own tools act as the user. This client shows no views, so it
    # is not told about them, and cannot call the ones that act by name either.
    view_only = {"review_change", "page_view_data", "edit_on_page", "job_view_data"}
    check("every tool is advertised", set(tools) == documents | applications,
          ",".join(sorted(set(tools) ^ (documents | applications))) or "exact match")
    # One that acts: moving an application, as if clicked on its card.
    r = c.send("tools/call", {"name": "job_view_data", "arguments": {
        "what": "status", "job_id": "x", "status": "applied"}})
    refused = r.get("result", {}).get("isError") is True or "error" in r
    check("the views' own tools are neither listed nor callable without views",
          not (set(tools) & view_only) and refused, json.dumps(r)[:120])
    check("no delete tool reaches the applications",
          not any("delete" in t or "remove" in t for t in tools),
          ",".join(sorted(tools)))
    # Structural, not advisory: a model cannot rename a company because no
    # parameter exists to do it with. A title can only be set to the one its
    # posting gives, which the next checks try.
    writers = ("set_job_status", "update_job_tracking")
    params = {p for t in writers for p in tools[t]["inputSchema"]["properties"]}
    check("no write tool can rename or overwrite",
          not ({"company", "notes"} & params), ",".join(sorted(params)))
    check("tool descriptions survived the decorator",
          all(tools[t].get("description") for t in tools))
    check("render_cv still declares its path argument",
          "path" in tools["render_cv"]["inputSchema"]["properties"])

    def call(tool, args):
        return c.send("tools/call", {"name": tool, "arguments": args})

    # Names that became part of another tool: they answer a script that calls
    # them, for one release, and no client is told of them.
    old = {"list_cvs": {}, "design_options": {}, "job_alerts": {}, "calendar": {}, "job_scans": {}}
    said = {n: call(n, a)["result"] for n, a in old.items()}
    check("a tool's old name still answers, and is not listed",
          not any(r.get("isError") for r in said.values()) and not (set(old) & set(tools)),
          ",".join(n for n, r in said.items() if r.get("isError")))

    r = call("workspace_info", {})
    info = r["result"]["content"][0]["text"]
    check("workspace_info lists the documents, each with its language",
          {"path": "profile/my-cv.yaml", "lang": "en"} in json.loads(info)["documents"], info[:200])
    check("and not the design options unless asked", "engineeringclassic" not in info)
    # A fresh workspace seeds one CV and nominates it, so a model has something
    # to tailor from without asking. Without this the base is a UI-only idea and
    # the half of the app that writes CVs cannot see it.
    check("workspace_info names the CV to tailor from",
          "profile/my-cv.yaml" in info, "base_cv")
    # Some users have only the connector: the model is told whether the app
    # is there before it sends anyone to it.
    check("and says whether the CV Studio app is there", '"app_note"' in info and '"installed"' in info,
          info[-240:])

    # The document to edit has to be made first: this used to point at a
    # profile/hard.yaml that nothing ever creates, so every check below it
    # failed against a file that was not there.
    doc = "profile/mcp-probe-edit.yaml"
    call("create_cv", {"name": "mcp-probe-edit", "copy_from": "profile/my-cv.yaml"})

    r = call("edit_cv_fields", {"path": doc,
             "edits": [{"path": ["cv", "headline"], "value": "Edited Over MCP"}]})
    check("edit_cv_fields applies an edit",
          "1 of 1 edit(s) applied" in r["result"]["content"][0]["text"],
          r["result"]["content"][0]["text"][:60])

    # A patch whose path does not exist used to be skipped and reported as a
    # success, so a mis-indexed entry was believed by whoever called it.
    r = call("edit_cv_fields", {"path": doc, "edits": [
        {"path": ["cv", "headline"], "value": "Second Pass"},
        {"path": ["cv", "sections", "experience", 44, "company"], "value": "nope"}]})
    body = r["result"]["content"][0]["text"]
    check("a patch that lands nowhere is reported, not swallowed",
          "1 of 2" in body and "NOT APPLIED" in body, body.split("\n")[0])

    r = call("edit_cv_fields", {"path": doc, "edits": [
        {"path": ["cv", "sections", "experience", 0, "highlight"], "value": "nope"}]})
    body = r["result"]["content"][0]["text"]
    check("a field no CV has is not written", "0 of 1" in body and "highlights" in body, body[:120])
    r = call("edit_cv_fields", {"path": doc, "edits": [{"path": "cv.headline", "value": "x"}]})
    check("a path that is not a list is refused with one that is",
          '["cv","headline"]' in r["result"]["content"][0]["text"],
          r["result"]["content"][0]["text"][:120])
    r = call("edit_cv_fields", {"path": doc, "edits": [
        {"path": ["cv", "sections", "experience", 0, "company"], "value": "Initech Global"}]})
    body = r["result"]["content"][0]["text"]
    check("an employer the base CV does not have is told, and still written",
          "1 of 1" in body and "CHECK WITH THE USER" in body and "employer: Initech Global" in body, body[-200:])
    info = json.loads(call("workspace_info", {})["result"]["content"][0]["text"])
    check("the base CV is still the base once there is a copy",
          info["base_cv"] == "profile/my-cv.yaml", info["base_cv"])

    r = call("read_cv", {"path": doc})
    text = r["result"]["content"][0]["text"]
    check("read_cv shows the edit", "Second Pass" in text)
    check("comments in the file survived the edit", "#" in text)

    r = call("render_cv", {"path": doc})
    content = r["result"]["content"]
    kinds = [b.get("type") for b in content]
    check("render_cv returns text and an image", "image" in kinds,
          ",".join(kinds) if "image" in kinds else str(content)[:4000])
    img = next((b for b in content if b.get("type") == "image"), None)
    if img:
        raw = base64.b64decode(img["data"])
        check("the image is a real PNG", raw[:8] == b"\x89PNG\r\n\x1a\n",
              f"{len(raw)} bytes, {img.get('mimeType') or img.get('mime_type')}")
    summary = next((b["text"] for b in content if b.get("type") == "text"), "")
    check("render_cv reports pages and word count",
          "Pages:" in summary and "Words" in summary,
          summary.split("\n")[1] if "\n" in summary else summary[:40])

    # Who did it, and what it changed. The app draws its marks off both, and
    # neither is in the YAML, so neither can reach the rendered page.
    ws = pathlib.Path(args[args.index("--workspace") + 1])
    log = json.loads((ws / ".cvstudio-mcp.json").read_text())
    check("the activity log names the client that called",
          all(e.get("by") for e in log) and log[-1]["by"] == "claude",
          f"by={log[-1].get('by')} agent={log[-1].get('agent')}")
    # When a view does not show, the trail says how far it got: this client
    # said nothing about views, so the render sent none of the view's data.
    trail = json.loads((ws / ".cvstudio-mcp-views.json").read_text()).get("claude") or {}
    check("the views' trail says what the client said, and what a render sent",
          (trail.get("handshake") or {}).get("client") == "claude-ai 1"
          and "views" in (trail.get("handshake") or {}) and trail["handshake"]["views"] is None
          and (trail.get("render") or {}).get("data") is False,
          json.dumps({k: trail.get(k) for k in ("handshake", "render")}))

    edits = json.loads((ws / ".cvstudio-edits.json").read_text())["docs"].get(doc, {})
    check("the copy remembers what it was tailored from",
          (edits.get("base") or {}).get("path") == "profile/my-cv.yaml",
          str((edits.get("base") or {}).get("path")))
    marked = [e for e in edits.get("edits", []) if e["field"] == ["cv", "headline"]]
    check("an edited field records its author and what it replaced",
          bool(marked) and marked[0]["by"] == "claude"
          and marked[0]["from"] == "Your Role",
          f"{marked[0]['by']}: {marked[0]['from']!r} -> {marked[0]['to']!r}"
          if marked else "no record")
    check("nothing about any of it reached the YAML",
          "claude" not in text.lower() and "cvstudio" not in text.lower())

    # The base CV, chosen in the chat once the user says which it is.
    r = call("set_base_cv", {"path": doc})
    now = call("workspace_info", {})["result"]["content"][0]["text"]
    check("set_base_cv makes it the one to tailor from", '"base_cv": "' + doc + '"' in now,
          r["result"]["content"][0]["text"][:120])
    call("set_base_cv", {"path": "profile/my-cv.yaml"})
    r = call("set_base_cv", {"path": "profile/nothing-here.yaml"})
    check("and refuses a CV that is not there", r.get("result", {}).get("isError") is True or "error" in r)

    # The PDF an ATS receives, read back.
    r = call("ats_check", {"path": doc})
    body = r["result"]["content"][0]["text"] if "result" in r else ""
    check("ats_check reads the rendered PDF",
          '"words"' in body and '"problems"' in body, body[:60])
    # The starter is set up for applicant tracking systems (no icon glyphs,
    # full profile links), so the check has nothing to flag on it.
    check("and finds nothing to fix in the starter",
          '"problems": []' in body, body[body.find('"problems"'):][:80])

    r = call("workspace_info", {"design": True})
    check("workspace_info lists the themes when asked",
          "engineeringclassic" in r["result"]["content"][0]["text"])

    r = call("create_cv", {"name": "mcp-probe-doc"})
    check("create_cv makes a document",
          "Created" in r["result"]["content"][0]["text"],
          r["result"]["content"][0]["text"][:50])

    # ---- Applications ------------------------------------------------------
    # The tracker is reachable here now, so what matters is not only that the
    # writes land but that the refusals do.
    def text(r):
        return r["result"]["content"][0]["text"]

    def errored(r):
        res = r.get("result", {})
        return bool(r.get("error")) or res.get("isError") is True \
            or "Error executing tool" in json.dumps(res)

    # Unique per run so the check can be run twice against one workspace.
    co = "Probe Industries " + str(int(time.time()))
    r = call("add_job", {"company": co, "title": "Test Engineer", "status": "applied"})
    check("add_job does not mark one as sent without the user's yes",
          errored(r) and "confirmed=True" in text(r), text(r)[:80])
    r = call("add_job", {"company": co, "title": "Test Engineer",
                         "status": "applied", "confirmed": True, "source": "mcpclient",
                         "description": "A pasted posting, stored for tailoring."})
    check("add_job creates an application", f'"company": "{co}"' in text(r),
          text(r)[:60].replace("\n", " "))
    job_id = json.loads(text(r))["id"]
    added = json.loads(text(r))
    check("add_job says what comes next: the CV and the letter",
          "create_cv" in (added.get("next") or "") and "write_letter" in added["next"])
    check("a posting of a few words is flagged as a summary",
          "summary" in (added.get("posting_note") or ""), added.get("posting_note", "")[:60])
    r = call("update_job_tracking", {"job_id": job_id, "title": "Anything I like"})
    check("a title is not set without a posting to check it against", errored(r),
          text(r)[:80].replace("\n", " "))
    r = call("read_posting", {"url": "file:///etc/passwd"})
    check("read_posting reads web links only", errored(r), text(r)[:80].replace("\n", " "))

    r = call("add_job", {"company": co, "title": "Other Role"})
    check("add_job refuses a likely duplicate", errored(r),
          "refused" if errored(r) else text(r)[:70])

    r = call("add_job", {"company": co, "title": "Other Role",
                         "confirmed_new": True})
    check("add_job proceeds once confirmed", not errored(r), text(r)[:40])

    r = call("find_job", {"company": co.lower()})
    found = json.loads(text(r))
    check("find_job matches case-insensitively and refuses to choose",
          len(found["candidates"]) == 2 and found["confident"] is False,
          f"{len(found['candidates'])} candidates, confident={found['confident']}")

    r = call("list_jobs", {"company": co})
    check("a filter there is not is refused, not dropped",
          errored(r) and "It takes: status, query" in text(r), text(r)[:120])
    r = call("list_jobs", {"status": "sent"})
    check("and so is a status there is not", errored(r), text(r)[:80])

    r = call("find_job", {"company": "Nobody Ltd"})
    check("find_job reports no match rather than guessing",
          json.loads(text(r))["candidates"] == [])

    r = call("set_job_status", {"job_id": job_id, "status": "interviewing"})
    check("set_job_status says what to ask the user before it moves anything",
          errored(r) and 'from "Applied" to "Interviewing"' in text(r), text(r)[:140])
    r = call("set_job_status", {"job_id": job_id, "status": "interviewing", "confirmed": True,
                                "append_note": "Invite arrived."})
    row = json.loads(text(r))
    check("set_job_status moves it and appends history",
          row["status"] == "interviewing"
          and [e["status"] for e in row["status_history"]] == ["applied", "interviewing"],
          ",".join(e["status"] for e in row["status_history"]))
    check("append_note wrote a dated line, keeping nothing else",
          row["notes"].startswith("[") and row["notes"].endswith("Invite arrived."),
          row["notes"])
    check("and says what usually comes next, with nothing to remark on a usual move",
          row.get("next_statuses") == ["offer", "rejected_interviewing", "ghosted_interviewing"]
          and "note" not in row, f"{row.get('next_statuses')} {row.get('note')}")

    r = call("set_job_status", {"job_id": job_id, "status": "not_a_status"})
    check("an invented status is refused", errored(r))
    r = call("set_job_status", {"job_id": job_id, "status": ""})
    check("and an empty one, which the store took for Draft", errored(r))

    (ws / "letters").mkdir(exist_ok=True)
    (ws / "letters" / "probe.md").write_text("---\ncompany: Probe\n---\nDear team,\n", encoding="utf-8")
    r = call("update_job_tracking", {"job_id": job_id, "letter_path": "letters/probe.md"})
    check("a cover letter can be put on an application", not errored(r)
          and json.loads(text(r)).get("letter_path") == "letters/probe.md", text(r)[:160])

    r = call("update_job_tracking", {"job_id": job_id,
                                     "interview_at": "2099-01-02T14:00:00",
                                     "contact_email": "anna@probe.example"})
    row = json.loads(text(r))
    check("update_job_tracking records the interview and the contact",
          row["interview_at"] == "2099-01-02T14:00:00"
          and row["contact_email"] == "anna@probe.example")

    r = call("update_job_tracking", {"job_id": job_id, "interview_at": ""})
    row = json.loads(text(r))
    check("clearing an interview also records that it happened",
          row["interview_at"] is None and "cleared" in (row["notes"] or "").lower(),
          (row["notes"] or "").splitlines()[-1] if row["notes"] else "no note")

    # How a round went, said in the chat: it used to be the app's alone.
    call("update_job_tracking", {"job_id": job_id, "interview_at": "2020-01-02T10:00:00"})
    r = call("update_job_tracking", {"job_id": job_id, "round_outcome": "passed",
                                     "interview_at": "2099-02-03T09:30:00"})
    row = json.loads(text(r)) if not errored(r) else {}
    outs = [x.get("outcome") for x in row.get("rounds") or []]
    check("a round's outcome is recorded, and a time given with it is the next round's",
          outs == ["passed", ""] and str(row.get("interview_at") or "").startswith("2099-02-03T09:30"),
          text(r)[:200] if errored(r) else f"{outs} {row.get('interview_at')}")
    r = call("update_job_tracking", {"job_id": job_id, "round_outcome": "maybe"})
    check("and only passed or failed", errored(r))
    call("update_job_tracking", {"job_id": job_id, "interview_at": ""})

    # Interview prep: made here until a client writes it, notes kept after.
    r = call("read_job", {"job_id": job_id})
    check("read_job leaves the prep out unless asked", "interview_prep" not in json.loads(text(r)))
    r = call("read_job", {"job_id": job_id, "prep": True})
    prep = json.loads(text(r)).get("interview_prep") or {}
    check("and with it, makes prep here", prep.get("local") is True and prep.get("questions"),
          text(r)[:200])
    r = call("save_interview_prep", {"job_id": job_id, "questions": [
        {"q": "How would you run this across two regions?", "src": "posting", "why": "Two regions"}],
        "asks": ["What does a hard week look like?"]})
    prep = json.loads(text(r))
    check("save_interview_prep stores the client's questions",
          prep.get("local") is False and prep["questions"][0]["q"].startswith("How would you")
          and prep["asks"][0]["keep"], text(r)[:200])

    # The posting after the fact: a link found a week later, and the text,
    # which is not replaced unasked once one is saved (add_job saved one).
    original = json.loads(text(call("read_job", {"job_id": job_id})))["description"]
    r = call("update_job_tracking", {"job_id": job_id, "url": "https://jobs.example/probe",
                                     "source": "LinkedIn", "location": "Lyon"})
    row = json.loads(text(r))
    check("the link, source and place can be set after the application exists",
          row["url"] == "https://jobs.example/probe" and row["source"] == "LinkedIn"
          and row["location"] == "Lyon")
    r = call("update_job_tracking", {"job_id": job_id, "description": "## The role\n\n- Probe things"})
    check("a saved posting is not replaced unasked", errored(r))
    r = call("update_job_tracking", {"job_id": job_id, "description": "## The role\n\n- Probe things",
                                     "replace_posting": True})
    check("replace_posting replaces it", "Probe things" in (json.loads(text(r))["description"] or ""))
    call("update_job_tracking", {"job_id": job_id, "description": original, "replace_posting": True})
    r = call("update_job_tracking", {"job_id": job_id, "url": "javascript:alert(1)"})
    check("a link that is not http(s) is refused", errored(r))

    # Tailoring end to end, the way a model is meant to do it: copy the base
    # this workspace names, then say what the copy was for. Without the second
    # half the model can write a CV and never record which job it was written
    # against, which is nine tenths of a job done.
    call("create_cv", {"name": "mcp-probe-tailored", "copy_from": "profile/my-cv.yaml"})
    r = call("update_job_tracking", {"job_id": job_id,
                                     "cv_path": "profile/mcp-probe-tailored.yaml"})
    row = json.loads(text(r))
    check("a tailored CV can be attached to the application it was written for",
          row["cv_path"] == "profile/mcp-probe-tailored.yaml", row.get("cv_path"))

    r = call("list_jobs", {"query": co})
    attached = [j for j in r["result"]["structuredContent"]["result"]
                if j.get("cv_path")]
    check("and the attachment is visible in the list afterwards", len(attached) == 1)

    # The column is a bare string with no foreign key behind it, so a path that
    # points at nothing has to be refused here or nowhere.
    r = call("update_job_tracking", {"job_id": job_id, "cv_path": "profile/ghost.yaml"})
    check("attaching a document that does not exist is refused", errored(r))
    r = call("update_job_tracking", {"job_id": job_id, "cv_path": "../escape.yaml"})
    check("attaching a path outside the workspace is refused", errored(r))

    r = call("update_job_tracking", {"job_id": job_id, "cv_path": ""})
    row = json.loads(text(r))
    check("and it can be detached again", row.get("cv_path") is None)

    # A tool returning a list arrives as one content block per item, with the
    # whole array under structuredContent. Read the array, the way a client
    # that wants the collection rather than the prose would.
    r = call("list_jobs", {"query": co})
    listed = r["result"]["structuredContent"]["result"]
    check("list_jobs finds them and trims the payload",
          len(listed) == 2 and "description" not in listed[0]
          and "status_history" not in listed[0],
          ",".join(sorted(listed[0])))
    check("the letter a job was sent with is not stripped out",
          "letters/probe.md" in [j.get("letter_path") for j in listed])

    r = call("read_job", {"job_id": job_id})
    check("read_job returns the posting text in full",
          "stored for tailoring" in text(r))

    r = call("today", {})
    check("today answers in words", text(r).startswith("Today: ") and "Ahead:" not in text(r), text(r)[:200])
    r = call("today", {"days_ahead": 30, "ics": True})
    cal = json.loads(text(r).split("Ahead:\n", 1)[1])
    check("and lists what is ahead, with an iCalendar file",
          "interviews" in cal and "BEGIN:VCALENDAR" in (cal.get("ics") or ""), str(cal)[:200])

    # What several tools did, in the one that took them in.
    r = call("update_job_tracking", {"job_id": job_id, "followup_date": "2099-01-05",
                                     "person": {"name": "Dana Whitfield", "role": "Hiring manager"}})
    row = json.loads(text(r))
    check("a person and a date are saved in one call", row.get("followup_date") == "2099-01-05"
          and "Dana Whitfield" in [p["name"] for p in row.get("people") or []], text(r)[:200])
    r = call("update_job_tracking", {"job_id": job_id, "followup_date": "2099-01-06", "person": {"role": "Recruiter"}})
    kept = json.loads(text(call("read_job", {"job_id": job_id})))
    check("a person with no name is refused, and nothing else of the call is done",
          errored(r) and kept["followup_date"] == "2099-01-05", text(r)[:120])
    r = call("update_job_tracking", {"job_id": job_id, "person": {"name": "Dana", "phone": "1"}})
    check("and so is a detail a person does not have", errored(r) and "phone" in text(r), text(r)[:120])

    second_id = json.loads(text(call("add_job", {"company": f"Letterworks {time.time()}", "title": "SRE"})))["id"]
    r = call("write_letter", {"job_id": second_id})
    begun = json.loads(text(r))
    check("write_letter starts an application's letter, and says what is in it",
          begun.get("path", "").startswith("letters/") and begun.get("body"), text(r)[:200])
    r = call("write_letter", {"job_id": second_id, "body": "Dear team,\n\nI would like to join.\n\nKind regards,"})
    row = json.loads(text(call("read_job", {"job_id": second_id})))
    check("and writes that one, not another", f"Wrote {begun.get('path')}" in text(r)
          and row.get("letter_path") == begun.get("path"), text(r)[:200])
    check("write_letter needs to know which", errored(call("write_letter", {"body": "Hello"})))

    vid = text(call("file_history", {"path": doc})).splitlines()[-1].split()[1]
    check("write_cv takes a text or a version, not both or neither",
          errored(call("write_cv", {"path": doc})) and
          errored(call("write_cv", {"path": doc, "content": "cv:\n  name: X\n", "version_id": vid})))

    r = call("translate_cv", {"path": "profile/my-cv.yaml"})
    check("translate_cv says when there is no translation there", errored(r) and "pass a language" in text(r), text(r)[:160])
    r = call("translate_cv", {"path": "profile/my-cv.yaml", "language": "fr"})
    french = json.loads(text(r)).get("path", "") if not errored(r) else text(r)
    call("edit_cv_fields", {"path": "profile/my-cv.yaml", "edits": [{"path": ["cv", "headline"], "value": "Changed"}]})
    r = call("translate_cv", {"path": french})
    behind = json.loads(text(r))["changes"] if not errored(r) else []
    call("translate_cv", {"path": french, "done": True})
    now = json.loads(text(call("translate_cv", {"path": french})))
    check("it starts one, lists what it is missing, and marks it done",
          len(behind) == 1 and now["changes"] == [], f"{french}: {len(behind)}, then {now.get('changes')}")

    # A refusal reaches the client either as a JSON-RPC error or as a tool
    # result flagged isError -- both mean the traversal was stopped.
    r = call("read_cv", {"path": "../../../etc/passwd"})
    res = r.get("result", {})
    refused = bool(r.get("error")) or res.get("isError") is True         or "Error executing tool" in json.dumps(res)
    leaked = "root:" in json.dumps(res)
    check("a path outside the workspace is refused", refused and not leaked,
          "refused" if refused else json.dumps(r)[:80])

    c.close()

    # A client that shows views gets where each block sits on the page. Losing
    # that map is silent by design (the page still draws), so it is asked for.
    c = Client(command, args, env)
    c.send("initialize", {"protocolVersion": "2025-06-18", "clientInfo": {"name": "claude-ai", "version": "1"},
                          "capabilities": {"extensions": {"io.modelcontextprotocol/ui": {
                              "mimeTypes": ["text/html;profile=mcp-app"]}}}})
    c.send("notifications/initialized", {}, notify=True)
    r = call("render_cv", {"path": doc})["result"].get("structuredContent") or {}
    check("a client with views gets the map of the page's blocks", len(r.get("map") or []) > 3,
          f"{len(r.get('map') or [])} blocks")
    c.close()
    print("\nSTDERR:", b" | ".join(c.err[-3:]).decode(errors="replace") or "(silent)")
    print(f"\n{len(fails)} failure(s)" if fails else "\nevery MCP call works end to end")
    sys.exit(1 if fails else 0)
