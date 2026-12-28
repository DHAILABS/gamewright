"""Slice 11b: `Part.fill`, the transparent-sorting hint in the glTF and its Godot importer."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_BIN = shutil.which("godot")
GODOT_TRANSPARENCY = REPO_ROOT / "tools" / "godot_transparency_check.gd"

FONT_PROFILE = [
    (0.034, 0.000), (0.046, 0.006), (0.057, 0.017), (0.063, 0.033), (0.064, 0.052),
    (0.058, 0.074), (0.045, 0.090), (0.031, 0.101), (0.025, 0.107), (0.023, 0.115),
]

SCRIPT = """
import meshwright as mw

def build(seed=0):
    font = mw.lathe({profile!r}, sides=28, wall=0.004,
                    material=mw.material("glass", tint="#e8f2ee"), name="font").smooth().place("bottom", at=(0, 0.02, 0))
    oil = font.fill(level=0.66, material=mw.material("liquid", tint="#c88a2c", clarity=0.85),
                    meniscus=True, name="oil")
    stand = mw.box(0.2, 0.02, 0.2, material=mw.material("oak"), name="stand").place("bottom", at=mw.ORIGIN)
    return mw.asset("oil_font", stand, font, oil, style="realistic")
"""


def _glb_json(path: Path) -> dict:
    data = path.read_bytes()
    jlen = struct.unpack_from("<I", data, 12)[0]
    return json.loads(data[20 : 20 + jlen])


def _font() -> mw.Part:
    return mw.lathe(FONT_PROFILE, sides=28, wall=0.004, material=mw.material("glass"), name="font").place(
        "bottom", at=mw.ORIGIN
    )


def test_fill_follows_the_inside_to_the_level() -> None:
    font = _font()
    oil = font.fill(level=0.5, material=mw.material("liquid", tint="#c88a2c", clarity=0.85), name="oil")
    assert isinstance(oil, mw.Part)
    assert oil.name == "oil"
    lo, hi = oil.bounds
    # Floor 4 mm up (the wall), resting 0.3 mm above it; level half way up the 111 mm inside.
    assert lo[1] == pytest.approx(0.0043, abs=1e-6)
    assert hi[1] == pytest.approx(0.004 + 0.5 * 0.111, abs=1e-6)
    # Inside the vessel's inner wall (outer radius 64 mm, wall 4 mm).
    assert max(hi[0], -lo[0], hi[2], -lo[2]) < 0.0605
    water = font.fill(height=0.03, color="#cfe6f0")
    assert water.name == "font_fill"
    assert water.bounds[1][1] == pytest.approx(0.004 + 0.03, abs=1e-6)
    men = font.fill(level=0.5, meniscus=True, color="#c88a2c")
    assert men.bounds[1][1] > hi[1] + 0.0004


def test_fill_errors_name_the_problem() -> None:
    font = _font()
    with pytest.raises(ValueError, match="not both"):
        font.fill(level=0.5, height=0.02, color="#c88a2c")
    with pytest.raises(ValueError, match="level="):
        font.fill(color="#c88a2c")
    # Since slice 34 a shape may be made without a colour (another call may give it one), and
    # `mw.asset` refuses a part still without one, naming the part and asking for color= or material=.
    bare = font.fill(level=0.5)
    with pytest.raises(ValueError, match="neither color= nor material="):
        mw.asset("bare_fill", font, bare)
    with pytest.raises(ValueError, match="above the inside"):
        font.fill(height=0.5, color="#c88a2c")
    with pytest.raises(ValueError, match="no inside"):
        mw.box(0.1, 0.1, 0.1, color="#888888", name="solid").fill(level=0.5, color="#c88a2c")


def test_nested_transparent_part_carries_a_sorting_offset(tmp_path: Path) -> None:
    script = tmp_path / "oil_font.py"
    script.write_text(SCRIPT.format(profile=FONT_PROFILE))
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True, rep["errors"]
    assert rep["warnings"] == []
    g = _glb_json(Path(rep["files"]["glb"]))
    offsets = {}
    for node in g["nodes"]:
        extra = node.get("extras", {}).get("meshwright", {})
        if "sorting_offset" in extra:
            offsets[node.get("name")] = extra["sorting_offset"]
    # Only the liquid inside the glass is pushed back; the glass and the stand carry nothing.
    assert list(offsets) == ["oil"], offsets
    assert offsets["oil"] < 0.0


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_applies_the_sorting_offset(tmp_path: Path) -> None:
    script = tmp_path / "oil_font.py"
    script.write_text(SCRIPT.format(profile=FONT_PROFILE))
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    glb = Path(rep["files"]["glb"])
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_TRANSPARENCY), "--", str(glb)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    line = next(ln for ln in reversed(proc.stdout.splitlines()) if ln.strip().startswith("{"))
    nodes = {n["name"]: n for n in json.loads(line)["nodes"]}
    assert nodes["oil"]["class"] == "MeshInstance3D"
    assert nodes["oil"]["sorting_offset"] < 0.0
    assert nodes["font"]["sorting_offset"] == 0.0
    # Glass and liquid import as alpha-blended surfaces.
    assert all(t != 0 for t in nodes["oil"]["transparency"])
    assert all(t != 0 for t in nodes["font"]["transparency"])


# ---------------------------------------------------------------------------
# Round 2: curved roofs and contact lines
# ---------------------------------------------------------------------------

ROOF_SCRIPT = """
import meshwright as mw

def build(seed=0):
    post = mw.box(0.3, 0.4, 0.3, color="#8a5a3a", name="post").place("bottom", at=mw.ORIGIN)
    roof = mw.curved_roof(0.6, 0.25, sides={sides}, color="#3c5a78", name="roof").place("bottom", at=post.at("top"))
    ball = mw.cylinder(0.02, 0.05, color="#d8a840", name="finial").place("bottom", at=roof.at("top"))
    return mw.asset("pagoda_cap", post, roof, ball, style="{style}")
"""


def test_curved_roof_shape_and_errors() -> None:
    roof = mw.curved_roof(0.6, 0.25, color="#3c5a78")
    assert isinstance(roof, mw.Part)
    assert roof.name == "curved_roof"
    lo, hi = roof.bounds
    assert hi[1] - lo[1] == pytest.approx(0.25, abs=1e-6)
    assert lo[1] == pytest.approx(0.0, abs=1e-9)
    # The corner tips reach a little past the eaves.
    assert hi[0] - lo[0] > 0.6
    top = roof.at("top")
    assert top[1] == pytest.approx(0.25, abs=1e-6)
    assert abs(top[0]) < 1e-9 and abs(top[2]) < 1e-9
    deep = mw.curved_roof(0.6, 0.25, depth=0.9, color="#3c5a78")
    dlo, dhi = deep.bounds
    assert dhi[2] - dlo[2] > dhi[0] - dlo[0]
    with pytest.raises(ValueError, match="sides"):
        mw.curved_roof(0.6, 0.25, sides=2, color="#3c5a78")
    with pytest.raises(ValueError, match="depth"):
        mw.curved_roof(0.6, 0.25, sides=6, depth=0.9, color="#3c5a78")
    with pytest.raises(ValueError, match="upturn"):
        mw.curved_roof(0.6, 0.25, upturn=0.5, color="#3c5a78")


@pytest.mark.parametrize("style", ["flat", "toon", "realistic", "painted"])
@pytest.mark.parametrize("sides", [4, 6])
def test_curved_roof_builds_clean_in_every_style(tmp_path: Path, style: str, sides: int) -> None:
    script = tmp_path / "pagoda_cap.py"
    script.write_text(ROOF_SCRIPT.format(sides=sides, style=style))
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True, rep["errors"]
    assert rep["warnings"] == [], rep["warnings"]


JOINT_SCRIPT = """
import meshwright as mw

def build(seed=0):
    step = mw.box(0.44, 0.11, 0.44, color="#a09a8c", name="step").place("bottom", at=mw.ORIGIN)
    pillar = mw.box(0.27, 0.5, 0.27, color="#b8b2a4", name="pillar").place("bottom", at=step.at("top"))
    return mw.asset("joint", step, pillar, style="toon"{budget})
"""


def test_toon_contact_lines_and_the_budget(tmp_path: Path) -> None:
    free = tmp_path / "free" / "joint.py"
    free.parent.mkdir()
    free.write_text(JOINT_SCRIPT.format(budget=""))
    rep, _ = run_build(free, seed=0, out_dir=tmp_path / "free_out", render="none")
    assert rep["ok"] is True, rep["errors"]
    assert "contact_lines_left_out" not in rep["toon"]
    with_lines = rep["toon"]["outline_triangles"]
    total = rep["triangles"]
    # A budget one short of the lines: they are left out and the report says how many they took.
    tight = tmp_path / "tight" / "joint.py"
    tight.parent.mkdir()
    tight.write_text(JOINT_SCRIPT.format(budget=f", budget={total - 1}"))
    rep2, _ = run_build(tight, seed=0, out_dir=tmp_path / "tight_out", render="none")
    assert rep2["ok"] is True, rep2["errors"]
    left_out = rep2["toon"]["contact_lines_left_out"]
    assert left_out > 0
    assert rep2["toon"]["outline_triangles"] == with_lines - left_out
    assert rep2["triangles"] == total - left_out
