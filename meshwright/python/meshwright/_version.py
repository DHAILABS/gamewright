"""The engine's version: the text of its git tag without the leading `v`.

Bumped in the commit that is tagged (see docs/CHANGES.md). `pyproject.toml` carries the same
version in Python's normal form (leading zeros dropped); a test keeps the two in step.
"""

__version__ = "2026.12.15.1"


def stamp(report: dict) -> dict:
    """Add the engine's version to a report as its top-level "engine" field (and, slice 23b,
    `checks_skipped` when the view checks did not run)."""
    from meshwright._skipped import note_skipped_checks

    note_skipped_checks(report)
    report.setdefault("engine", __version__)
    return report
