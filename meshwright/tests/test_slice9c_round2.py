"""Slice 9c round 2: its features with slice 28's (moves on any bone, several rigs, --pack web,
group.scale)."""

from __future__ import annotations

import json
import sys
from pathlib import Path

import meshwright as mw
from meshwright._core import _build_asset_artifacts as core_build
from meshwright._runner import run_build

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_slice9c_rig_and_checks import _walker  # noqa: E402

BONE = "#ccbbaa"


def _rig(prefix: str, x0: float):
    def b(name, head, tail, parent=None):
        return mw.bone(f"{prefix}{name}", head, tail, parent=parent)

    pelvis = b("pelvis", (x0, 0.94, 0), (x0, 1.04, 0))
    spine = b("spine", pelvis.tail, (x0, 1.3, 0), parent=pelvis)
    bones = [pelvis, spine]
    for side, sx in (("l", 1.0), ("r", -1.0)):
        thigh = b(f"thigh_{side}", (x0 + sx * 0.095, 0.92, 0.0), (x0 + sx * 0.085, 0.50, 0.035), parent=pelvis)
        shin = b(f"shin_{side}", thigh.tail, (x0 + sx * 0.08, 0.075, 0.0), parent=thigh)
        foot = b(f"foot_{side}", shin.tail, (x0 + sx * 0.085, 0.03, 0.16), parent=shin)
        bones += [thigh, shin, foot]
    return mw.skeleton(f"{prefix}rig", *bones, root=pelvis), bones


def _parts(bones, prefix: str, x0: float) -> list:
    parts = [mw.box(0.24, 0.12, 0.12, color=BONE, name=f"{prefix}hips").place("center", at=mw.Point(x0, 0.98, 0)).on(bones[0])]
    for bn in bones[2:]:
        parts.append(mw.rod(bn.head, bn.tail, 0.03, color=BONE, name=f"{bn.name}_rod").on(bn))
    return parts


def _dist(a, b) -> float:
    return ((a.x - b.x) ** 2 + (a.y - b.y) ** 2 + (a.z - b.z) ** 2) ** 0.5


def test_plant_with_moves_on_any_bone_and_on_each_rig_of_a_two_rig_asset() -> None:
    rig_a, bones_a = _rig("a_", 0.0)
    rig_b, bones_b = _rig("b_", 0.8)
    # Rig A crouches with slice 28 moves on a thigh and the spine; rig B lunges forward.
    pose = mw.pose(
        a_spine=[("right", -20.0), mw.Point(0, -0.02, 0.01)],
        a_thigh_l=mw.Point(0.01, 0, 0),
        b_spine=("right", -10.0),
    )
    pose = pose.plant(feet=["a_foot_l", "a_foot_r"], root=mw.Point(0, -0.18, 0), rig=rig_a)
    pose = pose.plant(feet=["b_foot_l", "b_foot_r"], root=mw.Point(0, -0.12, 0.14), rig=rig_b)
    # The second plant kept the first rig's solve and moves.
    assert {"a_thigh_l", "a_shin_l", "b_thigh_l", "b_shin_l"} <= set(pose.bones)
    clip = mw.clip("crouch", 2.0, {0.0: mw.pose(), 0.8: pose, 2.0: mw.pose()}, loop=True)
    asset = mw.asset("pair", rig_a, *_parts(bones_a, "a_", 0.0), *_parts(bones_b, "b_", 0.8), rigs=[rig_b], clips=[clip])
    check = json.loads(core_build(asset, render="none")["check_json"])
    assert "clip_below_ground" not in [w["code"] for w in check["warnings"]]
    for t in (0.27, 0.53, 0.8, 1.2, 1.6):
        for rig, feet in ((rig_a, ("a_foot_l", "a_foot_r")), (rig_b, ("b_foot_l", "b_foot_r"))):
            for foot in feet:
                rest = next(b for b in rig.bones if b.name == foot).head
                got = mw._core._sample_bone_world_position(rig, clip, foot, t)
                assert _dist(got, rest) < 1e-3, (foot, t, _dist(got, rest))
        # Both bodies did move.
        if t == 0.8:
            for rig, name in ((rig_a, "a_spine"), (rig_b, "b_spine")):
                rest = next(b for b in rig.bones if b.name == name).head
                assert _dist(mw._core._sample_bone_world_position(rig, clip, name, t), rest) > 0.1


def test_only_with_pack_web(tmp_path: Path) -> None:
    script = tmp_path / "walker.py"
    script.write_text(
        "import meshwright as mw\n"
        "import sys\n"
        f"sys.path.insert(0, {str(Path(__file__).resolve().parent)!r})\n"
        "from test_slice9c_rig_and_checks import _walker\n"
        "def build(seed=0):\n"
        "    keys = {0.0: mw.pose(), 0.5: mw.pose(spine=('right', -30.0)), 1.0: mw.pose()}\n"
        "    return _walker([mw.clip('bow', 1.0, keys)])\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "o", render="none", only="sole_*, hips", pack="web", timeout=120)
    assert rep["ok"], rep.get("errors")
    assert rep["only"] == "sole_*, hips"
    assert {p["name"] for p in rep["parts"]} == {"hips", "sole_l", "sole_r"}
    assert rep["pack"]["mode"] == "web"
    glb = Path(rep["files"]["glb"])
    assert glb.is_file() and b"KHR_mesh_quantization" in glb.read_bytes()[:20000]
    assert _walker  # the helper the script imports


def test_loose_group_stays_loose_when_scaled() -> None:
    rig, bones = _rig("", 0.0)
    shin_l = bones[3]
    upper = mw.box(0.05, 0.2, 0.05, color=BONE, name="upper").place("center", at=mw.Point(0.09, 0.7, 0.02)).on(bones[2])
    lower = mw.box(0.05, 0.2, 0.05, color=BONE, name="lower").place("top", at=mw.Point(0.085, 0.6, 0.02)).on(shin_l)
    hips = mw.box(0.24, 0.12, 0.12, color=BONE, name="hips").place("center", at=mw.Point(0, 0.86, 0)).on(bones[0])
    keys = {0.0: mw.pose(), 0.5: mw.pose(shin_l=("right", -70.0)), 1.0: mw.pose()}
    plain = mw.group("legs_plain", upper, lower).scale(1.2, around=mw.Point(0.09, 0.6, 0.02))
    asset = mw.asset("legs", rig, hips, plain, clips=[mw.clip("kick", 1.0, keys)])
    chk = json.loads(core_build(asset, render="none")["check_json"])
    assert "floating_when_moved" in [w["code"] for w in chk["warnings"]]
    loose = mw.group("leg_bones", upper, lower, loose=True).scale(1.2, around=mw.Point(0.09, 0.6, 0.02))
    asset = mw.asset("legs", rig, hips, loose, clips=[mw.clip("kick", 1.0, keys)])
    chk = json.loads(core_build(asset, render="none")["check_json"])
    assert "floating_when_moved" not in [w["code"] for w in chk["warnings"]]
    assert any(a["check"] == "floating_when_moved" and a["used"] for a in chk["allowances"])
