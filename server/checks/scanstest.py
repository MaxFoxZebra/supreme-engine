"""Job scans: what a scheduled search found, waiting for a yes or a no.

    python checks/scanstest.py

The spreadsheet first (a sheet written by someone else, the one CV Studio
writes, odd files); then a yes and a no in the app; then through the MCP
server as a client, the way a morning search hands its jobs over.
"""

from __future__ import annotations

import csv
import io
import zipfile
from concurrent.futures import ThreadPoolExecutor

from app import App, Checks, Mcp

check = Checks("scan")
OWN = "Job scans.xlsx"

# The columns a scheduled search writes to a Google Sheet, exported as CSV.
SHEET = [
    ["Date", "Scan", "Company", "Role", "Location", "Sector", "Top pick", "Brazil office", "Posted",
     "Why it fits", "Link", "My status"],
    ["2026-10-14", "Media, AI & cloud", "Dailymotion", "Solutions Engineer", "Paris", "Video & media", "", "",
     "date unknown", "Video delivery", "https://www.welcometothejungle.com/x/dm?utm_source=scan", "To review"],
    ["2026-10-14", "Media, AI & cloud", "Scaleway", "AI Solutions Architect", "Paris", "Cloud & data", "Yes", "",
     "2026-10-11", "Cloud", "https://jobs.lever.co/scaleway/1", "To review"],
    ["2026-10-14", "Retail, e-commerce & payments", "Adyen", "Solutions Engineer", "Paris", "Payments", "", "Yes",
     "2026-10-09", "Payments", "https://careers.adyen.com/1", "Not interested"],
    ["2026-10-13", "Media, AI & cloud", "Mistral AI", "Forward Deployed Engineer", "Paris", "AI labs", "", "",
     "2026-10-12", "LLM", "https://jobs.ashbyhq.com/mistral/1", "Applied"],
]


class Scans:
    """A folder of sheets, as the app shows it."""

    def __init__(self, app: App, name: str):
        self.app, self.folder = app, app.ws / name
        self.folder.mkdir()
        app.post("/api/prefs", {"set": {"scan_folder": name}})

    def state(self) -> dict:
        return self.app.get("/api/scans")

    def new(self) -> dict:
        return {r["company"]: r for r in self.state()["new"]}

    def record(self, *jobs: dict, **more) -> dict:
        return self.app.post("/api/scans/record", {"jobs": list(jobs), **more})

    def skip(self, *keys: str) -> None:
        self.app.post("/api/scans/decide", {"keys": list(keys), "status": "Skipped"})

    def sheet(self, name: str = OWN) -> str:
        """Everything written in a spreadsheet, as one text."""
        with zipfile.ZipFile(self.folder / name) as z:
            return "".join(z.read(n).decode("utf-8") for n in z.namelist() if n.endswith(".xml"))


def the_spreadsheet(app: App) -> None:
    print("A sheet someone else wrote")
    s = Scans(app, "claude crons")
    check("the scans folder can be any folder of the workspace but CV Studio's own",
          s.state()["choices"] == ["claude crons"], s.state()["choices"])
    out = io.StringIO()
    csv.writer(out).writerows(SHEET)
    (s.folder / "scans.csv").write_text(out.getvalue(), encoding="utf-8", newline="")
    st, new = s.state(), s.new()
    check("its columns are read by name", set(new) == {"Dailymotion", "Scaleway"}, list(new))
    check("the scan is the scan, and the sector a column of its own", new["Scaleway"]["scan"] == "Media, AI & cloud"
          and new["Scaleway"]["details"].get("Sector") == "Cloud & data", new["Scaleway"])
    check("a status in words is understood", st["counts"] == {"new": 2, "added": 1, "skipped": 1}, st["counts"])
    check("a top pick comes first in its day", list(new)[0] == "Scaleway", list(new))

    print("The one CV Studio writes")
    app.post("/api/jobs", {"company": "Acme", "title": "Platform Engineer"})
    before = app.get("/api/pulse")
    r = s.record(
        {"company": "Dust", "title": "Solutions Engineer", "url": "https://jobs.ashbyhq.com/dust/9", "why": "Agents",
         "details": {"Top pick": True, "Sector": "AI labs", "Location": "ignored"}},
        {"company": "Scaleway", "role": "AI Solutions Architect", "link": "https://jobs.lever.co/scaleway/1/"},
        {"company": "Acme", "role": "Platform Engineer", "link": "https://acme.example/jobs/2"},
        scan="Media, AI & cloud")
    check("a job already there is left out, one already applied to is not offered",
          (r["added"], r["already"], r["tracked"]) == (1, 1, 1), r)
    check("it is a real spreadsheet", (s.folder / OWN).is_file() and "Dust" in s.sheet(), list(s.folder.iterdir()))
    details = s.new()["Dust"]["details"]
    check("with what the search said beyond the columns", details == {"Top pick": "Yes", "Sector": "AI labs"}, details)
    check("the app can tell it changed", app.get("/api/pulse") != before)
    s.skip(new["Dailymotion"]["key"])
    again = s.record({"company": "Dailymotion", "role": "Solutions Engineer",
                      "link": "https://www.welcometothejungle.com/x/dm/?utm_source=other#top"})
    check("a job passed on is not offered again, whatever tracks its link",
          again["added"] == 0 and "Dailymotion" not in s.new(), again)
    check("and the sheet it came from is not rewritten",
          (s.folder / "scans.csv").read_text(encoding="utf-8").count("To review") == 2)

    print("An empty file made for it")
    s = Scans(app, "made for it")
    (s.folder / "jobs.xlsx").write_bytes(b"")
    check("is the one it writes", s.state()["file"] == "jobs.xlsx", s.state()["file"])
    s.record({"company": "Umbrella", "role": "SRE", "link": "https://umbrella.example/sre"})
    check("and becomes the spreadsheet", "Umbrella" in s.sheet("jobs.xlsx"))


def odd_files(app: App) -> None:
    print("Odd files")

    def read(name: str, *files: tuple[str, bytes]) -> dict:
        s = Scans(app, name)
        for f, data in files:
            (s.folder / f).write_bytes(data)
        return s.state()

    st = read("odd 1", ("a.csv", b"Acme,SRE,https://x.example/1\nBeta,Dev,https://x.example/2\n"))
    check("a sheet with no header offers each link", st["counts"]["new"] == 2, st["counts"])
    st = read("odd 2", ("a.csv", b"Company,Role,Link\nAcme,SRE,http://[x\nBeta,Dev,https://x.example/2\n"))
    keys = [r["key"] for r in st["new"]]
    check("a link that is no address is only text", keys == ["job:acme|sre", "https://x.example/2"], keys)
    st = read("odd 3", ("a.csv", "Entreprise;Poste\rSoci\xe9t\xe9;SRE, Lyon\r".encode("cp1252") + b"\x81;Dev"))
    got = [(r["company"], r["role"]) for r in st["new"]]
    check("an old Mac's line ends, an old Windows' letters, semicolons",
          got == [("Soci\xe9t\xe9", "SRE, Lyon"), ("\ufffd", "Dev")], got)
    st = read("odd 4", ("good.csv", b"Company,Role\nAcme,SRE\n"),
              ("huge.csv", b"Company,Role\n" + b"x" * 200_000 + b",Dev\n"), ("bad.xlsx", b"PK no"))
    check("one that cannot be read does not hide the others",
          [r["company"] for r in st["new"]] == ["Acme"] and len(st["problems"]) == 2, st["problems"])

    print("The sheet is never lost")
    s = Scans(app, "never lost")
    s.record(*({"company": f"C{n}", "role": "Dev\uffff"} for n in range(12)))
    keys = [r["key"] for r in s.state()["new"]]
    check("a character no sheet can hold is left out", len(keys) == 12, s.state()["problems"])
    with ThreadPoolExecutor(10) as pool:
        list(pool.map(s.skip, keys[:10]))
    check("ten decisions at once are all kept", s.state()["counts"]["skipped"] == 10, s.state()["counts"])
    sheet = s.folder / OWN
    whole = sheet.read_bytes()
    sheet.write_bytes(whole[:500])
    r = s.record({"company": "Late", "role": "Dev"})
    check("a damaged sheet is not written over", not r["written"] and sheet.read_bytes() == whole[:500], r)
    check("  and what waits is shown", list(s.new()) == ["Late"] and s.state()["pending"])
    sheet.write_bytes(whole)
    s.skip(keys[10])
    st = s.state()
    check("  and is written once it is back", st["counts"] == {"new": 2, "added": 0, "skipped": 11}
          and not st["pending"] and "Late" in s.sheet(), st["counts"])


def yes_and_no(app: App) -> None:
    print("Yes and no, in the app")
    s = Scans(app, "yes and no")
    s.record({"company": "Initech", "role": "Solutions Engineer", "link": "http://127.0.0.1:9/initech",
              "why": "The integrations work", "notes": "Seen twice"},
             {"company": "Globex", "role": "TAM", "link": "http://127.0.0.1:9/globex"}, scan="Morning search")
    k = {c: r["key"] for c, r in s.new().items()}
    count = len(app.jobs())
    r = app.post("/api/scans/add", {"key": k["Initech"]})
    job = r["job"]
    check("a yes is an application", job["company"] == "Initech" and job["title"] == "Solutions Engineer"
          and job["url"] == "http://127.0.0.1:9/initech", job)
    check("with the search's reason in its notes, and the search as its source",
          "The integrations work" in (job.get("notes") or "") and job.get("source") == "Morning search", job)
    check("and says when its posting could not be read", r["posting"] == "unread", r["posting"])
    check("it is not waiting any more", list(s.new()) == ["Globex"] and s.state()["counts"]["added"] == 1)
    again = app.post("/api/scans/add", {"key": k["Initech"]})
    check("a second yes adds nothing", again["already"] and len(app.jobs()) == count + 1, again)
    app.post("/api/scans/undo", {"key": k["Initech"], "job_id": job["id"]})
    trash = app.get("/api/jobs/trash")["trash"]
    check("taking it back moves the application to the trash",
          len(app.jobs()) == count and any(t["id"] == job["id"] for t in trash))
    check("and the job is waiting again", "Initech" in s.new())
    s.skip(k["Globex"])
    check("a no is remembered", s.state()["counts"]["skipped"] == 1)
    app.post("/api/scans/undo", {"key": k["Globex"]})
    check("and can be taken back", "Globex" in s.new())
    check("a job not in the folder is refused", app.refused("/api/scans/add", {"key": "https://nowhere.example/x"}))
    check("a status that is not one is refused",
          app.refused("/api/scans/decide", {"keys": [k["Globex"]], "status": "Maybe"}))


def an_ai_client(app: App, ai: Mcp) -> None:
    print("Through an AI client")
    Scans(app, "from the client")
    tools = ai.tools()
    check("the scan tools are listed", {"decide_job_scan", "record_job_scan"} <= set(tools))
    check("list_jobs only reads", (tools["list_jobs"].get("annotations") or {}).get("readOnlyHint") is True)
    hand = lambda *jobs, **more: ai.text("record_job_scan", jobs=list(jobs), **more)
    jobs = [{"company": "Scaleway", "role": "AI Solutions Architect", "link": "https://jobs.lever.co/scaleway/1",
             "why": "Cloud", "details": {"Top pick": True}},
            {"company": "Datadog", "role": "Sales Engineer", "link": "https://careers.datadoghq.com/1"}]
    count = len(app.jobs())
    said = hand(*jobs, scan="Media, AI & cloud")
    check("a search hands its jobs over", said.startswith("2 new job"), said)
    said = hand(*jobs, scan="Media, AI & cloud")
    check("and handing them over again is harmless", said.startswith("0 new job"), said)
    waiting = lambda **more: ai.call("list_jobs", status="found", **more)["structuredContent"]["result"]
    listing = waiting()
    check("what is waiting can be read", [j["company"] for j in listing].count("Scaleway") == 1
          and len(listing) == 2, listing)
    check("and one of them found", [j["company"] for j in waiting(query="datadog")] == ["Datadog"])
    check("none of them among the applications", all("key" not in j for j in
          ai.call("list_jobs")["structuredContent"]["result"]))
    check("nothing became an application", len(app.jobs()) == count)
    # The user's yes or no, told to Claude rather than swiped in the app.
    hand({"company": "Qonto", "role": "Solutions Engineer", "why": "Fintech"})
    listing = waiting()
    key = lambda company: next((j["key"] for j in listing if j["company"] == company), None)
    check("each waiting job is listed with the key to decide it by",
          all(key(n) for n in ("Scaleway", "Datadog", "Qonto")), listing)
    r = ai.call("decide_job_scan", key=key("Datadog"), decision="no")
    check("a no passes on it", not r.get("isError") and len(waiting()) == 2, r)
    said = ai.text("decide_job_scan", key=key("Qonto"), decision="yes")
    check("a yes makes it an application, and says what comes next",
          len(app.jobs()) == count + 1 and "tailored" in said, said)
    check("and nothing but yes or no is taken",
          ai.call("decide_job_scan", key=key("Scaleway"), decision="maybe").get("isError"))
    check("no jobs is an error", ai.call("record_job_scan", jobs=[]).get("isError"))


def main() -> int:
    with App() as app:
        the_spreadsheet(app)
        odd_files(app)
        yes_and_no(app)
        with app.mcp() as ai:
            an_ai_client(app, ai)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
