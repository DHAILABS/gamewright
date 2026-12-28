"""End-to-end tests for the CLI, subprocess worker, checks, sheets, and determinism."""

from __future__ import annotations

import json
import struct
import subprocess
import sys
from pathlib import Path

import pytest

REPO_ROOT = Path(__file__).resolve().parent.parent
EXAMPLES_DIR = REPO_ROOT / "examples"


def _run_cli(*args: str, cwd: Path | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-m", "meshwright.cli", *args],
        cwd=cwd or REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )


def _png_dimensions(png_bytes: bytes) -> tuple[int, int]:
    assert png_bytes.startswith(b"\x89PNG\r\n\x1a\n")
    width, height = struct.unpack(">II", png_bytes[16:24])
    return width, height


def _parse_glb(glb_bytes: bytes) -> tuple[dict, bytes]:
    assert glb_bytes[:4] == b"glTF"
    j_len, j_type = struct.unpack("<II", glb_bytes[12:20])
    assert j_type == 0x4E4F534A
    json_obj = json.loads(glb_bytes[20 : 20 + j_len].decode("utf-8"))
    b_off = 20 + j_len
    b_len, b_type = struct.unpack("<II", glb_bytes[b_off : b_off + 8])
    assert b_type == 0x004E4942
    return json_obj, glb_bytes[b_off + 8 : b_off + 8 + b_len]


def _parse_glb_json(glb_bytes: bytes) -> dict:
    return _parse_glb(glb_bytes)[0]


@pytest.mark.parametrize(
    "example_name,expected_sheet_size",
    [
        ("bookshelf.py", (1536, 1024)),
        ("signpost.py", (1536, 1024)),
        ("barrel.py", (1536, 1024)),
        ("cabinet.py", (2048, 1024)),
        ("gate.py", (2048, 1024)),
    ],
)
def test_examples_build_cleanly_with_no_warnings(
    tmp_path: Path, example_name: str, expected_sheet_size: tuple[int, int]
) -> None:
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(EXAMPLES_DIR / example_name), "--seed", "0", "--out", str(out_dir))
    assert proc.returncode == 0, proc.stderr + proc.stdout

    report = json.loads(proc.stdout)
    assert report["ok"] is True
    assert report["errors"] == []
    assert report["warnings"] == []
    assert report["triangles"] > 0
    assert Path(report["files"]["glb"]).is_file()
    assert Path(report["files"]["png"]).is_file()
    assert Path(report["files"]["sheet"]).is_file()
    assert Path(report["files"]["report"]).is_file()

    assert _png_dimensions(Path(report["files"]["png"]).read_bytes()) == (768, 768)
    assert _png_dimensions(Path(report["files"]["sheet"]).read_bytes()) == expected_sheet_size
    for part in report["parts"]:
        assert part["visible"] is True
        assert isinstance(part["color"], dict)
        assert "name" in part["color"] and "hex" in part["color"]

    on_disk = json.loads(Path(report["files"]["report"]).read_text(encoding="utf-8"))
    assert on_disk == report


def test_deterministic_identical_bytes_including_sheet(tmp_path: Path) -> None:
    script = EXAMPLES_DIR / "barrel.py"
    out_a = tmp_path / "run_a"
    out_b = tmp_path / "run_b"

    p1 = _run_cli("build", str(script), "--seed", "7", "--out", str(out_a))
    p2 = _run_cli("build", str(script), "--seed", "7", "--out", str(out_b))
    assert p1.returncode == 0 and p2.returncode == 0

    assert (out_a / "barrel.glb").read_bytes() == (out_b / "barrel.glb").read_bytes()
    assert (out_a / "barrel.png").read_bytes() == (out_b / "barrel.png").read_bytes()
    assert (out_a / "barrel_sheet.png").read_bytes() == (out_b / "barrel_sheet.png").read_bytes()

    r1 = json.loads(p1.stdout)
    r2 = json.loads(p2.stdout)
    for k in ("ok", "asset", "seed", "triangles", "budget", "size_m", "bounds_m", "parts", "errors", "warnings"):
        assert r1[k] == r2[k]

    # Different seed produces different barrel
    out_c = tmp_path / "run_c"
    p3 = _run_cli("build", str(script), "--seed", "99", "--out", str(out_c))
    assert p3.returncode == 0
    assert (out_a / "barrel.glb").read_bytes() != (out_c / "barrel.glb").read_bytes()


def test_render_modes_sheet_view_none(tmp_path: Path) -> None:
    script = EXAMPLES_DIR / "signpost.py"

    # --render view: writes .glb, .png, report.json (no _sheet.png), visible is bool
    out_view = tmp_path / "view_mode"
    p_view = _run_cli("build", str(script), "--out", str(out_view), "--render", "view")
    assert p_view.returncode == 0
    r_view = json.loads(p_view.stdout)
    assert "png" in r_view["files"] and "sheet" not in r_view["files"]
    assert (out_view / "signpost.png").is_file()
    assert not (out_view / "signpost_sheet.png").exists()
    assert all(p["visible"] is True for p in r_view["parts"])

    # --render none: writes only .glb and report.json, visible is None
    out_none = tmp_path / "none_mode"
    p_none = _run_cli("build", str(script), "--out", str(out_none), "--render", "none")
    assert p_none.returncode == 0
    r_none = json.loads(p_none.stdout)
    assert set(r_none["files"].keys()) == {"glb", "report"}
    assert not (out_none / "signpost.png").exists()
    assert not (out_none / "signpost_sheet.png").exists()
    assert all(p["visible"] is None for p in r_none["parts"])


def test_palette_relative_to_script_folder_and_off_palette_and_gltf_materials(tmp_path: Path) -> None:
    script_dir = tmp_path / "asset_src"
    script_dir.mkdir()
    (script_dir / "palette.json").write_text(
        json.dumps({"name": "garden", "colors": {"terracotta": "#b85a3a", "leaf": "#3c7a3e"}}),
        encoding="utf-8",
    )
    script = script_dir / "planter.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        "    pal = mw.palette('palette.json')\n"
        "    pot = mw.cylinder(0.25, 0.35, sides=8, color=pal.terracotta, name='pot').place('bottom', at=mw.ORIGIN)\n"
        "    trim = pot.band(0.28, 0.34, thickness=0.015, color='#123456', name='trim')\n"
        "    return mw.asset('planter', pot, trim, palette=pal)\n",
        encoding="utf-8",
    )

    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir), "--render", "none")
    assert proc.returncode == 0, proc.stderr + proc.stdout
    report = json.loads(proc.stdout)
    assert report["ok"] is True
    assert report["parts"][0]["color"] == {"name": "terracotta", "hex": "#b85a3a"}
    assert report["parts"][1]["color"] == {"name": None, "hex": "#123456"}
    off_warnings = [w for w in report["warnings"] if w["code"] == "off_palette"]
    assert len(off_warnings) == 1
    assert off_warnings[0]["off_palette"][0]["part"] == "trim"

    gltf_json = _parse_glb_json((out_dir / "planter.glb").read_bytes())
    mat_names = [m["name"] for m in gltf_json["materials"]]
    assert mat_names == ["terracotta", "color_123456"]


def test_hidden_parts_warning_and_visible_flag(tmp_path: Path) -> None:
    script = tmp_path / "nested_box.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        "    outer = mw.box(1.0, 1.0, 1.0, color='#4477aa', name='outer').place('bottom', at=mw.ORIGIN)\n"
        "    inner = mw.box(0.2, 0.2, 0.2, color='#cc3322', name='inner').place('center', at=outer.at('center'))\n"
        "    return mw.asset('nested', outer, inner)\n",
        encoding="utf-8",
    )

    out_sheet = tmp_path / "out_sheet"
    p1 = _run_cli("build", str(script), "--out", str(out_sheet), "--render", "sheet")
    assert p1.returncode == 0
    r1 = json.loads(p1.stdout)
    assert r1["parts"][0]["visible"] is True
    assert r1["parts"][1]["visible"] is False
    hw = [w for w in r1["warnings"] if w["code"] == "hidden_parts"]
    assert len(hw) == 1 and hw[0]["parts"] == ["inner"]

    # --render none skips hidden_parts and sets visible to None
    out_none = tmp_path / "out_none"
    p2 = _run_cli("build", str(script), "--out", str(out_none), "--render", "none")
    assert p2.returncode == 0
    r2 = json.loads(p2.stdout)
    assert [w for w in r2["warnings"] if w["code"] == "hidden_parts"] == []
    assert all(p["visible"] is None for p in r2["parts"])


def test_sheet_with_more_than_16_parts_renders_legend_without_error(tmp_path: Path) -> None:
    script = tmp_path / "tower.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        "    parts = []\n"
        "    prev = mw.box(0.4, 0.1, 0.4, color='#778899', name='block_1').place('bottom', at=mw.ORIGIN)\n"
        "    parts.append(prev)\n"
        "    for i in range(2, 20):\n"
        "        nxt = mw.box(0.4, 0.1, 0.4, color='#778899', name=f'block_{i}').place('bottom', at=prev.at('top'))\n"
        "        parts.append(nxt)\n"
        "        prev = nxt\n"
        "    return mw.asset('tower', parts)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir))
    assert proc.returncode == 0
    report = json.loads(proc.stdout)
    assert report["ok"] is True
    assert len(report["parts"]) == 19
    assert _png_dimensions(Path(report["files"]["sheet"]).read_bytes()) == (1536, 1024)


def test_previous_build_files_deleted_before_failed_rebuild_without_touching_others(
    tmp_path: Path,
) -> None:
    out_dir = tmp_path / "shared_out"
    out_dir.mkdir()
    unrelated = out_dir / "keep_me.txt"
    unrelated.write_text("do not delete", encoding="utf-8")

    # 1. Successful build writes glb, png, sheet, report.json
    p1 = _run_cli("build", str(EXAMPLES_DIR / "signpost.py"), "--out", str(out_dir))
    assert p1.returncode == 0
    assert (out_dir / "signpost.glb").is_file()
    assert (out_dir / "signpost.png").is_file()
    assert (out_dir / "signpost_sheet.png").is_file()

    # 2. Failed build in the same out_dir cleans previous build's files, preserves unrelated file
    broken = tmp_path / "broken.py"
    broken.write_text("def build(seed: int):\n    raise RuntimeError('kaboom')\n", encoding="utf-8")
    p2 = _run_cli("build", str(broken), "--out", str(out_dir))
    assert p2.returncode == 1
    assert not (out_dir / "signpost.glb").exists()
    assert not (out_dir / "signpost.png").exists()
    assert not (out_dir / "signpost_sheet.png").exists()
    assert (out_dir / "report.json").is_file()
    assert unrelated.is_file() and unrelated.read_text(encoding="utf-8") == "do not delete"


def test_build_without_seed_parameter(tmp_path: Path) -> None:
    script = tmp_path / "no_seed.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build():\n"
        "    b = mw.box(0.5, 0.5, 0.5, color='#4488aa', name='cube').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('cube_asset', b)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir), "--render", "none")
    assert proc.returncode == 0
    report = json.loads(proc.stdout)
    assert report["ok"] is True
    assert report["asset"] == "cube_asset"
    assert report["warnings"] == []


def test_script_error_reports_exact_line_and_writes_only_report(tmp_path: Path) -> None:
    script = tmp_path / "boom.py"
    script.write_text(
        "import meshwright as mw\n"
        "\n"
        "def build(seed: int):\n"
        "    part = mw.box(1.0, 1.0, 1.0, color='#aabbcc')\n"
        "    return part.at('not_an_anchor')\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir))
    assert proc.returncode == 1

    report = json.loads(proc.stdout)
    assert report["ok"] is False
    err = report["errors"][0]
    assert err["code"] == "script_error"
    assert err["exception_type"] == "ValueError"
    assert err["line"] == 5
    assert "boom.py" in err["traceback"]
    assert sorted(p.name for p in out_dir.iterdir()) == ["report.json"]


def test_no_build_and_bad_return_and_over_budget(tmp_path: Path) -> None:
    s1 = tmp_path / "no_build.py"
    s1.write_text("x = 1\n", encoding="utf-8")
    p1 = _run_cli("build", str(s1), "--out", str(tmp_path / "o1"))
    assert p1.returncode == 1
    assert json.loads(p1.stdout)["errors"][0]["code"] == "no_build"

    s2 = tmp_path / "bad_return.py"
    s2.write_text(
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        "    return mw.box(1, 1, 1, color='#112233')\n",
        encoding="utf-8",
    )
    p2 = _run_cli("build", str(s2), "--out", str(tmp_path / "o2"))
    assert p2.returncode == 1
    assert json.loads(p2.stdout)["errors"][0]["code"] == "bad_return"

    s3 = tmp_path / "over_budget.py"
    s3.write_text(
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        "    a = mw.box(1, 1, 1, color='#112233', name='a').place('bottom', at=mw.ORIGIN)\n"
        "    b = mw.box(1, 1, 1, color='#112233', name='b').place('bottom', at=a.at('top'))\n"
        "    return mw.asset('too_big', a, b, budget=20)\n",
        encoding="utf-8",
    )
    o3 = tmp_path / "o3"
    p3 = _run_cli("build", str(s3), "--out", str(o3))
    assert p3.returncode == 1
    r3 = json.loads(p3.stdout)
    assert r3["ok"] is False
    assert r3["errors"][0]["code"] == "over_budget"
    assert r3["errors"][0]["excess"] == 4
    assert sorted(p.name for p in o3.iterdir()) == ["report.json"]


def test_infinite_loop_gives_timeout(tmp_path: Path) -> None:
    script = tmp_path / "hang.py"
    script.write_text("def build(seed: int):\n    while True:\n        pass\n", encoding="utf-8")
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir), "--timeout", "1")
    assert proc.returncode == 1
    report = json.loads(proc.stdout)
    assert report["ok"] is False
    assert report["errors"][0]["code"] == "timeout"
    assert sorted(p.name for p in out_dir.iterdir()) == ["report.json"]


def test_excessive_allocation_gives_out_of_memory(tmp_path: Path) -> None:
    script = tmp_path / "oom.py"
    script.write_text(
        "def build(seed: int):\n    _ = bytearray(3 * 1024 * 1024 * 1024)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir))
    assert proc.returncode == 1
    report = json.loads(proc.stdout)
    assert report["ok"] is False
    assert report["errors"][0]["code"] == "out_of_memory"
    assert sorted(p.name for p in out_dir.iterdir()) == ["report.json"]


def test_warnings_not_grounded_and_floating_parts(tmp_path: Path) -> None:
    script = tmp_path / "warn_asset.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        "    a = mw.box(0.4, 0.4, 0.4, color='#cc6633', name='a').move(up=0.5)\n"
        "    b = mw.box(0.2, 0.2, 0.2, color='#3366cc', name='b').move(up=1.5)\n"
        "    return mw.asset('warn_test', a, b)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir), "--render", "none")
    assert proc.returncode == 0
    report = json.loads(proc.stdout)
    assert report["ok"] is True
    codes = {w["code"] for w in report["warnings"]}
    assert codes == {"not_grounded", "floating_parts"}


def test_cli_usage_errors_exit_code_2(tmp_path: Path) -> None:
    p_missing = _run_cli("build", str(tmp_path / "does_not_exist.py"))
    assert p_missing.returncode == 2
    p_bad_timeout = _run_cli("build", str(EXAMPLES_DIR / "bookshelf.py"), "--timeout", "-1")
    assert p_bad_timeout.returncode == 2
    p_bad_render = _run_cli("build", str(EXAMPLES_DIR / "bookshelf.py"), "--render", "wireframe")
    assert p_bad_render.returncode == 2


def test_single_tile_1024_renders_and_moved_tile_error_without_joints(tmp_path: Path) -> None:
    # Single tile with underscore or space renders 1024x1024 and still computes visibility
    out_fl = tmp_path / "fl"
    p_fl = _run_cli("build", str(EXAMPLES_DIR / "cabinet.py"), "--out", str(out_fl), "--render", "front_left")
    assert p_fl.returncode == 0
    r_fl = json.loads(p_fl.stdout)
    assert "png" in r_fl["files"] and "sheet" not in r_fl["files"]
    assert _png_dimensions(Path(r_fl["files"]["png"]).read_bytes()) == (1024, 1024)
    assert all(p["visible"] is True for p in r_fl["parts"])

    # Moved tile on cabinet works
    out_mv = tmp_path / "mv"
    p_mv = _run_cli("build", str(EXAMPLES_DIR / "cabinet.py"), "--out", str(out_mv), "--render", "moved: front left")
    assert p_mv.returncode == 0
    assert _png_dimensions(Path(json.loads(p_mv.stdout)["files"]["png"]).read_bytes()) == (1024, 1024)

    # Parts tile at 1024x1024 works
    out_pt = tmp_path / "pt"
    p_pt = _run_cli("build", str(EXAMPLES_DIR / "cabinet.py"), "--out", str(out_pt), "--render", "parts")
    assert p_pt.returncode == 0
    assert _png_dimensions(Path(json.loads(p_pt.stdout)["files"]["png"]).read_bytes()) == (1024, 1024)

    # Moved tile on unjointed asset fails cleanly with render_error
    out_no_j = tmp_path / "no_j"
    p_no_j = _run_cli("build", str(EXAMPLES_DIR / "barrel.py"), "--out", str(out_no_j), "--render", "moved_left")
    assert p_no_j.returncode == 1
    r_no_j = json.loads(p_no_j.stdout)
    assert r_no_j["ok"] is False
    assert r_no_j["errors"][0]["code"] == "render_error"


def test_real_geometry_contact_sloping_rod_not_touching_block(tmp_path: Path) -> None:
    script = tmp_path / "rod_gap.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        "    block = mw.box(0.4, 0.4, 0.4, color='#776655', name='block').place('bottom_right', at=mw.ORIGIN)\n"
        "    stick = mw.rod((0.25, 0.85, 0.0), (0.85, 0.25, 0.0), 0.02, sides=6, color='#998877', name='stick')\n"
        "    return mw.asset('gap_test', block, stick)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir), "--render", "none")
    assert proc.returncode == 0
    report = json.loads(proc.stdout)
    fp = [w for w in report["warnings"] if w["code"] == "floating_parts"]
    assert len(fp) == 1
    assert len(fp[0]["clusters"]) == 2
    assert fp[0]["clusters"][0]["nearest_cluster_distance_m"] > 0.15


def test_cabinet_gltf_pivots_extras_animations_and_sockets(tmp_path: Path) -> None:
    out_dir = tmp_path / "cab"
    proc = _run_cli("build", str(EXAMPLES_DIR / "cabinet.py"), "--seed", "0", "--out", str(out_dir), "--render", "none")
    assert proc.returncode == 0
    report = json.loads(proc.stdout)
    assert len(report["joints"]) == 2
    assert len(report["sockets"]) == 1
    assert report["sockets"][0]["name"] == "top_mount"
    assert report["sockets"][0]["facing"] == "up"

    gltf, bin_data = _parse_glb((out_dir / "cabinet.glb").read_bytes())
    nodes = {n["name"]: n for n in gltf["nodes"]}

    # Unpivoted carcass has no translation; pivoted door and drawer have translation + extras
    assert "translation" not in nodes["carcass"]
    assert "translation" in nodes["door"]
    assert nodes["door"]["extras"]["meshwright"]["joint"]["type"] == "hinge"
    assert nodes["drawer"]["extras"]["meshwright"]["joint"]["type"] == "slider"
    assert nodes["top_mount"]["extras"]["meshwright"]["socket"] is True

    # Animations exist and target door (rotation) and drawer (translation)
    anims = {a["name"]: a for a in gltf["animations"]}
    assert set(anims.keys()) == {"door_open", "drawer_open"}
    drawer_anim = anims["drawer_open"]
    assert drawer_anim["channels"][0]["target"]["path"] == "translation"
    out_acc = gltf["accessors"][drawer_anim["samplers"][0]["output"]]
    out_bv = gltf["bufferViews"][out_acc["bufferView"]]
    off = out_bv["byteOffset"]
    t0 = struct.unpack("<fff", bin_data[off : off + 12])
    t1 = struct.unpack("<fff", bin_data[off + 12 : off + 24])
    # Slider moves +0.18 m along +Z (front)
    assert t1[2] - t0[2] == pytest.approx(0.18, abs=1e-5)


def test_joint_moved_through_turn_and_new_warnings(tmp_path: Path) -> None:
    script = tmp_path / "warn_joints.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        "    base = mw.box(0.4, 0.4, 0.4, color='#776655', name='base').place('bottom', at=mw.ORIGIN)\n"
        "    slider_p = mw.box(0.2, 0.2, 0.2, color='#887766', name='tray').place('bottom', at=base.at('top')).slider('front', max=0.8)\n"
        "    flap = mw.box(0.2, 0.2, 0.02, color='#998877', name='flap').place('back', at=base.at('front')).hinge(at=(0, 1.5, 0), about='up', max=45)\n"
        "    sock = mw.socket('far_sock', (0, 2.0, 0), facing='front')\n"
        "    whole = mw.group('whole', base, slider_p, flap, sock).turn(90, about='up')\n"
        "    return mw.asset('warn_j', whole)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    proc = _run_cli("build", str(script), "--out", str(out_dir), "--render", "none")
    assert proc.returncode == 0
    report = json.loads(proc.stdout)
    codes = {w["code"] for w in report["warnings"]}
    assert {"hinge_off_part", "floating_when_moved", "socket_outside"}.issubset(codes)
    # Turning +90 about up rotated slider axis from front -> left and socket facing from front -> left
    tray_j = next(j for j in report["joints"] if j["node"] == "tray")
    assert tray_j["axis"] == "left"
    assert report["sockets"][0]["facing"] == "left"
