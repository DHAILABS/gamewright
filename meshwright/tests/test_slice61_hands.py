"""Surface landmarks, hand silhouettes and exported motion for slice 61h."""

import json
import math

import pytest

import meshwright as mw
from test_slice61_people import _parse_glb, _read_accessor

BODIES = [("m", 25), ("f", 25)]
LEVELS = ("low", "medium", "high")
DIGITS = ("Thumb", "Index", "Middle", "Ring", "Little")


def xyz(p):
    return p.x, p.y, p.z


def export(p, clips=()):
    a = mw._core._build_asset_artifacts(
        mw.asset("test", p, clips=list(clips), style="neutral"),
        "none", None, None, "front", "neutral", "standard", None,
    )
    return json.loads(a["check_json"]), bytes(a["glb"])


@pytest.mark.parametrize("detail", LEVELS)
@pytest.mark.parametrize("sex,age", BODIES)
def test_hand_centres_and_silhouette(detail, sex, age):
    p = mw.person(sex, age=age, detail=detail)
    v = p.surface()[0]
    for side, offset in (("Right", 0), ("Left", 808)):
        # The surface rings survive subdivision at the original point IDs.
        for name, ring in (
            ("ThumbProximal", (1198, 1199, 1206, 1223, 1218, 1213)),
            ("IndexProximal", (1240, 1241, 1263, 1262, 1255, 1248)),
            ("MiddleIntermediate", (1274, 1275, 1295, 1309, 1302, 1288)),
            ("RingDistal", (1316, 1317, 1349, 1356, 1363, 1342)),
            ("LittleDistal", (1330, 1331, 1370, 1384, 1391, 1377)),
        ):
            if detail == "low" and not name.startswith("Thumb"):
                continue  # The mitten has one shared chain, checked below.
            centre = [sum(v[i - offset][k] for i in ring) / 6 for k in range(3)]
            assert math.dist(centre, xyz(p.bone(side + name).head)) < 1e-7
        tips = [xyz(p.bone(side + d + "Distal").tail) for d in DIGITS]
        w = xyz(p.bone(side + "Hand").head)
        length = math.dist(w, tips[2])
        forearm = p.bone(side + "LowerArm").length
        assert 0.62 < length / forearm < 0.93
        assert math.dist(tips[0], tips[1]) > 0.24 * length
        if detail == "low":
            mid = (1272, 1241, 1311, 1262)
            origin = [sum(v[i - offset][k] for i in mid) / 4 for k in range(3)]
            assert math.dist(origin, xyz(p.bone(side + "MiddleProximal").head)) < 1e-7
            continue
        assert all(math.dist(a, b) > length * 0.103 for a, b in zip(tips[1:], tips[2:]))
        assert math.dist(v[1265 - offset], v[1246 - offset]) > length * 0.077
        assert math.dist(w, tips[4]) < math.dist(w, tips[1]) < length
    report, _ = export(p)
    meta = report["person"]
    assert meta["hand_checks"][0]["clear"]
    counts = meta["hand_triangles"]
    assert counts == {"low": 732, "medium": 4272, "high": 17088}


def test_build_dials_and_asymmetric_hands():
    def width(p):
        return math.dist(xyz(p.bone("LeftIndexProximal").head), xyz(p.bone("LeftLittleProximal").head))

    natural = width(mw.person())
    assert width(mw.person(weight=1)) > natural
    p = mw.person(regions={"hand_l": {"size": 1.4}})
    assert width(p) > natural * 1.1
    assert math.dist(xyz(p.bone("RightIndexProximal").head), xyz(p.bone("RightLittleProximal").head)) == pytest.approx(natural, rel=0.02)
    assert len(mw.person(fingers=False).rig.bones) == 26  # 23 core + 3 F1 face bones (LeftEye, RightEye, Jaw)


def test_relaxed_stock_clips_and_nails():
    p = mw.person("m")
    stock = ["walk", "run", "idle", "wave", "sit", "attack"]
    report, data = export(p, p.clips(stock))
    checks = report["person"]["hand_checks"]
    assert {r["clip"] for r in checks} == {"rest", *stock}
    assert all(r["clear"] and r["frames"] > 0 for r in checks)
    gl, start = _parse_glb(data)
    for anim in gl["animations"]:
        for ch in anim["channels"]:
            if any(d in gl["nodes"][ch["target"]["node"]]["name"] for d in DIGITS):
                a = anim["samplers"][ch["sampler"]]["output"]
                assert all(abs(q[3]) == 1 for q in _read_accessor(data, gl, start, a))
    attrs = gl["meshes"][0]["primitives"][0]["attributes"]
    colors = _read_accessor(data, gl, start, attrs["COLOR_0"])
    ids = _read_accessor(data, gl, start, attrs["_POINT"])
    assert len({c for (i,), c in zip(ids, colors) if 1228 <= i < 1270}) >= 2


def test_crossing_warning_names_digit_and_frame():
    p = mw.person("m")
    # Rotate the index across the middle in the plane of the palm.
    axis = (0.72, -0.69, 0.04)
    from meshwright._rig_math import q_axis
    crossed = mw._core._pose_from_quats({"RightIndexProximal": q_axis(axis, 25)}, {})
    clip = mw.clip("cross", 0.5, {0: mw.pose(), 0.5: crossed}, loop=False)
    report, _ = export(p, [clip])
    warning = next(w for w in report["warnings"] if w["code"] == "finger_intersection")
    assert "frame 1" in warning["message"] and "Index" in warning["message"]
    assert not report["person"]["hand_checks"][1]["clear"]


@pytest.mark.parametrize("sex", ["m", "f"])
@pytest.mark.parametrize("detail", LEVELS)
def test_foot_outline_and_ground(sex, detail):
    p = mw.person(sex, detail=detail)
    v, faces = p.surface()
    assert p.self_check["open_edges"] == p.self_check["coincident"] == 0
    for side, sign in (("Left", 1), ("Right", -1)):
        ankle = p.bone(side + "Foot").head
        foot = {i for i, (x, y, z) in enumerate(v) if x * sign > 0 and y < 0.09}
        base = min(v[i][1] for i in foot)
        assert abs(base) < 1e-5
        for lo, hi in ((-0.09, -0.01), (0.105, 0.155)):
            assert min(v[i][1] for i in foot if lo <= v[i][2] - ankle.z <= hi) < 0.003
        # Cut the distal end across all five toes. It has five disconnected
        # components on the hero and one joined row at the lower levels.
        cut = max(v[i][2] for i in foot) - p.height_m * 0.022
        graph = {i: set() for i in foot if v[i][2] > cut}
        for f in faces:
            for i, k in zip(f, f[1:] + f[:1]):
                if i in graph and k in graph:
                    graph[i].add(k)
                    graph[k].add(i)
        widths = []
        while graph:
            pending = [next(iter(graph))]
            xs = []
            while pending:
                i = pending.pop()
                if i in graph:
                    xs.append(v[i][0])
                    pending.extend(graph.pop(i))
            widths.append(max(xs) - min(xs))
        if detail == "high":
            assert len(widths) == 5
            assert max(widths) > 1.25 * sorted(widths)[-2]
        else:
            assert len(widths) == 1
    report, _ = export(p, [p.clip("walk")])
    assert report["clips"][0]["below_ground_m"] < 0.001


POSES = ("relaxed", "fist", "grip", "open", "wave", "point", "pinch", "cup", "thumbs_up", "prayer", "clasp")


@pytest.mark.parametrize("detail", LEVELS)
@pytest.mark.parametrize("sex,age", BODIES)
def test_finger_only_layers_and_clearance(sex, age, detail):
    p = mw.person(sex, age=age, detail=detail)
    diameter = math.dist(xyz(p.bone("RightHand").head), xyz(p.bone("RightMiddleProximal").head)) * 0.26
    layers = [p.hand("both", k, **({"diameter": diameter} if k == "grip" else {})) for k in POSES]
    report, data = export(p, layers)
    checks = report["person"]["hand_checks"]
    assert len(checks) == 1 + len(POSES)
    assert all(row["clear"] for row in checks), [r for r in checks if not r["clear"]]
    grip = next(row for row in checks if "grip" in row["clip"])
    assert abs(grip["grip_diameter_mm"] - 1000 * diameter) < 0.3
    gl, _ = _parse_glb(data)
    assert len(gl["animations"]) == len(POSES)
    for anim in gl["animations"]:
        assert len(anim["channels"]) == (12 if detail == "low" else 30)
        if detail == "low":
            names = {gl["nodes"][c["target"]["node"]]["name"] for c in anim["channels"]}
            assert all("Thumb" in n or "Middle" in n for n in names)
        for ch in anim["channels"]:
            target = ch["target"]
            assert target["path"] == "rotation"
            assert any(d in gl["nodes"][target["node"]]["name"] for d in DIGITS)


def test_pose_amount_handedness_and_wrist_motion():
    from meshwright._rig_math import QI, q_rot, q_slerp, sub

    p = mw.person("f")
    layers = [p.hand("left", "point", amount=t, name=f"point_{i}") for i, t in enumerate((0, 0.5, 1))]
    by_amount = [mw._core._pose_quats(c.keys[0])[0] for c in layers]
    assert len(by_amount[0]) == 15
    for n, q in by_amount[2].items():
        assert n.startswith("Left")
        assert by_amount[0][n] == pytest.approx(QI)
        assert by_amount[1][n] == pytest.approx(q_slerp(QI, q, 0.5))
    clip = p.clip("wave", handed="left")
    samples = []
    for t in sorted(clip.keys):
        key = clip.keys[t].merge(layers[-1].keys[0])
        world = mw._core._pose_world(p.rig, key)
        wrist, rotation = world["LeftHand"]
        index = world["LeftIndexDistal"][0]
        start = mw._core._pose_world(p.rig, layers[-1].keys[0])
        relative = sub(start["LeftIndexDistal"][0], start["LeftHand"][0])
        assert sub(index, wrist) == pytest.approx(q_rot(rotation, relative), abs=1e-7)
        samples.append(wrist)
    assert math.dist(samples[0], max(samples)) > 0.01
    report, data = export(p, layers + [clip, p.hand("right", "grip", diameter=0.025)])
    gl, _ = _parse_glb(data)
    for anim in gl["animations"]:
        if anim["name"] == "wave":
            continue
        side = "Left" if anim["name"].startswith("point") else "Right"
        assert len(anim["channels"]) == 15
        assert all(gl["nodes"][c["target"]["node"]]["name"].startswith(side) for c in anim["channels"])


@pytest.mark.parametrize("kind", ["prayer", "clasp"])
def test_two_hand_placement(kind):
    p = mw.person("m")
    pose = p.clip(kind).keys[0]
    world = mw._core._pose_world(p.rig, pose)
    left, right = (world[s + "Hand"][0] for s in ("Left", "Right"))
    assert left[2] > 0.2 and right[2] > 0.2
    assert 0 < left[0] < 0.13 and -0.13 < right[0] < 0
    if kind == "prayer":
        from meshwright._rig_math import add, q_rot, sub

        # Check the whole finger. A tip-only constraint leaves an arch.
        for finger in DIGITS[1:]:
            for joint, limit in (("Intermediate", 0.023), ("Distal", 0.021)):
                a, b = (world[side + finger + joint][0] for side in ("Left", "Right"))
                assert math.dist(a, b) < limit
        tips = []
        for side in ("Left", "Right"):
            bone = p.bone(side + "MiddleDistal")
            head, rotation = world[bone.name]
            tips.append(add(head, q_rot(rotation, sub(xyz(bone.tail), xyz(bone.head)))))
        assert math.dist(*tips) < 0.017
        assert tips[0][1] > left[1] + 0.16
    else:
        # The outer thumb wraps down past the wrist onto the opposite palm.
        thumb = world["LeftThumbDistal"][0]
        assert thumb[1] < right[1]
        assert math.dist(thumb, world["RightThumbMetacarpal"][0]) < 0.04
    assert all(r["clear"] for r in export(p, [p.clip(kind)])[0]["person"]["hand_checks"])


def test_hand_pose_errors():
    p = mw.person("f")
    for args, kwargs in [
        (("outside", "cup"), {}), (("left", "unknown"), {}), (("right", "fist"), {"amount": 1.1}),
        (("both", "grip"), {}), (("right", "grip"), {"diameter": 0}), (("left", "wave"), {"diameter": 0.02}),
    ]:
        with pytest.raises(ValueError):
            p.hand(*args, **kwargs)
    with pytest.raises(ValueError, match="fingers"):
        mw.person("m", fingers=False).hand("left", "open")


def test_grip_sizes_and_intermediate_fists():
    p = mw.person("m", detail="low")
    clips = [p.hand("both", "grip", diameter=d/1000, name=f"grip_{d}") for d in (20, 30, 50)]
    clips += [p.hand("both", "fist", amount=i/8, name=f"fist_{i}") for i in range(1, 9)]
    clips += p.clips(["prayer", "clasp"])
    checks = export(p, clips)[0]["person"]["hand_checks"]
    assert all(r["clear"] for r in checks), [r for r in checks if not r["clear"]]
    for r in checks:
        if r["clip"].startswith("grip_"):
            assert abs(r["grip_diameter_mm"] - int(r["clip"][5:])) < 0.3
    with pytest.raises(ValueError, match="cannot fit"):
        p.hand("right", "grip", diameter=1.0)


def test_digit_directions_and_pinch_contact():
    p = mw.person("f", detail="high")
    from meshwright._rig_math import add, q_rot, sub

    def tip(kind, digit):
        pose = p.hand("right", kind).keys[0]
        bone = p.bone(f"Right{digit}Distal")
        head, rot = mw._core._pose_world(p.rig, pose)[bone.name]
        return add(head, q_rot(rot, sub(xyz(bone.tail), xyz(bone.head))))

    wrist = xyz(p.bone("RightHand").head)
    assert math.dist(tip("pinch", "Index"), tip("pinch", "Thumb")) < 0.015
    assert math.dist(tip("point", "Index"), wrist) > 1.6 * math.dist(tip("point", "Middle"), wrist)
    assert math.dist(tip("wave", "Index"), tip("wave", "Little")) > math.dist(tip("open", "Index"), tip("open", "Little"))
    assert math.dist(tip("thumbs_up", "Thumb"), tip("thumbs_up", "Index")) > 0.07
    reach = [math.dist(tip(k, "Middle"), wrist) for k in ("fist", "cup", "open")]
    assert reach[0] < reach[1] < reach[2]


@pytest.mark.parametrize("detail, components", [("low", 1), ("medium", 4), ("high", 4)])
def test_distal_cross_section_of_hand(detail, components):
    p = mw.person("m", detail=detail)
    v, faces = p.surface()
    from meshwright._rig_math import sub, dot, norm
    w = xyz(p.bone("RightHand").head)
    tip = xyz(p.bone("RightMiddleDistal").tail)
    axis = norm(sub(tip, w))
    size = math.dist(w, tip)
    # Cut across the fingers beyond the thumb. Use only referenced vertices.
    graph = {}
    for face in faces:
        for i, j in zip(face, face[1:] + face[:1]):
            if all(dot(sub(v[k], w), axis) > 0.73 * size and math.dist(w, v[k]) < size * 1.1 for k in (i, j)):
                graph.setdefault(i, set()).add(j)
                graph.setdefault(j, set()).add(i)
    count = 0
    while graph:
        pending = [next(iter(graph))]
        count += 1
        while pending:
            pending.extend(graph.pop(pending.pop(), ()))
    assert count == components


@pytest.mark.parametrize("detail", LEVELS)
def test_fist_closes_at_base_of_fingers(detail):
    from meshwright._hand_poses import _Hand, RigGeo
    from meshwright._rig_math import add, dot, q_rot, sub

    p = mw.person("m", detail=detail)
    h = _Hand(RigGeo(p.rig), "Right", detail == "low")
    world = mw._core._pose_world(p.rig, p.hand("right", "fist").keys[0])
    for digit in (["Middle"] if h.mitten else DIGITS[1:]):
        b = p.bone("Right" + digit + "Distal")
        head, rot = world[b.name]
        tip = sub(add(head, q_rot(rot, sub(xyz(b.tail), xyz(b.head)))), h.wrist)
        assert 75 < dot(tip, h.d) / h.scale < 96
        assert 12 < dot(tip, h.z) / h.breadth < 24
        # The middle segment folds back nearly parallel to the palm.
        pip = world["Right" + digit + "Intermediate"][0]
        assert abs(dot(sub(head, pip), h.z)) < 0.25 * math.dist(pip, head)


@pytest.mark.parametrize("detail", LEVELS)
def test_fist_side_silhouette(detail):
    """Each scan across the hollow inside the curl must hit the skinned hand."""
    from meshwright._hand_poses import _Hand, RigGeo
    from meshwright._rig_math import add, dot, mul, q_rot, sub

    p = mw.person("m", detail=detail)
    h = _Hand(RigGeo(p.rig), "Right", detail == "low")
    clip = p.hand("right", "fist")
    pose = mw._core._pose_world(p.rig, clip.keys[0])
    _, data = export(p, [clip])
    gl, offset = _parse_glb(data)
    names = [gl["nodes"][i]["name"] for i in gl["skins"][0]["joints"]]
    scans = {y: [] for y in range(82, 109)}

    def read(i):
        return _read_accessor(data, gl, offset, i)

    for prim in gl["meshes"][0]["primitives"]:
        att = prim["attributes"]
        if "_POINT" not in att:
            continue
        coords = {}
        for i, (v, joints, weights) in enumerate(zip(*(read(att[k]) for k in ("POSITION", "JOINTS_0", "WEIGHTS_0")))):
            if math.dist(v, h.wrist) > 0.22:
                continue
            point = (0, 0, 0)
            for j, weight in zip(joints, weights):
                if weight:
                    name = names[j]
                    origin, rot = pose[name]
                    pos = add(origin, q_rot(rot, sub(v, h.g.head[name])))
                    point = add(point, mul(sub(pos, h.wrist), weight / sum(weights)))
            coords[i] = dot(point, h.d) / h.scale, dot(point, h.z) / h.scale

        ids = iter(i for i, in read(prim["indices"]))
        for tri in zip(ids, ids, ids):
            if not all(i in coords for i in tri):
                continue
            a, b, c = sorted(coords[i] for i in tri)

            def cut(u, v):
                return u[1] + (v[1] - u[1]) * (y - u[0]) / (v[0] - u[0])

            for y in range(max(82, math.ceil(a[0])), min(109, math.ceil(c[0]))):
                scans[y].append(sorted((cut(a, c), cut(a, b) if y < b[0] else cut(b, c))))

    for y, spans in scans.items():
        end = 5.0
        for lo, hi in sorted(spans):
            if lo > end + 1e-4:
                break
            end = max(end, hi)
        assert end >= 29, (y, end)


@pytest.mark.parametrize("detail", ["medium", "high"])
def test_index_profile(detail):
    v, _ = mw.person("m", detail=detail).surface()
    # Sample opposing sides and both corners of the pad on the cage
    # landmarks that survive subdivision.
    widths = [math.dist(v[i], v[j]) for i, j in (
        (1263, 1248), (1264, 1247), (1265, 1246), (1266, 1245),
        (1267, 1244), (1268, 1243), (1269, 1242),
    )]
    assert widths[0] > 1.3 * widths[5] > 2 * widths[6]
    assert widths[1] < widths[2] > widths[3] < widths[4] > widths[5]
    assert math.dist(v[1260], v[1253]) > math.dist(v[1236], v[1237])


@pytest.mark.parametrize("detail", ["medium", "high"])
def test_finger_taper_and_joint_relief(detail):
    v, _ = mw.person("m", detail=detail).surface()
    # Opposite landmarks across the same five rows of each finger.
    # Measure the pad before the cap turns in toward the tip.
    for rows in (
        [(1263, 1248), (1264, 1247), (1265, 1246), (1267, 1244), (1268, 1243)],
        [(1297, 1290), (1296, 1289), (1295, 1288), (1293, 1286), (1292, 1284)],
        [(1353, 1346), (1352, 1345), (1351, 1344), (1349, 1342), (1347, 1341)],
        [(1374, 1381), (1373, 1380), (1372, 1379), (1370, 1377), (1368, 1376)],
    ):
        base, shaft, pip, dip, pad = (math.dist(v[a], v[b]) for a, b in rows)
        assert 0.72 < pad / base < 0.79
        assert 0.74 < dip / base < 0.82
        assert 1.04 < pip / shaft < 1.13
    # The flat part of the index pad is broader than the dorsal face.
    assert math.dist(v[1260], v[1253]) > 1.18 * math.dist(v[1236], v[1237])


@pytest.mark.parametrize("detail", ["medium", "high"])
def test_thenar_surface(detail):
    from meshwright._rig_math import cross, dot, norm, sub
    v, faces = mw.person("m", detail=detail).surface()
    # The two sides of the thumb web used to form a sharp ridge which
    # cast a triangular shadow on the palm. Check the exported diagonal.
    edges = {}
    for face in faces:
        if 1490 not in face and 1491 not in face:
            continue
        for k in range(2, len(face)):
            a, b, c = face[0], face[k-1], face[k]
            n = norm(cross(sub(v[b], v[a]), sub(v[c], v[a])))
            for i, j in ((a, b), (b, c), (c, a)):
                edges.setdefault(tuple(sorted((i, j))), []).append(n)
    # Inspect the palm-facing half, stopping at the crease under the thumb.
    inward = sub(v[1514], v[1490])
    slopes = [dot(*pair) for edge, pair in edges.items() if len(pair) == 2
              and all(dot(sub(v[i], v[1490]), inward) >= 0 for i in edge)]
    assert min(slopes) > 0.65


@pytest.mark.parametrize("sex", ["m", "f"])
def test_medium_toe_box_has_one_peak(sex):
    p = mw.person(sex, detail="medium")
    v, faces = p.surface()
    # Count local maxima looking straight down. An interior notch in
    # the front row creates a second maximum on one side of the notch.
    for sign in (-1, 1):
        front = {i for i, (x, y, z) in enumerate(v)
                 if x * sign > 0 and y < 0.05 and z > 0.12}
        peaks = front.copy()
        for face in faces:
            for i, j in zip(face, face[1:] + face[:1]):
                if i in peaks and v[i][2] < v[j][2]:
                    peaks.remove(i)
                if j in peaks and v[j][2] < v[i][2]:
                    peaks.remove(j)
        assert len(peaks) == 1


@pytest.mark.parametrize("detail", ["medium", "high"])
def test_cup_rim_and_pinch_silhouette(detail):
    from meshwright._hand_poses import _Hand, RigGeo
    from meshwright._rig_math import add, dot, q_rot, sub

    p = mw.person("m", detail=detail)
    h = _Hand(RigGeo(p.rig), "Right")

    def tips(kind):
        world = mw._core._pose_world(p.rig, p.hand("right", kind).keys[0])
        for finger in DIGITS[1:]:
            bone = p.bone("Right" + finger + "Distal")
            head, rot = world[bone.name]
            yield sub(add(head, q_rot(rot, sub(xyz(bone.tail), xyz(bone.head)))), h.wrist)

    rim = list(tips("cup"))
    assert max(dot(v, h.d) for v in rim) - min(dot(v, h.d) for v in rim) < 0.015
    assert dot(rim[1], h.z) > 0.063
    assert dot(sub(rim[0], rim[-1]), h.u) < 0.05
    index, *others = tips("pinch")
    assert all(dot(sub(v, index), h.d) > 0.035 for v in others)


def squeeze_checks(p, clip, kind, side, digits, squeeze):
    # A small additional squeeze should make each pair cross. Check
    # the actual exported triangles and identify both participants.
    from meshwright._hand_poses import _Hand, RigGeo
    from meshwright._rig_math import q_slerp

    rotations, _ = mw._core._pose_quats(clip.keys[0])
    h = _Hand(RigGeo(p.rig), side, p._build_kwargs["detail"] == "low")
    closed = h.fingers(kind, 0, 1)
    clips = [clip]
    for digit in digits:
        q = rotations.copy()
        for name in q:
            if name.startswith(side + digit):
                q[name] = q_slerp(q[name], closed[name], squeeze)
        pose = mw._core._pose_from_quats(q, {})
        clips.append(mw.clip(digit, 1.0, {0.: pose, 1.: pose}))
    checks = export(p, clips)[0]["person"]["hand_checks"]
    assert checks[1]["clear"]
    return checks[2:]


@pytest.mark.parametrize("detail", ["medium", "high"])
def test_cup_stops_at_neighbouring_pads(detail):
    p = mw.person("m", detail=detail)
    pairs = {"Index": "Middle", "Ring": "Middle", "Little": "Ring", "Thumb": "Index"}
    rows = squeeze_checks(p, p.hand("right", "cup"), "cup", "Right", pairs, 0.03)
    for (digit, neighbour), row in zip(pairs.items(), rows, strict=True):
        assert set(row["collision"].split(" / ")) == {"Right " + digit, "Right " + neighbour}


@pytest.mark.parametrize("detail", LEVELS)
def test_clasp_wraps_all_outer_digits_around_the_other_hand(detail):
    p = mw.person("m", detail=detail)
    digits = ("Thumb", "Middle") if detail == "low" else DIGITS
    rows = squeeze_checks(p, p.clip("clasp"), "clasp", "Left", digits, 0.025)
    for digit, row in zip(digits, rows, strict=True):
        assert "Left " + digit in row["collision"]
        assert "Right " in row["collision"]
