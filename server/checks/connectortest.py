"""The connector an AI client runs, and the skills that go with it.

    python checks/connectortest.py

On Windows the installer closes every cv-studio-server.exe before an update,
which used to include the one Claude Desktop was running. So the connector runs
from a copy per version under a name of its own, and the app points each client
at the new copy after an update. This builds a pretend frozen app in a scratch
folder and checks that: the copy, the re-pointing (only of entries that are
ours, keeping their workspace and every other server in the file), and the
removal of old copies, and Claude Desktop's own copy of its config when it is
installed as a Windows package. The connector's version with each call, so a
client still running an older one is told apart. Then the skills: installed into the folder Codex, Vibe
and Hermes read, kept current, never over a folder the user made; packed as one
plugin for Claude Desktop; and the repository as a plugin marketplace. Last,
what the MCP server tells a client about its tools and prompts. And the
server as a Claude Desktop extension (.mcpb): what its bundle holds, and the
app recognising it once Claude Desktop has installed it.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import sys
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(HERE))
SCRATCH = Path(tempfile.mkdtemp()).resolve()
PYTHON = sys.executable
os.environ["XDG_DATA_HOME"] = str(SCRATCH / "data")
os.environ["LOCALAPPDATA"] = os.environ["XDG_DATA_HOME"]
os.environ["CVSTUDIO_DATA_DIR"] = str(SCRATCH / "data" / "cv-studio")
os.environ["CVSTUDIO_MCP_COPY"] = "1"
for client, rel in (("claude", "claude/claude_desktop_config.json"),
                    ("openai", ".codex/config.toml"),
                    ("mistral", ".vibe/config.toml"),
                    ("hermes", "hermes/config.yaml"),
                    ("gemini", ".gemini/settings.json")):
    os.environ[f"CVSTUDIO_{client.upper()}_CONFIG"] = str(SCRATCH / rel)
    os.environ[f"CVSTUDIO_{client.upper()}_SKILLS"] = str(SCRATCH / client / "skills")

from studio_core import connectors  # noqa: E402
from studio_core.context import ctx  # noqa: E402

fails = 0


def check(name: str, ok: bool, detail: str = "") -> None:
    global fails
    print(f"  {'ok  ' if ok else 'FAIL'}  {name}{'  -> ' + detail if detail else ''}")
    fails += not ok


def fake_install() -> Path:
    """What the installed app ships: the connector, and beside it the program
    that draws, as PyInstaller lays it out."""
    dist = SCRATCH / "Program" / "CV Studio" / "server-dist"
    (dist / "_internal" / "fonts").mkdir(parents=True)
    (dist / "cv-studio-server.exe").write_bytes(b"MZ pretend")
    (dist / connectors.MCP_EXE).write_bytes(b"MZ pretend")
    (dist / "_internal" / "fonts" / "Noto.ttf").write_bytes(b"font")
    return dist / "cv-studio-server.exe"


def copies() -> None:
    print("The connector's own copy")
    exe = fake_install()
    sys.executable = str(exe)
    sys.frozen = True
    ctx.version = "1.0.0"
    ws = SCRATCH / "CV Studio"
    ctx.workspace = ws
    ws.mkdir()

    target = connectors.ensure_mcp_copy()
    check("this version's copy is made", target is not None and target.is_file(), str(target))
    check("under a name the installer's taskkill does not match", target.name == "cv-studio-mcp.exe")
    check("with everything beside it, the program that draws included",
          (target.parent / "_internal" / "fonts" / "Noto.ttf").is_file()
          and (target.parent / "cv-studio-server.exe").is_file())
    check("in a folder per version", target.parent.name == "1.0.0")
    check("a client is pointed at the copy", connectors.ai_entry("claude")["command"] == str(target))

    # Claude's config as an older version left it: pointing at the installed
    # server itself, beside a server of someone else's.
    cfg = Path(os.environ["CVSTUDIO_CLAUDE_CONFIG"])
    cfg.parent.mkdir(parents=True)
    cfg.write_text(json.dumps({"mcpServers": {
        "cv-studio": {"command": str(exe), "args": ["--mcp", "--workspace", str(ws / "elsewhere")]},
        "other": {"command": "npx", "args": ["other-server"]}}}), encoding="utf-8")
    codex = Path(os.environ["CVSTUDIO_OPENAI_CONFIG"])
    codex.parent.mkdir(parents=True)
    codex.write_text('[mcp_servers.cv-studio]\ncommand = "C:/someone/else.exe"\nargs = []\n',
                     encoding="utf-8")

    r = connectors.refresh_connectors()
    data = json.loads(cfg.read_text(encoding="utf-8"))["mcpServers"]
    check("an update re-points the client at the new copy", data["cv-studio"]["command"] == str(target),
          data["cv-studio"]["command"])
    check("keeping its workspace, without the --mcp the program before it took",
          data["cv-studio"]["args"] == ["--workspace", str(ws / "elsewhere")])
    check("and the other servers in the file", data.get("other") == {"command": "npx", "args": ["other-server"]})
    check("a command that is not ours is left alone",
          "C:/someone/else.exe" in codex.read_text(encoding="utf-8") and "openai" not in r["moved"])

    ctx.version = "1.1.0"
    r = connectors.refresh_connectors()
    new = connectors.mcp_copy_target()
    data = json.loads(cfg.read_text(encoding="utf-8"))["mcpServers"]
    check("the next version gets its own copy", new.is_file() and new.parent.name == "1.1.0")
    check("and the client follows it", data["cv-studio"]["command"] == str(new))
    check("the copy nothing uses any more is removed",
          not (connectors.mcp_copy_root() / "1.0.0").exists() and r["pruned"] == ["1.0.0"], str(r["pruned"]))
    check("nothing half-made is left", [p.name for p in connectors.mcp_copy_root().iterdir()] == ["1.1.0"],
          str([p.name for p in connectors.mcp_copy_root().iterdir()]))
    st = connectors.ai_status("claude")
    check("and the app shows it as this copy", st["state"] in ("connected", "other-workspace"), st["state"])


def package() -> None:
    """Claude Desktop installed as a Windows package (MSIX) reads its own copy
    of the config, in the package's private AppData, once it has written one,
    and never the one in %APPDATA% again. An update that re-pointed only that
    one left Claude starting an old connector, which showed no CV page."""
    print("Claude Desktop as a Windows package")
    # %APPDATA%'s config, in the scratch folder on every system: without the
    # override the app would otherwise reach for the real one.
    appdata = SCRATCH / "roaming" / "Claude" / "claude_desktop_config.json"
    override = os.environ.pop("CVSTUDIO_CLAUDE_CONFIG")
    real = getattr(connectors, "_claude_appdata_config", None)
    connectors._claude_appdata_config = lambda: appdata
    os.environ["XDG_CONFIG_HOME"] = str(SCRATCH / "roaming")
    try:
        pkg = (Path(os.environ["LOCALAPPDATA"]) / "Packages" / "Claude_pzs8sxrjxfjjc" / "LocalCache"
               / "Roaming" / "Claude" / "claude_desktop_config.json")
        pkg.parent.mkdir(parents=True)
        check("with no copy of its own yet, Claude reads the one in AppData",
              connectors.ai_config_path("claude") == appdata, str(connectors.ai_config_path("claude")))

        old = connectors.mcp_copy_root() / "0.9.0" / connectors.MCP_COPY_EXE
        args = ["--mcp", "--workspace", str(ctx.workspace), "--client", "claude"]
        for f in (appdata, pkg):
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_text(json.dumps({"mcpServers": {
                "cv-studio": {"command": str(old), "args": args},
                "other": {"command": "npx", "args": ["other-server"]}},
                "preferences": {"quickEntryShortcut": "off"}}), encoding="utf-8")
        check("once it has one, that is the config the app reads and writes",
              connectors.ai_config_path("claude") == pkg, str(connectors.ai_config_path("claude")))

        r = connectors.refresh_connectors()
        target = connectors.mcp_copy_target()
        mine = json.loads(pkg.read_text(encoding="utf-8"))
        check("an update re-points the package's own copy, the one Claude reads",
              mine["mcpServers"]["cv-studio"]["command"] == str(target), mine["mcpServers"]["cv-studio"]["command"])
        check("keeping its arguments, the other servers and Claude's own settings",
              mine["mcpServers"]["cv-studio"]["args"] == args[1:]
              and mine["mcpServers"]["other"] == {"command": "npx", "args": ["other-server"]}
              and mine["preferences"] == {"quickEntryShortcut": "off"})
        check("and the one in AppData too",
              json.loads(appdata.read_text(encoding="utf-8"))["mcpServers"]["cv-studio"]["command"] == str(target))
        check("said once", r["moved"].count("claude") == 1, str(r["moved"]))
        st = connectors.ai_status("claude")
        check("the app shows the package's copy, connected",
              st["config_path"] == str(pkg) and st["state"] == "connected", f"{st['config_path']} {st['state']}")
    finally:
        os.environ["CVSTUDIO_CLAUDE_CONFIG"] = override
        os.environ.pop("XDG_CONFIG_HOME", None)
        if real:
            connectors._claude_appdata_config = real
        shutil.rmtree(SCRATCH / "data" / "Packages", ignore_errors=True)


def stale() -> None:
    """The connector notes its version with each call, so the app can tell a
    client that still runs an older one (not restarted since the update) from
    one that runs this version's."""
    print("The connector a client last ran")
    log = ctx.workspace / connectors.ACTIVITY_FILE
    call = {"at": "2026-12-01T10:00:00", "tool": "render_cv", "by": "claude", "version": ctx.version}
    try:
        log.write_text(json.dumps([call]), encoding="utf-8")
        st = connectors.ai_status("claude")
        check("a call notes the connector's version", st["connector_version"] == ctx.version,
              str(st["connector_version"]))
        check("this version's connector is not stale", st["stale"] is False)
        entries = json.loads(log.read_text(encoding="utf-8"))
        entries[-1]["version"] = "0.49.1"
        log.write_text(json.dumps(entries), encoding="utf-8")
        st = connectors.ai_status("claude")
        check("an older one is", st["stale"] is True and st["connector_version"] == "0.49.1")
        del entries[-1]["version"]
        log.write_text(json.dumps(entries), encoding="utf-8")
        check("and so is one from before versions were noted", connectors.ai_status("claude")["stale"] is True)
        log.unlink()
        check("a client never heard from is not", connectors.ai_status("claude")["stale"] is False)
    finally:
        log.unlink(missing_ok=True)


def skills() -> None:
    print("Skills")
    names = [d.name for d in connectors.skill_folders()]
    check("the app finds the skills it ships", len(names) >= 3, str(names))
    for k in connectors.skill_texts():
        if not (k["name"] and k["description"] and k["body"].strip()):
            check(f"{k['folder']} has a name, a description and a body", False)

    r = connectors.ai_connect("openai")
    d = connectors.client_skills_dir("openai")
    check("connecting Codex puts the skills in its folder",
          d == SCRATCH / "openai" / "skills"
          and all((d / n / "SKILL.md").is_file() for n in names), str(d))
    check("and says so", sorted(r["skills"]["installed"]) == sorted(names))
    check("each marked as the app's", all((d / n / connectors.SKILL_MARK).is_file() for n in names))
    check("the state reads installed", connectors.skills_state("openai") == "installed")

    (d / names[0] / connectors.SKILL_MARK).write_text("older\n", encoding="utf-8")
    (d / names[0] / "SKILL.md").write_text("old text", encoding="utf-8")
    check("an older copy reads as outdated", connectors.skills_state("openai") == "outdated")
    connectors.refresh_connectors()
    check("an update of the app brings it up to date",
          connectors.skills_state("openai") == "installed"
          and (d / names[0] / "SKILL.md").read_text(encoding="utf-8") != "old text")

    vibe = connectors.client_skills_dir("mistral")
    (vibe / names[1]).mkdir(parents=True)
    (vibe / names[1] / "SKILL.md").write_text("mine", encoding="utf-8")
    r = connectors.install_skills("mistral")
    check("a folder the user made is left as it was",
          (vibe / names[1] / "SKILL.md").read_text(encoding="utf-8") == "mine"
          and r["kept_yours"] == [names[1]], str(r))
    check("and counts as theirs, not as out of date", r["state"] == "installed", r["state"])
    gone = d / "cv-studio-retired"
    gone.mkdir()
    (gone / connectors.SKILL_MARK).write_text("x", encoding="utf-8")
    connectors.install_skills("openai")
    check("a skill the app no longer ships is removed", not gone.exists())
    check("the update adds none where there were none",
          not connectors.install_skills("hermes", only_ours=True)["installed"])
    check("Claude Desktop has no skills folder", connectors.client_skills_dir("claude") is None)
    rg = connectors.ai_connect("gemini")
    gd = connectors.client_skills_dir("gemini")
    check("connecting Gemini writes ~/.gemini/settings.json and installs skills",
          rg["action"] == "added" and connectors.ai_status("gemini")["state"] == "connected"
          and gd is not None and all((gd / n / "SKILL.md").is_file() for n in names))
    del os.environ["CVSTUDIO_OPENAI_SKILLS"]
    check("Codex's is ~/.agents/skills, not the legacy ~/.codex/skills",
          connectors.client_skills_dir("openai") == Path.home() / ".agents" / "skills")
    os.environ["CVSTUDIO_OPENAI_SKILLS"] = str(SCRATCH / "openai" / "skills")

    p = connectors.package_skills()
    f = ctx.workspace / p["path"]
    with zipfile.ZipFile(f) as z:
        files = z.namelist()
        manifest = json.loads(z.read(".claude-plugin/plugin.json"))
    check("Claude Desktop gets one plugin file", f.name == "cv-studio.plugin", f.name)
    check("with one manifest, stamped with this version",
          files.count(".claude-plugin/plugin.json") == 1 and manifest.get("version") == ctx.version
          and manifest.get("name") == "cv-studio")
    check("and every skill in it", all(f"skills/{n}/SKILL.md" in files for n in names), str(files))

    root = HERE.parent
    market = json.loads((root / ".claude-plugin" / "marketplace.json").read_text(encoding="utf-8"))
    entry = market["plugins"][0]
    check("the repository is a plugin marketplace",
          re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,127}", market["name"]) is not None
          and (root / entry["source"] / ".claude-plugin" / "plugin.json").is_file())
    check("whose plugin is the one the app ships",
          (root / entry["source"]).resolve() == connectors.plugin_dir().resolve())


def extension() -> None:
    print("The Claude Desktop extension")
    import stat as st_
    import pack_mcpb
    frozen = SCRATCH / "frozen" / "cv-studio-server"
    (frozen / "_internal" / "lib").mkdir(parents=True)
    for name in ("cvstudio-mcp", "cv-studio-server"):
        (frozen / name).write_bytes(b"#!/bin/sh\n")
        (frozen / name).chmod(0o755)
    (frozen / "_internal" / "lib" / "real.so").write_bytes(b"lib")
    # As in the macOS build's Python.framework: a link to a file, which the
    # bootloader loads, and a link to a folder.
    os.symlink("lib/real.so", frozen / "_internal" / "link.so")
    os.symlink("lib", frozen / "_internal" / "current")
    out = pack_mcpb.pack(frozen, "darwin", SCRATCH / "mcpb", ctx.version)
    with zipfile.ZipFile(out) as z:
        m = json.loads(z.read("manifest.json"))
        infos = {i.filename: i for i in z.infolist()}
        linked = {n: z.read(n) for n in ("server/_internal/link.so", "server/_internal/current/real.so")
                  if n in infos}
    cfg = m["server"]["mcp_config"]
    check("one file, named for the version and the computer",
          out.suffix == ".mcpb" and ctx.version in out.name and "macos" in out.name, out.name)
    check("a manifest Claude Desktop reads: MCPB 0.3, this version, a binary server",
          m["manifest_version"] == "0.3" and m["version"] == ctx.version and m["name"] == "cv-studio"
          and m["server"]["type"] == "binary" and m["server"]["entry_point"] in infos, m["server"]["entry_point"])
    check("started as the connector, on the folder the user picks",
          cfg["command"] == "${__dirname}/server/cvstudio-mcp"
          and cfg["args"][:2] == ["--workspace", "${user_config.workspace}"]
          and m["user_config"]["workspace"]["type"] == "directory"
          and m["user_config"]["workspace"]["default"] == "${DOCUMENTS}/CV Studio", json.dumps(cfg))
    modes = [infos[f"server/{name}"].external_attr >> 16 for name in ("cvstudio-mcp", "cv-studio-server")]
    check("both programs stay executable", all(m & 0o111 == 0o111 for m in modes), str(modes))
    # Claude Desktop unpacks a symlink as a text file holding its target, so
    # the bundle must carry what each link points to instead.
    check("no symlink in it, which Claude Desktop would unpack as text",
          not any(st_.S_ISLNK(i.external_attr >> 16) for i in infos.values()),
          " ".join(n for n, i in infos.items() if st_.S_ISLNK(i.external_attr >> 16)))
    check("a link to a file is stored as that file",
          linked.get("server/_internal/link.so") == b"lib", repr(linked.get("server/_internal/link.so")))
    check("and a link to a folder as that folder's files",
          linked.get("server/_internal/current/real.so") == b"lib", " ".join(sorted(infos)))
    os.symlink("../..", frozen / "_internal" / "lib" / "loop")
    try:
        pack_mcpb.pack(frozen, "darwin", SCRATCH / "mcpb", ctx.version)
        refused = False
    except SystemExit:
        refused = True
    (frozen / "_internal" / "lib" / "loop").unlink()
    check("a link back into its own parents is refused, not walked forever", refused)
    check("with the icon", "icon.png" in infos and m["icon"] == "icon.png")
    win = SCRATCH / "frozen-win"
    win.mkdir()
    for name in ("cvstudio-mcp.exe", "cv-studio-server.exe"):
        (win / name).write_bytes(b"MZ")
    with zipfile.ZipFile(pack_mcpb.pack(win, "win32", SCRATCH / "mcpb", ctx.version)) as z:
        wm = json.loads(z.read("manifest.json"))
    check("the Windows one runs the .exe, on Windows only",
          wm["server"]["mcp_config"]["command"].endswith("cvstudio-mcp.exe")
          and wm["compatibility"]["platforms"] == ["win32"])

    # Claude Desktop, having installed it: a folder per extension beside its
    # config, and that extension's settings in a file named after it.
    root = Path(os.environ["CVSTUDIO_CLAUDE_CONFIG"]).parent
    ext = root / "Claude Extensions" / "local.mcpb.maxime-bidault.cv-studio"
    ext.mkdir(parents=True)
    (ext / "manifest.json").write_text(json.dumps(m), encoding="utf-8")
    (root / "Claude Extensions Settings").mkdir()
    settings = root / "Claude Extensions Settings" / f"{ext.name}.json"
    settings.write_text(json.dumps({"isEnabled": True, "userConfig": {"workspace": str(ctx.workspace)}}),
                        encoding="utf-8")
    found = connectors.claude_extension()
    check("the app finds CV Studio installed as an extension, and its folder",
          found and found["version"] == ctx.version and found["workspace"] == str(ctx.workspace), str(found))
    claude = next(c for c in connectors.ai_clients() if c["id"] == "claude")
    check("and says Claude is connected through it", claude["state"] == "extension"
          and not claude["other_workspace"], claude["state"])
    check("noticing the config entry too, which would give Claude every tool twice",
          claude["also_in_config"] is True)
    try:
        connectors.ai_connect("claude")
        refused = False
    except ValueError:
        refused = True
    check("so Connect does not add a second one", refused)
    settings.write_text(json.dumps({"isEnabled": True, "userConfig": {"workspace": str(SCRATCH / "other")}}),
                        encoding="utf-8")
    claude = next(c for c in connectors.ai_clients() if c["id"] == "claude")
    check("an extension on another folder is said to be", claude["other_workspace"] is True)
    settings.write_text(json.dumps({"isEnabled": False}), encoding="utf-8")
    claude = next(c for c in connectors.ai_clients() if c["id"] == "claude")
    check("and a disabled one is not counted", claude["state"] != "extension", claude["state"])


def mcp() -> None:
    print("What the connector tells a client")
    if hasattr(sys, "frozen"):
        delattr(sys, "frozen")
    sys.executable = PYTHON
    from app import App
    with App() as app, app.mcp() as ai:
        tools = ai.tools().values()
        check("every tool has a title", all(t["title"] for t in tools))
        hints = {t["name"]: t.get("annotations") or {} for t in tools}
        check("every tool says whether it only reads",
              all(isinstance(h.get("readOnlyHint"), bool) for h in hints.values()))
        check("reading an application does", hints["read_job"]["readOnlyHint"])
        check("replacing a CV is marked destructive", hints["write_cv"].get("destructiveHint") is True)
        check("adding an application is not", hints["add_job"].get("destructiveHint") is False)
        check("reading a posting reaches the web", hints["read_posting"].get("openWorldHint") is True)
        prompts = ai.c.send("prompts/list", {})["result"]["prompts"]
        check("the skills are offered as prompts",
              sorted(p["name"] for p in prompts) == sorted(k["name"] for k in connectors.skill_texts()))
        r = ai.c.send("prompts/get", {"name": prompts[0]["name"], "arguments": {"request": "the Monzo one"}})
        text = r["result"]["messages"][0]["content"]["text"]
        check("a prompt carries the skill and what was asked",
              text.rstrip().endswith("the Monzo one") and len(text) > 500)


def main() -> int:
    copies()
    package()
    stale()
    skills()
    extension()
    mcp()
    print()
    print(f"{fails} failure(s)" if fails else "every connector check passes")
    return 1 if fails else 0


if __name__ == "__main__":
    raise SystemExit(main())
