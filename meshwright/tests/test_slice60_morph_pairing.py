"""Slice 60: morph targets pair point for point on cages, subdivide_smooth, remesh, box cages,
copies, mirrors, and transforms — verified end-to-end through the exported GLB."""

from __future__ import annotations

import json
import math
import struct
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._model import build_asset_artifacts


def _read_glb_json_and_bin(data: bytes) -> tuple[dict, bytes]:
    magic, version, length = struct.unpack_from("<4sII", data, 0)
    assert magic == b"glTF" and version == 2 and length == len(data)
    offset = 12
    gltf = None
    bin_chunk = b""
    while offset < len(data):
        chunk_len, chunk_type = struct.unpack_from("<I4s", data, offset)
        offset += 8
        chunk = data[offset : offset + chunk_len]
        offset += chunk_len
        if chunk_type == b"JSON":
            gltf = json.loads(chunk.decode("utf-8"))
        elif chunk_type == b"BIN\x00":
            bin_chunk = chunk
    assert gltf is not None
    return gltf, bin_chunk


def _read_vec3_accessor(gltf: dict, bin_chunk: bytes, acc_idx: int) -> list[tuple[float, float, float]]:
    acc = gltf["accessors"][acc_idx]
    assert acc["type"] == "VEC3" and acc["componentType"] == 5126
    count = acc["count"]
    if "bufferView" in acc:
        bv = gltf["bufferViews"][acc["bufferView"]]
        start = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        stride = bv.get("byteStride", 12)
        out = [struct.unpack_from("<fff", bin_chunk, start + i * stride) for i in range(count)]
    else:
        out = [(0.0, 0.0, 0.0) for _ in range(count)]
    if "sparse" in acc:
        sp = acc["sparse"]
        sc = int(sp["count"])
        ii = sp["indices"]
        ibv = gltf["bufferViews"][ii["bufferView"]]
        ifmt, isz = ("H", 2) if ii["componentType"] == 5123 else ("I", 4)
        ioff = ibv.get("byteOffset", 0) + ii.get("byteOffset", 0)
        vi = sp["values"]
        vbv = gltf["bufferViews"][vi["bufferView"]]
        voff = vbv.get("byteOffset", 0) + vi.get("byteOffset", 0)
        for k in range(sc):
            pos = struct.unpack_from(f"<{ifmt}", bin_chunk, ioff + k * isz)[0]
            out[pos] = struct.unpack_from("<fff", bin_chunk, voff + k * 12)
    return out


def _cube_faces() -> list[list[int]]:
    return [
        [0, 1, 2, 3],
        [5, 4, 7, 6],
        [1, 5, 6, 2],
        [4, 0, 3, 7],
        [3, 2, 6, 7],
        [4, 5, 1, 0],
    ]


def _skewed_cube(sx: float, sz: float) -> list[tuple[float, float, float]]:
    return [
        (-0.5 - sx, 0.0, 0.5 + sz),
        (0.5 - sx, 0.0, 0.5 - sz),
        (0.5 + sx, 1.0, 0.5 - sz),
        (-0.5 + sx, 1.0, 0.5 + sz),
        (-0.5 - sx, 0.0, -0.5 + sz),
        (0.5 - sx, 0.0, -0.5 - sz),
        (0.5 + sx, 1.0, -0.5 - sz),
        (-0.5 + sx, 1.0, -0.5 + sz),
    ]


def _sculpted_body(twist: float, bx: float, bz: float, wy: float):
    rings, cols = 8, 12
    verts = []
    for r in range(rings):
        t = r / (rings - 1)
        y = t * 1.6
        prof = 0.25 + 0.20 * math.sin(math.pi * t)
        for c in range(cols):
            base_ang = 2.0 * math.pi * c / cols
            ang = base_ang + twist * (t - 0.5) + 0.12 * math.sin(2.0 * base_ang)
            rx = prof * (1.0 + bx * math.sin(math.pi * t))
            rz = prof * (1.0 + bz * math.cos(2.0 * math.pi * t))
            dy = wy * math.cos(2.0 * base_ang) * math.sin(math.pi * t)
            verts.append((rx * math.cos(ang), y + dy, rz * math.sin(ang)))
    bot = len(verts)
    verts.append((0.0, -0.05, 0.0))
    top = len(verts)
    verts.append((0.0, 1.65, 0.0))
    faces = []
    for r in range(rings - 1):
        for c in range(cols):
            c1 = (c + 1) % cols
            a = r * cols + c
            b = r * cols + c1
            d = (r + 1) * cols + c1
            e = (r + 1) * cols + c
            faces.append([a, e, d, b])
    for c in range(cols):
        c1 = (c + 1) % cols
        faces.append([bot, c, c1])
        tr = (rings - 1) * cols
        faces.append([top, tr + c1, tr + c])
    return verts, faces


def _dist(a: tuple[float, float, float], b: tuple[float, float, float]) -> float:
    return math.sqrt((a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2)


def test_glb_cage_morph_diagonal_flip_and_degenerate():
    faces = _cube_faces()
    v_base = _skewed_cube(-0.35, -0.25)
    v_flip = _skewed_cube(0.35, 0.25)
    v_deg = list(_skewed_cube(0.25, -0.15))
    v_deg[2] = v_deg[1]

    base = mw.cage(v_base, faces, color="#8a8a8a", name="cube")
    t_flip = mw.cage(v_flip, faces, color="#8a8a8a")
    t_deg = mw.cage(v_deg, faces, color="#8a8a8a")

    part = base.morph("flip", t_flip).morph("collapse", t_deg)
    asset = mw.asset("cage_morph", part)
    arts = build_asset_artifacts(asset, render="none")

    gltf, bin_chunk = _read_glb_json_and_bin(arts["glb"])
    prim = gltf["meshes"][0]["primitives"][0]
    assert gltf["accessors"][prim["indices"]]["count"] == 36
    positions = _read_vec3_accessor(gltf, bin_chunk, prim["attributes"]["POSITION"])
    d_flip = _read_vec3_accessor(gltf, bin_chunk, prim["targets"][0]["POSITION"])
    d_deg = _read_vec3_accessor(gltf, bin_chunk, prim["targets"][1]["POSITION"])
    assert len(positions) == len(d_flip) == len(d_deg)
    assert len(positions) >= 8

    # Match every GLB vertex to its unique base cage vertex index (all 8 base vertices are distinct).
    for i, pos in enumerate(positions):
        vi = min(range(len(v_base)), key=lambda idx: _dist(pos, v_base[idx]))
        assert _dist(pos, v_base[vi]) < 1e-6
        got_flip = (pos[0] + d_flip[i][0], pos[1] + d_flip[i][1], pos[2] + d_flip[i][2])
        got_deg = (pos[0] + d_deg[i][0], pos[1] + d_deg[i][1], pos[2] + d_deg[i][2])
        # f32 quantization in GLB is ~1e-6
        assert _dist(got_flip, v_flip[vi]) < 1e-5
        assert _dist(got_deg, v_deg[vi]) < 1e-5


def test_glb_subdivide_smooth_level2_morph_consistency():
    v0, faces = _sculpted_body(-0.35, 0.0, 0.0, -0.04)
    v1, _ = _sculpted_body(0.40, 0.35, -0.18, 0.07)
    v2, _ = _sculpted_body(0.15, -0.22, 0.32, -0.09)

    base = mw.cage(v0, faces, color="#908880", name="body").subdivide_smooth(levels=2)
    m1 = mw.cage(v1, faces, color="#908880").subdivide_smooth(levels=2)
    m2 = mw.cage(v2, faces, color="#908880").subdivide_smooth(levels=2)
    body = base.morph("a", m1).morph("b", m2)

    asset = mw.asset("subdiv_morph", body)
    arts = build_asset_artifacts(asset, render="none")

    gltf, bin_chunk = _read_glb_json_and_bin(arts["glb"])
    prim = gltf["meshes"][0]["primitives"][0]
    positions = _read_vec3_accessor(gltf, bin_chunk, prim["attributes"]["POSITION"])
    da = _read_vec3_accessor(gltf, bin_chunk, prim["targets"][0]["POSITION"])
    db = _read_vec3_accessor(gltf, bin_chunk, prim["targets"][1]["POSITION"])

    # Every corner at the same base position must have the EXACT same morph delta (no diagonal
    # swap tearing a shared vertex into two different target points!).
    by_pos: dict[tuple[int, int, int], tuple[tuple[float, float, float], tuple[float, float, float]]] = {}
    for pos, delta_a, delta_b in zip(positions, da, db):
        key = (round(pos[0] * 1e5), round(pos[1] * 1e5), round(pos[2] * 1e5))
        if key in by_pos:
            ref_a, ref_b = by_pos[key]
            assert _dist(delta_a, ref_a) < 1e-5, f"vertex tear on morph a at {pos}: {delta_a} vs {ref_a}"
            assert _dist(delta_b, ref_b) < 1e-5, f"vertex tear on morph b at {pos}: {delta_b} vs {ref_b}"
        else:
            by_pos[key] = (delta_a, delta_b)
    assert len(by_pos) > 1000


def test_python_cage_morph_layout_mismatch_error():
    faces = _cube_faces()
    v0 = _skewed_cube(-0.2, 0.1)
    base = mw.cage(v0, faces, color="#8a8a8a", name="c")
    bad_faces = [list(f) for f in faces]
    bad_faces[0] = [1, 2, 3, 0]
    other = mw.cage(v0, bad_faces, color="#8a8a8a")
    with pytest.raises(ValueError, match="face 0"):
        base.morph("bad", other)


def test_stock_humanoids_build_clean_under_clip_stretch_check(tmp_path: Path):
    from meshwright._runner import run_build

    root = Path(__file__).resolve().parents[1]
    for ex in ("rig_elf.py", "rig_troll.py"):
        rep, _ = run_build(root / "examples" / ex, seed=0, out_dir=tmp_path / Path(ex).stem, render="none")
        assert rep["ok"] is True, f"{ex}: {rep.get('errors')}"
        assert rep["warnings"] == [], f"{ex} warnings: {rep['warnings']}"
