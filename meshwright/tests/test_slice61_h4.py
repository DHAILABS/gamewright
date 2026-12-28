"""Planted kneel and abdominal fit surface (reference #8870)."""
import math

import pytest

import meshwright as mw
from meshwright._rig_math import add, dot, mul, norm, q_rot, sub
from test_slice61_hands import export, xyz
from test_slice61_people import _parse_glb, _read_accessor


@pytest.mark.parametrize("side,params", [
    ("right", dict(age=30, detail="high", anatomy=True)),
    ("left", dict(sex="male", height=0, legs=-1, weight=2, anatomy=False)),
    ("right", dict(height=1, weight=0, age=80, legs=1, anatomy=False)),
])
def test_planted_kneel(side, params):
    p = mw.person(**params)
    clip = p.clip("kneel", side=side)
    keys = clip.keys
    assert mw._core._pose_quats(keys[0]) == mw._core._pose_quats(keys[4])
    world = mw._core._pose_world(p.rig, keys[2])
    front = "Left" if side == "right" else "Right"
    shin = sub(world[front + "LowerLeg"][0], world[front + "Foot"][0])
    assert norm(shin)[1] > .995
    assert world[front + "Foot"][1][3] ** 2 == pytest.approx(1)
    assert world["Hips"][0][1] < .85 * p.bone("Hips").head.y
    assert world["Chest"][1][3] ** 2 == pytest.approx(1)
    layer = p.hand("right", "fist").keys[0]
    check, data = export(p, [clip.with_keys({t: k.merge(layer) for t, k in keys.items()})])
    assert not check["errors"]
    row, = check["person"]["kneel_checks"]
    assert row["side"] == side and row["hold_s"] == [1.5, 2.5]
    assert row["dip_mm"] == row["slide_mm"] == 0
    assert max(row[k + "_gap_mm"] for k in ("knee", "toes", "front_foot")) < .12
    if params.get("detail") == "high":
        check_knee_depth(p, world, data)


def check_knee_depth(p, world, data):
    """Skin the exported knee band and measure across the bisector of the bend."""
    gl, off = _parse_glb(data)
    names = [gl["nodes"][i]["name"] for i in gl["skins"][0]["joints"]]
    rest = {n: xyz(p.bone(n).head) for n in names}
    k = rest["RightLowerLeg"]
    pivot = world["RightLowerLeg"][0]
    axis = norm(add(*(norm(sub(world[n][0], pivot)) for n in ("RightUpperLeg", "RightFoot"))))
    band = .24 * math.dist(k, rest["RightFoot"])
    before, after = [], []
    for prim in gl["meshes"][0]["primitives"]:
        att = prim["attributes"]
        if "_POINT" not in att:
            continue
        for v, joints, weights in zip(*(_read_accessor(data, gl, off, att[a])
                                       for a in ("POSITION", "JOINTS_0", "WEIGHTS_0"))):
            if v[0] > 0 or abs(v[1] - k[1]) > band:
                continue
            coord = 0.
            for j, w in zip(joints, weights):
                origin, rot = world[names[j]]
                pos = add(origin, q_rot(rot, sub(v, rest[names[j]])))
                coord += dot(pos, axis) * w / sum(weights)
            before.append(v[2])
            after.append(coord)
    assert max(after) - min(after) > .7 * (max(before) - min(before))


def test_kneel_checks_measure_edited_keys():
    p = mw.person(detail="low")
    with pytest.raises(ValueError, match="side"):
        p.clip("kneel", side="middle")
    clip, = p.clips(["kneel"])
    keys = dict(clip.keys)
    rot, move = mw._core._pose_quats(keys[2])
    move["Hips"] = add(move["Hips"], (.012, -.005, 0))
    keys[2] = mw._core._pose_from_quats(rot, move)
    report, _ = export(p, [clip.with_keys(keys)])
    row, = report["person"]["kneel_checks"]
    assert row["slide_mm"] == pytest.approx(12)
    assert row["dip_mm"] == pytest.approx(4.92, abs=.02)


@pytest.mark.parametrize("args", [
    dict(sex="male", pregnancy=.1),
    dict(pregnancy=-.01), dict(pregnancy=1.01), dict(pregnancy=float("nan")),
])
def test_pregnancy_limits(args):
    with pytest.raises(ValueError, match="pregnancy"):
        mw.person(**args)


def test_pregnancy_locality_and_shared_samples():
    import inspect
    from meshwright._rig_math import cross

    assert "pregnancy" in inspect.signature(mw.person).parameters

    def volume(points, faces):
        return abs(math.fsum(dot(points[f[0]], cross(points[f[i]], points[f[i + 1]]))
                             for f in faces for i in range(1, len(f) - 1))) / 6

    displacements = []
    for anatomy in (False, True):
        args = dict(age=30, anatomy=anatomy, detail="high")
        base = mw.person(**args)
        v, faces = base.surface()
        assert mw.person(**args, pregnancy=0).surface() == (v, faces)
        prev = volume(v, faces), 0., 0., 0.
        for t in (.25, .5, .75, 1.):
            p = mw.person(**args, pregnancy=t)
            w, ff = p.surface()
            assert ff == faces and p.body_point_ids == base.body_point_ids
            assert p.self_check == base.self_check
            assert p.self_check["coincident"] == p.self_check["open_edges"] == 0
            moved = {p.body_point_ids[i]: sub(b, a) for i, (a, b) in enumerate(zip(v, w)) if a != b}
            assert all(bid < p.body_point_count for bid in moved)
            for a, b in zip(v, w):
                if a[1] < .83 or a[1] > 1.11 or abs(a[0]) > .20:
                    assert a == b
            dims = (volume(w, ff), max(d[2] for d in moved.values()),
                    -min(d[1] for d in moved.values()), max(d[0] for d in moved.values()))
            assert all(y > x for x, y in zip(prev, dims))
            if t == .5:
                half = moved
            prev = dims
        # The navel fills in late, relative to the broad lower dome.
        def growth_ratio(i):
            bid = p.body_point_ids[i]
            return moved[bid][2] / half[bid][2]

        assert growth_ratio(832) > growth_ratio(45) + .03
        assert .12 < prev[1] < .15 and .015 < prev[2] < .025
        assert any(a[2] < 0 and b[2] > a[2] + .005 for a, b in zip(v, w))
        displacements.append(moved)
    assert displacements[0].keys() == displacements[1].keys()
    for bid, delta in displacements[0].items():
        assert math.dist(delta, displacements[1][bid]) < 1e-6


@pytest.mark.parametrize("amount", [0., .5, 1.])
def test_pregnancy_walk_and_fit_export(amount):
    from test_slice61_people import _max_clip_edge_stretch

    p = mw.person(age=30, pregnancy=amount, detail="medium", anatomy=True)
    v = p.surface()[0]
    neutral = mw.person(age=30, detail="medium", anatomy=True).surface()[0]
    report, data = export(p, [p.clip("walk")])
    assert not report["errors"] and not report["warnings"]
    assert report["person"]["pregnancy"] == amount
    projection = max(b[2] - a[2] for a, b in zip(neutral, v))
    assert report["person"]["belly_projection_mm"] == pytest.approx(1000 * projection, abs=.0001)
    gl, off = _parse_glb(data)
    attrs = gl["meshes"][0]["primitives"][0]["attributes"]
    samples = set()
    for (i,), (bid,), pos, weights in zip(*(_read_accessor(data, gl, off, attrs[k])
                                           for k in ("_POINT", "_BODY_POINT", "POSITION", "WEIGHTS_0"))):
        assert bid == p.body_point_ids[i]
        assert sum(weights) == pytest.approx(1, abs=1e-5)
        if neutral[i] != v[i]:
            assert math.dist(pos, v[i]) < 1e-6
            samples.add(bid)
    if amount:
        assert len(samples) > 200
    lo, hi = _max_clip_edge_stretch(data)["walk"]
    assert lo > .5 and hi < 1.6


def test_walk_clears_wider_flanks_without_changing_stride():
    p = mw.person(age=30, pregnancy=1, weight=1)
    bare = p.rig.clip("walk", weight=p.weight)
    fitted, = p.clips(["walk"])
    for t, pose in fitted.keys.items():
        a = mw._core._pose_world(p.rig, bare.keys[t])
        b = mw._core._pose_world(p.rig, pose)
        for side in ("Left", "Right"):
            for part in ("Foot", "LowerLeg", "UpperArm"):
                # Shoulder centres stay put as the arms swing wider.
                assert b[side + part][0] == pytest.approx(a[side + part][0])
            arm = side + "LowerArm"
            assert abs(b[arm][0][0]) > abs(a[arm][0][0]) + .024


def test_pregnancy_preserves_draped_bust():
    def surface(amount):
        return mw.person(age=30, bust=1.5, pregnancy=amount).surface()[0]

    a, b = surface(0), surface(1)
    assert a[45] != b[45]
    for i in (*range(15, 21), *range(816, 822)):
        assert a[i] == b[i]
