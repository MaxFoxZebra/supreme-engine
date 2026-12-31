"""What the worker's modules share: the open workspace, which each request
says, and the YAML reader and writer that keeps a file as its author left it."""

from __future__ import annotations

import contextvars
import re
import threading
from pathlib import Path

from ruamel.yaml import YAML
from ruamel.yaml.constructor import RoundTripConstructor
from ruamel.yaml.representer import RoundTripRepresenter

THEMES = [
    "classic", "ember", "engineeringclassic", "engineeringresumes", "harvard",
    "ink", "moderncv", "opal", "sb2nov",
]
PAGE_SIZES = ["a4", "us-letter"]


class _OneAtATime:
    """A YAML object that one thread uses at a time.

    ruamel keeps the state of a load or a dump on the YAML object itself, and
    requests run at the same time, each on its own thread.
    """

    def __init__(self, yaml: YAML):
        self._yaml = yaml
        self._lock = threading.RLock()

    def load(self, stream):
        with self._lock:
            return self._yaml.load(stream)

    def dump(self, data, stream=None, **kw):
        with self._lock:
            return self._yaml.dump(data, stream, **kw)


class BareDate(str):
    """A date nobody quoted, as it was written."""


class _Constructor(RoundTripConstructor):
    """RenderCV changes how ruamel reads a date, for the whole process, the
    first time it is loaded: a CV edited after that had every date in it put
    in quotes. This reads one the same way before and after, as its text."""


class _Representer(RoundTripRepresenter):
    pass


_DATE = "tag:yaml.org,2002:timestamp"
_Constructor.add_constructor(_DATE, lambda c, node: BareDate(node.value))
_Representer.add_representer(BareDate, lambda r, date: r.represent_scalar(_DATE, str(date)))

_yaml_rt = YAML(typ="rt")
_yaml_rt.Constructor, _yaml_rt.Representer = _Constructor, _Representer
_yaml_rt.preserve_quotes = True
_yaml_rt.width = 4096  # stop ruamel re-wrapping bullet text into hard breaks
_yaml_rt.indent(mapping=2, sequence=4, offset=2)
yaml_rt = _OneAtATime(_yaml_rt)


_WORKSPACE: contextvars.ContextVar[Path] = contextvars.ContextVar("workspace")


class Context:
    """The workspace of the request this thread is answering."""

    version = "dev"

    @property
    def workspace(self) -> Path:
        return _WORKSPACE.get()

    @workspace.setter
    def workspace(self, value: Path | str) -> None:
        _WORKSPACE.set(Path(value))


ctx = Context()


def safe_path(raw: str) -> Path:
    """Resolve `raw` under the active workspace, refusing traversal outside it."""
    p = (ctx.workspace / raw).resolve()
    root = ctx.workspace.resolve()
    if p != root and root not in p.parents:
        raise PermissionError("path outside the workspace")
    return p


def rel(p: Path) -> str:
    return p.resolve().relative_to(ctx.workspace.resolve()).as_posix()


def is_cv_yaml(p: Path) -> bool:
    """Quick shape check so non-CV YAML files in the workspace stay out of the list."""
    try:
        head = p.read_text(encoding="utf-8", errors="ignore")[:8000]
    except OSError:
        return False
    return bool(re.search(r"(?m)^cv:\s*$", head))


def is_letter(p: Path) -> bool:
    return p.suffix == ".md"


def to_plain(obj):
    """Strip ruamel CommentedMap/Seq wrappers into plain JSON-serialisable Python."""
    if isinstance(obj, dict):
        return {k: to_plain(v) for k, v in obj.items()}
    if isinstance(obj, list):
        return [to_plain(v) for v in obj]
    if isinstance(obj, BareDate):
        return str(obj)
    return obj
