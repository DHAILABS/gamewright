"""Slice 27, round 4: turned looks with slices 28 and 9c (merged at v2026.12.06.3).

The dial pipeline builds what the style pipelines build since those slices: welded glbs with index
buffers, `--pack web`, key-time films (`"film fight: keys"`) and `--only`. The occlusion rule of
slice 28 (moving parts bake nothing onto static parts) and `simplify` on skinned and morphing
parts are tested in Rust (`tests_slice27.rs`).
"""

from __future__ import annotations

import json
import struct
from pathlib import Path

import meshwright as mw
from meshwright._runner import run_build
from test_looks import _decode_png_rgb

REPO_ROOT = Path(__file__).resolve().parent.parent
LOOK = mw.look("storybook", age=0.3)


def _glb_json(path: Path) -> dict:
    data = path.read_bytes()
    length = struct.unpack_from("<I", data, 12)[0]
    return json.loads(data[20 : 20 + length])


def _all_primitives_indexed(path: Path) -> bool:
    g = _glb_json(path)
    prims = [p for m in g.get("meshes", []) for p in m["primitives"]]
    return bool(prims) and all("indices" in p for p in prims)


def test_turned_look_and_slider_glbs_are_welded(tmp_path: Path) -> None:
    for tag, look in (("turned", LOOK), ("slider", mw.look("toon", pipeline="dials"))):
        rep, _ = run_build(
            REPO_ROOT / "examples" / "loot_chest.py", seed=0, out_dir=tmp_path / tag,
            render="view", look=look, quality="draft",
        )
        assert rep["ok"], rep.get("errors")
        assert _all_primitives_indexed(Path(rep["files"]["glb"])), tag


def test_turned_look_packs_for_the_web(tmp_path: Path) -> None:
    rep, _ = run_build(
        REPO_ROOT / "examples" / "toad.py", seed=0, out_dir=tmp_path / "pack",
        render="view", look=LOOK, quality="draft", pack="web",
    )
    assert rep["ok"], rep.get("errors")
    pack = rep["pack"]
    assert pack["mode"] == "web" and 0 < pack["bytes_after"] < pack["bytes_before"]
    g = _glb_json(Path(rep["files"]["glb"]))
    assert "KHR_mesh_quantization" in g.get("extensionsUsed", [])
    assert rep["look"]["preset"] == "storybook"


def test_turned_look_key_time_film(tmp_path: Path) -> None:
    rep, _ = run_build(
        REPO_ROOT / "examples" / "skeleton_duel.py", seed=0, out_dir=tmp_path / "film",
        render="film fight: keys", look=LOOK, quality="draft",
    )
    assert rep["ok"], rep.get("errors")
    film = Path(rep["files"]["films"]["fight"])
    w, h, _ = _decode_png_rgb(film)
    # One 256 px side view per key time in rows of eight above the four front-left frames.
    assert w == 2048 and h > 768, (w, h)


def test_turned_look_only_some_parts(tmp_path: Path) -> None:
    rep, _ = run_build(
        REPO_ROOT / "examples" / "loot_chest.py", seed=0, out_dir=tmp_path / "only",
        render="view", look=LOOK, quality="draft", only="lid*",
    )
    assert rep["ok"], rep.get("errors")
    assert rep["only"] == "lid*"
    assert rep["look"]["preset"] == "storybook"
    full, _ = run_build(
        REPO_ROOT / "examples" / "loot_chest.py", seed=0, out_dir=tmp_path / "full",
        render="view", look=LOOK, quality="draft",
    )
    assert rep["triangles"] < full["triangles"]
