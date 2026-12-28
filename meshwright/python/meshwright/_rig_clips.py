"""Slice 33: ready-made clips fitted to a standard rig's proportions.

Every clip is solved key by key (24 keys a second) from a small body description: where the pelvis
is and how it turns, how the spine and neck bend, where each foot is (two-bone IK with the knee
toward the front, heel and toe roll about the heel and the ball), and how each arm hangs or swings.
Feet that carry weight are placed exactly on the ground, so they neither slide nor sink.

Dials (the same pattern as looks: plain numbers with sensible ranges; the same call with the same
dials gives the same clip, byte for byte):
- `speed` (0.25 to 3, default 1): faster or slower; walks and runs take longer strides as well;
- `weight` (0 to 1, default 0.5): 0 light (an elf), 1 heavy (a troll: lower, wider, slower);
- `energy` (0 to 1, default 0.5): 0 tired, 1 eager;
- `handed` ("right" or "left", humanoid): the hand that attacks and waves;
- `travel` (False): move the root forward with the walk (root motion); the clip then does not loop.

Each clip is an ordinary `mw.Clip` (`.keys`, `.with_keys`, `pose.merge`) that a script can change.
"""

from __future__ import annotations

import json
import math
from typing import Any, Callable, Sequence

from meshwright import _core
from meshwright import _poses
from meshwright._rig import info, kind_of
from meshwright._rig_math import (
    FRONT,
    LEFT,
    QI,
    UP,
    V,
    Q,
    add,
    cross,
    dot,
    euler,
    length,
    lerp,
    mul,
    norm,
    perp,
    q_axis,
    q_conj,
    q_frames,
    q_mul,
    q_norm,
    q_rot,
    q_slerp,
    smooth,
    smoother,
    sub,
    two_bone,
)

HUMANOID_CLIPS = ("idle", "walk", "run", "jump", "crouch", "attack", "hit", "die", "sit", "wave")
PEOPLE_EXTRA_CLIPS = (
    "sit_down", "sit_idle", "stand_up",
    "chop", "dig", "hammer",
    "talk",
    "carry_idle", "carry_walk", "carry_one_idle", "carry_one_walk",
    "cast",
    "shove", "pushed", "pushed_down", "push_walk",
    "sit_drink", "sit_pour",
)
PEOPLE_CLIPS = HUMANOID_CLIPS + ("kneel",) + PEOPLE_EXTRA_CLIPS
FACE_CLIPS = (
    "blink",
    "talk",
    "smile",
    "frown",
    "angry",
    "sad",
    "surprised",
    "afraid",
    "disgusted",
    "look_around",
)
QUADRUPED_CLIPS = ("idle", "walk", "trot", "run", "sit", "lie", "attack", "hit", "die")
ONE_SHOT = {
    "jump", "attack", "hit", "die", "sit", "lie",
    "sit_down", "stand_up", "cast", "shove", "pushed", "pushed_down",
    "sit_drink", "sit_pour",
}
# Slice 39c, round 2: the least swing lift of a walk (3 × the motion checks' 12 mm FOOT_DOWN_M).
MIN_SWING_LIFT_M = 0.048
GROUND_FIT = {"die", "sit", "lie", "pushed_down"}
KEYS_PER_SECOND = 24
DIALS = ("speed", "weight", "energy", "handed", "travel")
# Breast sway (slice 61): the apex's share of the chest's acceleration, its largest swing, the
# shortest bone taken as a pendulum, and the hardest jolt followed.
BREAST_SWAY_GAIN = 0.8
BREAST_SWAY_SIDE = 2.0
BREAST_SWAY_MAX_DEG = 9.0
BREAST_SWAY_MIN_LEN_M = 0.03
BREAST_SWAY_MAX_ACC = 14.0
# Arms beside a large bust: degrees further out for each metre of breast (base to apex) past the
# first, and the most.
ARM_CLEAR_FROM_M = 0.09
ARM_CLEAR_DEG_PER_M = 130.0
# and for each metre its apex stands outward of this far from the midline (a soft one spreads).
ARM_CLEAR_OUT_FROM_M = 0.095
ARM_CLEAR_OUT_DEG_PER_M = 160.0
ARM_CLEAR_MAX_DEG = 13.0


def _dials(kind: str, name: str, dials: dict[str, Any]) -> dict[str, Any]:
    extra_keys: tuple[str, ...] = ()
    if kind == "humanoid" and name in PEOPLE_EXTRA_CLIPS:
        from meshwright._people_clips import extra_dials_for, validate_extra_dials

        extra_keys = extra_dials_for(name)
    allowed = set(DIALS) | set(extra_keys)
    unknown = sorted(set(dials) - allowed)
    if unknown:
        all_names = ", ".join((*DIALS, *extra_keys))
        raise TypeError(f"clip {name!r}: unknown dial(s) {unknown}; dials are {all_names}")
    out = {"speed": 1.0, "weight": 0.5, "energy": 0.5, "handed": "right", "travel": False}
    for k, v in dials.items():
        if k in DIALS:
            out[k] = v
    for k, lo, hi in (("speed", 0.25, 3.0), ("weight", 0.0, 1.0), ("energy", 0.0, 1.0)):
        x = out[k]
        if isinstance(x, bool) or not isinstance(x, (int, float)) or not math.isfinite(x):
            raise TypeError(f"{k}: expected a number from {lo} to {hi}, got {x!r}")
        if not lo <= float(x) <= hi:
            raise ValueError(f"{k}: {x} is outside {lo} to {hi}")
        out[k] = float(x)
    if out["handed"] not in ("right", "left"):
        raise ValueError(f"handed: expected 'right' or 'left', got {out['handed']!r}")
    if not isinstance(out["travel"], bool):
        raise TypeError(f"travel: expected True or False, got {out['travel']!r}")
    if kind == "humanoid" and name in PEOPLE_EXTRA_CLIPS:
        from meshwright._people_clips import validate_extra_dials

        out.update(validate_extra_dials(name, dials))
    return out


# ---------------------------------------------------------------------------------------------
# The rig as plain geometry, with forward kinematics matching the core
# ---------------------------------------------------------------------------------------------


class RigGeo:
    def __init__(self, sk: Any) -> None:
        self.sk = sk
        self.order: list[str] = []
        self.head: dict[str, V] = {}
        self.tail: dict[str, V] = {}
        self.parent: dict[str, str | None] = {}
        for b in sk.bones:
            self.order.append(b.name)
            self.head[b.name] = (b.head.x, b.head.y, b.head.z)
            self.tail[b.name] = (b.tail.x, b.tail.y, b.tail.z)
            self.parent[b.name] = b.parent
        self.names = set(self.order)

    def has(self, n: str) -> bool:
        return n in self.names

    def vec(self, n: str) -> V:
        return sub(self.tail[n], self.head[n])

    def length(self, n: str) -> float:
        return length(self.vec(n))


class Solver:
    """Builds one key: world rotations top-down, then local rotations for the pose."""

    def __init__(self, g: RigGeo) -> None:
        self.g = g
        self.W: dict[str, Q] = {}
        self.P: dict[str, V] = {}
        self.L: dict[str, Q] = {}
        self.M: dict[str, V] = {}

    def place(self, n: str, local: Q, move: V | None = None) -> None:
        g = self.g
        p = g.parent[n]
        if move is not None:
            self.M[n] = move
        m = self.M.get(n, (0.0, 0.0, 0.0))
        if p is None:
            self.W[n] = q_norm(local)
            self.P[n] = add(g.head[n], m)
        else:
            self.W[n] = q_norm(q_mul(self.W[p], local))
            self.P[n] = add(self.P[p], q_rot(self.W[p], add(sub(g.head[n], g.head[p]), m)))
        self.L[n] = q_norm(local)

    def set_world(self, n: str, world: Q) -> None:
        p = self.g.parent[n]
        local = world if p is None else q_mul(q_conj(self.W[p]), world)
        self.place(n, local)

    def tip(self, n: str) -> V:
        return add(self.P[n], q_rot(self.W[n], self.g.vec(n)))

    def where(self, n: str, rest_point: V) -> V:
        """A point fixed to bone n, given at rest."""
        return add(self.P[n], q_rot(self.W[n], sub(rest_point, self.g.head[n])))

    def head_if_placed(self, n: str) -> V:
        """Where bone n's head goes given its parent is placed."""
        g = self.g
        p = g.parent[n]
        m = self.M.get(n, (0.0, 0.0, 0.0))
        if p is None:
            return add(g.head[n], m)
        return add(self.P[p], q_rot(self.W[p], add(sub(g.head[n], g.head[p]), m)))

    def fill(self) -> None:
        for n in self.g.order:
            if n not in self.L:
                self.place(n, QI)

    def pose(self) -> Any:
        self.fill()
        rots = {}
        for n in self.g.order:
            q = self.L[n]
            if n in ("LeftEye", "RightEye", "Jaw") and abs(q[0]) < 1e-7 and abs(q[1]) < 1e-7 and abs(q[2]) < 1e-7:
                continue
            rots[n] = _r(q)
        moves = {n: tuple(round(c, 9) for c in m) for n, m in self.M.items() if any(abs(c) > 1e-12 for c in m)}
        return _core._pose_from_quats(rots, moves)


def _r(q: Q) -> tuple[float, float, float, float]:
    return tuple(round(c, 9) for c in q)  # type: ignore[return-value]


def _hinge_chain(s: Solver, upper: str, lower: str, top: V, mid: V, end: V, rest_axis: V) -> None:
    """Point `upper` from top to mid and `lower` from mid to end, with the hinge axis kept."""
    g = s.g
    d1 = sub(mid, top)
    d2 = sub(end, mid)
    a = cross(d1, d2)
    if length(a) < 1e-9 * (length(d1) * length(d2) + 1e-12):
        a = rest_axis
    a = norm(a)
    s.set_world(upper, q_frames(rest_axis, g.vec(upper), a, d1))
    s.set_world(lower, q_frames(rest_axis, g.vec(lower), a, d2))


def _rest_axis(g: RigGeo, upper: str, lower: str, fallback: V = LEFT) -> V:
    a = cross(g.vec(upper), g.vec(lower))
    return norm(a, fallback=fallback)


# ---------------------------------------------------------------------------------------------
# Humanoid
# ---------------------------------------------------------------------------------------------


class Human:
    def __init__(self, g: RigGeo) -> None:
        self.g = g
        self.sides = ("Left", "Right")
        self.sx = {"Left": 1.0, "Right": -1.0}
        hip = g.head["LeftUpperLeg"]
        self.leg = hip[1]
        self.l1 = {s: g.length(f"{s}UpperLeg") for s in self.sides}
        self.l2 = {s: g.length(f"{s}LowerLeg") for s in self.sides}
        self.ankle0 = {s: g.head[f"{s}Foot"] for s in self.sides}
        self.ball0 = {s: g.head[f"{s}Toes"] for s in self.sides}
        self.toe0 = {s: g.tail[f"{s}Toes"] for s in self.sides}
        self.heel0 = {}
        for s in self.sides:
            a, t = self.ankle0[s], self.toe0[s]
            self.heel0[s] = (a[0], 0.0, a[2] - 0.36 * (t[2] - a[2]))
        self.leg_axis = {s: _rest_axis(g, f"{s}UpperLeg", f"{s}LowerLeg") for s in self.sides}
        self.arm_axis = {s: _rest_axis(g, f"{s}UpperArm", f"{s}LowerArm", fallback=(0.0, -self.sx[s], 0.0)) for s in self.sides}
        self.palm_rest = {s: self._rest_palm(s) for s in self.sides}
        self.hips0 = g.head["Hips"]
        self.height = max(p[1] for p in list(g.head.values()) + list(g.tail.values()))
        self.spine = [n for n in ("Spine", "Chest", "UpperChest") if g.has(n)]
        self.spine_w = {"Spine": 0.3, "Chest": 0.35, "UpperChest": 0.35}
        self.fingers = [] if info(g.sk).get("surface_hands") else [n for n in g.order if any(n.startswith(s + f) for s in self.sides for f in ("Index", "Middle", "Ring", "Little", "Thumb"))]
        # Slice 61: a large bust (its sway bones tell how large) holds the arms further out
        # wherever they hang or reach beside the chest, as a heavy body does.
        bl = max((g.length(n) for n in ("LeftBreast", "RightBreast") if g.has(n)), default=0.0)
        out = max((abs(g.tail[n][0]) for n in ("LeftBreast", "RightBreast") if g.has(n)), default=0.0)
        self.arm_clear = min(
            ARM_CLEAR_MAX_DEG,
            ARM_CLEAR_DEG_PER_M * max(0.0, bl - ARM_CLEAR_FROM_M) + ARM_CLEAR_OUT_DEG_PER_M * max(0.0, out - ARM_CLEAR_OUT_FROM_M),
        )

    def _rest_palm(self, side: str) -> V:
        """Outward palm normal of `side` in the rig's rest pose."""
        g = self.g
        if all(g.has(f"{side}{f}Proximal") for f in ("Index", "Middle", "Ring", "Little")):
            wrist = g.head[f"{side}Hand"]
            idx = g.head[f"{side}IndexProximal"]
            mid = g.head[f"{side}MiddleProximal"]
            ring = g.head[f"{side}RingProximal"]
            lit = g.head[f"{side}LittleProximal"]
            d = norm(sub(lerp(mid, ring, 0.5), wrist))
            sign = -self.sx[side]
            return norm(mul(cross(sub(idx, lit), d), sign), fallback=(0.0, -1.0, 0.0))
        hand_dir = norm(g.vec(f"{side}Hand"))
        return norm(perp((0.0, -1.0, 0.0), hand_dir), fallback=(0.0, -1.0, 0.0))

    # --- the body above the legs --------------------------------------------------------------

    def torso(self, s: Solver, k: dict[str, Any]) -> None:
        g = self.g
        if g.has("Root"):
            s.place("Root", QI, k.get("root", (0.0, 0.0, 0.0)))
        pr = k.get("pelvis_rot", (0.0, 0.0, 0.0))
        s.place("Hips", euler(*pr), k.get("pelvis", (0.0, 0.0, 0.0)))
        sp = k.get("spine", (0.0, 0.0, 0.0))
        tot = sum(self.spine_w[n] for n in self.spine) or 1.0
        for n in self.spine:
            f = self.spine_w[n] / tot
            s.place(n, euler(sp[0] * f, sp[1] * f, sp[2] * f))
        nk = k.get("neck", (0.0, 0.0, 0.0))
        s.place("Neck", euler(nk[0] * 0.4, nk[1] * 0.4, nk[2] * 0.4))
        s.place("Head", euler(nk[0] * 0.6, nk[1] * 0.6, nk[2] * 0.6))

    def arm(self, s: Solver, side: str, fwd: float, out: float, elbow: float, flex: V = FRONT, shrug: float = 0.0,
            wrist: float = 0.0, curl: float = 0.0, palm: V | None = None, pronate: float = 0.0) -> None:
        g = self.g
        sx = self.sx[side]
        if self.arm_clear:
            # Beside and in front of the chest only: an arm behind the back or overhead is clear.
            out += self.arm_clear * smooth((fwd + 40.0) / 30.0) * (1.0 - smooth((fwd - 95.0) / 40.0))
        s.place(f"{side}Shoulder", q_axis(FRONT, sx * shrug))
        chest = s.W[g.parent[f"{side}Shoulder"]]
        fr, orr = math.radians(fwd), math.radians(out)
        d_body = q_rot(q_axis(FRONT, sx * out), (0.0, -math.cos(fr), math.sin(fr)))
        u = q_rot(chest, d_body)
        f_ref = norm(perp(q_rot(chest, norm(flex)), u), fallback=q_rot(chest, UP))
        a = norm(cross(u, f_ref), fallback=self.arm_axis[side])
        fore = q_rot(q_axis(a, elbow), u)
        q_upper = q_frames(self.arm_axis[side], g.vec(f"{side}UpperArm"), a, u)
        q_fore0 = q_frames(self.arm_axis[side], g.vec(f"{side}LowerArm"), a, fore)
        s.set_world(f"{side}UpperArm", q_upper)

        # Turn the forearm so the palm faces the body's side (toward the thigh, thumb forward),
        # or `palm` in the chest frame when given, split across LowerArm (55%) and Hand (45%).
        fore_u = norm(fore)
        p0 = q_rot(q_fore0, self.palm_rest[side])
        p_ref = (-sx, 0.0, 0.0) if palm is None else norm(palm)
        p_want = q_rot(chest, p_ref)
        p0_p = perp(p0, fore_u)
        pw_p = perp(p_want, fore_u)
        twist_deg = 0.0
        if length(p0_p) > 1e-6 and length(pw_p) > 1e-6:
            p0_n, pw_n = norm(p0_p), norm(pw_p)
            cos_t = max(-1.0, min(1.0, dot(p0_n, pw_n)))
            sin_t = dot(fore_u, cross(p0_n, pw_n))
            twist_deg = math.degrees(math.atan2(sin_t, cos_t))
        twist_deg += sx * pronate
        while twist_deg > 180.0:
            twist_deg -= 360.0
        while twist_deg < -180.0:
            twist_deg += 360.0
        twist_deg = max(-140.0, min(140.0, twist_deg))

        q_lower = q_norm(q_mul(q_axis(fore_u, 0.55 * twist_deg), q_fore0))
        q_hand = q_norm(q_mul(q_axis(fore_u, twist_deg), q_fore0))
        if wrist:
            q_hand = q_norm(q_mul(q_hand, q_axis(self.arm_axis[side], wrist)))
        s.set_world(f"{side}LowerArm", q_lower)
        s.set_world(f"{side}Hand", q_hand)
        if curl:
            palm_loc = self.palm_rest[side]
            for n in self.fingers:
                if not n.startswith(side):
                    continue
                d = norm(g.vec(n))
                c = norm(cross(d, palm_loc), fallback=(0.0, 0.0, -sx))
                amt = curl * (0.6 if "Thumb" in n else 1.0)
                s.place(n, q_axis(c, amt))

    def leg_ik(self, s: Solver, side: str, ankle: V, foot_q: Q, toe_q: Q) -> None:
        g = self.g
        hip = s.head_if_placed(f"{side}UpperLeg")
        pole = q_rot(s.W["Hips"], FRONT)
        pole = norm(add(pole, mul(q_rot(foot_q, FRONT), 0.5)))
        knee, end, _ = two_bone(hip, ankle, self.l1[side], self.l2[side], pole)
        _hinge_chain(s, f"{side}UpperLeg", f"{side}LowerLeg", hip, knee, end, self.leg_axis[side])
        s.set_world(f"{side}Foot", foot_q)
        s.set_world(f"{side}Toes", toe_q)

    def leg_fk(self, s: Solver, side: str, fwd: float, out: float, knee: float, foot: float = 0.0) -> None:
        g = self.g
        sx = self.sx[side]
        hips = s.W["Hips"]
        fr = math.radians(fwd)
        u = q_rot(hips, q_rot(q_axis(FRONT, sx * out), (0.0, -math.cos(fr), math.sin(fr))))
        back = q_rot(hips, (0.0, 0.0, -1.0))
        a = norm(cross(u, norm(perp(back, u), fallback=back)), fallback=self.leg_axis[side])
        shin = q_rot(q_axis(a, knee), u)
        s.set_world(f"{side}UpperLeg", q_frames(self.leg_axis[side], g.vec(f"{side}UpperLeg"), a, u))
        s.set_world(f"{side}LowerLeg", q_frames(self.leg_axis[side], g.vec(f"{side}LowerLeg"), a, shin))
        s.place(f"{side}Foot", q_axis(LEFT, foot))
        s.place(f"{side}Toes", QI)

    # --- feet on the ground -------------------------------------------------------------------

    def foot_on_ground(self, side: str, dz: float, pitch: float, yaw: float = 0.0, lift: float = 0.0,
                       pivot: str = "flat", dx: float = 0.0, toe_pitch: float = 0.0) -> tuple[V, Q, Q]:
        """Ankle target and foot/toe world rotations for a foot moved `dz` along the ground, pitched
        `pitch` degrees (heel up positive) about its heel or ball."""
        qy = q_axis(UP, yaw)
        qf = q_norm(q_mul(qy, q_axis(LEFT, pitch)))
        a0, b0, h0 = self.ankle0[side], self.ball0[side], self.heel0[side]
        off = (dx, lift, dz)
        if pivot == "ball":
            piv = add(b0, off)
            ankle = add(piv, q_rot(qf, sub(a0, b0)))
            qt = q_norm(q_mul(qy, q_axis(LEFT, toe_pitch)))
        elif pivot == "heel":
            piv = add(h0, off)
            ankle = add(piv, q_rot(qf, sub(a0, h0)))
            qt = qf
        else:
            ankle = add(a0, off)
            qt =q_norm(q_mul(qy, q_axis(LEFT, toe_pitch if toe_pitch else pitch)))
        return ankle, qf, qt

    def stance(self, s: Solver, k: dict[str, Any]) -> None:
        """Legs: each foot either on the ground (IK) or posed freely (FK)."""
        feet = k.get("feet", {})
        legs = k.get("legs", {})
        for side in self.sides:
            if side in legs:
                self.leg_fk(s, side, *legs[side])
            else:
                ankle, qf, qt = feet.get(side) or self.foot_on_ground(side, 0.0, 0.0)
                self.leg_ik(s, side, ankle, qf, qt)

    def solve_state(self, k: dict[str, Any]) -> Solver:
        s = Solver(self.g)
        self.torso(s, k)
        arms = k.get("arms", {})
        for side in self.sides:
            self.arm(s, side, **arms.get(side, {"fwd": 4.0, "out": 8.0, "elbow": 12.0}))
        self.stance(s, k)
        return s

    def solve(self, k: dict[str, Any]) -> Any:
        return self.solve_state(k).pose()

    def max_pelvis_y(self, k: dict[str, Any], reach: float = 0.985) -> float:
        """Highest pelvis offset (y) at which both IK feet of key k are in reach."""
        pr = k.get("pelvis_rot", (0.0, 0.0, 0.0))
        p = k.get("pelvis", (0.0, 0.0, 0.0))
        q = euler(*pr)
        best = math.inf
        for side in self.sides:
            if side in k.get("legs", {}):
                continue
            ankle = (k.get("feet", {}).get(side) or self.foot_on_ground(side, 0.0, 0.0))[0]
            hip_rel = q_rot(q, sub(self.g.head[f"{side}UpperLeg"], self.hips0))
            hip_xz = (self.hips0[0] + p[0] + hip_rel[0], self.hips0[2] + p[2] + hip_rel[2])
            dx, dz = hip_xz[0] - ankle[0], hip_xz[1] - ankle[2]
            r = (self.l1[side] + self.l2[side]) * reach
            h2 = r * r - dx * dx - dz * dz
            if h2 <= 0:
                return -math.inf
            y_hip = ankle[1] + math.sqrt(h2)
            best = min(best, y_hip - hip_rel[1] - self.hips0[1])
        return best


# --- humanoid clip descriptions: t -> key ---------------------------------------------------


def _arm(fwd: float, out: float, elbow: float, flex: V = FRONT, shrug: float = 0.0, wrist: float = 0.0,
         curl: float = 0.0, palm: V | None = None, pronate: float = 0.0) -> dict[str, Any]:
    out_d: dict[str, Any] = {
        "fwd": fwd, "out": out, "elbow": elbow, "flex": flex,
        "shrug": shrug, "wrist": wrist, "curl": curl, "pronate": pronate,
    }
    if palm is not None:
        out_d["palm"] = palm
    return out_d


def _mix(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def _track(points: Sequence[tuple[float, Any]], t: float, ease: Callable[[float], float] = smoother) -> Any:
    """Value of a keyed track at t: numbers, tuples of numbers or dicts of them, eased between."""
    if t <= points[0][0]:
        return _blend(points[0][1], points[0][1], 0.0)
    for (t0, a), (t1, b) in zip(points, points[1:]):
        if t <= t1:
            u = ease((t - t0) / (t1 - t0)) if t1 > t0 else 1.0
            return _blend(a, b, u)
    return _blend(points[-1][1], points[-1][1], 0.0)


def _blend(a: Any, b: Any, u: float) -> Any:
    """A copy of a blended toward b (keys only in one side are taken from it)."""
    if a is None or b is None:
        return a if u < 0.5 else b
    if isinstance(a, dict):
        keys = list(a) + [k for k in b if k not in a]
        return {k: _blend(a[k], b[k], u) if (k in a and k in b) else _blend(a.get(k, b.get(k)), a.get(k, b.get(k)), 0.0) for k in keys}
    if isinstance(a, tuple):
        return tuple(_blend(x, y, u) for x, y in zip(a, b))
    return a + (b - a) * u


class HumanClips:
    def __init__(self, h: Human, d: dict[str, Any]) -> None:
        self.h = h
        self.d = d
        L = h.leg
        w, e = d["weight"], d["energy"]
        self.L = L
        self.w, self.e = w, e
        self.main = "Right" if d["handed"] == "right" else "Left"
        self.off = "Left" if self.main == "Right" else "Right"
        # Resting arms: heavier bodies hold them further out.
        self.arm_out = 7.0 + 13.0 * w
        self.hang = _arm(4.0, self.arm_out, 12.0 + 6.0 * w)
        self.slump = (1.0 - e) * 6.0 + 4.0 * w
        self.clip_extras: dict[str, Any] = {}

    def rest_arms(self, sway: float = 0.0) -> dict[str, Any]:
        return {s: dict(self.hang, fwd=self.hang["fwd"] + sway * (1 if s == "Left" else -1)) for s in self.h.sides}

    def base(self) -> dict[str, Any]:
        return {"pelvis": (0.0, -0.02 * self.L * (0.5 + self.w), 0.0), "spine": (self.slump, 0.0, 0.0),
                "neck": (2.0 * (1.0 - self.e), 0.0, 0.0), "arms": self.rest_arms()}

    # -- loops -------------------------------------------------------------------------------

    def idle(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        T = 3.2 / math.sqrt(self.d["speed"])
        L, w, e = self.L, self.w, self.e
        b = self.base()

        def at(t: float) -> dict[str, Any]:
            ph = 2.0 * math.pi * t / T
            k = dict(b)
            sway = 0.006 * L * (1.0 + w) * math.sin(ph)
            k["pelvis"] = (sway, b["pelvis"][1] - 0.004 * L * math.sin(2 * ph) ** 2, 0.0)
            k["pelvis_rot"] = (0.0, 0.0, -1.2 * math.sin(ph))
            k["spine"] = (b["spine"][0] + 1.5 * math.sin(2 * ph), 0.0, 1.2 * math.sin(ph))
            k["neck"] = (b["neck"][0] - 1.0 * math.sin(2 * ph), 4.0 * (0.5 + e) * math.sin(ph), 0.0)
            k["arms"] = {s: dict(self.hang, fwd=self.hang["fwd"] + 2.0 * math.sin(2 * ph), shrug=1.5 * math.sin(2 * ph)) for s in self.h.sides}
            return k

        return T, True, at

    def crouch(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        T = 2.4 / math.sqrt(self.d["speed"])
        L, w = self.L, self.w

        def at(t: float) -> dict[str, Any]:
            ph = 2.0 * math.pi * t / T
            k = {
                "pelvis": (0.0, -0.33 * L + 0.006 * L * math.sin(2 * ph), -0.06 * L),
                "spine": (24.0 + 2.0 * math.sin(2 * ph), 0.0, 0.0),
                "neck": (-18.0, 3.0 * math.sin(ph), 0.0),
                "arms": {s: _arm(32.0, self.arm_out + 6.0, 45.0 + 3.0 * math.sin(2 * ph)) for s in self.h.sides},
            }
            return k

        return T, True, at

    def _gait_pelvis_envelope(
        self, raw: Callable[[float], dict[str, Any]], T: float, reach_lim: float, margin_m: float
    ) -> Callable[[float], float]:
        """Smooth periodic per-frame pelvis drop where a foot would exceed leg reach,
        without dragging mid-stance or flight down to the worst frame's height."""
        h = self.h
        n = 48
        exc = [0.0] * n
        for i in range(n):
            k = raw(T * i / n)
            m = h.max_pelvis_y(k, reach=reach_lim)
            if math.isfinite(m):
                exc[i] = max(0.0, k["pelvis"][1] - m + margin_m)
            else:
                exc[i] = max(0.0, k["pelvis"][1] + 0.15 * self.L)
        # Smooth upward-preserving circular filter so transitions are smooth yet every frame stays in reach.
        env = list(exc)
        for _ in range(3):
            nxt = [0.0] * n
            for i in range(n):
                avg = 0.25 * env[(i - 1) % n] + 0.5 * env[i] + 0.25 * env[(i + 1) % n]
                nxt[i] = max(exc[i], avg)
            env = nxt

        def drop_at(t: float) -> float:
            u = ((t / T) % 1.0) * n
            i0 = int(math.floor(u)) % n
            i1 = (i0 + 1) % n
            a = u - math.floor(u)
            return env[i0] + (env[i1] - env[i0]) * a

        return drop_at

    def walk_core(
        self,
        *,
        s_scale: float = 1.0,
        t_scale: float = 1.0,
        yaw_scale: float = 1.0,
        lean_add: float = 0.0,
        duty_add: float = 0.0,
        pelvis_z_off: float = 0.0,
        pelvis_lean_share: float = 0.40,
        toe_off_add: float = 0.0,
    ) -> tuple[float, float, float, Callable[[float], dict[str, Any]]]:
        """Shared upright human walk core returning (T, S, v_fwd, base_at).
        Used by walk, carry_walk, carry_one_walk, and push_walk."""
        h = self.h
        L, w, e, sp = self.L, self.w, self.e, self.d["speed"]
        # Froude-scaled upright walk: step ~0.75-0.78*L, 1.2-1.4 m/s.
        w_rel = w - 0.5
        e_rel = e - 0.5
        heavy_t = max(0.0, min(1.0, (w - 0.55) / 0.35))
        T = 1.01 * t_scale * math.sqrt(L / 0.9) * (1.0 + 0.26 * w_rel) * (1.0 - 0.26 * e_rel) / (sp ** 0.4)
        S = 1.52 * s_scale * L * (sp ** 0.6) * (1.0 + 0.28 * e_rel) * (1.0 - 0.30 * w_rel)
        # Keep stride geometrically reachable on extreme short-legged builds (e.g. chibi/heavy rigs).
        leg_reach = 0.5 * (h.l1["Left"] + h.l2["Left"] + h.l1["Right"] + h.l2["Right"])
        duty = min(0.70, max(0.54, 0.58 + duty_add + 0.08 * w_rel))
        max_s = 1.88 * leg_reach / max(0.50, duty)
        S = min(S, max_s)
        T = round(T, 6)
        v_fwd = S / T
        # Stance is asymmetric around the hip: heel strike ~40% in front, toe-off ~60% behind
        # (plantarflexion on the ball extends trailing reach by ~foot length).
        shift = 0.10 * (1.0 - 0.5 * heavy_t)
        dz_front = (0.5 - shift) * duty * S
        dz_back = -(0.5 + shift) * duty * S
        mid_f = (0.5 - shift) * duty
        lift = max((0.052 + 0.018 * e) * L, MIN_SWING_LIFT_M)
        dorsi, toe_off = 16.0 + 4.0 * e, 34.0 + 8.0 * e + toe_off_add
        lean = 1.2 + lean_add + self.slump * 0.20
        # Inverted pendulum: tall at mid-stance (knee 5-15 deg), dipping 3-5 cm at double-support.
        bob = (0.020 - 0.006 * heavy_t + 0.003 * e) * L
        drop = (0.022 + 0.024 * heavy_t + 0.010 * w_rel) * L
        travel = self.d["travel"]
        heel_t = 0.09
        toe_t = max(heel_t + 0.10, duty - 0.22)
        sway = (0.012 + 0.024 * w) * L
        roll_a = 2.8 + 3.4 * w
        yaw_a = (6.0 + 3.0 * e) * yaw_scale
        phase = {"Left": 0.0, "Right": 0.5}

        def foot(side: str, f: float) -> tuple[V, Q, Q]:
            f = f % 1.0
            if f < duty:
                dz = dz_front - S * f
                if f < heel_t:
                    p = -dorsi * (1.0 - smooth(f / heel_t))
                    return h.foot_on_ground(side, dz, p, pivot="heel")
                if f < toe_t:
                    return h.foot_on_ground(side, dz, 0.0)
                p = toe_off * (smooth((f - toe_t) / (duty - toe_t)) ** 1.25)
                return h.foot_on_ground(side, dz, p, pivot="ball", toe_pitch=0.0)
            sw = (f - duty) / (1.0 - duty)
            # Match stance ground speed at liftoff; approach dz_front cleanly from behind without overshooting.
            m_out = -S * (1.0 - duty)
            m_in = 0.15 * S * (1.0 - duty)
            s2, s3 = sw * sw, sw * sw * sw
            dz = (2 * s3 - 3 * s2 + 1) * dz_back + (s3 - 2 * s2 + sw) * m_out + (-2 * s3 + 3 * s2) * dz_front + (s3 - s2) * m_in
            p = _mix(toe_off, -dorsi, smoother(sw))
            up = lift * (math.sin(math.pi * sw) ** (0.82 + 0.18 * sw))
            a_off, _, _ = h.foot_on_ground(side, dz_back, toe_off, pivot="ball")
            a_on, _, _ = h.foot_on_ground(side, dz_front, -dorsi, pivot="heel")
            base_off = add(h.ankle0[side], (0.0, 0.0, dz_back))
            base_on = add(h.ankle0[side], (0.0, 0.0, dz_front))
            c_off = lerp(sub(a_off, base_off), sub(a_on, base_on), smoother(sw))
            ankle = add(add(h.ankle0[side], (0.0, up, dz)), c_off)
            toe_rel = _mix(toe_off, 0.0, smooth(sw * 2.0))
            qf = q_axis(LEFT, p)
            qt = q_axis(LEFT, p - toe_rel)
            return ankle, qf, qt

        def raw(t: float) -> dict[str, Any]:
            f = t / T
            ph = 2.0 * math.pi * f
            y = -drop + bob * math.cos(4.0 * math.pi * (f - mid_f))
            x = sway * math.cos(2.0 * math.pi * (f - mid_f))
            # Positive yaw swings Right hip forward at Left toe-off / Right heel-strike (f=0.5).
            yaw = -yaw_a * math.cos(ph)
            roll = roll_a * math.cos(2.0 * math.pi * (f - mid_f))
            k: dict[str, Any] = {
                "pelvis": (x, y, pelvis_z_off),
                "pelvis_rot": (lean * pelvis_lean_share, yaw, roll),
                "spine": (lean * (1.0 - pelvis_lean_share) + self.slump * 0.25, -1.25 * yaw, -0.6 * roll),
                "neck": (-lean * 0.72 + 1.8 * (1.0 - e), 0.25 * yaw, -0.3 * roll),
                "feet": {side: foot(side, f - phase[side]) for side in h.sides},
            }
            if travel:
                k["root"] = (0.0, 0.0, v_fwd * t)
            return k

        reach_lim = 0.996 - 0.010 * heavy_t
        margin_m = (0.001 + 0.003 * heavy_t) * L
        drop_env = self._gait_pelvis_envelope(raw, T, reach_lim, margin_m)

        def base_at(t: float) -> dict[str, Any]:
            k = raw(t)
            px, py, pz = k["pelvis"]
            k["pelvis"] = (px, py - drop_env(t), pz)
            return k

        return T, S, v_fwd, base_at

    def gait(self, run: bool) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        h = self.h
        L, w, e, sp = self.L, self.w, self.e, self.d["speed"]
        travel = self.d["travel"]
        if not run:
            T, S, v_fwd, base_at = self.walk_core()
            self.clip_extras["speed_mps"] = round(v_fwd, 6)
            arm_a = (14.4 + 5.2 * e) * (1.0 - 0.22 * w)
            elbow0 = 11.0 + 5.0 * e + 3.0 * w
            arm_out_gait = min(9.5, 5.2 + 3.6 * w)

            def at_walk(t: float) -> dict[str, Any]:
                f = t / T
                k = base_at(t)
                arms = {}
                for side in h.sides:
                    opp = 0.5 if side == "Left" else 0.0
                    c = math.cos(2.0 * math.pi * (f - opp - 0.04))
                    # Center fwd against chest lean so front & back upper-arm peaks stay symmetric in world space.
                    fwd = 2.5 + arm_a * c
                    back_pronate = 10.0 * max(0.0, -c)
                    arms[side] = _arm(
                        fwd, arm_out_gait, max(5.0, elbow0 + 26.0 * max(0.0, c) - 6.0 * max(0.0, -c)),
                        curl=0.0, pronate=back_pronate,
                    )
                k["arms"] = arms
                return k

            return T, not travel, at_walk

        # Athletic run: flight phase with both feet off the ground, near-straight push-off,
        # high knee drive in front, 5-10 deg forward trunk lean, ~90 deg pumping elbows,
        # 2.8-3.5 m/s, scaled by leg length.
        w_rel = w - 0.5
        e_rel = e - 0.5
        T = 0.70 * math.sqrt(L / 0.9) * (1.0 + 0.14 * w_rel) * (1.0 - 0.12 * e_rel) / (sp ** 0.3)
        S = 2.54 * L * (sp ** 0.7) * (1.0 + 0.22 * e_rel) * (1.0 - 0.14 * w_rel)
        duty = min(0.41, max(0.33, 0.355 - 0.03 * e_rel + 0.05 * w_rel))
        leg_reach = 0.5 * (h.l1["Left"] + h.l2["Left"] + h.l1["Right"] + h.l2["Right"])
        S = min(S, 3.45 * leg_reach / max(0.32, duty))
        T = round(T, 6)
        v_fwd = S / T
        self.clip_extras["speed_mps"] = round(v_fwd, 6)

        shift = 0.14
        dz_front = (0.5 - shift) * duty * S
        dz_back = -(0.5 + shift) * duty * S
        # Impact absorption lowest at ~38% of stance; peak flight halfway between push-off and opposite landing.
        abs_f = 0.38 * duty
        heel_t = 0.02
        toe_t = duty - 0.16
        dorsi = 5.0
        toe_off = 48.0 + 8.0 * e
        lift = (0.28 + 0.06 * e) * L
        lean = 12.5 + 3.0 * e
        bob = (0.048 + 0.010 * e) * L
        drop = (0.028 + 0.022 * w) * L
        sway = (0.008 + 0.014 * w) * L
        roll_a = 1.8 + 2.0 * w
        yaw_a = 8.0 + 3.5 * e
        arm_a = (44.0 + 12.0 * e) * (1.0 - 0.16 * w)
        elbow0 = 90.0 + 4.0 * e
        arm_out_gait = max(9.5, self.arm_out * 0.85)
        phase = {"Left": 0.0, "Right": 0.5}

        def foot_run(side: str, f: float) -> tuple[V, Q, Q]:
            f = f % 1.0
            if f < duty:
                dz = dz_front - S * f
                if f < heel_t:
                    p = -dorsi * (1.0 - smooth(f / heel_t))
                    return h.foot_on_ground(side, dz, p, pivot="heel")
                if f < toe_t:
                    return h.foot_on_ground(side, dz, 0.0)
                p = toe_off * (smooth((f - toe_t) / (duty - toe_t)) ** 1.15)
                return h.foot_on_ground(side, dz, p, pivot="ball", toe_pitch=0.0)
            sw = (f - duty) / (1.0 - duty)
            # Compact swing arc: quick heel tuck behind, high knee drive in front, crisp pawback to landing.
            span = dz_front - dz_back
            m = max(-S * (1.0 - duty), -0.95 * span)
            s2, s3 = sw * sw, sw * sw * sw
            dz = (2 * s3 - 3 * s2 + 1) * dz_back + (s3 - 2 * s2 + sw) * m + (-2 * s3 + 3 * s2) * dz_front + (s3 - s2) * m
            # Biased high-lift curve: clears ground immediately into flight and drives knee high in front (sw ~0.55).
            up = lift * (math.sin(math.pi * (sw ** 0.85)) ** 0.72)
            p = _mix(toe_off, -dorsi, smoother(sw))
            a_off, _, _ = h.foot_on_ground(side, dz_back, toe_off, pivot="ball")
            a_on, _, _ = h.foot_on_ground(side, dz_front, -dorsi, pivot="heel")
            base_off = add(h.ankle0[side], (0.0, 0.0, dz_back))
            base_on = add(h.ankle0[side], (0.0, 0.0, dz_front))
            c_off = lerp(sub(a_off, base_off), sub(a_on, base_on), smoother(sw))
            ankle = add(add(h.ankle0[side], (0.0, up, dz)), c_off)
            toe_rel = _mix(toe_off, 0.0, smooth(sw * 2.5))
            qf = q_axis(LEFT, p)
            qt = q_axis(LEFT, p - toe_rel)
            return ankle, qf, qt

        def raw_run(t: float) -> dict[str, Any]:
            f = t / T
            ph = 2.0 * math.pi * f
            # Lowest at impact absorption (abs_f), rising through push-off to airborne flight peak (abs_f + 0.25).
            y = -drop - bob * math.cos(4.0 * math.pi * (f - abs_f))
            x = sway * math.cos(2.0 * math.pi * (f - abs_f))
            yaw = -yaw_a * math.cos(ph)
            roll = roll_a * math.cos(2.0 * math.pi * (f - abs_f))
            k: dict[str, Any] = {
                "pelvis": (x, y, 0.0),
                "pelvis_rot": (lean * 0.55, yaw, roll),
                "spine": (lean * 0.45 + self.slump * 0.2, -1.35 * yaw, -0.6 * roll),
                "neck": (-lean * 0.85 + 1.5 * (1.0 - e), 0.3 * yaw, -0.3 * roll),
                "feet": {side: foot_run(side, f - phase[side]) for side in h.sides},
            }
            arms = {}
            for side in h.sides:
                opp = 0.5 if side == "Left" else 0.0
                c = math.cos(2.0 * math.pi * (f - opp - 0.04))
                # Pump front-to-back from the shoulder: elbow drives past the trunk (hand past hip) on back swing,
                # hand reaches chin height on front swing.
                fwd = -6.0 + arm_a * c
                back_pronate = 12.0 * max(0.0, -c)
                arms[side] = _arm(
                    fwd, arm_out_gait, elbow0 + 14.0 * max(0.0, c) - 10.0 * max(0.0, -c),
                    curl=30.0, pronate=back_pronate,
                )
            k["arms"] = arms
            if travel:
                k["root"] = (0.0, 0.0, v_fwd * t)
            return k

        heavy_t = max(0.0, min(1.0, (w - 0.55) / 0.35))
        reach_lim = 0.992 - 0.008 * heavy_t
        margin_m = (0.002 + 0.003 * heavy_t) * L
        drop_env = self._gait_pelvis_envelope(raw_run, T, reach_lim, margin_m)

        def at_run(t: float) -> dict[str, Any]:
            k = raw_run(t)
            px, py, pz = k["pelvis"]
            k["pelvis"] = (px, py - drop_env(t), pz)
            return k

        return T, not travel, at_run

    def wave(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        T = 1.6 / self.d["speed"] ** 0.5
        b = self.base()
        m = self.main

        def at(t: float) -> dict[str, Any]:
            ph = 2.0 * math.pi * t / T
            k = dict(b)
            k["arms"] = dict(self.rest_arms())
            if info(self.h.g.sk).get("person"):
                # Hold the hand beside the head with room to spread the fingers.
                swing = math.sin(2 * ph)
                k["arms"][m] = _arm(28.0, 92.0 + 5.0*swing, 92.0 + 12.0*swing,
                                    flex=(0.0, 1.0, 0.3), wrist=10.0*swing, palm=FRONT)
            else:
                k["arms"][m] = _arm(25.0, 135.0 + 10.0 * math.sin(2 * ph), 70.0 + 18.0 * math.sin(2 * ph), flex=(0.0, 1.0, 0.3), wrist=8.0 * math.sin(2 * ph), palm=FRONT)
            k["spine"] = (b["spine"][0] - 2.0, 0.0, (-3.0 if m == "Right" else 3.0) + 1.0 * math.sin(ph))
            k["neck"] = (-4.0, (8.0 if m == "Left" else -8.0), (-4.0 if m == "Right" else 4.0) * (0.5 + 0.5 * math.sin(ph)))
            return k

        return T, True, at

    # -- one-shots ---------------------------------------------------------------------------

    def keyed(self, T: float, tracks: list[tuple[float, dict[str, Any]]]) -> Callable[[float], dict[str, Any]]:
        def at(t: float) -> dict[str, Any]:
            return _track([(f * T, k) for f, k in tracks], t)

        return at

    def _feet(self, dz: dict[str, float] | None = None, lift: dict[str, float] | None = None) -> dict[str, Any]:
        dz = dz or {}
        lift = lift or {}
        return {s: self.h.foot_on_ground(s, dz.get(s, 0.0), 0.0, lift=lift.get(s, 0.0)) for s in self.h.sides}

    def pose_key(self, pelvis: V = (0.0, 0.0, 0.0), pelvis_rot: V = (0.0, 0.0, 0.0), spine: V = (0.0, 0.0, 0.0),
                 neck: V = (0.0, 0.0, 0.0), arms: dict[str, Any] | None = None) -> dict[str, Any]:
        b = self.base()
        return {
            "pelvis": add(b["pelvis"], pelvis),
            "pelvis_rot": pelvis_rot,
            "spine": add(b["spine"], spine),
            "neck": add(b["neck"], neck),
            "arms": arms or self.rest_arms(),
        }

    def jump(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        L, e, w = self.L, self.e, self.w
        T = 1.5 / self.d["speed"] ** 0.5
        hgt = (0.22 + 0.25 * e) * L * (1.0 - 0.4 * w)
        rest = self.pose_key()
        crouch = self.pose_key((0.0, -0.3 * L, -0.03 * L), (8.0, 0.0, 0.0), (22.0, 0.0, 0.0), (-16.0, 0.0, 0.0),
                               {s: _arm(-35.0, self.arm_out, 25.0) for s in self.h.sides})
        push = self.pose_key((0.0, 0.0, 0.0), (0.0, 0.0, 0.0), (-2.0, 0.0, 0.0), (-4.0, 0.0, 0.0),
                             {s: _arm(150.0, self.arm_out + 10.0, 20.0) for s in self.h.sides})
        apex = self.pose_key((0.0, hgt, 0.0), (0.0, 0.0, 0.0), (6.0, 0.0, 0.0), (-2.0, 0.0, 0.0),
                             {s: _arm(120.0, self.arm_out + 25.0, 35.0) for s in self.h.sides})
        base_y = self.base()["pelvis"][1]
        land = self.pose_key((0.0, 0.0, 0.0),(0.0, 0.0, 0.0), (6.0, 0.0, 0.0), (0.0, 0.0, 0.0),
                             {s: _arm(50.0, self.arm_out + 20.0, 30.0) for s in self.h.sides})
        absorb = self.pose_key((0.0, -0.26 * L, -0.03 * L), (8.0, 0.0, 0.0), (20.0, 0.0, 0.0), (-12.0, 0.0, 0.0),
                               {s: _arm(35.0, self.arm_out + 12.0, 35.0) for s in self.h.sides})
        t_push, t_land = 0.36, 0.72
        track = [(0.0, rest), (0.22 * T, crouch), (t_push * T, push), (0.54 * T, apex), (t_land * T, land),
                 (0.84 * T, absorb), (T, rest)]
        h = self.h

        def at(t: float) -> dict[str, Any]:
            f = t / T
            k = _track(track, t)
            # Ballistic flight between push and land: pelvis on a parabola, feet tucked under it.
            if t_push < f < t_land:
                u = (f - t_push) / (t_land - t_push)
                y = hgt * 4.0 * u * (1.0 - u)
                tuck = 0.16 * L * math.sin(math.pi * u)
                px, _, pz = k["pelvis"]
                k["pelvis"] = (px, base_y + y, pz)
                k["feet"] = {s: h.foot_on_ground(s, 0.02 * L * math.sin(math.pi * u), 10.0 * math.sin(math.pi * u),
                                                 lift=y + tuck) for s in h.sides}
            else:
                k["feet"] = self._feet()
            return k

        return T, False, at

    def attack(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        L, e, w = self.L, self.e, self.w
        T = 1.15 / self.d["speed"] ** 0.6 * (1.0 + 0.15 * w)
        m, o = self.main, self.off
        turn = -1.0 if m == "Right" else 1.0  # yaw toward the weapon side
        rest = self.pose_key()
        hold = dict(curl=70.0)
        wind = self.pose_key((0.0, -0.06 * L, -0.03 * L), (0.0, 14.0 * turn, 0.0), (-6.0, 22.0 * turn, 0.0), (0.0, -14.0 * turn, 0.0),
                             {m: _arm(195.0, 35.0, 95.0, flex=(0.0, -0.2, -1.0), **hold), o: _arm(40.0, 30.0, 40.0)})
        strike = self.pose_key((0.0, -0.12 * L, 0.04 * L), (10.0, -10.0 * turn, 0.0), (18.0, -20.0 * turn, 0.0), (-10.0, 10.0 * turn, 0.0),
                               {m: _arm(60.0, 16.0, 10.0, **hold), o: _arm(-20.0, 30.0, 30.0)})
        follow = self.pose_key((0.0, -0.1 * L, 0.03 * L), (8.0, -14.0 * turn, 0.0), (22.0, -24.0 * turn, 0.0), (-10.0, 12.0 * turn, 0.0),
                               {m: _arm(28.0, 14.0, 22.0, **hold), o: _arm(-25.0, 28.0, 25.0)})
        rest_m = dict(rest)
        rest_m["arms"] = dict(rest["arms"])
        rest_m["arms"][m] = dict(rest["arms"][m], curl=70.0)
        tracks = [(0.0, rest_m), (0.36, wind), (0.5, strike), (0.62, follow), (1.0, rest_m)]
        at0 = self.keyed(T, tracks)

        def at(t: float) -> dict[str, Any]:
            k = at0(t)
            k["feet"] = self._feet()
            return k

        return T, False, at

    def hit(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        L = self.L
        T = 0.62 / self.d["speed"] ** 0.5
        rest = self.pose_key()
        snap = self.pose_key((0.0, -0.06 * L, -0.05 * L), (-6.0, 6.0, 0.0), (-16.0, 6.0, 4.0), (-18.0, 8.0, 0.0),
                             {s: _arm(22.0, self.arm_out + 22.0, 35.0) for s in self.h.sides})
        back = self.pose_key((0.0, -0.04 * L, -0.03 * L), (-2.0, 2.0, 0.0), (-6.0, 2.0, 2.0), (-6.0, 3.0, 0.0),
                             {s: _arm(12.0, self.arm_out + 10.0, 25.0) for s in self.h.sides})
        at0 = self.keyed(T, [(0.0, rest), (0.16, snap), (0.45, back), (1.0, rest)])

        def at(t: float) -> dict[str, Any]:
            k = at0(t)
            k["feet"] = self._feet()
            return k

        return T, False, at

    def die(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        """Stagger, knees give, fall back and lie on the back (ground-fitted at build time)."""
        L = self.L
        T = 2.6 / self.d["speed"] ** 0.5
        h = self.h
        hips_y = h.hips0[1]
        rest = self.pose_key()
        stagger = self.pose_key((0.0, -0.08 * L, -0.05 * L), (-6.0, 0.0, 0.0), (-12.0, 8.0, 0.0), (-18.0, 10.0, 0.0),
                                {s: _arm(25.0, self.arm_out + 25.0, 30.0) for s in h.sides})
        squat = self.pose_key((0.0, -0.5 * L, -0.2 * L), (2.0, 4.0, 0.0), (22.0, 6.0, 0.0), (-6.0, 12.0, 0.0),
                              {s: _arm(45.0, self.arm_out + 20.0, 35.0) for s in h.sides})
        seated = {"pelvis": (0.0, -hips_y + 0.1 * L, -0.42 * L), "pelvis_rot": (-25.0, 0.0, 0.0), "spine": (20.0, 0.0, 0.0),
                  "neck": (-6.0, 14.0, 0.0), "arms": {s: _arm(20.0, self.arm_out + 25.0, 30.0) for s in h.sides}}
        # Lying on the back: pelvis low (lifted onto the ground at build time).
        lying = {"pelvis": (0.0, -hips_y + 0.06 * L, -0.5 * L), "pelvis_rot": (-90.0, 0.0, 0.0), "spine": (4.0, 0.0, 0.0),
                 "neck": (8.0, 28.0, 0.0), "arms": {s: _arm(10.0, 70.0, 25.0) for s in h.sides}}
        settle = dict(lying, neck=(6.0, 34.0, 0.0), spine=(3.0, 0.0, 0.0))
        track = [(0.0, rest), (0.14 * T, stagger), (0.34 * T, squat), (0.5 * T, seated), (0.68 * T, lying),
                 (0.86 * T, lying), (T, settle)]
        # Where the feet end: the legs relaxed, a little down from the hips toward the ground.
        end_legs = {s: (-4.0, 8.0, 10.0, -25.0) for s in h.sides}
        sv = Solver(h.g)
        h.torso(sv, settle)
        for s in h.sides:
            h.leg_fk(sv, s, *end_legs[s])
        end = {s: (sv.P[f"{s}Foot"], sv.W[f"{s}Foot"], sv.W[f"{s}Toes"]) for s in h.sides}

        def at(t: float) -> dict[str, Any]:
            f = t / T
            k = _track(track, t)
            if f >= 0.92:
                k["legs"] = end_legs
                return k
            feet = {}
            for s in h.sides:
                if f <= 0.7:
                    feet[s] = h.foot_on_ground(s, 0.0, 0.0)
                    continue
                # Lift the feet, stretch the legs out, and lay them down relaxed.
                # The foot travels and turns first, then comes straight down (no slide on landing).
                u = smoother((f - 0.7) / 0.22)
                uh = smoother(min(1.0, (f - 0.7) / (0.22 * 0.65)))
                a1, qf1, qt1 = end[s]
                a0 = h.ankle0[s]
                arc = 0.08 * L * math.sin(math.pi * u)
                ankle = (a0[0] + (a1[0] - a0[0]) * uh, a0[1] + (a1[1] - a0[1]) * u + arc, a0[2] + (a1[2] - a0[2]) * uh)
                feet[s] = (ankle, q_slerp(QI, qf1, uh), q_slerp(QI, qt1, uh))
            k["feet"] = feet
            return k

        return T, False, at

    def sit(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        """Sit down on the ground, knees up, hands on the knees (ground-fitted at build time)."""
        L = self.L
        T = 1.8 / self.d["speed"] ** 0.5
        h = self.h
        rest = self.pose_key()
        squat = self.pose_key((0.0, -0.42 * L, -0.12 * L), (6.0, 0.0, 0.0), (26.0, 0.0, 0.0), (-16.0, 0.0, 0.0),
                              {s: _arm(70.0, self.arm_out, 30.0) for s in h.sides})
        hips_y = h.hips0[1]
        seat = {"pelvis": (0.0, -hips_y + 0.06 * L, -0.5 * L), "pelvis_rot": (-22.0, 0.0, 0.0), "spine": (24.0, 0.0, 0.0),
                "neck": (-6.0, 0.0, 0.0), "arms": {s: _arm(62.0, self.arm_out + 6.0, 38.0) for s in h.sides}}
        rest_seat = dict(seat, spine=(21.0, 0.0, 0.0), neck=(-4.0, 6.0, 0.0))

        def at(t: float) -> dict[str, Any]:
            k = _track([(0.0, rest), (0.4 * T, squat), (0.75 * T, seat), (T, rest_seat)], t)
            # The feet stay where they stand; the seat comes down behind them, knees up.
            k["feet"] = self._feet()
            return k

        return T, False, at


def _closest_on_seg(p: V, a: V, b: V) -> tuple[V, float]:
    ab = sub(b, a)
    l2 = dot(ab, ab)
    if l2 < 1e-12:
        return a, 0.0
    t = max(0.0, min(1.0, dot(sub(p, a), ab) / l2))
    return add(a, mul(ab, t)), t


def _bake_penis_spring(solvers: list[Solver], T: float, loop: bool, n_steps: int) -> None:
    """Bake damped spring-pendulum stride motion + anterior thigh-capsule collision avoidance
    onto the 3-bone adult male genital chain (`Penis1 -> Penis2 -> Penis3`) across all keyframes."""
    if not solvers:
        return
    g = solvers[0].g
    if not (g.has("Penis1") and g.has("Penis2") and g.has("Penis3")):
        return
    m = len(solvers)
    dt = T / max(1, n_steps)
    l1, l2, l3 = g.length("Penis1"), g.length("Penis2"), g.length("Penis3")
    l_tot = max(0.04, l1 + l2 + l3)
    hip_x = 0.5 * (abs(g.head["LeftUpperLeg"][0]) + abs(g.head["RightUpperLeg"][0]))
    r_penis = min(0.036, 0.015 + 0.085 * max(0.0, l_tot - 0.075))
    u_l_rest = norm(g.vec("LeftUpperLeg"))
    u_r_rest = norm(g.vec("RightUpperLeg"))

    roots: list[V] = []
    hips_w: list[Q] = []
    diff_fwd: list[float] = []
    max_fwd: list[float] = []
    thigh_segs: list[tuple[V, V, V, V]] = []
    for s in solvers:
        roots.append(s.head_if_placed("Penis1"))
        wh = s.W["Hips"]
        hips_w.append(wh)
        inv_h = q_conj(wh)
        ul = q_rot(inv_h, q_rot(s.W["LeftUpperLeg"], u_l_rest))
        ur = q_rot(inv_h, q_rot(s.W["RightUpperLeg"], u_r_rest))
        diff_fwd.append(ul[2] - ur[2])
        max_fwd.append(max(0.0, ul[2], ur[2]))
        thigh_segs.append((
            s.P["LeftUpperLeg"],
            s.tip("LeftUpperLeg"),
            s.P["RightUpperLeg"],
            s.tip("RightUpperLeg"),
        ))

    # Central-difference root acceleration in world space (clamped for stability).
    acc_w: list[V] = []
    inv_dt2 = 1.0 / max(1e-6, dt * dt)
    for i in range(m):
        if loop:
            ip = (i - 1) % m
            inext = (i + 1) % m
        else:
            ip = max(0, i - 1)
            inext = min(m - 1, i + 1)
        a = mul(sub(add(roots[inext], roots[ip]), mul(roots[i], 2.0)), inv_dt2)
        al = length(a)
        if al > 22.0:
            a = mul(a, 22.0 / al)
        acc_w.append(a)

    # Target equilibrium angles per frame from apparent gravity + alternating thigh stride nudge.
    tgt_fwd: list[float] = []
    tgt_lat: list[float] = []
    for i in range(m):
        ax, ay, az = acc_w[i]
        f_world = (-0.55 * ax, -9.81 - 0.55 * ay, -0.55 * az)
        f_loc = q_rot(q_conj(hips_w[i]), f_world)
        g_down = max(2.0, -f_loc[1])
        gf = math.degrees(math.atan2(f_loc[2], g_down))
        gl = math.degrees(math.atan2(f_loc[0], g_down))
        # Stride-coupled swing + bounce: balanced fore-aft (~6-11 deg) and lateral (~6-9 deg).
        tf = max(-11.0, min(20.0, 0.72 * gf + 16.0 * max_fwd[i]))
        tl = max(-10.0, min(10.0, 0.35 * gl - 7.5 * diff_fwd[i]))
        tgt_fwd.append(tf)
        tgt_lat.append(tl)

    # 3-segment damped spring-pendulum ODE (3 cycles for loops so t=0 & t=T match seamlessly).
    omega_base = math.sqrt(9.81 / max(0.06, l_tot)) * 1.15
    omegas = (omega_base * 1.05, omega_base * 0.85, omega_base * 0.72)
    zeta = 0.44
    gains = (1.0, 0.48, 0.32)
    whips = (0.0, 0.14, 0.12)
    substeps = 4
    h_dt = dt / substeps

    fwd_s = [tgt_fwd[0] * gains[j] for j in range(3)]
    lat_s = [tgt_lat[0] * gains[j] for j in range(3)]
    vf = [0.0, 0.0, 0.0]
    vl = [0.0, 0.0, 0.0]

    rec_fwd: list[list[float]] = [[0.0, 0.0, 0.0] for _ in range(m)]
    rec_lat: list[list[float]] = [[0.0, 0.0, 0.0] for _ in range(m)]
    cycles = 3 if loop else 1
    for cyc in range(cycles):
        for i in range(m):
            for _ in range(substeps):
                for j in range(3):
                    om = omegas[j]
                    tf_j = tgt_fwd[i] * gains[j] + (whips[j] * vf[j - 1] / om if j > 0 else 0.0)
                    tl_j = tgt_lat[i] * gains[j] + (whips[j] * vl[j - 1] / om if j > 0 else 0.0)
                    af = (om * om) * (tf_j - fwd_s[j]) - (2.0 * zeta * om) * vf[j]
                    al_v = (om * om) * (tl_j - lat_s[j]) - (2.0 * zeta * om) * vl[j]
                    vf[j] += af * h_dt
                    vl[j] += al_v * h_dt
                    fwd_s[j] = max(-14.0, min(22.0, fwd_s[j] + vf[j] * h_dt))
                    lat_s[j] = max(-16.0, min(16.0, lat_s[j] + vl[j] * h_dt))
            if cyc == cycles - 1:
                rec_fwd[i] = list(fwd_s)
                rec_lat[i] = list(lat_s)

    # Anterior thigh-capsule collision clearance: ensure 0 thigh crossings at every size (up to penis=5).
    def _place_chain(s: Solver, f_angs: Sequence[float], l_angs: Sequence[float], extra: float) -> float:
        splits = (0.62, 0.24, 0.14)
        for j, bname in enumerate(("Penis1", "Penis2", "Penis3")):
            q_loc = q_norm(q_mul(q_axis(FRONT, l_angs[j]), q_axis(LEFT, -(f_angs[j] + extra * splits[j]))))
            s.place(bname, q_loc)
        p1_t = s.tip("Penis1")
        p2_t = s.tip("Penis2")
        p3_t = s.tip("Penis3")
        samples = (
            p1_t,
            lerp(p1_t, p2_t, 0.5),
            p2_t,
            lerp(p2_t, p3_t, 0.35),
            lerp(p2_t, p3_t, 0.70),
            p3_t,
        )
        lh, lk, rh, rk = thigh_segs[idx]
        min_clr = 1e9
        for q in samples:
            for th_a, th_b in ((lh, lk), (rh, rk)):
                c_pt, t_th = _closest_on_seg(q, th_a, th_b)
                r_th = hip_x * (0.94 - 0.28 * t_th)
                clr = length(sub(q, c_pt)) - (r_th + r_penis + 0.008)
                if clr < min_clr:
                    min_clr = clr
        return min_clr

    extras = [0.0] * m
    for idx in range(m):
        s = solvers[idx]
        clr0 = _place_chain(s, rec_fwd[idx], rec_lat[idx], 0.0)
        if clr0 < 0.0:
            lo_e, hi_e = 0.0, 56.0
            if _place_chain(s, rec_fwd[idx], rec_lat[idx], hi_e) >= 0.0:
                for _ in range(10):
                    mid_e = 0.5 * (lo_e + hi_e)
                    if _place_chain(s, rec_fwd[idx], rec_lat[idx], mid_e) >= 0.0:
                        hi_e = mid_e
                    else:
                        lo_e = mid_e
            extras[idx] = hi_e

    # Smooth extra collision lift temporally while strictly preserving >= required clearance.
    for _ in range(2):
        prev_e = list(extras)
        for i in range(m):
            ip = (i - 1) % m if loop else max(0, i - 1)
            inext = (i + 1) % m if loop else min(m - 1, i + 1)
            sm_e = 0.25 * prev_e[ip] + 0.50 * prev_e[i] + 0.25 * prev_e[inext]
            extras[i] = max(extras[i], sm_e)

    for idx in range(m):
        _place_chain(solvers[idx], rec_fwd[idx], rec_lat[idx], extras[idx])


def _bake_breast_sway(solvers: list[Solver], T: float, loop: bool, n_steps: int) -> None:
    """Bake a small damped sway onto the breast bones (`LeftBreast`, `RightBreast` under
    `UpperChest`): each apex is a mass on a spring driven by its base's acceleration, so it lags
    the chest's bounce and turn with the stride. The hang itself is in the shape; this is only
    the moving part."""
    if not solvers:
        return
    g = solvers[0].g
    m = len(solvers)
    dt = T / max(1, n_steps)
    for name in ("LeftBreast", "RightBreast"):
        if not g.has(name):
            continue
        par = g.parent[name]
        if par is None:
            continue
        v = g.vec(name)
        ln = max(BREAST_SWAY_MIN_LEN_M, length(v))
        # Where the apex would be carried rigidly, and its acceleration seen from the chest.
        tips = [add(s.head_if_placed(name), q_rot(s.W[par], v)) for s in solvers]
        inv_dt2 = 1.0 / max(1e-6, dt * dt)
        acc: list[V] = []
        for i in range(m):
            ip = (i - 1) % m if loop else max(0, i - 1)
            inext = (i + 1) % m if loop else min(m - 1, i + 1)
            a = mul(sub(add(tips[inext], tips[ip]), mul(tips[i], 2.0)), inv_dt2)
            al = length(a)
            if al > BREAST_SWAY_MAX_ACC:
                a = mul(a, BREAST_SWAY_MAX_ACC / al)
            acc.append(q_rot(q_conj(solvers[i].W[par]), a))
        # Larger breasts are softer: 4.2 Hz at 7 cm from base to apex down to 2.8 Hz at 15.5 cm.
        f_n = 4.2 - 1.4 * max(0.0, min(1.0, (ln - 0.07) / 0.085))
        om = 2.0 * math.pi * f_n
        zeta = 0.38
        lim = ln * math.sin(math.radians(BREAST_SWAY_MAX_DEG))
        sub_n = 12
        h = dt / sub_n
        x = [0.0, 0.0]
        vel = [0.0, 0.0]
        rec = [(0.0, 0.0)] * m
        cycles = 3 if loop else 1
        for cyc in range(cycles):
            for i in range(m):
                drive = (-BREAST_SWAY_SIDE * acc[i][0], -acc[i][1])
                for _ in range(sub_n):
                    for c in range(2):
                        vel[c] += (BREAST_SWAY_GAIN * drive[c] - 2.0 * zeta * om * vel[c] - om * om * x[c]) * h
                        x[c] += vel[c] * h
                if cyc == cycles - 1:
                    # A soft stop: a hard jolt (a landing, a run) rounds off instead of clipping.
                    rec[i] = (lim * math.tanh(x[0] / lim), lim * math.tanh(x[1] / lim))
        for i, s in enumerate(solvers):
            dx, dy = rec[i]
            yaw = math.degrees(math.asin(max(-1.0, min(1.0, dx / ln))))
            pitch = -math.degrees(math.asin(max(-1.0, min(1.0, dy / ln))))
            s.place(name, q_norm(q_mul(q_axis(UP, yaw), q_axis(LEFT, pitch))))


def humanoid_clip(sk: Any, name: str, d: dict[str, Any]) -> tuple[float, bool, Callable[[float], Any]]:
    g = RigGeo(sk)
    h = Human(g)
    c = HumanClips(h, d)
    table = {
        "idle": c.idle, "walk": lambda: c.gait(False), "run": lambda: c.gait(True), "crouch": c.crouch,
        "wave": c.wave, "jump": c.jump, "attack": c.attack, "hit": c.hit, "die": c.die, "sit": c.sit,
    }
    T, loop, at = table[name]()
    return T, loop, lambda t: h.solve(at(t))


def _humanoid_clip_states(sk: Any, name: str, d: dict[str, Any]) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    g = RigGeo(sk)
    h = Human(g)
    c = HumanClips(h, d)
    if name in PEOPLE_EXTRA_CLIPS:
        from meshwright._people_clips import make_people_clip

        return make_people_clip(h, c, name, d)
    table = {
        "idle": c.idle, "walk": lambda: c.gait(False), "run": lambda: c.gait(True), "crouch": c.crouch,
        "wave": c.wave, "jump": c.jump, "attack": c.attack, "hit": c.hit, "die": c.die, "sit": c.sit,
    }
    T, loop, at = table[name]()
    return T, loop, lambda t: h.solve_state(at(t)), dict(c.clip_extras)


# ---------------------------------------------------------------------------------------------
# Making clips
# ---------------------------------------------------------------------------------------------


def _match_sit_boundary_secondary(solvers: list[Solver], sk: Any, name: str, d: dict[str, Any]) -> None:
    """Keep secondary-motion bones (`Penis1..3`, `LeftBreast`, `RightBreast`) matched across the
    sit_down -> sit_idle -> stand_up / sit_drink / sit_pour boundaries and at the end of `pushed` -> `idle`
    so clips chain cleanly within 0.1 deg per bone."""
    if name not in ("sit_down", "stand_up", "pushed", "sit_drink", "sit_pour") or not solvers:
        return
    g = solvers[0].g
    sec_bones = [b for b in ("Penis1", "Penis2", "Penis3", "LeftBreast", "RightBreast") if g.has(b)]
    if not sec_bones:
        return
    ref_name = "idle" if name == "pushed" else "sit_idle"
    if ref_name == "idle":
        ref_d = {k: d[k] for k in DIALS if k in d}
        ref_d["travel"] = False
    else:
        ref_d = {k: d[k] for k in (*DIALS, "seat_height", "seat_depth") if k in d}
    T_id, loop_id, at_id, _ = _humanoid_clip_states(sk, ref_name, ref_d)
    T_id = round(T_id, 6)
    n_id = max(2, int(round(T_id * KEYS_PER_SECOND)), 24)
    times_id = [round(T_id * i / n_id, 6) for i in range(n_id)]
    solvers_id = [at_id(t) for t in times_id]
    _bake_penis_spring(solvers_id, T_id, loop_id, n_id)
    _bake_breast_sway(solvers_id, T_id, loop_id, n_id)
    target = {b: solvers_id[0].L[b] for b in sec_bones if b in solvers_id[0].L}
    if not target:
        return
    blend_n = min(5, len(solvers))
    if name in ("sit_down", "pushed", "sit_drink", "sit_pour"):
        for k in range(blend_n):
            idx = len(solvers) - blend_n + k
            u = smoother((k + 1) / blend_n)
            for b, qt in target.items():
                if b in solvers[idx].L:
                    solvers[idx].place(b, q_slerp(solvers[idx].L[b], qt, u))
    if name in ("stand_up", "sit_drink", "sit_pour"):
        for k in range(blend_n):
            u = smoother(1.0 - k / max(1, blend_n - 1)) if blend_n > 1 else 1.0
            for b, qt in target.items():
                if b in solvers[k].L:
                    solvers[k].place(b, q_slerp(solvers[k].L[b], qt, u))


def make_clip(sk: Any, name: str, **dials: Any) -> Any:
    """One ready-made clip fitted to the rig `sk` (see the module docstring for the dials)."""
    kind = kind_of(sk)
    if kind is None:
        raise ValueError(
            "clip: this skeleton's bones do not carry the standard names; make it with mw.rig.humanoid(...) "
            "or mw.rig.quadruped(...), or name its bones as they do"
        )
    names = (HUMANOID_CLIPS + PEOPLE_EXTRA_CLIPS) if kind == "humanoid" else QUADRUPED_CLIPS
    if name not in names:
        raise ValueError(f"clip: unknown {kind} clip {name!r}; choose one of {', '.join(names)}")
    d = _dials(kind, name, dict(dials))
    extras: dict[str, Any] = {}
    if kind == "humanoid":
        T, loop, at_state, extras = _humanoid_clip_states(sk, name, d)
        T = round(T, 6)
        n = max(2, int(round(T * KEYS_PER_SECOND)), 24 if loop else 0)
        last = n if not loop else n - 1
        times = [round(T * i / n, 6) for i in range(last + 1)]
        solvers = [at_state(t) for t in times]
        _bake_penis_spring(solvers, T, loop, n)
        _bake_breast_sway(solvers, T, loop, n)
        _match_sit_boundary_secondary(solvers, sk, name, d)
        grip_sides = extras.pop("_grip_sides", None)
        if grip_sides:
            from meshwright._people_clips import collect_grips

            extras["grips"] = collect_grips(Human(RigGeo(sk)), solvers, loop, grip_sides)
        finalize = extras.pop("_finalize", None)
        if finalize is not None:
            extras.update(finalize(times, solvers))
        keys = {t: s.pose() for t, s in zip(times, solvers)}
    else:
        from meshwright._rig_quad import quadruped_clip

        T, loop, at = quadruped_clip(sk, name, d)
        T = round(T, 6)
        # 24 keys a second, and at least 24 keys a cycle for quick loops (a gallop's paws move fast).
        n = max(2, int(round(T * KEYS_PER_SECOND)), 24 if loop else 0)
        keys = {}
        last = n if not loop else n - 1
        for i in range(last + 1):
            t = round(T * i / n, 6)
            keys[t] = at(t)
    clip_name = name if not d["travel"] else f"{name}_travel"
    made = _poses.clip(clip_name, T, keys, loop=loop)
    if extras:
        made = _core._clip_with_extras(made, json.dumps(extras))
    if name in GROUND_FIT or (name in ("walk", "carry_walk", "carry_one_walk", "push_walk") and info(sk).get("person")):
        made = _core._clip_ground_fit(made)
    return made


def make_clips(sk: Any, names: Sequence[str] | None = None, **dials: Any) -> list[Any]:
    kind = kind_of(sk)
    if names is None:
        names = HUMANOID_CLIPS if kind == "humanoid" else QUADRUPED_CLIPS
    if isinstance(names, str):
        names = [names]
    return [make_clip(sk, n, **dials) for n in names]
