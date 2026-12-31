"""Applications from before they were files: what applications.db holds, as it
holds it. The core moves them into files (tracker/legacy.rs)."""

from __future__ import annotations

import sqlite3
from contextlib import closing
from pathlib import Path


def rows(db: Path) -> dict:
    with closing(sqlite3.connect(db, timeout=15.0)) as con:
        con.row_factory = sqlite3.Row
        tables = {r[0] for r in con.execute("SELECT name FROM sqlite_master WHERE type='table'")}
        return {name: [dict(r) for r in con.execute(f"SELECT * FROM {name}")]  # noqa: S608 -- both ours
                if name in tables else [] for name in ("jobs", "trash")}
