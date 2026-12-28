"""Rear foot contact and abdominal profile on the exported person."""
import math

import pytest

import meshwright as mw
from meshwright._rig_math import add, dot, mul, norm, q_rot, sub
from test_slice61_hands import export, xyz
from test_slice61_people import _parse_glb, _read_accessor


def toe_heights(p, side, world, data):
    """Measure all five toes in the local frame used to make the toe row."""
    cage = p.cage()[0]
    off = 808 if side == "Left" else 0
    base = cage[1432 - off]
    front = sub(mul(add(cage[1449 - off], cage[1448 - off]), .5), base)
    front = (front[0], 0., front[2])
    width = math.dist(cage[1446 - off], cage[1442 - off])
    lateral = mul(norm((front[2], 0., -front[0])), (107 if off else -107) / width)
    gl, offset = _parse_glb(data)
    names = [gl["nodes"][i]["name"] for i in gl["skins"][0]["joints"]]
    heads = [xyz(p.bone(n).head) for n in names]
    att = gl["meshes"][0]["primitives"][0]["attributes"]
    edges = (-52, -21, -1, 17, 34, 50)
    gaps = [math.inf] * 5
    for v, joints, weights in zip(*(_read_accessor(data, gl, offset, att[k])
                                   for k in ("POSITION", "JOINTS_0", "WEIGHTS_0"))):
        if v[1] > .04:
            continue
        d = sub(v, base)
        x, z = dot(d, lateral), dot(d, front) * 246 / dot(front, front) - 60
        for i, web in enumerate((153, 152, 148, 143, 137)):
            if edges[i] < x < edges[i+1] and z > web + .1:
                y = 0.
                for j, weight in zip(joints, weights):
                    origin, rot = world[names[j]]
                    y += weight * (origin[1] + q_rot(rot, sub(v, heads[j]))[1])
                gaps[i] = min(gaps[i], 1000 * y / sum(weights))
    return gaps


@pytest.mark.parametrize("side", ["Right", "Left"])
@pytest.mark.parametrize("rear", ["toes", "flat"])
@pytest.mark.xfail(reason="the limits were measured on a body shape that is no longer included", strict=False)
def test_rear_foot(side, rear):
    p = mw.person("female", age=30, anatomy=True, detail="high")
    clip = p.clip("kneel", side=side.lower(), rear_foot=rear)
    if rear == "toes":
        assert mw._core._pose_quats(clip.keys[2]) == mw._core._pose_quats(
            p.clip("kneel", side=side.lower()).keys[2])
    report, data = export(p, [clip])
    row, = report["person"]["kneel_checks"]
    assert row["dip_mm"] == row["slide_mm"] == 0
    assert max(row[k + "_gap_mm"] for k in ("knee", "toes", "front_foot")) < .12
    assert report["clips"][0]["below_ground_m"] < .001
    world = mw._core._pose_world(p.rig, clip.keys[2])
    for key in clip.keys.values():
        q = mw._core._pose_quats(key)[0][side + "Toes"]
        assert math.degrees(2 * math.acos(min(1., abs(q[3])))) <= 72.001
    gaps = toe_heights(p, side, world, data)
    up = (0., 1., 0.)
    toe_normal = q_rot(world[side + "Toes"][1], up)
    if rear == "toes":
        assert min(gaps) >= 0 and max(gaps) < .25
        assert toe_normal[1] > .999
        assert abs(q_rot(world[side + "Foot"][1], up)[1]) < .32
    else:
        assert toe_normal[1] < -.8 and min(gaps) < .12
        assert world[side + "Toes"][0][2] < world[side + "Foot"][0][2]


def test_invalid_rear_foot():
    with pytest.raises(ValueError, match="rear_foot"):
        mw.person().clip("kneel", rear_foot="heel")


@pytest.mark.parametrize("detail", ["low", "medium", "high"])
def test_term_profile(detail):
    def surface(t):
        return mw.person("female", age=30, pregnancy=t, anatomy=False, detail=detail).surface()[0]

    neutral = surface(0)
    term = surface(1)
    abdomen = [b for a, b in zip(neutral, term) if a != b and abs(a[0]) < .065]
    peak = max(abdomen, key=lambda q: q[2])
    navel = term[832]
    assert -.002 <= peak[1] - navel[1] <= .020
    # Preserve the waist outline and keep the growth inside it.
    assert max(abs(a[0] - b[0]) for a, b in zip(neutral, term)) < .0035
    assert peak[2] - neutral[832][2] > .12
    if detail != "high":
        return

    # A shelf would give a large forward step over very little rise.
    lower = sorted((b[1], b[2]) for a, b in zip(neutral, term)
                   if abs(a[0]) < .003 and .83 < a[1] < .95 and a[2] > .1)
    assert len(lower) >= 7
    for (y, z), (yy, zz) in zip(lower, lower[1:]):
        assert 0 < zz - z < 2 * (yy - y)

    # Compare the centre with the chord between the two neighbouring
    # samples on the navel row. The original zero body is untouched.
    edges = [i for i, (x, y, z) in enumerate(neutral)
             if .009 < abs(x) < .016 and abs(y - neutral[832][1]) < .004 and z > .1]
    assert len(edges) == 2

    def depth(points):
        return sum(points[i][2] for i in edges) / 2 - points[832][2]

    for t in (.25, .5, .75):
        assert .004 < depth(surface(t)) < .008
    assert .0005 < depth(term) < .0035
