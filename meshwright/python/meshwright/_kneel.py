"""A step back onto one knee with a planted, upright hold."""
from __future__ import annotations

import math
from typing import Any

from . import _core, _poses
from ._rig_clips import Human, RigGeo, Solver
from ._rig_math import FRONT, LEFT, UP, V, add, lerp, mul, q_axis, q_mul, q_rot, q_swing, smoother, sub, two_bone


def kneel(p: Any, *, side: str = "right", rear_foot: str = "toes") -> Any:
    """Lower onto the named knee, hold, then rise. Rest on toe pads or instep."""
    if side not in ("left", "right"):
        raise ValueError("kneel side must be 'left' or 'right'")
    if rear_foot not in ("toes", "flat"):
        raise ValueError("kneel rear_foot must be 'toes' or 'flat'")
    tucked = rear_foot == "toes"
    back = side.title()
    front = "Right" if back == "Left" else "Left"
    g = RigGeo(p.rig)
    h = Human(g)
    hip = g.head[back + "UpperLeg"]
    lead = g.head[front + "UpperLeg"]
    foot = h.ankle0[front]
    rear = h.ankle0[back]
    ball = h.ball0[back]
    length = max(ball[2] - rear[2], .001)
    if tucked:
        # A level row of toe pads with a raised heel. Reduce the bend
        # for very short shins to keep the knee tracking forward.
        room = smoother((h.l2[back] / rear[1] - 1.0) / 1.4)
        pitch = 72.5 * room
        bend = -72. * room
        pivot = (0., 0., .14 * length)
        bank = .45
    else:
        # Point the toes back. Account for the ankle-to-ball slope
        # and roll towards the shorter toes to spread the contact.
        bend = 17.
        bank = 18.
        pitch = 175. - math.degrees(math.atan2(rear[1] - ball[1], length))
    # A slightly trailing thigh keeps the kneecap ahead of the shin.
    reach = h.l1[back] * 0.24
    thigh_y = math.sqrt(h.l1[back] ** 2 - reach ** 2)
    width = min(1.0, max(0.0, p.weight))
    margin = 0.00008

    def targets(knee_y: float, heel_y: float, flat_y: float) -> tuple[V, V, V]:
        dy = knee_y + thigh_y - hip[1]
        # Put the lead knee over its ankle. The hip travels back along
        # the remaining horizontal component of the front thigh.
        vertical = flat_y + h.l2[front] - lead[1] - dy
        dz = foot[2] - lead[2] - math.sqrt(max(0, h.l1[front]**2 - vertical**2 - (lead[0] - foot[0])**2))
        shin_z = math.sqrt(max(0, h.l2[back]**2 - (heel_y - knee_y)**2 - (hip[0] - rear[0])**2))
        return (0, dy, dz), (rear[0], heel_y, hip[2] + dz - reach - shin_z), (foot[0], flat_y, foot[2])

    def key(u: float, end: tuple[V, V, V]) -> Any:
        pelvis, ankle, planted = end
        s = Solver(g)
        swing = math.sin(math.pi * u)
        h.torso(s, {"pelvis": mul(pelvis, u), "spine": (9 * swing, 0, 0)})
        for leg in h.sides:
            h.arm(s, leg, fwd=4 + 6 * swing, out=9 + 12 * width, elbow=14)
        for leg in h.sides:
            upper, lower = leg + "UpperLeg", leg + "LowerLeg"
            root = s.head_if_placed(upper)
            if leg == front:
                goal = lerp(foot, planted, u)
                travel = 0.0
                pole = lerp(FRONT, UP, u)
            else:
                step = min(1., u / 0.86)
                travel = smoother(step)
                lift = 0.13 * h.leg if tucked else max(0.24 * h.leg, 1.7 * length)
                goal = add(lerp(rear, ankle, travel), (0, lift * math.sin(math.pi * step), 0))
                # Aim at the actual thigh direction to avoid a sideways bend
                # on wide hips as the rear ankle approaches hip height.
                pole = lerp(FRONT, (0, -1, -reach / thigh_y), u)
            knee, tip, _ = two_bone(root, goal, h.l1[leg], h.l2[leg], pole, reach=1.0)
            s.set_world(upper, q_swing(g.vec(upper), sub(knee, root)))
            s.set_world(lower, q_swing(g.vec(lower), sub(tip, knee)))
            roll = q_axis(FRONT, -h.sx[leg] * bank * travel)
            if tucked:
                # Let the forefoot turn out slightly as the heel rises.
                roll = q_mul(q_axis(UP, h.sx[leg] * 15 * room * travel), roll)
            s.set_world(leg + "Foot", q_mul(roll, q_axis(LEFT, pitch * travel)))
            rotation = q_axis(LEFT, bend * travel)
            # Rotate around the pad, slightly distal to the rig landmark.
            shift = sub(pivot, q_rot(rotation, pivot)) if leg == back and tucked else None
            s.place(leg + "Toes", rotation, shift)
        return _core._pose_from_quats(s.L, s.M)

    # Solve against the subdivided, skinned supports. Sole thickness and
    # patella depth vary independently with age, body shape and detail.
    y = [0.15 * h.l2[back], h.foot_on_ground(back, 0, pitch, pivot="ball")[0][1], foot[1]]
    for _ in range(28):
        end = targets(*y)
        hold = key(1., end)
        low = _core._kneel_support(p.body, p.rig, hold, back)
        if not tucked and low[3] < min(margin * .5, *low[:3]) - 0.00001:
            # Lift the ankle around the resting toes if the shin clips.
            pitch -= min(6., max(.5, (margin - low[3]) * 60 / length))
        elif max(abs(v - margin) for v in low[:3]) < 0.00001:
            break
        y = [a + margin - v for a, v in zip(y, low)]

    keys = {1.5: hold, 2.: hold, 2.5: hold}
    for i in range(36):
        pose = key(smoother(i / 36), end)
        keys[round(i / 24, 6)] = keys[round(4 - i / 24, 6)] = pose
    return _core._clip_kneel(_poses.clip("kneel", 4., keys, loop=False), back, 1.5, 2.5)
