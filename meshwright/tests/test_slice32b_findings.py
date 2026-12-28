"""Slice 32b: findings from materials (the web session's trophy stand, espresso machine and
alchemist's still, its film set pieces, and the materials zoo): the normal-map convention and the
reliefs, separate things on the ground, stripes on every face, finding the new materials, and the
carousel's materials."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
import sys
import zlib
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_toon import _decode_png_rgb  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parent.parent
FROZEN = REPO_ROOT / "tests" / "assets" / "web_frozen"
TROPHY = FROZEN / "trophy_stand.py"
ESPRESSO = FROZEN / "espresso_machine.py"
STILL = FROZEN / "alchemists_still.py"
GODOT_BIN = shutil.which("godot")


def _write(tmp_path: Path, name: str, body: str) -> Path:
    p = tmp_path / f"{name}.py"
    p.write_text("import meshwright as mw\n\n\n" + body, encoding="utf-8")
    return p


def _codes(report: dict) -> list[str]:
    return [w["code"] for w in report["warnings"]]


def _glb(path: Path) -> tuple[dict, bytes]:
    data = path.read_bytes()
    jl = struct.unpack_from("<I", data, 12)[0]
    j = json.loads(data[20:20 + jl])
    off = 20 + jl
    bl = struct.unpack_from("<I", data, off)[0]
    return j, data[off + 8: off + 8 + bl]


def _floats(j: dict, binb: bytes, acc: int) -> list[tuple[float, ...]]:
    a = j["accessors"][acc]
    bv = j["bufferViews"][a["bufferView"]]
    n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
    fmt = {5126: "f", 5125: "I", 5123: "H"}[a["componentType"]]
    size = struct.calcsize(fmt)
    start = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    vals = struct.unpack_from(f"<{a['count'] * n}{fmt}", binb, start)
    del size
    return [tuple(vals[i * n:(i + 1) * n]) for i in range(a["count"])]


# --- 1. Normal maps -------------------------------------------------------------------------------


def _bitangent_sides(glb_path: Path) -> tuple[int, int]:
    """Triangles whose bitangent cross(N, T) * w points toward -v (glTF's "+Y is up") and toward +v."""
    j, binb = _glb(glb_path)
    up = down = 0
    for mesh in j["meshes"]:
        for prim in mesh["primitives"]:
            at = prim["attributes"]
            if "TANGENT" not in at or "TEXCOORD_0" not in at:
                continue
            P = _floats(j, binb, at["POSITION"])
            N = _floats(j, binb, at["NORMAL"])
            T = _floats(j, binb, at["TANGENT"])
            UV = _floats(j, binb, at["TEXCOORD_0"])
            idx = [i[0] for i in _floats(j, binb, prim["indices"])]
            for k in range(0, len(idx), 3):
                a, b, c = idx[k:k + 3]
                e1 = [P[b][i] - P[a][i] for i in range(3)]
                e2 = [P[c][i] - P[a][i] for i in range(3)]
                d1 = [UV[b][i] - UV[a][i] for i in range(2)]
                d2 = [UV[c][i] - UV[a][i] for i in range(2)]
                det = d1[0] * d2[1] - d1[1] * d2[0]
                if abs(det) < 1e-14:
                    continue
                dpdv = [(e2[i] * d1[0] - e1[i] * d2[0]) / det for i in range(3)]
                n, t = N[a], T[a]
                cr = [n[1] * t[2] - n[2] * t[1], n[2] * t[0] - n[0] * t[2], n[0] * t[1] - n[1] * t[0]]
                s = sum(cr[i] * t[3] * dpdv[i] for i in range(3))
                if s < 0:
                    up += 1
                else:
                    down += 1
    return up, down


def test_trophy_glb_normal_maps_follow_the_gltf_convention(tmp_path: Path) -> None:
    report, _ = run_build(TROPHY, out_dir=tmp_path / "t", render="none", timeout=300)
    glb = Path(report["files"]["glb"])
    j, _ = _glb(glb)
    scales = {m["normalTexture"].get("scale", 1.0) for m in j["materials"] if "normalTexture" in m}
    assert scales == {1.0}
    up, down = _bitangent_sides(glb)
    assert up > 1000 and down == 0, (up, down)


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_builds_the_same_tangents_as_the_glb(tmp_path: Path) -> None:
    report, _ = run_build(TROPHY, out_dir=tmp_path / "t", render="none", timeout=300)
    out = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(REPO_ROOT / "tools" / "godot_normals_check.gd"), "--",
         report["files"]["glb"]],
        capture_output=True, text=True, timeout=300,
    )
    line = [ln for ln in out.stdout.splitlines() if ln.startswith("{")][-1]
    res = json.loads(line)
    assert res["surfaces_with_normal_map"] == res["surfaces_with_tangents"] > 0
    assert res["normal_scales"] == ["1.0"]
    assert res["tangent_sign_agrees_with_godot"] > 1000
    assert res["tangent_sign_disagrees_with_godot"] == 0


def _normal_tilts(glb_path: Path, part: str) -> list[float]:
    """Tilt angles (degrees) of the normal-map texels inside a part's UV charts (borders eroded)."""
    import math

    j, binb = _glb(glb_path)
    node_of = {n["mesh"]: n.get("name", "") for n in j["nodes"] if "mesh" in n}
    for mi, mesh in enumerate(j["meshes"]):
        if node_of.get(mi) != part:
            continue
        prim = mesh["primitives"][0]
        mat = j["materials"][prim["material"]]
        img = j["images"][j["textures"][mat["normalTexture"]["index"]]["source"]]
        bv = j["bufferViews"][img["bufferView"]]
        png = binb[bv.get("byteOffset", 0): bv.get("byteOffset", 0) + bv["byteLength"]]
        p = glb_path.parent / "nrm.png"
        p.write_bytes(png)
        w, h, rgb = _decode_png_rgb(p)
        uv = _floats(j, binb, prim["attributes"]["TEXCOORD_0"])
        idx = [i[0] for i in _floats(j, binb, prim["indices"])]
        tilts = []
        for k in range(0, len(idx), 3):
            tri = [uv[idx[k + q]] for q in range(3)]
            # Sample the inner part of each triangle (barycentric weights at least 0.2).
            for a in (0.2, 0.4, 0.6):
                for b in (0.2, 0.4, 0.6 - a + 0.2):
                    c = 1.0 - a - b
                    if c < 0.2:
                        continue
                    u = tri[0][0] * a + tri[1][0] * b + tri[2][0] * c
                    v = tri[0][1] * a + tri[1][1] * b + tri[2][1] * c
                    x, y = min(int(u * w), w - 1), min(int(v * h), h - 1)
                    r, g, bl = rgb[(y * w + x) * 3:(y * w + x) * 3 + 3]
                    n = [r / 255 * 2 - 1, g / 255 * 2 - 1, bl / 255 * 2 - 1]
                    ln = math.sqrt(sum(q * q for q in n))
                    tilts.append(math.degrees(math.acos(max(-1.0, min(1.0, n[2] / ln)))))
        return tilts
    raise AssertionError(f"no part {part}")


def test_glossy_plastic_galvanised_and_marble_are_nearly_flat_at_true_scale(tmp_path: Path) -> None:
    # One 20 cm plate per base, baked at 2048 px. Before slice 32b, plastic_glossy's p90 tilt was
    # 2.7 degrees, galvanised's 7.3 and marble's veins reached 3.8: in a viewer with a sharp
    # environment they read as hammered, crazy paving and dry plaster.
    body = (
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    names = ['plastic_glossy', 'galvanised', 'marble', 'jade', 'translucent_plastic', 'pewter']\n"
        "    parts = [mw.box(0.2, 0.02, 0.2, material=mw.material(n, seed=seed), name=n).place(\n"
        "        'bottom', at=mw.Point(i * 0.25, 0.0, 0.0)) for i, n in enumerate(names)]\n"
        "    return mw.asset('plates', *parts, style='realistic', apart=True)\n"
    )
    report, _ = run_build(_write(tmp_path, "plates", body), out_dir=tmp_path / "p", render="none",
                          quality="final", timeout=600)
    assert report["ok"], report["errors"]
    glb = Path(report["files"]["glb"])

    def p90(name: str) -> float:
        t = sorted(_normal_tilts(glb, name))
        return t[int(len(t) * 0.9)]

    assert p90("plastic_glossy") < 0.8
    assert p90("translucent_plastic") < 0.8
    assert p90("marble") < 0.8
    assert p90("jade") < 0.8
    assert p90("galvanised") < 2.5
    # Pewter keeps its shallow hammer marks: the change is limited to the bases named above.
    assert p90("pewter") > 3.0


# --- 2. Separate things on the ground ------------------------------------------------------------

TROPHY_GAP = (
    "def build(seed: int = 0) -> mw.Asset:\n"
    "    plinth = mw.box(0.34, 0.12, 0.26, material=mw.material('marble'), name='plinth').place('bottom', at=mw.ORIGIN)\n"
    "    box = mw.box(0.16, 0.1, 0.11, material=mw.material('galvanised'), name='tin_box').place(\n"
    "        'bottom', at=mw.ORIGIN.move(left=0.2895, front=0.03))\n"
    "    lid = mw.box(0.166, 0.012, 0.116, material=mw.material('galvanised'), name='tin_lid').place('bottom', at=box.at('top'))\n"
    "    return mw.asset('still_life', plinth, box, lid, style='realistic'{apart})\n"
)


def test_a_still_life_stands_apart_on_the_ground(tmp_path: Path) -> None:
    # The trophy stand's tin box stood 4 cm from the plinth, both on y = 0.
    plain, _ = run_build(_write(tmp_path, "gap", TROPHY_GAP.format(apart="")), out_dir=tmp_path / "a", render="none")
    assert "floating_parts" in _codes(plain)
    held, _ = run_build(_write(tmp_path, "gap_apart", TROPHY_GAP.format(apart=", apart=True")),
                        out_dir=tmp_path / "b", render="none")
    assert held["warnings"] == [], held["warnings"]


CHAIR = (
    "def chair(name, x, detached):\n"
    "    seat = mw.box(0.4, 0.04, 0.4, color='#8a5a36', name=f'{{name}}_seat').place('bottom', at=mw.Point(x, 0.42, 0.0))\n"
    "    legs = []\n"
    "    for i, (lx, lz) in enumerate(((0.17, 0.17), (-0.17, 0.17), (0.17, -0.17), (-0.17, -0.17))):\n"
    "        leg = mw.box(0.04, 0.42, 0.04, color='#8a5a36', name=f'{{name}}_leg_{{i}}')\n"
    "        if detached and i == 0:\n"
    "            leg = leg.turn(90, about='front').place('bottom', at=mw.Point(x + 0.5, 0.0, 0.3))\n"
    "        else:\n"
    "            leg = leg.place('bottom', at=mw.Point(x + lx, 0.0, lz))\n"
    "        legs.append(leg)\n"
    "    return mw.group(name, seat, legs)\n\n"
    "def build(seed: int = 0) -> mw.Asset:\n"
    "    a = chair('chair_a', 0.0, {detached})\n"
    "    b = chair('chair_b', 1.2, False)\n"
    "    return mw.asset('chairs', a, b, apart={apart})\n"
)


def test_a_detached_leg_is_caught_even_when_things_stand_apart(tmp_path: Path) -> None:
    whole, _ = run_build(_write(tmp_path, "whole", CHAIR.format(detached="False", apart="True")),
                         out_dir=tmp_path / "w", render="none")
    assert whole["warnings"] == [], whole["warnings"]
    broken, _ = run_build(_write(tmp_path, "broken", CHAIR.format(detached="True", apart="True")),
                          out_dir=tmp_path / "x", render="none")
    floating = [w for w in broken["warnings"] if w["code"] == "floating_parts"]
    assert floating, broken["warnings"]
    named = " ".join(" ".join(c["parts"]) for c in floating[0]["clusters"])
    assert "chair_a_leg_0" in named
    # Without apart, two chairs a metre apart are two clusters, as before.
    plain, _ = run_build(_write(tmp_path, "plain", CHAIR.format(detached="False", apart="False")),
                         out_dir=tmp_path / "y", render="none")
    assert "floating_parts" in _codes(plain)


def test_apart_names_groups_and_catches_things_off_the_ground(tmp_path: Path) -> None:
    body = (
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    base = mw.box(1.0, 0.05, 0.3, color='#7a7a7a', name='base').place('bottom', at=mw.ORIGIN)\n"
        "    letters = [mw.box(0.12, 0.2, 0.03, color='#c03030', name=f'letter_{{i}}').place(\n"
        "        'bottom', at=mw.Point(-0.3 + 0.2 * i, 0.0, 0.3)) for i in range(4)]\n"
        "    {extra}\n"
        "    return mw.asset('sign', base, mw.group('letters', letters), apart=['letters'])\n"
    )
    ok, _ = run_build(_write(tmp_path, "letters", body.format(extra="pass")), out_dir=tmp_path / "a", render="none")
    assert ok["warnings"] == [], ok["warnings"]
    # A letter hovering 5 cm above the ground is still floating.
    hover = body.format(extra="letters[1] = letters[1].move(up=0.05)")
    bad, _ = run_build(_write(tmp_path, "hover", hover), out_dir=tmp_path / "b", render="none")
    assert "floating_parts" in _codes(bad)
    with pytest.raises(ValueError, match="no group named .words."):
        mw.asset("x", mw.group("letters", mw.box(0.1, 0.1, 0.1, color="#808080")), apart=["words"])
    with pytest.raises(TypeError, match="apart"):
        mw.asset("x", mw.box(0.1, 0.1, 0.1, color="#808080"), apart=3)


# --- 3. stripes -----------------------------------------------------------------------------------

STRIPES = (
    "def build(seed: int = 0) -> mw.Asset:\n"
    "    def mat():\n"
    "        return mw.layers(mw.material('plastic_matte', tint='#2040a0'),\n"
    "                         [mw.layer(mw.material('plastic_matte', tint='#f0e040'),\n"
    "                                   mask=mw.mask.stripes({along!r}, width=0.02, gap=1.0, offset={offset}))])\n"
    "    box = mw.box(0.2, 0.3, 0.2, material=mat(), name='box').place('bottom', at=mw.Point(0, 0, 0))\n"
    "    cyl = mw.cylinder(0.1, 0.3, sides=32, material=mat(), name='cyl').place('bottom', at=mw.Point(0.4, 0, 0))\n"
    "    lathe = mw.lathe([(0.1, 0.0), (0.12, 0.1), (0.09, 0.3)], sides=32, material=mat(), name='lathe').place(\n"
    "        'bottom', at=mw.Point(-0.4, 0, 0))\n"
    "    raised = mw.cylinder(0.1, 0.3, sides=32, material=mat(), name='raised').place('bottom', at=mw.Point(0.8, 0.1, 0))\n"
    "    stand = mw.box(0.3, 0.1, 0.3, color='#808080', name='stand').place('bottom', at=mw.Point(0.8, 0, 0))\n"
    "    rbox = mw.box(0.2, 0.3, 0.2, material=mat(), name='raised_box').place('bottom', at=mw.Point(1.2, 0.1, 0))\n"
    "    stand2 = mw.box(0.3, 0.1, 0.3, color='#808080', name='stand2').place('bottom', at=mw.Point(1.2, 0, 0))\n"
    "    return mw.asset('stripes', box, cyl, lathe, raised, stand, rbox, stand2, style='flat', apart=True)\n"
)


def _stripe_heights(glb_path: Path) -> dict[str, tuple[float, float]]:
    """Per mesh, the height range of side vertices painted with the stripe colour (flat style)."""
    j, binb = _glb(glb_path)
    names = {n["mesh"]: n.get("name") for n in j["nodes"] if "mesh" in n}
    out: dict[str, tuple[float, float]] = {}
    for mi, mesh in enumerate(j["meshes"]):
        ys = []
        for prim in mesh["primitives"]:
            at = prim["attributes"]
            if "COLOR_0" not in at:
                continue
            P, N, C = (_floats(j, binb, at[k]) for k in ("POSITION", "NORMAL", "COLOR_0"))
            ys += [P[i][1] for i in range(len(P)) if C[i][0] > 0.5 and C[i][2] < 0.3 and abs(N[i][1]) < 0.5]
        if ys:
            out[names.get(mi, str(mi))] = (min(ys), max(ys))
    return out


def test_level_stripes_sit_at_one_height_on_every_shape(tmp_path: Path) -> None:
    script = _write(tmp_path, "stripes", STRIPES.format(along="level", offset=0.18))
    report, _ = run_build(script, out_dir=tmp_path / "o", render="none")
    assert report["errors"] == [], report["errors"]
    heights = _stripe_heights(Path(report["files"]["glb"]))
    for name in ("box", "cyl", "lathe", "raised", "raised_box"):
        assert name in heights, (name, heights)
        lo, hi = heights[name]
        # One band 2 cm tall from 18 cm above the ground, read at the meshes' vertex spacing.
        assert 0.175 <= lo and hi <= 0.205, (name, lo, hi)


def test_upright_is_v_and_unknown_words_are_named(tmp_path: Path) -> None:
    a = mw.mask.stripes("upright", width=0.02)
    b = mw.mask.stripes("v", width=0.02)
    assert repr(a) == repr(b)
    with pytest.raises(ValueError, match="level"):
        mw.mask.stripes("up")
    with pytest.raises(ValueError, match="streaks"):
        mw.mask.noise(0.1, kind="cloud", angle=30)


# --- 4b. Carousel and film findings ---------------------------------------------------------------


def test_brushed_steel_on_a_wall_keeps_a_fine_grain_without_broad_bands(tmp_path: Path) -> None:
    # A 3 m wall bakes at about 200 px/m: the 3 mm streaks aliased into broad bands of relief.
    body = (
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    wall = mw.box(3.0, 2.4, 0.05, material=mw.material('brushed_steel'), name='wall').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('brushwall', wall, style='realistic')\n"
    )
    report, _ = run_build(_write(tmp_path, "brushwall", body), out_dir=tmp_path / "o", render="none")
    tilts = sorted(_normal_tilts(Path(report["files"]["glb"]), "wall"))
    p90 = tilts[int(len(tilts) * 0.9)]
    # Before slice 32b: p90 5.2 degrees; now about 2.
    assert 0.5 < p90 < 3.0, p90


def test_cutout_holes_too_fine_for_the_texels_are_named(tmp_path: Path) -> None:
    body = (
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    floor = mw.box({size}, 0.1, {size}, material=mw.material('oak'), name='floor').place('bottom', at=mw.ORIGIN)\n"
        "    vent = mw.box(0.3, 0.2, 0.01, material=mw.material('brushed_steel', cutout='holes'), name='vent').place(\n"
        "        'bottom', at=mw.Point(0, 0.1, 0))\n"
        "    return mw.asset('room', floor, vent, style='realistic')\n"
    )
    room, _ = run_build(_write(tmp_path, "room", body.format(size=6.0)), out_dir=tmp_path / "a", render="none")
    fine = [w for w in room["warnings"] if w["code"] == "cutout_too_fine"]
    assert fine and fine[0]["part"] == "vent" and "scale=" in fine[0]["message"], room["warnings"]
    small, _ = run_build(_write(tmp_path, "desk", body.format(size=0.6)), out_dir=tmp_path / "b", render="none")
    assert "cutout_too_fine" not in _codes(small), small["warnings"]


# --- Frozen carousel scripts ----------------------------------------------------------------------

STYLES = ["realistic", "flat", "toon", "painted", "neutral"]
# Warnings that are the frozen scripts' own and stay (see NOTES): toon keeps a lathe's sides as
# written, and these smooth lathes ask for 10 and 8 sides at radii above 5 % of the asset's height;
# the water valve's painted seam is the wrap seam of its 16 mm chrome boss between the body and
# the knob (mean jump 0.100, limit 0.086).
FROZEN_SCRIPT_FAULTS = {
    # Slice 34: these knobs and the bottle are smooth in toon only because toon smooths curved parts
    # by default; `faceted_curve` now speaks only to smoothing a script chose, so they are clean.
    # Slice 35: the bosses' two caps (one on the body, one under the knob) go to a token chart and
    # the sheet's layout shifts; both bosses' wrap seams now measure mean 0.157. The right cup
    # handle's wrap seam (one chart, 9 px edges) lands at mean 0.099; the identical left handle
    # measures 0.041. Painted brushwork on wrap seams depends on where the chart lands.
    ("painted", "espresso_machine"): [("atlas_seam", "steam_valve"), ("atlas_seam", "water_valve")],
    ("painted", "trophy_stand"): [("atlas_seam", "cup_handle_right")],
}


@pytest.mark.parametrize("script", [TROPHY, ESPRESSO, STILL], ids=lambda p: p.stem)
@pytest.mark.parametrize("style", STYLES)
def test_frozen_carousel_scripts_build_clean_in_every_style(script: Path, style: str, tmp_path: Path) -> None:
    report, _ = run_build(script, out_dir=tmp_path / "o", render="none", timeout=600, style=style)
    assert report["errors"] == [], report["errors"]
    found = sorted((w["code"], w.get("part")) for w in report["warnings"])
    assert found == sorted(FROZEN_SCRIPT_FAULTS.get((style, script.stem), [])), report["warnings"]


ESPRESSO_WORKAROUND = (
    '    polished = mw.material(mw.base(pal.steel, metal=1.0, roughness=0.28, name="polished_steel"), seed=seed)\n'
    "    shell = mw.layers(polished, [\n"
    '        mw.layer(brushed, mask=mw.mask.noise(0.09, kind="cloud", seed=seed + 1).remap(0.35, 0.8), opacity=0.6),\n'
    "    ])"
)
STILL_WORKAROUND = 'mw.material("frosted_glass", tint=pal.syrup_amber, clarity=0.8, seed=seed)'


def test_frozen_scripts_without_their_work_arounds_build_clean(tmp_path: Path) -> None:
    esp = ESPRESSO.read_text(encoding="utf-8")
    assert ESPRESSO_WORKAROUND in esp
    still = STILL.read_text(encoding="utf-8")
    assert STILL_WORKAROUND in still
    bare = {
        "espresso_machine": esp.replace(ESPRESSO_WORKAROUND, "    polished = chrome\n    shell = chrome"),
        "alchemists_still": still.replace(STILL_WORKAROUND,
                                          'mw.material("frosted_glass", tint=pal.glass_tint, clarity=0.8, seed=seed)'),
        "trophy_stand": TROPHY.read_text(encoding="utf-8"),
    }
    for name, src in bare.items():
        p = tmp_path / f"{name}.py"
        p.write_text(src, encoding="utf-8")
        report, _ = run_build(p, out_dir=tmp_path / name, render="none", timeout=600)
        assert report["errors"] == [] and report["warnings"] == [], (name, report["warnings"])


# --- 4. Library entries and guide words -----------------------------------------------------------

LIBRARY = REPO_ROOT / "library"


@pytest.mark.parametrize("name", ["toy_robot", "materials_zoo"])
def test_layers_examples_are_library_entries_with_every_file(name: str) -> None:
    d = LIBRARY / name
    for f in ("asset.py", "entry.json", "report.json", "sheet.png"):
        assert (d / f).is_file(), (name, f)
    report = json.loads((d / "report.json").read_text(encoding="utf-8"))
    assert report["errors"] == [] and report["warnings"] == []
    assert (d / "asset.py").read_text(encoding="utf-8") == (REPO_ROOT / "examples" / f"{name}.py").read_text(encoding="utf-8")


def test_a_hosted_reader_finds_a_layers_example() -> None:
    from meshwright._guides import guide_text
    from meshwright._library import search_library

    hosted = guide_text("realistic", hosted=True)
    assert "`materials_zoo`" in hosted and "`toy_robot`" in hosted
    found = [r["name"] for r in search_library("stripe layers", library_dir=LIBRARY)["results"]]
    assert "toy_robot" in found, found


def test_guide_names_the_new_words() -> None:
    from meshwright._guides import guide_text, header

    title = header("realistic")["title"]
    for w in ("plastic", "chrome", "velvet", "parametric base", "painted stripe"):
        assert w in title, w
    core = guide_text("core")
    row = next(line for line in core.splitlines() if line.endswith("| `realistic` |"))
    for w in ("plastic", "chrome", "velvet", "parametric base", "painted stripe"):
        assert w in row, (w, row)
    realistic = guide_text("realistic")
    for w in ("sheen_roughness", "iridescence_ior", "relief_kind", '"level"', '"upright"', "angle",
              "keep its holes", "apart=True", "--quality final", "cutout_too_fine", "pal.name"):
        assert w in realistic, w
    assert "apart=True" in guide_text("checks")
    assert "frosted_glass` half opaque" in guide_text("glass")
    for w in ("sheen_roughness", "iridescence_ior", "relief_kind"):
        assert w in (mw.base.__doc__ or ""), w
