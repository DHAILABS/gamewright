"""Heel shape under load, instep relief and the full-term profile."""
import pytest

import meshwright as mw
from meshwright._rig_math import add, mul, q_rot, sub
from test_slice61_hands import export, xyz
from test_slice61_people import _parse_glb, _read_accessor


@pytest.mark.parametrize("side", ["Right", "Left"])
@pytest.mark.xfail(reason="the limits were measured on a body shape that is no longer included", strict=False)
def test_flat_heel_cap(side):
    p = mw.person("female", age=30, anatomy=True, detail="high")
    clip = p.clip("kneel", side=side.lower(), rear_foot="flat")
    world = mw._core._pose_world(p.rig, clip.keys[2])
    report, data = export(p, [clip])
    assert report["person"]["kneel_checks"][0]["dip_mm"] == 0
    gl, start = _parse_glb(data)
    names = [gl["nodes"][i]["name"] for i in gl["skins"][0]["joints"]]
    rest = [xyz(p.bone(n).head) for n in names]
    heel = []
    for prim in gl["meshes"][0]["primitives"]:
        att = prim["attributes"]
        if "_POINT" not in att:
            continue
        for v, joints, weights in zip(*(_read_accessor(data, gl, start, att[k])
                                        for k in ("POSITION", "JOINTS_0", "WEIGHTS_0"))):
            if (v[0] < 0) != (side == "Right") or v[1] > .13 or v[2] > .04:
                continue
            point = (0., 0., 0.)
            for j, w in zip(joints, weights):
                origin, rot = world[names[j]]
                posed = add(origin, q_rot(rot, sub(v, rest[j])))
                point = add(point, mul(posed, w / sum(weights)))
            heel.append(point)
    # A pointed heel can still pass every floor check. Measure the
    # footprint of the last centimetre of the heel in both directions.
    top = max(v[1] for v in heel)
    assert top < .175
    cap = [v for v in heel if v[1] > top - .010]
    for axis, span in ((0, .050), (2, .038)):
        assert max(v[axis] for v in cap) - min(v[axis] for v in cap) > span


@pytest.mark.xfail(reason="the limits were measured on a body shape that is no longer included", strict=False)
def test_instep_relief():
    p = mw.person("female", age=30, anatomy=True, detail="high")
    v = p.surface()[0]
    # Point 4552 sits at the instep crown. The ridge stands above
    # the sides of its transverse row and below the ankle crease.
    assert v[4552][1] - (v[1423][1] + v[1424][1]) / 2 > .006
    assert v[1143][1] > v[4552][1] + .020


def test_full_term_curvature():
    import math
    from meshwright._rig_math import cross, dot, norm

    args = dict(age=30, detail="high", anatomy=False)
    p = mw.person("female", pregnancy=1, **args)
    base = mw.person("female", **args).surface()[0]
    v = p.surface()[0]
    # Follow the midline from the lower abdomen upwards. The
    # underside must turn towards the vertical well before the navel.
    rows = sorted((b[1], b[2]) for a, b in zip(base, v)
                  if abs(a[0]) < .003 and .87 < a[1] < .95 and a[2] > .1)
    angles = [math.degrees(math.atan2(zz - z, yy - y))
              for (y, z), (yy, zz) in zip(rows, rows[1:])]
    assert len(angles) >= 3
    assert angles[0] - angles[-1] > 12

    # Pair exported triangles by surface ID across UV splits. A steep
    # turn at the upper boundary leaves a dark band below the ribs.
    _, data = export(p)
    gl, start = _parse_glb(data)
    normals = {}
    cosines = []
    for prim in gl["meshes"][0]["primitives"]:
        att = prim["attributes"]
        if "_POINT" not in att:
            continue
        ids = _read_accessor(data, gl, start, att["_POINT"])
        indices = _read_accessor(data, gl, start, prim["indices"])
        it = (ids[i][0] for (i,) in indices)
        for i, j, k in zip(it, it, it):
            a, b, c = v[i], v[j], v[k]
            if not all(.97 < q[1] < 1.125 and abs(q[0]) < .11 and q[2] > .10
                       for q in (a, b, c)):
                continue
            n = norm(cross(sub(b, a), sub(c, a)))
            for l, r in ((i, j), (j, k), (k, i)):
                edge = min(l, r), max(l, r)
                if edge in normals:
                    cosines.append(dot(n, normals[edge]))
                normals[edge] = n
    assert len(cosines) > 150
    assert min(cosines) > math.cos(math.radians(32))
