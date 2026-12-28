"""Slice 9c sections 1 and 2: false warnings on the skeleton, loose pieces, planted feet, films."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._core import _build_asset_artifacts as core_build
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
# A frozen copy (tests/assets/web_frozen/README.md): the web session's own script changes as it works.
SKELETON = REPO_ROOT / "tests" / "assets" / "web_frozen" / "skeleton_warrior.py"


def _png_size(data: bytes) -> tuple[int, int]:
    return struct.unpack(">II", data[16:24])


@pytest.fixture(scope="module")
def skeleton_report(tmp_path_factory: pytest.TempPathFactory) -> dict:
    out = tmp_path_factory.mktemp("skel")
    rep, _ = run_build(SKELETON, out_dir=out, render="none", timeout=300)
    assert rep["ok"], rep.get("errors")
    return rep


def test_skeleton_false_warnings_are_gone_and_true_ones_name_their_part(skeleton_report: dict) -> None:
    codes = [w["code"] for w in skeleton_report["warnings"]]
    assert "uv_stretch" not in codes
    assert "sweep_pinch" not in codes
    below = [w for w in skeleton_report["warnings"] if w["code"] == "clip_below_ground"]
    assert below, "the skeleton's lunges really dip its feet below the ground"
    for w in below:
        assert w["part"] in ("foot_l_bones", "foot_r_bones")
        assert f"lowest part '{w['part']}'" in w["message"]


def _rig():
    pelvis = mw.bone("pelvis", (0, 0.94, 0), (0, 1.04, 0))
    spine = mw.bone("spine", pelvis.tail, (0, 1.3, 0), parent=pelvis)
    bones = [pelvis, spine]
    for side, sx in (("l", 1.0), ("r", -1.0)):
        thigh = mw.bone(f"thigh_{side}", (sx * 0.095, 0.92, 0.0), (sx * 0.085, 0.50, 0.035), parent=pelvis)
        shin = mw.bone(f"shin_{side}", thigh.tail, (sx * 0.08, 0.075, 0.0), parent=thigh)
        foot = mw.bone(f"foot_{side}", shin.tail, (sx * 0.085, 0.03, 0.16), parent=shin)
        bones += [thigh, shin, foot]
    return mw.skeleton("plant_rig", *bones, root=pelvis), bones


def _walker(clips: list) -> mw.Asset:
    rig, bones = _rig()
    parts = [mw.box(0.24, 0.12, 0.12, color="#ccbbaa", name="hips").place("center", at=mw.Point(0, 0.98, 0)).on(bones[0])]
    for b in bones[2:]:
        parts.append(mw.rod(b.head, b.tail, 0.03, color="#ccbbaa", name=f"{b.name}_rod").on(b))
    parts.append(mw.box(0.07, 0.03, 0.18, color="#ccbbaa", name="sole_l").place("bottom", at=mw.Point(0.083, 0.0, 0.07)).on(bones[4]))
    parts.append(mw.box(0.07, 0.03, 0.18, color="#ccbbaa", name="sole_r").place("bottom", at=mw.Point(-0.083, 0.0, 0.07)).on(bones[7]))
    return mw.asset("walker", rig, *parts, clips=clips)


def test_plant_keeps_feet_on_the_ground_over_a_crouch_and_a_lunge() -> None:
    rig, _ = _rig()
    crouch = mw.pose(spine=("right", -20.0)).plant(feet=["foot_l", "foot_r"], root=mw.Point(0, -0.18, 0))
    lunge = mw.pose(pelvis=("up", 12.0)).plant(feet=["foot_l", "foot_r"], root=mw.Point(0, -0.12, 0.16))
    step = mw.pose().plant(feet={"foot_l": mw.Point(0, 0, 0.3), "foot_r": mw.Point(0, 0, 0)}, root=mw.Point(0, -0.14, 0.12), rig=rig)
    for p in (crouch, lunge, step):
        assert {"thigh_l", "shin_l", "foot_l", "thigh_r", "shin_r", "foot_r"} <= set(p.bones)
    clip = mw.clip("crouch", 2.0, {0.0: mw.pose(), 0.7: crouch, 1.3: lunge, 2.0: mw.pose()}, loop=True)
    asset = _walker([clip])
    check = json.loads(core_build(asset, render="none")["check_json"])
    codes = [w["code"] for w in check["warnings"]]
    assert "clip_below_ground" not in codes
    clip_rep = check["clips"][0]
    assert clip_rep["below_ground_m"] < 0.001
    # Feet within 1 mm of their rest place, at the keys and between them.
    for t in (0.35, 0.7, 0.93, 1.0, 1.3, 1.51, 1.77):
        for foot in ("foot_l", "foot_r", "spine"):
            rest = next(b for b in rig.bones if b.name == foot).head
            got = mw._core._sample_bone_world_position(rig, clip, foot, t)
            moved = ((got.x - rest.x) ** 2 + (got.y - rest.y) ** 2 + (got.z - rest.z) ** 2) ** 0.5
            if foot == "spine":
                if t in (0.7, 1.3):
                    assert moved > 0.1  # the body did move
            else:
                assert moved < 1e-3, (foot, t, moved)


@pytest.mark.skipif(shutil.which("godot") is None, reason="godot not installed")
def test_planted_clip_loads_in_godot(tmp_path: Path) -> None:
    script = tmp_path / "planted.py"
    script.write_text(
        "import meshwright as mw\n"
        "import sys\n"
        f"sys.path.insert(0, {str(Path(__file__).resolve().parent)!r})\n"
        "from test_slice9c_rig_and_checks import _walker, _rig\n"
        "def build(seed=0):\n"
        "    _rig()\n"
        "    crouch = mw.pose(spine=('right', -20.0)).plant(feet=['foot_l', 'foot_r'], root=mw.Point(0, -0.18, 0))\n"
        "    return _walker([mw.clip('crouch', 1.4, {0.0: mw.pose(), 0.7: crouch}, loose=True)])\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "o", render="none", timeout=120)
    assert rep["ok"], rep.get("errors")
    proc = subprocess.run(
        [shutil.which("godot"), "--headless", "--script", str(REPO_ROOT / "tools" / "godot_check.gd"), "--", rep["files"]["glb"]],
        capture_output=True,
        text=True,
        timeout=180,
    )
    line = [ln for ln in proc.stdout.splitlines() if ln.startswith("{")][-1]
    assert json.loads(line)["animations"] == ["crouch"]


def test_plant_refuses_unreachable_feet_and_unknown_bones() -> None:
    _rig()
    with pytest.raises(ValueError, match="cannot reach"):
        mw.pose().plant(feet=["foot_l"], root=mw.Point(0, 0.3, 0))
    with pytest.raises(ValueError, match="no skeleton"):
        mw.pose().plant(feet=["paw_l"])


def test_loose_clip_and_group_allow_floating_when_moved_with_a_reason() -> None:
    rig, bones = _rig()
    # Two pieces of the shin part company when the knee bends: a loose skeleton.
    shin_l = bones[3]
    upper = mw.box(0.05, 0.2, 0.05, color="#ccbbaa", name="upper").place("center", at=mw.Point(0.09, 0.7, 0.02)).on(bones[2])
    lower = mw.box(0.05, 0.2, 0.05, color="#ccbbaa", name="lower").place("top", at=mw.Point(0.085, 0.6, 0.02)).on(shin_l)
    hips = mw.box(0.24, 0.12, 0.12, color="#ccbbaa", name="hips").place("center", at=mw.Point(0, 0.86, 0)).on(bones[0])
    keys = {0.0: mw.pose(), 0.5: mw.pose(shin_l=("right", -70.0)), 1.0: mw.pose()}

    def warns(clip, *extra) -> list[str]:
        asset = mw.asset("legs", rig, hips, upper, lower, *extra, clips=[clip])
        chk = json.loads(core_build(asset, render="none")["check_json"])
        return [w["code"] for w in chk["warnings"]], chk.get("allowances", [])

    codes, _ = warns(mw.clip("kick", 1.0, keys))
    assert "floating_when_moved" in codes
    codes, allowances = warns(mw.clip("kick", 1.0, keys, loose=True))
    assert "floating_when_moved" not in codes
    assert any(a["check"] == "floating_when_moved" and a["parts"] == ["clip:kick"] and a["used"] for a in allowances)
    codes, allowances = warns(mw.clip("kick", 1.0, keys, loose="bones held by nothing but magic"))
    assert any(a["reason"] == "bones held by nothing but magic" for a in allowances)
    # A group declares its pieces loose for every clip.
    g = mw.group("leg_bones", upper, lower, loose=True)
    asset = mw.asset("legs", rig, hips, g, clips=[mw.clip("kick", 1.0, keys)])
    chk = json.loads(core_build(asset, render="none")["check_json"])
    assert "floating_when_moved" not in [w["code"] for w in chk["warnings"]]
    assert any(a["check"] == "floating_when_moved" and set(a["parts"]) == {"upper", "lower"} for a in chk["allowances"])
    with pytest.raises(TypeError):
        mw.clip("x", 1.0, keys, loose=3)


def test_films_at_key_times_and_stated_frame_counts(tmp_path: Path) -> None:
    rig, _ = _rig()
    keys = {0.0: mw.pose(), 0.13: mw.pose(spine=("right", -30.0)), 0.4: mw.pose(spine=("right", 20.0)), 1.0: mw.pose()}
    script = tmp_path / "chop.py"
    script.write_text(
        "import meshwright as mw\n"
        "import sys\n"
        f"sys.path.insert(0, {str(Path(__file__).resolve().parent)!r})\n"
        "from test_slice9c_rig_and_checks import _walker, _rig\n"
        "def build(seed=0):\n"
        "    keys = {0.0: mw.pose(), 0.13: mw.pose(spine=('right', -30.0)), 0.4: mw.pose(spine=('right', 20.0)), 1.0: mw.pose()}\n"
        "    return _walker([mw.clip('chop', 1.0, keys, loop=False)])\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "o", render="film chop: keys", timeout=120)
    assert rep["ok"], rep.get("errors")
    film = Path(rep["files"]["films"]["chop"]).read_bytes()
    assert _png_size(film) == (2048, 768)  # four keys fit one row
    rep12, _ = run_build(script, out_dir=tmp_path / "o12", render="film chop: 12, film chop", timeout=120)
    assert rep12["ok"], rep12.get("errors")
    assert _png_size(Path(rep12["files"]["films"]["chop"]).read_bytes()) in ((2048, 1024), (2048, 768))
    rep_plain, _ = run_build(script, out_dir=tmp_path / "op", render="film chop", timeout=120)
    rep_12only, _ = run_build(script, out_dir=tmp_path / "o12b", render="film chop: 12", timeout=120)
    assert _png_size(Path(rep_12only["files"]["films"]["chop"]).read_bytes()) == (2048, 1024)
    assert _png_size(Path(rep_plain["files"]["films"]["chop"]).read_bytes()) == (2048, 768)
    bad, _ = run_build(script, out_dir=tmp_path / "ob", render="film chop: 40", timeout=120)
    assert not bad["ok"] and "2 to 32 frames" in bad["errors"][0]["message"]
    assert len(keys) == 4
