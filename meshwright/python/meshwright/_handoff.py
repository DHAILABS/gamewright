"""Slice 36: the handoff. One short, deterministic block from which a fresh conversation or subagent
can pick up any asset alone: the request, the purpose, the style and the pack, the script (its path,
or its text when hosted), the last report's summary, any open notes, and the next step.

The request, purpose and style are read from the script's first comment lines when not given:

    # request: a small iron-banded strongbox with a hinged lid
    # purpose: prop
    # style: painted

Open notes (slice 30) come from `notes=` (a list of notes, or a JSON file of a list or of
`{"notes": [...]}`), else from `<script stem>.notes.json` beside the script. The hosted service
keeps its notes itself and passes them in; a note with `"closed": true` or `"status": "closed"` is
left out. When the last report has `located` (the build was given the notes as `locate=`), each
note shows the part and the script line it is on.
"""

from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any, Mapping, Sequence

from meshwright import _packs, _steer

_INTENT_RE = re.compile(r"^#\s*(request|purpose|style)\s*:\s*(.+?)\s*$")
MAX_WARNINGS = 3


def script_intent(text: str) -> dict[str, str]:
    """`request`, `purpose` and `style` from the comment lines at the top of a script."""
    out: dict[str, str] = {}
    for line in text.splitlines()[:40]:
        s = line.strip()
        if not s:
            continue
        m = _INTENT_RE.match(s)
        if m:
            out.setdefault(m.group(1), m.group(2))
        elif not s.startswith(("#", '"""', "'''")) and out:
            break
    return out


def _load_json(path: Path) -> Any:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def _find_report(script: Path, report: Any, out_dir: str | Path | None) -> tuple[dict | None, Path | None]:
    if isinstance(report, Mapping):
        return dict(report), None
    candidates: list[Path] = []
    if report is not None:
        candidates.append(Path(report))
    if out_dir is not None:
        candidates.append(Path(out_dir) / "report.json")
    candidates.append(Path.cwd() / "out" / script.stem / "report.json")
    for c in candidates:
        if c.is_file():
            data = _load_json(c)
            if isinstance(data, dict):
                return data, c
    return None, None


def _load_notes(script: Path, notes: Any) -> list[dict[str, Any]]:
    raw: Any = notes
    if notes is None:
        side = script.with_name(script.stem + ".notes.json")
        raw = _load_json(side) if side.is_file() else []
    elif isinstance(notes, (str, Path)):
        raw = _load_json(Path(notes))
    if isinstance(raw, Mapping):
        raw = raw.get("notes", [])
    if not isinstance(raw, Sequence) or isinstance(raw, (str, bytes)):
        return []
    out = []
    for n in raw:
        if not isinstance(n, Mapping):
            continue
        if n.get("closed") is True or str(n.get("status", "")).lower() == "closed":
            continue
        out.append(dict(n))
    return out


def _issue_line(items: list[Mapping[str, Any]]) -> str:
    shown = []
    for it in items[:MAX_WARNINGS]:
        code = str(it.get("code") or "issue")
        where = ""
        if isinstance(it.get("part"), str):
            where = f" on {it['part']}"
        elif isinstance(it.get("parts"), list) and it["parts"]:
            where = " on " + ", ".join(str(p) for p in it["parts"][:3])
        shown.append(code + where)
    more = f" (+{len(items) - MAX_WARNINGS} more)" if len(items) > MAX_WARNINGS else ""
    return "; ".join(shown) + more


def _summary(report: Mapping[str, Any]) -> list[str]:
    errors = list(report.get("errors") or [])
    warnings = list(report.get("warnings") or [])
    ok = bool(report.get("ok"))
    clean = bool(report.get("clean", ok and not errors and not warnings))
    state = "clean" if clean else ("ok, not clean" if ok else "failed")
    bits = [state]
    tris = report.get("triangles")
    if isinstance(tris, int):
        budget = report.get("budget")
        bits.append(f"{tris} triangles" + (f" of {budget}" if isinstance(budget, int) else ""))
    if report.get("style"):
        bits.append(f"style {report['style']}")
    if report.get("engine"):
        bits.append(f"engine {report['engine']}")
    lines = ["last build: " + ", ".join(bits)]
    if errors:
        lines.append("errors: " + _issue_line(errors))
    if warnings:
        lines.append("warnings: " + _issue_line(warnings))
    if report.get("checks_skipped"):
        lines.append("checks skipped (no sheet): " + ", ".join(str(c) for c in report["checks_skipped"]))
    return lines


def _note_line(note: Mapping[str, Any], located: Mapping[str, Mapping[str, Any]]) -> str:
    nid = str(note.get("id") or note.get("note_id") or "?")
    text = str(note.get("text") or "").strip().replace("\n", " ")
    where = []
    loc = located.get(nid) or {}
    for key in ("part", "script"):
        if loc.get(key):
            where.append(str(loc[key]))
    if loc.get("stale"):
        where.append("stale")
    tail = f" ({', '.join(where)})" if where else ""
    return f'- {nid}: "{text}"{tail}'


def handoff(
    asset: str | Path,
    *,
    request: str | None = None,
    purpose: str | None = None,
    style: str | None = None,
    notes: Any = None,
    report: Any = None,
    out_dir: str | Path | None = None,
    hosted: bool = False,
) -> str:
    """The handoff block for the asset script `asset` (a path)."""
    script = Path(asset)
    if not script.is_file():
        raise FileNotFoundError(f"script file not found: {script}")
    text = script.read_text(encoding="utf-8")
    intent = script_intent(text)
    request = request or intent.get("request")
    purpose = (purpose or intent.get("purpose") or "").strip().lower() or None
    rep, rep_path = _find_report(script, report, out_dir)
    style = (style or intent.get("style") or (rep or {}).get("style") or "").strip().lower() or None
    if purpose is not None and purpose not in _packs.ALL_PURPOSE_IDS:
        purpose = None
    if style is not None and style not in _packs.STYLE_IDS:
        style = None
    open_notes = _load_notes(script, notes)
    name = str((rep or {}).get("asset") or script.stem)

    lines = [f"meshwright handoff: {name}"]
    lines.append("request: " + (request or "(not recorded: ask the user what the asset is for)"))
    if purpose:
        call = f'guide(pack="{purpose}"' + (f', style="{style}")' if style else ")")
        lines.append(f"purpose: {purpose} | style: {style or '(not chosen)'} | pack: {call}")
    else:
        lines.append(
            f"purpose: (not chosen: one of {', '.join(_packs.PURPOSE_IDS)}) | style: {style or '(not chosen)'}"
        )
    if hosted:
        lines.append(f"script: {script.name}")
        lines.append("```python")
        lines.append(text.rstrip("\n"))
        lines.append("```")
    else:
        lines.append(f"script: {script}")
    stale = False
    if rep is None:
        lines.append("last build: none yet")
    else:
        lines.extend(_summary(rep))
        if rep_path is not None and not hosted:
            lines.append(f"report: {rep_path}")
            stale = script.stat().st_mtime > rep_path.stat().st_mtime
            if stale:
                lines.append("the script changed after this report")
    located = {
        str(loc.get("id")): loc for loc in ((rep or {}).get("located") or []) if isinstance(loc, Mapping)
    }
    if open_notes:
        lines.append(f"open notes ({len(open_notes)}):")
        lines.extend(_note_line(n, located) for n in open_notes)
    else:
        lines.append("open notes: none")
    lines.append("next: " + _next(script, rep, stale, open_notes, purpose, style, hosted))
    lines.append(
        "Start here alone: read the pack, then the script, then do the next step; build, look at the "
        "sheet, fix the first problem, build again."
    )
    return "\n".join(lines) + "\n"


def _next(
    script: Path,
    rep: Mapping[str, Any] | None,
    stale: bool,
    open_notes: list[dict[str, Any]],
    purpose: str | None,
    style: str | None,
    hosted: bool,
) -> str:
    ask = ""
    if not purpose or not style:
        ask = "ask the user the purpose and the style, then "
    target = script.name if hosted else str(script)
    if rep is None or stale:
        return ask + f'build it: build("{target}")'
    if rep.get("errors"):
        first = rep["errors"][0]
        read = _steer.read_for(str(first.get("code") or ""))
        return ask + _steer.next_step(rep) + (f" (read: {read})" if read else "")
    if open_notes:
        nid = str(open_notes[0].get("id") or open_notes[0].get("note_id") or "?")
        return ask + (
            f"act on note {nid}: change the part at its script line and keep the part's name, then build "
            "with the notes as marks= to check it, and close the note"
        )
    if rep.get("warnings"):
        first = rep["warnings"][0]
        read = _steer.read_for(str(first.get("code") or ""))
        return ask + _steer.next_step(rep) + (f" (read: {read})" if read else "")
    step = _steer.next_step(rep)
    if step == _steer.CLEAN_NEXT:
        step += "; if it matches, ask a critic (a fresh subagent given only the request and the sheet)"
    return ask + step
