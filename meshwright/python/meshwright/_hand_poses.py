"""Finger layers in the built hand's wrist frame, independent of arm animation."""
from __future__ import annotations

import math
from typing import Any

from . import _core, _poses
from ._rig_clips import RigGeo
from ._rig_math import (
    Q, QI, V, add, cross, dot, length, lerp, mul, norm, q_axis, q_conj, q_frames, q_mul,
    q_rot, q_slerp, q_swing, sub, two_bone,
)

POSES = ("relaxed", "fist", "grip", "open", "wave", "point", "pinch", "cup", "thumbs_up", "clasp", "prayer")
_FINGERS = ("Index", "Middle", "Ring", "Little")


def _close_to_contact(p: Any, rotations: dict[str, Q], closed: dict[str, Q],
                      groups: list[str], side: str | None) -> None:
    """Approach contact one digit at a time, keeping previous contacts fixed."""
    for group in groups:
        start = {name: q for name, q in rotations.items() if name.startswith(group)}
        lo, hi = 0.0, 1.0
        for _ in range(8):
            mid = (lo + hi) / 2
            for name, q in start.items():
                rotations[name] = q_slerp(q, closed[name], mid)
            pose = _core._pose_from_quats(rotations, {})
            if _core._hands_intersect(p.body, p.rig, pose, side):
                hi = mid
            else:
                lo = mid
        for name, q in start.items():
            rotations[name] = q_slerp(q, closed[name], lo)


class _Hand:
    def __init__(self, g: RigGeo, side: str, mitten: bool = False):
        self.mitten = mitten
        self.g, self.side = g, side
        if not g.has(side + "IndexProximal"):
            raise ValueError("hand poses need a person with fingers=True")
        self.wrist = g.head[side + "Hand"]
        base = [g.head[side + n + "Proximal"] for n in _FINGERS]
        sign = 1 if side == "Right" else -1
        # u points to the thumb, d down the fingers, z out of the palm.
        # Longitudinal and transverse units match the sculpt's 111 mm
        # wrist-to-knuckle distance and 63 mm knuckle span.
        self.d = norm(sub(lerp(base[1], base[2], 0.5), self.wrist))
        self.z = mul(norm(cross(sub(base[0], base[3]), self.d)), sign)
        self.u = mul(cross(self.d, self.z), sign)
        self.scale = length(sub(base[1], self.wrist)) / 111
        self.breadth = length(sub(base[0], base[3])) / 63

    def vector(self, x: float, y: float, z: float) -> V:
        return add(mul(self.u, x), add(mul(self.d, y), mul(self.z, z)))

    def prayer_slope(self) -> float:
        return (0.31 if self.mitten else 0.25) * self.breadth / self.scale

    def fingers(self, kind: str, radius: float, extra: float = 0) -> dict[str, Q]:
        out: dict[str, Q] = {}
        g, side = self.g, self.side
        wide = self.breadth / self.scale
        pinch_tip = self.wrist
        for i, finger in enumerate(_FINGERS):
            if self.mitten and finger != "Middle":
                continue
            parent = QI
            # Absolute flexion in the wrist frame. Roll forward at the
            # knuckles, fold nearly parallel to the palm and tuck the
            # longer fingertips deeper into the hollow between the pads.
            breadth = min(wide - 1, 0.19)
            bend = (
                (79, 80, 83, 84)[i],
                (169, 172.7, 175.4, 166)[i] - (34, 42, 40, 48)[i] * breadth,
                (235, 263, 248, 236)[i] - (40, 32, 40, 60)[i] * breadth,
            )
            fan = 0.0
            if self.mitten:
                paddle = 167 - (48 if wide < 1 else 17) * (wide - 1)
                bend = (80, paddle, 224 - 47 * (wide - 1))
            elif kind in ("fist", "thumbs_up") or (kind == "clasp" and side == "Right"):
                fan = (i - 1.5) * 0.04 * min(wide, 1.1)
            if kind in ("open", "prayer", "wave") or (kind == "point" and (i == 0 or self.mitten)):
                bend = (0, 0, 0)
                if kind == "prayer":
                    # Counter the wrist tilt so each pad runs along the
                    # midline. Bring the shorter fingers up to the index.
                    tilt = math.degrees(math.atan(self.prayer_slope()))
                    lift = (3, 5, 6, 6)[i] if not self.mitten else 1
                    bend = (lift * wide - tilt, 2 * wide - tilt, 10 * wide - tilt)
                fan = (1.5 - i) * (0.115 if kind == "wave" else 0.018)
            elif kind == "clasp" and side == "Left":
                # The outside fingers have further to curl around the fist.
                if self.mitten:
                    wrap = 1.0 + 3 * extra
                else:
                    wrap = max(-1.45, (1.0, 2.1, 1.9, 1.55)[i] - 10 * (wide - 1)) + 5 * extra
                    if i == 3:
                        # Reach in around the far edge of the fist.
                        fan = 0.14 * extra
                bend = (23 + 4 * i + 2 * wrap, 49 + 5 * i + 6 * wrap, 68 + 6 * i + 11 * wrap)
            elif kind == "cup":
                # A transverse arch with the outer pads standing higher.
                # The short little finger stays straighter to reach the rim.
                bend = ((63, 84, 100), (57, 91, 105), (52, 85, 100), (56, 68, 80))[i]
            elif kind == "pinch":
                if i == 0 or self.mitten:
                    bend = (43, 102, 151)
                else:
                    bend = (3 * i, 7 * i, 11 * i)
                    fan = 0.075 * (1.25 - i)
            start = g.head[side + finger + "Proximal"]
            y = dot(sub(start, self.wrist), self.d) / self.scale
            z = dot(sub(start, self.wrist), self.z) / self.scale
            for j, joint in enumerate(("Proximal", "Intermediate", "Distal")):
                n = side + finger + joint
                angle = math.radians(bend[j])
                if kind == "grip":
                    # Tangent from this joint to a cylinder expanded by the
                    # finger pad. The smaller phalanges sit closer to the axis.
                    dy, dz = 106 - y, radius + 24 * wide - z
                    pad = (9.8 - 0.6 * i - 0.65 * j) * wide
                    theta = math.atan2(dz, dy) % math.tau
                    angle = theta - math.asin(min(1, (radius + pad + extra) / math.hypot(dy, dz)))
                spread = fan
                if kind == "cup" and not self.mitten:
                    # Anchor the middle finger. The shafts converge near
                    # the webs and run more nearly parallel at the rim.
                    spread = wide * (
                        (-0.06 - 0.21 * extra, -0.15, -0.08),
                        (-0.04, -0.055, -0.035),
                        (0.135 * extra, 0.045, 0.04),
                        (0.11 + 0.29 * extra, 0.23, 0.14),
                    )[i][j]
                direction = self.vector(spread, math.cos(angle), math.sin(angle))
                world = q_frames(self.u, g.vec(n), self.u, direction)
                out[n] = QI if kind == "relaxed" else q_mul(q_conj(parent), world)
                parent = world
                delta = mul(norm(direction), g.length(n))
                start = add(start, delta)
                y += dot(delta, self.d) / self.scale
                z += dot(delta, self.z) / self.scale
            if i == 0 or self.mitten:
                pinch_tip = start

        # Thumb opposition runs out of the palm plane, across the curled fingers.
        thumb = (
            (0.51 + 1.1 * (wide - 1), 1, 0.23 + 0.5 * (wide - 1)),
            (-0.43, 0.36, 1),
            (-1, 0.02, 0.19),
        )
        if kind == "point":
            thumb = ((0.35, 0.65, 1), (-0.5, 0.77, 0.49), (-1, 0.69, 0.03))
        if self.mitten and kind in ("point", "clasp"):
            thumb = ((0.35, 0.65, 1), (-0.5, 0.77, 0.64), (-1, 0.69, 0.08))
        elif self.mitten:
            thumb = ((0.65, 1, -0.01), (0, 1, 0.08), (0.02, 0.4, 1))
        if kind in ("open", "wave", "thumbs_up"):
            spread = {"open": 0.73, "wave": 0.95, "thumbs_up": 2.6}[kind]
            thumb = ((spread, 1, 0.1), (spread, 1, 0), (spread, 1, -0.12))
        elif kind == "prayer":
            thumb = ((1.32, 1, -0.19), (-0.1, 1, -0.29), (-0.18, 1, 0.04))
        elif kind == "grip":
            reach = max(0.0, min(1.5, (radius - 15) / 10))
            thumb = ((0.45, 0.65 - 0.23 * reach, 1), (-0.35, 0.73 - 0.28 * reach, 1), (-0.85, 1 - 0.65 * reach, 0.29))
        elif kind == "clasp" and side == "Left":
            reach = -1.1 + 0.7 * extra if self.mitten else -1.16 + 1.4 * extra
            thumb = ((0.75, reach, 1), (0.72, 0.46, 1), (0.45, 1, 0.65))
        elif kind == "cup":
            thumb = ((0.58 - 0.55 * extra, 1, 0.20), (-0.15, 1, 0.25), (-0.24, 1, 0.84))
        names = [side + "Thumb" + s for s in ("Metacarpal", "Proximal", "Distal")]
        targets = [self.vector(*v) for v in thumb]
        if kind == "pinch":
            root = g.head[names[0]]
            target = add(pinch_tip, mul(self.z, 13 * self.breadth))
            if self.mitten:
                target = add(pinch_tip, self.vector(15 * self.breadth, 0, 17 * self.breadth))
            middle, end, _ = two_bone(root, target, g.length(names[0]), sum(g.length(n) for n in names[1:]), self.u)
            targets = [sub(middle, root), sub(end, middle), sub(end, middle)]
        parent = QI
        for n, target in zip(names, targets):
            world = q_mul(q_swing(q_rot(parent, g.vec(n)), target), parent)
            out[n] = QI if kind == "relaxed" else q_mul(q_conj(parent), world)
            parent = world
        return out

    def grip(self, body: Any, diameter: float) -> tuple[dict[str, Q], V]:
        r = diameter / (2 * self.scale)
        offset = self.vector(0, 106 * self.scale, diameter / 2 + 24 * self.breadth)
        lo, hi = -4.0, 12.0
        # Find the smallest extra clearance needed for this mesh and its
        # actual skin weights. A rigid wrist transform preserves this fit.
        for _ in range(10):
            mid = (lo + hi) / 2
            rotations = self.fingers("grip", r, mid)
            pose = _core._pose_from_quats(rotations, {})
            if _core._hand_distance(body, self.g.sk, pose, self.side, self.u, offset) < diameter / 2:
                lo = mid
            else:
                hi = mid
        target = self.fingers("grip", r, hi)
        pose = _core._pose_from_quats(target, {})
        measured = 2 * _core._hand_distance(body, self.g.sk, pose, self.side, self.u, offset)
        if abs(measured - diameter) > 0.0003:
            raise ValueError(
                f"this hand cannot fit a {diameter:g} m handle, try a diameter closer to {self.scale * 30:.3f} m"
            )
        return target, offset


def layer(p: Any, side: str, kind: str, amount: float, diameter: float | None, name: str | None) -> Any:
    if side not in ("left", "right", "both"):
        raise ValueError("choose left, right or both hands")
    if kind not in POSES:
        raise ValueError(f"unknown hand pose {kind!r}, choose from {', '.join(POSES)}")
    if isinstance(amount, bool) or not 0 <= amount <= 1:
        raise ValueError("amount must be between 0 and 1")
    if kind == "grip":
        if diameter is None or isinstance(diameter, bool) or not math.isfinite(diameter) or diameter <= 0:
            raise ValueError("grip needs a positive handle diameter in metres")
    elif diameter is not None:
        raise ValueError("diameter is only for grip")
    g = RigGeo(p.rig)
    axes, rotations = [], {}
    for s in (("Right", "Left") if side == "both" else (side.title(),)):
        h = _Hand(g, s, p._build_kwargs["detail"] == "low")
        if diameter is not None:
            target, offset = h.grip(p.body, diameter)
            axes.append((s, offset, h.u))
        else:
            target = h.fingers(kind, 0.0)
            if kind == "cup":
                digits = ("Thumb",) if h.mitten else ("Index", "Ring", "Little", "Thumb")
                _close_to_contact(p, target, h.fingers(kind, 0.0, 1.0), [s + d for d in digits], s)
            elif kind == "clasp" and s == "Left":
                # Fit in the companion clip's wrist frames. Only the
                # finger rotations belong in the reusable layer.
                right = _Hand(g, "Right", h.mitten)
                candidate = _arms(p, g, kind, None)
                candidate.update(right.fingers(kind, 0.0))
                candidate.update(target)
                digits = ("Middle", "Thumb") if h.mitten else (*_FINGERS, "Thumb")
                _close_to_contact(p, candidate, h.fingers(kind, 0.0, 1.0), [s + d for d in digits], None)
                target = {n: candidate[n] for n in target}
        # Curl the fingers under the opposing thumb before it closes.
        for n, q in target.items():
            oppose = "Thumb" in n and (kind == "fist" or (kind == "clasp" and s == "Right"))
            local = q_slerp(QI, q, amount ** 2 if oppose else amount)
            if oppose and n.endswith("Metacarpal"):
                swing = 17 * math.sin(math.pi * amount) * (1 if s == "Right" else -1)
                local = q_mul(q_axis(h.u, swing), q_mul(q_axis(h.d, swing), local))
            rotations[n] = local
    pose = _core._pose_from_quats(rotations, {})
    clip = _poses.clip(name or f"hand_{side}_{kind}", 1.0, {0.: pose, 1.: pose})
    return _core._clip_hand_layer(clip, axes)


def together(p: Any, kind: str, *, amount: float = 1.0) -> Any:
    """Companion clip. Both elbows bend outwards toward a shared chest-height target."""
    g = RigGeo(p.rig)
    fingers = layer(p, "both", kind, amount, None, None)
    rotations, _ = _core._pose_quats(fingers.keys[0.])
    for n, q in _arms(p, g, kind, fingers).items():
        rotations[n] = q_slerp(QI, q, amount)
    pose = _core._pose_from_quats(rotations, {})
    return _poses.clip(kind, 1.0, {0.: pose, 1.: pose})


def _arms(p: Any, g: RigGeo, kind: str, fingers: Any) -> dict[str, Q]:
    rotations = {}
    center = lerp(g.head["RightUpperArm"], g.head["LeftUpperArm"], 0.5)
    for side, sign in (("Right", -1), ("Left", 1)):
        hand = _Hand(g, side, p._build_kwargs["detail"] == "low")
        upper, lower = side + "UpperArm", side + "LowerArm"
        shoulder = g.head[upper]
        a, b = g.length(upper), g.length(lower)
        radial = (0.0, 0.0, -1.0)
        if kind == "prayer":
            radial = (sign * 0.03, 0.0, -1.0)
            direction = (-sign * hand.prayer_slope(), 1.0, 0.0)
            # Support the actual posed palm against the sagittal plane.
            orientation = q_frames(hand.u, hand.d, radial, direction)
            normal = q_rot(q_conj(orientation), (-sign, 0.0, 0.0))
            spacing = _core._hand_distance(p.body, p.rig, fingers.keys[0.], side, normal, None)
            offset = (sign * (spacing + 0.0001), -0.29 * (a + b), 0.55 * (a + b))
        elif side == "Right":
            offset = (-94 * hand.scale, -0.48 * (a + b), 0.58 * (a + b))
            direction = (1.0, 0.0, 0.0)
        else:
            x, y, z = (37, 52, 76) if hand.mitten else (35, 45, 72)
            offset = (
                x * hand.scale,
                -0.48 * (a + b) + y * hand.breadth,
                0.58 * (a + b) - z * hand.scale,
            )
            direction = (-0.38 if hand.mitten else -0.5, 0.0, 1.0)
            radial = (-1.0, 0.0, 0.0)
        elbow, end, _ = two_bone(shoulder, add(center, offset), a, b, (sign, -1.0, 0.0))
        arm = q_swing(g.vec(upper), sub(elbow, shoulder))
        forearm = q_mul(q_swing(q_rot(arm, g.vec(lower)), sub(end, elbow)), arm)
        wrist = q_frames(hand.u, hand.d, radial, direction)
        rotations[upper] = arm
        rotations[lower] = q_mul(q_conj(arm), forearm)
        rotations[side + "Hand"] = q_mul(q_conj(forearm), wrist)
    return rotations
