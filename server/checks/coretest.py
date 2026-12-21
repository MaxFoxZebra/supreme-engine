"""The Rust tracker against the Python one (src-tauri/crates/core, jobs.py).

Both read and write the same files while the core moves to Rust: the app
through Rust, an AI client through the Python MCP server. So they must agree on
what a file says, write the same text, and wait for each other. This asks both
the same things and compares, on ordinary applications, on files edited by
hand, and on a few thousand made-up strings; then has both write at once.

Where Rust answers "unsure" the app asks Python instead, which is never wrong,
only slower; the check is that ordinary files are not among those.

Needs the tool built first:

    cargo build --manifest-path src-tauri/Cargo.toml -p cvstudio-core
    python checks/coretest.py [path to core-tool]
"""

from __future__ import annotations

import datetime as dt
import importlib.util
import itertools
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import warnings
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(HERE))
SCRATCH = Path(tempfile.mkdtemp())
os.environ["CVSTUDIO_DATA_DIR"] = str(SCRATCH / "data")

import cjkfonts  # noqa: E402
import jobs  # noqa: E402

EXE = "core-tool.exe" if os.name == "nt" else "core-tool"
TOOL = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE.parent / "src-tauri" / "target" / "debug" / EXE
fails = 0
warnings.simplefilter("ignore")        # ruamel's, on the made-up documents


def check(name: str, ok: bool, detail: str = "") -> None:
    global fails
    print(f"  {'ok  ' if ok else 'FAIL'}  {name}{'  -> ' + detail[:900] if detail and not ok else ''}")
    fails += not ok


class Tool:
    def __init__(self):
        self.p = subprocess.Popen([str(TOOL)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  text=True, encoding="utf-8")

    def raw(self, op: str, ws: Path | None = None, **kw) -> dict:
        self.p.stdin.write(json.dumps({"op": op, "ws": str(ws or ""), **kw}) + "\n")
        self.p.stdin.flush()
        line = self.p.stdout.readline()
        if not line:
            raise SystemExit(f"core-tool died on {op}")
        return json.loads(line)

    def __call__(self, op: str, ws: Path | None = None, **kw):
        r = self.raw(op, ws, **kw)
        if "ok" not in r:
            raise RuntimeError(f"{op}: {r}")
        return r["ok"]

    def close(self) -> None:
        self.p.stdin.close()
        self.p.wait()


rust = Tool()


def fresh() -> Path:
    ws = Path(tempfile.mkdtemp(dir=SCRATCH)) / "CV Studio"
    (ws / "tracker").mkdir(parents=True)
    return ws


def dumped(v):
    return json.loads(json.dumps(v))


def compare(name: str, a, b) -> None:
    a, b = dumped(a), dumped(b)
    if a == b:
        return check(name, True)
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
        a, b = next((x, y) for x, y in zip(a, b) if x != y)
    if isinstance(a, dict) and isinstance(b, dict):
        keys = [k for k in {**a, **b} if a.get(k) != b.get(k)]
        a, b = {k: a.get(k) for k in keys}, {k: b.get(k) for k in keys}
    check(name, False, f"python {a!r} / rust {b!r}")


def no_stamp(ics: str) -> str:
    return re.sub(r"DTSTAMP:\w+", "DTSTAMP:", ics)


# --- strings that YAML could take for something else -------------------------

WORDS = ["", " ", "yes", "no", "on", "true", "True", "null", "~", "=", "<<", "-", "--", "---", "...",
         "- a", "? b", "?", ":", "a:", "a: b", ":a", "a #b", "a#b", "#a", "@a", "`a`", "%a", "&a", "*a",
         "!a", "|", ">", "'", '"', "it's", 'say "hi"', "both ' and \"", "\\", "a\\nb", "{a}", "[a]", "a, b",
         "42", "-42", "+42", "0x1F", "0o17", "017", "0b11", "1_000", "1.5", ".5", "5.", "1e3", "1e+3", ".5e3",
         ".5e+3", ".inf", "-.inf", ".nan", "+33 6 12 34", "10:30", "1:2:3", "2026-09-12", "2026-9-2",
         "2026-09-12T10:00", "2026-09-12T10:00:00", "2026-9-2 1:02:03", "2026-13-40", "0000-00-00",
         "2026-09-12T10:00:00Z", "2026-09-12 10:00:00.5 +2", "é", "日本語", "👍", "a\u00a0b", "\u00a0",
         "a\u2028b", "a\u200bb", "a\x85b", "a\tb", "\ta", "a\t", "a ", " a", "a\nb", "a\nb\n", "a\nb\n\n",
         "\na", "\n", "\n\n", " a\nb", "a\n b", "a\n\n  b\n", "a \nb", "a\n \nb", "a\r\nb", "a\u00a0\nb",
         "a\t\nb", "\ta\nb", "a\u200b\nb", "x" * 5000, ("long line " * 600).strip(), "a\nb\n ", "---\na",
         "a\n---\nb", "a\n...\n", "http://x.io/?a=1&b=2#c", "Notes: call back", "- one\n- two", "a: 1\nb: 2",
         "\x07", "a\x1b", "\ufeff", "\ue000", "null\n", "'a'\nb"]


def strings(n: int) -> list[str]:
    rng = random.Random(7)
    alphabet = list("ab1 :#-'\"\\,[]{}?&*!|>%@`~=.\n\n\t0eE+x_é日\u00a0T")
    return WORDS + ["".join(rng.choices(alphabet, k=rng.randint(1, 9))) for _ in range(n)]


def yaml_text() -> None:
    print("The files' text")
    # Two known differences, the same when read: Python writes three rare line
    # separators as they are where Rust escapes them, and folds a line past
    # 4096 characters where Rust leaves it whole.
    texts = [s for s in strings(4000) if len(s) < 3000 and not set(s) & set("\x85\u2028\u2029")]
    # Each string as a field, inside a list, inside a list of objects.
    wrong = back = 0
    first = ""
    for chunk in itertools.batched(texts, 40):
        rec = {"people": [{"name": s, "n": i} for i, s in enumerate(chunk)],
               "prep": {"asks": list(chunk), "nested": [[1, ["a"]], {}, [], None, True, 2.5, 1e20, -3]},
               **{f"f{i}": s for i, s in enumerate(chunk) if s}}
        if rust("yaml_dump", data=rec) == jobs._text(rec):
            continue
        for s in chunk:
            one = {"b": [{"c": s}], "d": [s], "a": s or "x"}
            w, g = jobs._text(one), rust("yaml_dump", data=one)
            if w != g:
                wrong += 1
                first = first or f"{s!r}: python {w!r} / rust {g!r}"
                back += parsed(g) != one
        if not wrong:
            wrong, first = 1, f"python {jobs._text(rec)[-300:]!r} / rust {rust('yaml_dump', data=rec)[-300:]!r}"
    check("written as Python writes them", not wrong, f"{wrong} differ; {first}")
    check("and what differs still reads the same", not back, str(back))


def parsed(text: str):
    f = SCRATCH / "one.yaml"
    f.write_text(text, encoding="utf-8", newline="")
    from ruamel.yaml import YAML
    try:
        return jobs._plain(YAML(typ="safe", pure=True).load(f.read_text(encoding="utf-8")))
    except Exception:
        return "broken"


def dumped_plain(v):
    try:
        return json.loads(json.dumps(v))
    except (TypeError, ValueError):
        return "not JSON"


def yaml_read() -> None:
    print("Reading what was typed")
    wrong = unsure = 0
    first = first_unsure = ""
    docs = [f"a: {s}\nb: 1\n" for s in strings(6000)]
    docs += [f"{s}: a\n" for s in strings(1500)]
    docs += [f"l:\n  - {s}\n  - k: {s}\n" for s in strings(1500)]
    own = [jobs._text({"a": s, "l": [{"x": s}], "n": [s, s]}) for s in strings(1500)]
    for i, text in enumerate(docs + own):
        r = rust.raw("yaml_load", text=text)
        want = parsed(text)
        if "unsure" in r:
            if want != "broken":
                unsure += 1
                first_unsure = first_unsure or f"{text[:80]!r} {r}"
        elif dumped_plain(want) != r["ok"]:
            wrong += 1
            first = first or f"{text[:80]!r}: python {want!r} / rust {r['ok']!r}"
    n = len(docs) + len(own)
    check(f"{n} documents: never a different answer", not wrong, f"{wrong} differ; {first}")
    check(f"and sure of nearly all that Python reads ({unsure} not)", unsure < n * 0.05, first_unsure)


# --- a tracker ---------------------------------------------------------------

def ago(days: float, fmt: str = "%Y-%m-%dT%H:%M:%S") -> str:
    return (dt.datetime.now() - dt.timedelta(days=days)).strftime(fmt)


def filled(n: int = 90) -> Path:
    """A tracker with something of everything in it, made by Python."""
    rng = random.Random(3)
    ws = fresh()
    zones = [None, "Europe/London", "America/Sao_Paulo", "Asia/Tokyo", "America/New_York", "Nowhere/Land"]
    for i in range(n):
        j = jobs.add_job(ws, {
            "company": rng.choice(["Société Générale", "Acme, Inc.", "株式会社サンプル", "O'Neil; Sons",
                                   "Zürich \"RE\"", "Beta"]),
            "title": rng.choice(["Backend Engineer", "Développeur·se", "SRE / Ops", "Data\\ML"]),
            "status": rng.choice(jobs.STATUSES), "score": rng.choice([None, 0, 3, 5]),
            "salary_expected": rng.choice([None, 55000, 61000.5]), "language": "en",
            "location": rng.choice([None, "Paris, FR", "Remote"]),
            "notes": rng.choice([None, "One line", "Two\nlines, with commas; and more\n"]),
            "contact_email": rng.choice([None, "ana@example.com"]),
            "followup_date": rng.choice([None, ago(3, "%Y-%m-%d"), ago(0, "%Y-%m-%d"), ago(-4, "%Y-%m-%d")])})
        applied, days = ago(rng.randint(20, 60)), rng.randint(0, 19)
        hist = [{"status": "applied", "at": applied}]
        if j["status"] != "applied":
            hist.append({"status": j["status"], "at": ago(days)})
        if i % 4 == 0:
            jobs.update_job(ws, j["id"], {
                "people": [{"name": "Ana Å", "role": "Recruiter", "email": "a@x.io"},
                           {"name": "Bo", "link": "bo.io"}],
                "rounds": [{"kind": "Phone", "at": "2026-09-01T10:00", "tz": "Europe/Paris", "outcome": "passed"},
                           {"kind": "", "at": "2027-01-10T09:30", "tz": "Asia/Tokyo"}],
                "match": {"criteria": [{"key": k, "rating": rng.randint(0, 5), "why": "é"}
                                       for k in jobs.MATCH_CRITERIA],
                          "summary": "Fits\nmostly", "gaps": ["None"]},
                "prep": {"questions": [{"q": "Why?", "src": "cv"}], "asks": [{"q": "Team?", "keep": True}]}})
        jobs.set_stored(ws, j["id"], {
            "status_history": hist, "created_at": applied, "updated_at": ago(days),
            "last_contact_at": rng.choice([None, ago(days), ago(days, "%Y-%m-%d")]),
            "interview_at": rng.choice([None, ago(-3), ago(2, "%Y-%m-%dT%H:%M"), ago(-30)]),
            "interview_tz": rng.choice(zones)})
    (ws / "tracker" / "by-hand.yaml").write_text(
        "# typed\ncompany: Hand & Co\ntitle: SRE\nstatus: applied\nfollowup_date: 2026-09-12\nmine: {a: [1, 2]}\n",
        encoding="utf-8")
    (ws / "tracker" / "a-list.yaml").write_text("- not\n- one\n", encoding="utf-8")
    copy = next((ws / "tracker").glob("beta*.yaml"))
    shutil.copy(copy, copy.with_name(copy.stem + " (conflicted copy).yaml"))
    return ws


def reads(ws: Path, what: str) -> None:
    print(what)
    compare("the list", jobs.list_jobs(ws), rust("list", ws))
    for kw in ({"status": "applied"}, {"node": "interview_s"}, {"q": "SOCIÉTÉ"}, {"q": "lines"}, {"q": "nope"}):
        compare(f"the list, {kw}", jobs.list_jobs(ws, **kw), rust("list", ws, **kw))
    a = jobs.alerts(ws)
    compare("the alerts", a, rust("alerts", ws))
    check("  with something in each", all(a["counts"].values()), str(a["counts"]))
    for since in (None, ago(40, "%Y-%m-%d"), "2999"):
        a, b = jobs.funnel(ws, since), rust("funnel", ws, since=since)
        compare(f"the funnel since {since}", a, b)
        check("  with its statuses in the same order", list(a["by_status"]) == list(b["by_status"]))
    a, b = no_stamp(jobs.ics(ws)), no_stamp(rust("ics", ws))
    compare("the calendar", a.splitlines(), b.splitlines())
    one = jobs.list_jobs(ws)[0]["id"]
    check("the calendar of one", no_stamp(jobs.ics(ws, one)) == no_stamp(rust("ics", ws, id=one)))
    for fmt in ("json", "csv"):
        a, b = jobs.export(ws, fmt), rust("export", ws, format=fmt)
        at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        check(f"the {fmt} export, byte for byte", a == b,
              f"{a[max(0, at - 40):at + 40]!r} / {b[max(0, at - 40):at + 40]!r}")
    compare("the trash", jobs.list_trash(ws), rust("trash", ws))
    compare("the conflicted copies", jobs.conflicts(ws), rust("conflicts", ws))
    a, b = jobs.stamp(ws), rust("stamp", ws)
    check("the folder's fingerprint", a == b, f"{a} {b}")


def rules() -> None:
    print("The rules")
    r = rust("lifecycle")
    compare("the lifecycle table",
            [[k, v["stage"], v["live"], v["next"]] for k, v in jobs.LIFECYCLE.items()], r["table"])
    compare("the funnel's nodes", [[k, jobs.LABELS[k], v] for k, v in jobs.NODE_STATUSES.items()], r["nodes"])
    compare("the funnel's flows", [[a, b] for a, b, _ in jobs.FLOWS], r["flows"])
    check("a flow holds what its target does", all(jobs.NODE_STATUSES[b] == s for _, b, s in jobs.FLOWS))
    every = [[{"key": k, "rating": n} for k, n in zip(jobs.MATCH_CRITERIA, rs)]
             for rs in itertools.product(range(6), repeat=5)]
    a, b = [jobs.match_score(c) for c in every], rust("scores", all=every)
    off = [(c, x, y) for c, x, y in zip(every, a, b) if x != y]
    check(f"the match score, all {len(every)} of them", not off, f"{len(off)}: {off[:1]}")
    check("the app's data folder", rust("data_dir") == str(cjkfonts.app_data_dir()))


# --- the same change on both sides -------------------------------------------

MADE_UP = ("id", "updated_at", "created_at", "at", "deleted_at")


def scrub(v):
    """Without what differs by nature: ids made up on the spot, the second,
    and whether a field just emptied is "" or None (it is not in the file;
    Python says "" until it next reads it)."""
    if isinstance(v, dict):
        return {k: ("*" if k in MADE_UP and x else scrub(x)) for k, x in v.items()}
    return [scrub(x) for x in v] if isinstance(v, list) else (None if v == "" else v)


def texts(ws: Path) -> list[str]:
    ids = re.compile(r"\b[0-9a-f]{8}([0-9a-f]{24})?\b|\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d")
    # An id that is all digits is quoted, one with a letter in it is not.
    return sorted(ids.sub("*", f.name + "\n" + f.read_text(encoding="utf-8")).replace("'*'", "*")
                  for d in ("tracker", ".trash/tracker") for f in (ws / d).glob("*.yaml"))


def writes() -> None:
    print("The same changes")
    base = {"company": "Société Générale", "title": "Ingénieur C++", "status": "applied",
            "notes": "a\nb", "url": "https://x.io", "language": "fr"}
    match = {"criteria": [{"key": k, "rating": "4"} for k in jobs.MATCH_CRITERIA], "strengths": ["x", "", 3]}
    changes = [
        {"status": "interviewing"}, {"status": "nope"}, {"score": 4}, {"score": 4}, {"location": ""},
        {"append_note": "  Called back. "}, {"interview_at": "2026-09-12T10:00", "interview_tz": "Europe/London"},
        {"interview_tz": "Mars/Base"}, {"people": [{"email": "a@b.co", "last": "soon"}, {"role": "x"}, "junk"]},
        {"people": [{"email": "nope"}]}, {"people": None},
        {"people": [{"name": "Z", "link": "z.io"}], "contact_email": "own@x.io"},
        {"rounds": [{"kind": "Phone", "at": "2026-09-12T10:00", "outcome": "passed"},
                    {"kind": "Panel", "at": "2026-10-01T10:00", "tz": "Asia/Tokyo"}]},
        {"interview_at": "2026-10-02T11:00:00"}, {"interview_at": None}, {"rounds": [{"at": "tomorrow"}]},
        {"rounds": [{"outcome": "maybe"}]}, {"rounds": "x"},
        {"rounds": [{"at": "2026-09-12T10:00", "outcome": "failed"}]},
        {"interview_at": "2026-11-02T11:00", "interview_tz": None}, {"rounds": []},
        {"match": match}, {"match": {"criteria": []}}, {"match": {"criteria": [{"key": "x"}]}},
        {"match": {"criteria": [{"key": "skills", "rating": 9}]}}, {"match": "x"},
        {"match": {"criteria": [{"key": "skills", "rating": "many"}]}}, {"match": None},
        {"prep": {"questions": [{"q": " Why? ", "src": "??", "state": "got"}, {"q": ""}, 3],
                  "stories": [{"req": "Go", "proof": "x"}], "asks": [{"q": "Pay?", "keep": 1}], "by": "Me"}},
        {"prep": None}, {"status": "offer", "salary_offered": 60000, "salary_currency": "GBP"},
        {"status": "accepted", "append_note": "Yes!"}, {"company": "New Name", "notes": ""},
        {"followup_date": "2026-09-12", "unknown": 1}]
    a, b = fresh(), fresh()
    ja, jb = jobs.add_job(a, base), rust("add", b, data=base)
    compare("a new application", scrub(ja), scrub(jb))
    odd = []
    for c in changes:
        try:
            x = {"ok": scrub(jobs.update_job(a, ja["id"], c))}
        except ValueError as e:
            x = {"bad": str(e)}
        y = rust.raw("update", b, id=jb["id"], data=c)
        y = {"ok": scrub(y["ok"])} if "ok" in y else y
        if dumped(x) != y or texts(a) != texts(b):
            odd.append(f"{c}: python {x} / rust {y}\n{texts(a)}\n{texts(b)}")
    check(f"{len(changes)} changes, good and bad: same answers, same files", not odd, f"{len(odd)}: {odd[:1]}")
    compare("a language nobody said", "fr",
            rust("add", fresh(), language="fr", data={"title": "a", "company": "b"})["language"])
    for bad in ({}, {"title": "a"}, {"title": "a", "company": "b", "status": "x"}):
        try:
            jobs.add_job(a, bad)
            want = ""
        except ValueError as e:
            want = str(e)
        compare(f"refused: {bad}", want, rust.raw("add", b, data=bad).get("bad"))
    twin = {"company": "Société Générale", "title": "Ingénieur C++", "language": "fr"}
    far = {"company": "日本", "title": "語", "language": "ja"}
    for d in (twin, far):
        jobs.add_job(a, d)
        rust("add", b, data=d)
    compare("file names", texts(a), texts(b))
    compare("a company's logo", jobs.set_company_logo(a, " société générale", "l.png"),
            rust("logo", b, company=" société générale", logo="l.png"))
    compare("  in every file", texts(a), texts(b))
    jobs.delete_job(a, ja["id"])
    rust("delete", b, id=jb["id"])
    compare("deleted", texts(a), texts(b))
    compare("  and in the trash", scrub(jobs.list_trash(a)), scrub(rust("trash", b)))
    bin_ = b / ".trash/tracker"
    (bin_ / "old.yaml").write_text("id: old\ndeleted_at: '2020-01-01T00:00:00'\n", encoding="utf-8")
    rust("delete", b, id=rust("add", b, data=twin)["id"])
    check("what was deleted a month ago is gone for good",
          not (bin_ / "old.yaml").exists() and len(list(bin_.iterdir())) == 2)
    # Each side restores what the other deleted.
    compare("restored by the other side", scrub(rust("restore", a, id=ja["id"])),
            scrub(jobs.restore_job(b, jb["id"])))
    compare("  and only once", rust.raw("restore", b, id=jb["id"]).get("bad"),
            "That application is no longer in the trash.")
    check("nothing half-written left behind", not [f for w in (a, b) for f in w.rglob("*.tmp")])


# --- both at once ------------------------------------------------------------

WRITER = """
import sys
sys.path.insert(0, sys.argv[1])
import jobs
from pathlib import Path
for i in range(int(sys.argv[4])):
    jobs.update_job(Path(sys.argv[2]), sys.argv[3], {"append_note": f"{sys.argv[5]}-{i}",
        "status": ["interviewing", "applied"][i % 2]})
"""


def together() -> None:
    print("Both writing at once")
    ws = fresh()
    j = jobs.add_job(ws, {"company": "Busy", "title": "x", "status": "applied"})
    n, broken = 40, []
    link = SCRATCH / "link"
    try:
        link.symlink_to(ws, target_is_directory=True)
    except OSError:                     # Windows without the right to
        link = ws

    def rust_writer(name: str, at: Path) -> None:
        t = Tool()
        for i in range(n):
            t("update", at, id=j["id"], data={"append_note": f"{name}-{i}",
                                              "status": ["offer", "applied"][i % 2]})
        t.close()

    done = threading.Event()

    def reader() -> None:
        t = Tool()
        while not done.is_set():
            if len(t("list", ws)) != 1:
                broken.append("not one application")
        t.close()

    look = threading.Thread(target=reader)
    look.start()
    py = [subprocess.Popen([sys.executable, "-c", WRITER, str(HERE), str(ws), j["id"], str(n), f"py{k}"])
          for k in range(2)]
    rs = [threading.Thread(target=rust_writer, args=(f"rs{k}", at)) for k, at in enumerate((ws, link))]
    for t in rs:
        t.start()
    for t in rs:
        t.join()
    codes = [p.wait() for p in py]
    done.set()
    look.join()
    rec = jobs.list_jobs(ws)[0]
    lines = {ln.split("] ")[1] for ln in rec["notes"].splitlines()}
    want = {f"{w}-{i}" for w in ("py0", "py1", "rs0", "rs1") for i in range(n)}
    check("every writer finished", codes == [0, 0], str(codes))
    check(f"all {len(want)} notes are there", lines == want, f"{len(want - lines)} lost")
    hist = [h["status"] for h in rec["status_history"]]
    check("the status history has no gap", all(a != b for a, b in zip(hist, hist[1:])), str(hist))
    check("nobody saw half a file", not broken, str(broken[:1]))


def left_to_python() -> None:
    print("Left to Python")
    for name, text in {"broken YAML": "company: [unclosed\n", "a list for a company": "company: [a]\n",
                       "a date in words": "company: a\nfollowup_date: next week\n",
                       "the same key twice": "company: a\ncompany: b\n"}.items():
        ws = fresh()
        (ws / "tracker" / "x.yaml").write_text(text, encoding="utf-8")
        check(name, "unsure" in rust.raw("list", ws))
    ws = fresh()
    (ws / "applications.db").write_bytes(b"")
    check("a tracker still in applications.db", "unsure" in rust.raw("list", ws))
    check("  which is not written beside",
          "unsure" in rust.raw("add", ws, data={"company": "a", "title": "b", "language": "en"})
          and not list((ws / "tracker").iterdir()))
    ws = Path(tempfile.mkdtemp(dir=SCRATCH))
    check("no tracker folder yet is an empty list", rust("list", ws) == [] == jobs.list_jobs(ws))


def through_the_app() -> None:
    """The routes as the app asks for them, native and not, beside a worker
    asked directly."""
    print("Through the app")
    if importlib.util.find_spec("rendercv") is None:
        return print("  skipped: the worker needs rendercv installed")
    os.environ["CVSTUDIO_CLIP_PORT"] = "0"
    ws = fresh()
    args = [str(HERE / "server_main.py"), "--worker", "--workspace", str(ws)]
    app = Tool()
    check("the router starts the worker", app("start", program=sys.executable, args=args) is True)

    def ask(method: str, target: str, body: dict | None = None) -> dict:
        return app("ask", method=method, target=target, body=json.dumps(body) if body is not None else "")

    direct = subprocess.Popen([sys.executable, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
    json.loads(direct.stdout.readline())

    def python(method: str, target: str, body: dict | None = None) -> dict:
        direct.stdin.write(json.dumps({"id": 1, "method": method, "target": target,
                                       "body": json.dumps(body or {})}) + "\n")
        direct.stdin.flush()
        r = json.loads(direct.stdout.readline())
        return {k: r[k] for k in ("status", "ctype", "text")}

    def read(r: dict) -> dict:
        said = json.loads(r["text"]) if r["ctype"] == "application/json" else no_stamp(r["text"])
        return {**r, "text": said}

    def same(name: str, *request) -> None:
        compare(name, read(python(*request)), read(ask(*request)))

    new = ask("POST", "/api/jobs", {"company": "Acme", "title": "SRE", "status": "applied",
                                    "followup_date": "2026-01-01", "interview_at": "2026-09-12T10:00"})
    check("an application added through the worker", new["status"] == 200, str(new)[:200])
    paths = ["/api/funnel", "/api/funnel?since=2020-01-01", "/api/alerts", "/api/calendar.ics",
             "/api/calendar.ics?id=nope", "/api/jobs/trash", "/api/jobs/export", "/api/jobs/export?format=csv"]
    for p in paths:
        same(f"GET {p}", "GET", p)
    check("  and it is in them", json.loads(ask("GET", "/api/alerts")["text"])["counts"]["followup_due"] == 1)
    prefs = Path(os.environ["CVSTUDIO_DATA_DIR"]) / "prefs.json"
    for body in ({"replace": {"a": 1, "é": [1, {}], "f": 0.5}}, {"set": {"b": None, "k" * 65: 1}}, {}):
        a = read(python("POST", "/api/prefs", body)), prefs.read_text(encoding="utf-8")
        if "set" in body:
            ask("POST", "/api/prefs", {"replace": {"a": 1, "é": [1, {}], "f": 0.5}})
        b = read(ask("POST", "/api/prefs", body)), prefs.read_text(encoding="utf-8")
        compare(f"preferences, {list(body)}: the same reply and file", a, b)
    same("preferences too large", "POST", "/api/prefs", {"set": {"x": "y" * 300_000}})
    ask("POST", "/api/sample", {"on": True, "applications": 12})
    n = json.loads(ask("GET", "/api/funnel")["text"])["totals"]["total"]
    check("the sample data, once it is open", n >= 12, str(n))
    ask("POST", "/api/sample", {})
    n = json.loads(ask("GET", "/api/funnel")["text"])["totals"]["total"]
    check("and the real workspace again after", n == 1, str(n))
    direct.stdin.close()
    direct.wait()
    app.close()


def main() -> int:
    if not TOOL.exists():
        print(f"{TOOL} is not built: cargo build -p cvstudio-core, in src-tauri")
        return 1
    rules()
    yaml_text()
    yaml_read()
    ws = filled()
    jobs.delete_job(ws, jobs.list_jobs(ws)[1]["id"])
    reads(ws, "A tracker Python wrote")
    for j in rust("list", ws)[::3]:
        rust("update", ws, id=j["id"], data={"append_note": "seen", "score": 2})
    rust("delete", ws, id=rust("list", ws)[2]["id"])
    reads(ws, "The same one after Rust wrote to it")
    writes()
    left_to_python()
    together()
    through_the_app()
    rust.close()
    print("\nall good" if not fails else f"\n{fails} failed")
    shutil.rmtree(SCRATCH, ignore_errors=True)
    return 1 if fails else 0


if __name__ == "__main__":
    raise SystemExit(main())
