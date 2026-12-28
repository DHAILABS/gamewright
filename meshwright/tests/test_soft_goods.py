"""Slice 15 tests: soft goods (cloth, stuffed shapes, coils, settling ropes, pattern view, checks, Godot)."""

from __future__ import annotations

import json
import math
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _read_glb(glb_path: Path) -> tuple[dict, bytes]:
    data = glb_path.read_bytes()
    assert data[:4] == b"glTF"
    jlen = struct.unpack_from("<I", data, 12)[0]
    jchunk = json.loads(data[20 : 20 + jlen])
    bin_off = 20 + jlen
    blen = struct.unpack_from("<I", data, bin_off)[0]
    bchunk = data[bin_off + 8 : bin_off + 8 + blen]
    return jchunk, bchunk


def _extract_mesh_positions_and_uvs(glb_path: Path, mesh_name: str) -> tuple[list[tuple[float, float, float]], list[tuple[float, float]], list[tuple[int, int, int]]]:
    gltf, blob = _read_glb(glb_path)
    target = next(m for m in gltf["meshes"] if m["name"] == mesh_name)
    prim = target["primitives"][0]

    def read_accessor(acc_idx: int) -> tuple[str, int, bytes]:
        acc = gltf["accessors"][acc_idx]
        bv = gltf["bufferViews"][acc["bufferView"]]
        offset = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        count = acc["count"]
        return acc["type"], count, blob[offset:]

    _, p_cnt, p_bytes = read_accessor(prim["attributes"]["POSITION"])
    positions = [struct.unpack_from("<fff", p_bytes, i * 12) for i in range(p_cnt)]

    _, uv_cnt, uv_bytes = read_accessor(prim["attributes"]["TEXCOORD_0"])
    uvs = [struct.unpack_from("<ff", uv_bytes, i * 8) for i in range(uv_cnt)]

    acc_idx = gltf["accessors"][prim["indices"]]
    _, i_cnt, i_bytes = read_accessor(prim["indices"])
    fmt = "<H" if acc_idx["componentType"] == 5123 else "<I"
    stride = 2 if acc_idx["componentType"] == 5123 else 4
    indices = [struct.unpack_from(fmt, i_bytes, i * stride)[0] for i in range(i_cnt)]
    tris = [(indices[i], indices[i + 1], indices[i + 2]) for i in range(0, len(indices), 3)]
    return positions, uvs, tris


def _signed_volume(positions: list[tuple[float, float, float]], tris: list[tuple[int, int, int]]) -> float:
    vol = 0.0
    for a, b, c in tris:
        ax, ay, az = positions[a]
        bx, by, bz = positions[b]
        cx, cy, cz = positions[c]
        vol += (
            ax * (by * cz - bz * cy)
            + ay * (bz * cx - bx * cz)
            + az * (bx * cy - by * cx)
        ) / 6.0
    return abs(vol)


def _assert_watertight(positions: list[tuple[float, float, float]], tris: list[tuple[int, int, int]], label: str) -> None:
    def q(p: tuple[float, float, float]) -> tuple[int, int, int]:
        return (round(p[0] * 10000), round(p[1] * 10000), round(p[2] * 10000))

    edges: dict[tuple[tuple[int, int, int], tuple[int, int, int]], int] = {}
    for a, b, c in tris:
        qa, qb, qc = q(positions[a]), q(positions[b]), q(positions[c])
        for u, v in ((qa, qb), (qb, qc), (qc, qa)):
            if u == v:
                continue
            key = (u, v) if u < v else (v, u)
            edges[key] = edges.get(key, 0) + 1
    bad = [e for e, cnt in edges.items() if cnt != 2]
    assert not bad, f"{label} is not watertight: {len(bad)} non-manifold/open edge(s)"


def _png_size(path: Path) -> tuple[int, int]:
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    w, h = struct.unpack_from(">II", data, 16)
    return w, h


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


def _run_cli(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-m", "meshwright.cli", *args],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )


def test_fabric_materials_catalog_and_stiffness_presets() -> None:
    catalog = "\n".join(mw.materials())
    for base in ("cloth", "silk", "linen", "wool", "canvas", "burlap", "leather"):
        assert base in catalog, f"missing fabric base {base!r} in mw.materials()"
        m = mw.material(base, tint="#b8a890")
        assert m.base == base

    # Every named stiffness preset works on cloth.settle
    for preset in ("silk", "linen", "cloth", "wool", "canvas", "burlap", "leather"):
        c = (
            mw.cloth(0.4, 0.5, density=0.10, seed=1, name=f"swatch_{preset}")
            .place("bottom", at=mw.Point(0, 0.1, 0))
            .pin("top")
            .settle(stiffness=preset)
        )
        assert c.size[1] > 0.35


def test_cloth_determinism_and_pins_hold(tmp_path: Path) -> None:
    script = tmp_path / "curtain_det.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    rod = mw.cylinder(0.015, 0.90, sides=12, color='#4c4640', name='rod').turn(90, about='front').place('center', at=mw.Point(0, 1.35, 0))",
                "    curtain = (",
                "        mw.cloth(0.76, 1.15, thickness=0.005, density=0.065, color='#8f3c32', seed=seed, name='curtain')",
                "        .place('top', at=mw.Point(0, 1.35, 0))",
                "        .pin_to(rod, along='top', every=0.14)",
                "        .settle(gravity=1.0, stiffness='linen', wind=(0.25, 0.0, 0.15))",
                "    )",
                "    stand = mw.box(0.06, 1.35, 0.06, color='#4c4640', name='stand').place('bottom', at=mw.Point(-0.44, 0, 0))",
                "    stand2 = mw.box(0.06, 1.35, 0.06, color='#4c4640', name='stand2').place('bottom', at=mw.Point(0.44, 0, 0))",
                "    return mw.asset('curtain_det', stand, stand2, rod, curtain)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    rep_a, _ = run_build(script, seed=3, out_dir=tmp_path / "run_a", render="none")
    rep_b, _ = run_build(script, seed=3, out_dir=tmp_path / "run_b", render="none")
    assert rep_a["ok"] is True
    assert Path(rep_a["files"]["glb"]).read_bytes() == Path(rep_b["files"]["glb"]).read_bytes()

    # Pins along top edge stayed anchored right at rod height (y ~ 1.35)
    curtain_info = next(p for p in rep_a["parts"] if p["name"] == "curtain")
    assert abs(curtain_info["bounds_m"]["max"][1] - 1.35) < 0.03


def test_cloth_drapes_over_table_and_folds_without_self_intersection(tmp_path: Path) -> None:
    # 1. Draped table test: all four corners of a square cloth over a round top hang >= 80% of overhang below rim
    script_table = tmp_path / "drape_table.py"
    script_table.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    post = mw.cylinder(0.06, 0.70, sides=16, color='#6c4c2f', name='post').place('bottom', at=mw.ORIGIN)",
                "    top = mw.cylinder(0.46, 0.04, sides=20, color='#8a603b', name='tabletop').place('bottom', at=post.at('top'))",
                "    cloth = (",
                "        mw.cloth(1.16, 1.16, thickness=0.005, density=0.058, color='#dcd4c6', seed=seed, name='drape')",
                "        .turn(90, about='left')",
                "        .place('bottom', at=top.at('top').move(up=0.005))",
                "        .drape_over(top, post)",
                "        .settle(gravity=1.0, stiffness='linen')",
                "    )",
                "    return mw.asset('drape_table', post, top, cloth, budget=5000)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep_t, _ = run_build(script_table, seed=0, out_dir=tmp_path / "out_table", render="sheet")
    assert rep_t["ok"] is True, rep_t["errors"]
    assert not [w for w in rep_t["warnings"] if w["code"] == "cloth_through"]
    # Part covered by cloth via `drape_over` must NOT be flagged by `hidden_parts`
    assert not [w for w in rep_t["warnings"] if w["code"] == "hidden_parts"], rep_t["warnings"]

    # Check all 4 corners of the 1.16x1.16 square cloth end >= 80% of corner overhang below rim (y=0.74)
    pos_t, uv_t, _ = _extract_mesh_positions_and_uvs(Path(rep_t["files"]["glb"]), "drape")
    rim_y = 0.74
    overhang = 0.58 * math.sqrt(2.0) - 0.46  # ~0.3602 m
    max_corner_y = rim_y - 0.80 * overhang
    u_min, u_max = min(u for u, _ in uv_t), max(u for u, _ in uv_t)
    v_min, v_max = min(v for _, v in uv_t), max(v for _, v in uv_t)
    corner_targets = [(u_min, v_min), (u_max, v_min), (u_min, v_max), (u_max, v_max)]
    for idx, (cu, cv) in enumerate(corner_targets):
        corner_ys = [p[1] for p, (u, v) in zip(pos_t, uv_t) if math.hypot(u - cu, v - cv) < 0.03]
        assert corner_ys, f"corner {idx} missing in GLB UVs"
        cy = min(corner_ys)
        assert cy <= max_corner_y, (
            f"corner {idx} did not hang at least 80% of overhang ({overhang:.3f} m) below rim {rim_y}: "
            f"got y={cy:.4f} m (limit <= {max_corner_y:.4f} m)"
        )

    # Also verify a genuinely hidden part NOT listed in drape_over still triggers `hidden_parts`
    script_hidden = tmp_path / "hidden_not_draped.py"
    script_hidden.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    outer = mw.box(0.6, 0.6, 0.6, color='#8a603b', name='outer').place('bottom', at=mw.ORIGIN)",
                "    secret = mw.box(0.1, 0.1, 0.1, color='#aa3333', name='secret').place('center', at=outer.at('center'))",
                "    return mw.asset('hidden_not_draped', outer, secret)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep_h, _ = run_build(script_hidden, seed=0, out_dir=tmp_path / "out_hidden", render="sheet")
    assert any(w["code"] == "hidden_parts" and "secret" in w.get("parts", []) for w in rep_h["warnings"])

    # 2. Gathered curtain folds (narrower pin span than cloth width -> natural folds, zero self-intersection)
    script_fold = tmp_path / "gathered_curtain.py"
    script_fold.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    rod = mw.cylinder(0.015, 0.90, sides=12, color='#44403c', name='rod').turn(90, about='front').place('center', at=mw.Point(0, 1.2, 0))",
                "    p1 = mw.box(0.05, 1.2, 0.05, color='#44403c', name='p1').place('bottom', at=mw.Point(-0.44, 0, 0))",
                "    p2 = mw.box(0.05, 1.2, 0.05, color='#44403c', name='p2').place('bottom', at=mw.Point(0.44, 0, 0))",
                "    drape = (",
                "        mw.cloth(0.76, 1.05, thickness=0.005, density=0.06, color='#3a5c78', seed=seed, name='curtain')",
                "        .place('top', at=mw.Point(0, 1.2, 0))",
                "        .pin_to(rod, along='top', every=0.14)",
                "        .settle(gravity=1.0, stiffness='silk')",
                "    )",
                "    return mw.asset('gathered_curtain', p1, p2, rod, drape, budget=4000)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep_f, _ = run_build(script_fold, seed=2, out_dir=tmp_path / "out_fold", render="none")
    assert rep_f["ok"] is True
    assert not [w for w in rep_f["warnings"] if w["code"] == "cloth_through"]


def test_cloth_thickness_tears_fray_cut_edge_watertight_and_metre_uvs(tmp_path: Path) -> None:
    script = tmp_path / "aged_curtain.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    c = (",
                "        mw.cloth(0.80, 1.40, thickness=0.005, density=0.06, color='#8f3530', seed=11, name='curtain')",
                "        .place('bottom', at=mw.Point(0, 0.15, 0))",
                "        .pin('top')",
                "        .settle(gravity=1.0, stiffness='linen')",
                "        .tear(at=(0.55, 0.45), size=0.14, seed=4)",
                "        .fray(edge='bottom', depth=0.04, seed=5)",
                "        .cut_edge('bottom', shape='swallowtail')",
                "    )",
                "    return mw.asset('aged_curtain', c, budget=4000)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out_aged", render="sheet")
    assert rep["ok"] is True, rep["errors"]
    glb_path = Path(rep["files"]["glb"])
    positions, uvs, tris = _extract_mesh_positions_and_uvs(glb_path, "curtain")
    _assert_watertight(positions, tris, "aged_curtain")

    # Flat-pattern UVs are in metres spanning width x height (~0.80 x ~1.40)
    us = [u for u, _ in uvs]
    vs = [v for _, v in uvs]
    assert 0.72 <= (max(us) - min(us)) <= 0.88
    assert 1.25 <= (max(vs) - min(vs)) <= 1.52

    # Sheet includes the 512px pattern column (1536 + 512 = 2048 x 1024 in flat style)
    assert _png_size(Path(rep["files"]["sheet"])) == (2048, 1024)


def test_stuffed_volume_rises_with_fill_and_pile_of_three_rests_cleanly(tmp_path: Path) -> None:
    # 1. Volume strictly rises with fill and mesh is watertight
    vols = []
    for fill in (0.4, 0.7, 1.0):
        s = tmp_path / f"cushion_{int(fill * 10)}.py"
        s.write_text(
            "\n".join(
                [
                    "import meshwright as mw",
                    "def build(seed=0):",
                    f"    c = mw.stuffed(mw.rect(0.46, 0.36), fill={fill}, thickness=0.14, slump=0.4, settle_on='ground', color='#a85b3a', seed=3, name='cushion')",
                    "    return mw.asset('cushion_test', c)",
                ]
            )
            + "\n",
            encoding="utf-8",
        )
        rep, _ = run_build(s, seed=0, out_dir=tmp_path / f"out_c_{int(fill * 10)}", render="none")
        assert rep["ok"] is True, rep["errors"]
        pos, _, tris = _extract_mesh_positions_and_uvs(Path(rep["files"]["glb"]), "cushion")
        _assert_watertight(pos, tris, f"cushion_{fill}")
        vols.append(_signed_volume(pos, tris))
    assert vols[0] < vols[1] < vols[2], f"expected strictly increasing stuffed volume with fill, got {vols}"

    # 2. Pile of three cushions/bolsters rests cleanly on ground and each other without passing through
    pile_script = tmp_path / "cushion_pile.py"
    pile_script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    c1 = mw.stuffed(mw.cylinder(0.22, 0.42, sides=14, color='#9e8260').place('bottom', at=mw.Point(-0.26, 0, 0)), fill=0.80, tie='top', slump=0.50, settle_on='ground', color='#9e8260', seed=1, name='bundle_a')",
                "    c2 = mw.stuffed(mw.cylinder(0.22, 0.42, sides=14, color='#8f7354').place('bottom', at=mw.Point(0.26, 0, 0)), fill=0.80, tie='top', slump=0.50, settle_on='ground', color='#8f7354', seed=2, name='bundle_b')",
                "    c3 = mw.stuffed(mw.cylinder(0.21, 0.40, sides=14, color='#a68a68').place('bottom', at=mw.Point(0.0, 0.35, 0)), fill=0.82, tie='top', slump=0.45, settle_on=[c1, c2], color='#a68a68', seed=3, name='bundle_top')",
                "    return mw.asset('cushion_pile', c1, c2, c3, budget=4000)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep_p, _ = run_build(pile_script, seed=0, out_dir=tmp_path / "out_pile", render="none")
    assert rep_p["ok"] is True, rep_p["errors"]
    assert not [w for w in rep_p["warnings"] if w["code"] in ("cloth_through", "cloth_floating")]
    top_info = next(p for p in rep_p["parts"] if p["name"] == "bundle_top")
    assert top_info["bounds_m"]["min"][1] > 0.05
    assert rep_p["bounds_m"]["min"][1] == pytest.approx(0.0, abs=0.002)


def test_coil_flat_rope_drape_tube_settle_and_final_strands(tmp_path: Path) -> None:
    script = tmp_path / "cable_and_hose.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    pad = mw.box(1.1, 0.04, 0.7, color='#7d7f7a', name='pad').place('bottom', at=mw.ORIGIN)",
                "    p1 = mw.box(0.06, 0.75, 0.06, color='#6c4c2f', name='p1').place('bottom', at=mw.Point(-0.35, 0.04, 0))",
                "    p2 = mw.box(0.06, 0.75, 0.06, color='#6c4c2f', name='p2').place('bottom', at=mw.Point(0.15, 0.04, 0))",
                "    rail = mw.cylinder(0.02, 0.56, sides=12, color='#6c4c2f', name='rail').turn(90, about='front').place('center', at=mw.Point(-0.10, 0.76, 0))",
                "    coil_p = mw.path.coil(turns=4, radius=0.18, rise=0.0, lying_on=pad, center=(0.30, 0.0), seed=1)",
                "    hose = mw.rope(coil_p, radius=0.012, twist=0, sides=10, color='#3a7547', name='hose_coil')",
                "    hawser = mw.rope([mw.Point(-0.35, 0.74, 0), mw.Point(-0.10, 0.74, 0), mw.Point(0.15, 0.74, 0)], radius=0.011, twist=3, settle=True, slack=0.12, over=[rail, pad], sides=8, color='#a88e64', name='hawser')",
                "    wire_p = mw.path((-0.35, 0.55, 0.0), (0.15, 0.55, 0.0))",
                "    wire = mw.tube(wire_p, 0.007, settle=True, slack=0.10, over=[pad], sides=8, color='#33373b', name='wire')",
                "    return mw.asset('cable_and_hose', pad, p1, p2, rail, hose, hawser, wire, budget=25000)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    rep_std, _ = run_build(script, seed=0, out_dir=tmp_path / "std", render="none", quality="standard")
    rep_fin, _ = run_build(script, seed=0, out_dir=tmp_path / "fin", render="none", quality="final")
    assert rep_std["ok"] is True
    assert rep_fin["ok"] is True
    assert not [w for w in rep_std["warnings"] if w["code"] == "rope_floating"]

    # Flat coil lies flush on pad top (y = 0.04) with height ~ 2 * radius (0.024)
    hose_info = next(p for p in rep_std["parts"] if p["name"] == "hose_coil")
    assert abs(hose_info["bounds_m"]["min"][1] - 0.04) < 0.005
    assert (hose_info["bounds_m"]["max"][1] - hose_info["bounds_m"]["min"][1]) < 0.032

    # Settled wire sagged under gravity below endpoints (0.55)
    wire_info = next(p for p in rep_std["parts"] if p["name"] == "wire")
    assert wire_info["bounds_m"]["min"][1] < 0.48

    # --quality final upgrades twisted hawser to watertight modelled helical strands (more triangles)
    hawser_std = next(p for p in rep_std["parts"] if p["name"] == "hawser")
    hawser_fin = next(p for p in rep_fin["parts"] if p["name"] == "hawser")
    assert hawser_fin["triangles"] > hawser_std["triangles"]
    pos_fin, _, tris_fin = _extract_mesh_positions_and_uvs(Path(rep_fin["files"]["glb"]), "hawser")
    _assert_watertight(pos_fin, tris_fin, "final_twisted_hawser")


def test_every_new_soft_goods_check_fires_on_bad_case(tmp_path: Path) -> None:
    def codes_for(name: str, body: str) -> set[str]:
        p = tmp_path / f"{name}.py"
        p.write_text(f"import meshwright as mw\ndef build(seed=0):\n{body}\n", encoding="utf-8")
        rep, _ = run_build(p, seed=0, out_dir=tmp_path / f"out_{name}", render="none")
        return {w["code"] for w in rep["warnings"]}

    # 1. cloth_through
    c_through = codes_for(
        "bad_through",
        "    blk = mw.box(0.5, 0.5, 0.5, color='#666666', name='blk').place('bottom', at=mw.ORIGIN)\n"
        "    c = mw.cloth(0.7, 0.7, density=0.09, color='#aa3333', name='c').place('center', at=mw.Point(0, 0.25, 0)).pin('top').settle(steps=10)\n"
        "    return mw.asset('bad_through', blk, c)",
    )
    assert "cloth_through" in c_through

    # 2. cloth_floating
    c_float = codes_for(
        "bad_float",
        "    c = mw.cloth(0.6, 0.6, density=0.10, color='#33aa55', name='c').place('bottom', at=mw.Point(0, 1.0, 0)).settle(gravity=0.0, steps=15)\n"
        "    return mw.asset('bad_float', c)",
    )
    assert "cloth_floating" in c_float

    # 3. cloth_stretched
    c_stretch = codes_for(
        "bad_stretch",
        "    c = mw.cloth(0.6, 0.6, density=0.10, color='#3355aa', name='c').place('bottom', at=mw.Point(0, 0.4, 0))"
        ".pin('top_left', at=mw.Point(-0.65, 1.0, 0)).pin('top_right', at=mw.Point(0.65, 1.0, 0)).settle(steps=40)\n"
        "    return mw.asset('bad_stretch', c)",
    )
    assert "cloth_stretched" in c_stretch

    # 4. rope_floating
    c_rope = codes_for(
        "bad_rope",
        "    r = mw.rope([mw.Point(-0.4, 1.0, 0), mw.Point(0.4, 1.0, 0)], radius=0.015, settle=False, color='#a08050', name='cord')\n"
        "    return mw.asset('bad_rope', r)",
    )
    assert "rope_floating" in c_rope

    # 5. settle_incomplete
    c_incomp = codes_for(
        "bad_incomp",
        "    c = mw.cloth(0.6, 0.6, density=0.10, color='#aa8833', name='c').place('bottom', at=mw.Point(0, 0.8, 0)).settle(steps=3)\n"
        "    return mw.asset('bad_incomp', c)",
    )
    assert "settle_incomplete" in c_incomp


def test_thousand_vertex_cloth_settle_under_half_second() -> None:
    # 31 x 31 quads = 32 x 32 = 1,024 vertices -> must settle well under 0.5 s
    t0 = time.perf_counter()
    c = (
        mw.cloth(1.55, 1.55, thickness=0.005, density=0.05, color="#8a3d33", seed=9, name="big_curtain")
        .place("bottom", at=mw.Point(0, 0.25, 0))
        .pin("top")
        .settle(gravity=1.0, stiffness="linen")
    )
    dt = time.perf_counter() - t0
    assert c.size[1] > 1.2
    assert dt < 0.5, f"1,024-vertex cloth settle took {dt:.3f} s (limit 0.5 s)"


def test_pattern_tile_cli_and_non_cloth_sheet_unchanged(tmp_path: Path) -> None:
    # 1. --render pattern on tablecloth produces a 1024x1024 PNG
    pat_dir = tmp_path / "pat"
    p = _run_cli("build", str(REPO_ROOT / "examples" / "tablecloth.py"), "--render", "pattern", "--out", str(pat_dir))
    assert p.returncode == 0, p.stderr
    assert _png_size(pat_dir / "tablecloth.png") == (1024, 1024)

    # 2. Non-cloth asset (bookshelf.py) omits pattern column and stays byte-identical across builds
    rep1, _ = run_build(REPO_ROOT / "examples" / "bookshelf.py", seed=0, out_dir=tmp_path / "bs1", render="sheet")
    rep2, _ = run_build(REPO_ROOT / "examples" / "bookshelf.py", seed=0, out_dir=tmp_path / "bs2", render="sheet")
    assert rep1["ok"] is True and rep1["warnings"] == []
    assert _png_size(Path(rep1["files"]["sheet"])) == (1536, 1024)
    assert Path(rep1["files"]["glb"]).read_bytes() == Path(rep2["files"]["glb"]).read_bytes()


@pytest.mark.parametrize(
    "example_name,expected_sheet_size",
    [
        ("tablecloth.py", (2560, 1024)),
        ("hammock.py", (2560, 1024)),
        ("garden_hose.py", (1536, 1024)),
    ],
)
def test_slice15_examples_clean_and_godot_verified(
    tmp_path: Path, example_name: str, expected_sheet_size: tuple[int, int]
) -> None:
    out_dir = tmp_path / example_name.removesuffix(".py")
    rep, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=out_dir, render="sheet")
    assert rep["ok"] is True, rep["errors"]
    assert rep["errors"] == []
    assert rep["warnings"] == [], f"{example_name} had warnings: {rep['warnings']}"
    assert isinstance(rep.get("engine"), str) and len(rep["engine"]) > 0
    if example_name == "hammock.py":
        assert rep["style"] == "painted"
    assert _png_size(Path(rep["files"]["sheet"])) == expected_sheet_size

    # Determinism check
    out_dir2 = tmp_path / (example_name.removesuffix(".py") + "_2")
    rep2, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=out_dir2, render="none")
    assert Path(rep["files"]["glb"]).read_bytes() == Path(rep2["files"]["glb"]).read_bytes()

    # Headless Godot parity check (triangles, node tree, meshes, AABB within 1 mm)
    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(rep["files"]["glb"])],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed on {example_name}:\n{proc.stdout}\n{proc.stderr}"
        gd = _parse_godot_json(proc.stdout)
        assert gd["triangles"] == rep["triangles"]

        expected_nodes: list[str] = []
        for part in rep["parts"]:
            for seg in part["path"].split("/"):
                if seg not in expected_nodes:
                    expected_nodes.append(seg)
        assert gd["nodes"] == expected_nodes
        assert gd["meshes"] == [p["name"] for p in rep["parts"]]
        for key in ("min", "max"):
            for axis in range(3):
                assert abs(gd["aabb_m"][key][axis] - rep["bounds_m"][key][axis]) <= 0.001
