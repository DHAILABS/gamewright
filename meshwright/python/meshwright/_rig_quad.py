"""Slice 33: ready-made clips for the four-legged standard rig (`mw.rig.quadruped`).

Each leg has three segments. The lowest (the hind foot from the hock, the front foot from the
carpus) takes an angle from the gait's phase (it folds back as the paw swings); the two above it are
solved by two-bone IK with the stifle toward the front and the elbow toward the back. Paws that
carry weight are placed exactly on the ground. Gaits: walk (lateral sequence), trot (diagonal
pairs), run (rotary gallop, with the spine flexing and a flight phase).
"""

from __future__ import annotations

import math
from typing import Any, Callable

from meshwright._rig_clips import MIN_SWING_LIFT_M, RigGeo, Solver, _blend, _hinge_chain, _rest_axis, _track  # noqa: F401
from meshwright._rig_math import (
    FRONT,
    LEFT,
    QI,
    UP,
    V,
    Q,
    add,
    cross,
    euler,
    length,
    lerp,
    mul,
    norm,
    q_axis,
    q_conj,
    q_frames,
    q_mul,
    q_rot,
    q_slerp,
    smooth,
    smoother,
    sub,
    two_bone,
)

LEGS = ("LH", "RH", "LF", "RF")
HOCK_LEAST = 15.0  # degrees the hock stays bent at least
CARPUS_LEAST = -2.0  # the carpus may open just past straight
LOW_MOST = 160.0  # and neither folds flat back on itself


class Quad:
    def __init__(self, g: RigGeo) -> None:
        self.g = g
        self.side = {"LH": "Left", "RH": "Right", "LF": "Left", "RF": "Right"}
        self.hind = {"LH": True, "RH": True, "LF": False, "RF": False}
        self.names: dict[str, tuple[str, str, str, str]] = {}
        for leg in LEGS:
            s = self.side[leg]
            if self.hind[leg]:
                self.names[leg] = (f"{s}Thigh", f"{s}Shin", f"{s}HindFoot", f"{s}HindToes")
            else:
                self.names[leg] = (f"{s}UpperArm", f"{s}Forearm", f"{s}FrontFoot", f"{s}FrontToes")
        self.paw0 = {leg: g.head[self.names[leg][3]] for leg in LEGS}
        self.low0 = {leg: g.head[self.names[leg][2]] for leg in LEGS}  # hock / carpus
        self.l1 = {leg: g.length(self.names[leg][0]) for leg in LEGS}
        self.l2 = {leg: g.length(self.names[leg][1]) for leg in LEGS}
        self.knee_axis = {leg: _rest_axis(g, self.names[leg][0], self.names[leg][1]) for leg in LEGS}
        self.low_axis = {leg: _rest_axis(g, self.names[leg][1], self.names[leg][2], fallback=mul(self.knee_axis[leg], -1.0)) for leg in LEGS}
        self.hips0 = g.head["Hips"]
        self.withers = g.tail["Chest"]
        self.h = self.withers[1]
        self.body = length(sub(self.withers, self.hips0))
        self.spine = [n for n in ("Spine1", "Spine2", "Chest") if g.has(n)]
        self.neck = [n for n in ("Neck1", "Neck2", "Head") if g.has(n)]
        self.tail = [n for n in g.order if n.startswith("Tail")]

    def body_pose(self, s: Solver, k: dict[str, Any]) -> None:
        g = self.g
        if g.has("Root"):
            s.place("Root", QI, k.get("root", (0.0, 0.0, 0.0)))
        s.place("Hips", euler(*k.get("pelvis_rot", (0.0, 0.0, 0.0))), k.get("pelvis", (0.0, 0.0, 0.0)))
        sp = k.get("spine", (0.0, 0.0, 0.0))
        for n in self.spine:
            f = 1.0 / len(self.spine)
            s.place(n, euler(sp[0] * f, sp[1] * f, sp[2] * f))
        nk = k.get("neck", (0.0, 0.0, 0.0))
        w = {"Neck1": 0.35, "Neck2": 0.35, "Head": 0.3}
        for n in self.neck:
            s.place(n, euler(nk[0] * w[n], nk[1] * w[n], nk[2] * w[n]))
        if g.has("Jaw"):
            s.place("Jaw", q_axis(LEFT, k.get("jaw", 0.0)))
        tl = k.get("tail", (0.0, 0.0))
        for i, n in enumerate(self.tail):
            f = (i + 1) / len(self.tail)
            s.place(n, euler(tl[0] * 0.25, tl[1] * 0.25 * (0.6 + f), 0.0))
        for side in ("Left", "Right"):
            blade = f"{side}ShoulderBlade"
            if g.has(blade):
                s.place(blade, q_axis(LEFT, k.get("blade", {}).get(side, 0.0)))

    def leg(self, s: Solver, leg: str, paw: V, low_angle: float, toe: float = 0.0, yaw: float = 0.0) -> None:
        """Paw at `paw`; the lowest joint (hock or carpus) folded `low_angle` degrees more than at
        rest (negative opens it); toes curled `toe` degrees."""
        upper, lower, low, toes = self.names[leg]
        top = s.head_if_placed(upper)
        knee, end, _ = self.leg_points(s, leg, paw, low_angle)
        _hinge_chain(s, upper, lower, top, knee, end, self.knee_axis[leg])
        d3 = sub(paw, end)
        # Keep the lowest joint's hinge axis where the middle bone carries it (no twist when it
        # bends past straight).
        a = q_rot(s.W[lower], self.low_axis[leg])
        dn = norm(d3)
        a = norm(sub(a, mul(dn, sum(a[i] * dn[i] for i in range(3)))), fallback=self.low_axis[leg])
        s.set_world(low, q_frames(self.low_axis[leg], self.g.vec(low), a, d3))
        # Toes flat on the ground (toe = 0) or following the foot's line (toe = 1, mid-swing).
        flat = q_mul(q_conj(s.W[low]), euler(0.0, yaw, 0.0))
        s.place(toes, q_slerp(flat, QI, max(0.0, min(1.0, toe))))

    def leg_points(self, s: Solver, leg: str, paw: V, low_angle: float) -> tuple[V, V, V]:
        """Knee (stifle or elbow), solved hock or carpus, and its target, for a paw at `paw`.

        The lowest joint never opens past its limit (straight for the carpus, a little bent for
        the hock) nor folds flat: it is turned until it does neither."""
        upper, lower = self.names[leg][0], self.names[leg][1]
        top = s.head_if_placed(upper)
        if self.hind[leg]:
            pole = q_rot(s.W["Hips"], FRONT)
        else:
            pole = q_rot(s.W[self.g.parent[upper]], (0.0, 0.0, -1.0))
        least = HOCK_LEAST if self.hind[leg] else CARPUS_LEAST
        for _ in range(12):
            joint = self.low_joint(leg, paw, low_angle)
            knee, end, _ = two_bone(top, joint, self.l1[leg], self.l2[leg], pole)
            d1, d2 = sub(knee, top), sub(end, knee)
            a = cross(d1, d2)
            a = norm(a) if length(a) > 1e-9 * (length(d1) * length(d2) + 1e-12) else self.knee_axis[leg]
            lower_w = q_frames(self.knee_axis[leg], self.g.vec(lower), a, d2)
            b = _bend(d2, sub(paw, end), q_rot(lower_w, self.low_axis[leg]))
            if b < -90.0:
                b += 360.0  # folded past 180, not opened
            if b < least - 0.5:
                low_angle += min(least - b, 30.0)
            elif b > LOW_MOST + 0.5:
                low_angle -= min(b - LOW_MOST, 30.0)
            else:
                break
        return knee, end, joint

    def low_joint(self, leg: str, paw: V, fold: float) -> V:
        """Where the hock or carpus goes for a paw at `paw` with that joint folded `fold` degrees
        (the hock folds as the metatarsal turns back, the carpus as the paw turns back)."""
        raw = -fold if self.hind[leg] else fold
        return add(paw, q_rot(q_axis(LEFT, raw), sub(self.low0[leg], self.paw0[leg])))

    def place_body(self, k: dict[str, Any], hip_y: float, hip_z: float, shoulder_y: float, front_paw_dz: float = 0.0, front_fold: float = 0.0) -> dict[str, Any]:
        """Pitch and move the pelvis so the hip joints are at (hip_y, hip_z) and the shoulders at
        `shoulder_y`, or as high as front legs planted `front_paw_dz` ahead can reach."""
        k = dict(k)
        rest_pitch = k.get("pelvis_rot", (0.0, 0.0, 0.0))

        def at_pitch(p: float) -> tuple[V, float, float]:
            k["pelvis_rot"] = (p, rest_pitch[1], rest_pitch[2])
            k["pelvis"] = (0.0, 0.0, 0.0)
            s = Solver(self.g)
            self.body_pose(s, k)
            h = s.head_if_placed(self.names["LH"][0])
            off = (0.0, hip_y - h[1], hip_z - h[2])
            sh = add(s.head_if_placed(self.names["LF"][0]), off)
            paw = add(self.paw0["LF"], (0.0, 0.0, front_paw_dz))
            j = self.low_joint("LF", paw, front_fold)
            reach = 0.97 * (self.l1["LF"] + self.l2["LF"])
            dz = sh[2] - j[2]
            top = j[1] + math.sqrt(max(reach * reach - dz * dz, 0.0))
            return off, sh[1], top

        lo, hi = -85.0, 30.0  # nose up .. nose down
        for _ in range(40):
            mid = 0.5 * (lo + hi)
            _, sy, top = at_pitch(mid)
            if sy > min(shoulder_y, top):
                lo = mid
            else:
                hi = mid
        off, _, _ = at_pitch(0.5 * (lo + hi))
        k["pelvis"] = off
        return k

    def solve(self, k: dict[str, Any]) -> Any:
        if "blend" in k:
            ka, kb, u = k["blend"]
            sa, sb = self.solved(ka), self.solved(kb)
            s = Solver(self.g)
            for n in self.g.order:
                ma, mb = sa.M.get(n, (0.0, 0.0, 0.0)), sb.M.get(n, (0.0, 0.0, 0.0))
                s.place(n, q_slerp(sa.L[n], sb.L[n], u), lerp(ma, mb, u))
            return s.pose()
        return self.solved(k).pose()

    def solved(self, k: dict[str, Any]) -> Solver:
        s = Solver(self.g)
        self.body_pose(s, k)
        legs = k.get("legs", {})
        free = k.get("free", {})
        for leg in LEGS:
            if leg in free:
                self.leg_free(s, leg, *free[leg])
                continue
            paw, ang, toe = legs.get(leg, (self.paw0[leg], 0.0, 0.0))
            self.leg(s, leg, paw, ang, toe)
        s.fill()
        return s

    def leg_free(self, s: Solver, leg: str, swing: float, bend: float, low: float, roll: float = 0.0) -> None:
        """A leg posed freely from its rest shape: swung `swing` degrees forward (and `roll` degrees
        about the body's long axis, as the body rolls), the middle joint folded `bend` degrees more,
        the lowest `low` more (each about its own hinge)."""
        upper, lower, lw, toes = self.names[leg]
        s.place(upper, q_mul(q_axis(FRONT, roll), q_axis(LEFT, -swing)))
        s.place(lower, q_axis(self.knee_axis[leg], bend))
        s.place(lw, q_axis(self.low_axis[leg], low))
        s.place(toes, QI)

    def reach_need(self, k: dict[str, Any]) -> float:
        """How far the pelvis must come down so every planted leg reaches (0 if all reach)."""
        s = Solver(self.g)
        self.body_pose(s, k)
        need = 0.0
        for leg in LEGS:
            if leg in k.get("free", {}):
                continue
            paw, ang, _ = k.get("legs", {}).get(leg, (self.paw0[leg], 0.0, 0.0))
            if paw[1] > self.paw0[leg][1] + 0.01 * self.h:
                continue  # a lifted paw may fall short; only weight-bearing legs must reach
            upper = self.names[leg][0]
            top = s.head_if_placed(upper)
            joint = self.leg_points(s, leg, paw, ang)[2]
            r = (self.l1[leg] + self.l2[leg]) * 0.985
            dx, dz = top[0] - joint[0], top[2] - joint[2]
            h2 = r * r - dx * dx - dz * dz
            if h2 <= 0:
                need = max(need, top[1] - joint[1])
                continue
            need = max(need, (top[1] - joint[1]) - math.sqrt(h2))
        return need


class QuadClips:
    def __init__(self, q: Quad, d: dict[str, Any]) -> None:
        self.q = q
        self.d = d
        self.w, self.e = d["weight"], d["energy"]
        self.H = q.h

    def planted(self) -> dict[str, Any]:
        return {leg: (self.q.paw0[leg], 0.0, 0.0) for leg in LEGS}

    def base(self) -> dict[str, Any]:
        e = self.e
        return {"pelvis": (0.0, -0.01 * self.H * (0.5 + self.w), 0.0), "spine": (0.0, 0.0, 0.0),
                "neck": (6.0 * (1.0 - e) - 4.0, 0.0, 0.0), "tail": (8.0 + 10.0 * (1.0 - e), 0.0), "legs": self.planted()}

    def gait(self, kind: str) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        q, H, w, e, sp = self.q, self.H, self.w, self.e, self.d["speed"]
        root = math.sqrt(H / 0.8)
        if kind == "walk":
            T = 1.05 * root * (1.0 + 0.2 * w) * (1.0 + 0.2 * (0.5 - e)) / sp ** 0.4
            S = 0.7 * H * sp ** 0.6 * (0.85 + 0.3 * e)
            duty = 0.66
            phase = {"LH": 0.0, "LF": 0.25, "RH": 0.5, "RF": 0.75}
            lift = max((0.08 + 0.04 * e) * H, MIN_SWING_LIFT_M)  # slice 39c, round 2: short legs clear the checks
            bob, flex = 0.008 * H, 0.0
            fold_h, fold_f = 40.0, 70.0
        elif kind == "trot":
            T = 0.6 * root * (1.0 + 0.15 * w) / sp ** 0.35
            S = 1.15 * H * sp ** 0.65 * (0.85 + 0.3 * e)
            duty = 0.46 + 0.05 * w
            phase = {"LH": 0.0, "RF": 0.0, "RH": 0.5, "LF": 0.5}
            lift = (0.12 + 0.05 * e) * H
            bob, flex = 0.018 * H, 0.0
            fold_h, fold_f = 55.0, 95.0
        else:
            T = 0.46 * root * (1.0 + 0.15 * w) / sp ** 0.3
            S = 2.2 * H * sp ** 0.7 * (0.85 + 0.3 * e)
            duty = 0.3 + 0.05 * w
            phase = {"LH": 0.0, "RH": 0.1, "LF": 0.5, "RF": 0.6}
            lift = (0.16 + 0.05 * e) * H
            bob, flex = 0.04 * H, 9.0 + 4.0 * e
            fold_h, fold_f = 70.0, 110.0
        half = 0.5 * duty * S

        def paw(leg: str, f: float) -> tuple[V, float, float]:
            f = f % 1.0
            p0 = q.paw0[leg]
            fold = fold_h if q.hind[leg] else fold_f
            if f < duty:
                dz = half - S * f
                return (p0[0], p0[1], p0[2] + dz), 0.0, 0.0
            sw = (f - duty) / (1.0 - duty)
            # Leave and meet the ground at its speed, but not so fast that the paw swings far back.
            m = -min(S * (1.0 - duty), 0.6 * duty * S)
            s2, s3 = sw * sw, sw * sw * sw
            dz = (2 * s3 - 3 * s2 + 1) * -half + (s3 - 2 * s2 + sw) * m + (-2 * s3 + 3 * s2) * half + (s3 - s2) * m
            # Quick gaits snatch the paw up (their touch-down speed cannot match the ground's).
            up = lift * math.sin(math.pi * sw) ** (1.0 if kind == "walk" else 0.6)
            ang = fold * math.sin(math.pi * sw) ** 1.5
            return (p0[0], p0[1] + up, p0[2] + dz), ang, math.sin(math.pi * sw) ** 2

        def raw(t: float) -> dict[str, Any]:
            f = t / T
            ph = 2.0 * math.pi * f
            k = self.base()
            k["legs"] = {leg: paw(leg, f - phase[leg]) for leg in LEGS}
            if kind == "run":
                # Gathered (flexed) after the hind feet land, stretched after the front feet push off.
                fl = flex * math.cos(ph - 0.6)
                k["spine"] = (-fl, 0.0, 0.0)
                k["pelvis_rot"] = (fl * 0.6, 0.0, 0.0)
                k["pelvis"] = (0.0, k["pelvis"][1] + bob * math.cos(ph - 0.3), 0.0)
                k["neck"] = (k["neck"][0] + fl * 0.8 + 6.0, 0.0, 0.0)
                k["tail"] = (-10.0 + 6.0 * math.sin(ph), 0.0)
            else:
                roll = (1.5 + 2.0 * w) * math.sin(ph)
                k["pelvis"] = (0.0, k["pelvis"][1] + bob * math.cos(2.0 * ph), 0.0)
                k["pelvis_rot"] = (0.0, 2.0 * math.sin(ph), roll)
                k["spine"] = (0.0, -3.0 * math.sin(ph), -roll * 0.8)
                k["neck"] = (k["neck"][0] + 2.0 * math.cos(2.0 * ph), 2.0 * math.sin(ph), 0.0)
                k["tail"] = (k["tail"][0], 10.0 * math.sin(ph))
            k["blade"] = {
                "Left": 8.0 * math.cos(2.0 * math.pi * (f - phase["LF"])) * (1.5 if kind == "run" else 1.0),
                "Right": 8.0 * math.cos(2.0 * math.pi * (f - phase["RF"])) * (1.5 if kind == "run" else 1.0),
            }
            if self.d["travel"]:
                k["root"] = (0.0, 0.0, S / T * t)
            return k

        n = 48

        def lowered(t: float, by: float) -> dict[str, Any]:
            k = raw(t)
            px, py, pz = k["pelvis"]
            k["pelvis"] = (px, py - by, pz)
            return k

        # The hock and carpus limits depend on the height, so settle the drop in a few passes.
        need = 0.0
        for _ in range(3):
            more = max(q.reach_need(lowered(T * i / n, need)) for i in range(n))
            if more <= 1e-4:
                break
            need += more + 0.002 * H

        def at(t: float) -> dict[str, Any]:
            return lowered(t, need)

        return T, not self.d["travel"], at

    def idle(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        T = 3.6 / math.sqrt(self.d["speed"])
        b = self.base()

        def at(t: float) -> dict[str, Any]:
            ph = 2.0 * math.pi * t / T
            k = dict(b)
            k["spine"] = (1.0 * math.sin(2 * ph), 0.0, 0.0)
            k["pelvis"] = (0.003 * self.H * math.sin(ph), b["pelvis"][1] + 0.003 * self.H * math.sin(2 * ph), 0.0)
            k["neck"] = (b["neck"][0] + 3.0 * math.sin(2 * ph + 1.0), 12.0 * (0.4 + self.e) * math.sin(ph), 2.0 * math.sin(ph))
            k["tail"] = (b["tail"][0], 14.0 * math.sin(ph))
            k["jaw"] = 3.0 * max(0.0, math.sin(2 * ph))
            return k

        return T, True, at

    def _keyed(self, T: float, track: list[tuple[float, dict[str, Any]]], post: Callable[[float, dict[str, Any]], None] | None = None) -> Callable[[float], dict[str, Any]]:
        tr = [(f * T, k) for f, k in track]

        def at(t: float) -> dict[str, Any]:
            k = _track(tr, t)
            if post:
                post(t / T, k)
            return k

        return at

    def pose_key(self, **kw: Any) -> dict[str, Any]:
        k = self.base()
        for key, val in kw.items():
            if key in ("pelvis", "spine", "neck") and isinstance(val, tuple):
                k[key] = add(k[key], val)
            else:
                k[key] = val
        return k

    def sit(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        q, H = self.q, self.H
        T = 1.6 / self.d["speed"] ** 0.5
        rest = self.pose_key()
        # Haunches down over the hocks (ground-fitted at build time), front legs nearly straight.
        hock = q.low_joint("LH", q.paw0["LH"], 75.0)
        shoulder = q.g.head[q.names["LF"][0]][1]
        sit = self.pose_key(spine=(6.0, 0.0, 0.0), neck=(30.0, 0.0, 0.0), tail=(-30.0, 25.0))
        sit["legs"] = dict(self.planted())
        for leg in ("LH", "RH"):
            sit["legs"][leg] = (q.paw0[leg], 75.0, 0.0)
        settle = dict(sit, neck=add(sit["neck"], (-3.0, 10.0, 0.0)))
        hip0 = add(q.g.head[q.names["LH"][0]], rest["pelvis"])
        hip1 = (0.0, 0.22 * H, hock[2] + 0.03 * H)
        track = [(0.0, rest), (0.65 * T, sit), (T, settle)]

        def at(t: float) -> dict[str, Any]:
            # Every key places the body afresh: the hips travel down and back over the hocks
            # while the shoulders stay up on straight front legs.
            u = smoother(min(1.0, t / (0.65 * T)))
            k = _track(track, t)
            hip = lerp(hip0, hip1, u)
            return q.place_body(k, hip[1], hip[2], shoulder * (1.0 - 0.03 * u))

        return T, False, at

    def lie(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        """Down onto the belly: haunches first, then the front walks forward and down (paws lifted as
        they move), forearms flat (ground-fitted at build time)."""
        q, H = self.q, self.H
        T = 2.4 / self.d["speed"] ** 0.5
        rest = self.pose_key()
        hip_y = q.hips0[1]
        crouch = self.pose_key(pelvis=(0.0, -hip_y * 0.55, -0.05 * H), pelvis_rot=(-6.0, 0.0, 0.0), neck=(8.0, 0.0, 0.0))
        crouch["legs"] = {leg: (q.paw0[leg], 40.0 if q.hind[leg] else 0.0, 0.0) for leg in LEGS}
        front_fwd = 0.3 * H
        hock = q.low_joint("LH", q.paw0["LH"], 60.0)
        down = self.pose_key(spine=(4.0, 0.0, 0.0), neck=(-6.0, 0.0, 0.0), tail=(-25.0, 30.0))
        down = q.place_body(down, 0.25 * H, hock[2], 0.32 * H, front_fwd, -80.0)
        down["legs"] = {}
        for leg in LEGS:
            p0 = q.paw0[leg]
            if q.hind[leg]:
                down["legs"][leg] = (p0, 60.0, 0.0)
            else:
                down["legs"][leg] = ((p0[0], p0[1], p0[2] + front_fwd), -80.0, 0.0)
        settle = dict(down, neck=add(down["neck"], (-6.0, 14.0, 0.0)))

        def post(f: float, k: dict[str, Any]) -> None:
            # The front paws move forward only while lifted.
            if 0.35 < f < 0.7:
                u = (f - 0.35) / 0.35
                for leg in ("LF", "RF"):
                    p, a, t = k["legs"][leg]
                    k["legs"][leg] = ((p[0], p[1] + 0.06 * H * math.sin(math.pi * u), q.paw0[leg][2] + front_fwd * smoother(u)), a, t)
            elif f >= 0.7:
                for leg in ("LF", "RF"):
                    p, a, t = k["legs"][leg]
                    k["legs"][leg] = ((p[0], p[1], q.paw0[leg][2] + front_fwd), a, t)
            else:
                for leg in ("LF", "RF"):
                    p, a, t = k["legs"][leg]
                    k["legs"][leg] = ((p[0], p[1], q.paw0[leg][2]), a, t)

        return T, False, self._keyed(T, [(0.0, rest), (0.35, crouch), (0.7, down), (1.0, settle)], post)

    def attack(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        q, H = self.q, self.H
        T = 1.2 / self.d["speed"] ** 0.6 * (1.0 + 0.15 * self.w)
        rest = self.pose_key()
        lunge = 0.28 * H * (0.8 + 0.4 * self.e)
        gather = self.pose_key(pelvis=(0.0, -0.12 * H, -0.08 * H), pelvis_rot=(4.0, 0.0, 0.0), spine=(-6.0, 0.0, 0.0),
                               neck=(18.0, 0.0, 0.0), tail=(-6.0, 0.0), jaw=6.0)
        strike = self.pose_key(pelvis=(0.0, -0.04 * H, lunge), pelvis_rot=(6.0, 0.0, 0.0), spine=(4.0, 0.0, 0.0),
                               neck=(-14.0, 0.0, 0.0), tail=(-14.0, 0.0), jaw=30.0)
        bite = dict(strike, jaw=2.0, neck=add(strike["neck"], (10.0, 6.0, 0.0)))
        for k in (strike, bite):
            k["legs"] = {leg: ((q.paw0[leg][0], q.paw0[leg][1], q.paw0[leg][2] + (lunge if not q.hind[leg] else 0.0)), 0.0, 0.0) for leg in LEGS}

        def post(f: float, k: dict[str, Any]) -> None:
            # Front paws step out and back only while lifted.
            for leg in ("LF", "RF"):
                p0 = q.paw0[leg]
                if 0.28 < f < 0.46:
                    u = (f - 0.28) / 0.18
                    k["legs"][leg] = ((p0[0], p0[1] + 0.07 * H * math.sin(math.pi * u), p0[2] + lunge * smoother(u)), 30.0 * math.sin(math.pi * u), 0.0)
                elif 0.72 < f < 0.92:
                    u = (f - 0.72) / 0.2
                    k["legs"][leg] = ((p0[0], p0[1] + 0.06 * H * math.sin(math.pi * u), p0[2] + lunge * (1.0 - smoother(u))), 30.0 * math.sin(math.pi * u), 0.0)
                elif 0.46 <= f <= 0.72:
                    k["legs"][leg] = ((p0[0], p0[1], p0[2] + lunge), 0.0, 0.0)
                else:
                    k["legs"][leg] = (p0, 0.0, 0.0)
            for leg in ("LH", "RH"):
                k["legs"][leg] = (q.paw0[leg], k["legs"][leg][1], 0.0)

        return T, False, self._keyed(T, [(0.0, rest), (0.28, gather), (0.46, strike), (0.58, bite), (0.72, bite), (1.0, rest)], post)

    def hit(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        H = self.H
        T = 0.65 / self.d["speed"] ** 0.5
        rest = self.pose_key()
        snap = self.pose_key(pelvis=(0.03 * H, -0.05 * H, -0.04 * H), pelvis_rot=(0.0, 6.0, -5.0), spine=(-4.0, 10.0, -4.0),
                             neck=(-12.0, -24.0, 6.0), tail=(14.0, -10.0), jaw=12.0)
        back = self.pose_key(pelvis=(0.01 * H, -0.02 * H, -0.02 * H), pelvis_rot=(0.0, 2.0, -2.0), spine=(-2.0, 4.0, -2.0),
                             neck=(-4.0, -8.0, 2.0), tail=(10.0, -4.0), jaw=4.0)
        return T, False, self._keyed(T, [(0.0, rest), (0.16, snap), (0.45, back), (1.0, rest)])

    def die(self) -> tuple[float, bool, Callable[[float], dict[str, Any]]]:
        """A stagger, the legs give and the body drops onto its belly, then it slumps onto its right
        side with the head on the ground (ground-fitted). The paws stay where they stood, so
        nothing slides; the left (upper) paws lift as the body tips."""
        q, H = self.q, self.H
        T = 2.2 / self.d["speed"] ** 0.5
        rest = self.pose_key()
        stagger = self.pose_key(pelvis=(-0.02 * H, -0.03 * H, -0.02 * H), pelvis_rot=(0.0, 4.0, -4.0), spine=(-4.0, 6.0, 0.0),
                                neck=(-16.0, 10.0, 0.0), tail=(12.0, 0.0), jaw=14.0)
        hock = q.low_joint("LH", q.paw0["LH"], 55.0)
        shoulder = q.g.head[q.names["LF"][0]][1]
        down = self.pose_key(spine=(6.0, 0.0, 0.0), neck=(24.0, 0.0, 0.0), tail=(12.0, 0.0), jaw=8.0)
        down = q.place_body(down, 0.26 * H, hock[2] + 0.02 * H, 0.4 * shoulder)
        down["legs"] = {leg: (q.paw0[leg], 55.0 if q.hind[leg] else 60.0, 0.0) for leg in LEGS}
        slump = dict(down)
        px, py, pz = down["pelvis"]
        slump["pelvis"] = (px - 0.06 * H, py - 0.04 * H, pz)
        slump["pelvis_rot"] = add(down.get("pelvis_rot", (0.0, 0.0, 0.0)), (0.0, 0.0, 30.0))
        slump["spine"] = (8.0, 6.0, 10.0)
        slump["neck"] = (36.0, 10.0, 14.0)
        slump["tail"] = (16.0, 18.0)
        slump["jaw"] = 16.0
        lift = {"LH": (0.06 * H, 0.04 * H), "LF": (0.08 * H, 0.05 * H)}  # (out, up) for the upper paws
        slump["legs"] = dict(down["legs"])
        for leg, (o, u) in lift.items():
            p0 = q.paw0[leg]
            slump["legs"][leg] = ((p0[0] + o, p0[1] + u, p0[2]), 20.0, 0.0)
        settle = dict(slump, neck=(40.0, 12.0, 16.0), jaw=10.0, tail=(18.0, 22.0))
        return T, False, self._keyed(T, [(0.0, rest), (0.14, stagger), (0.5, down), (0.8, slump), (1.0, settle)])


def _bend(d1: V, d2: V, axis: V) -> float:
    """Signed angle from d1 to d2 about `axis`, degrees."""
    a, b = norm(d1), norm(d2)
    c = cross(a, b)
    return math.degrees(math.atan2(sum(c[i] * axis[i] for i in range(3)), sum(a[i] * b[i] for i in range(3))))


def _mix(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def quadruped_clip(sk: Any, name: str, d: dict[str, Any]) -> tuple[float, bool, Callable[[float], Any]]:
    g = RigGeo(sk)
    q = Quad(g)
    c = QuadClips(q, d)
    table = {
        "idle": c.idle, "walk": lambda: c.gait("walk"), "trot": lambda: c.gait("trot"), "run": lambda: c.gait("run"),
        "sit": c.sit, "lie": c.lie, "attack": c.attack, "hit": c.hit, "die": c.die,
    }
    T, loop, at = table[name]()
    return T, loop, lambda t: q.solve(at(t))
