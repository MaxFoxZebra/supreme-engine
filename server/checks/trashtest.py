"""Deleting, restoring and renaming: nothing is lost by a click.

    python checks/trashtest.py
"""

from __future__ import annotations

from app import App, Checks

check = Checks("trash and rename")


def main() -> int:
    with App() as app:
        ws = app.sample()
        j = next(x for x in app.jobs() if x.get("cv_path") and len(x["status_history"]) > 1)
        trash = lambda: app.get("/api/jobs/trash")["trash"]
        app.post("/api/jobs/delete", {"id": j["id"]})
        check("a deleted application leaves the list", all(x["id"] != j["id"] for x in app.jobs()))
        check("and is in the trash", any(t["id"] == j["id"] for t in trash()))
        app.post("/api/jobs/restore", {"id": j["id"]})
        back = app.job(j["id"])
        check("Undo brings it back with its history and CV",
              back["status_history"] == j["status_history"] and back["cv_path"] == j["cv_path"])
        check("and empties the trash", not trash())

        documents = lambda: app.get("/api/state")["documents"]
        rename = lambda path, name: app.post("/api/doc/rename", {"path": path, "name": name})["path"]
        delete = lambda path: ws / app.post("/api/doc/delete", {"path": path})["trashed"]
        new = rename(j["cv_path"], "renamed cv")
        check("a document takes the name it is given", new.endswith(".yaml") and "renamed cv" in new, new)
        check("the application follows the rename", app.job(j["id"])["cv_path"] == new, app.job(j["id"])["cv_path"])
        tr = next(d for d in documents() if d.get("translation_of"))
        moved = rename(tr["path"], "french copy")
        check("a translation keeps its language suffix", moved.endswith("." + tr["lang"] + ".yaml"), moved)
        check("and stays linked to its source", any(
            d["path"] == moved and d.get("translation_of") == tr["translation_of"] for d in documents()))
        check("the base CV cannot be deleted", app.refused("/api/doc/delete", {"path": "profile/my-cv.yaml"}))
        gone = delete(new)
        check("a document goes to .trash, not away", gone.exists() and ".trash" in gone.parts, gone)
        check("and its application no longer points at it", app.job(j["id"])["cv_path"] is None)

        # Several times over, so that some pair falls in the same second.
        (ws / "applications" / "a").mkdir(parents=True, exist_ok=True)
        twins = [("profile/twin.yaml", "One"), ("applications/a/twin.yaml", "Two")]
        kept = {}
        for n in range(6):
            rel, name = twins[n % 2]
            (ws / rel).write_text(f"cv:\n  name: {name} {n}\n", encoding="utf-8")
            kept[delete(rel)] = f"{name} {n}"
        check("documents of one name deleted in the same second are all kept",
              len(kept) == 6 and all(who in p.read_text(encoding="utf-8") for p, who in kept.items()), kept)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
