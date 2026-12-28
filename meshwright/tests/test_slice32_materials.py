"""Slice 32: parametric and named bases, glTF material extensions, masks and layers."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_BIN = shutil.which("godot")
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_materials_check.gd"

NAMED = [
    "plastic_glossy", "plastic_matte", "soft_touch", "translucent_plastic", "rubber", "vinyl",
    "aluminium", "chrome", "gold", "silver", "galvanised", "pewter", "brushed_steel",
    "skin", "wax", "bone", "horn", "paper", "cardboard", "cork",
    "concrete", "asphalt", "marble", "porcelain", "ice", "gem",
    "velvet", "satin", "denim", "knit", "leather_smooth", "leather_pebbled", "suede",
]

ZOO_EXTENSIONS = {
    "KHR_materials_sheen", "KHR_materials_specular", "KHR_materials_ior",
    "KHR_materials_anisotropy", "KHR_materials_iridescence",
    "KHR_materials_diffuse_transmission", "KHR_materials_dispersion", "KHR_materials_clearcoat",
}


def _glb_json(path: Path) -> dict:
    data = path.read_bytes()
    length = struct.unpack_from("<I", data, 12)[0]
    return json.loads(data[20 : 20 + length])


def test_base_takes_every_parameter_and_checks_ranges() -> None:
    b = mw.base(
        "#336699", roughness=0.3, metal=0.0, ior=1.6, specular=0.7, sheen=0.4, sheen_color="#ffffff",
        sheen_roughness=0.6, anisotropy=0.5, anisotropy_angle=30.0, coat=0.5, coat_roughness=0.1,
        transmission=0.2, thickness=0.01, attenuation="#aaccff", subsurface=0.3,
        subsurface_color="#ff8866", iridescence=0.2, iridescence_ior=1.4,
        iridescence_thickness=(200.0, 500.0), dispersion=0.5, relief=0.2, relief_scale=0.005,
        relief_kind="orange_peel", name="test_base",
    )
    assert isinstance(b, mw.Base)
    assert b.name == "test_base" and b.ior == pytest.approx(1.6) and b.sheen == pytest.approx(0.4)
    assert "test_base" in repr(b)
    for kw, bad in [
        ("roughness", 1.5), ("metal", -0.1), ("ior", 0.5), ("specular", 2.0), ("sheen", 3.0),
        ("anisotropy", 1.5), ("anisotropy_angle", 500.0), ("coat", -1.0), ("transmission", 1.2),
        ("thickness", 20.0), ("subsurface", 2.0), ("iridescence", 1.5), ("dispersion", 9.0),
        ("relief", 4.0), ("relief_scale", 0.0),
    ]:
        with pytest.raises(ValueError, match=kw):
            mw.base("#808080", **{kw: bad})
    with pytest.raises(ValueError):
        mw.base("#808080", iridescence_thickness=(600.0, 100.0))
    with pytest.raises(ValueError):
        mw.base("#808080", relief_kind="no_such_relief")
    with pytest.raises(TypeError):
        mw.base("#808080", roughness="shiny")


def test_named_bases_work_wherever_a_base_name_goes() -> None:
    listing = "\n".join(mw.materials())
    for n in NAMED:
        m = mw.material(n)
        assert m.base == n
        assert m.parametric is not None and m.parametric.name == n
        assert f"base {n}:" in listing
    m = mw.material(mw.base("#ff0000", coat=1.0, name="red_coat"), wear=0.2, grime=0.1)
    assert m.base == "red_coat"
    # The old names are untouched.
    assert mw.material("steel").base == "steel" and mw.material("steel").parametric is None
    with pytest.raises(ValueError, match="named base"):
        mw.material("unobtainium")
    # A Base also goes straight into material=.
    part = mw.box(0.1, 0.1, 0.1, material=mw.base("#20a040", sheen=0.5))
    assert part is not None


def test_masks_and_layers_compose_and_validate() -> None:
    rust = mw.mask.edges(0.006) * mw.mask.noise(0.05, kind="spots", seed=1)
    moss = mw.mask.facing("up") * mw.mask.cavity()
    stripe = mw.mask.stripes("u", width=0.02, offset=-0.1)
    mixed = (rust + 0.2 - moss).threshold(0.4).blur(0.01).remap(0.1, 0.9)
    for m in (rust, moss, stripe, mixed, 0.5 * rust, 1.0 - rust, ~rust, mw.mask.height(0.0, 0.3),
              mw.mask.occlusion(), mw.mask.curvature(), mw.mask.constant(0.3)):
        assert isinstance(m, mw.Mask)
    assert "edges" in repr(rust) and "noise" in repr(rust)
    assert mw.mask.noise(0.05, seed=3) == mw.mask.noise(0.05, seed=3)
    assert mw.mask.noise(0.05, seed=3) != mw.mask.noise(0.05, seed=4)
    for bad in (lambda: mw.mask.edges(0.05), lambda: mw.mask.height(0.5, 0.1),
                lambda: mw.mask.facing("sideways"), lambda: mw.mask.noise(0.1, kind="plaid"),
                lambda: mw.mask.stripes("w"), lambda: rust.blur(-1.0)):
        with pytest.raises(ValueError):
            bad()
    with pytest.raises(TypeError):
        rust * "a lot"

    base = mw.material("plastic_glossy")
    paint = mw.material("plastic_matte", tint="#808080")
    layered = mw.layers(base, [mw.layer(paint, mask=rust), mw.layer(paint, mask=stripe, opacity=0.5)])
    assert len(layered.layers) == 2 and layered.layers[1].opacity == pytest.approx(0.5)
    with pytest.raises(ValueError):
        mw.layers(base, [])
    with pytest.raises(ValueError):
        mw.layers(layered, [mw.layer(paint, mask=rust)])
    with pytest.raises(ValueError):
        mw.layer(layered, mask=rust)
    with pytest.raises(ValueError):
        mw.layer(paint, mask=rust, opacity=1.5)
    with pytest.raises(ValueError):
        mw.layers(base, [mw.layer(paint, mask=rust)] * 9)
    with pytest.raises(TypeError):
        mw.layers(base, [paint])


def test_region_masks_apply_to_parts_and_refuse_groups() -> None:
    box = mw.box(0.2, 0.2, 0.2, color="#a07850", name="crate")
    top = box.faces(facing="up")
    mat = mw.layers(mw.material("cardboard"), [mw.layer(mw.material("paper"), mask=mw.mask.region(top))])
    painted = box.material(mat)
    assert painted is not None
    with pytest.raises(ValueError, match="part.material"):
        mw.group("g", mw.box(0.1, 0.1, 0.1, color="#808080")).material(mat)


def _build(tmp_path: Path, script: str, style: str, render: str = "none") -> dict:
    report, _ = run_build(REPO_ROOT / "examples" / script, seed=0, out_dir=tmp_path / f"{script}_{style}",
                          render=render, style=style, quality="draft", timeout=900)
    assert report["ok"] is True, report["errors"]
    assert report["errors"] == []
    return report


@pytest.mark.parametrize("style", ["realistic", "painted", "toon", "flat", "neutral"])
def test_zoo_is_clean_in_every_style(tmp_path: Path, style: str) -> None:
    report = _build(tmp_path, "materials_zoo.py", style)
    # Slice 32b: clean means no warnings (the zoo says apart=True: its samples stand apart).
    assert report["warnings"] == [], report["warnings"]
    if style in ("realistic", "neutral"):
        used = set(_glb_json(Path(report["files"]["glb"])).get("extensionsUsed", []))
        assert ZOO_EXTENSIONS <= used, ZOO_EXTENSIONS - used
        assert not _glb_json(Path(report["files"]["glb"])).get("extensionsRequired")


@pytest.mark.parametrize("look", ["storybook", "gritty", "clean_toy", "ink_wash"])
def test_zoo_is_clean_through_the_looks(tmp_path: Path, look: str) -> None:
    report, _ = run_build(REPO_ROOT / "examples" / "materials_zoo.py", seed=0, out_dir=tmp_path / look,
                          render="none", look=look, quality="draft", timeout=900)
    assert report["ok"] is True, report["errors"]
    assert report["warnings"] == [], report["warnings"]  # slice 32b


@pytest.mark.parametrize("style", ["realistic", "painted", "toon", "flat"])
def test_toy_robot_is_clean_in_four_styles(tmp_path: Path, style: str) -> None:
    report = _build(tmp_path, "toy_robot.py", style, render="sheet")
    assert report["warnings"] == []
    names = {p["name"] for p in report["parts"]}
    assert {"torso", "head", "visor", "foot_left", "hips"} <= names


def test_layered_builds_are_deterministic(tmp_path: Path) -> None:
    a = _build(tmp_path / "a", "toy_robot.py", "toon")
    b = _build(tmp_path / "b", "toy_robot.py", "toon")
    assert Path(a["files"]["glb"]).read_bytes() == Path(b["files"]["glb"]).read_bytes()


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
@pytest.mark.parametrize("style", ["realistic", "neutral"])
def test_godot_loads_every_extension_the_zoo_uses(tmp_path: Path, style: str) -> None:
    report = _build(tmp_path, "materials_zoo.py", style)
    glb = Path(report["files"]["glb"])
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb)],
        cwd=REPO_ROOT, capture_output=True, text=True, timeout=120, check=False,
    )
    assert proc.returncode == 0, f"Godot failed:\n{proc.stdout}\n{proc.stderr}"
    line = [x for x in proc.stdout.splitlines() if x.strip().startswith("{")][-1]
    gd = json.loads(line)
    assert ZOO_EXTENSIONS <= set(gd["extensions_used"])
    assert gd["extensions_required"] == []
    assert gd["triangles"] == report["triangles"]
    assert len(gd["materials"]) >= 30
