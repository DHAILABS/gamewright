"""Slice 23b: name the checks that did not run, so `clean` is never read as proof they passed.

`hidden_parts` and `glow_unlit` need the geometry views' part-ID pass, and toon's `outline_gap` and
`toon_banding` need the toon views. With `render="none"` (or a render without those views) the
engine skips them; every part's `visible` is then `None`. The report then gets
`checks_skipped: [...]` (an addition to report.json); `clean` keeps its meaning (no errors or
warnings among the checks that ran).
"""

from __future__ import annotations

from typing import Any

VIEW_CHECKS = ("hidden_parts", "glow_unlit")
TOON_VIEW_CHECKS = ("outline_gap", "toon_banding")


def skipped_checks(report: dict[str, Any]) -> list[str]:
    """The view checks that did not run for this report (empty when they ran)."""
    parts = report.get("parts")
    if not isinstance(parts, list) or not parts:
        return []
    if any(isinstance(p, dict) and p.get("visible") is not None for p in parts):
        return []
    out = list(VIEW_CHECKS)
    if report.get("style") == "toon":
        out.extend(TOON_VIEW_CHECKS)
    return out


def note_skipped_checks(report: dict[str, Any]) -> dict[str, Any]:
    """Add `checks_skipped` to a build report when view checks did not run."""
    if "checks_skipped" not in report:
        skipped = skipped_checks(report)
        if skipped:
            report["checks_skipped"] = skipped
    return report
