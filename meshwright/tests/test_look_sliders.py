"""Slice 27, round 3: sliders without a jump (`pipeline="dials"`).

A look built with `pipeline="dials"` stays on the dial pipeline at every dial position, exact preset
values included, so a slider drawn through a preset's value changes the render smoothly. Without it
(the default, `"auto"`), exact preset values build with the old style pipelines, byte for byte as
`style=`, and the render jumps there (the design notes).
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._core import _render_look_rgb
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build
from test_looks import _decode_png_rgb, _load_loot_chest, _mean_abs_diff

REPO_ROOT = Path(__file__).resolve().parent.parent
PRESETS = ("flat", "toon", "painted", "realistic")

# A step of a nine-step sweep may be at most this many times the larger of its two neighbours
# (plus a floor for dials that barely change the picture at all).
STEP_MULTIPLE = 3.0
STEP_FLOOR = 0.0015
# Each sweep spans this share of the dial's range, with the preset's value on one of the steps.
SWEEP_SPAN = 0.2


def _sweep_values(lo: float, hi: float, p: float) -> list[float]:
    """Nine values a span of 0.2 of the range wide, inside the range, one of them exactly `p`."""
    step = SWEEP_SPAN * (hi - lo) / 8.0
    k = 4  # the preset's value is the middle step unless the range's end is nearer
    if p - k * step < lo - 1e-12:
        k = max(0, int((p - lo) / step + 1e-9))
    if p + (8 - k) * step > hi + 1e-12:
        k = 8 - max(0, int((hi - p) / step + 1e-9))
    start = p - k * step
    vals = [start + step * i for i in range(9)]
    vals[k] = p
    return [min(hi, max(lo, v)) for v in vals]


def _crosses_switch(a: float, b: float, sw: float | None) -> bool:
    return sw is not None and min(a, b) <= sw <= max(a, b) and a != b


def test_pipeline_dials_is_accepted_reported_and_kept() -> None:
    lk = mw.look("painted", pipeline="dials")
    assert lk.pipeline == "dials"
    assert mw.look("painted").pipeline == "auto"
    assert json.loads(lk.to_json())["pipeline"] == "dials"
    assert "pipeline" not in json.loads(mw.look("painted").to_json())
    # Turning a dials look keeps it on the dial pipeline; so does a mix with one.
    assert mw.look(lk, outline=0.2).pipeline == "dials"
    assert mw.look.mix(lk, "toon", 0.5).pipeline == "dials"
    assert mw.look({"preset": "toon", "pipeline": "dials"}).pipeline == "dials"
    assert mw.look("storybook", pipeline="dials").pipeline == "dials"
    assert mw.look(lk, pipeline="auto").pipeline == "auto"
    # The dials are the preset's own.
    plain = mw.look("painted")
    for spec in mw.look.dials():
        assert getattr(lk, spec["name"]) == getattr(plain, spec["name"])
    with pytest.raises(ValueError, match="pipeline"):
        mw.look("painted", pipeline="legacy")


@pytest.mark.parametrize("preset", PRESETS)
def test_a_slider_through_a_presets_value_never_jumps(preset: str) -> None:
    """For each preset and each dial, a sweep of nine steps through the preset's value on the
    loot chest (`pipeline="dials"`) has no step larger than STEP_MULTIPLE times the larger of its
    neighbours (plus STEP_FLOOR). A step across a declared switch point is not held to it."""
    chest = _load_loot_chest()
    base = mw.look(preset, pipeline="dials")
    problems: list[str] = []
    for spec in mw.look.dials():
        name = spec["name"]
        lo, hi, sw = float(spec["min"]), float(spec["max"]), spec.get("switch_point")
        p = float(getattr(base, name))
        vals = _sweep_values(lo, hi, p)
        assert p in vals
        imgs = [
            _render_look_rgb(
                chest,
                mw.look(base, **{name: v}).to_json(),
                size=160,
                quality="draft",
            )
            for v in vals
        ]
        problems += _step_problems(f"{preset}/{name}", vals, imgs, sw)
    assert not problems, "\n".join(problems)


def _step_problems(label: str, vals: list[float], imgs: list[bytes], sw: float | None) -> list[str]:
    """Steps of a nine-step sweep larger than STEP_MULTIPLE times the larger of their neighbours
    (plus STEP_FLOOR); a step across the declared switch point `sw` is not held to it."""
    steps = [_mean_abs_diff(imgs[i], imgs[i + 1]) for i in range(len(imgs) - 1)]
    out: list[str] = []
    for i, s in enumerate(steps):
        if _crosses_switch(vals[i], vals[i + 1], sw):
            continue
        nbrs = [
            steps[j]
            for j in (i - 1, i + 1)
            if 0 <= j < len(steps) and not _crosses_switch(vals[j], vals[j + 1], sw)
        ]
        if not nbrs:
            continue
        if s > STEP_MULTIPLE * max(nbrs) + STEP_FLOOR:
            out.append(
                f"{label}: step {vals[i]:.4g}->{vals[i + 1]:.4g} is {s:.5f}, "
                f"neighbours {[round(x, 5) for x in nbrs]}"
            )
    return out


@pytest.mark.parametrize("preset", PRESETS)
def test_a_broad_slider_from_a_preset_never_jumps(preset: str) -> None:
    """Broad dials meet the presets at their ends: `age` 0 gives every preset's own fine values,
    `realism` 1 the realistic preset's. From each preset (`pipeline="dials"`), a nine-step sweep
    of each broad dial over the first and the last SWEEP_SPAN of its range keeps the step rule."""
    chest = _load_loot_chest()
    base = mw.look(preset, pipeline="dials")
    problems: list[str] = []
    for spec in mw.look.broad_dials():
        name = spec["name"]
        lo, hi = float(spec["min"]), float(spec["max"])
        for end in (lo, hi):
            vals = _sweep_values(lo, hi, end)
            imgs = [
                _render_look_rgb(chest, mw.look(base, **{name: v}).to_json(), size=160, quality="draft")
                for v in vals
            ]
            problems += _step_problems(f"{preset}/{name}@{end:g}", vals, imgs, None)
    assert not problems, "\n".join(problems)


# Real builds (`run_build`, the worker's path) through a preset's value: each preset's most
# telling dial, and the two broad-dial ends that reproduce a preset exactly. Without
# `pipeline="dials"` each of these sweeps jumps at the preset's value (painted strokes 0.198 mean
# absolute difference against neighbours of 0.0004; NOTES, "Round 3 and 4").
BUILT_SWEEPS = [
    ("flat", "detail", 0.0),
    ("toon", "outline", 0.5),
    ("painted", "strokes", 0.5),
    ("realistic", "gloss", 0.0),
    ("painted", "age", 0.0),
    ("realistic", "realism", 1.0),
]


@pytest.mark.parametrize("preset,dial,at", BUILT_SWEEPS)
def test_a_built_slider_through_a_presets_value_never_jumps(
    preset: str, dial: str, at: float, tmp_path: Path
) -> None:
    specs = {d["name"]: d for d in [*mw.look.dials(), *mw.look.broad_dials()]}
    spec = specs[dial]
    base = mw.look(preset, pipeline="dials")
    vals = _sweep_values(float(spec["min"]), float(spec["max"]), at)
    assert at in vals
    imgs = []
    for i, v in enumerate(vals):
        rep, img = _view(tmp_path, mw.look(base, **{dial: v}), f"s{i}")
        assert rep["look"].get("pipeline") == "dials"
        imgs.append(img)
    problems = _step_problems(f"{preset}/{dial}", vals, imgs, spec.get("switch_point"))
    assert not problems, "\n".join(problems)


def _view(tmp: Path, look: object, tag: str) -> tuple[dict, bytes]:
    rep, _ = run_build(
        REPO_ROOT / "examples" / "loot_chest.py",
        seed=0,
        out_dir=tmp / tag,
        render="view",
        look=look,
        quality="draft",
    )
    assert rep["ok"], rep.get("errors")
    return rep, _decode_png_rgb(Path(rep["files"]["png"]))[2]


@pytest.mark.parametrize("preset", PRESETS)
def test_a_built_slider_at_a_presets_exact_value_stays_on_the_dial_pipeline(
    preset: str, tmp_path: Path
) -> None:
    """Real builds: at the preset's exact dials with `pipeline="dials"` the view is the dial
    pipeline's (next to a 1e-6 nudge, not a jump away), and the report says so; without it the
    build is the old pipeline's, byte for byte as `style=`."""
    rep_d, img_d = _view(tmp_path, mw.look(preset, pipeline="dials"), "dials")
    assert rep_d["look"].get("pipeline") == "dials"
    _, img_n = _view(tmp_path, mw.look(preset, variation=1e-6, pipeline="dials"), "nudged")
    assert _mean_abs_diff(img_d, img_n) < 0.002
    rep_a, img_a = _view(tmp_path, mw.look(preset), "auto")
    assert "pipeline" not in rep_a["look"]
    rep_s, _ = run_build(
        REPO_ROOT / "examples" / "loot_chest.py", seed=0, out_dir=tmp_path / "style",
        render="view", style=preset, quality="draft",
    )
    assert Path(rep_a["files"]["glb"]).read_bytes() == Path(rep_s["files"]["glb"]).read_bytes()


def test_pipeline_dials_through_the_worker_and_the_mcp_build_tool(tmp_path: Path) -> None:
    look_json = json.dumps({"preset": "toon", "pipeline": "dials", "outline": 0.5})
    out = tmp_path / "worker"
    proc = subprocess.run(
        [
            sys.executable, "-m", "meshwright._worker",
            "--script", str(REPO_ROOT / "examples" / "barrel.py"),
            "--out", str(out), "--render", "view", "--quality", "draft",
            "--look", look_json,
        ],
        capture_output=True, text=True, timeout=600,
    )
    rep = json.loads((out / "report.json").read_text())
    assert rep["ok"], (proc.stderr, rep.get("errors"))
    assert rep["look"]["pipeline"] == "dials"

    contents = mcp_build(
        script=str(REPO_ROOT / "examples" / "barrel.py"),
        out_dir=str(tmp_path / "mcp"),
        render="view",
        quality="draft",
        look={"preset": "painted", "pipeline": "dials"},
    )
    rep_m = json.loads((tmp_path / "mcp" / "report.json").read_text())
    assert rep_m["ok"], contents[0]
    assert rep_m["look"]["pipeline"] == "dials"
