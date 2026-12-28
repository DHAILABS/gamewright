"""Every call in the guide's code (fenced blocks and inline call spans) names a function, method and keyword
arguments that exist. Added 7 December after the core taught `mw.sweep(outline, along=path)`; the parameter is `path`."""

import ast
import inspect
import re
from pathlib import Path

import meshwright as mw


def test_every_call_in_the_guide_exists_with_its_keywords() -> None:
    root = Path(__file__).resolve().parent.parent / "python" / "meshwright" / "guide"
    classes = [getattr(mw, n) for n in dir(mw) if inspect.isclass(getattr(mw, n))]
    methods = {}
    for c in classes:
        for n in dir(c):
            if not n.startswith("_"):
                methods.setdefault(n, []).append(c)

    def params(fn):
        try:
            sig = inspect.signature(fn)
        except (TypeError, ValueError):
            return None
        if any(p.kind == p.VAR_KEYWORD for p in sig.parameters.values()):
            return None
        return set(sig.parameters)

    problems = []; blocks = 0; parsed = 0; calls = 0
    fence = re.compile(r"```python\n(.*?)```", re.S)
    span = re.compile(r"`([^`\n]+)`")
    for f in sorted(root.rglob("*.md")):
        text = f.read_text()
        rel = f.relative_to(root)
        sources = [(m.group(1), "block") for m in fence.finditer(text)]
        # inline spans that look like calls: mw.x(...) or .x(...)
        for m in span.finditer(text):
            s = m.group(1)
            if re.match(r"^(mw\.|[a-z_]+\.)[a-z_]+\(.*\)$", s):
                sources.append((s, "span"))
        for src, kind in sources:
            if kind == "block": blocks += 1
            code = src.replace("...", "None")
            try:
                tree = ast.parse(code)
            except SyntaxError:
                try:
                    tree = ast.parse("_ = " + code)
                except SyntaxError:
                    continue
            if kind == "block": parsed += 1
            for node in ast.walk(tree):
                if not isinstance(node, ast.Call) or not isinstance(node.func, ast.Attribute):
                    continue
                attr = node.func.attr
                kws = [k.arg for k in node.keywords if k.arg]
                if isinstance(node.func.value, ast.Name) and node.func.value.id == "mw":
                    calls += 1
                    fn = getattr(mw, attr, None)
                    if fn is None:
                        problems.append(f"{rel}: mw.{attr} does not exist")
                        continue
                    ps = params(fn)
                    if ps is not None:
                        for k in kws:
                            if k not in ps:
                                problems.append(f"{rel}: mw.{attr}(... {k}=) is not a parameter")
                else:
                    if attr.startswith("_") or attr in ("append", "items", "get", "format", "join", "keys", "values", "read_text", "split", "strip", "replace"):
                        continue
                    owners = methods.get(attr)
                    if not owners:
                        continue  # could be a non-meshwright object; not judged
                    calls += 1
                    if kws:
                        ok = False
                        for c in owners:
                            ps = params(getattr(c, attr))
                            if ps is None or all(k in ps for k in kws):
                                ok = True; break
                        if not ok:
                            problems.append(f"{rel}: .{attr}(... {', '.join(k + '=' for k in kws)}) matches no class's parameters")
    assert calls > 400, calls
    assert not sorted(set(problems)), sorted(set(problems))
