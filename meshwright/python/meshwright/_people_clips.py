"""Slice 70: village clips for people (seat sitting, work, talk, carry, cast).

All clips solve key-by-key from `RigGeo` / `Human` in `_rig_clips.py`, returning `(T, loop, at_state, extras)`
so every clip works on both `mw.person(...)` and `mw.rig.humanoid(...)` with automatic bust clearance,
forearm pronation, breast sway, and penis spring baking.
"""

from __future__ import annotations

import math
from typing import Any, Callable

from meshwright._rig_clips import Human, HumanClips, Solver, _arm, _blend, _mix, _track
from meshwright._rig_math import (
    FRONT,
    LEFT,
    QI,
    UP,
    Q,
    V,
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

SEAT_CLIPS = ("sit_down", "sit_idle", "stand_up")
WORK_CLIPS = ("chop", "dig", "hammer")
TALK_CLIPS = ("talk",)
CARRY_CLIPS = ("carry_idle", "carry_walk", "carry_one_idle", "carry_one_walk")
CAST_CLIPS = ("cast",)
PUSH_CLIPS = ("shove", "pushed", "pushed_down", "push_walk")
DRINK_CLIPS = ("sit_drink", "sit_pour")

PEOPLE_EXTRA_CLIPS = SEAT_CLIPS + WORK_CLIPS + TALK_CLIPS + CARRY_CLIPS + CAST_CLIPS + PUSH_CLIPS + DRINK_CLIPS

# Extra dials accepted by specific clip groups.
SEAT_DIALS = ("seat_height", "seat_depth")
CARRY_DIALS = ("load_width",)


def extra_dials_for(name: str) -> tuple[str, ...]:
    if name in SEAT_CLIPS:
        return SEAT_DIALS
    if name in ("carry_idle", "carry_walk"):
        return CARRY_DIALS
    if name in PUSH_CLIPS:
        from meshwright._push_clips import push_extra_dials_for

        return push_extra_dials_for(name)
    if name in DRINK_CLIPS:
        from meshwright._drink_clips import drink_extra_dials_for

        return drink_extra_dials_for(name)
    return ()


def validate_extra_dials(name: str, raw: dict[str, Any]) -> dict[str, Any]:
    out: dict[str, Any] = {}
    if name in SEAT_CLIPS:
        sh = raw.get("seat_height", None)
        if sh is not None:
            if isinstance(sh, bool) or not isinstance(sh, (int, float)) or not math.isfinite(sh):
                raise TypeError(f"seat_height: expected a positive number in metres, got {sh!r}")
            sh_f = float(sh)
            if not (0.10 <= sh_f <= 1.20):
                raise ValueError(f"seat_height: {sh} m is outside 0.10 to 1.20 m")
            out["seat_height"] = sh_f
        else:
            out["seat_height"] = None

        sd = raw.get("seat_depth", None)
        if sd is not None:
            if isinstance(sd, bool) or not isinstance(sd, (int, float)) or not math.isfinite(sd):
                raise TypeError(f"seat_depth: expected a positive number in metres, got {sd!r}")
            sd_f = float(sd)
            if not (0.10 <= sd_f <= 0.80):
                raise ValueError(f"seat_depth: {sd} m is outside 0.10 to 0.80 m")
            out["seat_depth"] = sd_f
        else:
            out["seat_depth"] = None
    if name in ("carry_idle", "carry_walk"):
        lw = raw.get("load_width", None)
        if lw is not None:
            if isinstance(lw, bool) or not isinstance(lw, (int, float)) or not math.isfinite(lw):
                raise TypeError(f"load_width: expected a positive number in metres, got {lw!r}")
            lw_f = float(lw)
            if not (0.10 <= lw_f <= 0.90):
                raise ValueError(f"load_width: {lw} m is outside 0.10 to 0.90 m")
            out["load_width"] = lw_f
        else:
            out["load_width"] = None
    if name in PUSH_CLIPS:
        from meshwright._push_clips import validate_push_dials

        out.update(validate_push_dials(name, raw))
    if name in DRINK_CLIPS:
        from meshwright._drink_clips import validate_drink_dials

        out.update(validate_drink_dials(name, raw))
    return out


# ---------------------------------------------------------------------------------------------
# Shared IK helper for placing a hand at an exact 3D target with controlled palm orientation
# ---------------------------------------------------------------------------------------------


def solve_arm_ik(
    h: Human,
    s: Solver,
    side: str,
    target: V,
    *,
    pole: V | None = None,
    palm: V | None = None,
    pronate: float = 0.0,
    shrug: float = 0.0,
    curl: float = 0.0,
    reach: float = 0.985,
) -> V:
    """Place `side` arm by two-bone IK so the wrist reaches `target`, with split forearm pronation.

    Returns the reached wrist position in world space.
    """
    g = h.g
    sx = h.sx[side]
    s.place(f"{side}Shoulder", q_axis(FRONT, sx * shrug))
    chest = s.W[g.parent[f"{side}Shoulder"]]
    shoulder = s.head_if_placed(f"{side}UpperArm")
    l1 = g.length(f"{side}UpperArm")
    l2 = g.length(f"{side}LowerArm")

    # Bust clearance pushes elbows/targets gently outward when beside/in front of the chest.
    if h.arm_clear:
        rel = sub(target, shoulder)
        if rel[2] > -0.15 and rel[1] < 0.25:
            extra_x = sx * 0.0028 * h.arm_clear
            target = (target[0] + extra_x, target[1], target[2])

    if pole is None:
        pole_w = q_rot(chest, norm((sx * 0.55, -0.35, -0.85)))
    else:
        pole_w = q_rot(chest, norm(pole))

    elbow_p, wrist_p, _ = two_bone(shoulder, target, l1, l2, pole_w, reach=reach)
    u = norm(sub(elbow_p, shoulder))
    fore = norm(sub(wrist_p, elbow_p))

    # Hinge axis from upper arm to forearm (must agree with arm_axis fold direction!).
    # Note: cross(u, fore) points along arm_axis when elbow folds forward; verify sign.
    a = cross(u, fore)
    if length(a) < 1e-6:
        f_ref = norm(perp(q_rot(chest, FRONT), u), fallback=q_rot(chest, UP))
        a = norm(cross(u, f_ref), fallback=h.arm_axis[side])
    else:
        a = norm(a)

    q_upper = q_frames(h.arm_axis[side], g.vec(f"{side}UpperArm"), a, u)
    q_fore0 = q_frames(h.arm_axis[side], g.vec(f"{side}LowerArm"), a, fore)
    s.set_world(f"{side}UpperArm", q_upper)

    # Split forearm pronation/supination: 55% LowerArm, 45% Hand.
    p0 = q_rot(q_fore0, h.palm_rest[side])
    p_want = q_rot(chest, (-sx, 0.0, 0.0) if palm is None else norm(palm))
    p0_p = perp(p0, fore)
    pw_p = perp(p_want, fore)
    twist_deg = 0.0
    if length(p0_p) > 1e-6 and length(pw_p) > 1e-6:
        p0_n, pw_n = norm(p0_p), norm(pw_p)
        cos_t = max(-1.0, min(1.0, dot(p0_n, pw_n)))
        sin_t = dot(fore, cross(p0_n, pw_n))
        twist_deg = math.degrees(math.atan2(sin_t, cos_t))
    twist_deg += sx * pronate
    while twist_deg > 180.0:
        twist_deg -= 360.0
    while twist_deg < -180.0:
        twist_deg += 360.0
    twist_deg = max(-140.0, min(140.0, twist_deg))

    q_lower = q_norm(q_mul(q_axis(fore, 0.55 * twist_deg), q_fore0))
    q_hand = q_norm(q_mul(q_axis(fore, twist_deg), q_fore0))
    s.set_world(f"{side}LowerArm", q_lower)
    s.set_world(f"{side}Hand", q_hand)

    if curl:
        palm_loc = h.palm_rest[side]
        for n in h.fingers:
            if not n.startswith(side):
                continue
            d = norm(g.vec(n))
            c = norm(cross(d, palm_loc), fallback=(0.0, 0.0, -sx))
            amt = curl * (0.6 if "Thumb" in n else 1.0)
            s.place(n, q_axis(c, amt))
    return wrist_p


# ---------------------------------------------------------------------------------------------
# 3. Sitting on a seat (sit_down, sit_idle, stand_up)
# ---------------------------------------------------------------------------------------------


def _seat_geometry(h: Human, d: dict[str, Any]) -> dict[str, Any]:
    """Compute seated pelvis position, foot placement, and thigh/hand layout for this body."""
    L = h.leg
    H = h.height
    l1 = 0.5 * (h.l1["Left"] + h.l1["Right"])
    l2 = 0.5 * (h.l2["Left"] + h.l2["Right"])
    ankle_y = 0.5 * (h.ankle0["Left"][1] + h.ankle0["Right"][1])
    ankle_z = 0.5 * (h.ankle0["Left"][2] + h.ankle0["Right"][2])
    hip_rel_y = 0.5 * (h.g.head["LeftUpperLeg"][1] + h.g.head["RightUpperLeg"][1]) - h.hips0[1]
    raw_sh = d.get("seat_height")
    if raw_sh is None:
        # Scale the seat to leg length for short rigs.
        seat_h = 0.45 if H >= 1.35 else round(max(0.14, min(0.45, 0.45 * (L / 0.90))), 4)
    else:
        seat_h = float(raw_sh)

    # Horizontal depth of the seat behind the planted feet (z = 0).
    raw_depth = d.get("seat_depth")
    default_depth = max(0.18, min(0.38, 0.78 * l1))
    seat_depth = default_depth if raw_depth is None else float(raw_depth)
    max_reach = (l1 + l2) * 0.975

    # Solve pelvis height so the lower buttocks rest squarely on y = seat_height (within 1 cm)
    # across seat heights 0.35..0.65 m, accounting for how the under-buttock crease lowers as the
    # thighs slope downward on taller seats.
    hips_seat_y = seat_h + 0.084 * H
    can_plant = True
    eff_depth = seat_depth
    for _ in range(4):
        hip_seat_y = hips_seat_y + hip_rel_y
        vert_need = hip_seat_y - ankle_y
        can_plant = vert_need < max_reach - 0.015
        if can_plant:
            max_horiz = math.sqrt(max(0.0, max_reach * max_reach - vert_need * vert_need))
            eff_depth = min(seat_depth, max(0.08, max_horiz * 0.90))
            knee_est_y = ankle_y + l2 * 0.96
            sin_down = max(-0.35, min(0.90, (hip_seat_y - knee_est_y) / max(l1, 1e-4)))
        else:
            eff_depth = min(seat_depth, 0.85 * l1)
            sin_down = 0.38  # seated dangle thigh slope
        # Distance from Hips head down to the seated buttock contact surface.
        short_k = max(0.0, 1.45 - H / 1.2)
        hips_to_butt = (0.0835 + 0.014 * short_k) * H + 0.060 * L * max(0.0, sin_down + 0.15)
        hips_seat_y = seat_h + hips_to_butt

    pelvis_dy = hips_seat_y - h.hips0[1]
    seat_z = ankle_z - eff_depth
    return {
        "seat_height": seat_h,
        "seat_depth": eff_depth,
        "seat_z": seat_z,
        "pelvis_dy": pelvis_dy,
        "pelvis_dz": seat_z - h.hips0[2],
        "can_plant": can_plant,
        "butt_r": hips_seat_y - seat_h,
        "seat_point": [0.0, round(seat_h, 4), round(seat_z, 4)],
    }


def _solve_seated_frame(
    h: Human,
    c: HumanClips,
    geom: dict[str, Any],
    *,
    pelvis_off: V,
    pelvis_rot: V,
    spine: V,
    neck: V,
    hand_thigh_blend: float,
    arms_fk: dict[str, Any] | None = None,
    foot_dangle: float = 0.0,
    hand_slide: float = 0.0,
) -> Solver:
    """Solve one frame of sit_down / sit_idle / stand_up with hands resting on thighs when seated."""
    s = Solver(h.g)
    L, w = h.leg, c.w
    k: dict[str, Any] = {
        "pelvis": pelvis_off,
        "pelvis_rot": pelvis_rot,
        "spine": spine,
        "neck": neck,
    }
    h.torso(s, k)

    # Legs: feet flat on ground when reachable, else smooth dangle for very high seats on short bodies.
    if foot_dangle <= 1e-6:
        for side in h.sides:
            ankle, qf, qt = h.foot_on_ground(side, 0.0, 0.0)
            h.leg_ik(s, side, ankle, qf, qt)
    else:
        for side in h.sides:
            ankle_g, qf_g, qt_g = h.foot_on_ground(side, 0.0, 0.0)
            hip = s.head_if_placed(f"{side}UpperLeg")
            # Seated dangle target: knee forward along thigh, shin hanging below knee.
            thigh_fwd = h.l1[side] * 0.85
            thigh_dn = h.l1[side] * 0.45
            shin_dn = h.l2[side] * 0.94
            shin_bk = h.l2[side] * 0.20
            dangle_ankle = (hip[0], max(h.ankle0[side][1], hip[1] - thigh_dn - shin_dn), hip[2] + thigh_fwd - shin_bk)
            u = smoother(foot_dangle)
            ankle = lerp(ankle_g, dangle_ankle, u)
            qf = q_slerp(qf_g, q_axis(LEFT, -16.0), u)
            qt = q_slerp(qt_g, q_axis(LEFT, -20.0), u)
            h.leg_ik(s, side, ankle, qf, qt)

    # Arms: blend smoothly between FK standing/reaching arms and IK hands-on-thighs!
    if hand_thigh_blend <= 1e-6:
        arms = arms_fk or c.rest_arms()
        for side in h.sides:
            h.arm(s, side, **arms[side])
        return s

    # Compute exact thigh-top rest target for each hand.
    thigh_targets: dict[str, tuple[V, V]] = {}
    for side in h.sides:
        sx = h.sx[side]
        hip_p = s.P[f"{side}UpperLeg"]
        knee_p = s.P[f"{side}LowerLeg"]
        thigh_dir = norm(sub(knee_p, hip_p))
        # Place wrist ~56% down the thigh so palm and fingers drape naturally toward the knee.
        frac = 0.56 + 0.03 * hand_slide
        on_thigh = lerp(hip_p, knee_p, frac)
        # Normal pointing upward perpendicular to the thigh axis.
        up_n = norm(perp(UP, thigh_dir), fallback=UP)
        thigh_r = (0.095 + 0.024 * w) * L
        # Keep hands centered on each thigh and clear of torso on heavier/bustier builds.
        out_pad = sx * (0.028 + 0.016 * w) * L
        wrist_tgt = add(add(on_thigh, mul(up_n, thigh_r)), (out_pad, 0.0, 0.0))
        palm_down = norm(add(mul(up_n, -1.0), (-sx * 0.25, 0.0, 0.0)))
        thigh_targets[side] = (wrist_tgt, palm_down)

    if hand_thigh_blend >= 1.0 - 1e-6:
        for side in h.sides:
            sx = h.sx[side]
            tgt, palm_d = thigh_targets[side]
            solve_arm_ik(
                h, s, side, tgt,
                pole=(sx * 0.55, -0.35, -0.80),
                palm=palm_d,
            )
        return s

    # Partial blend between FK arm and IK thigh-rest arm (smooth quaternion slerp on arm bones).
    s_fk = Solver(h.g)
    h.torso(s_fk, k)
    arms = arms_fk or c.rest_arms()
    for side in h.sides:
        h.arm(s_fk, side, **arms[side])

    s_ik = Solver(h.g)
    h.torso(s_ik, k)
    for side in h.sides:
        sx = h.sx[side]
        tgt, palm_d = thigh_targets[side]
        solve_arm_ik(
            h, s_ik, side, tgt,
            pole=(sx * 0.55, -0.35, -0.80),
            palm=palm_d,
        )

    u = smoother(hand_thigh_blend)
    for side in h.sides:
        for b in (f"{side}Shoulder", f"{side}UpperArm", f"{side}LowerArm", f"{side}Hand"):
            s.place(b, q_slerp(s_fk.L[b], s_ik.L[b], u))
    return s


def _seated_base_params(h: Human, c: HumanClips, geom: dict[str, Any]) -> dict[str, Any]:
    """Exact seated reference parameters matching sit_idle(t=0), sit_down(t=T), stand_up(t=0)."""
    return {
        "pelvis_off": (0.0, geom["pelvis_dy"], geom["pelvis_dz"]),
        "pelvis_rot": (-6.0, 0.0, 0.0),
        "spine": (6.0 + c.slump * 0.45, 0.0, 0.0),
        "neck": (-1.5 + 1.5 * (1.0 - c.e), 0.0, 0.0),
        "foot_dangle": 0.0 if geom["can_plant"] else 1.0,
    }


def make_seat_clip(
    h: Human, c: HumanClips, name: str, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    geom = _seat_geometry(h, d)
    sp = d["speed"]
    L, w, e = h.leg, c.w, c.e
    sb = _seated_base_params(h, c, geom)
    extras: dict[str, Any] = {"seat_point": geom["seat_point"]}

    if name == "sit_idle":
        T = round(3.6 / math.sqrt(sp), 6)

        def at_idle(t: float) -> Solver:
            ph = 2.0 * math.pi * t / T
            # All offsets are sin(ph) or sin(2*ph), so at t = 0 every shift is strictly 0!
            sway_x = 0.005 * L * (1.0 + 0.5 * w) * math.sin(ph)
            px, py, pz = sb["pelvis_off"]
            return _solve_seated_frame(
                h, c, geom,
                pelvis_off=(px + sway_x, py, pz),
                pelvis_rot=(sb["pelvis_rot"][0], 0.0, -1.2 * math.sin(ph)),
                spine=(
                    sb["spine"][0] + 1.8 * math.sin(2.0 * ph),
                    1.5 * math.sin(ph),
                    1.2 * math.sin(ph),
                ),
                neck=(
                    sb["neck"][0] - 1.2 * math.sin(2.0 * ph) + 1.5 * math.sin(ph),
                    5.5 * (0.5 + e) * math.sin(ph),
                    0.0,
                ),
                hand_thigh_blend=1.0,
                foot_dangle=sb["foot_dangle"],
                hand_slide=math.sin(2.0 * ph),
            )

        return T, True, at_idle, extras

    b = c.base()
    stand_pel = b["pelvis"]
    stand_sp = b["spine"]
    stand_nk = b["neck"]
    px, py, pz = sb["pelvis_off"]

    # Intermediate crouch/lean-forward posture over the feet for natural balance.
    mid_pel = (0.0, 0.52 * stand_pel[1] + 0.48 * py, 0.42 * pz)
    mid_arms = {s: _arm(28.0, c.arm_out + 4.0, 32.0) for s in h.sides}
    touch_pel = (0.0, py + 0.012 * L, pz * 0.94)

    if name == "sit_down":
        T = round(1.5 / math.sqrt(sp), 6)
        tracks = [
            (0.00, {"pel": stand_pel, "pr": (0.0, 0.0, 0.0), "sp": stand_sp, "nk": stand_nk, "hb": 0.0, "fd": 0.0, "arms": c.rest_arms()}),
            (0.30, {"pel": mid_pel, "pr": (6.0, 0.0, 0.0), "sp": (stand_sp[0] + 20.0, 0.0, 0.0), "nk": (-12.0, 0.0, 0.0), "hb": 0.20, "fd": 0.0, "arms": mid_arms}),
            (0.66, {"pel": touch_pel, "pr": (-2.0, 0.0, 0.0), "sp": (sb["spine"][0] + 14.0, 0.0, 0.0), "nk": (-8.0, 0.0, 0.0), "hb": 0.85, "fd": sb["foot_dangle"], "arms": mid_arms}),
            (0.88, {"pel": sb["pelvis_off"], "pr": sb["pelvis_rot"], "sp": sb["spine"], "nk": sb["neck"], "hb": 1.0, "fd": sb["foot_dangle"], "arms": mid_arms}),
            (1.00, {"pel": sb["pelvis_off"], "pr": sb["pelvis_rot"], "sp": sb["spine"], "nk": sb["neck"], "hb": 1.0, "fd": sb["foot_dangle"], "arms": mid_arms}),
        ]
    else:  # stand_up
        T = round(1.45 / math.sqrt(sp), 6)
        tracks = [
            (0.00, {"pel": sb["pelvis_off"], "pr": sb["pelvis_rot"], "sp": sb["spine"], "nk": sb["neck"], "hb": 1.0, "fd": sb["foot_dangle"], "arms": mid_arms}),
            (0.10, {"pel": sb["pelvis_off"], "pr": sb["pelvis_rot"], "sp": sb["spine"], "nk": sb["neck"], "hb": 1.0, "fd": sb["foot_dangle"], "arms": mid_arms}),
            (0.36, {"pel": touch_pel, "pr": (6.0, 0.0, 0.0), "sp": (sb["spine"][0] + 22.0, 0.0, 0.0), "nk": (-14.0, 0.0, 0.0), "hb": 0.85, "fd": 0.0, "arms": mid_arms}),
            (0.70, {"pel": mid_pel, "pr": (4.0, 0.0, 0.0), "sp": (stand_sp[0] + 14.0, 0.0, 0.0), "nk": (-8.0, 0.0, 0.0), "hb": 0.25, "fd": 0.0, "arms": mid_arms}),
            (1.00, {"pel": stand_pel, "pr": (0.0, 0.0, 0.0), "sp": stand_sp, "nk": stand_nk, "hb": 0.0, "fd": 0.0, "arms": c.rest_arms()}),
        ]

    pts = [(f * T, k) for f, k in tracks]

    def at_trans(t: float) -> Solver:
        st = _track(pts, t)
        return _solve_seated_frame(
            h, c, geom,
            pelvis_off=st["pel"],
            pelvis_rot=st["pr"],
            spine=st["sp"],
            neck=st["nk"],
            hand_thigh_blend=st["hb"],
            arms_fk=st["arms"],
            foot_dangle=st["fd"],
        )

    return T, False, at_trans, extras


def hand_grip_point(h: Human, s: Solver, side: str) -> list[float]:
    """Asset-space grip point (center of the palm where a tool handle or load sits) for `side`."""
    g = h.g
    hand_head = g.head[f"{side}Hand"]
    hand_vec = g.vec(f"{side}Hand")
    palm_off = mul(h.palm_rest[side], 0.018 * (h.height / 1.75))
    rest_grip = add(add(hand_head, mul(hand_vec, 0.52)), palm_off)
    p = s.where(f"{side}Hand", rest_grip)
    return [round(p[0], 4), round(p[1], 4), round(p[2], 4)]


def collect_grips(h: Human, solvers: list[Solver], loop: bool, sides: tuple[str, ...] = ("Left", "Right")) -> dict[str, list[list[float]]]:
    """Collect per-hand, per-key grip points (including closing key for loops so length == clip keys)."""
    out: dict[str, list[list[float]]] = {}
    for side in sides:
        pts = [hand_grip_point(h, s, side) for s in solvers]
        if loop and pts:
            pts.append(list(pts[0]))
        out[side.lower()] = pts
    return out


# ---------------------------------------------------------------------------------------------
# 4. Work (chop, dig, hammer)
# ---------------------------------------------------------------------------------------------


def _periodic_track(points: list[tuple[float, dict[str, Any]]], f: float) -> dict[str, Any]:
    """Evaluate a periodic track on f in [0, 1) where points[0] is at 0.0 and points[-1] at 1.0."""
    f = f % 1.0
    return _track(points, f)


def _solve_work_frame(
    h: Human,
    *,
    pelvis: V,
    pelvis_rot: V,
    spine: V,
    neck: V,
    feet: dict[str, tuple[V, Q, Q]],
    hand_targets: dict[str, tuple[V, V, V]],
    curl: float = 55.0,
) -> Solver:
    """Solve one frame of a work clip: torso, planted/stepped feet, and two IK hand targets."""
    s = Solver(h.g)
    h.torso(s, {"pelvis": pelvis, "pelvis_rot": pelvis_rot, "spine": spine, "neck": neck})
    for side in h.sides:
        ankle, qf, qt = feet[side]
        h.leg_ik(s, side, ankle, qf, qt)
    for side in h.sides:
        tgt, pole, palm = hand_targets[side]
        solve_arm_ik(h, s, side, tgt, pole=pole, palm=palm, curl=curl)
    return s


def make_work_clip(
    h: Human, c: HumanClips, name: str, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    L, H, w, e, sp = h.leg, h.height, c.w, c.e, d["speed"]
    main, off = c.main, c.off
    msx = h.sx[main]
    osx = h.sx[off]
    # Keep hands safely outside the torso/bust radius on wide or busty bodies.
    chest_z_pad = 0.025 * w * H + 0.0022 * h.arm_clear * (H / 1.65)
    bust_x_pad = 0.0020 * h.arm_clear * (H / 1.65)

    if name == "chop":
        T = round(1.55 / (sp ** 0.5) * (1.0 + 0.14 * w), 6)
        # Planted athletic stance: off foot slightly forward, main foot slightly back.
        feet_fixed = {
            off: h.foot_on_ground(off, 0.06 * L, 0.0, yaw=osx * 6.0, dx=osx * 0.025 * L),
            main: h.foot_on_ground(main, -0.06 * L, 0.0, yaw=msx * 10.0, dx=msx * 0.03 * L),
        }
        # Constant grip spacing along the rigid axe handle so both hands stay on the handle at every key.
        grip_span = 0.21 * (H / 1.75)

        def _chop_pose(pel_y: float, pr: V, sp_r: V, nk_r: V, butt: V, hdir: V) -> dict[str, Any]:
            return {"py": pel_y, "pr": pr, "sp": sp_r, "nk": nk_r, "butt": butt, "dir": norm(hdir)}

        ready = _chop_pose(
            -0.05 * L, (3.0, 4.0 * msx, 0.0), (8.0 + c.slump * 0.4, 6.0 * msx, 0.0), (-5.0, -4.0 * msx, 0.0),
            (0.01 * msx * H, 0.57 * H, 0.23 * H + chest_z_pad),
            (0.35 * msx, 0.40, 0.85),
        )
        # High over the main shoulder; both hands comfortably reachable on the same rigid handle.
        wind = _chop_pose(
            -0.02 * L, (-4.0, 14.0 * msx, -3.0 * msx), (-10.0 + c.slump * 0.2, 24.0 * msx, -5.0 * msx), (6.0, -20.0 * msx, 0.0),
            ((0.08 + 0.02 * w) * msx * H + msx * bust_x_pad, 0.86 * H, 0.13 * H + chest_z_pad),
            (0.28 * msx, 0.90, -0.34),
        )
        strike = _chop_pose(
            -0.11 * L, (9.0, -10.0 * msx, 2.0 * msx), (20.0 + c.slump * 0.4, -14.0 * msx, 3.0 * msx), (-12.0, 12.0 * msx, 0.0),
            (-0.02 * msx * H, 0.54 * H, 0.25 * H + chest_z_pad),
            (0.32 * msx, -0.15, 0.93),
        )
        follow = _chop_pose(
            -0.12 * L, (10.0, -12.0 * msx, 2.0 * msx), (22.0 + c.slump * 0.4, -16.0 * msx, 3.0 * msx), (-13.0, 14.0 * msx, 0.0),
            (-0.03 * msx * H, 0.52 * H, 0.24 * H + chest_z_pad),
            (0.30 * msx, -0.22, 0.92),
        )
        pts = [(0.00, ready), (0.36, wind), (0.58, strike), (0.72, follow), (1.00, ready)]

        def at_chop(t: float) -> Solver:
            st = _periodic_track(pts, t / T)
            h_u = norm(st["dir"], fallback=(0.0, 1.0, 0.0))
            butt_p = st["butt"]
            head_p = add(butt_p, mul(h_u, grip_span))
            # Main hand grips closer to axe head; off hand grips handle butt.
            hand_targets = {
                off: (butt_p, (osx * 0.65, -0.45, -0.60), (-osx, -0.3, 0.2)),
                main: (head_p, (msx * 0.70, -0.35, -0.60), (-msx, -0.2, 0.2)),
            }
            return _solve_work_frame(
                h,
                pelvis=(0.0, st["py"], 0.0),
                pelvis_rot=st["pr"],
                spine=st["sp"],
                neck=st["nk"],
                feet=feet_fixed,
                hand_targets=hand_targets,
            )

        return T, True, at_chop, {"_grip_sides": ("Left", "Right")}

    if name == "dig":
        T = round(2.6 / (sp ** 0.5) * (1.0 + 0.12 * w), 6)
        off_foot = h.foot_on_ground(off, 0.0, 0.0, yaw=osx * 6.0, dx=osx * 0.025 * L)
        # Constant grip spacing along the rigid spade shaft.
        shaft_span = 0.36 * (H / 1.75)

        def _dig_pose(
            pel: V, pr: V, sp_r: V, nk_r: V, top_h: V, sdir: V, foot_dz: float, foot_lift: float, foot_pitch: float
        ) -> dict[str, Any]:
            return {
                "pel": pel, "pr": pr, "sp": sp_r, "nk": nk_r,
                "top": top_h, "dir": norm(sdir),
                "fdz": foot_dz, "flift": foot_lift, "fpitch": foot_pitch,
            }

        # Spade shaft held in front: off hand on top D-grip, main hand lower along shaft_dir.
        set_sp = _dig_pose(
            (0.0, -0.04 * L, 0.0), (2.0, 2.0 * msx, 0.0), (10.0 + c.slump * 0.3, 4.0 * msx, 0.0), (-6.0, 0.0, 0.0),
            (0.0, 0.69 * H, 0.22 * H + chest_z_pad),
            (0.10 * msx, -0.95, 0.26),
            0.0, 0.0, 0.0,
        )
        # Main foot lifts straight up first (no slide on ground), then onto spade step.
        lift_ft = _dig_pose(
            (0.02 * osx * L, -0.03 * L, 0.0), (3.0, 2.0 * msx, -3.0 * msx), (12.0 + c.slump * 0.3, 4.0 * msx, -3.0 * msx), (-8.0, 0.0, 0.0),
            (0.0, 0.68 * H, 0.23 * H + chest_z_pad),
            (0.10 * msx, -0.95, 0.26),
            0.0, 0.14 * L, -8.0,
        )
        on_spade = _dig_pose(
            (0.03 * osx * L, -0.04 * L, 0.02 * L), (5.0, 4.0 * msx, -4.0 * msx), (14.0 + c.slump * 0.3, 4.0 * msx, -4.0 * msx), (-10.0, 0.0, 0.0),
            (0.0, 0.67 * H, 0.24 * H + chest_z_pad),
            (0.10 * msx, -0.95, 0.24),
            0.14 * L, 0.15 * L, -4.0,
        )
        stomp = _dig_pose(
            (0.02 * osx * L, -0.08 * L, 0.03 * L), (8.0, 4.0 * msx, -3.0 * msx), (18.0 + c.slump * 0.3, 4.0 * msx, -3.0 * msx), (-12.0, 0.0, 0.0),
            (0.0, 0.60 * H, 0.25 * H + chest_z_pad),
            (0.10 * msx, -0.95, 0.24),
            0.14 * L, 0.055 * L, 4.0,
        )
        ret_ft = _dig_pose(
            (0.01 * osx * L, -0.07 * L, 0.0), (8.0, 4.0 * msx, 0.0), (18.0 + c.slump * 0.3, 4.0 * msx, 0.0), (-12.0, 0.0, 0.0),
            (0.0, 0.59 * H, 0.25 * H + chest_z_pad),
            (0.10 * msx, -0.95, 0.24),
            0.0, 0.10 * L, -6.0,
        )
        # Main foot back on ground, levering the spade to lift soil.
        lever = _dig_pose(
            (0.0, -0.14 * L, -0.02 * L), (10.0, 6.0 * msx, 0.0), (24.0 + c.slump * 0.3, 8.0 * msx, 0.0), (-16.0, -4.0 * msx, 0.0),
            (0.01 * msx * H, 0.52 * H, 0.20 * H + chest_z_pad),
            (0.22 * msx, -0.58, 0.78),
            0.0, 0.0, 0.0,
        )
        # Lift and throw dirt clearly to the off side!
        throw = _dig_pose(
            (0.02 * osx * L, -0.04 * L, 0.0), (2.0, -16.0 * msx, 2.0 * msx), (8.0 + c.slump * 0.3, -26.0 * msx, 5.0 * msx), (-5.0, 15.0 * msx, 0.0),
            (-0.05 * msx * H, 0.68 * H, 0.22 * H + chest_z_pad),
            (-0.48 * msx, -0.35, 0.80),
            0.0, 0.0, 0.0,
        )
        pts = [
            (0.00, set_sp), (0.09, lift_ft), (0.18, on_spade), (0.29, stomp),
            (0.38, ret_ft), (0.45, lever), (0.58, lever), (0.74, throw), (0.86, set_sp), (1.00, set_sp),
        ]

        def at_dig(t: float) -> Solver:
            f = (t / T) % 1.0
            st = _periodic_track(pts, f)
            s_u = norm(st["dir"], fallback=(0.0, -1.0, 0.0))
            top_p = st["top"]
            low_p = add(top_p, mul(s_u, shaft_span))
            # Keep main foot planted strictly at (0, 0, 0) outside the stomp window [0.06, 0.44].
            if 0.06 < f < 0.44:
                main_foot = h.foot_on_ground(main, st["fdz"], st["fpitch"], yaw=msx * 4.0, lift=st["flift"], dx=msx * 0.025 * L)
            else:
                main_foot = h.foot_on_ground(main, 0.0, 0.0, yaw=msx * 6.0, dx=msx * 0.025 * L)
            hand_targets = {
                off: (top_p, (osx * 0.65, -0.35, -0.60), (0.0, -1.0, 0.2)),
                main: (low_p, (msx * 0.65, -0.40, -0.60), (-msx, 0.3, 0.2)),
            }
            return _solve_work_frame(
                h,
                pelvis=st["pel"],
                pelvis_rot=st["pr"],
                spine=st["sp"],
                neck=st["nk"],
                feet={off: off_foot, main: main_foot},
                hand_targets=hand_targets,
            )

        return T, True, at_dig, {"_grip_sides": ("Left", "Right")}

    # hammer: one hand swings onto anvil-height surface, the other steadies.
    T = round(0.88 / (sp ** 0.5) * (1.0 + 0.12 * w), 6)
    feet_fixed = {
        off: h.foot_on_ground(off, 0.05 * L, 0.0, yaw=osx * 6.0, dx=osx * 0.025 * L),
        main: h.foot_on_ground(main, -0.05 * L, 0.0, yaw=msx * 8.0, dx=msx * 0.03 * L),
    }
    anvil_y = 0.57 * H
    steady_base = (-0.11 * msx * H + osx * bust_x_pad, anvil_y + 0.015 * H, 0.25 * H + chest_z_pad)

    def _ham_pose(pel_y: float, pr: V, sp_r: V, nk_r: V, main_h: V, steady_dy: float) -> dict[str, Any]:
        return {
            "py": pel_y, "pr": pr, "sp": sp_r, "nk": nk_r,
            "mh": main_h,
            "oh": (steady_base[0], steady_base[1] + steady_dy, steady_base[2]),
        }

    hit = _ham_pose(
        -0.07 * L, (5.0, -5.0 * msx, 0.0), (13.0 + c.slump * 0.4, -7.0 * msx, 0.0), (-9.0, 5.0 * msx, 0.0),
        (0.09 * msx * H + msx * bust_x_pad, anvil_y + 0.015 * H, 0.28 * H + chest_z_pad),
        -0.006 * H,
    )
    rebound = _ham_pose(
        -0.06 * L, (4.0, -3.0 * msx, 0.0), (11.0 + c.slump * 0.4, -4.0 * msx, 0.0), (-8.0, 3.0 * msx, 0.0),
        (0.11 * msx * H + msx * bust_x_pad, anvil_y + 0.07 * H, 0.27 * H + chest_z_pad),
        0.004 * H,
    )
    cock = _ham_pose(
        -0.03 * L, (1.0, 10.0 * msx, -2.0 * msx), (4.0 + c.slump * 0.3, 14.0 * msx, -4.0 * msx), (-4.0, -10.0 * msx, 0.0),
        ((0.19 + 0.02 * w) * msx * H + msx * bust_x_pad, anvil_y + 0.34 * H, 0.16 * H + chest_z_pad),
        0.008 * H,
    )
    pts = [(0.00, hit), (0.14, rebound), (0.56, cock), (0.86, hit), (1.00, hit)]

    def at_hammer(t: float) -> Solver:
        st = _periodic_track(pts, t / T)
        hand_targets = {
            main: (st["mh"], (msx * 0.65, -0.45, -0.60), (-msx, 0.0, 0.0)),
            off: (st["oh"], (osx * 0.65, -0.45, -0.60), (-osx, -0.5, 0.0)),
        }
        return _solve_work_frame(
            h,
            pelvis=(0.0, st["py"], 0.0),
            pelvis_rot=st["pr"],
            spine=st["sp"],
            neck=st["nk"],
            feet=feet_fixed,
            hand_targets=hand_targets,
        )

    return T, True, at_hammer, {"_grip_sides": ("Left", "Right")}


# ---------------------------------------------------------------------------------------------
# 5. Talk
# ---------------------------------------------------------------------------------------------


def make_talk_clip(
    h: Human, c: HumanClips, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    """Calm standing dialogue idle: gentle weight shifts, head nods, waist/chest hand gestures."""
    L, w, e, sp = h.leg, c.w, c.e, d["speed"]
    T = round(4.8 / math.sqrt(sp), 6)
    b = c.base()
    main, off = c.main, c.off
    msx = h.sx[main]
    osx = h.sx[off]
    amp = 0.72 + 0.56 * e
    out_base = c.arm_out + 4.0
    feet_fixed = {s: h.foot_on_ground(s, 0.0, 0.0, dx=h.sx[s] * 0.015 * L) for s in h.sides}

    # Periodic gesture envelope for main and off hands (smooth cosine/sine harmonics -> exact loop).
    def at_talk(t: float) -> Solver:
        ph = 2.0 * math.pi * t / T
        # Smooth conversational weight shift and torso breathing.
        sway = 0.012 * L * (0.8 + 0.4 * w) * math.sin(ph)
        pel_y = b["pelvis"][1] - 0.004 * L * (math.sin(2.0 * ph) ** 2)
        k: dict[str, Any] = {
            "pelvis": (sway, pel_y, 0.0),
            "pelvis_rot": (0.0, 1.5 * math.sin(ph), -1.8 * math.sin(ph)),
            "spine": (
                b["spine"][0] + 1.6 * math.sin(2.0 * ph),
                3.5 * amp * math.sin(ph),
                1.6 * math.sin(ph),
            ),
            "neck": (
                b["neck"][0] - 2.6 * math.sin(2.0 * ph) - 1.8 * math.sin(3.0 * ph),
                5.5 * amp * math.sin(ph + 0.3),
                2.2 * math.sin(ph - 0.5),
            ),
        }
        # Main hand: gentle speaking beats at waist-to-chest height (elbow 48..84 deg).
        g_main = 0.5 - 0.5 * math.cos(ph)  # 0 at start/end, peaks mid-phrase
        beat_m = 0.5 + 0.5 * math.sin(3.0 * ph - 0.4)
        m_fwd = 14.0 + (14.0 * g_main + 6.0 * beat_m) * amp
        m_out = out_base + 5.0 * g_main + 3.0 * beat_m * amp
        m_elb = 48.0 + (26.0 * g_main + 10.0 * beat_m) * amp
        m_palm = norm((-msx * 0.72, 0.58 * g_main + 0.15, 0.25))

        # Off hand: calmer supporting gesture, offset in phase so both hands don't mirror mechanically.
        g_off = 0.5 - 0.5 * math.cos(ph - 1.4)
        beat_o = 0.5 + 0.5 * math.sin(2.0 * ph + 0.7)
        o_fwd = 10.0 + (12.0 * g_off + 4.0 * beat_o) * amp
        o_out = out_base + 4.0 * g_off + 2.0 * beat_o * amp
        o_elb = 36.0 + (24.0 * g_off + 8.0 * beat_o) * amp
        o_palm = norm((-osx * 0.80, 0.45 * g_off + 0.10, 0.20))

        k["arms"] = {
            main: _arm(m_fwd, m_out, m_elb, shrug=1.4 * math.sin(2.0 * ph), palm=m_palm),
            off: _arm(o_fwd, o_out, o_elb, shrug=1.0 * math.sin(2.0 * ph + 0.5), palm=o_palm),
        }
        k["feet"] = feet_fixed
        return h.solve_state(k)

    return T, True, at_talk, {}


# ---------------------------------------------------------------------------------------------
# 6. Carry (carry_idle, carry_walk, carry_one_idle, carry_one_walk)
# ---------------------------------------------------------------------------------------------


def _carry_gait_core(
    h: Human, c: HumanClips, d: dict[str, Any], *, s_scale: float, t_scale: float, yaw_scale: float
) -> tuple[float, float, float, Callable[[float], dict[str, Any]]]:
    """Shared upright planted-foot walk core for carry gaits, delegating to HumanClips.walk_core."""
    return c.walk_core(s_scale=s_scale, t_scale=t_scale, yaw_scale=yaw_scale, duty_add=0.02)


def make_carry_clip(
    h: Human, c: HumanClips, name: str, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    L, H, w, e, sp = h.leg, h.height, c.w, c.e, d["speed"]
    main, off = c.main, c.off
    msx = h.sx[main]
    osx = h.sx[off]
    sh_w = 2.0 * abs(h.g.head["LeftUpperArm"][0])
    chest_z_pad = 0.024 * w * H + 0.0022 * h.arm_clear * (H / 1.65)

    # --- Two-handed carry (crate or sack in front at waist height) ---
    if name in ("carry_idle", "carry_walk"):
        raw_lw = d.get("load_width")
        load_w = max(0.16, sh_w * 0.92) if raw_lw is None else float(raw_lw)
        # Keep the load clear of the chest/belly and arms comfortably reaching the sides of the load.
        arm_span = h.g.length("LeftUpperArm") + h.g.length("LeftLowerArm")
        half_w = min(0.5 * load_w, 0.5 * sh_w + 0.65 * arm_span)
        # Elbows hang bent ~85-90 deg beside the ribs; forearms reach horizontally forward cradling the load.
        waist_y = 0.63 * H
        waist_z = 0.145 * H + chest_z_pad

        def solve_two_hand(k: dict[str, Any], load_dx: float, load_dy: float) -> Solver:
            s = Solver(h.g)
            h.torso(s, k)
            h.stance(s, k)
            root_z = k.get("root", (0.0, 0.0, 0.0))[2]
            for side in h.sides:
                sx = h.sx[side]
                tgt = (sx * half_w + load_dx, waist_y + load_dy, waist_z + root_z)
                palm_hold = norm((-sx * 0.75, 0.66, 0.0))
                solve_arm_ik(
                    h, s, side, tgt,
                    pole=(sx * 0.35, -0.75, -0.55),
                    palm=palm_hold,
                    curl=40.0,
                )
            return s

        if name == "carry_idle":
            T = round(3.2 / math.sqrt(sp), 6)
            b = c.base()
            feet_fixed = {s: h.foot_on_ground(s, 0.0, 0.0, dx=h.sx[s] * 0.02 * L) for s in h.sides}

            def at_ci(t: float) -> Solver:
                ph = 2.0 * math.pi * t / T
                sway = 0.006 * L * (1.0 + 0.5 * w) * math.sin(ph)
                bob = 0.004 * H * math.sin(2.0 * ph)
                k = {
                    "pelvis": (sway, b["pelvis"][1] - 0.015 * L - 0.003 * L * (math.sin(2.0 * ph) ** 2), -0.01 * L),
                    "pelvis_rot": (-2.0, 0.0, -1.2 * math.sin(ph)),
                    "spine": (b["spine"][0] - 3.5 + 1.2 * math.sin(2.0 * ph), 0.0, 1.2 * math.sin(ph)),
                    "neck": (b["neck"][0] + 2.5 - 0.8 * math.sin(2.0 * ph), 3.0 * math.sin(ph), 0.0),
                    "feet": feet_fixed,
                }
                return solve_two_hand(k, sway * 0.6, bob)

            return T, True, at_ci, {"_grip_sides": ("Left", "Right")}

        # carry_walk
        T, _S, v_fwd, base_at = _carry_gait_core(h, c, d, s_scale=0.86, t_scale=1.06, yaw_scale=0.45)

        def at_cw(t: float) -> Solver:
            k = base_at(t)
            # Counterbalance slight backward lean with the load in front.
            sp_r = k["spine"]
            k["spine"] = (sp_r[0] - 2.5, sp_r[1], sp_r[2])
            nk_r = k["neck"]
            k["neck"] = (nk_r[0] + 2.0, nk_r[1], nk_r[2])
            px, py, _ = k["pelvis"]
            return solve_two_hand(k, px * 0.5, py * 0.65)

        return T, not d["travel"], at_cw, {"speed_mps": round(v_fwd, 6), "_grip_sides": ("Left", "Right")}

    # --- One-handed carry (bucket or bag at the side; other arm free / swings) ---
    carry_out = max(13.0, c.arm_out + 2.5)
    # Positive roll leans toward Right (-X); rolling away from Left (msx=+1) is +roll, from Right (msx=-1) is -roll.
    lean_away_roll = 4.5 * msx

    if name == "carry_one_idle":
        T = round(3.2 / math.sqrt(sp), 6)
        b = c.base()
        feet_fixed = {s: h.foot_on_ground(s, 0.0, 0.0, dx=h.sx[s] * 0.02 * L) for s in h.sides}

        def at_coi(t: float) -> Solver:
            ph = 2.0 * math.pi * t / T
            sway = 0.005 * L * math.sin(ph)
            k = {
                "pelvis": (sway - 0.010 * msx * L, b["pelvis"][1] - 0.004 * L * (math.sin(2.0 * ph) ** 2), 0.0),
                "pelvis_rot": (0.0, 0.0, -0.7 * lean_away_roll - 1.0 * math.sin(ph)),
                "spine": (b["spine"][0] + 1.4 * math.sin(2.0 * ph), 0.0, lean_away_roll + 1.0 * math.sin(ph)),
                "neck": (b["neck"][0] - 0.8 * math.sin(2.0 * ph), 3.5 * math.sin(ph), -0.65 * lean_away_roll),
                "arms": {
                    main: _arm(1.5 + 0.6 * math.sin(2.0 * ph), carry_out, 6.0, shrug=-5.5, curl=60.0),
                    off: _arm(5.0 + 2.0 * math.sin(2.0 * ph), c.arm_out + 8.0, 22.0, shrug=2.0 + 1.5 * math.sin(2.0 * ph)),
                },
                "feet": feet_fixed,
            }
            return h.solve_state(k)

        return T, True, at_coi, {"_grip_sides": (main,)}

    # carry_one_walk
    T, _S, v_fwd, base_at = _carry_gait_core(h, c, d, s_scale=0.92, t_scale=1.03, yaw_scale=0.80)
    arm_a = (9.5 + 5.0 * e) * (1.0 - 0.25 * w)
    elbow0 = 18.0 + 8.0 * e + 4.0 * w

    def at_cow(t: float) -> Solver:
        f = t / T
        k = base_at(t)
        sp_r = k["spine"]
        k["spine"] = (sp_r[0] + 1.0, sp_r[1], sp_r[2] + lean_away_roll)
        nk_r = k["neck"]
        k["neck"] = (nk_r[0], nk_r[1], nk_r[2] - 0.65 * lean_away_roll)
        opp_off = 0.5 if off == "Left" else 0.0
        c_off = math.cos(2.0 * math.pi * (f - opp_off - 0.04))
        opp_main = 0.5 if main == "Left" else 0.0
        c_main = math.cos(2.0 * math.pi * (f - opp_main - 0.04))
        k["arms"] = {
            main: _arm(1.0 + 2.0 * c_main, carry_out, 7.0, shrug=-5.5, curl=60.0),
            off: _arm(
                2.0 + arm_a * c_off,
                min(18.0, c.arm_out + 6.0),
                elbow0 + 10.0 * max(0.0, c_off),
                shrug=1.5,
                pronate=10.0 * max(0.0, -c_off),
            ),
        }
        return h.solve_state(k)

    return T, not d["travel"], at_cow, {"speed_mps": round(v_fwd, 6), "_grip_sides": (main,)}


# ---------------------------------------------------------------------------------------------
# 7. Cast
# ---------------------------------------------------------------------------------------------


def make_cast_clip(
    h: Human, c: HumanClips, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    """One-shot cast: gather both hands at chest, thrust handed hand forward & up, recover."""
    from meshwright._rig_clips import KEYS_PER_SECOND

    L, H, w, sp = h.leg, h.height, c.w, d["speed"]
    T = round(1.5 / (sp ** 0.55), 6)
    n = max(2, int(round(T * KEYS_PER_SECOND)))
    rel_frac = 0.56
    rel_idx = max(1, min(n - 1, int(round(rel_frac * n))))
    rel_t = round(T * rel_idx / n, 6)
    rel_f = rel_t / T

    main, off = c.main, c.off
    msx = h.sx[main]
    osx = h.sx[off]
    b = c.base()
    feet_fixed = {s: h.foot_on_ground(s, 0.0, 0.0) for s in h.sides}
    chest_z_pad = 0.025 * w * H + 0.0024 * h.arm_clear * (H / 1.65)
    bust_x_pad = 0.0022 * h.arm_clear * (H / 1.65)

    # Blend smoothly between FK rest/thrust arms and IK chest-gather pose.
    rest_arms = {
        main: _arm(4.0, c.arm_out, 12.0 + 6.0 * w, palm=(-msx, 0.0, 0.0)),
        off: _arm(4.0, c.arm_out, 12.0 + 6.0 * w, palm=(-osx, 0.0, 0.0)),
    }
    gather_arms_fk = {
        main: _arm(38.0, c.arm_out + 10.0, 95.0, palm=(-msx, 0.2, 0.2)),
        off: _arm(38.0, c.arm_out + 10.0, 95.0, palm=(-osx, 0.2, 0.2)),
    }
    thrust_arms = {
        main: _arm(128.0, c.arm_out + 4.0, 12.0, flex=(0.0, 0.6, 1.0), shrug=6.0, palm=(0.0, 0.35, 1.0)),
        off: _arm(-18.0, c.arm_out + 16.0, 48.0, palm=(-osx, 0.0, 0.3)),
    }
    hold_arms = {
        main: _arm(132.0, c.arm_out + 5.0, 10.0, flex=(0.0, 0.6, 1.0), shrug=7.0, palm=(0.0, 0.4, 1.0)),
        off: _arm(-20.0, c.arm_out + 18.0, 52.0, palm=(-osx, 0.0, 0.3)),
    }

    tracks = [
        (0.00, {"pel": b["pelvis"], "pr": (0.0, 0.0, 0.0), "sp": b["spine"], "nk": b["neck"], "ik": 0.0, "arms": rest_arms}),
        (0.34, {
            "pel": (0.0, b["pelvis"][1] - 0.06 * L, -0.02 * L),
            "pr": (-2.0, 8.0 * msx, 0.0),
            "sp": (b["spine"][0] - 4.0, 12.0 * msx, 0.0),
            "nk": (b["neck"][0] + 4.0, -10.0 * msx, 0.0),
            "ik": 1.0,
            "arms": gather_arms_fk,
        }),
        (rel_f, {
            "pel": (0.0, b["pelvis"][1] - 0.02 * L, 0.03 * L),
            "pr": (3.0, -10.0 * msx, 0.0),
            "sp": (b["spine"][0] + 6.0, -16.0 * msx, 0.0),
            "nk": (b["neck"][0] - 8.0, 14.0 * msx, 0.0),
            "ik": 0.0,
            "arms": thrust_arms,
        }),
        (min(0.82, rel_f + 0.14), {
            "pel": (0.0, b["pelvis"][1] - 0.015 * L, 0.025 * L),
            "pr": (2.0, -9.0 * msx, 0.0),
            "sp": (b["spine"][0] + 4.0, -14.0 * msx, 0.0),
            "nk": (b["neck"][0] - 7.0, 12.0 * msx, 0.0),
            "ik": 0.0,
            "arms": hold_arms,
        }),
        (1.00, {"pel": b["pelvis"], "pr": (0.0, 0.0, 0.0), "sp": b["spine"], "nk": b["neck"], "ik": 0.0, "arms": rest_arms}),
    ]
    pts = [(f * T, st) for f, st in tracks]

    def at_cast(t: float) -> Solver:
        st = _track(pts, t)
        k_body = {"pelvis": st["pel"], "pelvis_rot": st["pr"], "spine": st["sp"], "neck": st["nk"]}
        s = Solver(h.g)
        h.torso(s, k_body)
        for side in h.sides:
            ankle, qf, qt = feet_fixed[side]
            h.leg_ik(s, side, ankle, qf, qt)

        ik_w = float(st["ik"])
        if ik_w <= 1e-6:
            for side in h.sides:
                h.arm(s, side, **st["arms"][side])
            return s

        # Gather hands cleanly in front of the chest (cupped toward each other, well clear of bust).
        s_fk = Solver(h.g)
        h.torso(s_fk, k_body)
        for side in h.sides:
            h.arm(s_fk, side, **st["arms"][side])

        s_ik = Solver(h.g)
        h.torso(s_ik, k_body)
        for side in h.sides:
            sx = h.sx[side]
            tgt = (sx * (0.085 * H + bust_x_pad), 0.72 * H, 0.21 * H + chest_z_pad)
            solve_arm_ik(
                h, s_ik, side, tgt,
                pole=(sx * 0.70, -0.45, -0.55),
                palm=(-sx * 0.90, 0.35, 0.25),
            )

        u = smoother(ik_w)
        for side in h.sides:
            for bn in (f"{side}Shoulder", f"{side}UpperArm", f"{side}LowerArm", f"{side}Hand"):
                s.place(bn, q_slerp(s_fk.L[bn], s_ik.L[bn], u))
        return s

    return T, False, at_cast, {"events": {"release": rel_t}}


def make_people_clip(
    h: Human, c: HumanClips, name: str, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    if name in SEAT_CLIPS:
        return make_seat_clip(h, c, name, d)
    if name in WORK_CLIPS:
        return make_work_clip(h, c, name, d)
    if name in TALK_CLIPS:
        return make_talk_clip(h, c, d)
    if name in CARRY_CLIPS:
        return make_carry_clip(h, c, name, d)
    if name in CAST_CLIPS:
        return make_cast_clip(h, c, d)
    if name in PUSH_CLIPS:
        from meshwright._push_clips import make_push_clip

        return make_push_clip(h, c, name, d)
    if name in DRINK_CLIPS:
        from meshwright._drink_clips import make_drink_clip

        return make_drink_clip(h, c, name, d)
    raise ValueError(f"unknown people clip {name!r}")
