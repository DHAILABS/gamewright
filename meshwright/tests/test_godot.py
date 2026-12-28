"""Runtime glTF verification using headless Godot (GLTFDocument)."""

from __future__ import annotations

import json
import shutil
import subprocess
from pathlib import Path

import pytest

from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
@pytest.mark.parametrize(
    "example_name",
    [
        "bookshelf.py",
        "signpost.py",
        "barrel.py",
        "cabinet.py",
        "gate.py",
        "watchtower.py",
        "fence.py",
        "teapot.py",
        "street_lamp.py",
        "garden_gate.py",
        "windmill.py",
        "rock_pile.py",
    ],
)
def test_godot_loads_glb_and_matches_report(tmp_path: Path, example_name: str) -> None:
    out_dir = tmp_path / example_name.removesuffix(".py")
    report, _ = run_build(
        REPO_ROOT / "examples" / example_name,
        seed=0,
        out_dir=out_dir,
        render="none",
    )
    assert report["ok"] is True
    assert report["warnings"] == []

    glb_path = Path(report["files"]["glb"])
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"Godot failed:\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"

    godot_data = _parse_godot_json(proc.stdout)

    # Check total triangle count
    assert godot_data["triangles"] == report["triangles"]

    # Check every node name from report paths (root asset, groups, leaf parts, and sockets)
    expected_nodes: list[str] = []
    for part in report["parts"]:
        for seg in part["path"].split("/"):
            if seg not in expected_nodes:
                expected_nodes.append(seg)
    for sock in report.get("sockets", []):
        for seg in sock["path"].split("/"):
            if seg not in expected_nodes:
                expected_nodes.append(seg)
    assert godot_data["nodes"] == expected_nodes
    assert godot_data["meshes"] == [p["name"] for p in report["parts"]]

    # Check every joint animation `<node>_open` exists in Godot AnimationPlayer
    expected_anims = [f"{j['node']}_open" for j in report.get("joints", [])]
    assert set(godot_data.get("animations", [])) == set(expected_anims)

    # Check AABB min and max match report within 1 mm (0.001 m)
    for key in ("min", "max"):
        rep_vec = report["bounds_m"][key]
        gd_vec = godot_data["aabb_m"][key]
        for axis in range(3):
            assert abs(gd_vec[axis] - rep_vec[axis]) <= 0.001, (
                f"{example_name} AABB {key}[{axis}] mismatch: "
                f"godot={gd_vec[axis]} vs report={rep_vec[axis]}"
            )


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_plays_spin_animation(tmp_path: Path) -> None:
    """Verify Godot imports and plays a looping `<node>_spin` animation on a windmill sail."""
    script_path = tmp_path / "windmill_sail.py"
    script_path.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    mast = mw.box(0.14, 1.4, 0.14, color='#6b553e', name='mast').place('bottom', at=mw.ORIGIN)",
                "    hub = mw.cylinder(0.08, 0.14, sides=16, color='#3a3e44', name='hub').turn(90, about='left').place('back', at=mast.at('top_front').move(down=0.14))",
                "    blade = mw.box(0.90, 0.10, 0.02, color='#c8b896', name='blade').place('back', at=hub.at('front'))",
                "    rotor = mw.group('rotor', hub, blade).spin(at=hub.at('center'), about='front')",
                "    return mw.asset('windmill_sail', mast, rotor)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    out_dir = tmp_path / "out"
    report, _ = run_build(script_path, seed=0, out_dir=out_dir, render="none")
    assert report["ok"] is True
    assert report["warnings"] == []

    glb_path = Path(report["files"]["glb"])

    # 1. Verify godot_check.gd loads GLB and sees `rotor_spin`
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"Godot failed:\n{proc.stdout}\n{proc.stderr}"
    gd = _parse_godot_json(proc.stdout)
    assert gd["triangles"] == report["triangles"]
    assert "rotor_spin" in gd["animations"]

    # 2. Play `rotor_spin` at t=0.0, t=0.25 (quarter turn), and t=1.0 (full turn back to rest)
    anim_script = tmp_path / "check_spin_play.gd"
    anim_script.write_text(
        "\n".join(
            [
                "extends SceneTree",
                "func _find(n: Node, pred: Callable) -> Node:",
                "\tif pred.call(n): return n",
                "\tfor c in n.get_children():",
                "\t\tvar r := _find(c, pred)",
                "\t\tif r: return r",
                "\treturn null",
                "func _gx(n: Node) -> Transform3D:",
                "\tvar t := Transform3D()",
                "\twhile n is Node3D:",
                "\t\tt = (n as Node3D).transform * t",
                "\t\tn = n.get_parent()",
                "\treturn t",
                "func _aabb(n: Node, acc: Array) -> void:",
                "\tif n is ImporterMeshInstance3D: acc.append(_gx(n) * n.mesh.get_mesh().get_aabb())",
                "\telif n is MeshInstance3D: acc.append(_gx(n) * n.get_aabb())",
                "\tfor c in n.get_children(): _aabb(c, acc)",
                "func _initialize() -> void:",
                "\tvar args := OS.get_cmdline_user_args()",
                "\tvar doc := GLTFDocument.new()",
                "\tvar st := GLTFState.new()",
                "\tdoc.append_from_file(args[0], st)",
                "\tvar root: Node3D = doc.generate_scene(st)",
                "\tvar ap: AnimationPlayer = _find(root, func(n): return n is AnimationPlayer)",
                "\tvar target: Node = _find(root, func(n): return n.name == 'rotor')",
                "\tvar out := {}",
                "\tfor pair in [['t0', 0.0], ['t25', 0.25], ['t100', 1.0]]:",
                "\t\tvar k: String = pair[0]",
                "\t\tvar t: float = pair[1]",
                "\t\tap.play('rotor_spin'); ap.seek(t, true); ap.advance(0.0)",
                "\t\tvar acc := []",
                "\t\t_aabb(target, acc)",
                "\t\tvar a: AABB = acc[0]",
                "\t\tfor b in acc: a = a.merge(b)",
                "\t\tout[k] = [snappedf(a.size.x, 0.001), snappedf(a.size.y, 0.001), snappedf(a.size.z, 0.001)]",
                "\tprint(JSON.stringify(out))",
                "\troot.free()",
                "\tquit()",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    proc2 = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(anim_script), "--", str(glb_path)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc2.returncode == 0, f"Godot anim check failed:\n{proc2.stdout}\n{proc2.stderr}"
    sizes = _parse_godot_json(proc2.stdout)
    # At t=0.0: blade is horizontal (width ~0.90, height ~0.16)
    assert sizes["t0"][0] == pytest.approx(0.90, abs=0.01)
    assert sizes["t0"][1] < 0.25
    # At t=0.25 (90 deg quarter turn): blade is vertical (width ~0.16, height ~0.90)
    assert sizes["t25"][0] < 0.25
    assert sizes["t25"][1] == pytest.approx(0.90, abs=0.01)
    # At t=1.0 (full 360 deg turn): returns cleanly to horizontal rest pose
    assert sizes["t100"][0] == pytest.approx(0.90, abs=0.01)
    assert sizes["t100"][1] < 0.25


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_windmill_and_rock_pile_vertex_colors_and_far_glbs(tmp_path: Path) -> None:
    def _inspect(glb: Path) -> dict:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed on {glb}:\n{proc.stdout}\n{proc.stderr}"
        return _parse_godot_json(proc.stdout)

    # Windmill: near and far both carry vertex colours (COLOR_0) enabled as albedo in Godot
    wm_rep, _ = run_build(
        REPO_ROOT / "examples" / "windmill.py",
        seed=0,
        out_dir=tmp_path / "windmill",
        render="none",
    )
    assert wm_rep["ok"] is True
    assert wm_rep["warnings"] == []
    assert "far_glb" in wm_rep["files"]

    wm_near = _inspect(Path(wm_rep["files"]["glb"]))
    assert "tower" in wm_near["vertex_color_meshes"]
    assert wm_near["triangles"] == wm_rep["triangles"]

    wm_far = _inspect(Path(wm_rep["files"]["far_glb"]))
    assert "tower_far" in wm_far["vertex_color_meshes"]
    assert wm_far["triangles"] == wm_rep["far"]["triangles"]

    # Rock pile: merged single mesh in near and far
    rp_rep, _ = run_build(
        REPO_ROOT / "examples" / "rock_pile.py",
        seed=0,
        out_dir=tmp_path / "rock_pile",
        render="none",
    )
    assert rp_rep["ok"] is True
    assert rp_rep["warnings"] == []
    assert "far_glb" in rp_rep["files"]

    rp_near = _inspect(Path(rp_rep["files"]["glb"]))
    assert rp_near["meshes"] == ["boulders"]
    assert rp_near["triangles"] == rp_rep["triangles"]

    rp_far = _inspect(Path(rp_rep["files"]["far_glb"]))
    assert rp_far["meshes"] == ["boulders_far"]
    assert rp_far["triangles"] == rp_rep["far"]["triangles"]


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_textured_kit_examples_and_all_forms(tmp_path: Path) -> None:
    def _inspect(glb: Path) -> dict:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed on {glb}:\n{proc.stdout}\n{proc.stderr}"
        return _parse_godot_json(proc.stdout)

    # 1. bookcase_module: verify Godot loads all 3 forms (full, empty, broken) with albedo textures set
    bc_rep, _ = run_build(
        REPO_ROOT / "examples" / "bookcase_module.py",
        seed=0,
        out_dir=tmp_path / "bookcase_module",
        render="none",
    )
    assert bc_rep["ok"] is True
    assert bc_rep["warnings"] == []
    assert [f["form"] for f in bc_rep["forms"]] == ["full", "empty", "broken"]

    for form_entry in bc_rep["forms"]:
        form_name = form_entry["form"]
        glb_path = Path(form_entry["files"]["glb"])
        gd = _inspect(glb_path)
        assert gd["triangles"] == form_entry["triangles"]
        assert "plinth" in gd["textured_meshes"]
        assert "cornice" in gd["textured_meshes"]
        assert "side_left" in gd["textured_meshes"]
        assert set(gd["uv_meshes"]) == set(gd["meshes"])
        assert "plinth" in gd["vertex_color_meshes"]
        for key in ("min", "max"):
            for axis in range(3):
                assert abs(gd["aabb_m"][key][axis] - form_entry["bounds_m"][key][axis]) <= 0.001, (
                    f"bookcase_module ({form_name}) AABB mismatch"
                )

    # 2. brick_oven: verify Godot loads rough-stone grimy base, chipped hearth, brick courses,
    # stained plaster dome, and rusted iron chimney with albedo textures set
    bo_rep, _ = run_build(
        REPO_ROOT / "examples" / "brick_oven.py",
        seed=0,
        out_dir=tmp_path / "brick_oven",
        render="none",
    )
    assert bo_rep["ok"] is True
    assert bo_rep["warnings"] == []

    gd_bo = _inspect(Path(bo_rep["files"]["glb"]))
    assert gd_bo["triangles"] == bo_rep["triangles"]
    assert set(gd_bo["uv_meshes"]) == set(gd_bo["meshes"])
    for expected_tex_mesh in (
        "base_front_c1",
        "hearth_slab",
        "brick_front_c1",
        "plaster_dome",
        "flue_pipe",
        "firewood",
    ):
        assert expected_tex_mesh in gd_bo["textured_meshes"], (
            f"{expected_tex_mesh} missing albedo texture in Godot"
        )
    assert "hearth_slab" in gd_bo["vertex_color_meshes"]
    for key in ("min", "max"):
        for axis in range(3):
            assert abs(gd_bo["aabb_m"][key][axis] - bo_rep["bounds_m"][key][axis]) <= 0.001


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
@pytest.mark.parametrize("example_name", ["toolbox.py", "park_bench.py"])
def test_godot_loads_pbr_examples_with_all_three_textures_and_tangents(
    tmp_path: Path, example_name: str
) -> None:
    out_dir = tmp_path / example_name.removesuffix(".py")
    report, _ = run_build(
        REPO_ROOT / "examples" / example_name,
        seed=0,
        out_dir=out_dir,
        render="none",
        style="realistic",
        quality="standard",
    )
    assert report["ok"] is True
    assert report["warnings"] == []
    assert report["style"] == "realistic"

    glb_path = Path(report["files"]["glb"])
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"Godot failed on {example_name}:\n{proc.stdout}\n{proc.stderr}"
    gd = _parse_godot_json(proc.stdout)

    assert gd["triangles"] == report["triangles"]
    all_meshes = set(gd["meshes"])
    assert len(all_meshes) == len(report["parts"])
    # Every mesh must carry UVs, MikkTSpace tangents, and all 3 PBR texture slots
    # (albedo, shared ORM -> AO + roughness/metallic, and normal map)
    assert set(gd["uv_meshes"]) == all_meshes
    assert set(gd["tangent_meshes"]) == all_meshes
    assert set(gd["textured_meshes"]) == all_meshes
    assert set(gd["orm_meshes"]) == all_meshes
    assert set(gd["normal_meshes"]) == all_meshes

    for key in ("min", "max"):
        for axis in range(3):
            assert abs(gd["aabb_m"][key][axis] - report["bounds_m"][key][axis]) <= 0.001, (
                f"{example_name} AABB {key}[{axis}] mismatch: "
                f"godot={gd['aabb_m'][key][axis]} vs report={report['bounds_m'][key][axis]}"
            )


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_meshwright_studio_environment_resource(tmp_path: Path) -> None:
    tres_path = REPO_ROOT / "tools" / "godot" / "meshwright_studio.tres"
    assert tres_path.is_file()

    check_gd = tmp_path / "check_env.gd"
    check_gd.write_text(
        "\n".join(
            [
                "extends SceneTree",
                "func _initialize() -> void:",
                "\tvar args := OS.get_cmdline_user_args()",
                "\tvar res := ResourceLoader.load(args[0])",
                "\tif res == null or not (res is Environment):",
                "\t\tpush_error('Failed to load Environment resource')",
                "\t\tquit(1)",
                "\t\treturn",
                "\tvar env: Environment = res",
                "\tprint(JSON.stringify({'ok': true, 'tonemap_mode': env.tonemap_mode, 'has_sky': env.sky != null}))",
                "\tquit(0)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(check_gd), "--", str(tres_path)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"Godot env load failed:\n{proc.stdout}\n{proc.stderr}"
    data = _parse_godot_json(proc.stdout)
    assert data["ok"] is True
    assert data["has_sky"] is True
