"""Slice 21: editing parts of a part (selections, inset, extrude, bevel, loop cut, knife,
solidify, rivets along edges) and weighted normals, with the strongbox example."""

from __future__ import annotations

import json
import math
import shutil
import struct
import subprocess
import textwrap
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._library import search_library
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_BIN = shutil.which("godot")
GREY = "#8a8a8a"


# --------------------------------------------------------------------------------------------
# GLB helpers
# --------------------------------------------------------------------------------------------


def _glb(path: Path) -> tuple[dict, bytes]:
    raw = path.read_bytes()
    assert raw[:4] == b"glTF"
    jlen = struct.unpack_from("<I", raw, 12)[0]
    gltf = json.loads(raw[20 : 20 + jlen].decode("utf-8"))
    boff = 20 + jlen
    blen = struct.unpack_from("<I", raw, boff)[0]
    return gltf, raw[boff + 8 : boff + 8 + blen]


def _read(gltf: dict, bin_data: bytes, acc_idx: int) -> list:
    acc = gltf["accessors"][acc_idx]
    bv = gltf["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    ncomp = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[acc["type"]]
    ctype = acc["componentType"]
    fmt, size = {5126: ("f", 4), 5125: ("I", 4), 5123: ("H", 2), 5121: ("B", 1)}[ctype]
    stride = bv.get("byteStride", size * ncomp)
    out = []
    for i in range(acc["count"]):
        vals = struct.unpack_from("<" + fmt * ncomp, bin_data, off + i * stride)
        out.append(vals if ncomp > 1 else vals[0])
    return out


def _node_mesh(gltf: dict, name: str) -> dict:
    for node in gltf["nodes"]:
        if node.get("name") == name and "mesh" in node:
            return gltf["meshes"][node["mesh"]]
    raise AssertionError(f"no mesh node named {name!r}: {[n.get('name') for n in gltf['nodes']]}")


def _triangles(gltf: dict, bin_data: bytes, mesh: dict) -> list[dict]:
    """Every triangle of a mesh (all primitives): positions, normals, uvs, material."""
    tris = []
    for prim in mesh["primitives"]:
        attrs = prim["attributes"]
        pos = _read(gltf, bin_data, attrs["POSITION"])
        nrm = _read(gltf, bin_data, attrs["NORMAL"]) if "NORMAL" in attrs else None
        uv = _read(gltf, bin_data, attrs["TEXCOORD_0"]) if "TEXCOORD_0" in attrs else None
        idx = _read(gltf, bin_data, prim["indices"]) if "indices" in prim else list(range(len(pos)))
        for k in range(0, len(idx), 3):
            ii = idx[k : k + 3]
            tris.append(
                {
                    "p": [pos[i] for i in ii],
                    "n": [nrm[i] for i in ii] if nrm else None,
                    "uv": [uv[i] for i in ii] if uv else None,
                    "material": prim.get("material"),
                }
            )
    return tris


def _is_closed(tris: list[dict]) -> bool:
    """Welded by position, every directed edge has exactly one opposite edge."""
    keys: dict[tuple[int, int, int], int] = {}

    def vid(p: tuple[float, float, float]) -> int:
        k = (round(p[0] * 1e5), round(p[1] * 1e5), round(p[2] * 1e5))
        return keys.setdefault(k, len(keys))

    edges: dict[tuple[int, int], int] = {}
    for t in tris:
        a, b, c = (vid(p) for p in t["p"])
        if a == b or b == c or a == c:
            continue
        for e in ((a, b), (b, c), (c, a)):
            edges[e] = edges.get(e, 0) + 1
    return bool(edges) and all(n == 1 and edges.get((e[1], e[0])) == 1 for e, n in edges.items())


def _face_normal(t: dict) -> tuple[float, float, float, float]:
    (ax, ay, az), (bx, by, bz), (cx, cy, cz) = t["p"]
    ux, uy, uz = bx - ax, by - ay, bz - az
    vx, vy, vz = cx - ax, cy - ay, cz - az
    nx, ny, nz = uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx
    ln = math.sqrt(nx * nx + ny * ny + nz * nz)
    return (nx / ln, ny / ln, nz / ln, 0.5 * ln) if ln > 0 else (0.0, 0.0, 0.0, 0.0)


def _angle(a: tuple, b: tuple) -> float:
    la = math.sqrt(sum(x * x for x in a[:3]))
    lb = math.sqrt(sum(x * x for x in b[:3]))
    d = sum(x * y for x, y in zip(a[:3], b[:3])) / (la * lb)
    return math.degrees(math.acos(max(-1.0, min(1.0, d))))


def _build_snippet(tmp_path: Path, name: str, body: str, style: str = "realistic") -> tuple[dict, dict, bytes]:
    """Build `body` (lines defining `part`) as a one-part asset; return report and GLB."""
    script = tmp_path / f"{name}.py"
    script.write_text(
        "import meshwright as mw\n\n\ndef build(seed=0):\n"
        + textwrap.indent(textwrap.dedent(body), "    ")
        + f"\n    return mw.asset({name!r}, part.place('bottom', at=mw.ORIGIN), style={style!r})\n"
    )
    rep, _ = run_build(script, out_dir=tmp_path / f"out_{name}", render="none")
    assert rep["ok"] is True, rep.get("errors")
    gltf, bin_data = _glb(Path(rep["files"]["glb"]))
    return rep, gltf, bin_data


# --------------------------------------------------------------------------------------------
# Selections
# --------------------------------------------------------------------------------------------


def test_face_and_edge_selection_rules_combine_and_explain_errors() -> None:
    b = mw.box(0.4, 0.3, 0.2, color=GREY, name="b")
    assert isinstance(b.faces("top"), mw.Selection)
    assert b.faces("top").kind == "faces" and b.edges(sharper=30).kind == "edges"
    assert [len(b.faces(n)) for n in ("top", "bottom", "front", "back", "left", "right")] == [1] * 6
    assert len(b.faces("sides")) == 4 and len(b.faces("all")) == 6
    assert len(b.faces(facing="up")) == 1
    assert len(b.faces(facing="front", within=5)) == 1
    assert len(b.faces(facing="down")) == 1
    assert len(b.edges(sharper=30)) == 12
    assert len(b.edges(on="top")) == 4
    assert len(b.edges(sharper=30, along="left")) == 4
    assert len(b.edges(on="front", along="up")) == 2
    # Combining: either, but not, both.
    assert len(b.faces("top") | b.faces("front")) == 2
    assert len(b.faces("sides") - b.faces("front")) == 3
    assert len(b.faces("sides") & b.faces("front")) == 1
    assert len(b.edges(on="top") & b.edges(on="front")) == 1
    assert "2 faces of part" in repr(b.faces("top") | b.faces("front"))
    # Lathe rings by index, negative from the end.
    lt = mw.lathe([(0.1, 0), (0.12, 0.1), (0.1, 0.2)], sides=12, color=GREY, name="l")
    assert len(lt.edges(loop=1)) == 12 and len(lt.edges(loop=-1)) == 12
    # ... and of lofts, whose quads between unevenly scaled sections are not planar.
    lo = mw.loft(
        [mw.section((0, 0, 0), 0.1, 0.1), mw.section((0, 0.2, 0), 0.15, 0.1), mw.section((0, 0.4, 0), 0.08, 0.08)],
        sides=12, color=GREY, name="lo",
    )
    rings = [lo.edges(loop=i) for i in (0, 1, -1)]
    assert all(len(r) == 12 for r in rings)
    assert len(rings[0] & rings[1]) == 0
    with pytest.raises(ValueError, match="no closed edge loops"):
        b.edges(loop=0)
    # Errors say what went wrong.
    with pytest.raises(ValueError, match="no edge"):
        b.edges(sharper=100)
    with pytest.raises(ValueError, match="unknown face name"):
        b.faces("upwards")
    other = mw.box(0.1, 0.1, 0.1, color=GREY, name="other")
    with pytest.raises(ValueError, match="another part"):
        b.inset(other.faces("top"), 0.01)
    with pytest.raises(ValueError):
        b.faces("top") | b.edges(on="top")


def test_selection_survives_later_edits_and_new_selects_last_made_faces() -> None:
    b = mw.box(0.4, 0.3, 0.2, color=GREY, name="b")
    edges = b.edges(sharper=30)
    sides = b.faces("sides")
    b2 = b.bevel(edges, 0.01, segments=2)
    # The side faces were rebuilt by the bevel, but the selection still finds them.
    b3 = b2.inset(sides, 0.03)
    assert b3.face_count == b2.face_count + 4 * 4
    assert len(b3.faces("new")) == 4
    # A face split by a loop cut resolves to both pieces.
    front = b.faces("front")
    cut = b.loop_cut(b.edges(on="top", along="left"), 1)  # a loop round top, front, bottom, back
    assert cut.face_count == 10
    assert len(cut.inset(front, 0.01).faces("new")) == 2


# --------------------------------------------------------------------------------------------
# Operations: counts, closed meshes, valid UVs, materials on new faces
# --------------------------------------------------------------------------------------------


OPS = {
    "inset": ("part = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p').inset('top', 0.05)", 10),
    "inset_depth": ("part = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p').inset('top', 0.05, depth=0.01)", 14),
    "extrude": ("part = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p').extrude('top', 0.1)", 10),
    "extrude_in": ("part = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p').extrude('front', -0.05, steps=2)", 14),
    "bevel_chamfer": ("b = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p')\npart = b.bevel(b.edges(sharper=30), 0.01, segments=1)", 26),
    "bevel_round": ("b = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p')\npart = b.bevel(b.edges(sharper=30), 0.01)", 78),
    "bevel_top": ("b = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p')\npart = b.bevel(b.edges(on='top'), 0.01, segments=3)", 18),
    "loop_cut": ("b = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p')\npart = b.loop_cut(b.edges(on='front', along='up'), 3)", 18),
    "knife_imprint": ("part = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p').knife(mw.rect(0.1, 0.05), on='front', depth=0)", 8),
    "knife_groove": ("part = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p').knife(mw.rect(0.1, 0.05), on='front')", 20),
    "solidify": (
        "v = [(-0.2, 0, -0.1), (0.2, 0, -0.1), (0.2, 0, 0.1), (-0.2, 0, 0.1),\n"
        "     (-0.2, 0.3, -0.1), (0.2, 0.3, -0.1), (0.2, 0.3, 0.1), (-0.2, 0.3, 0.1)]\n"
        "f = [(0, 1, 2, 3), (3, 2, 6, 7), (1, 0, 4, 5), (0, 3, 7, 4), (2, 1, 5, 6)]\n"
        "part = mw.cage(v, f, color='#8a8a8a', name='p').solidify(0.01)",
        14,
    ),
}


@pytest.mark.parametrize("op", sorted(OPS))
def test_each_operation_is_closed_with_valid_uvs_and_expected_faces(tmp_path: Path, op: str) -> None:
    body, faces = OPS[op]
    ns: dict = {"mw": mw}
    exec(body, ns)  # same lines as the build script, to read face_count
    assert ns["part"].face_count == faces, f"{op}: {ns['part'].face_count} faces"
    rep, gltf, bin_data = _build_snippet(tmp_path, op, body)
    assert rep["warnings"] == [], rep["warnings"]
    tris = _triangles(gltf, bin_data, _node_mesh(gltf, "p"))
    assert _is_closed(tris), f"{op}: mesh is not closed"
    for t in tris:
        for u, v in t["uv"]:
            assert math.isfinite(u) and math.isfinite(v) and -1e-6 <= u <= 1 + 1e-6 and -1e-6 <= v <= 1 + 1e-6
    part_rep = next(p for p in rep["parts"] if p["name"] == "p")
    assert part_rep["uv_stretch"] < 2.0, part_rep


def test_material_paints_only_the_new_faces(tmp_path: Path) -> None:
    body = """
    iron = mw.material("cast_iron")
    dark = mw.material("cast_iron", coating="blacking", coating_tint="#0c0c0d")
    b = mw.box(0.4, 0.3, 0.2, material=iron, name="p")
    b = b.knife(mw.rect(0.2, 0.02, round=0.008), on="front", at=[(0, 0.05), (0, -0.05)], depth=0)
    part = b.extrude(b.faces("new"), -0.03, material=dark)
    """
    rep, gltf, bin_data = _build_snippet(tmp_path, "vents", body, style="flat")
    tris = _triangles(gltf, bin_data, _node_mesh(gltf, "p"))
    assert _is_closed(tris)
    by_mat: dict = {}
    for t in tris:
        by_mat.setdefault(t["material"], []).append(t)
    assert len(by_mat) == 2, list(by_mat)
    # The dark faces are the slot walls and bottoms, all sunk behind the front face.
    def lum(mi: int) -> float:
        return sum(gltf["materials"][mi]["pbrMetallicRoughness"]["baseColorFactor"][:3])

    dark = by_mat[min(by_mat, key=lum)]
    for t in dark:
        cz = sum(p[2] for p in t["p"]) / 3
        assert cz < 0.1 - 1e-4, t["p"]
    front_plane = [t for t in tris if all(abs(p[2] - 0.1) < 1e-6 for p in t["p"])]
    assert front_plane and all(t["material"] != dark[0]["material"] for t in front_plane)


def test_rivets_along_edges_sit_on_the_faces(tmp_path: Path) -> None:
    b = mw.box(0.4, 0.3, 0.2, color=GREY, name="b")
    rivet = mw.lathe([(0.006, 0), (0.006, 0.001), (0.0, 0.004)], sides=8, color="#cfa84c", name="rivet")
    on_rim = rivet.along(b.edges(on="top"), spacing=0.05)
    assert len(on_rim.parts) == 24 and on_rim.name == "rivet_along"
    front = mw.along(b.edges(sharper=30), rivet, 0.1, inset=0.02, on=b.faces("front"), name="front_rivets")
    # 4 + 4 along the long edges, 3 + 3 along the short ones, less the four that would crowd a
    # corner (closer than 0.6 x spacing to a copy already placed).
    assert len(front.parts) == 10
    for p in front.parts:
        lo, hi = p.bounds
        assert abs(lo.z - 0.1) < 1e-6 and hi.z > 0.1, (lo, hi)  # bottom on the front face
        assert -0.2 < lo.x and hi.x < 0.2 and -0.15 < lo.y and hi.y < 0.15
    with pytest.raises(ValueError):
        rivet.along(b.faces("top"), spacing=0.05)  # faces are not edges
    with pytest.raises(ValueError):
        rivet.along(b.edges(on="top"))  # neither spacing nor count


# --------------------------------------------------------------------------------------------
# Weighted normals
# --------------------------------------------------------------------------------------------


def _flat_face_error(tris: list[dict]) -> tuple[float, int, float]:
    """Worst vertex-normal angle on large axis-aligned faces, their count, and the largest
    deviation on the small (bevel) triangles."""
    worst, n_flat, bevel_max = 0.0, 0, 0.0
    for t in tris:
        nx, ny, nz, area = _face_normal(t)
        if area <= 0:
            continue
        axis = max(abs(nx), abs(ny), abs(nz)) > 0.99999
        for vn in t["n"]:
            a = _angle(vn, (nx, ny, nz))
            if axis and area > 1e-3:
                worst = max(worst, a)
            elif not axis:
                bevel_max = max(bevel_max, a)
        if axis and area > 1e-3:
            n_flat += 1
    return worst, n_flat, bevel_max


def test_weighted_normals_keep_faces_flat_and_bevels_smooth(tmp_path: Path) -> None:
    body = """
    b = mw.box(0.4, 0.3, 0.2, color="#8a8a8a", name="p")
    part = b.bevel(b.edges(sharper=30), 0.02, segments=3)
    """
    # Realistic: on by default for bevelled parts.
    _, gltf, bin_data = _build_snippet(tmp_path, "weighted", body)
    worst, n_flat, bevel_max = _flat_face_error(_triangles(gltf, bin_data, _node_mesh(gltf, "p")))
    assert n_flat >= 12 and worst < 1.0, (worst, n_flat)
    assert bevel_max > 5.0, "bevel strips should shade smoothly (vertex normals off their face)"
    # The script can say otherwise.
    _, gltf, bin_data = _build_snippet(tmp_path, "flat_shade", body + "part = part.shade('flat')\n")
    _, _, bevel_max = _flat_face_error(_triangles(gltf, bin_data, _node_mesh(gltf, "p")))
    assert bevel_max < 1e-3
    # Other styles keep their look unless the script asks.
    _, gltf, bin_data = _build_snippet(tmp_path, "painted_default", body, style="painted")
    _, _, bevel_max = _flat_face_error(_triangles(gltf, bin_data, _node_mesh(gltf, "p")))
    assert bevel_max < 1e-3
    _, gltf, bin_data = _build_snippet(
        tmp_path, "painted_weighted", body + "part = part.shade('weighted')\n", style="painted"
    )
    worst, _, bevel_max = _flat_face_error(_triangles(gltf, bin_data, _node_mesh(gltf, "p")))
    assert worst < 1.0 and bevel_max > 5.0
    # A plain box is not bevelled: realistic leaves it flat.
    _, gltf, bin_data = _build_snippet(tmp_path, "plain", "part = mw.box(0.4, 0.3, 0.2, color='#8a8a8a', name='p')\n")
    _, _, bevel_max = _flat_face_error(_triangles(gltf, bin_data, _node_mesh(gltf, "p")))
    assert bevel_max < 1e-3
    with pytest.raises(ValueError):
        mw.box(0.1, 0.1, 0.1, color=GREY).shade("glossy")


# --------------------------------------------------------------------------------------------
# The strongbox example and its library entry
# --------------------------------------------------------------------------------------------


def test_strongbox_realistic_and_painted_clean_fast_deterministic_and_godot(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "strongbox.py"
    t0 = time.perf_counter()
    rep, _ = run_build(script, out_dir=tmp_path / "real", render="none")
    elapsed = time.perf_counter() - t0
    assert rep["ok"] is True, rep.get("errors")
    assert rep["warnings"] == [], rep["warnings"]
    assert rep["triangles"] <= rep["budget"]
    assert [(j["node"], j["type"]) for j in rep["joints"]] == [("lid_assembly", "hinge")]
    names = [p["name"] for p in rep["parts"]]
    assert sum(n.startswith("body_rivet_") for n in names) >= 60
    assert sum(n.startswith("lid_rivet_") for n in names) >= 30
    # Every edited part is closed.
    gltf, bin_data = _glb(Path(rep["files"]["glb"]))
    for part in ("body", "lid", "keyhole_plate"):
        assert _is_closed(_triangles(gltf, bin_data, _node_mesh(gltf, part))), part
    t0 = time.perf_counter()
    rep2, _ = run_build(script, out_dir=tmp_path / "real2", render="none")
    elapsed = min(elapsed, time.perf_counter() - t0)  # best of the builds: robust under load
    if elapsed >= 4.0:  # a third try only when both were slow: best of 3, same limit
        t0 = time.perf_counter()
        run_build(script, out_dir=tmp_path / "real3", render="none")
        elapsed = min(elapsed, time.perf_counter() - t0)
    assert elapsed < 4.0, f"strongbox realistic build took {elapsed:.2f} s (best of 3)"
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


def test_strongbox_library_entry_is_found_by_keyword() -> None:
    lib_dir = REPO_ROOT / "library"
    for query in ("strongbox", "safe", "rivet", "bevel", "inset panel", "hinged lid"):
        res = search_library(query, library_dir=lib_dir)
        assert res["ok"] is True
        names = [h["name"] for h in res["results"]]
        assert "strongbox" in names, f"search({query!r}) -> {names}"
