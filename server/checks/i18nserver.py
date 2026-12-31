"""Every message the app can put in front of someone has a translation.

The page shows the app's errors as it gets them, and translates them the way
it translates everything else: by looking the whole text up in the catalogue,
or matching one of its patterns. So a new `Error::Bad("…")` or `ValueError("…")`
with no entry stays English in every language, and no screen tour would find
it, because it only shows when something goes wrong.

This reads the source instead, the core's and the worker's: each message made
or raised, each "error" and "hint" in a reply, with the parts filled in at run
time standing in as a name. Those meant for a programmer rather than a person
are listed in INTERNAL, as is what the core calls Unsure: something on disk
that is not as it should be, which no one can be told how to mend.

    python checks/i18nserver.py
"""

import ast
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
CRATES = HERE.parent / "src-tauri" / "crates"
sys.path.insert(0, str(HERE / "i18n"))
from catalogue import C, RX  # noqa: E402

PYTHON = [*sorted((HERE / "studio_core").glob("*.py")), HERE / "importer.py", HERE / "letters.py",
          HERE / "languages.py"]
RUST = [f for crate in ("core", "app") for f in sorted((CRATES / crate / "src").rglob("*.rs"))
        if f.parent.name != "bin"]
FILL = "Engineering"   # what a run-time part looks like, for matching a pattern

# For a programmer, never shown in the interface.
INTERNAL = {
    "the config file is not a JSON object", "the config file is not a YAML mapping",
    "unknown client: Engineering", "path outside the workspace", "not http", "too large",
    "unauthorised: supply X-API-Key", "bad request", "not found", "file not found",
    "Unknown fix: Engineering", "Engineering: Engineering",
    "no stdin", "no stdout", "The arguments are not JSON: Engineering", "[The page as it looked then.]",
    "method not allowed", "There is no folder for the app's data.",
    "Typst mapping is unavailable in this build", "Engineering is too large to read",
    # The reason in brackets after "…config file cannot be read": the file's own fault.
    '"mcpServers" is not a JSON object', '"mcp_servers" is not a YAML mapping',
}


def text(node) -> str | None:
    """The message a node builds, run-time parts filled in; None when it is
    not built from literal text at all."""
    if isinstance(node, ast.Constant):
        return node.value if isinstance(node.value, str) else None
    if isinstance(node, ast.JoinedStr):
        return "".join(v.value if isinstance(v, ast.Constant) else FILL for v in node.values)
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
        a, b = text(node.left), text(node.right)
        if a is None and b is None:
            return None
        return (a if a is not None else FILL) + (b if b is not None else FILL)
    if isinstance(node, ast.BoolOp):          # x or "fallback"
        for v in node.values:
            t = text(v)
            if t is not None:
                return t
    return None


def of_python(path: Path):
    tree = ast.parse(path.read_text(encoding="utf-8"))
    for node in ast.walk(tree):
        if isinstance(node, ast.Raise) and isinstance(node.exc, ast.Call) and node.exc.args:
            yield node.lineno, text(node.exc.args[0])
        elif isinstance(node, ast.Dict):
            for k, v in zip(node.keys, node.values):
                if isinstance(k, ast.Constant) and k.value in ("error", "hint"):
                    yield node.lineno, text(v)
        elif isinstance(node, ast.Assign) and any(
                isinstance(t, ast.Name) and t.id == "HINTS" for t in node.targets):
            for pair in node.value.elts:
                yield pair.lineno, text(pair.elts[1])


STRING = r'"(?:[^"\\]|\\.)*"'
# What makes a message, up to the bracket that opens it, or the reply's key.
MAKES = re.compile(r'(?:Error::(?:Bad|Denied|Missing)|Refused::No|Response::error|\bnot_ok|\bbad|\bErr(?=\(")'
                   r'|\bok_or|turn\.error|Failed::Said)'
                   r'\s*\(|"(?:error|hint)"\s*:|let (?:why|hint)\b[^=;]*=|"text":|^const (?:LOST|BUSY|GONE): &str =', re.M)


def of_rust(path: Path):
    source = path.read_text(encoding="utf-8")
    source = source.split("#[cfg(test)]")[0]
    # Comments go, their lines stay; text that looks like one does not.
    source = re.sub(STRING + r"|//[^\n]*", lambda m: "" if m[0].startswith("//") else m[0], source, flags=re.S)
    for made in MAKES.finditer(source):
        depth, at = 1 if made[0].endswith("(") else 0, made.end()
        for part in re.finditer(STRING + r"|[()\[\]{},;]", source[at:], re.S):
            c = part[0]
            if c[0] == '"':
                yield source.count("\n", 0, at + part.start()) + 1, plain(c)
            elif c in "([{":
                depth += 1
            elif c in ")]}":
                depth -= 1
            if depth < 1 and (c in ";)]}" or c == "," and not made[0].endswith("(")):
                break


def plain(literal: str) -> str:
    s = re.sub(r"\\\n\s*", "", literal[1:-1])
    s = s.replace('\\"', '"').replace("\\n", "\n").replace("\\\\", "\\")
    return re.sub(r"\{[^{}]*\}", FILL, s)


def known(s: str) -> bool:
    s = re.sub(r"\s+", " ", s).strip()
    return s in C or any(re.search(r[0], s) for r in RX)


missing, seen = [], 0
for path in [*PYTHON, *RUST]:
    for line, s in (of_python if path.suffix == ".py" else of_rust)(path):
        # A message is words, to a person; a key or a route is not.
        if not s or s in INTERNAL or not re.search(r"[A-Za-z]{3}", s):
            continue
        if path.suffix == ".rs" and " " not in s:
            continue
        seen += 1
        if not known(s):
            missing.append(f"  MISS  {path.relative_to(HERE.parent).as_posix()}:{line}  {s!r}")
print("\n".join(missing) if missing else f"every message the app sends is translated ({seen})")
sys.exit(1 if missing or seen < 100 else 0)
