"""Slice 24: fur, hair and feather cards, whiskers, the fox example and its library entry."""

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
GODOT_CARDS = REPO_ROOT / "tools" / "godot_cards_check.gd"

# Godot's BaseMaterial3D enums.
ALPHA_SCISSOR = 2
ALPHA_DEPTH_PRE_PASS = 4
CULL_DISABLED = 2

FURBALL = """
import meshwright as mw

def build(seed=0):
    hips = mw.bone("hips", (0, 0.1, 0), (0, 0.2, 0))
    tail = mw.bone("tail", (0, 0.2, 0), (0, 0.3, 0), parent=hips)
    rig = mw.skeleton("rig", hips, tail, root=hips)
    body = mw.blob(
        mw.capsule((0, 0.05, 0), (0, 0.2, 0), radius=0.05).on(hips),
        mw.capsule((0, 0.2, 0), (0, 0.3, 0), radius=0.04).on(tail),
        blend=0.02, detail=0.01, budget=600, material=mw.material("wool", tint="#7a3418"), name="body",
    )
    coat = body.fur(0.02, 3000, groom=mw.groom("down", lift=0.3), color="#b9562a", tip="#de8a4a",
                    alpha={alpha!r}, seed=seed, name="coat")
    wag = mw.clip("wag", 1.0, {{0.0: mw.pose(), 0.5: mw.pose(tail=("front", 25))}})
    return mw.asset("furball", rig, body, coat, style={style!r}, clips=[wag])
"""


def _glb_json(path: Path) -> dict:
    data = path.read_bytes()
    jlen = struct.unpack_from("<I", data, 12)[0]
    return json.loads(data[20 : 20 + jlen])


def _build(tmp_path: Path, style: str = "realistic", alpha: str = "mask") -> dict:
    script = tmp_path / f"furball_{style}_{alpha}.py"
    script.write_text(FURBALL.format(style=style, alpha=alpha))
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / f"out_{style}_{alpha}", render="none")
    assert rep["ok"] is True, rep["errors"]
    return rep


def test_the_one_call_forms_and_their_errors() -> None:
    g = mw.groom("back", lift=0.2, clump=0.6)
    assert isinstance(g, mw.Groom)
    assert (g.lift, g.clump) == (0.2, 0.6)
    assert "back" in repr(g)
    assert mw.groom(away=(0, 1, 0)) != mw.groom(toward=(0, 1, 0))
    p = mw.fur_patch((0, 0.3, 0.1), 0.05, color="#ffffff", length=1.4)
    assert isinstance(p, mw.FurPatch) and p.length == 1.4
    f = mw.feather(0.12, 0.03, 0.2)
    assert isinstance(f, mw.Feather) and (f.length, f.width, f.curve) == (0.12, 0.03, 0.2)
    with pytest.raises(ValueError, match="only one of"):
        mw.groom("down", away=(0, 0, 0))
    with pytest.raises(ValueError, match="flow"):
        mw.groom("sideways")
    with pytest.raises(ValueError):
        mw.groom(lift=3.0)
    with pytest.raises(ValueError):
        mw.fur_patch((0, 0, 0), -0.1)

    ball = mw.blob(mw.sphere(0.1), detail=0.01, color="#7a3418", name="ball").place("bottom", at=(0, 0.05, 0))
    fur = ball.fur(0.02, 2000, color="#b9562a", seed=1)
    assert isinstance(fur, mw.Part) and fur.name == "ball_fur"
    hair = ball.hair(0.15, 800, color="#2a201b", name="mop")
    assert hair.name == "mop"
    plumage = ball.feathers(f, 600, seed=2)
    assert plumage.name == "ball_feather"
    row = mw.feather_row(f, mw.path((0, 0.3, 0), (0.3, 0.3, 0)), 7, toward="back")
    assert isinstance(row, mw.Part)
    with pytest.raises(ValueError, match="density"):
        ball.fur(0.02, 0.01)
    with pytest.raises(TypeError, match="groom"):
        ball.fur(0.02, 1000, groom="down")
    with pytest.raises(ValueError, match="alpha"):
        ball.fur(0.02, 1000, alpha="soft")
    w = mw.whiskers((0.01, 0.3, 0.15), count=4)
    assert isinstance(w, mw.Part) and w.name == "whiskers"
    with pytest.raises(ValueError, match="count"):
        mw.whiskers((0, 0, 0), count=0)


def test_report_lists_cards_and_the_glb_carries_strand_alpha_on_the_skinned_mesh(tmp_path: Path) -> None:
    rep = _build(tmp_path)
    assert rep["warnings"] == [], rep["warnings"]
    (c,) = rep["cards"]
    assert (c["part"], c["kind"], c["drawn_as"], c["alpha"]) == ("coat", "fur", "cards", "mask")
    assert c["cards"] > 200 and c["triangles"] == 6 * c["cards"]
    assert 0.016 < c["mean_length"] < 0.024 and c["max_length"] < 0.028
    g = _glb_json(Path(rep["files"]["glb"]))
    mats = g["materials"]
    masked = [i for i, m in enumerate(mats) if m.get("alphaMode") == "MASK"]
    assert masked, [m.get("name") for m in mats]
    for i in masked:
        assert mats[i]["doubleSided"] is True
        assert "baseColorTexture" in mats[i]["pbrMetallicRoughness"]
    # The cards ride in the skinned mesh with the body: they move with its bones.
    skinned = [p for m in g["meshes"] for p in m["primitives"] if "JOINTS_0" in p["attributes"]]
    assert any(p.get("material") in masked for p in skinned)
    assert g["animations"] and g["skins"]


def test_blended_cards_export_blend_with_the_strand_hint(tmp_path: Path) -> None:
    rep = _build(tmp_path, alpha="blend")
    assert rep["cards"][0]["alpha"] == "blend"
    mats = _glb_json(Path(rep["files"]["glb"]))["materials"]
    blended = [m for m in mats if m.get("alphaMode") == "BLEND"]
    assert len(blended) == 1
    assert blended[0]["doubleSided"] is True
    assert blended[0]["extras"]["meshwright_strands"] == "blend"


@pytest.mark.parametrize("style", ["toon", "flat"])
def test_toon_and_flat_draw_a_few_tufts(tmp_path: Path, style: str) -> None:
    rep = _build(tmp_path, style=style)
    assert rep["warnings"] == [], rep["warnings"]
    (c,) = rep["cards"]
    assert c["drawn_as"] == "tufts"
    real = _build(tmp_path)["cards"][0]
    assert c["cards"] == real["cards"]
    # Far fewer triangles than the cards, and no cut-out materials.
    assert c["triangles"] < real["triangles"] / 2
    mats = _glb_json(Path(rep["files"]["glb"]))["materials"]
    assert not any(m.get("alphaMode") == "MASK" and "cards" in m.get("name", "") for m in mats)


def test_neutral_exports_the_cards_alpha_mask_only(tmp_path: Path) -> None:
    rep = _build(tmp_path, style="neutral")
    g = _glb_json(Path(rep["files"]["glb"]))
    (m,) = [m for m in g["materials"] if m["name"] == "coat_cards"]
    assert m["alphaMode"] == "MASK" and m["doubleSided"] is True
    tex = g["textures"][m["pbrMetallicRoughness"]["baseColorTexture"]["index"]]
    assert g["images"][tex["source"]]["mimeType"] == "image/png"
    # The body stays a plain material.
    assert all("alphaMode" not in x for x in g["materials"] if x["name"] != "coat_cards")


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
@pytest.mark.parametrize(("style", "alpha", "mode"), [
    ("realistic", "mask", ALPHA_SCISSOR),
    ("painted", "mask", ALPHA_SCISSOR),
    ("realistic", "blend", ALPHA_DEPTH_PRE_PASS),
    ("neutral", "mask", ALPHA_SCISSOR),
])
def test_godot_loads_cards_with_the_right_transparency(tmp_path: Path, style: str, alpha: str, mode: int) -> None:
    rep = _build(tmp_path, style=style, alpha=alpha)
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_CARDS), "--", rep["files"]["glb"]],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    line = next(ln for ln in reversed(proc.stdout.splitlines()) if ln.strip().startswith("{"))
    out = json.loads(line)
    cut = [m for m in out["materials"] if m.get("transparency", 0) != 0]
    assert len(cut) == 1, out["materials"]
    assert cut[0]["transparency"] == mode
    assert cut[0]["cull_mode"] == CULL_DISABLED
    assert cut[0]["has_albedo_texture"] is True
    assert out["skeletons"] == 1 and out["skinned_meshes"] >= 1


@pytest.mark.parametrize("style", ["realistic", "painted", "toon"])
def test_the_fox_builds_clean_in_its_three_styles(tmp_path: Path, style: str) -> None:
    rep, _ = run_build(REPO_ROOT / "examples" / "fox.py", seed=0, out_dir=tmp_path / style, render="none",
                       style=style)
    assert rep["ok"] is True, rep["errors"]
    assert rep["warnings"] == [], rep["warnings"]
    kinds = {c["part"]: c for c in rep["cards"]}
    assert set(kinds) == {"coat", "brush"}
    assert all(c["drawn_as"] == ("tufts" if style == "toon" else "cards") for c in kinds.values())
    assert rep["triangles"] <= 42000
    assert [c["name"] for c in rep["clips"]] == ["idle"]


def test_keyword_search_finds_the_fox() -> None:
    from meshwright._library import search_library

    for q in ("fox", "furry animal", "fur", "whiskers"):
        res = search_library(q, library_dir=REPO_ROOT / "library")
        assert any(r["name"] == "fox" for r in res["results"]), q
