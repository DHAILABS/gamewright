"""Slice 38b: what the worker adds to a build's check before writing report.json.

- `over_budget` names a budget that would pass (`budget_that_passes`, and the message says it).
- Advice warnings on parts from a library entry are folded (`meshwright._nest`).

Both are additions: keys and message text only, never a changed code or class.
"""

from __future__ import annotations

import math
from typing import Any

from meshwright._nest import drop_nested_off_palette, fold_library_warnings


def budget_that_passes(triangles: int) -> int:
    """The triangles used plus a tenth, rounded up to a hundred."""
    return max(triangles + 1, int(math.ceil(triangles * 1.1 / 100.0)) * 100)


def explain_budget(check: dict[str, Any]) -> dict[str, Any]:
    for e in check.get("errors") or []:
        if not isinstance(e, dict) or e.get("code") != "over_budget" or "budget_that_passes" in e:
            continue
        tris = e.get("triangles")
        if not isinstance(tris, int):
            continue
        passes = budget_that_passes(tris)
        arg = "far_budget" if str(e.get("message", "")).startswith("Far asset") else "budget"
        e["budget_that_passes"] = passes
        e["message"] = (
            f"{e.get('message', '').rstrip()} {arg}={passes} would pass, if the request allows that many; "
            "else use fewer segments or sides, or mw.merge."
        )
    return check


def note_toon_fur(check: dict[str, Any]) -> dict[str, Any]:
    """Slice 39c: toon and flat draw fur cards as a few large outlined tufts, which on a furry animal
    read as scales or pebbles (an alpha tester's fox). Say so in `notes`, and where fur reads as fur.
    A note, not a warning: it leaves `clean` alone, since toon has no better fur to offer."""
    furs = [
        c.get("part")
        for c in check.get("cards") or []
        if isinstance(c, dict) and c.get("kind") == "fur" and c.get("drawn_as") == "tufts"
    ]
    if furs:
        check.setdefault("notes", []).append(
            {
                "code": "toon_fur",
                "message": (
                    f"Fur on {', '.join(map(str, furs))} is drawn as a few large outlined tufts in this style, "
                    "which on a furry animal reads as scales or pebbles. For fur that reads as fur use "
                    "style=\"painted\" (or \"realistic\"); in toon, keep fur cards for a mane, ruff or tail "
                    "tip and give the body a fur-coloured material."
                ),
                "parts": furs,
            }
        )
    return check


def explain_triangles(report: dict[str, Any]) -> dict[str, Any]:
    """Slice 39c (round 2): say what `triangles` counts. In toon it adds the outline shells, which
    `budget=` does not judge (`outline_budget=` does), so 7,240 against `budget=6000` came back clean
    and an alpha tester read it as a budget not enforced. Additions only: `body_triangles`, `triangles_note`."""
    outl = report.get("outline_triangles")
    tri = report.get("triangles")
    if not isinstance(outl, int) or not isinstance(tri, int) or outl <= 0:
        return report
    body = max(tri - outl, 0)
    report["body_triangles"] = body
    budget = report.get("budget")
    judged = f"`budget={budget}` judges the body" if budget else "`budget=` judges the body"
    report["triangles_note"] = (
        f"triangles {tri} = body {body} + outline shells {outl}; {judged} and `outline_budget=` "
        "(default: the budget) the outlines."
    )
    return report


def finish_check(check: dict[str, Any]) -> dict[str, Any]:
    """The check as report.json carries it."""
    # Slice 39c: a placed asset's own colours are not judged by the outer palette.
    return note_toon_fur(fold_library_warnings(drop_nested_off_palette(explain_budget(check))))
