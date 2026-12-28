"""Slice 25: importing existing models (glb, OBJ) as parts, references to fit, checks, MCP and CLI.

Every model here is made by `tests/model_fixtures.py`; nothing is downloaded.
"""

from __future__ import annotations

import asyncio
import base64
import hashlib
import json
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _model
from meshwright._core import _build_asset_artifacts as core_build
from meshwright._model import import_model
from meshwright._runner import run_build
from meshwright.mcp_server import mcp

sys.path.insert(0, str(Path(__file__).resolve().parent))
import model_fixtures as fx  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _write_script(folder: Path, name: str, body: str) -> Path:
    path = folder / name
    path.write_text("import meshwright as mw\n\n" + body, encoding="utf-8")
    return path


def _figure_dir(tmp_path: Path, **kw: object) -> Path:
    src = tmp_path / "src"
    src.mkdir(exist_ok=True)
    glb = src / "figure_src.glb"
    glb.write_bytes(fx.carved_figure_glb())
    work = tmp_path / "work"
    work.mkdir(exist_ok=True)
    import_model(glb, name="figure", source="test figure", to=work / "models", **kw)  # type: ignore[arg-type]
    return work


# ---------------------------------------------------------------------------
# Import
# ---------------------------------------------------------------------------


def test_import_copies_writes_json_hash_and_check_and_never_touches_original(tmp_path: Path) -> None:
    raw = fx.carved_figure_glb()
    src = tmp_path / "in" / "figure.glb"
    src.parent.mkdir()
    src.write_bytes(raw)
    before = src.stat()
    res = import_model(src, name="saint", source="made by fixtures", to=tmp_path / "models")
    assert res["ok"] is True
    assert src.read_bytes() == raw
    after = src.stat()
    assert (after.st_mtime_ns, after.st_size) == (before.st_mtime_ns, before.st_size)

    dest = tmp_path / "models" / "saint.glb"
    assert dest.read_bytes() == raw
    meta = json.loads((tmp_path / "models" / "saint.json").read_text())
    assert meta["sha256"] == hashlib.sha256(raw).hexdigest()
    assert meta["source"] == "made by fixtures"
    assert meta["format"] == "glb"
    assert meta["triangles"] > 2000
    assert meta["scale"] == 1.0
    assert meta["size_m"][1] == pytest.approx(52.6, abs=0.01)  # centimetres in the file
    assert meta["bounds_m"][0][1] == pytest.approx(0.0, abs=1e-6)
    assert meta["open_edges"] == 0
    assert [m["name"] for m in meta["materials"]] == ["robe_paint", "skin_paint", "stone", "gilt"]
    assert {"robe", "face_and_hands", "plinth", "halo"} <= set(meta["nodes"])
    # 52 m tall: the import says the unit is probably wrong
    assert [p["code"] for p in meta["problems"]] == ["mesh_scale"]
    check = (tmp_path / "models" / "saint_check.jpg").read_bytes()
    assert check[:3] == b"\xff\xd8\xff"


def test_import_with_scale_settles_the_unit_and_obj_imports(tmp_path: Path) -> None:
    src = tmp_path / "fig.glb"
    src.write_bytes(fx.carved_figure_glb())
    res = import_model(src, name="fig", scale=0.01, to=tmp_path / "models")
    assert res["problems"] == []
    assert res["scale"] == pytest.approx(0.01)
    assert res["scaled_size_m"][1] == pytest.approx(0.526, abs=1e-3)

    obj = tmp_path / "cube.obj"
    obj.write_bytes(fx.cube_obj(0.4))
    res_obj = import_model(obj, name="cube", to=tmp_path / "models")
    assert res_obj["format"] == "obj"
    assert res_obj["triangles"] == 12
    assert res_obj["open_edges"] == 0
    assert res_obj["problems"] == []
    assert (tmp_path / "models" / "cube.obj").read_bytes() == obj.read_bytes()


def test_import_rejects_bad_input(tmp_path: Path) -> None:
    bad = tmp_path / "x.txt"
    bad.write_text("hello")
    with pytest.raises(ValueError):
        import_model(bad, name="x", to=tmp_path)
    with pytest.raises(FileNotFoundError):
        import_model(tmp_path / "missing.glb", name="x", to=tmp_path)
    with pytest.raises(ValueError):
        import_model(tmp_path / "a.glb", name="bad name", to=tmp_path)
    with pytest.raises(ValueError):
        import_model(name="x", data=b"not a model at all", to=tmp_path)
    with pytest.raises(ValueError):
        import_model(name="x", to=tmp_path)


def test_mcp_import_model_with_data_and_path(tmp_path: Path) -> None:
    raw = fx.open_box_glb()
    src = tmp_path / "open_box.glb"
    src.write_bytes(raw)

    async def _call() -> None:
        res = await mcp.call_tool(
            "import_model",
            {"name": "box_data", "data": base64.b64encode(raw).decode("ascii"), "source": "mcp", "to": str(tmp_path / "models")},
        )
        assert len(res.content) == 2
        info = json.loads(res.content[0].text)
        assert info["ok"] is True
        assert info["open_edges"] == 4
        assert "mesh_open" in [p["code"] for p in info["problems"]]
        assert res.content[1].mime_type == "image/jpeg"
        res2 = await mcp.call_tool(
            "import_model", {"name": "box_path", "path": str(src), "to": str(tmp_path / "models")}
        )
        assert json.loads(res2.content[0].text)["sha256"] == hashlib.sha256(raw).hexdigest()

    asyncio.run(_call())
    assert (tmp_path / "models" / "box_data.glb").read_bytes() == raw
    assert src.read_bytes() == raw


def test_cli_model_import(tmp_path: Path) -> None:
    src = tmp_path / "fig.glb"
    src.write_bytes(fx.carved_figure_glb())
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright.cli", "model", "import", str(src), "--name", "fig",
         "--size", "0.5", "--source", "cli", "--to", str(tmp_path / "models")],
        capture_output=True, text=True, check=False, timeout=120,
    )
    assert proc.returncode == 0, proc.stderr
    out = json.loads(proc.stdout)
    assert out["size"] == 0.5 and out["problems"] == []
    assert (tmp_path / "models" / "fig.json").is_file()


# ---------------------------------------------------------------------------
# mw.mesh: scale, anchors, materials, nodes
# ---------------------------------------------------------------------------


def test_mesh_scale_anchors_and_size(tmp_path: Path) -> None:
    work = _figure_dir(tmp_path)
    mw._set_script_dir(work)
    try:
        part = mw.mesh("figure", size=0.5)
        assert isinstance(part, mw.Part)
        w, h, d = part.size
        assert max(w, h, d) == pytest.approx(0.5, abs=1e-6)
        assert h == pytest.approx(0.5, abs=1e-6)
        # centred like every other primitive
        assert part.at("center").y == pytest.approx(0.0, abs=1e-6)
        placed = part.place("bottom", at=(0.2, 1.0, -0.1))
        assert placed.at("bottom").y == pytest.approx(1.0, abs=1e-6)
        assert placed.at("center").x == pytest.approx(0.2, abs=1e-6)
        # a path form and scale=
        by_path = mw.mesh("models/figure.glb", scale=0.01)
        assert by_path.size[1] == pytest.approx(0.526, abs=1e-4)
        # origin="model" keeps the file's coordinates (the plinth stands on y = 0)
        kept = mw.mesh("figure", scale=0.01, origin="model")
        assert kept.at("bottom").y == pytest.approx(0.0, abs=1e-6)
        # node= picks one node of the file
        plinth = mw.mesh("figure", node="plinth", scale=0.01, origin="model")
        assert plinth.size[0] == pytest.approx(0.2, abs=1e-6)
        assert plinth.at("top").y == pytest.approx(0.072, abs=1e-4)
        with pytest.raises(ValueError, match="no node named"):
            mw.mesh("figure", node="nope")
        # sockets and booleans-by-merge work as for any Part
        sock = mw.socket("on_top", at=placed.at("top"), facing="up")
        asset = mw.asset("t", mw.merge("statue", placed, mw.box(0.3, 0.1, 0.3, color="#888888").place("top", at=placed.at("bottom"))), sock)
        assert asset.triangles > 2000
        # split and reduce
        assert mw.mesh("figure", size=0.5, triangles=600).size[1] == pytest.approx(0.5, abs=0.02)
    finally:
        mw._set_script_dir(None)


def test_mesh_missing_model_names_import_command(tmp_path: Path) -> None:
    script = _write_script(tmp_path, "s.py", "def build(seed=0):\n    return mw.asset('s', mw.mesh('ghost_model'))\n")
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert report["ok"] is False
    err = report["errors"][0]
    assert err["code"] == "model_missing"
    assert "meshwright model import" in err["message"]


def test_mesh_path_outside_script_folder_is_refused(tmp_path: Path) -> None:
    outside = tmp_path / "outside.glb"
    outside.write_bytes(fx.open_box_glb())
    work = tmp_path / "work"
    work.mkdir()
    mw._set_script_dir(work)
    try:
        with pytest.raises((ValueError, FileNotFoundError)):
            mw.mesh(str(outside))
        with pytest.raises((ValueError, FileNotFoundError)):
            mw.mesh("../outside.glb")
    finally:
        mw._set_script_dir(None)


def _build_report(tmp_path: Path, work: Path, body: str, name: str = "s.py", **kw: object) -> dict:
    script = _write_script(work, name, body)
    report, _ = run_build(script, seed=0, out_dir=tmp_path / f"out_{name}", **kw)  # type: ignore[arg-type]
    return report


def test_materials_kept_and_replaced(tmp_path: Path) -> None:
    work = _figure_dir(tmp_path)
    kept = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    return mw.asset('kept', mw.mesh('figure', name='statue', size=0.5).place('bottom', at=mw.ORIGIN))\n"
    ), "kept.py", render="none")
    assert kept["ok"] is True and kept["warnings"] == []
    colors = {c["name"]: c["hex"] for c in kept["parts"][0]["colors"]}
    assert set(colors) == {"robe_paint", "skin_paint", "stone", "gilt"}
    assert kept["models"][0]["materials"] == ["robe_paint", "skin_paint", "stone", "gilt"]
    assert kept["models"][0]["replaced"] == []
    assert kept["models"][0]["sha256"] == hashlib.sha256((work / "models" / "figure.glb").read_bytes()).hexdigest()
    assert kept["models"][0]["source"] == "test figure"

    replaced = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    stone = mw.material('limestone', tint='#a09a8c')\n"
        "    brass = mw.material('brass')\n"
        "    p = mw.mesh('figure', name='statue', size=0.5, materials={'stone': stone, 'gilt': brass})\n"
        "    return mw.asset('rep', p.place('bottom', at=mw.ORIGIN), style='realistic')\n"
    ), "rep.py", render="none", quality="draft")
    assert replaced["ok"] is True and replaced["warnings"] == []
    assert replaced["models"][0]["replaced"] == ["gilt", "stone"]

    all_one = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    p = mw.mesh('figure', name='statue', size=0.5, material=mw.material('oak'))\n"
        "    return mw.asset('one', p.place('bottom', at=mw.ORIGIN), style='realistic')\n"
    ), "one.py", render="none", quality="draft")
    assert all_one["ok"] is True
    assert all_one["models"][0]["replaced"] == ["*"]

    bad = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    return mw.asset('bad', mw.mesh('figure', materials={'nope': mw.material('oak')}))\n"
    ), "bad.py", render="none")
    assert bad["ok"] is False
    assert 'no material named "nope"' in bad["errors"][0]["message"]
    assert "robe_paint" in bad["errors"][0]["message"]


def test_textured_glb_keeps_its_picture_as_vertex_colour(tmp_path: Path) -> None:
    import struct
    import zlib

    # 2x1 texture: left half red, right half blue
    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    rows = b"\x00" + bytes([255, 0, 0, 0, 0, 255])
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 1, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
    quad = fx.Mesh()
    quad.v = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    quad.f = [(0, 1, 2), (0, 2, 3)]
    glb = fx.write_glb([("quad", quad, 0)], [("pic", (1, 1, 1, 1), 0, 1)], texture_png=png,
                       uvs={0: [(0.1, 0.5), (0.9, 0.5), (0.9, 0.5), (0.1, 0.5)]})
    src = tmp_path / "quad.glb"
    src.write_bytes(glb)
    res = import_model(src, name="quad", to=tmp_path / "models")
    assert res["materials"][0]["textured"] is True
    assert res["open_edges"] == 4


# ---------------------------------------------------------------------------
# Checks
# ---------------------------------------------------------------------------


def test_checks_mesh_open_scale_and_heavy(tmp_path: Path) -> None:
    work = tmp_path / "work"
    (work / "models").mkdir(parents=True)
    (tmp_path / "ob.glb").write_bytes(fx.open_box_glb())
    (tmp_path / "ball.glb").write_bytes(fx.dense_sphere_glb(80))
    (tmp_path / "fig.glb").write_bytes(fx.carved_figure_glb())
    import_model(tmp_path / "ob.glb", name="ob", to=work / "models")
    import_model(tmp_path / "ball.glb", name="ball", to=work / "models")
    import_model(tmp_path / "fig.glb", name="fig", to=work / "models")

    rep = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    return mw.asset('o', mw.mesh('ob', name='ob').place('bottom', at=mw.ORIGIN))\n"
    ), "o.py", render="none")
    assert [w["code"] for w in rep["warnings"]] == ["mesh_open"]
    assert rep["warnings"][0]["part"] == "ob"

    rep = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    return mw.asset('f', mw.mesh('fig', name='fig').place('bottom', at=mw.ORIGIN))\n"
    ), "f.py", render="none")
    assert "mesh_scale" in [w["code"] for w in rep["warnings"]]
    rep = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    return mw.asset('f2', mw.mesh('fig', name='fig', size=0.5).place('bottom', at=mw.ORIGIN))\n"
    ), "f2.py", render="none")
    assert rep["warnings"] == []

    rep = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    return mw.asset('b', mw.mesh('ball', name='ball').place('bottom', at=mw.ORIGIN))\n"
    ), "b.py", render="none")
    assert [w["code"] for w in rep["warnings"]] == ["mesh_heavy"]
    assert "triangles=" in rep["warnings"][0]["message"]
    rep = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    return mw.asset('b2', mw.mesh('ball', name='ball', triangles=3000).place('bottom', at=mw.ORIGIN))\n"
    ), "b2.py", render="none")
    assert rep["warnings"] == []
    assert rep["models"][0]["used_triangles"] == 3000
    rep = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    return mw.asset('b3', mw.mesh('ball', name='ball', triangles=3000).place('bottom', at=mw.ORIGIN), budget=2000)\n"
    ), "b3.py", render="none")
    assert "mesh_heavy" in [w["code"] for w in rep["warnings"]]


# ---------------------------------------------------------------------------
# Reference
# ---------------------------------------------------------------------------


def test_reference_overlap_and_ghost_on_sheet(tmp_path: Path) -> None:
    work = _figure_dir(tmp_path, scale=0.01)
    exact = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    mw.reference('figure')\n"
        "    return mw.asset('exact', mw.mesh('figure', name='statue').place('bottom', at=mw.ORIGIN))\n"
    ), "exact.py")
    ref = exact["reference"]
    assert ref["name"] == "figure" and ref["source"] == "test figure"
    assert [o["view"] for o in ref["overlap"]] == ["front left", "front", "left", "back right", "top"]
    assert ref["overlap_min"] >= 0.97
    assert ref["size_ratio"] == pytest.approx([1.0, 1.0, 1.0], abs=1e-3)
    assert ref["ghost_clipped"] is False

    rough = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    mw.reference('figure')\n"
        "    body = mw.box(0.17, 0.4, 0.13, color='#556677', name='body').place('bottom', at=(0, 0.07, 0))\n"
        "    base = mw.box(0.2, 0.07, 0.16, color='#888888', name='base').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('rough', base, body)\n"
    ), "rough.py")
    r2 = rough["reference"]
    assert 0.3 < r2["overlap_mean"] < ref["overlap_mean"]
    assert r2["size_ratio"][1] < 0.95

    # the ghost changes the sheet; without a reference the same asset's sheet is the core's own
    plain = _build_report(tmp_path, work, (
        "def build(seed=0):\n"
        "    body = mw.box(0.17, 0.4, 0.13, color='#556677', name='body').place('bottom', at=(0, 0.07, 0))\n"
        "    base = mw.box(0.2, 0.07, 0.16, color='#888888', name='base').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('rough', base, body)\n"
    ), "plain.py")
    assert "reference" not in plain
    a = Path(rough["files"]["sheet"]).read_bytes()
    b = Path(plain["files"]["sheet"]).read_bytes()
    assert a != b
    # the glb is the same: the reference is never exported
    assert Path(rough["files"]["glb"]).read_bytes() == Path(plain["files"]["glb"]).read_bytes()


def test_reference_ghost_pixels_land_on_the_tiles(tmp_path: Path) -> None:
    from meshwright._model import _apply_reference  # type: ignore[attr-defined]

    work = _figure_dir(tmp_path, scale=0.01)
    mw._set_script_dir(work)
    try:
        ref = mw.reference("figure")
        asset = mw.asset("a", mw.box(0.2, 0.5, 0.2, color="#808080", name="b").place("bottom", at=mw.ORIGIN))
    finally:
        mw._set_script_dir(None)
    arts = core_build(asset, render="sheet")
    res = _apply_reference(asset, ref, sheet_png=arts["sheet_png"])
    assert res["sheet_png"] != arts["sheet_png"]
    # same sheet size (PNG IHDR width/height)
    assert res["sheet_png"][16:24] == arts["sheet_png"][16:24]
    rep = json.loads(res["report_json"])
    assert rep["ghost_clipped"] is False
    assert res["png"] is None


def test_reference_requires_known_place(tmp_path: Path) -> None:
    work = _figure_dir(tmp_path)
    mw._set_script_dir(work)
    try:
        with pytest.raises(ValueError, match="place"):
            mw.reference("figure", place="floating")
        r = mw.reference("figure", size=1.0)
        assert max(r.size) == pytest.approx(1.0, abs=1e-6)
        assert r.triangles > 2000
    finally:
        mw._set_script_dir(None)


# ---------------------------------------------------------------------------
# Library, determinism, earlier output, example, Godot
# ---------------------------------------------------------------------------


def test_lib_mesh_uses_a_library_entry_as_one_part(tmp_path: Path) -> None:
    rep = _build_report(tmp_path, tmp_path, (
        "def build(seed=0):\n"
        "    lib = mw.library()\n"
        "    roof = lib.mesh('shrine_roof', name='roof')\n"
        "    return mw.asset('r', roof.place('bottom', at=mw.ORIGIN))\n"
    ), "r.py", render="none", library_dir=REPO_ROOT / "library")
    assert rep["ok"] is True and rep["warnings"] == []
    assert [p["name"] for p in rep["parts"]] == ["roof"]
    assert {"name": "shrine_roof", "kind": "mesh"} in rep["library"]
    entry = json.loads((REPO_ROOT / "library" / "shrine_roof" / "entry.json").read_text())
    assert rep["triangles"] == entry["triangles"]
    assert rep["size_m"]["width"] == pytest.approx(entry["size_m"]["width"], abs=1e-3)
    assert rep["models"][0]["file"] == "library:shrine_roof"


def test_mesh_build_is_deterministic(tmp_path: Path) -> None:
    work = _figure_dir(tmp_path, scale=0.01)
    body = (
        "def build(seed=0):\n"
        "    mw.reference('figure', size=0.6)\n"
        "    p = mw.mesh('figure', name='statue', size=0.5, materials={'stone': mw.material('granite')})\n"
        "    return mw.asset('d', p.place('bottom', at=mw.ORIGIN), style='realistic')\n"
    )
    r1 = _build_report(tmp_path, work, body, "d1.py", quality="draft")
    r2 = _build_report(tmp_path, work, body, "d2.py", quality="draft")
    assert Path(r1["files"]["glb"]).read_bytes() == Path(r2["files"]["glb"]).read_bytes()
    assert Path(r1["files"]["sheet"]).read_bytes() == Path(r2["files"]["sheet"]).read_bytes()
    assert r1["reference"] == r2["reference"]


@pytest.mark.parametrize("example", ["barrel.py", "market_stall.py", "sea_chest.py", "signpost.py", "toad.py"])
def test_earlier_examples_pass_through_unchanged(tmp_path: Path, example: str) -> None:
    """The worker's slice 25 wrapper leaves builds without models byte for byte the core's own."""
    report, _ = run_build(REPO_ROOT / "examples" / example, seed=0, out_dir=tmp_path / "w", render="sheet", quality="draft")
    assert "models" not in report and "reference" not in report
    import importlib.util

    _model.reset_build_state()
    mw._set_script_dir(REPO_ROOT / "examples")
    mw._set_build_seed(0)
    try:
        spec = importlib.util.spec_from_file_location("_ex", REPO_ROOT / "examples" / example)
        mod = importlib.util.module_from_spec(spec)  # type: ignore[arg-type]
        spec.loader.exec_module(mod)  # type: ignore[union-attr]
        asset = mod.build(0)
        far = mod.far(0) if hasattr(mod, "far") else None
    finally:
        mw._set_script_dir(None)
    arts = core_build(asset, render="sheet", far_asset=far, quality="draft")
    assert Path(report["files"]["glb"]).read_bytes() == arts["glb"]
    assert Path(report["files"]["sheet"]).read_bytes() == arts["sheet_png"]


def test_shrine_example_builds_clean() -> None:
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        report, _ = run_build(REPO_ROOT / "examples" / "shrine.py", seed=0, out_dir=Path(tmp), render="none", quality="draft",
                              library_dir=REPO_ROOT / "library")
    assert report["ok"] is True
    assert report["errors"] == [] and report["warnings"] == []
    assert [m["name"] for m in report["models"]] == ["carved_figure", "shrine_roof"]
    fig = report["models"][0]
    assert fig["replaced"] == ["gilt", "stone"]
    assert fig["size_m"][1] == pytest.approx(0.44, abs=1e-4)
    assert {"name": "shrine_roof", "kind": "mesh"} in report["library"]


def test_saint_fit_example_matches_its_reference() -> None:
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        report, _ = run_build(REPO_ROOT / "examples" / "saint_fit.py", seed=0, out_dir=Path(tmp), render="sheet",
                              quality="draft")
        assert report["ok"] is True
        assert report["errors"] == [] and report["warnings"] == []
        ref = report["reference"]
        assert ref["name"] == "carved_figure"
        assert [v["view"] for v in ref["overlap"]] == ["front left", "front", "left", "back right", "top"]
        assert ref["overlap_min"] >= 0.9
        assert ref["ghost_clipped"] is False
        # the reference is never exported and is not a model used in the asset
        assert "models" not in report or report["models"] == []


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_shrine(tmp_path: Path) -> None:
    report, _ = run_build(REPO_ROOT / "examples" / "shrine.py", seed=0, out_dir=tmp_path, render="none",
                          library_dir=REPO_ROOT / "library")
    assert report["ok"] is True and report["warnings"] == []
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", report["files"]["glb"]],
        cwd=REPO_ROOT, capture_output=True, text=True, timeout=60, check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    line = [ln for ln in proc.stdout.splitlines() if ln.strip().startswith("{")][-1]
    gd = json.loads(line)
    assert gd["triangles"] == report["triangles"]
    names = [p["name"] for p in report["parts"]]
    assert gd["meshes"] == names
    assert "figure" in gd["textured_meshes"] and "roof" in gd["textured_meshes"]
    for key in ("min", "max"):
        for axis in range(3):
            assert abs(gd["aabb_m"][key][axis] - report["bounds_m"][key][axis]) <= 0.001
