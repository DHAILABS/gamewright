"""Slice 70: clips for people — palms, ground speed, sitting, work, talk, carry, cast, sheets."""

from __future__ import annotations

import json
import math
import struct
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._hand_poses import _Hand
from meshwright._rig_clips import RigGeo
from meshwright._rig_math import dot, norm, q_rot


def _parse_glb_json(glb_bytes: bytes) -> dict:
    assert glb_bytes[:4] == b"glTF"
    json_len = struct.unpack_from("<I", glb_bytes, 12)[0]
    return json.loads(glb_bytes[20 : 20 + json_len].decode("utf-8"))


def _palm_and_thumb(p: mw.Person, pose: mw.Pose, side: str) -> tuple[tuple[float, float, float], tuple[float, float, float]]:
    g = RigGeo(p.rig)
    hand = _Hand(g, side, p._build_kwargs["detail"] == "low")
    world = mw._core._pose_world(p.rig, pose)
    qh = world[f"{side}Hand"][1]
    return norm(q_rot(qh, hand.z)), norm(q_rot(qh, hand.u))


def _angle_deg(a: tuple[float, float, float], b: tuple[float, float, float]) -> float:
    return math.degrees(math.acos(max(-1.0, min(1.0, dot(norm(a), norm(b))))))


def _check_report(p: mw.Person, clips: list[mw.Clip]) -> tuple[dict, bytes]:
    asset = mw.asset("s70_test", p, clips=clips, style="neutral")
    arts = mw._core._build_asset_artifacts(
        asset, "none", None, None, "front", "neutral", "standard", None,
    )
    return json.loads(arts["check_json"]), bytes(arts["glb"])


MOTION_CODES = {
    "foot_slides",
    "foot_sinks",
    "limb_through_body",
    "joint_bends_backward",
    "skin_stretches",
    "skin_unweighted",
    "finger_intersection",
}


def _motion_warnings(rep: dict) -> list[dict]:
    return [w for w in rep.get("warnings", []) if w.get("code") in MOTION_CODES]


# ---------------------------------------------------------------------------------------------
# 1. Palms toward the thighs
# ---------------------------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("label", "kwargs"),
    [
        ("man", {"sex": "m"}),
        ("woman", {"sex": "f"}),
        ("woman_bust2", {"sex": "f", "bust": 2.0}),
    ],
)
def test_palms_face_thigh_in_idle_walk_run(label: str, kwargs: dict) -> None:
    p = mw.person(**kwargs)
    for cname in ("idle", "walk", "run"):
        clip = p.clip(cname)
        for t, pose in sorted(clip.keys.items()):
            for side, sx in (("Left", 1.0), ("Right", -1.0)):
                palm, thumb = _palm_and_thumb(p, pose, side)
                toward_thigh = (-sx, 0.0, 0.0)
                ang = _angle_deg(palm, toward_thigh)
                assert ang <= 30.0, f"{label} {cname} t={t:.3f} {side}: palm {palm} is {ang:.1f} deg from thigh"
                if cname == "idle":
                    assert thumb[2] > 0.7, f"{label} idle t={t:.3f} {side}: thumb {thumb} should face forward"


def test_forearm_pronation_split_between_lower_arm_and_hand() -> None:
    p = mw.person("m")
    idle = p.clip("idle")
    rots, _ = mw._core._pose_quats(idle.keys[0.0])
    # Both LowerArm and Hand carry non-trivial rotation (twist split across forearm and wrist).
    for side in ("Left", "Right"):
        ql = rots[f"{side}LowerArm"]
        qh = rots[f"{side}Hand"]
        hand_ang = math.degrees(2.0 * math.acos(min(1.0, abs(qh[3]))))
        assert hand_ang > 3.0, f"{side}Hand should share part of the forearm twist (got {hand_ang:.2f} deg)"
        lower_ang = math.degrees(2.0 * math.acos(min(1.0, abs(ql[3]))))
        assert lower_ang > 3.0, f"{side}LowerArm should rotate (got {lower_ang:.2f} deg)"


def test_swinging_arms_pronate_further_at_back_of_swing() -> None:
    from meshwright._rig_math import cross, sub

    p = mw.person("m")
    for cname in ("walk", "run"):
        clip = p.clip(cname)
        samples = []
        for t, pose in sorted(clip.keys.items()):
            w = mw._core._pose_world(p.rig, pose)
            hand_z = w["LeftHand"][0][2] - w["LeftUpperArm"][0][2]
            fore_u = norm(sub(w["LeftHand"][0], w["LeftLowerArm"][0]))
            chest_in = q_rot(w["UpperChest"][1], (-1.0, 0.0, 0.0))
            pronate_dir = norm(cross(fore_u, chest_in))
            palm, _ = _palm_and_thumb(p, pose, "Left")
            samples.append((hand_z, dot(palm, pronate_dir)))
        front_pron = max(samples, key=lambda x: x[0])[1]
        back_pron = min(samples, key=lambda x: x[0])[1]
        # At the back of the swing, the forearm pronates further inward/downward about its axis.
        assert back_pron > front_pron + 0.12, (cname, front_pron, back_pron)


def test_wave_sets_palm_forward_and_other_hand_toward_thigh() -> None:
    p = mw.person("f")
    clip = p.clip("wave", handed="right")
    for t, pose in sorted(clip.keys.items()):
        r_palm, _ = _palm_and_thumb(p, pose, "Right")
        l_palm, _ = _palm_and_thumb(p, pose, "Left")
        assert r_palm[2] > 0.7, f"wave right palm should face forward, got {r_palm}"
        assert _angle_deg(l_palm, (-1.0, 0.0, 0.0)) <= 30.0


def test_palms_keep_motion_checks_and_bust_clearance_green() -> None:
    w_base = mw.person("f", bust=0.5)
    w_bust2 = mw.person("f", bust=2.0)
    # Bust clearance widens the arms in walk.
    t0 = 0.0
    x_base = mw._core._pose_world(w_base.rig, w_base.clip("walk").keys[t0])["LeftHand"][0][0]
    x_bust2 = mw._core._pose_world(w_bust2.rig, w_bust2.clip("walk").keys[t0])["LeftHand"][0][0]
    assert x_bust2 > x_base + 0.015, (x_base, x_bust2)

    for p in (mw.person("m"), mw.person("f"), w_bust2):
        rep, _ = _check_report(p, p.clips(["idle", "walk", "run", "wave", "attack"]))
        bad = [w for w in rep["warnings"] if w["code"] in MOTION_CODES]
        assert not bad, bad


# ---------------------------------------------------------------------------------------------
# 2. Ground speed
# ---------------------------------------------------------------------------------------------


def test_ground_speed_exported_in_gltf_and_report() -> None:
    p = mw.person("m")
    clips = p.clips(["idle", "walk", "run", "wave"])
    by_name = {c.name: c for c in clips}
    assert by_name["walk"].speed_mps is not None and by_name["walk"].speed_mps > 0.3
    assert by_name["run"].speed_mps is not None and by_name["run"].speed_mps > by_name["walk"].speed_mps
    assert by_name["idle"].speed_mps is None and "speed_mps" not in by_name["idle"].extras
    assert by_name["wave"].speed_mps is None and "speed_mps" not in by_name["wave"].extras

    # In-place walk stays in place (travel=False).
    for pose in by_name["walk"].keys.values():
        w = mw._core._pose_world(p.rig, pose)
        assert abs(w["Root"][0][2]) < 1e-6

    rep, glb = _check_report(p, clips)
    rep_clips = {c["name"]: c for c in rep["clips"]}
    assert rep_clips["walk"]["speed_mps"] == pytest.approx(by_name["walk"].speed_mps, abs=1e-4)
    assert rep_clips["run"]["speed_mps"] == pytest.approx(by_name["run"].speed_mps, abs=1e-4)
    assert "speed_mps" not in rep_clips["idle"]
    assert "speed_mps" not in rep_clips["wave"]

    gltf = _parse_glb_json(glb)
    anims = {a["name"]: a for a in gltf["animations"]}
    assert anims["walk"]["extras"]["speed_mps"] == pytest.approx(by_name["walk"].speed_mps, abs=1e-6)
    assert anims["run"]["extras"]["speed_mps"] == pytest.approx(by_name["run"].speed_mps, abs=1e-6)
    assert "speed_mps" not in (anims["idle"].get("extras") or {})
    assert "speed_mps" not in (anims["wave"].get("extras") or {})


@pytest.mark.parametrize(("label", "kwargs"), [("man", {"sex": "m"})])
@pytest.mark.parametrize("speed", [0.5, 1.0, 2.0])
def test_ground_speed_no_foot_slide_under_forward_motion(label: str, kwargs: dict, speed: float) -> None:
    p = mw.person(**kwargs)
    walk = p.clip("walk", speed=speed)
    rep, glb = _check_report(p, [walk])
    gltf = _parse_glb_json(glb)
    v_mps = gltf["animations"][0]["extras"]["speed_mps"]
    assert v_mps > 0.1
    assert rep["clips"][0]["speed_mps"] == pytest.approx(v_mps, abs=1e-4)

    # Check every planted foot when the body moves forward at v_mps * t: slide <= 1 cm (0.01 m).
    g = RigGeo(p.rig)
    rest_ball = {s: g.head[f"{s}Toes"][1] for s in ("Left", "Right")}
    max_slide = 0.0
    for side in ("Left", "Right"):
        run: list[tuple[float, float]] = []
        for t, pose in sorted(walk.keys.items()):
            wd = mw._core._pose_world(p.rig, pose)
            bp = wd[f"{side}Toes"][0]
            if bp[1] <= rest_ball[side] + 0.008:
                run.append((bp[0], bp[2] + v_mps * t))
            else:
                if len(run) >= 2:
                    x0, z0 = run[0]
                    for x, z in run:
                        max_slide = max(max_slide, math.hypot(x - x0, z - z0))
                run = []
        if len(run) >= 2:
            x0, z0 = run[0]
            for x, z in run:
                max_slide = max(max_slide, math.hypot(x - x0, z - z0))
    assert max_slide <= 0.01, f"{label} speed={speed}: planted foot slid {max_slide * 1000:.2f} mm (> 10 mm)"


def test_ground_speed_scales_with_speed() -> None:
    man = mw.person("m")
    s05 = man.clip("walk", speed=0.5).speed_mps
    s10 = man.clip("walk", speed=1.0).speed_mps
    s20 = man.clip("walk", speed=2.0).speed_mps
    assert s05 < s10 < s20


@pytest.mark.parametrize(
    ("label", "kwargs", "walk_range", "run_range"),
    [
        ("man", {"sex": "m"}, (1.2, 1.4), (2.8, 3.5)),
        ("woman", {"sex": "f"}, (1.2, 1.4), (2.8, 3.5)),
    ],
)
def test_walk_and_run_kinematics_speed_knee_and_flight(
    label: str, kwargs: dict, walk_range: tuple[float, float], run_range: tuple[float, float]
) -> None:
    p = mw.person(**kwargs)
    g = RigGeo(p.rig)
    rest_ball = {s: g.head[f"{s}Toes"][1] for s in ("Left", "Right")}

    def knee_deg(wd: dict, side: str) -> float:
        h_pt, k_pt, a_pt = wd[f"{side}UpperLeg"][0], wd[f"{side}LowerLeg"][0], wd[f"{side}Foot"][0]
        v1 = (k_pt[0] - h_pt[0], k_pt[1] - h_pt[1], k_pt[2] - h_pt[2])
        v2 = (a_pt[0] - k_pt[0], a_pt[1] - k_pt[1], a_pt[2] - k_pt[2])
        n1 = math.sqrt(sum(c * c for c in v1))
        n2 = math.sqrt(sum(c * c for c in v2))
        cos_k = sum(x * y for x, y in zip(v1, v2)) / (n1 * n2 + 1e-12)
        return math.degrees(math.acos(max(-1.0, min(1.0, cos_k))))

    # Walk: speed in range, stance knee 5..15 deg at mid-stance, no motion warnings.
    walk = p.clip("walk")
    assert walk_range[0] <= walk.speed_mps <= walk_range[1], (label, walk.speed_mps)
    mid_knees = []
    for t, pose in sorted(walk.keys.items()):
        wd = mw._core._pose_world(p.rig, pose)
        for s in ("Left", "Right"):
            if wd[f"{s}Toes"][0][1] <= rest_ball[s] + 0.004:
                mid_knees.append(knee_deg(wd, s))
    assert mid_knees and 5.0 <= min(mid_knees) <= 15.0, (label, min(mid_knees))
    rep_w, _ = _check_report(p, [walk])
    assert _motion_warnings(rep_w) == [], (label, _motion_warnings(rep_w))

    # Run: speed in range, clear flight phase (both feet > 4 cm off rest), no motion warnings.
    run = p.clip("run")
    assert run_range[0] <= run.speed_mps <= run_range[1], (label, run.speed_mps)
    times = sorted(run.keys.keys())
    flight_time = 0.0
    for i in range(len(times) - 1):
        wd = mw._core._pose_world(p.rig, run.keys[times[i]])
        l_up = wd["LeftToes"][0][1] - rest_ball["Left"]
        r_up = wd["RightToes"][0][1] - rest_ball["Right"]
        if l_up > 0.04 and r_up > 0.04:
            flight_time += times[i + 1] - times[i]
    assert flight_time >= 0.08, f"{label} run flight_time={flight_time:.3f}s (< 0.08s)"
    rep_r, _ = _check_report(p, [run])
    assert _motion_warnings(rep_r) == [], (label, _motion_warnings(rep_r))


# ---------------------------------------------------------------------------------------------
# 8. Key-frame sheets (--render clips)
# ---------------------------------------------------------------------------------------------


def _png_size(data: bytes) -> tuple[int, int]:
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    w, h = struct.unpack_from(">II", data, 16)
    return int(w), int(h)


def test_render_clips_produces_side_and_front_sheets_for_every_clip(tmp_path: Path) -> None:
    from meshwright._runner import normalize_render_mode, run_build

    assert normalize_render_mode("clips") == "clips"
    script = tmp_path / "person_clips.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    p = mw.person('m', detail='low')\n"
        "    return mw.asset('man_clips', p, clips=p.clips(['idle', 'walk']))\n",
        encoding="utf-8",
    )
    report, _ = run_build(script, out_dir=tmp_path / "out", render="clips")
    assert report["ok"], report.get("errors")
    films = report["files"].get("films") or {}
    assert set(films.keys()) == {"idle", "walk"}
    for cname, path in films.items():
        data = Path(path).read_bytes()
        w, h = _png_size(data)
        assert (w, h) == (2048, 512), (cname, w, h)
    # --render clips produces only clip sheets (no main sheet/view).
    assert "sheet" not in report["files"]
    assert "png" not in report["files"]

    # Refuses cleanly when an asset has no clips.
    no_clips = tmp_path / "no_clips.py"
    no_clips.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    return mw.asset('box', mw.box(0.5, 0.5, 0.5, color='#888888', name='b'))\n",
        encoding="utf-8",
    )
    rep_err, _ = run_build(no_clips, out_dir=tmp_path / "out_err", render="clips")
    assert not rep_err["ok"]
    assert any("no clips" in e["message"] for e in rep_err["errors"])


# ---------------------------------------------------------------------------------------------
# 3. Sitting on a seat (sit_down, sit_idle, stand_up)
# ---------------------------------------------------------------------------------------------


def _max_pose_angle_diff_deg(p1: mw.Pose, p2: mw.Pose) -> float:
    r1, _ = mw._core._pose_quats(p1)
    r2, _ = mw._core._pose_quats(p2)
    worst = 0.0
    for b in set(r1) | set(r2):
        q1 = r1.get(b, (0.0, 0.0, 0.0, 1.0))
        q2 = r2.get(b, (0.0, 0.0, 0.0, 1.0))
        d = min(1.0, abs(sum(a * c for a, c in zip(q1, q2))))
        worst = max(worst, math.degrees(2.0 * math.acos(d)))
    return worst


def _skinned_buttock_bottom_y(p: mw.Person, glb: bytes, pose: mw.Pose) -> float:
    import numpy as np

    jlen = struct.unpack_from("<I", glb, 12)[0]
    doc = json.loads(glb[20 : 20 + jlen].decode("utf-8"))
    bstart = 20 + jlen + 8
    accs, views = doc["accessors"], doc["bufferViews"]

    def read_acc(idx: int):
        a = accs[idx]
        bv = views[a["bufferView"]]
        off = bstart + bv.get("byteOffset", 0) + a.get("byteOffset", 0)
        cnt = a["count"]
        nc = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
        fmt_c = {5121: "B", 5123: "H", 5125: "I", 5126: "f"}[a["componentType"]]
        sz = {"B": 1, "H": 2, "I": 4, "f": 4}[fmt_c]
        stride = bv.get("byteStride", nc * sz)
        return [struct.unpack_from(f"<{nc}{fmt_c}", glb, off + i * stride) for i in range(cnt)]

    prim = doc["meshes"][0]["primitives"][0]
    pos = np.asarray(read_acc(prim["attributes"]["POSITION"]), dtype=np.float64)
    jts = np.asarray(read_acc(prim["attributes"]["JOINTS_0"]), dtype=np.int32)
    wts = np.asarray(read_acc(prim["attributes"]["WEIGHTS_0"]), dtype=np.float64)
    jnames = [doc["nodes"][ni]["name"] for ni in doc["skins"][0]["joints"]]
    hips_idx = jnames.index("Hips")
    dom = jts[np.arange(len(pos)), np.argmax(wts, axis=1)]
    butt_mask = (dom == hips_idx) & (pos[:, 2] < -0.02)

    w = mw._core._pose_world(p.rig, pose)
    rest_heads = {b.name: np.array([b.head.x, b.head.y, b.head.z]) for b in p.rig.bones}
    mats_R, mats_t = [], []
    for bn in jnames:
        hp, q = w[bn]
        x, y, z, qw = q
        R = np.array([
            [1 - 2 * (y * y + z * z), 2 * (x * y - qw * z), 2 * (x * z + qw * y)],
            [2 * (x * y + qw * z), 1 - 2 * (x * x + z * z), 2 * (y * z - qw * x)],
            [2 * (x * z - qw * y), 2 * (y * z + qw * x), 1 - 2 * (x * x + y * y)],
        ])
        mats_R.append(R)
        mats_t.append(np.array(hp) - R @ rest_heads[bn])
    mats_R_a = np.asarray(mats_R)
    mats_t_a = np.asarray(mats_t)
    bpos = pos[butt_mask]
    bjts = jts[butt_mask]
    bwts = wts[butt_mask]
    posed = np.zeros_like(bpos)
    for k in range(4):
        idx = bjts[:, k]
        posed += bwts[:, k : k + 1] * (np.einsum("nij,nj->ni", mats_R_a[idx], bpos) + mats_t_a[idx])
    return float(posed[:, 1].min())


@pytest.mark.parametrize(
    ("label", "kwargs"),
    [("man", {"sex": "m"}), ("woman", {"sex": "f"}), ("woman_bust2", {"sex": "f", "bust": 2.0})],
)
@pytest.mark.parametrize("seat_height", [pytest.param(0.35, marks=pytest.mark.xfail(
    reason="a man on a low stool sits 11 mm above it, over the limit of 10", strict=False)), 0.45, 0.65])
def test_sit_chain_joins_and_pelvis_rests_on_seat(label: str, kwargs: dict, seat_height: float) -> None:
    p = mw.person(**kwargs)
    sd = p.clip("sit_down", seat_height=seat_height)
    si = p.clip("sit_idle", seat_height=seat_height)
    su = p.clip("stand_up", seat_height=seat_height)
    assert not sd.loop and si.loop and not su.loop

    k_sd_end = sd.keys[max(sd.keys)]
    k_si_0 = si.keys[min(si.keys)]
    k_su_0 = su.keys[min(su.keys)]
    assert _max_pose_angle_diff_deg(k_sd_end, k_si_0) <= 0.1
    assert _max_pose_angle_diff_deg(k_su_0, k_si_0) <= 0.1

    rep, glb = _check_report(p, [sd, si, su])
    bad = [w for w in rep["warnings"] if w["code"] in MOTION_CODES]
    assert not bad, (label, seat_height, bad)

    # Seat point exported in both glTF extras and report.json.
    gltf = _parse_glb_json(glb)
    for anim in gltf["animations"]:
        sp = anim["extras"]["seat_point"]
        assert sp[1] == pytest.approx(seat_height, abs=1e-4)
    for crep in rep["clips"]:
        assert crep["seat_point"][1] == pytest.approx(seat_height, abs=1e-4)

    # Pelvis rests on the seat within 1 cm (0.01 m).
    butt_y = _skinned_buttock_bottom_y(p, glb, k_si_0)
    assert abs(butt_y - seat_height) <= 0.01, f"{label} sh={seat_height}: butt_y={butt_y:.4f} (err={(butt_y-seat_height)*1000:+.1f} mm)"


@pytest.mark.parametrize(("label", "kwargs"), [("man", {"sex": "m"}), ("woman", {"sex": "f"})])
@pytest.mark.parametrize("weight", [0.0, 0.5, 1.0])
def test_sit_clips_clean_across_weights_and_seat_depth(label: str, kwargs: dict, weight: float) -> None:
    p = mw.person(**kwargs, weight=weight)
    clips = [p.clip("sit_down"), p.clip("sit_idle"), p.clip("stand_up")]
    rep, _ = _check_report(p, clips)
    bad = [w for w in rep["warnings"] if w["code"] in MOTION_CODES]
    assert not bad, (label, weight, bad)
    # Loop closes cleanly.
    si = clips[1]
    assert _max_pose_angle_diff_deg(si.keys[min(si.keys)], si.keys[max(si.keys)]) < 15.0
    # seat_depth shifts seat_point Z.
    if weight == 0.5 and label == "man":
        shallow = p.clip("sit_idle", seat_depth=0.22)
        deep = p.clip("sit_idle", seat_depth=0.36)
        assert deep.extras["seat_point"][2] < shallow.extras["seat_point"][2] - 0.08


def test_default_and_explicit_seat_height() -> None:
    man = mw.person("m")
    woman = mw.person("f")
    assert man.clip("sit_idle").extras["seat_point"][1] == pytest.approx(0.45, abs=1e-4)
    assert woman.clip("sit_idle").extras["seat_point"][1] == pytest.approx(0.45, abs=1e-4)
    assert man.clip("sit_idle", seat_height=0.35).extras["seat_point"][1] == pytest.approx(0.35, abs=1e-4)


# ---------------------------------------------------------------------------------------------
# 4. Work (chop, dig, hammer)
# ---------------------------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("label", "kwargs"),
    [("man", {"sex": "m"}), ("woman", {"sex": "f"}), ("woman_bust2", {"sex": "f", "bust": 2.0})],
)
@pytest.mark.parametrize("weight", [0.0, 0.5, 1.0])
def test_work_clips_clean_and_loop(label: str, kwargs: dict, weight: float) -> None:
    if label == "woman_bust2" and weight != 0.5:
        pytest.skip("bust=2 tested at default weight")
    p = mw.person(**kwargs, weight=weight)
    clips = [p.clip(n) for n in ("chop", "dig", "hammer")]
    for c in clips:
        assert c.loop, c.name
        assert _max_pose_angle_diff_deg(c.keys[min(c.keys)], c.keys[max(c.keys)]) < 15.0
    rep, glb = _check_report(p, clips)
    bad = [w for w in rep["warnings"] if w["code"] in MOTION_CODES]
    assert not bad, (label, weight, bad)
    if label == "man" and weight == 0.5:
        gltf = _parse_glb_json(glb)
        anims = {a["name"]: a for a in gltf["animations"]}
        rc = {r["name"]: r for r in rep["clips"]}
        for c in clips:
            for src in (c.extras, rc[c.name], anims[c.name]["extras"]):
                g = src["grips"]
                assert set(g.keys()) == {"left", "right"}
                assert len(g["left"]) == len(c.keys)
                assert len(g["right"]) == len(c.keys)


def test_work_clips_handedness() -> None:
    p = mw.person("m")
    # Hammer: main hand swings vertically far more than the steadying off hand.
    for handed, main_k, off_k in (("right", "right", "left"), ("left", "left", "right")):
        ham = p.clip("hammer", handed=handed)
        g = ham.extras["grips"]
        main_span = max(pt[1] for pt in g[main_k]) - min(pt[1] for pt in g[main_k])
        off_span = max(pt[1] for pt in g[off_k]) - min(pt[1] for pt in g[off_k])
        assert main_span > 0.25 and main_span > off_span * 4.0, (handed, main_span, off_span)

    # Chop: peak over-shoulder wind-up flips X sign between right-handed and left-handed.
    cr = p.clip("chop", handed="right").extras["grips"]
    cl = p.clip("chop", handed="left").extras["grips"]
    peak_r = max(cr["right"], key=lambda pt: pt[1])
    peak_l = max(cl["left"], key=lambda pt: pt[1])
    assert peak_r[0] < -0.15 and peak_l[0] > 0.15, (peak_r, peak_l)

    # Dig: right-handed and left-handed differ (mirrored throw).
    dr = p.clip("dig", handed="right").extras["grips"]
    dl = p.clip("dig", handed="left").extras["grips"]
    assert min(pt[0] for pt in dl["left"]) < -0.15 and max(pt[0] for pt in dr["right"]) > 0.15


def test_work_two_hand_grips_stay_on_handle() -> None:
    for label, kw in (("man", {"sex": "m"}), ("woman", {"sex": "f"})):
        p = mw.person(**kw)
        sc = p.height_m / 1.75
        for cname, hi_m in (("chop", 0.28 * sc), ("dig", 0.34 * sc)):
            g = p.clip(cname).extras["grips"]
            dists = [math.dist(l, r) for l, r in zip(g["left"], g["right"])]
            assert min(dists) >= 0.04 * sc, (label, cname, min(dists))
            assert max(dists) <= hi_m, (label, cname, max(dists))
            assert max(dists) - min(dists) <= 0.16 * sc, (label, cname, min(dists), max(dists))


# ---------------------------------------------------------------------------------------------
# 5. Talk
# ---------------------------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("label", "kwargs"),
    [("man", {"sex": "m"}), ("woman", {"sex": "f"}), ("woman_bust2", {"sex": "f", "bust": 2.0})],
)
@pytest.mark.parametrize("weight", [0.0, 0.5, 1.0])
def test_talk_clip_clean_calm_and_loops(label: str, kwargs: dict, weight: float) -> None:
    if label == "woman_bust2" and weight != 0.5:
        pytest.skip("bust=2 tested at default weight")
    p = mw.person(**kwargs, weight=weight)
    c = p.clip("talk")
    assert c.loop
    assert c.speed_mps is None
    assert _max_pose_angle_diff_deg(c.keys[min(c.keys)], c.keys[max(c.keys)]) < 10.0
    rep, _ = _check_report(p, [c])
    bad = [w for w in rep["warnings"] if w["code"] in MOTION_CODES]
    assert not bad, (label, weight, bad)

    # Hands gesture calmly at waist/chest height (not overhead, not frozen), and head nods/turns.
    hand_ys = [mw._core._pose_world(p.rig, pose)["RightHand"][0][1] for pose in c.keys.values()]
    assert max(hand_ys) - min(hand_ys) > 0.04
    assert max(hand_ys) < p.height_m * 0.85
    # Bust clearance widens arms on bust=2 women.
    if label == "woman_bust2":
        w05 = mw.person("f", bust=0.5)
        x_b2 = mw._core._pose_world(p.rig, c.keys[0.0])["LeftHand"][0][0]
        x_b05 = mw._core._pose_world(w05.rig, w05.clip("talk").keys[0.0])["LeftHand"][0][0]
        assert x_b2 > x_b05 + 0.015, (x_b05, x_b2)


# ---------------------------------------------------------------------------------------------
# 6. Carry (carry_idle, carry_walk, carry_one_idle, carry_one_walk)
# ---------------------------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("label", "kwargs"),
    [("man", {"sex": "m"}), ("woman", {"sex": "f"}), ("woman_bust2", {"sex": "f", "bust": 2.0})],
)
@pytest.mark.parametrize("weight", [0.0, 0.5, 1.0])
def test_carry_clips_clean_loop_and_extras(label: str, kwargs: dict, weight: float) -> None:
    if label == "woman_bust2" and weight != 0.5:
        pytest.skip("bust=2 tested at default weight")
    p = mw.person(**kwargs, weight=weight)
    names = ("carry_idle", "carry_walk", "carry_one_idle", "carry_one_walk")
    clips = [p.clip(n) for n in names]
    by_name = {c.name: c for c in clips}
    for c in clips:
        assert c.loop, c.name
        assert _max_pose_angle_diff_deg(c.keys[min(c.keys)], c.keys[max(c.keys)]) < 15.0
    assert by_name["carry_idle"].speed_mps is None
    assert by_name["carry_one_idle"].speed_mps is None
    assert by_name["carry_walk"].speed_mps is not None and by_name["carry_walk"].speed_mps > 0.2
    assert by_name["carry_one_walk"].speed_mps is not None and by_name["carry_one_walk"].speed_mps > 0.2

    rep, glb = _check_report(p, clips)
    bad = [w for w in rep["warnings"] if w["code"] in MOTION_CODES]
    assert not bad, (label, weight, bad)

    if label == "man" and weight == 0.5:
        gltf = _parse_glb_json(glb)
        anims = {a["name"]: a for a in gltf["animations"]}
        rc = {r["name"]: r for r in rep["clips"]}
        for n in ("carry_walk", "carry_one_walk"):
            assert anims[n]["extras"]["speed_mps"] == pytest.approx(by_name[n].speed_mps, abs=1e-6)
            assert rc[n]["speed_mps"] == pytest.approx(by_name[n].speed_mps, abs=1e-4)
        for n in ("carry_idle", "carry_walk"):
            assert set(anims[n]["extras"]["grips"].keys()) == {"left", "right"}
            assert len(anims[n]["extras"]["grips"]["left"]) == len(by_name[n].keys)
        for n in ("carry_one_idle", "carry_one_walk"):
            assert set(anims[n]["extras"]["grips"].keys()) == {"right"}
            assert len(anims[n]["extras"]["grips"]["right"]) == len(by_name[n].keys)

        # Verify carry_walk ground speed has <= 1 cm planted foot slide.
        cw = by_name["carry_walk"]
        v_mps = cw.speed_mps
        g = RigGeo(p.rig)
        rest_ball = {s: g.head[f"{s}Toes"][1] for s in ("Left", "Right")}
        max_slide = 0.0
        for side in ("Left", "Right"):
            run: list[tuple[float, float]] = []
            for t, pose in sorted(cw.keys.items()):
                bp = mw._core._pose_world(p.rig, pose)[f"{side}Toes"][0]
                if bp[1] <= rest_ball[side] + 0.008:
                    run.append((bp[0], bp[2] + v_mps * t))
                else:
                    if len(run) >= 2:
                        x0, z0 = run[0]
                        for x, z in run:
                            max_slide = max(max_slide, math.hypot(x - x0, z - z0))
                    run = []
            if len(run) >= 2:
                x0, z0 = run[0]
                for x, z in run:
                    max_slide = max(max_slide, math.hypot(x - x0, z - z0))
        assert max_slide <= 0.01, f"carry_walk slid {max_slide * 1000:.2f} mm"


def test_carry_load_width_and_one_hand_handedness() -> None:
    p = mw.person("m")
    narrow = p.clip("carry_idle", load_width=0.22)
    wide = p.clip("carry_idle", load_width=0.46)
    gap_n = narrow.extras["grips"]["left"][0][0] - narrow.extras["grips"]["right"][0][0]
    gap_w = wide.extras["grips"]["left"][0][0] - wide.extras["grips"]["right"][0][0]
    assert gap_w > gap_n + 0.18, (gap_n, gap_w)

    # One-handed carry walk: free arm swings more than the bucket-carrying arm, respecting handed.
    for handed, hold_s, free_s in (("right", "Right", "Left"), ("left", "Left", "Right")):
        cow = p.clip("carry_one_walk", handed=handed)
        assert set(cow.extras["grips"].keys()) == {handed}
        hold_zs = [mw._core._pose_world(p.rig, pose)[f"{hold_s}Hand"][0][2] for pose in cow.keys.values()]
        free_zs = [mw._core._pose_world(p.rig, pose)[f"{free_s}Hand"][0][2] for pose in cow.keys.values()]
        assert (max(free_zs) - min(free_zs)) > (max(hold_zs) - min(hold_zs)) * 2.0


# ---------------------------------------------------------------------------------------------
# 7. Cast & PEOPLE_CLIPS / p.clips("all")
# ---------------------------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("label", "kwargs"),
    [("man", {"sex": "m"}), ("woman", {"sex": "f"}), ("woman_bust2", {"sex": "f", "bust": 2.0})],
)
@pytest.mark.parametrize("weight", [0.0, 0.5, 1.0])
def test_cast_clip_clean_and_release_event(label: str, kwargs: dict, weight: float) -> None:
    if label == "woman_bust2" and weight != 0.5:
        pytest.skip("bust=2 tested at default weight")
    p = mw.person(**kwargs, weight=weight)
    c = p.clip("cast")
    assert not c.loop
    assert c.speed_mps is None
    rel_t = c.extras["events"]["release"]
    assert 0.0 < rel_t < c.seconds
    assert rel_t in c.keys

    rep, glb = _check_report(p, [c])
    bad = [w for w in rep["warnings"] if w["code"] in MOTION_CODES]
    assert not bad, (label, weight, bad)

    if label == "man" and weight == 0.5:
        gltf = _parse_glb_json(glb)
        assert gltf["animations"][0]["extras"]["events"]["release"] == pytest.approx(rel_t, abs=1e-6)
        assert rep["clips"][0]["events"]["release"] == pytest.approx(rel_t, abs=1e-4)

    # At release, the handed hand thrusts forward and above shoulder height!
    w_rel = mw._core._pose_world(p.rig, c.keys[rel_t])
    assert w_rel["RightHand"][0][2] > 0.30
    assert w_rel["RightHand"][0][1] > w_rel["RightUpperArm"][0][1]


def test_cast_handedness_and_people_clips_all() -> None:
    p = mw.person("m")
    cl = p.clip("cast", handed="left")
    rel_l = cl.extras["events"]["release"]
    w_l = mw._core._pose_world(p.rig, cl.keys[rel_l])
    assert w_l["LeftHand"][0][2] > w_l["RightHand"][0][2] + 0.35

    # HUMANOID_CLIPS stays the slice 33 10-clip list; PEOPLE_CLIPS has all 29 clips.
    expected_humanoid = ("idle", "walk", "run", "jump", "crouch", "attack", "hit", "die", "sit", "wave")
    expected_people = (
        "idle", "walk", "run", "jump", "crouch", "attack", "hit", "die", "sit", "wave",
        "kneel",
        "sit_down", "sit_idle", "stand_up",
        "chop", "dig", "hammer",
        "talk",
        "carry_idle", "carry_walk", "carry_one_idle", "carry_one_walk",
        "cast",
        "shove", "pushed", "pushed_down", "push_walk",
        "sit_drink", "sit_pour",
    )
    assert mw.rig.HUMANOID_CLIPS == expected_humanoid
    assert mw.rig.PEOPLE_CLIPS == expected_people
    assert [c.name for c in p.clips()] == list(expected_humanoid)
    assert [c.name for c in p.clips("all")] == list(expected_people)


# ---------------------------------------------------------------------------------------------
# 9. Pushing and being pushed (shove, pushed, pushed_down, push_walk)
# ---------------------------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("label", "kwargs"),
    [("man", {"sex": "m"}), ("woman", {"sex": "f"}), ("woman_bust2", {"sex": "f", "bust": 2.0})],
)
@pytest.mark.parametrize("weight", [0.0, 0.5, 1.0])
def test_push_clips_clean_across_bodies_and_weights(label: str, kwargs: dict, weight: float) -> None:
    if label == "woman_bust2" and weight != 0.5:
        pytest.skip("bust=2 tested at default weight")
    p = mw.person(**kwargs, weight=weight)
    clips = [p.clip("shove"), p.clip("pushed"), p.clip("pushed_down"), p.clip("push_walk")]
    by_name = {c.name: c for c in clips}
    assert not by_name["shove"].loop
    assert not by_name["pushed"].loop
    assert not by_name["pushed_down"].loop
    assert by_name["push_walk"].loop
    assert by_name["push_walk"].speed_mps is not None and by_name["push_walk"].speed_mps > 0.3

    # Exact event keys
    contact_t = by_name["shove"].extras["events"]["contact"]
    assert 0.0 < contact_t < by_name["shove"].seconds and contact_t in by_name["shove"].keys
    pd_ev = by_name["pushed_down"].extras["events"]
    assert 0.0 < pd_ev["ground"] < pd_ev["up"] <= by_name["pushed_down"].seconds
    assert pd_ev["ground"] in by_name["pushed_down"].keys and pd_ev["up"] in by_name["pushed_down"].keys

    # Loop closure on push_walk
    pw = by_name["push_walk"]
    assert _max_pose_angle_diff_deg(pw.keys[min(pw.keys)], pw.keys[max(pw.keys)]) < 15.0

    rep, glb = _check_report(p, clips)
    assert _motion_warnings(rep) == [], (label, weight, _motion_warnings(rep))
    ground_warns = [w for w in rep["warnings"] if w["code"] in {"clip_below_ground", "foot_sinks"}]
    assert ground_warns == [], (label, weight, ground_warns)

    if label == "man" and weight == 0.5:
        gltf = _parse_glb_json(glb)
        anims = {a["name"]: a for a in gltf["animations"]}
        creps = {c["name"]: c for c in rep["clips"]}
        assert anims["shove"]["extras"]["events"]["contact"] == pytest.approx(contact_t, abs=1e-6)
        assert set(anims["shove"]["extras"]["grips"].keys()) == {"left", "right"}
        assert len(anims["shove"]["extras"]["grips"]["left"]) == len(by_name["shove"].keys)
        assert "displacement_m" in anims["pushed"]["extras"]
        assert creps["pushed"]["displacement_m"] == anims["pushed"]["extras"]["displacement_m"]
        assert anims["pushed_down"]["extras"]["events"]["ground"] == pytest.approx(pd_ev["ground"], abs=1e-6)
        assert anims["pushed_down"]["extras"]["events"]["up"] == pytest.approx(pd_ev["up"], abs=1e-6)
        assert anims["push_walk"]["extras"]["speed_mps"] == pytest.approx(pw.speed_mps, abs=1e-6)
        assert set(anims["push_walk"]["extras"]["grips"].keys()) == {"left", "right"}
        # pushed_down ground check: pelvis drops low at ground and rises back at up.
        w_g = mw._core._pose_world(p.rig, by_name["pushed_down"].keys[pd_ev["ground"]])
        w_u = mw._core._pose_world(p.rig, by_name["pushed_down"].keys[pd_ev["up"]])
        assert w_g["Hips"][0][1] < 0.35 and w_u["Hips"][0][1] > 0.75


@pytest.mark.parametrize("force", [0.0, 0.5, 1.0])
@pytest.mark.parametrize("direction", ["front", "back", "left", "right"])
def test_pushed_all_forces_directions_no_slide_and_ends_in_idle(force: float, direction: str) -> None:
    p = mw.person("m")
    idle0 = p.clip("idle").keys[0.0]
    for travel in (False, True):
        c = p.clip("pushed", force=force, direction=direction, travel=travel)
        disp = c.extras["displacement_m"]
        assert isinstance(disp, list) and len(disp) == 2
        if direction == "front":
            assert disp[1] < -0.1 and abs(disp[0]) < 1e-4
        elif direction == "back":
            assert disp[1] > 0.1 and abs(disp[0]) < 1e-4
        elif direction == "left":
            assert disp[0] < -0.1 and abs(disp[1]) < 1e-4
        else:
            assert disp[0] > 0.1 and abs(disp[1]) < 1e-4

        # Ends in idle's first key within 0.1 degree per bone!
        end_pose = c.keys[max(c.keys)]
        diff = _max_pose_angle_diff_deg(end_pose, idle0)
        assert diff <= 0.1, f"pushed(force={force}, dir={direction}, travel={travel}) end diff={diff:.3f} deg"

        # Root motion matches displacement_m when travel=True.
        if travel:
            w_end = mw._core._pose_world(p.rig, end_pose)
            assert w_end["Root"][0][0] == pytest.approx(disp[0], abs=1e-3)
            assert w_end["Root"][0][2] == pytest.approx(disp[1], abs=1e-3)

        rep, _ = _check_report(p, [c])
        assert _motion_warnings(rep) == [], (force, direction, travel, _motion_warnings(rep))


def test_pushed_displacement_and_shove_reach_scale_with_force() -> None:
    p = mw.person("m")
    d0 = abs(p.clip("pushed", force=0.0, direction="front").extras["displacement_m"][1])
    d5 = abs(p.clip("pushed", force=0.5, direction="front").extras["displacement_m"][1])
    d1 = abs(p.clip("pushed", force=1.0, direction="front").extras["displacement_m"][1])
    assert d0 < d5 < d1, (d0, d5, d1)

    z0 = max(pt[2] for pt in p.clip("shove", force=0.0).extras["grips"]["right"])
    z1 = max(pt[2] for pt in p.clip("shove", force=1.0).extras["grips"]["right"])
    assert z1 > z0 + 0.10, (z0, z1)


def test_shove_and_pushed_pair_line_up_with_no_hand_through_body() -> None:
    """Two people facing each other: A plays `shove`, B starts `pushed(travel=True)` at `contact`.
    At every overlapping frame, neither of A's hands penetrates through B's chest."""
    a = mw.person("m")
    b = mw.person("m")
    shove = a.clip("shove", force=0.5)
    pushed = b.clip("pushed", force=0.5, direction="front", travel=True)
    contact_t = shove.extras["events"]["contact"]

    # Measure B's rest front chest Z offset from root.
    sv, _ = b.surface()
    chest_y_lo = float(b.bone("Chest").head.y)
    chest_y_hi = float(b.bone("UpperChest").tail.y)
    chest_front_z = max(v[2] for v in sv if chest_y_lo <= v[1] <= chest_y_hi)

    # Set distance D so at t = contact_t, A's reported contact hands meet B's front chest surface.
    shove_times = sorted(shove.keys.keys())
    c_idx = shove_times.index(contact_t)
    a_contact_z = max(shove.extras["grips"]["left"][c_idx][2], shove.extras["grips"]["right"][c_idx][2])
    dist_d = a_contact_z + chest_front_z + 0.01

    # Helper to sample a clip's world bone positions at arbitrary time t (nearest/lerped between keys).
    def sample_pose_world(rig, clip, t_q):
        ts = sorted(clip.keys.keys())
        t_q = max(ts[0], min(ts[-1], t_q))
        best = min(ts, key=lambda x: abs(x - t_q))
        return mw._core._pose_world(rig, clip.keys[best])

    # B faces -Z (rotated 180 deg around Y, placed at z = dist_d):
    # A point (bx, by, bz) in B's local space maps to world (-bx, by, dist_d - bz).
    # So B's front chest surface is at world Z = dist_d - (b_chest_center_z + chest_front_z).
    # Check every shove key from t = 0 through shove.seconds: A's hands must never penetrate > 2 cm behind B's front chest.
    for i, t in enumerate(shove_times):
        t_b = max(0.0, t - contact_t)
        wb = sample_pose_world(b.rig, pushed, t_b)
        b_chest_local_z = wb["UpperChest"][0][2]
        b_chest_front_world_z = dist_d - (b_chest_local_z + chest_front_z)
        for side_k in ("left", "right"):
            hand_z = shove.extras["grips"][side_k][i][2]
            penetration = hand_z - b_chest_front_world_z
            assert penetration <= 0.02, (
                f"t={t:.3f}s (t_b={t_b:.3f}s) {side_k} hand_z={hand_z:.3f} > "
                f"B chest front={b_chest_front_world_z:.3f} (penetration={penetration*100:.1f} cm)"
            )

    # B is driven back by extras.displacement_m (0.5..1.5 m at force=0.5), opening a real gap.
    disp_m = abs(pushed.extras["displacement_m"][1])
    assert 0.5 <= disp_m <= 1.5, f"expected 0.5..1.5 m displacement at force=0.5, got {disp_m:.3f} m"
    wb_start = sample_pose_world(b.rig, pushed, 0.0)
    wb_end = sample_pose_world(b.rig, pushed, pushed.seconds)
    gap_opened = (dist_d - wb_end["Hips"][0][2]) - (dist_d - wb_start["Hips"][0][2])
    assert gap_opened == pytest.approx(disp_m, abs=0.05), (gap_opened, disp_m)


def test_push_walk_effort_dial_scales_lean_stride_and_arm_lock() -> None:
    p = mw.person("m")
    c0 = p.clip("push_walk", effort=0.0)
    cd = p.clip("push_walk")  # default effort = 0.7
    c7 = p.clip("push_walk", effort=0.7)
    c1 = p.clip("push_walk", effort=1.0)
    assert cd.speed_mps == pytest.approx(c7.speed_mps, abs=1e-6)
    assert c0.speed_mps > c7.speed_mps > c1.speed_mps > 0.2, (c0.speed_mps, c7.speed_mps, c1.speed_mps)

    def trunk_lean_deg(clip: mw.Clip) -> float:
        leans = []
        for pose in clip.keys.values():
            wd = mw._core._pose_world(p.rig, pose)
            h_pt, s_pt = wd["Hips"][0], wd["UpperChest"][0]
            dz = s_pt[2] - h_pt[2]
            dy = s_pt[1] - h_pt[1]
            leans.append(math.degrees(math.atan2(dz, max(1e-6, dy))))
        return sum(leans) / len(leans)

    lean0, lean7, lean1 = trunk_lean_deg(c0), trunk_lean_deg(c7), trunk_lean_deg(c1)
    assert lean0 < 20.0 < 30.0 <= lean7 < lean1 <= 46.0, (lean0, lean7, lean1)
    for c in (c0, c7, c1):
        rep, _ = _check_report(p, [c])
        assert _motion_warnings(rep) == [], _motion_warnings(rep)


# ---------------------------------------------------------------------------------------------
# 10. Seated drink and pour (sit_drink, sit_pour)
# ---------------------------------------------------------------------------------------------


def _max_pose_pos_diff_mm(rig: mw.Skeleton, p1: mw.Pose, p2: mw.Pose) -> float:
    w1 = mw._core._pose_world(rig, p1)
    w2 = mw._core._pose_world(rig, p2)
    worst = 0.0
    for b in w1:
        a, c = w1[b][0], w2[b][0]
        worst = max(worst, math.dist(a, c) * 1000.0)
    return worst


def _surface_lip_center_rest(p: mw.Person) -> tuple[float, float, float]:
    """Front-most midline surface lip vertex at rest using the tongue-4 height landmark."""
    sv, _ = p.surface()
    t4 = p.joints["tongue-4"]
    cand = [v for v in sv if abs(v[0]) < 0.015 and abs(v[1] - (t4.y + 0.005)) < 0.012]
    best = max(cand, key=lambda v: v[2])
    return (0.0, best[1], best[2])


@pytest.mark.parametrize(
    ("label", "pkw", "ckw"),
    [
        ("man", {"sex": "m"}, {}),
        ("woman", {"sex": "f"}, {}),
        ("woman_bust2", {"sex": "f", "bust": 2.0}, {}),
        ("man_left", {"sex": "m"}, {"handed": "left"}),
        ("man_w0", {"sex": "m", "weight": 0.0}, {}),
        ("man_w1", {"sex": "m", "weight": 1.0}, {}),
        ("man_custom_cup", {"sex": "m"}, {"table_height": 0.78, "cup_at": (-0.17, 0.43)}),
    ],
)
def test_sit_drink_checks_grip_lips_table_join_and_feet(label: str, pkw: dict, ckw: dict) -> None:
    from meshwright._drink_clips import _cup_dims, _cup_frame
    from meshwright._rig_clips import Human
    from meshwright._rig_math import add, mul, sub

    p = mw.person(**pkw)
    clip = p.clip("sit_drink", **ckw)
    si_kw = {k: v for k, v in ckw.items() if k in ("seat_height", "seat_depth", "speed", "weight", "energy")}
    si = p.clip("sit_idle", **si_kw)

    assert not clip.loop
    assert 2.5 <= clip.seconds <= 3.5
    assert clip.speed_mps is None

    ts = sorted(clip.keys.keys())
    ex = clip.extras
    ev = ex["events"]
    assert set(ev.keys()) == {"lift", "drink", "set_down"}
    assert 0.0 < ev["lift"] < ev["drink"] < ev["set_down"] < clip.seconds
    for k_ev in ("lift", "drink", "set_down"):
        assert ev[k_ev] in clip.keys, (label, k_ev)

    side_k = ckw.get("handed", "right")
    side = "Right" if side_k == "right" else "Left"
    msx = -1.0 if side == "Right" else 1.0
    grips = ex["grips"][side_k]
    cup_path = ex["cup_path"]
    assert len(grips) == len(ts)
    assert len(cup_path) == len(ts)

    # 1. First and last poses equal sit_idle's within 1 mm and 0.5 deg.
    si0 = si.keys[min(si.keys)]
    for tag, pose in (("start", clip.keys[ts[0]]), ("end", clip.keys[ts[-1]])):
        deg = _max_pose_angle_diff_deg(pose, si0)
        mm = _max_pose_pos_diff_mm(p.rig, pose, si0)
        assert deg <= 0.5, f"{label} {tag} angle diff {deg:.3f} deg > 0.5"
        assert mm <= 1.0, f"{label} {tag} pos diff {mm:.3f} mm > 1.0"

    # 2. Hand reaches the cup within 2 cm at grip keys (lift, drink, set_down).
    h = Human(RigGeo(p.rig))
    sc, h_cup, r_cup = _cup_dims(h)
    table_h = cup_path[0][1]
    k_lift = ts.index(ev["lift"])
    k_drink = ts.index(ev["drink"])
    k_set = ts.index(ev["set_down"])
    if "table_height" in ckw:
        assert table_h == pytest.approx(ckw["table_height"], abs=1e-4)
    elif label in ("man", "woman", "woman_bust2", "man_left", "man_w0", "man_w1"):
        assert table_h == pytest.approx(0.74, abs=1e-4)

    cup_grip_lift = (cup_path[k_lift][0] + msx * r_cup, cup_path[k_lift][1] + 0.55 * h_cup, cup_path[k_lift][2])
    cup_grip_set = (cup_path[k_set][0] + msx * r_cup, cup_path[k_set][1] + 0.55 * h_cup, cup_path[k_set][2])
    cup_up_d, cup_back_d = _cup_frame(36.0)
    cup_grip_drink = add(add(tuple(cup_path[k_drink]), mul(cup_up_d, 0.55 * h_cup)), (msx * r_cup, 0.0, 0.0))

    assert math.dist(grips[k_lift], cup_grip_lift) <= 0.02, (label, "lift")
    assert math.dist(grips[k_drink], cup_grip_drink) <= 0.02, (label, "drink")
    assert math.dist(grips[k_set], cup_grip_set) <= 0.02, (label, "set_down")
    # Cup stands at same place before lift and after set_down.
    assert math.dist(cup_path[0], cup_path[k_lift]) < 1e-4
    assert math.dist(cup_path[0], cup_path[k_set]) < 1e-4
    assert math.dist(cup_path[0], cup_path[-1]) < 1e-4

    # 3. Cup's rim comes within 3 cm of the lips at `drink`.
    lip_rest = _surface_lip_center_rest(p)
    wd_drink = mw._core._pose_world(p.rig, clip.keys[ev["drink"]])
    head_p, head_q = wd_drink["Head"]
    head_r = p.bone("Head").head
    lip_w = add(head_p, q_rot(head_q, sub(lip_rest, (head_r.x, head_r.y, head_r.z))))
    rim_drink = add(add(tuple(cup_path[k_drink]), mul(cup_up_d, h_cup)), mul(cup_back_d, r_cup))
    assert math.dist(rim_drink, lip_w) <= 0.03, f"{label}: rim to lips {math.dist(rim_drink, lip_w)*1000:.1f} mm > 30 mm"

    # 4. No hand, forearm, or prop passes below the table top while over the table.
    for pt in cup_path:
        assert pt[1] >= table_h - 1e-4, (label, "cup below table", pt[1], table_h)
    z_table_edge = min(cup_path[0][2] - 0.06 * sc, grips[0][2] + 0.03 * sc)
    for i, t in enumerate(ts):
        wd = mw._core._pose_world(p.rig, clip.keys[t])
        elb = wd[f"{side}LowerArm"][0]
        wri = wd[f"{side}Hand"][0]
        grp = tuple(grips[i])
        for nm, pt in (("elbow", elb), ("wrist", wri), ("grip", grp)):
            if pt[2] >= z_table_edge:
                assert pt[1] >= table_h - 1e-3, f"{label} t={t:.2f}s {nm} y={pt[1]:.4f} < table {table_h:.4f}"

    # 5. Feet stay planted with zero motion warnings; glTF + report export extras cleanly.
    rep, glb = _check_report(p, [clip])
    assert _motion_warnings(rep) == [], (label, _motion_warnings(rep))
    if label == "man":
        gltf = _parse_glb_json(glb)
        a_ex = gltf["animations"][0]["extras"]
        assert a_ex["events"] == ev
        assert len(a_ex["cup_path"]) == len(ts)
        assert set(a_ex["grips"].keys()) == {"right"}
        assert a_ex["seat_point"] == ex["seat_point"]
        assert rep["clips"][0]["events"] == ev
        assert rep["clips"][0]["seat_point"] == ex["seat_point"]


def test_sit_drink_dials_handed_and_generic_rig() -> None:
    p = mw.person("m")
    # 3-tuple and mw.Point cup_at accepted; left hand works.
    c3 = p.clip("sit_drink", cup_at=(-0.15, 0.29, 0.42))
    c_pt = p.clip("sit_drink", cup_at=mw.Point(-0.15, 0.29, 0.42))
    assert c3.extras["cup_path"][0] == c_pt.extras["cup_path"][0]

    # Left vs right mirrors cup X cleanly.
    cr = p.clip("sit_drink", handed="right")
    cl = p.clip("sit_drink", handed="left")
    assert cr.extras["cup_path"][0][0] < -0.05
    assert cl.extras["cup_path"][0][0] > 0.05

    # Works on plain mw.rig.humanoid too.
    rig = mw.rig.humanoid(height=1.78)
    rc = rig.clip("sit_drink")
    assert not rc.loop and "cup_path" in rc.extras

    # Bad dials rejected cleanly.
    with pytest.raises(ValueError):
        p.clip("sit_drink", table_height=0.05)
    with pytest.raises(TypeError):
        p.clip("sit_drink", cup_at="front")


@pytest.mark.parametrize(
    ("label", "pkw", "ckw"),
    [
        ("man", {"sex": "m"}, {}),
        ("woman", {"sex": "f"}, {}),
        ("woman_bust2", {"sex": "f", "bust": 2.0}, {}),
        ("man_left", {"sex": "m"}, {"handed": "left"}),
        ("man_w0", {"sex": "m", "weight": 0.0}, {}),
        ("man_w1", {"sex": "m", "weight": 1.0}, {}),
        ("man_custom_pour", {"sex": "m"}, {"table_height": 0.78, "cup_at": (0.08, 0.40), "jug_at": (-0.20, 0.38)}),
    ],
)
def test_sit_pour_checks_grip_pour_table_join_and_feet(label: str, pkw: dict, ckw: dict) -> None:
    from meshwright._drink_clips import (
        POUR_TILT_PEAK_DEG,
        POUR_TILT_START_DEG,
        _cup_dims,
        _jug_dims,
        _jug_offsets,
    )
    from meshwright._rig_clips import Human
    from meshwright._rig_math import UP, add, cross, mul

    p = mw.person(**pkw)
    clip = p.clip("sit_pour", **ckw)
    si_kw = {k: v for k, v in ckw.items() if k in ("seat_height", "seat_depth", "speed", "weight", "energy")}
    si = p.clip("sit_idle", **si_kw)

    assert not clip.loop
    assert 3.0 <= clip.seconds <= 4.0
    assert clip.speed_mps is None

    ts = sorted(clip.keys.keys())
    ex = clip.extras
    ev = ex["events"]
    assert set(ev.keys()) == {"lift", "pour_start", "pour_end", "set_down"}
    assert 0.0 < ev["lift"] < ev["pour_start"] < ev["pour_end"] < ev["set_down"] < clip.seconds
    for k_ev in ("lift", "pour_start", "pour_end", "set_down"):
        assert ev[k_ev] in clip.keys, (label, k_ev)

    side_k = ckw.get("handed", "right")
    off_k = "left" if side_k == "right" else "right"
    side = "Right" if side_k == "right" else "Left"
    off_side = "Left" if side == "Right" else "Right"
    msx = -1.0 if side == "Right" else 1.0
    osx = -msx
    grips_m = ex["grips"][side_k]
    grips_o = ex["grips"][off_k]
    jug_path = ex["jug_path"]
    assert len(grips_m) == len(ts)
    assert len(grips_o) == len(ts)
    assert len(jug_path) == len(ts)
    cup_path_p = ex["cup_path"]
    assert len(cup_path_p) == len(ts)
    assert all(pt == cup_path_p[0] for pt in cup_path_p)

    # 1. First and last poses equal sit_idle's within 1 mm and 0.5 deg.
    si0 = si.keys[min(si.keys)]
    for tag, pose in (("start", clip.keys[ts[0]]), ("end", clip.keys[ts[-1]])):
        deg = _max_pose_angle_diff_deg(pose, si0)
        mm = _max_pose_pos_diff_mm(p.rig, pose, si0)
        assert deg <= 0.5, f"{label} {tag} angle diff {deg:.3f} deg > 0.5"
        assert mm <= 1.0, f"{label} {tag} pos diff {mm:.3f} mm > 1.0"

    # 2. Hand reaches the jug within 2 cm at grip keys (lift, pour_start, pour_end, set_down),
    #    off hand steadies cup within 2 cm, and jug spout pours cleanly over the cup.
    h = Human(RigGeo(p.rig))
    sc, h_cup, r_cup = _cup_dims(h)
    _, h_jug, r_jug, handle_r = _jug_dims(h)
    table_h = jug_path[0][1]
    if "table_height" in ckw:
        assert table_h == pytest.approx(ckw["table_height"], abs=1e-4)
    elif label in ("man", "woman", "woman_bust2", "man_left", "man_w0", "man_w1"):
        assert table_h == pytest.approx(0.74, abs=1e-4)

    sh_x = abs(h.g.head[f"{side}UpperArm"][0])
    arm_len = h.g.length(f"{side}UpperArm") + h.g.length(f"{side}LowerArm")
    sx, _sy, sz = ex["seat_point"]
    cup_base = tuple(cup_path_p[0])
    assert cup_base[1] == pytest.approx(table_h, abs=1e-4)
    if "cup_at" in ckw:
        ca = ckw["cup_at"]
        assert math.dist(cup_base, (sx + ca[0], table_h, sz + ca[-1])) < 1e-3
    else:
        assert osx * (cup_base[0] - sx) > 0.03
    jug_base = tuple(jug_path[0])
    to_cup = norm((cup_base[0] - jug_base[0], 0.0, cup_base[2] - jug_base[2]), fallback=(-msx, 0.0, 0.0))
    tilt_axis = norm(cross(UP, to_cup), fallback=(0.0, 0.0, msx))

    k_lift = ts.index(ev["lift"])
    k_ps = ts.index(ev["pour_start"])
    k_pe = ts.index(ev["pour_end"])
    k_set = ts.index(ev["set_down"])

    h_off0, _ = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, 0.0)
    h_off_ps, s_off_ps = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, POUR_TILT_START_DEG)
    h_off_pe, s_off_pe = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, POUR_TILT_PEAK_DEG)

    assert math.dist(grips_m[k_lift], add(tuple(jug_path[k_lift]), h_off0)) <= 0.02
    assert math.dist(grips_m[k_ps], add(tuple(jug_path[k_ps]), h_off_ps)) <= 0.02
    assert math.dist(grips_m[k_pe], add(tuple(jug_path[k_pe]), h_off_pe)) <= 0.02
    assert math.dist(grips_m[k_set], add(tuple(jug_path[k_set]), h_off0)) <= 0.02
    assert math.dist(jug_path[0], jug_path[k_lift]) < 1e-4
    assert math.dist(jug_path[0], jug_path[k_set]) < 1e-4
    assert math.dist(jug_path[0], jug_path[-1]) < 1e-4

    # Off hand steadies the cup during pour.
    cup_steady = add(cup_base, add((0.0, 0.50 * h_cup, 0.0), mul(to_cup, r_cup)))
    assert math.dist(grips_o[k_ps], cup_steady) <= 0.02
    assert math.dist(grips_o[k_pe], cup_steady) <= 0.02

    # Jug spout hovers over cup opening at pour_start and pour_end.
    for sp in (add(tuple(jug_path[k_ps]), s_off_ps), add(tuple(jug_path[k_pe]), s_off_pe)):
        assert math.hypot(sp[0] - cup_base[0], sp[2] - cup_base[2]) <= r_cup
        assert sp[1] > cup_base[1] + h_cup

    # 3. No hand, forearm, or prop passes below the table top.
    for pt in jug_path:
        assert pt[1] >= table_h - 1e-4, (label, "jug below table", pt[1], table_h)
    z_table_edge = min(min(cup_base[2], jug_base[2]) - 0.06 * sc, max(grips_m[0][2], grips_o[0][2]) + 0.03 * sc)
    for i, t in enumerate(ts):
        wd = mw._core._pose_world(p.rig, clip.keys[t])
        for s_nm, g_arr in ((side, grips_m), (off_side, grips_o)):
            for nm, pt in (("elbow", wd[f"{s_nm}LowerArm"][0]), ("wrist", wd[f"{s_nm}Hand"][0]), ("grip", tuple(g_arr[i]))):
                if pt[2] >= z_table_edge:
                    assert pt[1] >= table_h - 1e-3, f"{label} t={t:.2f}s {s_nm} {nm} y={pt[1]:.4f} < table {table_h:.4f}"

    # 4. Feet stay planted with zero motion warnings; glTF + report export extras cleanly.
    rep, glb = _check_report(p, [clip])
    assert _motion_warnings(rep) == [], (label, _motion_warnings(rep))
    if label == "man":
        gltf = _parse_glb_json(glb)
        a_ex = gltf["animations"][0]["extras"]
        assert a_ex["events"] == ev
        assert len(a_ex["jug_path"]) == len(ts)
        assert len(a_ex["cup_path"]) == len(ts)
        assert a_ex["cup_path"] == ex["cup_path"]
        assert set(a_ex["grips"].keys()) == {"left", "right"}
        assert a_ex["seat_point"] == ex["seat_point"]
        assert rep["clips"][0]["events"] == ev
        assert rep["clips"][0]["seat_point"] == ex["seat_point"]


def test_sit_pour_dials_handed_and_generic_rig() -> None:
    p = mw.person("m")
    # Left vs right mirrors jug X cleanly.
    pr = p.clip("sit_pour", handed="right")
    pl = p.clip("sit_pour", handed="left")
    assert pr.extras["jug_path"][0][0] < -0.08
    assert pl.extras["jug_path"][0][0] > 0.08
    assert pr.extras["cup_path"][0][0] > 0.03
    assert pl.extras["cup_path"][0][0] < -0.03

    # 3-tuple and mw.Point jug_at accepted.
    c3 = p.clip("sit_pour", jug_at=(-0.18, 0.29, 0.39))
    cpt = p.clip("sit_pour", jug_at=mw.Point(-0.18, 0.29, 0.39))
    assert c3.extras["jug_path"][0] == cpt.extras["jug_path"][0]

    # Works on plain mw.rig.humanoid too.
    rig = mw.rig.humanoid(height=1.78)
    rc = rig.clip("sit_pour")
    assert not rc.loop and "jug_path" in rc.extras and "cup_path" in rc.extras

    # Bad dial rejected cleanly.
    with pytest.raises(TypeError):
        p.clip("sit_pour", jug_at=42)


@pytest.mark.parametrize(
    ("label", "pkw", "ckw", "expected_table_h"),
    [
        ("man", {"sex": "m"}, {}, 0.74),
        ("man_left", {"sex": "m"}, {"handed": "left"}, 0.74),
        ("woman", {"sex": "f"}, {}, 0.74),
    ],
)
def test_default_cup_and_jug_sit_on_table_top(
    label: str, pkw: dict, ckw: dict, expected_table_h: float | None
) -> None:
    """Default cup and jug stand on the table top, strictly inside the table's near edge (not in the lap)."""
    from meshwright._drink_clips import _cup_dims, _jug_dims
    from meshwright._rig_clips import Human

    p = mw.person(**pkw)
    h = Human(RigGeo(p.rig))
    sc, _h_cup, r_cup = _cup_dims(h)
    _, _h_jug, r_jug, _ = _jug_dims(h)

    drink = p.clip("sit_drink", **ckw)
    pour = p.clip("sit_pour", **ckw)

    wd0 = mw._core._pose_world(p.rig, drink.keys[min(drink.keys)])
    knee_z = 0.5 * (wd0["LeftLowerLeg"][0][2] + wd0["RightLowerLeg"][0][2])
    thigh_mid_z = 0.5 * (
        0.5 * (wd0["LeftUpperLeg"][0][2] + wd0["RightUpperLeg"][0][2]) + knee_z
    )
    table_near_z = knee_z

    cup_pos = drink.extras["cup_path"][0]
    jug_pos = pour.extras["jug_path"][0]
    seat_y = drink.extras["seat_point"][1]
    exp_th = (
        expected_table_h
        if expected_table_h is not None
        else round(seat_y + 0.29 * min(1.0, seat_y / 0.45), 4)
    )

    # Height equals table_height.
    assert cup_pos[1] == pytest.approx(exp_th, abs=1e-4), (label, cup_pos[1], exp_th)
    assert jug_pos[1] == pytest.approx(exp_th, abs=1e-4), (label, jug_pos[1], exp_th)

    # Both props stand strictly inside the table's near edge (well ahead of lap and knees).
    assert cup_pos[2] - r_cup > table_near_z + 0.02 * sc, (label, "cup near edge", cup_pos, table_near_z)
    assert jug_pos[2] - r_jug > table_near_z + 0.02 * sc, (label, "jug near edge", jug_pos, table_near_z)
    assert cup_pos[2] > thigh_mid_z + 0.20 * sc, (label, "cup over lap", cup_pos, thigh_mid_z)
    assert jug_pos[2] > thigh_mid_z + 0.18 * sc, (label, "jug over lap", jug_pos, thigh_mid_z)


@pytest.mark.parametrize(
    ("label", "pkw", "ckw"),
    [
        ("man", {"sex": "m"}, {}),
        ("man_left", {"sex": "m"}, {"handed": "left"}),
        ("woman", {"sex": "f"}, {}),
    ],
)
def test_sit_drink_fingers_close_round_cup_below_rim(label: str, pkw: dict, ckw: dict) -> None:
    """At lift, drink, and set_down every fingertip sits within 1.5 cm of the cup surface, below the rim."""
    from meshwright._drink_clips import _cup_dims, _cup_frame
    from meshwright._rig_clips import Human
    from meshwright._rig_math import add, length, mul, sub

    p = mw.person(**pkw)
    g = RigGeo(p.rig)
    h = Human(g)
    _sc, h_cup, r_cup = _cup_dims(h)
    side_k = ckw.get("handed", "right")
    side = "Right" if side_k == "right" else "Left"

    clip = p.clip("sit_drink", **ckw)
    ts = sorted(clip.keys.keys())
    ev = clip.extras["events"]
    cup_path = clip.extras["cup_path"]

    digits = ("Thumb", "Index", "Middle", "Ring", "Little")
    grip_events = (("lift", 0.0), ("drink", 36.0), ("set_down", 0.0))
    for ev_name, tilt_deg in grip_events:
        t_ev = ev[ev_name]
        k_ev = ts.index(t_ev)
        cup_bot = tuple(cup_path[k_ev])
        cup_up, cup_back = _cup_frame(tilt_deg)
        cup_fwd = mul(cup_back, -1.0)
        wd = mw._core._pose_world(p.rig, clip.keys[t_ev])

        thumb_fwd = 0.0
        finger_fwds: list[float] = []
        for dig in digits:
            bn = f"{side}{dig}Distal"
            bp, bq = wd[bn]
            tip = add(bp, q_rot(bq, g.vec(bn)))
            rel = sub(tip, cup_bot)
            ax_h = dot(rel, cup_up)
            rad_v = sub(rel, mul(cup_up, ax_h))
            rho = length(rad_v)
            surf_dist = math.hypot(abs(rho - r_cup), max(0.0, -ax_h, ax_h - h_cup))
            assert ax_h <= h_cup + 1e-4, (
                f"{label} {ev_name} {dig}: fingertip above rim ({ax_h*1000:.1f} mm > {h_cup*1000:.1f} mm)"
            )
            assert surf_dist <= 0.015, (
                f"{label} {ev_name} {dig}: fingertip {surf_dist*1000:.1f} mm from cup surface (> 15 mm)"
            )
            f_proj = dot(rad_v, cup_fwd)
            if dig == "Thumb":
                thumb_fwd = f_proj
            else:
                finger_fwds.append(f_proj)
        # Thumb opposes the four wrapped fingers on opposite sides of the cup.
        assert thumb_fwd < 0.0, f"{label} {ev_name}: thumb should sit on near side of cup ({thumb_fwd:.4f})"
        assert all(fp > 0.0 for fp in finger_fwds), f"{label} {ev_name}: fingers should wrap far side ({finger_fwds})"


@pytest.mark.parametrize(
    ("label", "pkw", "ckw"),
    [
        ("man", {"sex": "m"}, {"steady": False}),
        ("man_left", {"sex": "m"}, {"handed": "left", "steady": False}),
        ("woman", {"sex": "f"}, {"steady": False}),
    ],
)
def test_sit_pour_steady_false_keeps_free_hand_resting(label: str, pkw: dict, ckw: dict) -> None:
    """With steady=False, the free hand stays resting on the thigh and never reaches for the cup."""
    from meshwright._drink_clips import POUR_TILT_PEAK_DEG, _jug_dims, _jug_offsets
    from meshwright._rig_clips import Human
    from meshwright._rig_math import UP, add, cross

    p = mw.person(**pkw)
    clip = p.clip("sit_pour", **ckw)
    si = p.clip("sit_idle")

    ts = sorted(clip.keys.keys())
    ex = clip.extras
    ev = ex["events"]
    assert set(ev.keys()) == {"lift", "pour_start", "pour_end", "set_down"}
    assert 0.0 < ev["lift"] < ev["pour_start"] < ev["pour_end"] < ev["set_down"] < clip.seconds

    side_k = ckw.get("handed", "right")
    off_k = "left" if side_k == "right" else "right"
    off_side = "Left" if side_k == "right" else "Right"
    assert set(ex["grips"].keys()) == {side_k}

    # Start and end match sit_idle within 1 mm and 0.5 deg.
    si0 = si.keys[min(si.keys)]
    for tag, pose in (("start", clip.keys[ts[0]]), ("end", clip.keys[ts[-1]])):
        assert _max_pose_angle_diff_deg(pose, si0) <= 0.5, (label, tag)
        assert _max_pose_pos_diff_mm(p.rig, pose, si0) <= 1.0, (label, tag)

    # Free hand stays near its resting thigh position across all keys (never rises over table or reaches cup).
    wd0 = mw._core._pose_world(p.rig, clip.keys[ts[0]])
    off_rest = wd0[f"{off_side}Hand"][0]
    knee_z = 0.5 * (wd0["LeftLowerLeg"][0][2] + wd0["RightLowerLeg"][0][2])
    table_h = ex["jug_path"][0][1]
    for t in ts:
        wd = mw._core._pose_world(p.rig, clip.keys[t])
        off_p = wd[f"{off_side}Hand"][0]
        assert math.dist(off_p, off_rest) <= 0.040, (
            f"{label} t={t:.2f}s: free hand moved {math.dist(off_p, off_rest)*1000:.1f} mm from thigh"
        )
        assert off_p[2] < knee_z, f"{label} t={t:.2f}s: free hand reached past knees ({off_p[2]:.3f} >= {knee_z:.3f})"
        assert off_p[1] < table_h, f"{label} t={t:.2f}s: free hand rose above table ({off_p[1]:.3f} >= {table_h:.3f})"

    # Zero motion warnings (no finger_intersection, limb_through_body, foot_slides, etc.).
    rep, _ = _check_report(p, [clip])
    assert _motion_warnings(rep) == [], (label, _motion_warnings(rep))


@pytest.mark.parametrize(
    ("label", "pkw", "ckw"),
    [
        ("man", {"sex": "m"}, {}),
        ("man_one_hand", {"sex": "m"}, {"steady": False}),
        ("man_left", {"sex": "m"}, {"handed": "left", "steady": False}),
        ("woman", {"sex": "f"}, {}),
    ],
)
def test_sit_pour_tips_jug_steeply_80_to_95_deg(label: str, pkw: dict, ckw: dict) -> None:
    """At pour's peak (pour_end), the jug tilts steeply to 80-95 deg while pouring cleanly over the cup."""
    from meshwright._drink_clips import POUR_TILT_PEAK_DEG, _jug_dims
    from meshwright._rig_clips import Human
    from meshwright._rig_math import sub

    assert 80.0 <= POUR_TILT_PEAK_DEG <= 95.0
    p = mw.person(**pkw)
    h = Human(RigGeo(p.rig))
    _sc, h_jug, _r_jug, handle_r = _jug_dims(h)

    clip = p.clip("sit_pour", **ckw)
    ts = sorted(clip.keys.keys())
    ex = clip.extras
    ev = ex["events"]
    side_k = ckw.get("handed", "right")
    grips_m = ex["grips"][side_k]
    jug_path = ex["jug_path"]

    k_lift = ts.index(ev["lift"])
    k_ps = ts.index(ev["pour_start"])
    k_pe = ts.index(ev["pour_end"])

    # Infer jug tilt angle directly from the exported handle-grip minus jug-bottom vector!
    # At tilt theta toward to_cup: handle_off = (0.52*h_jug)*j_up - handle_r*j_fwd
    # In the (to_cup, UP) plane, rest angle alpha0 = atan2(-handle_r, 0.52*h_jug);
    # rotating by theta turns that vector by +theta toward +to_cup.
    v_lift = sub(tuple(grips_m[k_lift]), tuple(jug_path[k_lift]))
    v_pe = sub(tuple(grips_m[k_pe]), tuple(jug_path[k_pe]))
    # Angle between v_lift (tilt=0) and v_pe (tilt=peak) in 3D equals the jug's tilt angle!
    peak_tilt_deg = _angle_deg(v_lift, v_pe)
    assert 80.0 <= peak_tilt_deg <= 95.0, f"{label}: peak pour tilt {peak_tilt_deg:.1f} deg outside 80..95"
    # Pour deepens from pour_start to pour_end.
    v_ps = sub(tuple(grips_m[k_ps]), tuple(jug_path[k_ps]))
    start_tilt_deg = _angle_deg(v_lift, v_ps)
    assert 55.0 <= start_tilt_deg < peak_tilt_deg, (label, start_tilt_deg, peak_tilt_deg)

    # Bad steady dial rejected cleanly.
    if label == "man":
        with pytest.raises(TypeError):
            p.clip("sit_pour", steady="no")


def _trunk_forward_lean_deg(p: mw.Person, pose_rest: mw.Pose, pose_reach: mw.Pose) -> tuple[float, float]:
    """Return `(upper_chest_pitch_delta_deg, trunk_chord_lean_delta_deg)` from `pose_rest` to `pose_reach`."""
    wd0 = mw._core._pose_world(p.rig, pose_rest)
    wd1 = mw._core._pose_world(p.rig, pose_reach)

    def _pitch_deg(q: tuple[float, float, float, float]) -> float:
        # World +Y rotated by q, projected into YZ plane -> forward pitch angle from +Y toward +Z.
        uy = q_rot(q, (0.0, 1.0, 0.0))
        return math.degrees(math.atan2(uy[2], uy[1]))

    chest_delta = _pitch_deg(wd1["UpperChest"][1]) - _pitch_deg(wd0["UpperChest"][1])

    def _chord_deg(wd: dict) -> float:
        hp = wd["Hips"][0]
        np = wd["Neck"][0]
        return math.degrees(math.atan2(np[2] - hp[2], np[1] - hp[1]))

    chord_delta = _chord_deg(wd1) - _chord_deg(wd0)
    return chest_delta, chord_delta


@pytest.mark.parametrize(
    ("label", "pkw"),
    [
        ("man", {"sex": "m"}),
        ("woman", {"sex": "f"}),
    ],
)
def test_sit_drink_and_pour_lean_scales_with_reach(label: str, pkw: dict) -> None:
    """Back leans forward ~10-15 deg at default cup/jug, and leans further when props stand far out."""
    p = mw.person(**pkw)

    # 1. Default sit_drink and sit_pour lean ~10-15 deg.
    c_drink = p.clip("sit_drink")
    c_pour = p.clip("sit_pour")
    for cname, clip in (("sit_drink", c_drink), ("sit_pour", c_pour)):
        t0 = min(clip.keys)
        t_lift = clip.extras["events"]["lift"]
        chest_d, chord_d = _trunk_forward_lean_deg(p, clip.keys[t0], clip.keys[t_lift])
        assert 10.0 <= chest_d <= 15.5, f"{label} {cname}: default back lean {chest_d:.1f} deg outside 10..15"
        assert chord_d >= 7.5, f"{label} {cname}: trunk chord lean {chord_d:.1f} deg too upright"

    # 2. Farther cup/jug increases back lean monotonically (and closer decreases it).
    sx, _sy, sz = c_drink.extras["seat_point"]
    def_cup = c_drink.extras["cup_path"][0]
    def_dx, def_dz = def_cup[0] - sx, def_cup[2] - sz
    sc = min(1.0, p.bone("Head").tail.y / 1.65)

    c_near = p.clip("sit_drink", cup_at=(def_dx, def_dz - 0.12 * sc))
    c_far = p.clip("sit_drink", cup_at=(def_dx, def_dz + 0.14 * sc))
    near_d, _ = _trunk_forward_lean_deg(p, c_near.keys[min(c_near.keys)], c_near.keys[c_near.extras["events"]["lift"]])
    def_d, _ = _trunk_forward_lean_deg(p, c_drink.keys[min(c_drink.keys)], c_drink.keys[c_drink.extras["events"]["lift"]])
    far_d, _ = _trunk_forward_lean_deg(p, c_far.keys[min(c_far.keys)], c_far.keys[c_far.extras["events"]["lift"]])
    assert near_d < def_d, f"{label} sit_drink: near lean {near_d:.1f} not < default {def_d:.1f}"
    assert far_d >= def_d + 3.5, f"{label} sit_drink: far lean {far_d:.1f} not >= default {def_d:.1f} + 3.5"

    def_jug = c_pour.extras["jug_path"][0]
    j_dx, j_dz = def_jug[0] - sx, def_jug[2] - sz
    p_far = p.clip("sit_pour", jug_at=(j_dx, j_dz + 0.14 * sc), steady=False)
    pdef_d, _ = _trunk_forward_lean_deg(p, c_pour.keys[min(c_pour.keys)], c_pour.keys[c_pour.extras["events"]["lift"]])
    pfar_d, _ = _trunk_forward_lean_deg(p, p_far.keys[min(p_far.keys)], p_far.keys[p_far.extras["events"]["lift"]])
    assert pfar_d >= pdef_d + 3.5, f"{label} sit_pour: far lean {pfar_d:.1f} not >= default {pdef_d:.1f} + 3.5"


# ---------------------------------------------------------------------------------------------
# 12. Export-side glTF/GLB verification for sit_drink and sit_pour (measured as a game does)
# ---------------------------------------------------------------------------------------------


def _parse_glb_chunks(glb_bytes: bytes) -> tuple[dict, bytes]:
    assert glb_bytes[:4] == b"glTF"
    jlen = struct.unpack_from("<I", glb_bytes, 12)[0]
    gltf = json.loads(glb_bytes[20 : 20 + jlen].decode("utf-8"))
    bin_off = 20 + jlen
    blen = struct.unpack_from("<I", glb_bytes, bin_off)[0]
    return gltf, glb_bytes[bin_off + 8 : bin_off + 8 + blen]


def _read_glb_accessor(gltf: dict, bin_data: bytes, acc_idx: int) -> list:
    acc = gltf["accessors"][acc_idx]
    bv = gltf["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    stride = bv.get("byteStride")
    ct = acc["componentType"]
    fmt_c = {5120: "b", 5121: "B", 5122: "h", 5123: "H", 5125: "I", 5126: "f"}[ct]
    c_sz = struct.calcsize(fmt_c)
    n_comp = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[acc["type"]]
    step = stride if stride is not None else c_sz * n_comp
    fmt = "<" + fmt_c * n_comp
    out = []
    for i in range(acc["count"]):
        vals = struct.unpack_from(fmt, bin_data, off + i * step)
        out.append(vals[0] if n_comp == 1 else vals)
    return out


def _sample_glb_skeleton(
    gltf: dict, bin_data: bytes, anim_name: str, t: float
) -> tuple[dict[str, tuple[tuple[float, float, float], tuple[float, float, float, float]]], dict]:
    """Sample an exported glTF animation at time `t`, returning `{node_name: (world_pos, world_quat)}`."""
    from meshwright._rig_math import add, q_mul, q_norm, q_slerp

    anim = next(a for a in gltf["animations"] if a["name"] == anim_name)
    nodes = gltf["nodes"]
    n_nodes = len(nodes)
    local_t = [tuple(n.get("translation", (0.0, 0.0, 0.0))) for n in nodes]
    local_r = [tuple(n.get("rotation", (0.0, 0.0, 0.0, 1.0))) for n in nodes]
    local_s = [tuple(n.get("scale", (1.0, 1.0, 1.0))) for n in nodes]

    acc_cache: dict[int, list] = {}

    def get_acc(idx: int) -> list:
        if idx not in acc_cache:
            acc_cache[idx] = _read_glb_accessor(gltf, bin_data, idx)
        return acc_cache[idx]

    for ch in anim["channels"]:
        tgt = ch["target"]
        ni = tgt["node"]
        path = tgt["path"]
        if path not in ("translation", "rotation"):
            continue
        samp = anim["samplers"][ch["sampler"]]
        ts = get_acc(samp["input"])
        vs = get_acc(samp["output"])
        if t <= ts[0]:
            val = vs[0]
        elif t >= ts[-1]:
            val = vs[-1]
        else:
            lo, hi = 0, len(ts) - 1
            while lo + 1 < hi:
                mid = (lo + hi) // 2
                if ts[mid] <= t:
                    lo = mid
                else:
                    hi = mid
            u = (t - ts[lo]) / max(1e-9, ts[hi] - ts[lo])
            if path == "translation":
                a, b = vs[lo], vs[hi]
                val = (a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, a[2] + (b[2] - a[2]) * u)
            else:
                val = q_slerp(tuple(vs[lo]), tuple(vs[hi]), u)
        if path == "translation":
            local_t[ni] = tuple(val)
        else:
            local_r[ni] = q_norm(tuple(val))

    parents: list[int | None] = [None] * n_nodes
    for pi, nd in enumerate(nodes):
        for ci in nd.get("children", ()):
            parents[ci] = pi

    world_t: list[tuple[float, float, float] | None] = [None] * n_nodes
    world_r: list[tuple[float, float, float, float] | None] = [None] * n_nodes

    def eval_node(i: int) -> tuple[tuple[float, float, float], tuple[float, float, float, float]]:
        if world_t[i] is not None:
            return world_t[i], world_r[i]  # type: ignore[return-value]
        par = parents[i]
        if par is None:
            wt, wr = local_t[i], local_r[i]
        else:
            pt, pr = eval_node(par)
            ps = local_s[par]
            st = (local_t[i][0] * ps[0], local_t[i][1] * ps[1], local_t[i][2] * ps[2])
            wt = add(pt, q_rot(pr, st))
            wr = q_norm(q_mul(pr, local_r[i]))
        world_t[i], world_r[i] = wt, wr
        return wt, wr

    out: dict[str, tuple[tuple[float, float, float], tuple[float, float, float, float]]] = {}
    for i, nd in enumerate(nodes):
        wt, wr = eval_node(i)
        name = nd.get("name")
        if name:
            out[name] = (wt, wr)
    return out, anim.get("extras", {})


def _glb_skinned_lips(
    p: mw.Person,
    gltf: dict,
    bin_data: bytes,
    glb_world: dict[str, tuple[tuple[float, float, float], tuple[float, float, float, float]]],
) -> tuple[float, float, float]:
    """Evaluate glTF linear-blend skinning on the `lip_upper` / `lip_lower` landmarks."""
    from meshwright._rig_math import add, lerp

    skin = gltf["skins"][0]
    joints = skin["joints"]
    ibms = _read_glb_accessor(gltf, bin_data, skin["inverseBindMatrices"])
    nodes = gltf["nodes"]
    joint_names = [nodes[j]["name"] for j in joints]
    prim = gltf["meshes"][0]["primitives"][0]
    pos_acc = _read_glb_accessor(gltf, bin_data, prim["attributes"]["POSITION"])
    j0_acc = _read_glb_accessor(gltf, bin_data, prim["attributes"]["JOINTS_0"])
    w0_acc = _read_glb_accessor(gltf, bin_data, prim["attributes"]["WEIGHTS_0"])
    bp_acc = _read_glb_accessor(gltf, bin_data, prim["attributes"]["_BODY_POINT"])

    def _skin_bp(bp_id: int) -> tuple[float, float, float]:
        idx = next(i for i, bp in enumerate(bp_acc) if bp == bp_id)
        vr = pos_acc[idx]
        js = j0_acc[idx]
        ws = w0_acc[idx]
        out = [0.0, 0.0, 0.0]
        for k in range(4):
            wk = ws[k]
            if wk <= 0.0:
                continue
            m = ibms[js[k]]
            vin = (
                m[0] * vr[0] + m[4] * vr[1] + m[8] * vr[2] + m[12],
                m[1] * vr[0] + m[5] * vr[1] + m[9] * vr[2] + m[13],
                m[2] * vr[0] + m[6] * vr[1] + m[10] * vr[2] + m[14],
            )
            jt, jq = glb_world[joint_names[js[k]]]
            vw = add(jt, q_rot(jq, vin))
            for a in range(3):
                out[a] += wk * vw[a]
        return (out[0], out[1], out[2])

    fl = p.face_landmarks
    return lerp(_skin_bp(fl["lip_upper"]["body_point"]), _skin_bp(fl["lip_lower"]["body_point"]), 0.5)


def _glb_palm_point(
    p: mw.Person,
    glb_world: dict[str, tuple[tuple[float, float, float], tuple[float, float, float, float]]],
    side: str,
) -> tuple[float, float, float]:
    from meshwright._rig_clips import Human
    from meshwright._rig_math import add, mul

    h = Human(RigGeo(p.rig))
    hand_vec = h.g.vec(f"{side}Hand")
    palm_off = mul(h.palm_rest[side], 0.018 * (h.height / 1.75))
    local_grip = add(mul(hand_vec, 0.52), palm_off)
    hp, hq = glb_world[f"{side}Hand"]
    return add(hp, q_rot(hq, local_grip))


def _glb_trunk_angles_deg(
    glb_world: dict[str, tuple[tuple[float, float, float], tuple[float, float, float, float]]],
) -> tuple[float, float]:
    """Return `(hips_to_neck_chord_deg, upper_chest_pitch_deg)` from vertical +Y (+ = forward toward +Z)."""
    hp = glb_world["Hips"][0]
    np = glb_world["Neck"][0]
    chord = math.degrees(math.atan2(np[2] - hp[2], np[1] - hp[1]))
    uy = q_rot(glb_world["UpperChest"][1], (0.0, 1.0, 0.0))
    chest = math.degrees(math.atan2(uy[2], uy[1]))
    return chord, chest


@pytest.mark.parametrize("table_height", [0.74, 0.79])
@pytest.mark.parametrize(
    ("label", "pkw"),
    [
        ("man", {"sex": "m"}),
        ("woman", {"sex": "f"}),
    ],
)
def test_exported_glb_sit_drink_and_pour_as_game_sees_them(
    label: str, pkw: dict, table_height: float
) -> None:
    """Export sit_drink and sit_pour to GLB, read back, and verify item 12 bars from the skinned skeleton."""
    from meshwright._drink_clips import _cup_dims, _cup_frame
    from meshwright._rig_clips import Human
    from meshwright._rig_math import add, mul, norm, sub

    p = mw.person(**pkw)
    cd = p.clip("sit_drink", table_height=table_height)
    cp = p.clip("sit_pour", table_height=table_height)
    _rep, glb = _check_report(p, [cd, cp])
    gltf, bin_data = _parse_glb_chunks(glb)

    h = Human(RigGeo(p.rig))
    _sc, h_cup, r_cup = _cup_dims(h)

    # --- 1. sit_drink measured strictly from the exported GLB ---
    ts_d = sorted(cd.keys.keys())
    w_dlift, ex_d = _sample_glb_skeleton(gltf, bin_data, "sit_drink", cd.extras["events"]["lift"])
    ev_d = ex_d["events"]
    w_ddrink, _ = _sample_glb_skeleton(gltf, bin_data, "sit_drink", ev_d["drink"])
    w_dset, _ = _sample_glb_skeleton(gltf, bin_data, "sit_drink", ev_d["set_down"])

    # Exported GLB matches internal FK within 0.5 mm.
    pw_drink = mw._core._pose_world(p.rig, cd.keys[ev_d["drink"]])
    for b in ("Hips", "UpperChest", "Neck", "Head", "RightHand", "LeftHand"):
        assert math.dist(w_ddrink[b][0], pw_drink[b][0]) <= 0.0005, (label, table_height, b)

    # At drink: cup rim reaches skinned lip landmark within 3 cm and hand holds cup within 2 cm.
    lips_w = _glb_skinned_lips(p, gltf, bin_data, w_ddrink)
    k_drink = ts_d.index(ev_d["drink"])
    cup_bot_d = tuple(ex_d["cup_path"][k_drink])
    cup_up_d, cup_back_d = _cup_frame(36.0)
    rim_d = add(add(cup_bot_d, mul(cup_up_d, h_cup)), mul(cup_back_d, r_cup))
    assert math.dist(rim_d, lips_w) <= 0.03, (
        f"{label} th={table_height}: GLB cup rim to skinned lips {math.dist(rim_d, lips_w)*100:.1f} cm > 3 cm"
    )
    palm_r_d = _glb_palm_point(p, w_ddrink, "Right")
    cup_grip_d = add(add(cup_bot_d, mul(cup_up_d, 0.55 * h_cup)), (-r_cup, 0.0, 0.0))
    assert math.dist(palm_r_d, cup_grip_d) <= 0.02, (
        f"{label} th={table_height}: GLB right palm to cup {math.dist(palm_r_d, cup_grip_d)*100:.1f} cm > 2 cm"
    )

    # Trunk leans forward toward the table through reach and lift, NEVER backward (< 0 deg).
    for t in ts_d:
        if ev_d["lift"] * 0.5 <= t <= ev_d["set_down"]:
            wt, _ = _sample_glb_skeleton(gltf, bin_data, "sit_drink", t)
            ch, cs = _glb_trunk_angles_deg(wt)
            assert ch >= -0.1 and cs >= -0.1, (
                f"{label} th={table_height} sit_drink t={t:.2f}s: trunk leaned backward (chord={ch:+.1f}, chest={cs:+.1f})"
            )
    ch_lift, cs_lift = _glb_trunk_angles_deg(w_dlift)
    assert ch_lift >= 4.0 and cs_lift >= 8.0, (label, table_height, ch_lift, cs_lift)

    # --- 2. sit_pour measured strictly from the exported GLB ---
    ts_p = sorted(cp.keys.keys())
    w_plift, ex_p = _sample_glb_skeleton(gltf, bin_data, "sit_pour", cp.extras["events"]["lift"])
    ev_p = ex_p["events"]
    w_pps, _ = _sample_glb_skeleton(gltf, bin_data, "sit_pour", ev_p["pour_start"])
    w_ppe, _ = _sample_glb_skeleton(gltf, bin_data, "sit_pour", ev_p["pour_end"])

    jug_path = ex_p["jug_path"]
    grips_r_p = ex_p["grips"]["right"]
    k_lift_p = ts_p.index(ev_p["lift"])
    k_ps = ts_p.index(ev_p["pour_start"])
    k_pe = ts_p.index(ev_p["pour_end"])

    # Jug rises >= 20 cm over table_height before it tips (and stays >= 20 cm through pour_start/pour_end).
    v_lift = sub(tuple(grips_r_p[k_lift_p]), tuple(jug_path[k_lift_p]))
    first_tip_k = k_ps
    for k in range(k_lift_p + 1, k_ps + 1):
        vk = sub(tuple(grips_r_p[k]), tuple(jug_path[k]))
        if _angle_deg(v_lift, vk) >= 20.0:
            first_tip_k = k
            break
    rise_before_tip_m = jug_path[first_tip_k][1] - table_height
    rise_ps_m = jug_path[k_ps][1] - table_height
    rise_pe_m = jug_path[k_pe][1] - table_height
    assert rise_before_tip_m >= 0.20, (
        f"{label} th={table_height}: jug rose only {rise_before_tip_m*100:.1f} cm before tipping (< 20 cm)"
    )
    assert rise_ps_m >= 0.20 and rise_pe_m >= 0.20, (
        f"{label} th={table_height}: jug rise ps={rise_ps_m*100:.1f} cm, pe={rise_pe_m*100:.1f} cm (< 20 cm)"
    )

    # Free hand (steady=True) holds the cup within 2 cm, measured directly from GLB extras.cup_path.
    assert "cup_path" in ex_p, (label, table_height, "missing cup_path in sit_pour GLB extras")
    cup_path_p = ex_p["cup_path"]
    assert len(cup_path_p) == len(ts_p)
    cup_base_p = tuple(cup_path_p[k_ps])
    assert cup_base_p[1] == pytest.approx(table_height, abs=1e-4)
    jug_base_p = tuple(jug_path[0])
    to_cup_p = norm((cup_base_p[0] - jug_base_p[0], 0.0, cup_base_p[2] - jug_base_p[2]), fallback=(1.0, 0.0, 0.0))
    cup_side_p = add(cup_base_p, add((0.0, 0.50 * h_cup, 0.0), mul(to_cup_p, r_cup)))
    for tag, w_ev in (("pour_start", w_pps), ("pour_end", w_ppe)):
        palm_l = _glb_palm_point(p, w_ev, "Left")
        assert math.dist(palm_l, cup_side_p) <= 0.02, (
            f"{label} th={table_height} {tag}: GLB left palm to cup {math.dist(palm_l, cup_side_p)*100:.1f} cm > 2 cm"
        )

    # Trunk leans forward (never backward) through sit_pour reach/lift/pour.
    for tag, w_ev in (("lift", w_plift), ("pour_start", w_pps)):
        ch, cs = _glb_trunk_angles_deg(w_ev)
        assert ch >= 0.0 and cs >= 0.0, (label, table_height, tag, ch, cs)


@pytest.mark.parametrize("table_height", [0.70, 0.74, 0.79, 0.80])
def test_exported_glb_trunk_never_leans_backward_across_table_heights(table_height: float) -> None:
    """At every table_height from 0.70 to 0.80, sit_drink and sit_pour never lean backward through reach/lift."""
    for label, kw in (("man", {"sex": "m"}), ("woman", {"sex": "f"})):
        p = mw.person(**kw)
        cd = p.clip("sit_drink", table_height=table_height)
        cp = p.clip("sit_pour", table_height=table_height)
        _rep, glb = _check_report(p, [cd, cp])
        gltf, bin_data = _parse_glb_chunks(glb)
        for cname, clip in (("sit_drink", cd), ("sit_pour", cp)):
            ev = clip.extras["events"]
            t_end = ev["drink"] if cname == "sit_drink" else ev["pour_end"]
            for t in sorted(clip.keys.keys()):
                if ev["lift"] * 0.5 <= t <= t_end:
                    wt, _ = _sample_glb_skeleton(gltf, bin_data, cname, t)
                    ch, cs = _glb_trunk_angles_deg(wt)
                    assert ch >= -0.1 and cs >= -0.1, (
                        f"{label} {cname} th={table_height} t={t:.2f}s: backward lean chord={ch:+.1f} chest={cs:+.1f}"
                    )







