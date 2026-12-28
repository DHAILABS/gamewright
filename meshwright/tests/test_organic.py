"""Tests for Slice 20: blended implicit shapes (mw.blob), Catmull-Clark subdivision with creases
(mw.cage, subdivide_smooth), quad remeshing (remesh), examples/toad.py, examples/bread_loaf.py,
and headless Godot 4 verification."""

from __future__ import annotations

import json
import math
import shutil
import struct
import subprocess
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._library import search_library
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
TOOLS_DIR = REPO_ROOT / "tools"
GODOT_BIN = shutil.which("godot")


def _glb_mesh_volume_and_tris(glb_path: Path) -> tuple[float, int]:
    """Read raw POSITION + indices from a GLB and compute total signed volume and triangle count."""
    raw = glb_path.read_bytes()
    assert raw[:4] == b"glTF"
    json_len = struct.unpack_from("<I", raw, 12)[0]
    gltf = json.loads(raw[20 : 20 + json_len].decode("utf-8"))
    bin_off = 20 + json_len
    bin_chunk_len = struct.unpack_from("<I", raw, bin_off)[0]
    bin_data = raw[bin_off + 8 : bin_off + 8 + bin_chunk_len]

    accessors = gltf["accessors"]
    views = gltf["bufferViews"]

    def read_positions(acc_idx: int) -> list[tuple[float, float, float]]:
        acc = accessors[acc_idx]
        bv = views[acc["bufferView"]]
        off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        stride = bv.get("byteStride", 12)
        out = []
        for i in range(acc["count"]):
            x, y, z = struct.unpack_from("<fff", bin_data, off + i * stride)
            out.append((x, y, z))
        return out

    def read_indices(acc_idx: int) -> list[int]:
        acc = accessors[acc_idx]
        bv = views[acc["bufferView"]]
        off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        ctype = acc["componentType"]
        fmt = "<H" if ctype == 5123 else "<I"
        step = 2 if ctype == 5123 else 4
        return [struct.unpack_from(fmt, bin_data, off + i * step)[0] for i in range(acc["count"])]

    total_vol = 0.0
    total_tris = 0
    for mesh in gltf.get("meshes", []):
        for prim in mesh.get("primitives", []):
            pos = read_positions(prim["attributes"]["POSITION"])
            if "indices" in prim:
                idxs = read_indices(prim["indices"])
            else:
                idxs = list(range(len(pos)))
            for i in range(0, len(idxs), 3):
                ax, ay, az = pos[idxs[i]]
                bx, by, bz = pos[idxs[i + 1]]
                cx, cy, cz = pos[idxs[i + 2]]
                cross_x = by * cz - bz * cy
                cross_y = bz * cx - bx * cz
                cross_z = bx * cy - by * cx
                total_vol += (ax * cross_x + ay * cross_y + az * cross_z) / 6.0
                total_tris += 1
    return total_vol, total_tris


def test_blob_api_all_shapes_volume_sharp_vs_smooth_and_noise(tmp_path: Path) -> None:
    # Exact brief-style snippet runs cleanly out of the box (even without explicit color=)
    brief_body = mw.blob(
        mw.ellipsoid(0.16, 0.10, 0.13).move(up=0.08),
        mw.capsule((0.08, 0.05, 0.06), (0.14, 0.01, 0.10), radius=0.025),
        mw.sphere(0.03).move(left=0.05, up=0.15, front=0.08),
        blend=0.03,
        minus=[mw.sphere(0.02).move(up=0.16, front=0.11)],
        detail=0.010,
    )
    assert brief_body.size[0] > 0.25

    # Tapered path capsule, rounded box, torus, cone + all 4 noise kinds + budget reduction
    p_curve = mw.path((0.0, 0.02, 0.0), (0.05, 0.06, 0.04), (0.10, 0.02, 0.08))
    combo = mw.blob(
        mw.sphere(0.08).move(up=0.08),
        mw.capsule(p_curve, radius=0.025, end_radius=0.012),
        mw.rounded_box(0.08, 0.06, 0.08, radius=0.015).move(up=0.04, back=0.06),
        mw.torus(0.06, 0.018, about="up").move(up=0.03),
        mw.cone(0.05, 0.09, top_radius=0.01, round=0.005).move(up=0.14),
        blend=0.015,
        detail=0.009,
        budget=800,
        noise=0.003,
        noise_scale=0.04,
        noise_kind="cellular",
        color="#6a7d4a",
        name="combo_blob",
    ).place("bottom", at=mw.ORIGIN)
    assert combo.size[1] > 0.15

    # Sphere volume within 2% of exact analytic volume via exported GLB
    script_path = tmp_path / "sph_vol.py"
    script_path.write_text(
        """
import meshwright as mw
def build(seed=0):
    s = mw.blob(mw.sphere(0.12), detail=0.008, color="#7a8c5a", name="sph").place("bottom", at=mw.ORIGIN)
    return mw.asset("sph_vol", s, style="flat")
""",
        encoding="utf-8",
    )
    res, _ = run_build(script_path, out_dir=tmp_path / "out_sph", render="none")
    assert res["ok"] is True
    vol, tris = _glb_mesh_volume_and_tris(Path(res["files"]["glb"]))
    ref_vol = (4.0 / 3.0) * math.pi * (0.12**3)
    assert tris > 200
    assert abs(vol - ref_vol) / ref_vol < 0.02, f"vol={vol:.6f} vs ref={ref_vol:.6f}"


def test_subdivide_smooth_cage_creases_and_remesh_quads() -> None:
    # Box cage with divisions=(1,1,1) + taper + hard bottom crease: bottom stays pinned while top rounds
    cap_cage = mw.cage(0.28, 0.12, 0.28, divisions=(1, 1, 1), taper=0.6, color="#c84b3a", name="cap")
    assert cap_cage.quad_count == 6
    assert cap_cage.quad_ratio == 1.0

    cap_sub = cap_cage.subdivide_smooth(levels=2, crease={"bottom": 1.0})
    assert cap_sub.quad_ratio == 1.0
    assert cap_sub.quad_count == 6 * 16
    assert abs(cap_sub.bounds[0].y - cap_cage.bounds[0].y) < 1e-4
    assert cap_sub.bounds[1].y < cap_cage.bounds[1].y - 0.005

    # Divided box cage (2x2x2) has 24 quads
    div_cage = mw.cage(0.28, 0.12, 0.28, divisions=(2, 2, 2), taper=0.6, color="#c84b3a", name="cap2")
    assert div_cage.quad_count == 24
    assert div_cage.subdivide_smooth(levels=2, crease={"bottom": 1.0}).quad_count == 24 * 16

    # Explicit polygon cage
    verts = [
        (-0.1, 0.0, -0.1), (0.1, 0.0, -0.1), (0.1, 0.0, 0.1), (-0.1, 0.0, 0.1),
        (-0.06, 0.12, -0.06), (0.06, 0.12, -0.06), (0.06, 0.12, 0.06), (-0.06, 0.12, 0.06),
    ]
    faces = [
        [0, 3, 2, 1], [4, 5, 6, 7],
        [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7],
    ]
    custom_cage = mw.cage(verts, faces, color="#c84b3a", name="dome").subdivide_smooth(
        levels=2, crease={"bottom": 1.0}
    )
    assert custom_cage.quad_ratio == 1.0
    assert custom_cage.quad_count == 96

    # Quad remesh on a blended blob -> mostly quads (>= 85%) and chains into subdivide_smooth
    b = mw.blob(
        mw.ellipsoid(0.12, 0.08, 0.10),
        mw.sphere(0.055).move(front=0.09, up=0.02),
        blend=0.025,
        detail=0.01,
        color="#6a7d4a",
        name="org",
    )
    rem = b.remesh(target=400, quads=True)
    assert rem.quad_ratio >= 0.85, f"expected >= 85% quads, got {rem.quad_ratio:.2%}"
    assert 200 <= rem.face_count <= 700
    sub_rem = rem.subdivide_smooth(levels=1)
    assert sub_rem.quad_ratio == 1.0

    # Triangle-only remesh
    rem_tri = b.remesh(target=400, quads=False)
    assert rem_tri.quad_count == 0


def test_toad_example_realistic_painted_toon_timing_determinism_and_godot(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "toad.py"
    assert script.is_file()

    # 1. Default realistic build + timing (< 2.0 s for --render none)
    t0 = time.perf_counter()
    rep_real, _ = run_build(script, seed=0, out_dir=tmp_path / "toad_real", render="none")
    elapsed_real = time.perf_counter() - t0
    assert rep_real["ok"] is True, rep_real.get("errors")
    assert rep_real["warnings"] == [], rep_real["warnings"]
    assert "rig" in rep_real and rep_real["rig"]["skeletons"]
    body_rig = [p for p in rep_real["rig"]["parts"] if p["binding"] == "skinned"]
    assert len(body_rig) >= 1, f"expected skinned toad body in rig report: {rep_real['rig']}"

    # Determinism check; also the second timing (best of the two builds, same limit, so load from
    # other test workers or builders on a shared machine does not fail a fast build)
    t0 = time.perf_counter()
    rep_real_2, _ = run_build(script, seed=0, out_dir=tmp_path / "toad_real_2", render="none")
    elapsed_real = min(elapsed_real, time.perf_counter() - t0)
    if elapsed_real >= 2.0:  # a third try only when both were slow: best of 3, same limit
        t0 = time.perf_counter()
        run_build(script, seed=0, out_dir=tmp_path / "toad_real_3", render="none")
        elapsed_real = min(elapsed_real, time.perf_counter() - t0)
    assert elapsed_real < 2.0, f"toad realistic build took {elapsed_real:.2f}s (best of 3; limit 2.0s)"
    assert Path(rep_real["files"]["glb"]).read_bytes() == Path(rep_real_2["files"]["glb"]).read_bytes()

    # 2. Painted style
    rep_painted, _ = run_build(
        script, seed=0, out_dir=tmp_path / "toad_painted", style="painted", render="none"
    )
    assert rep_painted["ok"] is True, rep_painted.get("errors")
    assert rep_painted["warnings"] == [], rep_painted["warnings"]

    # 3. Toon style
    rep_toon, _ = run_build(
        script, seed=0, out_dir=tmp_path / "toad_toon", style="toon", render="none"
    )
    assert rep_toon["ok"] is True, rep_toon.get("errors")
    assert rep_toon["warnings"] == [], rep_toon["warnings"]

    # 4. Headless Godot 4 verification (mesh + skeleton + idle clip)
    if GODOT_BIN is not None:
        for glb_path in [Path(rep_real["files"]["glb"]), Path(rep_painted["files"]["glb"])]:
            proc = subprocess.run(
                [GODOT_BIN, "--headless", "--script", str(TOOLS_DIR / "godot_skel_check.gd"), "--", str(glb_path)],
                capture_output=True,
                text=True,
                timeout=45,
            )
            assert proc.returncode == 0, f"godot_skel_check failed on {glb_path}: {proc.stdout}\n{proc.stderr}"
        toon_proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(TOOLS_DIR / "godot_toon_check.gd"), "--", str(rep_toon["files"]["glb"])],
            capture_output=True,
            text=True,
            timeout=45,
        )
        assert toon_proc.returncode == 0, f"godot_toon_check failed: {toon_proc.stdout}\n{toon_proc.stderr}"


def test_bread_loaf_example_determinism_and_godot(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "bread_loaf.py"
    assert script.is_file()

    rep1, _ = run_build(script, seed=0, out_dir=tmp_path / "loaf1", render="none")
    assert rep1["ok"] is True, rep1.get("errors")
    assert rep1["warnings"] == [], rep1["warnings"]

    rep2, _ = run_build(script, seed=0, out_dir=tmp_path / "loaf2", render="none")
    assert Path(rep1["files"]["glb"]).read_bytes() == Path(rep2["files"]["glb"]).read_bytes()

    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(TOOLS_DIR / "godot_check.gd"), "--", str(rep1["files"]["glb"])],
            capture_output=True,
            text=True,
            timeout=45,
        )
        assert proc.returncode == 0, f"godot_check failed: {proc.stdout}\n{proc.stderr}"


def test_slice20_seed_library_entries_searchable(tmp_path: Path) -> None:
    lib_dir = REPO_ROOT / "library"
    for query, expected in [("toad", "toad"), ("mushroom", "toad"), ("bread", "bread_loaf"), ("loaf", "bread_loaf")]:
        res = search_library(query, library_dir=lib_dir)
        assert res["ok"] is True
        names = [h["name"] for h in res["results"]]
        assert expected in names, f"library search({query!r}) missing {expected!r}: got {names}"


def _decode_png_rgb(path: Path) -> tuple[int, int, bytes]:
    """Minimal stdlib PNG decoder (8-bit RGB or RGBA, non-interlaced) returning packed RGB rows."""
    import zlib

    raw = path.read_bytes()
    assert raw[:8] == b"\x89PNG\r\n\x1a\n"
    pos = 8
    width = height = color_type = 0
    idat = bytearray()
    while pos < len(raw):
        length = struct.unpack_from(">I", raw, pos)[0]
        ctype = raw[pos + 4 : pos + 8]
        chunk = raw[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            width, height, bit_depth, color_type = struct.unpack(">IIBB", chunk[:10])
            assert bit_depth == 8 and color_type in (2, 6), f"unsupported PNG {bit_depth}/{color_type}"
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break
    bpp = 3 if color_type == 2 else 4
    stride = width * bpp
    data = zlib.decompress(bytes(idat))
    out = bytearray(width * height * 3)
    prev = bytearray(stride)
    src = 0
    for y in range(height):
        flt = data[src]
        src += 1
        row = bytearray(data[src : src + stride])
        src += stride
        for i in range(stride):
            a = row[i - bpp] if i >= bpp else 0
            b = prev[i]
            if flt == 1:
                row[i] = (row[i] + a) & 0xFF
            elif flt == 2:
                row[i] = (row[i] + b) & 0xFF
            elif flt == 3:
                row[i] = (row[i] + ((a + b) >> 1)) & 0xFF
            elif flt == 4:
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                row[i] = (row[i] + (a if (pa <= pb and pa <= pc) else (b if pb <= pc else c))) & 0xFF
            elif flt != 0:
                raise AssertionError(f"unsupported PNG filter {flt}")
        prev = row
        for x in range(width):
            out[(y * width + x) * 3 : (y * width + x) * 3 + 3] = row[x * bpp : x * bpp + 3]
    return width, height, bytes(out)


def _parse_glb_chunks(glb_path: Path) -> tuple[dict, bytes]:
    raw = glb_path.read_bytes()
    assert raw[:4] == b"glTF"
    json_len = struct.unpack_from("<I", raw, 12)[0]
    gltf = json.loads(raw[20 : 20 + json_len].decode("utf-8"))
    bin_off = 20 + json_len
    bin_chunk_len = struct.unpack_from("<I", raw, bin_off)[0]
    bin_data = raw[bin_off + 8 : bin_off + 8 + bin_chunk_len]
    return gltf, bin_data


def _read_glb_vec3(gltf: dict, bin_data: bytes, acc_idx: int) -> list[tuple[float, float, float]]:
    acc = gltf["accessors"][acc_idx]
    count = acc["count"]
    if "bufferView" in acc:
        bv = gltf["bufferViews"][acc["bufferView"]]
        off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        stride = bv.get("byteStride", 12)
        out = [struct.unpack_from("<fff", bin_data, off + i * stride) for i in range(count)]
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
            pos = struct.unpack_from(f"<{ifmt}", bin_data, ioff + k * isz)[0]
            out[pos] = struct.unpack_from("<fff", bin_data, voff + k * 12)
    return out


def _read_glb_indices(gltf: dict, bin_data: bytes, acc_idx: int) -> list[int]:
    acc = gltf["accessors"][acc_idx]
    bv = gltf["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    ctype = acc["componentType"]
    fmt = "<H" if ctype == 5123 else "<I"
    step = 2 if ctype == 5123 else 4
    return [struct.unpack_from(fmt, bin_data, off + i * step)[0] for i in range(acc["count"])]


def _point_to_triangle_dist_sq(
    p: tuple[float, float, float],
    a: tuple[float, float, float],
    b: tuple[float, float, float],
    c: tuple[float, float, float],
) -> float:
    """Exact squared Euclidean distance from 3D point p to triangle (a, b, c) (Ericson, Real-Time Collision Detection)."""
    abx, aby, abz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
    acx, acy, acz = c[0] - a[0], c[1] - a[1], c[2] - a[2]
    apx, apy, apz = p[0] - a[0], p[1] - a[1], p[2] - a[2]

    d1 = abx * apx + aby * apy + abz * apz
    d2 = acx * apx + acy * apy + acz * apz
    if d1 <= 0.0 and d2 <= 0.0:
        return apx * apx + apy * apy + apz * apz

    bpx, bpy, bpz = p[0] - b[0], p[1] - b[1], p[2] - b[2]
    d3 = abx * bpx + aby * bpy + abz * bpz
    d4 = acx * bpx + acy * bpy + acz * bpz
    if d3 >= 0.0 and d4 <= d3:
        return bpx * bpx + bpy * bpy + bpz * bpz

    vc = d1 * d4 - d3 * d2
    if vc <= 0.0 and d1 >= 0.0 and d3 <= 0.0:
        v = d1 / (d1 - d3)
        qx, qy, qz = a[0] + v * abx, a[1] + v * aby, a[2] + v * abz
        return (p[0] - qx) ** 2 + (p[1] - qy) ** 2 + (p[2] - qz) ** 2

    cpx, cpy, cpz = p[0] - c[0], p[1] - c[1], p[2] - c[2]
    d5 = abx * cpx + aby * cpy + abz * cpz
    d6 = acx * cpx + acy * cpy + acz * cpz
    if d6 >= 0.0 and d5 <= d6:
        return cpx * cpx + cpy * cpy + cpz * cpz

    vb = d5 * d2 - d1 * d6
    if vb <= 0.0 and d2 >= 0.0 and d6 <= 0.0:
        w = d2 / (d2 - d6)
        qx, qy, qz = a[0] + w * acx, a[1] + w * acy, a[2] + w * acz
        return (p[0] - qx) ** 2 + (p[1] - qy) ** 2 + (p[2] - qz) ** 2

    va = d3 * d6 - d5 * d4
    if va <= 0.0 and (d4 - d3) >= 0.0 and (d5 - d6) >= 0.0:
        w = (d4 - d3) / ((d4 - d3) + (d5 - d6))
        qx = b[0] + w * (c[0] - b[0])
        qy = b[1] + w * (c[1] - b[1])
        qz = b[2] + w * (c[2] - b[2])
        return (p[0] - qx) ** 2 + (p[1] - qy) ** 2 + (p[2] - qz) ** 2

    denom = 1.0 / (va + vb + vc)
    v = vb * denom
    w = vc * denom
    qx = a[0] + abx * v + acx * w
    qy = a[1] + aby * v + acy * w
    qz = a[2] + abz * v + acz * w
    return (p[0] - qx) ** 2 + (p[1] - qy) ** 2 + (p[2] - qz) ** 2


def test_toad_cap_spots_conform_to_cap_surface(tmp_path: Path) -> None:
    """Every vertex of cap_spots must lie within 3.0 mm of the curved mushroom_cap surface."""
    script = REPO_ROOT / "examples" / "toad.py"
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "toad_spots", render="none")
    assert rep["ok"] is True, rep.get("errors")

    gltf, bin_data = _parse_glb_chunks(Path(rep["files"]["glb"]))
    mesh_by_name = {m["name"]: m for m in gltf["meshes"]}
    assert "mushroom_cap" in mesh_by_name and "cap_spots" in mesh_by_name

    cap_tris: list[tuple[tuple[float, float, float], tuple[float, float, float], tuple[float, float, float]]] = []
    for prim in mesh_by_name["mushroom_cap"]["primitives"]:
        pos = _read_glb_vec3(gltf, bin_data, prim["attributes"]["POSITION"])
        idxs = _read_glb_indices(gltf, bin_data, prim["indices"]) if "indices" in prim else list(range(len(pos)))
        for i in range(0, len(idxs), 3):
            cap_tris.append((pos[idxs[i]], pos[idxs[i + 1]], pos[idxs[i + 2]]))

    spot_verts_set: set[tuple[float, float, float]] = set()
    for prim in mesh_by_name["cap_spots"]["primitives"]:
        for v in _read_glb_vec3(gltf, bin_data, prim["attributes"]["POSITION"]):
            spot_verts_set.add((round(v[0], 6), round(v[1], 6), round(v[2], 6)))
    assert len(spot_verts_set) >= 100

    max_dist_m = 0.0
    for sv in spot_verts_set:
        best_d2 = min(_point_to_triangle_dist_sq(sv, a, b, c) for a, b, c in cap_tris)
        d = math.sqrt(best_d2)
        if d > max_dist_m:
            max_dist_m = d

    assert max_dist_m <= 0.0030, (
        f"cap_spots vertex stands {max_dist_m * 1000.0:.2f} mm off mushroom_cap surface (limit 3.0 mm)"
    )


def test_toad_throat_morph_silhouette_and_godot_blend_shape(tmp_path: Path) -> None:
    """Throat vocal-sac morph swells visibly in the idle filmstrip silhouette and exports cleanly to Godot 4."""
    script = REPO_ROOT / "examples" / "toad.py"
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "toad_morph", render="sheet")
    assert rep["ok"] is True, rep.get("errors")
    assert rep["warnings"] == [], rep["warnings"]

    # 1. Morph reported with >= 12 mm peak displacement
    morphs = rep.get("morphs", [])
    throat_m = [m for m in morphs if m["target"] == "throat_swell"]
    assert len(throat_m) == 1, f"expected throat_swell morph in report, got {morphs}"
    assert throat_m[0]["max_displacement_m"] >= 0.012

    # 2. Skinned GLB mesh carries throat_swell blend shape & idle clip drives weights channel
    glb_path = Path(rep["files"]["glb"])
    gltf, bin_data = _parse_glb_chunks(glb_path)
    sk_mesh = next(m for m in gltf["meshes"] if m["name"] == "toad_rig_mesh")
    assert sk_mesh["extras"]["targetNames"] == ["throat_swell"]
    assert sk_mesh["weights"] == [0.0]

    # Compute exact forward throat-region silhouette protrusion at peak (w=1.0) vs rest (w=0.0)
    rest_throat_max_z = -1e9
    peak_throat_max_z = -1e9
    for prim in sk_mesh["primitives"]:
        pos = _read_glb_vec3(gltf, bin_data, prim["attributes"]["POSITION"])
        deltas = _read_glb_vec3(gltf, bin_data, prim["targets"][0]["POSITION"])
        for (x, y, z), (dx, dy, dz) in zip(pos, deltas):
            # Throat region on the midline under the chin: below the snout (whose tip would otherwise
            # set the rest maximum, y <= 0.240), above the cap (y >= 0.195), and inside |x| <= 0.025
            # so the front toes (x >= 0.031) stay out of the box.
            if 0.195 <= y <= 0.240 and abs(x) <= 0.025 and z >= 0.045:
                rest_throat_max_z = max(rest_throat_max_z, z)
                peak_throat_max_z = max(peak_throat_max_z, z + dz)
    throat_protrusion_m = peak_throat_max_z - rest_throat_max_z
    assert throat_protrusion_m >= 0.012, (
        f"throat silhouette forward protrusion at peak is only {throat_protrusion_m * 1000.0:.2f} mm (need >= 12 mm)"
    )

    # 3. Rendered idle filmstrip silhouette diff between rest (t=0.00s) and peak (t=0.35s)
    film_path = Path(rep["files"]["films"]["idle"])
    assert film_path.is_file()
    w, h, rgb = _decode_png_rgb(film_path)
    # Top row: 8 side-view frames (t=0.00, 0.175, 0.35, ...); bottom row: 4 front-left frames (t=0.00, 0.35, 0.70, 1.05)
    # Compare the throat region in the bottom 3/4 row: frame 0 (t=0.00s rest) vs frame 1 (t=0.35s peak).
    fw = w // 4
    top_y = h // 3  # bottom row occupies lower 2/3 of filmstrip
    row_h = h - top_y

    def _fg_pixels_in_throat(frame_idx: int) -> set[tuple[int, int]]:
        x0 = frame_idx * fw
        # Crop centered on toad head/throat area (middle horizontal band, upper-middle vertical band)
        cx0 = x0 + int(fw * 0.22)
        cx1 = x0 + int(fw * 0.56)
        cy0 = top_y + int(row_h * 0.28)
        cy1 = top_y + int(row_h * 0.62)
        fg: set[tuple[int, int]] = set()
        for py in range(cy0, cy1):
            for px in range(cx0, cx1):
                o = (py * w + px) * 3
                r, g, b = rgb[o], rgb[o + 1], rgb[o + 2]
                # Green toad skin vs neutral grey background / red mushroom cap
                if g > r + 10 and g > b + 15:
                    fg.add((px - x0, py - top_y))
        return fg

    fg_rest = _fg_pixels_in_throat(0)
    fg_peak = _fg_pixels_in_throat(1)
    assert len(fg_rest) > 500 and len(fg_peak) > 500
    sym_diff = len(fg_rest ^ fg_peak)
    diff_ratio = sym_diff / max(1, len(fg_rest | fg_peak))
    assert diff_ratio >= 0.08, (
        f"throat region silhouette diff in idle filmstrip is only {diff_ratio:.3f} (need >= 0.08)"
    )

    # 4. Headless Godot 4 verifies blend shape + TYPE_BLEND_SHAPE animation track on skinned mesh
    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(TOOLS_DIR / "godot_game_check.gd"), "--", str(glb_path)],
            capture_output=True,
            text=True,
            timeout=45,
        )
        assert proc.returncode == 0, f"godot_game_check failed: {proc.stdout}\n{proc.stderr}"
        json_line = [ln for ln in proc.stdout.splitlines() if ln.strip().startswith("{")][-1]
        data = json.loads(json_line)
        assert data["ok"] is True
        assert any(
            bs["node"] == "toad_rig_mesh" and "throat_swell" in bs["names"]
            for bs in data["blend_shapes"]
        ), f"Godot missing throat_swell blend shape: {data['blend_shapes']}"
        assert any(
            tr["animation"] == "idle" and tr["track_path"].endswith(":throat_swell") and tr["key_count"] >= 4
            for tr in data["blend_shape_tracks"]
        ), f"Godot missing idle throat_swell blend shape track: {data['blend_shape_tracks']}"
