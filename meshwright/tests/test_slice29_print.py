"""Slice 29: printing through a print service. The worker's, the command line's and MCP's
additions (`--print`, `--print-options`, `--render print`, `print=`), `mw.print(...)` on an asset,
and the files a service takes (3MF read back, STL triangle count, OBJ with MTL)."""

from __future__ import annotations

import json
import struct
import subprocess
import sys
import zipfile
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO = Path(__file__).resolve().parent.parent
TARGETS = REPO / "tests" / "targets" / "29-miniature" / "targets"

SCRIPT = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    base = mw.box(0.03, 0.01, 0.02, color="#a04030", name="block")
    knob = mw.cylinder(0.004, 0.01, color="#3050a0", name="knob").place("bottom", at=base.at("top"))
    return mw.asset("print_block", base, knob{extra})
'''


def _script(tmp: Path, extra: str = "") -> Path:
    p = tmp / "print_block.py"
    p.write_text(SCRIPT.replace("{extra}", extra), encoding="utf-8")
    return p


def _stl_triangles(path: Path) -> int:
    data = path.read_bytes()
    n = struct.unpack("<I", data[80:84])[0]
    assert len(data) == 84 + 50 * n
    return n


def test_mw_print_checks_its_options() -> None:
    p = mw.print("3mf", height_mm=32, process="resin_fine", base="round25")
    assert isinstance(p, mw.PrintOptions)
    assert p["height_mm"] == 32 and p["process"] == "resin_fine"
    with pytest.raises(ValueError, match="process"):
        mw.print(process="laser")
    with pytest.raises(ValueError, match="height_mm or scale"):
        mw.print(height_mm=10, scale="1:56")
    with pytest.raises(ValueError, match="base"):
        mw.print(base="round99")
    with pytest.raises(ValueError, match="minimum wall"):
        mw.print(process="nylon", hollow=0.3)
    with pytest.raises(ValueError, match="time needs clip"):
        mw.print(time=0.4)


def test_worker_print_writes_files_beside_the_glb(tmp_path: Path) -> None:
    script = _script(tmp_path)
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", print_opts={"format": ["3mf", "stl"], "process": "fdm"})
    assert report["ok"], report.get("errors")
    files = report["files"]["print"]
    assert set(files) == {"3mf", "stl"}
    stl = Path(files["stl"])
    assert stl.name == "print_block_mm.stl" and stl.parent == Path(report["files"]["glb"]).parent
    pr = report["print"]
    assert pr["unit"] == "millimeter" and pr["process"] == "fdm"
    assert pr["triangles"] == _stl_triangles(stl)
    size = pr["size_mm"]
    assert abs(size[0] - 30.0) < 0.05 and abs(size[1] - 20.0) < 0.05 and abs(size[2] - 20.0) < 0.05
    with zipfile.ZipFile(files["3mf"]) as z:
        assert z.namelist() == ["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"]
        model = z.read("3D/3dmodel.model").decode()
    assert 'unit="millimeter"' in model and model.count("<object ") == 1
    for key in ("volume_mm3", "volume_cm3", "area_mm2", "mass_g", "bounding_box_volume_cm3", "objects", "parts"):
        assert key in pr
    assert report["timings_ms"]["print"] > 0
    # The glb is the same with and without printing.
    plain, _ = run_build(script, out_dir=tmp_path / "plain", render="none")
    assert Path(plain["files"]["glb"]).read_bytes() == Path(report["files"]["glb"]).read_bytes()
    assert "print" not in plain and "print" not in plain["files"]


def test_print_files_are_the_same_bytes_every_build(tmp_path: Path) -> None:
    script = _script(tmp_path)
    a, _ = run_build(script, out_dir=tmp_path / "a", render="none", print_opts="3mf,stl,obj")
    b, _ = run_build(script, out_dir=tmp_path / "b", render="none", print_opts="3mf,stl,obj")
    for k in ("3mf", "stl", "obj"):
        assert Path(a["files"]["print"][k]).read_bytes() == Path(b["files"]["print"][k]).read_bytes(), k


def test_asset_print_default_and_command_line_overrides(tmp_path: Path) -> None:
    script = _script(tmp_path, ', print=mw.print("stl", height_mm=10, unit="micron", process="micro")')
    report, _ = run_build(script, out_dir=tmp_path / "own", render="none")
    assert report["ok"], report.get("errors")
    assert set(report["files"]["print"]) == {"stl"}
    assert Path(report["files"]["print"]["stl"]).name == "print_block_um.stl"
    assert report["print"]["unit"] == "micron"
    assert abs(report["print"]["size"][2] - 10000.0) < 20.0
    # The command line wins: scale replaces the script's height, the format is replaced.
    report, _ = run_build(script, out_dir=tmp_path / "cli", render="none", print_opts={"format": "3mf", "scale": "1:2", "unit": "millimeter"})
    assert set(report["files"]["print"]) == {"3mf"}
    assert abs(report["print"]["size_mm"][0] - 15.0) < 0.05
    assert report["print"]["scale"] == "1:2"


def test_render_print_and_a_bad_option(tmp_path: Path) -> None:
    script = _script(tmp_path)
    report, _ = run_build(script, out_dir=tmp_path / "r", render="front, print", print_opts={"colours": True, "format": "obj"})
    assert report["ok"], report.get("errors")
    pic = Path(report["files"]["views"]["print"])
    assert pic.name == "print_block_print.png" and pic.stat().st_size > 1000
    assert set(report["files"]["print"]) == {"obj", "mtl"}
    mtl = Path(report["files"]["print"]["mtl"]).read_text()
    assert mtl.count("newmtl") == 2
    report, _ = run_build(script, out_dir=tmp_path / "bad", render="none", print_opts={"clip": "nope"})
    assert not report["ok"]
    assert report["errors"][0]["code"] == "invalid_print"
    assert "clip" in report["errors"][0]["message"]
    with pytest.raises(ValueError, match="unknown option"):
        run_build(script, out_dir=tmp_path / "bad2", render="none", print_opts={"heigth_mm": 3})


def test_command_line_flags(tmp_path: Path) -> None:
    script = _script(tmp_path)
    out = tmp_path / "cli"
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright.cli", "build", str(script), "--out", str(out), "--render", "none",
         "--print", "stl", "--height-mm", "8", "--process", "resin", "--base", "round25"],
        capture_output=True, text=True, timeout=300,
    )
    assert proc.returncode in (0, 1), proc.stderr
    report = json.loads((out / "report.json").read_text())
    assert report["ok"], report.get("errors")
    assert report["print"]["options"]["base"] == "round25"
    assert abs(report["print"]["size_mm"][0] - 25.0) < 0.1
    assert Path(report["files"]["print"]["stl"]).is_file()


def test_mcp_build_takes_print(tmp_path: Path) -> None:
    from meshwright import mcp_server

    script = _script(tmp_path)
    out = mcp_server.build(str(script), out_dir=str(tmp_path / "m"), render="print", print={"format": "3mf", "process": "nylon"})
    text = out[0].text
    assert "print" in text
    assert any(getattr(c, "type", "") == "image" for c in out[1:])
    report = json.loads((tmp_path / "m" / "report.json").read_text())
    assert report["print"]["process"] == "nylon"
    assert Path(report["files"]["print"]["3mf"]).is_file()


def test_targets_build_and_print(tmp_path: Path) -> None:
    """The seam wheels (a user's model): two objects, the rim's overhang, the dimples as bumps."""
    report, _ = run_build(TARGETS / "seam_wheels.py", out_dir=tmp_path / "w", render="none", print_opts={"process": "resin"})
    assert report["ok"], report.get("errors")
    pr = report["print"]
    assert [o["name"] for o in pr["objects"]] == ["wheel_15mm_body", "wheel_20mm_body"]
    codes = {w["code"] for w in pr["warnings"]}
    assert {"print_overhang", "print_bump"} <= codes
    assert "print_floating" not in codes and "print_not_solid" not in codes
    over = next(w for w in pr["warnings"] if w["code"] == "print_overhang")
    assert set(over["parts"][:2]) == {"wheel_15mm_body", "wheel_20mm_body"}
    nylon, _ = run_build(TARGETS / "seam_wheels.py", out_dir=tmp_path / "n", render="none", print_opts={"process": "nylon"})
    assert "print_overhang" not in {w["code"] for w in nylon["print"]["warnings"]}
