"""Add a photo, show it on a CV, render it, and take it away again.

    python checks/phototest.py

RenderCV refuses a CV whose photo path does not exist, so the part worth
checking is the round trip: the path each CV writes, the render with the
photo, and every CV still rendering after it is removed.
"""

from __future__ import annotations

import base64
import io

from app import App, Checks

check = Checks("photo")

CV = """cv:
  name: Alex Moreau
  location: Paris, France
  email: alex@example.com
  sections:
    summary:
      - I build infrastructure other engineers do not have to think about.
design:
  theme: classic
"""


def jpeg() -> bytes:
    from PIL import Image
    buf = io.BytesIO()
    Image.new("RGB", (600, 600), (150, 130, 110)).save(buf, "JPEG", quality=80)
    return buf.getvalue()


def main() -> int:
    rel = "profile/my-cv.yaml"
    with App() as app:
        cv, photo = app.ws / rel, app.ws / "photo.jpg"
        cv.write_text(CV, encoding="utf-8")
        opened = lambda: app.get("/api/doc", path=rel)
        save = lambda data: app.ask("POST", "/api/photo", {"path": rel, "data": base64.b64encode(data).decode()})

        print("Saving it")
        check("nothing before there is one", app.get("/api/state")["photo"] is None)
        r = save(b"GIF89a")
        check("anything but a JPEG is refused", not r.json["ok"] and not photo.exists(), r.text)
        r = save(jpeg())
        check("saved at the workspace root", r.status == 200 and photo.is_file(), r.text[:200])
        ref = opened()["photo_ref"]
        check("a CV in profile/ points at ../photo.jpg", ref == "../photo.jpg", ref)

        print("Showing it")
        app.post("/api/save", {"path": rel, "patches": [{"path": ["cv", "photo"], "value": ref}]})
        out = app.post("/api/render", {"path": rel})
        check("RenderCV renders the CV with the photo", out.get("ok"), (out.get("log") or "")[-300:])

        print("Removing it")
        r = app.post("/api/photo/remove")
        check("it comes off the CV that showed it", r["cleared"] == [rel], r)
        check("the file is gone", not photo.exists())
        out = app.post("/api/render", {"path": rel})
        check("and the CV still renders", out.get("ok"), (out.get("log") or "")[-300:])

        print("Where CVs usually go without one")
        photo.write_bytes(jpeg())
        app.post("/api/save", {"path": rel, "patches": [{"path": ["cv", "photo"], "value": ref}]})
        job = app.post("/api/jobs", {"company": "Acme", "title": "SRE", "cv_path": rel})
        for place, want in (("London, UK", True), ("Austin, TX, USA", True), ("Dublin", True),
                            ("Paris, France", False), ("Berlin", False)):
            app.post("/api/jobs/update", {"id": job["id"], "location": place})
            noted = any(c["id"] == "photo" for c in app.post("/api/ats", {"path": rel})["checks"])
            check(f"{place}: {'noted' if want else 'nothing said'}", noted == want)
    return check.done()


if __name__ == "__main__":
    raise SystemExit(main())
