"""Slice 27, round 2: every example and every library entry builds in every style and every
curated look (no `over_budget` or other error anywhere in the matrix)."""

from __future__ import annotations

import json
import os
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from meshwright._looks import load_catalogue
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent

STYLES = ("flat", "toon", "painted", "realistic")
CURATED_LOOKS = (
    "storybook",
    "gritty",
    "clean_toy",
    "ink_wash",
    "poster",
    "pastel_toon",
    "weathered_realistic",
    "moody_painted",
)


def _scripts() -> list[Path]:
    examples = sorted((REPO_ROOT / "examples").glob("*.py"))
    library = sorted((REPO_ROOT / "library").glob("*/asset.py"))
    return examples + library


def test_curated_looks_listed_here_are_the_catalogue() -> None:
    names = {e["name"] for e in load_catalogue()}
    assert set(CURATED_LOOKS) | set(STYLES) <= names


def test_every_example_and_library_entry_builds_in_every_style_and_look(tmp_path: Path) -> None:
    scripts = _scripts()
    assert len(scripts) >= 50
    jobs: list[tuple[Path, str, str, str | None, str | None]] = []
    for script in scripts:
        label = script.parent.name if script.name == "asset.py" else script.stem
        kind = "asset"
        if script.name == "asset.py":
            kind = json.loads((script.parent / "entry.json").read_text(encoding="utf-8")).get("kind", "asset")
        jobs.append((script, f"{label}/own", kind, None, None))
        for st in STYLES:
            jobs.append((script, f"{label}/style={st}", kind, st, None))
        for lk in CURATED_LOOKS:
            jobs.append((script, f"{label}/look={lk}", kind, None, lk))

    def run(job: tuple[Path, str, str, str | None, str | None]) -> str | None:
        script, label, kind, style, look = job
        out = tmp_path / label.replace("/", "__").replace("=", "_")
        rep, _ = run_build(
            script,
            seed=0,
            out_dir=out,
            render="none",
            entry_kind=kind,
            style=style,
            look=look,
            quality="draft",
            timeout=900,
        )
        if rep.get("ok") is True:
            return None
        codes = [e.get("code") for e in rep.get("errors", [])]
        return f"{label}: {codes}"

    workers = max(2, min(8, (os.cpu_count() or 2) // 2))
    with ThreadPoolExecutor(max_workers=workers) as pool:
        failures = [f for f in pool.map(run, jobs) if f]
    assert not failures, f"{len(failures)} of {len(jobs)} builds failed:\n" + "\n".join(failures)
