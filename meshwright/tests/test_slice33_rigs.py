"""Slice 33: standard rigs fitted from landmarks, automatic skinning, ready-made clips, motion checks."""

from __future__ import annotations

import json
import math
import shutil
import subprocess
import textwrap
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _core
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
SKELETON = REPO_ROOT / "tests" / "assets" / "web_frozen" / "skeleton_warrior.py"
GODOT_BIN = shutil.which("godot")

# Godot's SkeletonProfileHumanoid bones (without fingers); every one must be in a humanoid rig.
GODOT_HUMANOID = [
    "Root", "Hips", "Spine", "Chest", "UpperChest", "Neck", "Head",
    "LeftShoulder", "LeftUpperArm", "LeftLowerArm", "LeftHand",
    "RightShoulder", "RightUpperArm", "RightLowerArm", "RightHand",
    "LeftUpperLeg", "LeftLowerLeg", "LeftFoot", "LeftToes",
    "RightUpperLeg", "RightLowerLeg", "RightFoot", "RightToes",
]
GODOT_FINGERS = [f"{s}{f}{p}" for s in ("Left", "Right") for f in ("Thumb", "Index", "Middle", "Ring", "Little")
                 for p in (("Metacarpal", "Proximal", "Distal") if f == "Thumb" else ("Proximal", "Intermediate", "Distal"))]

LANDMARKS = dict(hips=(0, 0.95, 0), neck=(0, 1.45, 0.0), head=(0, 1.75, 0.02), shoulder=(0.19, 1.42, 0),
                 elbow=(0.48, 1.42, -0.02), wrist=(0.74, 1.42, 0), knee=(0.1, 0.52, 0.02), ankle=(0.1, 0.08, -0.02),
                 toe=(0.1, 0.0, 0.17))


def _bones(sk) -> dict:
    return {b.name: b for b in sk.bones}


def _xyz(p) -> tuple[float, float, float]:
    return (p.x, p.y, p.z)


# ---------------------------------------------------------------------------------------------
# Fitting
# ---------------------------------------------------------------------------------------------


def test_humanoid_from_landmarks_has_godot_names_and_mirrors() -> None:
    sk = mw.rig.humanoid(**LANDMARKS)
    b = _bones(sk)
    for n in GODOT_HUMANOID:
        assert n in b, n
    assert not any(n in b for n in GODOT_FINGERS)
    assert _xyz(b["LeftUpperArm"].head) == pytest.approx((0.19, 1.42, 0.0))
    for n in ("UpperArm", "LowerArm", "Hand", "UpperLeg", "LowerLeg", "Foot", "Toes"):
        lh, rh = _xyz(b[f"Left{n}"].head), _xyz(b[f"Right{n}"].head)
        assert rh == pytest.approx((-lh[0], lh[1], lh[2]))
    assert b["Head"].tail.y == pytest.approx(1.75)
    assert mw.rig.kind(sk) == "humanoid"


def test_humanoid_fingers_are_optional_and_named_for_godot() -> None:
    sk = mw.rig.humanoid(**LANDMARKS, thumb=(0.8, 1.40, 0.05),
                         fingers=(0.92, 1.42, 0.0))
    b = _bones(sk)
    for n in GODOT_FINGERS:
        assert n in b, n


def test_bad_landmarks_are_refused_with_what_to_move() -> None:
    with pytest.raises(ValueError, match="head top"):
        mw.rig.humanoid(**dict(LANDMARKS, head=(0, 1.3, 0)))
    with pytest.raises(ValueError, match="missing landmarks"):
        mw.rig.humanoid(hips=(0, 1, 0), neck=(0, 1.5, 0), head=(0, 1.8, 0))
    # A knee bent the wrong way (backward) is refused and says how far to move it.
    with pytest.raises(ValueError, match="move it"):
        mw.rig.humanoid(**dict(LANDMARKS, knee=(0.1, 0.52, -0.12)))
    # Without mirroring, the sides must be on their own sides.
    with pytest.raises(ValueError):
        mw.rig.humanoid(**dict(LANDMARKS, mirror=False, shoulder=((-0.19, 1.42, 0), (0.19, 1.42, 0)),
                               elbow=((0.48, 1.42, -0.02), (-0.48, 1.42, -0.02))))
    with pytest.raises(ValueError, match="build"):
        mw.rig.humanoid(**LANDMARKS, build="heavy")
    with pytest.raises(ValueError):
        mw.rig.humanoid(**dict(LANDMARKS, wrist=(0.74, 1.42, float("nan"))))
    assert issubclass(mw.rig.Error, ValueError)


def test_a_straight_knee_is_nudged_not_refused() -> None:
    sk = mw.rig.humanoid(**dict(LANDMARKS, knee=(0.1, 0.52, 0.0), ankle=(0.1, 0.08, 0.0)))
    b = _bones(sk)
    up = b["LeftUpperLeg"]
    lo = b["LeftLowerLeg"]
    d1 = [lo.head.x - up.head.x, lo.head.y - up.head.y, lo.head.z - up.head.z]
    d2 = [lo.tail.x - lo.head.x, lo.tail.y - lo.head.y, lo.tail.z - lo.head.z]
    cos = sum(a * c for a, c in zip(d1, d2)) / math.dist((0, 0, 0), d1) / math.dist((0, 0, 0), d2)
    assert 1.0 > cos > math.cos(math.radians(10)), "a small bend toward the front"
    assert lo.head.z > 0.0


def test_size_form_scales_and_builds_differ() -> None:
    a = _bones(mw.rig.humanoid(height=1.8))
    t = _bones(mw.rig.humanoid(height=2.4, build="heavy"))
    s = _bones(mw.rig.humanoid(height=1.75, build="slender"))
    assert a["Head"].tail.y == pytest.approx(1.8)
    assert t["Head"].tail.y == pytest.approx(2.4)
    assert s["Head"].tail.y == pytest.approx(1.75)
    assert t["LeftUpperArm"].head.x / 2.4 > s["LeftUpperArm"].head.x / 1.75, "heavy shoulders are broader"
    assert t["LeftFoot"].head.y > 0 and t["LeftToes"].tail.y >= 0
    # A landmark given beside the size form wins.
    long = _bones(mw.rig.humanoid(height=2.4, build="heavy", wrist=(1.5, 1.8, 0.0)))
    assert long["LeftHand"].head.x == pytest.approx(1.5)
    with pytest.raises(ValueError):
        mw.rig.humanoid(height=1.8, build="lanky")


def test_quadruped_size_form_and_refusals() -> None:
    sk = mw.rig.quadruped(height=0.8)
    b = _bones(sk)
    for n in ("Root", "Hips", "Spine1", "Chest", "Neck1", "Head", "Jaw", "Tail1", "LeftThigh", "LeftShin",
              "LeftHindFoot", "LeftHindToes", "RightUpperArm", "RightForearm", "RightFrontFoot", "RightFrontToes"):
        assert n in b, n
    assert mw.rig.kind(sk) == "quadruped"
    assert mw.rig.four_legged is mw.rig.quadruped or callable(mw.rig.four_legged)
    heavy = _bones(mw.rig.quadruped(height=0.8, build="heavy"))
    assert heavy["LeftThigh"].head.x > b["LeftThigh"].head.x
    with pytest.raises(ValueError):
        mw.rig.quadruped(height=0.8, build="tiny")
    with pytest.raises(ValueError):
        mw.rig.quadruped(hips=(0, 0.7, -0.4))


# ---------------------------------------------------------------------------------------------
# Clips
# ---------------------------------------------------------------------------------------------


def test_every_humanoid_and_quadruped_clip_exists_and_loops_or_not() -> None:
    sk = mw.rig.humanoid(height=1.8)
    clips = sk.clips()
    assert [c.name for c in clips] == list(mw.rig.HUMANOID_CLIPS)
    loops = {c.name: c.loop for c in clips}
    for n in ("idle", "walk", "run", "crouch", "wave"):
        assert loops[n], n
    for n in ("jump", "attack", "hit", "die", "sit"):
        assert not loops[n], n
    q = mw.rig.quadruped(height=0.8).clips()
    assert [c.name for c in q] == list(mw.rig.QUADRUPED_CLIPS)
    ql = {c.name: c.loop for c in q}
    assert ql["walk"] and ql["trot"] and ql["run"] and ql["idle"]
    assert not ql["die"] and not ql["lie"] and not ql["sit"]


def test_loop_clips_close() -> None:
    for sk in (mw.rig.humanoid(height=1.8), mw.rig.quadruped(height=0.8)):
        for c in sk.clips():
            if not c.loop:
                continue
            keys = c.keys
            t0, t1 = min(keys), max(keys)
            # The last key is one step short of the end; the loop wraps to the first key, so the
            # last key must be close to the first (no pop).
            a = _core._pose_quats(keys[t0])[0]
            b = _core._pose_quats(keys[t1])[0]
            worst = max(abs(x - y) for n in a for x, y in zip(a[n], b[n]))
            assert worst < 0.12, (c.name, worst)


def _foot_lows(sk, clip, feet):
    out = []
    for t, pose in sorted(clip.keys.items()):
        w = _core._pose_world(sk, pose)
        out.append((t, {f: w[f][0][1] for f in feet}))
    return out


def test_walk_feet_are_planted_and_never_under_the_ground() -> None:
    sk = mw.rig.humanoid(height=1.8)
    walk = sk.clip("walk")
    lows = _foot_lows(sk, walk, ["LeftToes", "RightToes"])
    rest = {f: _bones(sk)[f].head.y for f in ("LeftToes", "RightToes")}
    for _, ys in lows:
        for f, y in ys.items():
            assert y >= rest[f] - 1e-4, (f, y)
    # Each foot spends a long stretch at exactly its rest height (planted).
    for f in rest:
        planted = sum(1 for _, ys in lows if abs(ys[f] - rest[f]) < 2e-3)
        assert planted >= len(lows) * 0.45, (f, planted, len(lows))


@pytest.mark.parametrize(("kind", "clip", "share"), [
    ("humanoid", "run", 0.3),
    ("quadruped", "walk", 0.6),
    ("quadruped", "trot", 0.42),
    ("quadruped", "run", 0.28),
])
def test_gaits_plant_every_foot_and_none_goes_under(kind: str, clip: str, share: float) -> None:
    if kind == "humanoid":
        sk, feet = mw.rig.humanoid(height=1.8), ["LeftToes", "RightToes"]
    else:
        sk = mw.rig.quadruped(height=0.8)
        feet = ["LeftHindToes", "RightHindToes", "LeftFrontToes", "RightFrontToes"]
    c = sk.clip(clip)
    lows = _foot_lows(sk, c, feet)
    rest = {f: _bones(sk)[f].head.y for f in feet}
    for _, ys in lows:
        for f, y in ys.items():
            assert y >= rest[f] - 1e-4, (clip, f, y)
    for f in feet:
        planted = sum(1 for _, ys in lows if abs(ys[f] - rest[f]) < 2e-3)
        assert planted >= len(lows) * share, (clip, f, planted, len(lows))


def test_die_and_lie_end_on_the_ground() -> None:
    sk = mw.rig.humanoid(height=1.8)
    die = sk.clip("die")
    t = max(die.keys)
    w = _core._pose_world(sk, die.keys[t])
    assert w["Hips"][0][1] < 0.45, "the hips are down"
    q = mw.rig.quadruped(height=0.8)
    for name in ("lie", "die"):
        c = q.clip(name)
        w = _core._pose_world(q, c.keys[max(c.keys)])
        assert w["Chest"][0][1] < 0.5, name


def _quats(clip) -> list:
    return [(t, _core._pose_quats(clip.keys[t])) for t in sorted(clip.keys)]


def test_dials_change_the_clip_and_the_same_dials_give_the_same_clip() -> None:
    sk = mw.rig.humanoid(height=1.8)
    a = sk.clip("walk", weight=0.9, energy=0.2)
    b = sk.clip("walk", weight=0.9, energy=0.2)
    c = sk.clip("walk", weight=0.1, energy=0.9)
    assert a.seconds == b.seconds and _quats(a) == _quats(b)
    assert a.seconds != c.seconds or _quats(a) != _quats(c)
    fast = sk.clip("run", speed=2.0)
    assert fast.seconds < sk.clip("run").seconds
    left = sk.clip("attack", handed="left")
    right = sk.clip("attack")
    assert _quats(left) != _quats(right)
    travel = sk.clip("walk", travel=True)
    assert travel.name == "walk_travel" and not travel.loop
    w = _core._pose_world(sk, travel.keys[max(travel.keys)])
    assert w["Root"][0][2] > 0.3, "root motion moves forward"
    with pytest.raises(TypeError):
        sk.clip("walk", wobble=1.0)
    with pytest.raises(ValueError):
        sk.clip("walk", speed=9.0)
    with pytest.raises(ValueError):
        sk.clip("fly")
    with pytest.raises(ValueError):
        mw.skeleton("x", mw.bone("a", (0, 0, 0), (0, 1, 0))).clip("walk")


# ---------------------------------------------------------------------------------------------
# Building: weights, checks, examples
# ---------------------------------------------------------------------------------------------


def _build_script(tmp_path: Path, name: str, body: str, timeout: float = 300) -> dict:
    p = tmp_path / f"{name}.py"
    p.write_text(textwrap.dedent(body), encoding="utf-8")
    rep, _ = run_build(p, out_dir=tmp_path / name, render="none", timeout=timeout)
    assert rep["ok"], rep.get("errors")
    return rep


FIGURE = """
import meshwright as mw

def figure(rig):
    b = {x.name: x for x in rig.bones}
    def cap(n, r, r2=None):
        return mw.capsule(b[n].head, b[n].tail, radius=r, end_radius=r2 or r)
    shapes = [mw.ellipsoid(0.16, 0.12, 0.11).move(up=b["Hips"].head.y + 0.02),
              mw.ellipsoid(0.15, 0.2, 0.11).move(up=b["Chest"].head.y),
              mw.ellipsoid(0.19, 0.13, 0.11).move(up=b["UpperChest"].head.y + 0.05),
              cap("Neck", 0.05), mw.ellipsoid(0.09, 0.115, 0.1).move(up=b["Head"].at(0.5).y)]
    for s in ("Left", "Right"):
        x = 1.0 if s == "Left" else -1.0
        shapes += [cap(s + "UpperArm", 0.05, 0.04), cap(s + "LowerArm", 0.04, 0.032), cap(s + "Hand", 0.03),
                   cap(s + "UpperLeg", 0.075, 0.055), cap(s + "LowerLeg", 0.05, 0.038),
                   mw.ellipsoid(0.045, 0.04, 0.12).move(left=b[s + "Foot"].head.x, up=0.04, front=0.06)]
    return mw.blob(*shapes, blend=0.03, detail=0.014, budget=4000, color="#b08868", name="body")
"""


def test_bound_figure_with_every_clip_builds_clean_and_deterministic(tmp_path: Path) -> None:
    script = FIGURE + """
def build(seed=0):
    rig = mw.rig.humanoid(height=1.8)
    return mw.asset("fig", rig.bind(figure(rig)), rig, clips=rig.clips(), budget=12000)
"""
    a = _build_script(tmp_path, "fig_a", script)
    b = _build_script(tmp_path, "fig_b", script)
    ga = (tmp_path / "fig_a" / "fig.glb").read_bytes()
    gb = (tmp_path / "fig_b" / "fig.glb").read_bytes()
    assert ga == gb, "same script, same bytes"
    motion = {"foot_sinks", "foot_slides", "limb_through_body", "joint_bends_backward", "clip_below_ground",
              "skin_unweighted", "skin_crosses_gap"}
    assert not [w for w in a["warnings"] if w["code"] in motion], a["warnings"]
    assert '"auto"' in json.dumps(a.get("rig")), "the report names the automatic binding"
    assert len(a["clips"]) == 10


def test_motion_checks_catch_each_fault(tmp_path: Path) -> None:
    script = FIGURE + """
def build(seed=0):
    rig = mw.rig.humanoid(height=1.8)
    sink = mw.clip("sink", 1.0, {0.0: mw.pose(), 0.5: mw.pose(root=mw.Point(0.0, -0.08, 0.0)), 1.0: mw.pose()}, loop=False)
    slide = mw.clip("slide", 1.0, {0.0: mw.pose(), 1.0: mw.pose(LeftUpperLeg=("left", 6))}, loop=False)
    back = mw.clip("back", 1.0, {0.0: mw.pose(), 1.0: mw.pose(LeftLowerLeg=("right", 40))}, loop=False)
    through = mw.clip("through", 1.0, {0.0: mw.pose(), 1.0: mw.pose(LeftUpperArm=("back", 90), LeftLowerArm=("back", 100))}, loop=False)
    return mw.asset("faults", rig.bind(figure(rig)), rig, clips=[sink, slide, back, through], budget=12000)
"""
    rep = _build_script(tmp_path, "faults", script)
    got = {(w["code"], w.get("clip")) for w in rep["warnings"]}
    assert ("foot_sinks", "sink") in got, got
    assert ("foot_slides", "slide") in got, got
    assert ("joint_bends_backward", "back") in got, got
    assert ("limb_through_body", "through") in got, got
    for w in rep["warnings"]:
        if w["code"] in ("foot_sinks", "foot_slides", "joint_bends_backward", "limb_through_body"):
            assert w["class"] == "defect"
            assert w.get("bones") and w.get("time_s") is not None


def test_motion_checks_catch_the_skeleton_warriors_lunges(tmp_path: Path) -> None:
    rep, _ = run_build(SKELETON, out_dir=tmp_path / "skel", render="none", timeout=300)
    assert rep["ok"], rep.get("errors")
    sinks = [w for w in rep["warnings"] if w["code"] == "foot_sinks"]
    assert sinks, "its feet go under the ground in its lunges"
    assert all(w.get("clip") for w in sinks)


def test_bind_refuses_what_it_cannot_skin() -> None:
    rig = mw.rig.humanoid(height=1.8)
    with pytest.raises(TypeError):
        rig.bind("body")
    other = mw.skeleton("other", mw.bone("a", (0, 0, 0), (0, 1, 0)))
    part = mw.box(0.2, 0.2, 0.2, color="#888888", name="p")
    bound = part.skin(rig)
    assert isinstance(bound, mw.Part)
    with pytest.raises((TypeError, ValueError)):
        part.skin(other, "nope")


@pytest.mark.parametrize("name", ["rig_troll", "rig_elf", "rig_wolf"])
@pytest.mark.parametrize("style", [None, "flat", "toon", "painted", "realistic"])
def test_examples_build_clean_in_every_style(tmp_path: Path, name: str, style: str | None) -> None:
    rep, _ = run_build(REPO_ROOT / "examples" / f"{name}.py", out_dir=tmp_path / "o", render="none", style=style,
                       quality="draft", timeout=600)
    assert rep["ok"], rep.get("errors")
    assert rep["clean"], [(w["code"], w["message"][:120]) for w in rep["warnings"]]
    want = 9 if name == "rig_wolf" else 10
    assert len(rep["clips"]) == want


def _godot(script: str, *args: object) -> tuple[int, dict]:
    proc = subprocess.run([GODOT_BIN, "--headless", "--script", str(REPO_ROOT / "tools" / script), "--", *map(str, args)],
                          cwd=REPO_ROOT, capture_output=True, text=True, timeout=120, check=False)
    line = next(ln for ln in reversed(proc.stdout.splitlines()) if ln.strip().startswith("{"))
    return proc.returncode, json.loads(line)


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_each_rig_with_its_clips_maps_the_humanoids_and_retargets_the_walk(tmp_path: Path) -> None:
    glbs = {}
    for name in ("rig_troll", "rig_elf", "rig_wolf"):
        rep, _ = run_build(REPO_ROOT / "examples" / f"{name}.py", out_dir=tmp_path / name, render="none", timeout=600)
        assert rep["ok"], rep.get("errors")
        glbs[name] = rep["files"]["glb"]
        code, out = _godot("godot_check.gd", glbs[name])
        assert code == 0
        want = mw.rig.QUADRUPED_CLIPS if name == "rig_wolf" else mw.rig.HUMANOID_CLIPS
        assert sorted(out["animations"]) == sorted(want), out["animations"]
    # Both humanoids map to SkeletonProfileHumanoid with no required bone missing, and the troll's
    # walk on the elf keeps the feet on the ground.
    code, out = _godot("godot_rig_check.gd", glbs["rig_troll"], glbs["rig_elf"], "walk")
    assert code == 0, out
    for prof in out["profiles"].values():
        assert prof["missing"] == []
    for foot in out["retarget"]["feet"].values():
        assert foot["sink_m"] < 0.015 and foot["planted_share"] > 0.3, foot
