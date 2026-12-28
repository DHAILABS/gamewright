"""Slice 34: name the call and the part that was running when a build hit its time or memory limit.

The worker turns on `faulthandler`, which writes the script's Python stack to stderr when the
process aborts (a failed allocation in the Rust core under the 2 GiB limit) or when the runner
sends SIGUSR1 just before it kills a build that ran out of time. It needs no lock, so it works
while the core is busy inside one long call. Here the innermost frame in the user's script is
found in that dump (or in a Python traceback), and the statement on that line is read back from
the script to name the call and the part: `name="..."` in the statement, or else the variable it
assigns or the object whose method it calls.
"""

from __future__ import annotations

import ast
import re
from pathlib import Path
from typing import Any

_FRAME = re.compile(r'File "(?P<file>[^"]+)", line (?P<line>\d+)')


def _innermost_line(text: str, script: Path) -> int | None:
    """The line of the innermost frame in `script` in a faulthandler dump (most recent call first)
    or a Python traceback (most recent call last)."""
    try:
        want = str(script.resolve())
    except OSError:
        want = str(script)
    hits: list[int] = []
    for m in _FRAME.finditer(text):
        f = m.group("file")
        try:
            same = str(Path(f).resolve()) == want
        except OSError:
            same = f == str(script)
        if same:
            hits.append(int(m.group("line")))
    if not hits:
        return None
    if "most recent call first" in text:
        return hits[0]
    return hits[-1]


def _call_name(node: ast.expr) -> str:
    if isinstance(node, ast.Attribute):
        return f"{_call_name(node.value)}.{node.attr}" if isinstance(node.value, (ast.Name, ast.Attribute)) else node.attr
    if isinstance(node, ast.Name):
        return node.id
    return "?"


def where_stopped(text: str, script: str | Path) -> dict[str, Any] | None:
    """`{"line", "call", "part", "source"}` for the innermost script frame in `text`, or None."""
    script = Path(script)
    line = _innermost_line(text or "", script)
    if line is None:
        return None
    try:
        src = script.read_text(encoding="utf-8")
    except OSError:
        return {"line": line, "call": None, "part": None, "source": None}
    lines = src.splitlines()
    source = lines[line - 1].strip() if 0 < line <= len(lines) else None
    out: dict[str, Any] = {"line": line, "call": None, "part": None, "source": source}
    try:
        tree = ast.parse(src)
    except SyntaxError:
        return out
    local_defs = {n.name for n in ast.walk(tree) if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef))}
    # The smallest statement holding the line.
    stmt: ast.stmt | None = None
    for n in ast.walk(tree):
        if isinstance(n, ast.stmt) and not isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef,
                                                          ast.For, ast.While, ast.If, ast.With, ast.Try)):
            end = getattr(n, "end_lineno", n.lineno) or n.lineno
            if n.lineno <= line <= end and (stmt is None or (end - n.lineno) <= ((stmt.end_lineno or stmt.lineno) - stmt.lineno)):
                stmt = n
    if stmt is None:
        return out
    calls = [n for n in ast.walk(stmt) if isinstance(n, ast.Call)]
    # The outermost call into meshwright on that line: not a function the script defines itself.
    engine = [c for c in calls if _call_name(c.func).split(".")[-1] not in local_defs
              and c.lineno <= line <= (c.end_lineno or c.lineno)]
    if engine:
        out["call"] = _call_name(engine[0].func)
    for c in calls:
        for kw in c.keywords:
            if kw.arg == "name" and isinstance(kw.value, ast.Constant) and isinstance(kw.value.value, str):
                out["part"] = kw.value.value
                break
            if kw.arg == "name" and isinstance(kw.value, ast.JoinedStr):
                out["part"] = ast.unparse(kw.value)
                break
        if out["part"]:
            break
    if out["part"] is None:
        if engine and isinstance(engine[0].func, ast.Attribute) and isinstance(engine[0].func.value, ast.Name) \
                and engine[0].func.value.id != "mw":
            out["part"] = engine[0].func.value.id
        elif isinstance(stmt, ast.Assign) and len(stmt.targets) == 1 and isinstance(stmt.targets[0], ast.Name):
            out["part"] = stmt.targets[0].id
    return out


def describe(info: dict[str, Any] | None) -> str:
    """A sentence for the error message: what was running, on which part, at which line."""
    if not info:
        return ""
    bits = []
    if info.get("call"):
        bits.append(f"`{info['call']}(...)`")
    else:
        bits.append("the script")
    if info.get("part"):
        bits.append(f"on part {info['part']!r}")
    s = " It was running " + " ".join(bits) + f" at line {info['line']}"
    if info.get("source"):
        text = info["source"]
        if len(text) > 100:
            text = text[:97] + "..."
        s += f": {text}"
    return s + "."
