"""End-to-end Python, CLI, MCP, and Library tests for Slice 9b."""

from __future__ import annotations

import json
import math
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._library import add_to_library, get_entry, search_library
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent


def _png_size(path: Path) -> tuple[int, int]:
    raw = path.read_bytes()
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def test_seat_flush_face_point_and_expectations_end_to_end(tmp_path: Path) -> None:
    script = tmp_path / "cabinet_fit.py"
    script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    wood = "#7b5a3c"
    brass = "#c8a042"
    jamb_l = mw.box(0.08, 1.00, 0.12, color=wood, name="jamb_l").place("bottom", at=(0.34, 0.0, 0.0))
    jamb_r = mw.box(0.08, 1.00, 0.12, color=wood, name="jamb_r").place("bottom", at=(-0.34, 0.0, 0.0))
    sill = mw.box(0.60, 0.08, 0.12, color=wood, name="sill").place("bottom", at=(0.0, 0.0, 0.0))
    lintel = mw.box(0.60, 0.08, 0.12, color=wood, name="lintel").place("bottom", at=(0.0, 0.92, 0.0))
    frame = mw.group("frame", jamb_l, jamb_r, sill, lintel)

    door = mw.box(0.3, 0.3, 0.03, color="#63452c", name="door").flush(in_=frame, inset=0.002, gap=0.003)
    hinge_pin = mw.cylinder(0.008, 0.06, sides=8, color=brass, name="hinge_pin").place(
        "center", at=(jamb_l.at("right").x, 0.50, door.at("front").z)
    )
    knob = mw.cylinder(0.018, 0.032, sides=12, color=brass, name="knob").seat(on=door, at="front", uv=(0.82, 0.5))
    fp = door.face_point("front", (0.82, 0.5))
    assert fp.normal is not None and abs(fp.normal.z - 1.0) < 1e-5

    mw.expect_contact(knob, door)
    mw.expect_gap(door, jamb_l, axis="x", min_gap=0.001, max_gap=0.005)
    mw.expect_within(door, frame, margin=-0.001)
    return mw.asset("cabinet_fit", frame, door, hinge_pin, knob)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="focus: knob")
    assert rep["ok"] is True, rep
    assert rep["clean"] is True, rep
    assert rep["errors"] == []
    assert rep["warnings"] == []
    assert len(rep["expectations"]) == 3
    assert all(e["passed"] for e in rep["expectations"])
    assert "measured_m" in rep["expectations"][0]
    assert _png_size(Path(rep["files"]["png"])) == (1024, 1024)


def test_flush_refuses_solid_box_and_failed_expectation_is_error(tmp_path: Path) -> None:
    solid = mw.box(0.8, 1.0, 0.1, color="#777777", name="solid").place("bottom", at=mw.ORIGIN)
    door = mw.box(0.3, 0.3, 0.03, color="#555555", name="door")
    with pytest.raises(ValueError, match="no opening"):
        door.flush(in_=solid, inset=0.002)

    bad_script = tmp_path / "bad_expect.py"
    bad_script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    a = mw.box(0.4, 0.2, 0.4, color="#777777", name="a").place("bottom", at=mw.ORIGIN)
    b = mw.box(0.2, 0.2, 0.2, color="#999999", name="b").place("bottom", at=(0.0, 0.30, 0.0))
    mw.expect_contact(a, b)
    return mw.asset("bad_exp", a, b)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(bad_script, seed=0, out_dir=tmp_path / "bad_out", render="none")
    assert rep["ok"] is False
    assert rep["clean"] is False
    assert rep["expectations"][0]["passed"] is False
    assert rep["expectations"][0]["measured_m"] == pytest.approx(0.10, abs=0.002)
    assert any(e["code"] == "expectation_failed" for e in rep["errors"])


def test_allow_overlap_and_allow_with_reason_and_clean_flag(tmp_path: Path) -> None:
    script = tmp_path / "allow_test.py"
    script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    a = mw.box(0.4, 0.4, 0.4, color="#777777", name="plinth").place("bottom", at=mw.ORIGIN)
    b = mw.box(0.12, 0.20, 0.12, color="#999999", name="orb").place("bottom", at=(0.0, 0.55, 0.0))
    mw.allow("floating", b, reason="levitating rune stone")
    mw.allow_overlap(a, b, reason="reserved clearance allowance")
    return mw.asset("allow_test", a, b)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True
    assert rep["clean"] is True
    assert rep["warnings"] == []
    assert len(rep["allowances"]) == 2
    assert any(a["reason"] == "levitating rune stone" for a in rep["allowances"])


def test_section_4b_round_float_apple_lathe_table_rail_and_path_tube(tmp_path: Path) -> None:
    # 1. box(round=0.01) works and matches box(bevel=0.01, round=True)
    b_num = mw.box(0.4, 0.2, 0.3, round=0.01, color="#8a6a45", name="b1").place("bottom", at=mw.ORIGIN)
    b_bool = mw.box(0.4, 0.2, 0.3, bevel=0.01, round=True, color="#8a6a45", name="b2").place("bottom", at=mw.ORIGIN)
    assert mw.asset("a1", b_num).triangles == mw.asset("a2", b_bool).triangles

    # 2. Sphere-like lathe apple in painted and realistic builds with ZERO uv_stretch
    apple_script = tmp_path / "apple.py"
    apple_script.write_text(
        """
import math, meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat = mw.material("glazed_ceramic", tint="#a6342b")
    pts = []
    for i in range(13):
        a = -math.pi * 0.46 + (math.pi * 0.92) * (i / 12.0)
        r = max(0.004, 0.045 * math.cos(a))
        y = 0.045 * (1.0 + math.sin(a))
        pts.append((r, y))
    apple = mw.lathe(pts, sides=16, smooth=True, material=mat, name="apple").place("bottom", at=mw.ORIGIN)
    return mw.asset("apple", apple, style="painted")
""",
        encoding="utf-8",
    )
    for st in ("painted", "realistic"):
        rep, _ = run_build(apple_script, seed=0, out_dir=tmp_path / f"apple_{st}", render="none", style=st)
        assert rep["ok"] is True
        assert not any(w["code"] == "uv_stretch" for w in rep["warnings"]), rep["warnings"]

    # 3. Table far apron rail under tabletop is NOT reported as hidden_parts (but buried inner box IS)
    table_script = tmp_path / "table.py"
    table_script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    wood = "#7c5737"
    top = mw.box(1.6, 0.05, 0.9, color=wood, name="tabletop").place("bottom", at=(0.0, 0.72, 0.0))
    legs = [
        mw.box(0.07, 0.72, 0.07, color=wood, name=f"leg_{i}").place("bottom", at=(sx * 0.70, 0.0, sz * 0.35))
        for i, (sx, sz) in enumerate([(-1,-1), (1,-1), (-1,1), (1,1)])
    ]
    apron_back = mw.box(1.34, 0.09, 0.04, color=wood, name="apron_back").place("top", at=(0.0, 0.72, -0.35))
    apron_front = mw.box(1.34, 0.09, 0.04, color=wood, name="apron_front").place("top", at=(0.0, 0.72, 0.35))
    apron_left = mw.box(0.04, 0.09, 0.66, color=wood, name="apron_left").place("top", at=(0.70, 0.72, 0.0))
    apron_right = mw.box(0.04, 0.09, 0.66, color=wood, name="apron_right").place("top", at=(-0.70, 0.72, 0.0))
    return mw.asset("dining_table", top, legs, apron_back, apron_front, apron_left, apron_right)
""",
        encoding="utf-8",
    )
    rep_t, _ = run_build(table_script, seed=0, out_dir=tmp_path / "table", render="sheet")
    assert rep_t["ok"] is True
    assert not any(w["code"] == "hidden_parts" for w in rep_t["warnings"]), rep_t["warnings"]

    # 4. path.at(t) on tube axis within 0.1 mm & tube.surface_at(t, angle)
    stalk_path = mw.path((0.0, 0.0, 0.0), (0.04, 0.06, 0.02), (0.09, 0.11, -0.02), (0.14, 0.18, 0.01))
    stalk = mw.tube(stalk_path, 0.003, color="#3d6130", name="stalk")
    p = stalk_path.at(0.72)
    s = stalk.surface_at(0.72, angle=45.0)
    dist = math.dist((p.x, p.y, p.z), (s.x, s.y, s.z))
    assert abs(dist - 0.003) < 0.00015, f"expected surface_at at r=3mm from path.at(0.72), got {dist}"
    assert s.normal is not None


def test_section_4c_soft_cover_amount_monotonic_and_triangle_cap(tmp_path: Path) -> None:
    def _build_cover(amt: float, tag: str) -> dict:
        sc = tmp_path / f"cov_{tag}.py"
        sc.write_text(
            f"""
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat = mw.material("limestone", tint="#6f706c")
    wall = mw.box(1.4, 1.0, 0.2, material=mat, name="wall").subdivide(0.15).place("bottom", at=mw.ORIGIN)
    wall = wall.cover("#4a5f35", facing="front", within=55.0, amount={amt}, soft=0.4, seed=7)
    return mw.asset("cov_{tag}", wall, style="flat")
""",
            encoding="utf-8",
        )
        rep, _ = run_build(sc, seed=0, out_dir=tmp_path / f"out_{tag}", render="view")
        assert rep["ok"] is True
        return rep

    # Compare green pixel coverage on the front view as amount increases 0.03 -> 0.35 -> 0.80
    r_lo = _build_cover(0.03, "lo")
    r_mid = _build_cover(0.35, "mid")
    r_hi = _build_cover(0.80, "hi")
    # Also verify 4 chained soft covers stay <= 2x base triangles
    sc4 = tmp_path / "cov4.py"
    sc4.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    wall = mw.box(1.4, 1.0, 0.2, color="#6f706c", name="wall").subdivide(0.20).place("bottom", at=mw.ORIGIN)
    for i in range(4):
        wall = wall.cover("#4a5f35", facing="front", within=55.0, amount=0.35, soft=0.4, seed=10 + i)
    return mw.asset("cov4", wall)
""",
        encoding="utf-8",
    )
    r4, _ = run_build(sc4, seed=0, out_dir=tmp_path / "out4", render="none")
    base_wall_tris = mw.asset(
        "base",
        mw.box(1.4, 1.0, 0.2, color="#6f706c", name="wall").subdivide(0.20).place("bottom", at=mw.ORIGIN),
    ).triangles
    assert r4["triangles"] <= base_wall_tris * 2
    assert r_lo["ok"] and r_mid["ok"] and r_hi["ok"]

    # Verify amount increases covered vertex area monotonically (0.03 < 0.35 < 0.80) using COLOR_0 greenness
    def _green_fraction(rep: dict) -> float:
        raw = Path(rep["files"]["glb"]).read_bytes()
        jlen = struct.unpack("<I", raw[12:16])[0]
        gltf = json.loads(raw[20 : 20 + jlen].decode("utf-8"))
        boff = 20 + jlen + 8
        bin_data = raw[boff:]
        total = 0
        green = 0
        for prim in gltf["meshes"][0]["primitives"]:
            pos_acc = gltf["accessors"][prim["attributes"]["POSITION"]]
            cnt = pos_acc["count"]
            total += cnt
            if "COLOR_0" not in prim["attributes"]:
                continue
            acc = gltf["accessors"][prim["attributes"]["COLOR_0"]]
            bv = gltf["bufferViews"][acc["bufferView"]]
            start = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
            for i in range(acc["count"]):
                r, g, b = struct.unpack_from("<fff", bin_data, start + i * 12)
                if g > r * 1.15 and g > b * 1.15:
                    green += 1
        return green / max(1, total)

    f_lo = _green_fraction(r_lo)
    f_mid = _green_fraction(r_mid)
    f_hi = _green_fraction(r_hi)
    assert f_lo < f_mid < f_hi, f"expected monotonic green coverage 0.03 < 0.35 < 0.80, got {f_lo:.3f}, {f_mid:.3f}, {f_hi:.3f}"
    assert f_hi - f_lo > 0.10, f"expected clear separation between 0.03 and 0.80, got {f_lo:.3f} vs {f_hi:.3f}"


def test_section_4d_bevel_skull_taper_quality_invariance_and_library_rule(tmp_path: Path) -> None:
    # 1. Plain bevelled box, smooth lathe skull, small tapered box clean at draft, standard, final
    sc = tmp_path / "clean_4d.py"
    sc.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat = mw.material("limestone", tint="#6f706c")
    lintel = mw.box(0.7, 0.09, 0.5, bevel=0.014, material=mat, name="lintel").place("bottom", at=mw.ORIGIN)
    skull = mw.lathe(
        [(0.001, 0.0), (0.045, 0.02), (0.065, 0.06), (0.078, 0.11), (0.072, 0.16), (0.048, 0.20), (0.001, 0.22)],
        sides=12, smooth=True, material=mat, name="skull",
    ).place("bottom", at=(0.0, 0.09, 0.0))
    tapered = mw.box(0.12, 0.18, 0.12, taper=(0.5, 0.7), material=mat, name="keystone").place("bottom", at=(0.22, 0.09, 0.0))
    return mw.asset("clean_4d", lintel, skull, tapered, style="painted")
""",
        encoding="utf-8",
    )
    verdicts = []
    for q in ("draft", "standard", "final"):
        rep, _ = run_build(sc, seed=0, out_dir=tmp_path / f"q_{q}", render="none", quality=q)
        assert rep["ok"] is True
        assert rep["clean"] is True, f"quality={q} had warnings: {rep['warnings']}"
        verdicts.append(sorted(w["code"] for w in rep["warnings"]))
    assert verdicts[0] == verdicts[1] == verdicts[2] == []

    # 2. Library refuses defect warning unless allowed, accepts advice warning and stores it on entry
    lib_dir = tmp_path / "lib"
    advice_script = tmp_path / "advice_only.py"
    # Deliberately trigger an advice warning (off_palette) with zero defects!
    advice_script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"oak": "#8a6a45"})
    a = mw.box(0.4, 0.4, 0.4, color="#3355cc", name="blue_box").place("bottom", at=mw.ORIGIN)
    return mw.asset("advice_box", a, palette=pal)
""",
        encoding="utf-8",
    )
    res_adv = add_to_library(
        script=advice_script,
        name="advice_box",
        description="Box with an intentional off-palette advice warning.",
        tags=["test", "box"],
        library_dir=lib_dir,
    )
    assert res_adv["ok"] is True, res_adv
    assert any(w["code"] == "off_palette" and w["class"] == "advice" for w in res_adv["entry"]["warnings"])

    got = get_entry("advice_box", library_dir=lib_dir)
    assert got["ok"] is True
    assert any(w["code"] == "off_palette" for w in got["metadata"]["warnings"])

    found = search_library("advice", library_dir=lib_dir)
    assert found["ok"] is True and found["count"] == 1
    assert any(w["code"] == "off_palette" for w in found["results"][0]["warnings"])

    # 3. Bevelled stone_ruin.py from git commit 7eb301c enters the library!
    proc = subprocess.run(
        ["git", "show", "7eb301c:web/frontend/scripts/assets/stone_ruin.py"],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    ruin_src = proc.stdout
    assert "bevel=" in ruin_src
    res_ruin = add_to_library(
        script=ruin_src,
        name="stone_ruin_bevels",
        description="Mossy stone ruin with bevelled lintels and stones from commit 7eb301c.",
        tags=["ruin", "stone", "moss"],
        library_dir=lib_dir,
        timeout=90.0,
    )
    assert res_ruin["ok"] is True, res_ruin
    ruin_entry = get_entry("stone_ruin_bevels", library_dir=lib_dir)
    assert ruin_entry["ok"] is True
    # Any advice warnings (if any remain after fixes) are listed on entry.json; zero defect warnings!
    for w in ruin_entry["metadata"].get("warnings", []):
        assert w["class"] == "advice"


def test_mcp_shorter_reply_and_focus_view_styles(tmp_path: Path) -> None:
    # Trigger repeated warnings (several off-palette parts) so MCP compacts & counts repeats once
    sc = tmp_path / "many_warns.py"
    sc.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"oak": "#8a6a45"})
    base = mw.box(1.0, 0.1, 1.0, color=pal.oak, name="base").place("bottom", at=mw.ORIGIN)
    blocks = [
        mw.box(0.08, 0.12, 0.08, color="#3355cc", name=f"b_{i}").place("bottom", at=(-0.4 + 0.16 * i, 0.1, 0.0))
        for i in range(6)
    ]
    return mw.asset("many_warns", base, blocks, palette=pal)
""",
        encoding="utf-8",
    )
    res = mcp_build(script=str(sc), seed=0, out_dir=str(tmp_path / "mcp_out"), render="none")
    parsed = json.loads(res[0].text)
    keys = list(parsed.keys())
    assert keys[:4] == ["ok", "clean", "errors", "warnings"]
    assert parsed["ok"] is True
    assert parsed["clean"] is False

    # Check focus view in painted style + chip + wrap
    axe_sc = tmp_path / "mini_axe.py"
    axe_sc.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat_stone = mw.material("granite", tint="#6c6d6a")
    mat_wood = mw.material("oak", tint="#7c5636")
    mat_leather = mw.material("leather", tint="#553520")
    plinth = (
        mw.box(0.45, 0.35, 0.45, material=mat_stone, name="plinth")
        .place("bottom", at=mw.ORIGIN)
        .chip(4, size=0.03, seed=5, edges="corners")
        .cover("#486032", kind="moss", facing="up", within=55.0, amount=0.45, soft=0.45, seed=3)
    )
    haft = mw.cylinder(0.018, 0.60, sides=12, material=mat_wood, name="haft").seat(on=plinth, at="top")
    grip = mw.wrap(haft, width=0.022, thickness=0.003, overlap=0.30, start=0.08, end=0.28, material=mat_leather, name="grip")
    return mw.asset("mini_axe", plinth, haft, grip, style="painted")
""",
        encoding="utf-8",
    )
    f_res = mcp_build(
        script=str(axe_sc),
        seed=0,
        out_dir=str(tmp_path / "focus_painted"),
        render="focus: grip",
        quality="draft",
    )
    assert len(f_res) == 2
    f_rep = json.loads(f_res[0].text)
    assert f_rep["ok"] is True
    assert f_res[1].type == "image"

    # Verify joint_far triggers when hinge pivot is far from the part it moves
    jf_sc = tmp_path / "joint_far.py"
    jf_sc.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    base = mw.box(0.4, 0.5, 0.4, color="#777777", name="base").place("bottom", at=mw.ORIGIN)
    flap = mw.box(0.3, 0.3, 0.04, color="#8a6a45", name="flap").place("back", at=base.at("front")).hinge(at=(0.5, 0.25, 0.5), about="up", max=90)
    return mw.asset("jf", base, flap)
""",
        encoding="utf-8",
    )
    jf_rep, _ = run_build(jf_sc, seed=0, out_dir=tmp_path / "jf_out", render="none")
    assert any(w["code"] == "joint_far" and w["class"] == "defect" for w in jf_rep["warnings"]), jf_rep["warnings"]


def test_section_4d_each_primitive_alone_clean_every_quality_and_library_defect_gate(tmp_path: Path) -> None:
    # Plain bevelled box alone, tapered box alone, and smooth lathe skull alone clean at draft, standard, final
    cases = {
        "bevel_alone": """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat = mw.material("granite", tint="#6f706c")
    b = mw.box(0.7, 0.09, 0.5, bevel=0.014, material=mat, name="lintel").place("bottom", at=mw.ORIGIN)
    return mw.asset("bevel_alone", b, style="painted")
""",
        "taper_alone": """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat = mw.material("plaster", tint="#d6cdb4")
    b = mw.box(0.15, 0.08, 0.10, taper=(0.5, 0.7), material=mat, name="tapered").place("bottom", at=mw.ORIGIN)
    return mw.asset("taper_alone", b, style="painted")
""",
        "skull_alone": """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat = mw.material("plaster", tint="#d6cdb4")
    s = (
        mw.lathe(
            [(0.0, 0.0), (0.032, 0.02), (0.042, 0.12), (0.072, 0.20), (0.078, 0.27), (0.05, 0.33), (0.0, 0.35)],
            sides=12, material=mat, name="skull",
        )
        .smooth(50.0)
        .place("bottom", at=mw.ORIGIN)
    )
    return mw.asset("skull_alone", s, style="painted")
""",
    }
    for name, src in cases.items():
        sc = tmp_path / f"{name}.py"
        sc.write_text(src, encoding="utf-8")
        for q in ("draft", "standard", "final"):
            rep, _ = run_build(sc, seed=0, out_dir=tmp_path / f"{name}_{q}", render="none", quality=q)
            assert rep["ok"] is True
            assert rep["clean"] is True, f"{name} at quality={q} warned: {rep['warnings']}"

    # Library refuses unallowed defect warning, then accepts once allowed with reason
    lib_dir = tmp_path / "lib_gate"
    defect_sc = tmp_path / "float_defect.py"
    defect_sc.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    base = mw.box(0.4, 0.2, 0.4, color="#777777", name="base").place("bottom", at=mw.ORIGIN)
    orb = mw.box(0.12, 0.12, 0.12, color="#999999", name="orb").place("bottom", at=(0.0, 0.35, 0.0))
    return mw.asset("float_defect", base, orb)
""",
        encoding="utf-8",
    )
    refused = add_to_library(
        script=defect_sc,
        name="float_defect",
        description="Asset with unallowed floating defect.",
        tags=["test"],
        library_dir=lib_dir,
    )
    assert refused["ok"] is False
    assert refused["code"] == "unclean_build"
    assert any(w["code"] == "floating_parts" and w["class"] == "defect" for w in refused["warnings"])

    allowed_sc = tmp_path / "float_allowed.py"
    allowed_sc.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    base = mw.box(0.4, 0.2, 0.4, color="#777777", name="base").place("bottom", at=mw.ORIGIN)
    orb = mw.box(0.12, 0.12, 0.12, color="#999999", name="orb").place("bottom", at=(0.0, 0.35, 0.0))
    mw.allow("floating", orb, reason="intentional floating rune orb")
    return mw.asset("float_allowed", base, orb)
""",
        encoding="utf-8",
    )
    accepted = add_to_library(
        script=allowed_sc,
        name="float_allowed",
        description="Asset with allowed floating rune orb.",
        tags=["test"],
        library_dir=lib_dir,
    )
    assert accepted["ok"] is True, accepted

    # Diagonal mw.rod wrapped with mw.wrap contacts the rod cleanly
    diag_sc = tmp_path / "diag_wrap.py"
    diag_sc.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat_wood = mw.material("oak", tint="#7a5434")
    mat_leather = mw.material("leather", tint="#4c2f1c")
    base = mw.box(0.3, 0.06, 0.3, material=mat_wood, name="base").place("bottom", at=mw.ORIGIN)
    rod = mw.rod((0.0, 0.05, 0.0), (0.20, 0.55, 0.10), 0.018, sides=12, material=mat_wood, name="haft")
    grip = mw.wrap(rod, width=0.022, thickness=0.003, overlap=0.3, start=0.08, end=0.28, material=mat_leather, name="grip")
    mw.expect_contact(grip, rod)
    return mw.asset("diag_wrap", base, rod, grip, style="painted")
""",
        encoding="utf-8",
    )
    diag_rep, _ = run_build(diag_sc, seed=0, out_dir=tmp_path / "diag_out", render="none", quality="draft")
    assert diag_rep["ok"] is True, diag_rep
    assert diag_rep["clean"] is True, diag_rep["warnings"]
    assert diag_rep["expectations"][0]["passed"] is True
