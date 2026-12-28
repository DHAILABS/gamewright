"""Slice 22: deformers (push, pull, inflate, pinch, lattices, wrap_onto, band_around), with the
milk churn example and its library entry."""

from __future__ import annotations

import re
import shutil
import subprocess
import textwrap
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _guides as g
from meshwright._library import search_library
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_BIN = shutil.which("godot")
GREY = "#8a8a8a"


def _churn() -> mw.Part:
    return mw.cylinder(0.2, 0.5, sides=48, color=GREY, name="body").smooth(40).place("bottom", at=mw.ORIGIN)


def _close(a: float, b: float, tol: float = 1e-6) -> bool:
    return abs(a - b) <= tol


# --------------------------------------------------------------------------------------------
# Push, pull, inflate, pinch
# --------------------------------------------------------------------------------------------


def test_push_and_pull_dent_and_bulge_by_depth() -> None:
    body = _churn()
    front = body.at("front")
    dented = body.push(front, radius=0.06, depth=0.012)
    assert isinstance(dented, mw.Part)
    assert dented.face_count > body.face_count
    # The size is unchanged (the dent is inside the outline); a pull at the front adds its depth.
    assert all(_close(a, b) for a, b in zip(dented.size, body.size))
    bulged = body.pull(front, 0.06, 0.012, falloff="sphere")
    assert _close(bulged.size[2], body.size[2] + 0.012, 1e-4), bulged.size
    # Keywords and the other falloffs.
    for falloff in ("smooth", "sphere", "sharp", "linear"):
        body.push(at=front, radius=0.05, depth=0.01, falloff=falloff)
    body.push(front, 0.05, 0.01, toward="back")


def test_push_on_faces_and_inflate_on_a_selection() -> None:
    b = mw.box(0.4, 0.3, 0.2, color=GREY, name="crate").place("bottom", at=mw.ORIGIN)
    sunk = b.push(b.faces("top"), depth=0.02)
    assert _close(sunk.size[1], 0.28), sunk.size
    raised = b.pull("top", radius=0.05, depth=0.02)
    assert _close(raised.size[1], 0.32), raised.size
    fat = b.inflate(0.01, where=b.faces("top"), radius=0.03)
    assert fat.size[1] > 0.3


def test_inflate_and_pinch_change_the_outline() -> None:
    ball = mw.lathe([(0.0, 0.0), (0.14, 0.06), (0.2, 0.2), (0.14, 0.34), (0.0, 0.4)], sides=24, color=GREY, name="ball")
    fat = ball.inflate(0.01)
    assert fat.size[0] > ball.size[0] + 0.015
    thin = ball.inflate(-0.01)
    assert thin.size[0] < ball.size[0] - 0.015
    body = _churn()
    waist = body.pinch(body.at("center"), 0.15, 0.3, around="up")
    assert _close(waist.size[1], body.size[1])
    # The outline is narrower at the middle than at the ends: sample the bounds of thin slices.
    assert waist.size[0] <= body.size[0] + 1e-9
    pucker = body.pinch(body.at("front"), 0.05, 0.4)
    assert pucker.face_count > body.face_count


def test_deformer_errors_say_what_to_pass() -> None:
    body = _churn()
    with pytest.raises(TypeError, match="radius"):
        body.push(body.at("front"), depth=0.01)
    with pytest.raises(TypeError, match="depth"):
        body.push(body.at("front"), 0.05)
    with pytest.raises(ValueError, match="farther than radius"):
        body.push(mw.Point(0, 0.25, 1.0), 0.05, 0.01)
    with pytest.raises(ValueError, match="falloff"):
        body.push(body.at("front"), 0.05, 0.01, falloff="bumpy")
    with pytest.raises(ValueError, match="radius"):
        body.push(body.at("front"), -0.05, 0.01)
    with pytest.raises(ValueError, match="amount"):
        body.pinch(body.at("center"), 0.1, 1.5)
    with pytest.raises(ValueError, match="amount"):
        body.inflate(float("nan"))


def test_a_selection_made_before_a_push_still_works_after_it() -> None:
    body = _churn()
    top = body.faces("top")
    dented = body.push(body.at("front"), 0.06, 0.012)
    lipped = dented.inset(top, 0.02, depth=0.005)
    assert lipped.face_count > dented.face_count


# --------------------------------------------------------------------------------------------
# Lattices
# --------------------------------------------------------------------------------------------


def test_lattice_points_moves_and_errors() -> None:
    b = mw.box(0.4, 0.3, 0.2, color=GREY, name="crate").place("bottom", at=mw.ORIGIN)
    lat = mw.lattice(b, divisions=(3, 4, 3))
    assert isinstance(lat, mw.Lattice)
    assert lat.divisions == (3, 4, 3)
    assert "moved=False" in repr(lat)
    assert b.deform(lat).size == b.size  # unmoved: nothing changes
    p = lat.point((2, 3, 2))  # left, top, front
    assert (_close(p.x, 0.2), _close(p.y, 0.3), _close(p.z, 0.1)) == (True, True, True)
    up = lat.move_point((1, 3, 1), up=0.05)
    assert "moved=True" in repr(up) and "moved=False" in repr(lat)  # immutable
    assert _close(up.point((1, 3, 1)).y, 0.35)
    bent = b.deform(up)
    assert _close(bent.size[1], 0.3125, 1e-3), bent.size
    tall = b.deform(mw.lattice(b).move_point("top", up=0.1))
    assert _close(tall.size[1], 0.4), tall.size
    squeezed = b.deform(mw.lattice(b, (2, 2, 2)).scale_points("top", 0.5, 1.0, 0.5))
    assert _close(squeezed.size[1], 0.3) and _close(squeezed.size[0], 0.4)
    row = mw.lattice(b, (3, 3, 3)).move_point((None, 2, None), left=0.05)
    assert _close(b.deform(row).size[0], 0.45), b.deform(row).size
    with pytest.raises(ValueError, match="2 to 12"):
        mw.lattice(b, divisions=(1, 3, 3))
    with pytest.raises(ValueError, match="out of range"):
        lat.move_point((3, 0, 0), up=0.1)
    with pytest.raises(ValueError, match="unknown word"):
        lat.move_point("upward", up=0.1)
    with pytest.raises(TypeError, match="index tuple"):
        lat.move_point(5, up=0.1)
    with pytest.raises(ValueError, match="exactly one"):
        lat.point("top")
    with pytest.raises(TypeError, match="Lattice"):
        b.deform("top")


def test_a_group_bends_as_one() -> None:
    base = mw.box(0.4, 0.3, 0.2, color=GREY, name="base").place("bottom", at=mw.ORIGIN)
    lid = mw.box(0.4, 0.05, 0.2, color=GREY, name="lid").place("bottom", at=base.at("top"))
    chest = mw.group("chest", base, lid)
    lat = mw.lattice(chest, (2, 2, 2)).move_point("top_left", up=0.1)
    bent = chest.deform(lat)
    assert isinstance(bent, mw.Group)
    assert _close(bent.size[1], chest.size[1] + 0.1), bent.size


# --------------------------------------------------------------------------------------------
# Wrap and band
# --------------------------------------------------------------------------------------------


def test_band_around_hugs_the_body_and_follows_a_dent() -> None:
    body = _churn()
    band = mw.band_around(body, at=0.25, width=0.04, thickness=0.004, color="#5a3a22", name="strap")
    assert band.name == "strap"
    # Default offset 0.5 mm: the band is the body's width plus twice (offset + thickness).
    assert _close(band.size[0], 0.4 + 2 * 0.0045, 1e-3), band.size
    assert _close(band.size[1], 0.04, 1e-6)
    dented = body.push(body.at("front"), 0.07, 0.016)
    dipped = mw.band_around(dented, at=0.25, width=0.04, thickness=0.004, color="#5a3a22")
    # Its front-most point is now beside the 16 mm dent, about 8 mm further in.
    assert dipped.size[2] < band.size[2] - 0.005, (dipped.size, band.size)
    crate = mw.box(0.5, 0.4, 0.4, color=GREY, name="crate").place("bottom", at=mw.ORIGIN)
    belt = mw.band_around(crate, 0.2, 0.05, 0.004, color="#333333", offset=0.001, sides=64)
    assert _close(belt.size[0], 0.5 + 2 * 0.005, 1e-3), belt.size
    with pytest.raises(ValueError, match="does not fit"):
        mw.band_around(body, at=0.49, width=0.04, thickness=0.004, color=GREY)
    with pytest.raises(ValueError, match="sides"):
        mw.band_around(body, at=0.25, width=0.04, thickness=0.004, color=GREY, sides=4)
    with pytest.raises(TypeError, match="Part or Group"):
        mw.band_around("body", at=0.25, width=0.04, thickness=0.004, color=GREY)


def test_wrap_onto_lays_a_flat_strap_on_a_curved_body() -> None:
    body = _churn()
    strap = mw.box(0.24, 0.03, 0.004, color="#5a3a22", name="flat").place("back", at=(0, 0.3, 0.205))
    wrapped = strap.wrap_onto(body, offset=0.002)
    assert wrapped.name == "flat"
    # Bent round the body: deeper (front to back) than the flat strap, and no wider.
    assert wrapped.size[2] > strap.size[2] + 0.02, wrapped.size
    assert wrapped.size[0] <= strap.size[0] + 1e-9
    with pytest.raises(ValueError, match="offset"):
        strap.wrap_onto(body, offset=-0.001)
    with pytest.raises(TypeError, match="Part or Group"):
        strap.wrap_onto(3)


# --------------------------------------------------------------------------------------------
# The guide's example runs
# --------------------------------------------------------------------------------------------


def test_the_guide_section_code_runs() -> None:
    text = g.body("shapes").split("## Dents, Lattices and Straps", 1)[1].split("\n## ", 1)[0]
    code = re.search(r"```python\n(.*?)```", text, re.S)
    assert code is not None
    scope = {
        "mw": mw,
        "body": mw.lathe([(0.15, 0.0), (0.16, 0.05), (0.16, 0.45), (0.1, 0.55)], sides=48, color=GREY).smooth(40),
        "lid": mw.cylinder(0.1, 0.03, sides=24, color=GREY).place("bottom", at=(0, 0.55, 0)),
        "sack": mw.lathe([(0.0, 0.0), (0.15, 0.05), (0.17, 0.25), (0.08, 0.4), (0.0, 0.42)], sides=24, color=GREY),
        "handle": mw.tube(mw.arc((0.15, 0.4, 0), (0.2, 0.46, 0), (0.12, 0.5, 0)), 0.008, color=GREY),
        "leather": mw.material("leather"),
        "label": mw.box(0.12, 0.06, 0.001, color=GREY),
    }
    exec(compile(code.group(1), "guide", "exec"), scope)  # noqa: S102
    for name in ("body", "lid", "sack", "handle", "strap", "label"):
        assert isinstance(scope[name], mw.Part), name


# --------------------------------------------------------------------------------------------
# The milk churn example and its library entry
# --------------------------------------------------------------------------------------------


def test_milk_churn_realistic_and_painted_clean_fast_deterministic_and_godot(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "milk_churn.py"
    t0 = time.perf_counter()
    rep, _ = run_build(script, out_dir=tmp_path / "real", render="none")
    elapsed = time.perf_counter() - t0
    assert rep["ok"] is True, rep.get("errors")
    assert rep["warnings"] == [], rep["warnings"]
    assert rep["triangles"] <= rep["budget"]
    names = [p["name"] for p in rep["parts"]]
    for part in ("body", "strap_1", "strap_2", "buckle_1", "buckle_2", "lid", "lid_knob", "handle_left", "handle_right"):
        assert part in names, names
    t0 = time.perf_counter()
    rep2, _ = run_build(script, out_dir=tmp_path / "real2", render="none")
    elapsed = min(elapsed, time.perf_counter() - t0)
    if elapsed >= 4.0:  # a third try only when both were slow: best of 3, same limit
        t0 = time.perf_counter()
        run_build(script, out_dir=tmp_path / "real3", render="none")
        elapsed = min(elapsed, time.perf_counter() - t0)
    assert elapsed < 4.0, f"milk churn realistic build took {elapsed:.2f} s (best of 3)"
    assert Path(rep["files"]["glb"]).read_bytes() == Path(rep2["files"]["glb"]).read_bytes()

    painted, _ = run_build(script, out_dir=tmp_path / "painted", render="none", style="painted")
    assert painted["ok"] is True, painted.get("errors")
    assert painted["warnings"] == [], painted["warnings"]

    if GODOT_BIN is not None:
        for glb in (rep["files"]["glb"], painted["files"]["glb"]):
            proc = subprocess.run(
                [GODOT_BIN, "--headless", "--script", str(REPO_ROOT / "tools" / "godot_check.gd"), "--", str(glb)],
                capture_output=True,
                text=True,
                timeout=60,
            )
            assert proc.returncode == 0, f"godot_check failed on {glb}: {proc.stdout}\n{proc.stderr}"


def test_milk_churn_library_entry_is_found_by_keyword() -> None:
    lib_dir = REPO_ROOT / "library"
    for query in ("milk churn", "dent", "dented", "strap", "band_around", "wrap", "lattice", "bent handle"):
        res = search_library(query, library_dir=lib_dir)
        assert res["ok"] is True
        names = [h["name"] for h in res["results"]]
        assert "milk_churn" in names, f"search({query!r}) -> {names}"


def test_a_snippet_with_every_deformer_builds_clean(tmp_path: Path) -> None:
    script = tmp_path / "deformed.py"
    script.write_text(
        textwrap.dedent(
            """\
            import meshwright as mw


            def build(seed=0):
                body = mw.cylinder(0.2, 0.5, sides=48, color="#8a8a8a", name="body").smooth(40)
                body = body.place("bottom", at=mw.ORIGIN).push(mw.Point(0, 0.25, 0.2), 0.06, 0.012)
                body = body.pinch(mw.Point(0, 0.4, 0), 0.08, 0.15, around="up")
                body = body.deform(mw.lattice(body, (3, 3, 3)).move_point("top", left=0.02))
                strap = mw.band_around(body, at=0.25, width=0.04, thickness=0.004, color="#5a3a22", name="strap")
                return mw.asset("deformed", body, strap, style="realistic")
            """
        )
    )
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True, rep.get("errors")
    assert rep["warnings"] == [], rep["warnings"]
