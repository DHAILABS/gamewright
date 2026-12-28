"""Slice 70 item 10: seated drink and pour clips (sit_drink, sit_pour)."""

from __future__ import annotations

import math
from typing import Any, Callable

from meshwright._people_clips import (
    _seat_geometry,
    _seated_base_params,
    _solve_seated_frame,
    hand_grip_point,
    solve_arm_ik,
)
from meshwright._rig import info
from meshwright._rig_clips import Human, HumanClips, KEYS_PER_SECOND, Solver, _mix, _track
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
    q_swing,
    smooth,
    smoother,
    sub,
)

DRINK_CLIPS = ("sit_drink", "sit_pour")
SIT_DRINK_DIALS = ("seat_height", "seat_depth", "table_height", "cup_at")
SIT_POUR_DIALS = ("seat_height", "seat_depth", "table_height", "cup_at", "jug_at", "steady")

POUR_TILT_START_DEG = 68.0
POUR_TILT_PEAK_DEG = 88.0


def drink_extra_dials_for(name: str) -> tuple[str, ...]:
    if name == "sit_drink":
        return SIT_DRINK_DIALS
    if name == "sit_pour":
        return SIT_POUR_DIALS
    return ()


def _validate_rel_point(dial: str, val: Any) -> tuple[float, float | None, float]:
    """Validate `(dx, dz)` or `(dx, dy, dz)` / `mw.Point` relative to `seat_point`."""
    if hasattr(val, "x") and hasattr(val, "y") and hasattr(val, "z"):
        coords = (float(val.x), float(val.y), float(val.z))
    elif isinstance(val, (tuple, list)) and len(val) in (2, 3):
        if any(isinstance(c, bool) or not isinstance(c, (int, float)) for c in val):
            raise TypeError(f"{dial}: expected 2 or 3 finite numbers in metres, got {val!r}")
        coords = tuple(float(c) for c in val)  # type: ignore[assignment]
    else:
        raise TypeError(f"{dial}: expected (dx, dz) or (dx, dy, dz) in metres, got {val!r}")
    if not all(math.isfinite(c) for c in coords):
        raise ValueError(f"{dial}: coordinates must be finite, got {val!r}")
    if len(coords) == 2:
        dx, dz = coords
        dy: float | None = None
    else:
        dx, dy, dz = coords
    if abs(dx) > 1.2 or abs(dz) > 1.5 or (dy is not None and abs(dy) > 1.5):
        raise ValueError(f"{dial}: offset {val!r} is outside reasonable seated reach")
    return dx, dy, dz


def validate_drink_dials(name: str, raw: dict[str, Any]) -> dict[str, Any]:
    out: dict[str, Any] = {}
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

    th = raw.get("table_height", None)
    if th is not None:
        if isinstance(th, bool) or not isinstance(th, (int, float)) or not math.isfinite(th):
            raise TypeError(f"table_height: expected a positive number in metres, got {th!r}")
        th_f = float(th)
        if not (0.25 <= th_f <= 1.50):
            raise ValueError(f"table_height: {th} m is outside 0.25 to 1.50 m")
        out["table_height"] = th_f
    else:
        out["table_height"] = None

    ca = raw.get("cup_at", None)
    out["cup_at"] = None if ca is None else _validate_rel_point("cup_at", ca)

    if name == "sit_pour":
        ja = raw.get("jug_at", None)
        out["jug_at"] = None if ja is None else _validate_rel_point("jug_at", ja)
        st = raw.get("steady", True)
        if not isinstance(st, bool):
            raise TypeError(f"steady: expected a bool (True or False), got {st!r}")
        out["steady"] = st

    return out


# ---------------------------------------------------------------------------------------------
# Shared seated-table geometry, lip estimation, and grip-targeted IK with table clearance
# ---------------------------------------------------------------------------------------------


def _resolve_table_height(h: Human, geom: dict[str, Any], d: dict[str, Any]) -> float:
    """Resolve table top height in metres (default 0.74 m scaled to the seat)."""
    raw_th = d.get("table_height")
    if raw_th is not None:
        return float(raw_th)
    seat_h = float(geom["seat_height"])
    if d.get("seat_height") is None and h.height >= 1.35:
        return 0.74
    return round(seat_h + 0.29 * min(1.0, seat_h / 0.45), 4)


def _default_table_near_z(s_idle0: Solver) -> float:
    """Near edge Z of a dining/tavern table in front of a seated person (at the knees)."""
    return 0.5 * (s_idle0.P["LeftLowerLeg"][2] + s_idle0.P["RightLowerLeg"][2])


def _default_drink_cup_rel(
    h: Human, geom: dict[str, Any], s_idle0: Solver, table_h: float, main: str
) -> tuple[float, float]:
    """Default `(dx, dz)` from `seat_point` placing the cup cleanly on the table top."""
    msx = h.sx[main]
    sc, h_cup, r_cup = _cup_dims(h)
    arm_len = h.g.length(f"{main}UpperArm") + h.g.length(f"{main}LowerArm")
    hand_len = h.g.length(f"{main}Hand")
    sh_x = abs(h.g.head[f"{main}UpperArm"][0])
    sx, _sy, sz = geom["seat_point"]
    knee_z = _default_table_near_z(s_idle0)
    sh_p = s_idle0.P[f"{main}UpperArm"]

    # Shoulder position under a natural ~13 deg forward reach lean.
    torso_h = max(0.20, sh_p[1] - s_idle0.P["Hips"][1])
    lean_rad = math.radians(13.0)
    sh_lean_z = sh_p[2] + torso_h * math.sin(lean_rad)
    sh_lean_y = sh_p[1] - torso_h * (1.0 - math.cos(lean_rad))

    default_dx = msx * max(0.08, min(0.24, 0.72 * sh_x))
    max_r = 0.90 * (arm_len + 0.50 * hand_len)
    dy_cup = sh_lean_y - (table_h + 0.55 * h_cup)
    dx_sh = (sx + default_dx + msx * r_cup) - sh_p[0]
    horiz_sq = max(0.04 * sc * sc, max_r * max_r - dy_cup * dy_cup - dx_sh * dx_sh)
    z_max_reach = sh_lean_z + math.sqrt(horiz_sq)

    z_target = knee_z + r_cup + 0.090 * sc
    z_min_table = knee_z + r_cup + 0.040 * sc
    z_cup = max(z_min_table, min(z_max_reach, z_target))
    return default_dx, z_cup - sz


def _default_pour_props_rel(
    h: Human, geom: dict[str, Any], s_idle0: Solver, table_h: float, main: str, off: str
) -> tuple[tuple[float, float], tuple[float, float]]:
    """Default `((cup_dx, cup_dz), (jug_dx, jug_dz))` relative to `seat_point` on the table top."""
    msx = h.sx[main]
    osx = h.sx[off]
    sc, _h_cup, _r_cup = _cup_dims(h)
    _, h_jug, r_jug, handle_r = _jug_dims(h)
    arm_len = h.g.length(f"{main}UpperArm") + h.g.length(f"{main}LowerArm")
    hand_len = h.g.length(f"{main}Hand")
    sh_x = abs(h.g.head[f"{main}UpperArm"][0])
    _sx, _sy, sz = geom["seat_point"]
    knee_z = _default_table_near_z(s_idle0)

    _, drink_dz = _default_drink_cup_rel(h, geom, s_idle0, table_h, main)
    z_drink = sz + drink_dz

    # Also ensure the jug can be lifted >= 21.5 cm above table_h before tipping (critical for a
    # pouring at a tall 0.74-0.79 m adult table) while keeping both props inside the table edge.
    sh_p = s_idle0.P[f"{main}UpperArm"]
    torso_h = max(0.20, sh_p[1] - s_idle0.P["Hips"][1])
    sh_lean_z = sh_p[2] + torso_h * math.sin(math.radians(15.0))
    sh_lean_y = sh_p[1] + 0.025 * sc  # with upward shoulder shrug when lifting high
    hoist_handle_y = table_h + max(0.220, 0.225 * sc) + 0.52 * h_jug
    dy_hoist = hoist_handle_y - sh_lean_y
    max_r = 0.94 * (arm_len + 0.50 * hand_len)
    if dy_hoist > 0.12 and max_r > dy_hoist + 0.03:
        z_max_hoist = sh_lean_z + math.sqrt(max(0.01, max_r * max_r - dy_hoist * dy_hoist))
        z_drink = min(z_drink, z_max_hoist)

    z_jug_min = knee_z + r_jug + 0.025 * sc
    z_jug = max(z_jug_min, z_drink - 0.010 * sc)
    z_cup = max(z_drink, z_jug)

    cup_dx = osx * max(0.04, min(0.11, 0.34 * sh_x))
    jug_dx = msx * max(0.12, min(0.26, 0.90 * sh_x))
    return (cup_dx, z_cup - sz), (jug_dx, z_jug - sz)


def _resolve_prop_pos(
    geom: dict[str, Any],
    table_h: float,
    rel: tuple[float, float | None, float] | None,
    default_dx: float,
    default_dz: float,
) -> V:
    """Convert a seat-point-relative `(dx, dy|None, dz)` dial into world `(x, y, z)` on/above table."""
    sx, sy, sz = geom["seat_point"]
    if rel is None:
        return (sx + default_dx, table_h, sz + default_dz)
    dx, dy, dz = rel
    y = table_h if dy is None else max(table_h, sy + dy)
    return (sx + dx, y, sz + dz)


def _estimate_rest_lips(h: Human) -> V:
    """Rest-pose lip center in asset space (accurate within ~2-7 mm across body shapes)."""
    g = h.g
    head_h = g.head["Head"]
    head_t = g.tail["Head"]
    if info(g.sk).get("person"):
        lip_y = 0.50 * head_h[1] + 0.50 * head_t[1]
        z_off = (0.045 * h.height + 0.053) if h.height >= 0.80 else (0.11 * h.height)
        lip_z = head_t[2] + z_off
        return (0.5 * (head_h[0] + head_t[0]), lip_y, lip_z)
    # Generic humanoid rig (Head.tail is crown top).
    lip_y = head_h[1] + 0.25 * (head_t[1] - head_h[1])
    lip_z = head_h[2] + 0.065 * h.height
    return (head_h[0], lip_y, lip_z)


def _cup_dims(h: Human) -> tuple[float, float, float]:
    """Return `(scale, cup_height, cup_radius)` scaled to the body."""
    sc = min(1.0, max(0.55, h.height / 1.48))
    return sc, 0.11 * sc, 0.040 * sc


def _cup_frame(tilt_deg: float) -> tuple[V, V]:
    """Return `(cup_up, cup_back)` for a cup tilted `tilt_deg` backward toward the drinker (`-Z`)."""
    rad = math.radians(tilt_deg)
    ct, st = math.cos(rad), math.sin(rad)
    return (0.0, ct, -st), (0.0, -st, -ct)


_FINGERS = ("Index", "Middle", "Ring", "Little")


def _hand_frame(g: Any, side: str) -> tuple[V, V, V, float, bool] | None:
    """Return `(u, d, z, hand_scale, mitten)` in rest pose for `side`, or `None` if no fingers."""
    if not g.has(f"{side}ThumbMetacarpal") or not g.has(f"{side}MiddleProximal"):
        return None
    mitten = not g.has(f"{side}IndexProximal")
    wrist = g.head[f"{side}Hand"]
    sign = 1.0 if side == "Right" else -1.0
    if mitten:
        d = norm(sub(g.head[f"{side}MiddleProximal"], wrist))
        tb = sub(g.head[f"{side}ThumbMetacarpal"], wrist)
        u = norm(perp(tb, d), fallback=UP)
        z = mul(norm(cross(u, d)), sign)
        u = mul(cross(d, z), sign)
        h_scale = length(sub(g.head[f"{side}MiddleProximal"], wrist)) / 0.111
        return u, d, z, h_scale, True
    base = [g.head[f"{side}{f}Proximal"] for f in _FINGERS]
    d = norm(sub(lerp(base[1], base[2], 0.5), wrist))
    z = mul(norm(cross(sub(base[0], base[3]), d)), sign)
    u = mul(cross(d, z), sign)
    h_scale = length(sub(base[1], wrist)) / 0.111
    return u, d, z, h_scale, False


def _cup_hand_world_q(g: Any, side: str, cup_up: V, cup_fwd: V, inward_deg: float = 22.0) -> Q | None:
    """Target world quaternion for `{side}Hand` gripping a cylinder with axis `cup_up`."""
    hf = _hand_frame(g, side)
    if hf is None:
        return None
    u0, d0, _z0, _hs, _m = hf
    sign = 1.0 if side == "Right" else -1.0
    cu = norm(cup_up)
    cf = norm(perp(cup_fwd, cu), fallback=FRONT)
    c_out = mul(norm(cross(cf, cu)), sign)
    rad_in = math.radians(inward_deg)
    d_w = norm(add(mul(cf, math.cos(rad_in)), mul(c_out, -math.sin(rad_in))))
    return q_frames(u0, d0, cu, d_w)


def _cup_grip_offsets(g: Any, side: str, h_cup: float, r_cup: float) -> tuple[float, float]:
    """Return `(grip_h_frac, radial_offset)` placing the palm cleanly beside the cup wall."""
    hf = _hand_frame(g, side)
    if hf is None:
        return 0.55, r_cup
    h_scale = hf[3]
    extra_out = min(0.011, max(0.0, (h_scale - 1.10) * 0.022))
    grip_h_f = 0.52 - min(0.04, max(0.0, (h_scale - 1.15) * 0.08))
    return grip_h_f, r_cup + extra_out


def _wrap_fingers_on_cylinder(
    h: Human,
    s: Solver,
    side: str,
    cyl_bot: V,
    cyl_up: V,
    cyl_fwd: V,
    cyl_r: float,
    cyl_h: float,
    *,
    wrap_blend: float = 1.0,
) -> None:
    """Close `{side}` finger and thumb bones around a cylinder: thumb on one side, fingers on the other."""
    if wrap_blend <= 1e-6:
        return
    g = h.g
    hf = _hand_frame(g, side)
    if hf is None:
        return
    u0, d0, z0, h_scale, mitten = hf
    sign = 1.0 if side == "Right" else -1.0
    cup_up = norm(cyl_up)
    cup_fwd = norm(perp(cyl_fwd, cup_up), fallback=FRONT)
    cup_out = mul(norm(cross(cup_fwd, cup_up)), sign)

    q_h = s.W[f"{side}Hand"]
    z_palm = norm(q_rot(q_h, z0))
    d_palm = norm(q_rot(q_h, d0))

    def wrap_chain(
        bones: list[str],
        az_sign: float,
        r_tgt: float,
        h_targets: list[float],
        use_swing: bool,
        max_step_deg: tuple[float, float, float],
    ) -> None:
        q_par = q_h
        p_cur = s.head_if_placed(bones[0])
        prev_dir = d_palm if az_sign > 0 else norm(add(mul(d_palm, 0.35), mul(z_palm, 0.70)))
        for j, bn in enumerate(bones):
            b_len = g.length(bn)
            rel = sub(p_cur, cyl_bot)
            h_cur = dot(rel, cup_up)
            rv = sub(rel, mul(cup_up, h_cur))
            rho = length(rv)
            e_r = cup_out if rho < 1e-6 else mul(rv, 1.0 / rho)
            e_t = mul(cross(cup_up, e_r), az_sign * sign)

            h_next = h_targets[j]
            dh = max(-0.65 * b_len, min(0.65 * b_len, h_next - h_cur))
            l_horiz = math.sqrt(max(1e-8, b_len * b_len - dh * dh))

            if rho > r_tgt + l_horiz - 1e-5:
                radial_step = min(l_horiz * 0.85, rho - r_tgt)
                tan_step = math.sqrt(max(0.0, l_horiz * l_horiz - radial_step * radial_step))
                rv_next = add(mul(e_r, rho - radial_step), mul(e_t, tan_step))
            elif rho + l_horiz < r_tgt + 1e-5:
                radial_step = min(l_horiz * 0.85, r_tgt - rho)
                tan_step = math.sqrt(max(0.0, l_horiz * l_horiz - radial_step * radial_step))
                rv_next = add(mul(e_r, rho + radial_step), mul(e_t, tan_step))
            else:
                cos_dphi = (rho * rho + r_tgt * r_tgt - l_horiz * l_horiz) / max(1e-9, 2.0 * rho * r_tgt)
                cos_dphi = max(-1.0, min(1.0, cos_dphi))
                dphi = math.acos(cos_dphi)
                rv_next = add(mul(e_r, r_tgt * math.cos(dphi)), mul(e_t, r_tgt * math.sin(dphi)))

            p_next = add(cyl_bot, add(mul(cup_up, h_cur + dh), rv_next))
            dir_w = norm(sub(p_next, p_cur))

            ang_rad = math.acos(max(-1.0, min(1.0, dot(prev_dir, dir_w))))
            cap_rad = math.radians(max_step_deg[j])
            if ang_rad > cap_rad and ang_rad > 1e-6:
                axis_b = norm(cross(prev_dir, dir_w), fallback=cup_up)
                dir_w = norm(q_rot(q_axis(axis_b, max_step_deg[j]), prev_dir))

            if use_swing:
                cur_vec_w = q_rot(q_par, g.vec(bn))
                q_w_full = q_norm(q_mul(q_swing(cur_vec_w, dir_w), q_par))
            else:
                q_w_full = q_frames(u0, g.vec(bn), cup_up, dir_w)
            q_loc_full = q_norm(q_mul(q_conj(q_par), q_w_full))
            q_loc = q_slerp(QI, q_loc_full, wrap_blend)
            s.place(bn, q_loc)
            q_par = s.W[bn]
            p_cur = s.tip(bn)
            prev_dir = norm(q_rot(q_par, g.vec(bn)))

    # Keep pad proportional to hand scale, always <= 9.5 mm so every fingertip stays within 1.5 cm.
    pad_f = min(0.0095, max(0.006, 0.0080 * h_scale))
    digits = ("Middle",) if mitten else _FINGERS
    h0s = [
        dot(sub(s.head_if_placed(f"{side}{dig}Proximal"), cyl_bot), cup_up)
        for dig in digits
        if g.has(f"{side}{dig}Proximal")
    ]
    max_h0 = max(h0s) if h0s else 0.5 * cyl_h
    uniform_drop = max(0.0, max_h0 - 0.94 * cyl_h)
    caps_f = (68.0, 68.0, 52.0) if (h_scale > 1.25 or mitten) else (78.0, 82.0, 65.0)
    for dig in digits:
        bones = [f"{side}{dig}{seg}" for seg in ("Proximal", "Intermediate", "Distal")]
        if not all(g.has(b) for b in bones):
            continue
        p0 = s.head_if_placed(bones[0])
        h0 = dot(sub(p0, cyl_bot), cup_up)
        h_goal = max(0.01 * cyl_h, min(0.95 * cyl_h, h0 - uniform_drop))
        h_tgts = [_mix(h0, h_goal, frac) for frac in (0.45, 0.80, 1.0)]
        wrap_chain(bones, +1.0, cyl_r + pad_f, h_tgts, use_swing=False, max_step_deg=caps_f)

    t_bones = [f"{side}Thumb{seg}" for seg in ("Metacarpal", "Proximal", "Distal")]
    if all(g.has(b) for b in t_bones):
        p0 = s.head_if_placed(t_bones[0])
        h0 = dot(sub(p0, cyl_bot), cup_up)
        h_goal = max(0.25 * cyl_h, min(0.84 * cyl_h, h0 + 0.05 * cyl_h))
        h_tgts = [_mix(h0, h_goal, frac) for frac in (0.45, 0.80, 1.0)]
        pad_t = min(0.0110, pad_f + 0.0015)
        wrap_chain(t_bones, -1.0, cyl_r + pad_t, h_tgts, use_swing=True, max_step_deg=(62.0, 58.0, 48.0))


def _solve_hand_grip_ik(
    h: Human,
    s: Solver,
    side: str,
    grip_target: V,
    *,
    pole: V,
    palm: V,
    table_h: float | None = None,
    min_elbow_clear: float = 0.020,
    min_wrist_clear: float = 0.015,
    pronate: float = 0.0,
    shrug: float = 0.0,
    curl: float = 45.0,
    reach: float = 0.988,
    hand_q: Q | None = None,
    hand_q_blend: float = 0.0,
) -> V:
    """Solve two-bone arm IK so `hand_grip_point(h, s, side)` lands on `grip_target`.

    When `table_h` is given, raises the elbow pole if needed so neither wrist nor elbow dips
    below the table top. When `hand_q` is given, slerps `{side}Hand` toward `hand_q` inside the
    loop so the palm grip still lands accurately after wrist orientation.
    """
    sx = h.sx[side]
    shoulder = s.head_if_placed(f"{side}UpperArm")
    hand_len = h.g.length(f"{side}Hand")
    to_sh = norm(sub(shoulder, grip_target), fallback=(sx * 0.2, 0.1, -1.0))
    wrist_tgt = add(grip_target, mul(to_sh, 0.52 * hand_len))
    if table_h is not None and wrist_tgt[1] < table_h + min_wrist_clear:
        wrist_tgt = (wrist_tgt[0], table_h + min_wrist_clear, wrist_tgt[2])

    cur_pole = pole
    iters = 6 if (hand_q is not None and hand_q_blend > 1e-6) else 4
    for _ in range(iters):
        solve_arm_ik(
            h, s, side, wrist_tgt,
            pole=cur_pole, palm=palm, pronate=pronate, shrug=shrug, curl=curl, reach=reach,
        )
        # If the elbow dips below table clearance, raise the pole's Y component smoothly.
        if table_h is not None:
            elb_y = s.P[f"{side}LowerArm"][1]
            if elb_y < table_h + min_elbow_clear:
                for py_try in (0.15, 0.45, 0.80, 1.25):
                    try_pole = (cur_pole[0], max(cur_pole[1], py_try), cur_pole[2])
                    solve_arm_ik(
                        h, s, side, wrist_tgt,
                        pole=try_pole, palm=palm, pronate=pronate, shrug=shrug, curl=curl, reach=reach,
                    )
                    cur_pole = try_pole
                    if s.P[f"{side}LowerArm"][1] >= table_h + min_elbow_clear:
                        break
        if hand_q is not None and hand_q_blend > 1e-6:
            q_cur = s.W[f"{side}Hand"]
            s.set_world(f"{side}Hand", q_slerp(q_cur, hand_q, hand_q_blend))
        got = tuple(hand_grip_point(h, s, side))
        err = sub(grip_target, got)
        if length(err) < 4e-4:
            break
        nxt = add(wrist_tgt, err)
        if table_h is not None and nxt[1] < table_h + min_wrist_clear:
            nxt = (nxt[0], table_h + min_wrist_clear, nxt[2])
        wrist_tgt = nxt

    return tuple(hand_grip_point(h, s, side))


_LEAN_PELVIS_SHARE = 0.45
_LEAN_SPINE_SHARE = 0.55


def _compute_reach_lean(
    h: Human,
    c: HumanClips,
    geom: dict[str, Any],
    sb: dict[str, Any],
    s_idle0: Solver,
    side: str,
    target: V,
) -> tuple[float, float]:
    """Return `(total_back_lean_deg, spine_yaw)` scaled continuously with reach distance.

    Total forward back lean is split `_LEAN_PELVIS_SHARE` on `Hips` and `_LEAN_SPINE_SHARE`
    across the spine so the trunk hinges forward naturally (~10-15 deg at the default cup and
    jug, and more when they stand far out) rather than reaching with the arm and dipping the head.
    """
    arm_len = h.g.length(f"{side}UpperArm") + h.g.length(f"{side}LowerArm")
    hand_len = h.g.length(f"{side}Hand")
    arm_reach = arm_len + 0.50 * hand_len
    max_comfort = arm_reach * 0.97

    # Continuous forward back lean scaled to reach ratio from the resting seated shoulder.
    sh0 = s_idle0.P[f"{side}UpperArm"]
    r_ratio = length(sub(target, sh0)) / max(arm_reach, 1e-4)
    start_lean = max(6.0, min(36.0, 12.2 + 24.0 * (r_ratio - 1.07)))

    # Yaw torso gently toward target X if target crosses toward midline or far side.
    sh_x0 = h.g.head[f"{side}UpperArm"][0]
    dx_from_sh = target[0] - sh_x0
    yaw = max(-14.0, min(14.0, -dx_from_sh * 22.0))

    best_lean = start_lean
    best_dist = float("inf")
    shrug_est = max(0.0, min(34.0, (target[1] - sh0[1] - 0.02) * 100.0))
    sx_s = h.sx[side]
    lean_try = start_lean
    while lean_try <= 36.0 + 1e-6:
        s_test = Solver(h.g)
        h.torso(
            s_test,
            {
                "pelvis": sb["pelvis_off"],
                "pelvis_rot": (sb["pelvis_rot"][0] + _LEAN_PELVIS_SHARE * lean_try, 0.0, 0.0),
                "spine": (sb["spine"][0] + _LEAN_SPINE_SHARE * lean_try, yaw, 0.0),
                "neck": (sb["neck"][0] - 0.68 * lean_try + 1.5, -0.5 * yaw, 0.0),
            },
        )
        s_test.place(f"{side}Shoulder", q_axis(FRONT, sx_s * shrug_est))
        sh_p = s_test.head_if_placed(f"{side}UpperArm")
        dist = length(sub(target, sh_p))
        if dist < best_dist - 1e-5:
            best_dist = dist
            best_lean = lean_try
        if dist <= max_comfort:
            break
        lean_try += 1.0
    return best_lean, yaw


def _blend_arm_bones(s_dst: Solver, s_a: Solver, s_b: Solver, side: str, u: float) -> None:
    """Slerp local rotations of `side` arm chain from `s_a` to `s_b` into `s_dst`."""
    for bn in (f"{side}Shoulder", f"{side}UpperArm", f"{side}LowerArm", f"{side}Hand"):
        s_dst.place(bn, q_slerp(s_a.L[bn], s_b.L[bn], u))


# ---------------------------------------------------------------------------------------------
# 10a. sit_drink (~3.0 s, one-shot chaining from & back to sit_idle)
# ---------------------------------------------------------------------------------------------


def _make_sit_drink(
    h: Human, c: HumanClips, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    geom = _seat_geometry(h, d)
    sb = _seated_base_params(h, c, geom)
    table_h = _resolve_table_height(h, geom, d)
    sp = d["speed"]
    main, off = c.main, c.off
    msx = h.sx[main]
    sc, h_cup, r_cup = _cup_dims(h)

    # Measure exact sit_idle(0.0) reference hand position and rest lip point.
    s_idle0 = _solve_seated_frame(
        h, c, geom,
        pelvis_off=sb["pelvis_off"],
        pelvis_rot=sb["pelvis_rot"],
        spine=sb["spine"],
        neck=sb["neck"],
        hand_thigh_blend=1.0,
        foot_dangle=sb["foot_dangle"],
    )
    idle_grip = tuple(hand_grip_point(h, s_idle0, main))
    lip_rest = _estimate_rest_lips(h)

    # Default cup stands cleanly on the table top, in front of the drinking hand and past the knees.
    default_dx, default_dz = _default_drink_cup_rel(h, geom, s_idle0, table_h, main)
    cup_base = _resolve_prop_pos(geom, table_h, d.get("cup_at"), default_dx, default_dz)
    grip_h_f, grip_r = _cup_grip_offsets(h.g, main, h_cup, r_cup)
    cup_grip_table = (cup_base[0] + msx * grip_r, cup_base[1] + grip_h_f * h_cup, cup_base[2])

    # Exact duration and event keys aligned to the 24 fps keyframe grid.
    T = round(3.0 / math.sqrt(sp), 6)
    n = max(2, int(round(T * KEYS_PER_SECOND)))
    k_lift = max(2, min(n - 6, int(round(0.25 * n))))
    k_drink = max(k_lift + 3, min(n - 4, int(round(0.48 * n))))
    k_sip_end = max(k_drink + 2, min(n - 3, int(round(0.60 * n))))
    k_set = max(k_sip_end + 3, min(n - 2, int(round(0.78 * n))))

    f_clear = max(0.06, 0.44 * (k_lift / n))
    f_lift = k_lift / n
    f_drink = k_drink / n
    f_sip_end = k_sip_end / n
    f_set = k_set / n
    f_retract = min(0.94, f_set + 0.46 * (1.0 - f_set))

    lift_t = round(T * f_lift, 6)
    drink_t = round(T * f_drink, 6)
    set_t = round(T * f_set, 6)

    # Clearance waypoint: strictly above table_height and behind the table's near edge.
    table_near_z = min(cup_base[2] - 0.08 * sc, idle_grip[2] + 0.04 * sc)
    clear_z = min(idle_grip[2] + 0.01 * sc, table_near_z - 0.01 * sc)
    clear_y = max(table_h + 0.070 * sc, idle_grip[1] + 0.085 * sc)
    clear_x = idle_grip[0] + msx * 0.035 * sc
    clear_pt = (clear_x, clear_y, clear_z)

    # Adaptive torso lean scaled continuously with reach distance (~10-15 deg at default cup).
    reach_lean, reach_yaw = _compute_reach_lean(h, c, geom, sb, s_idle0, main, cup_grip_table)
    # Minimum forward lean keeping both Hips->Neck chord and UpperChest strictly >= 0 deg
    # (never leaning backward) through reach, lift, and drink across all body proportions.
    hp0, np0 = s_idle0.P["Hips"], s_idle0.P["Neck"]
    rest_chord_deg = math.degrees(math.atan2(np0[2] - hp0[2], np0[1] - hp0[1]))
    upright_min = max(4.0, (2.2 - rest_chord_deg) / 0.72)
    clear_lean = max(upright_min, 0.55 * reach_lean)
    drink_lean = max(upright_min, 0.48 * reach_lean)
    sip_lean = max(upright_min, 0.42 * reach_lean)

    pr0 = sb["pelvis_rot"]
    sp0 = sb["spine"]
    nk0 = sb["neck"]

    body_pts = [
        (0.00, {"pr": pr0, "sp": sp0, "nk": nk0}),
        (f_clear, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * clear_lean, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * clear_lean, 0.35 * reach_yaw, 0.0),
            "nk": (nk0[0] + 1.0 - 0.55 * clear_lean, -0.15 * reach_yaw, 0.0),
        }),
        (f_lift, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * reach_lean, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * reach_lean, reach_yaw, 0.0),
            "nk": (nk0[0] + 2.0 - 0.68 * reach_lean, -0.35 * reach_yaw, 0.0),
        }),
        (f_drink, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * drink_lean, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * drink_lean, 0.0, 0.0),
            "nk": (nk0[0] - 11.5 - 0.72 * drink_lean, 0.0, 0.0),
        }),
        (f_sip_end, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * sip_lean, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * sip_lean, 0.0, 0.0),
            "nk": (nk0[0] - 14.5 - 0.72 * sip_lean, 0.0, 0.0),
        }),
        (f_set, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * reach_lean, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * reach_lean, reach_yaw, 0.0),
            "nk": (nk0[0] + 2.0 - 0.68 * reach_lean, -0.35 * reach_yaw, 0.0),
        }),
        (f_retract, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * clear_lean, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * clear_lean, 0.35 * reach_yaw, 0.0),
            "nk": (nk0[0] + 1.0 - 0.55 * clear_lean, -0.15 * reach_yaw, 0.0),
        }),
        (1.00, {"pr": pr0, "sp": sp0, "nk": nk0}),
    ]

    # Pre-solve exact drink-lip cup bottom at f_drink and f_sip_end so interpolation is smooth.
    def _cup_at_lips(f_sample: float, tilt_deg: float) -> V:
        bst = _track(body_pts, f_sample)
        s_tmp = Solver(h.g)
        h.torso(s_tmp, {"pelvis": sb["pelvis_off"], "pelvis_rot": bst["pr"], "spine": bst["sp"], "neck": bst["nk"]})
        lip_w = s_tmp.where("Head", lip_rest)
        cup_up, cup_back = _cup_frame(tilt_deg)
        rim_tgt = add(lip_w, (0.0, -0.002 * sc, 0.006 * sc))
        return sub(sub(rim_tgt, mul(cup_up, h_cup)), mul(cup_back, r_cup))

    cup_bot_drink = _cup_at_lips(f_drink, 36.0)
    cup_bot_sip_end = _cup_at_lips(f_sip_end, 42.0)

    # Record cup_path per evaluated frame (keyed by quantized time) so extras.cup_path matches keys.
    cup_path_by_t: dict[float, list[float]] = {}

    def at_drink(t: float) -> Solver:
        f = max(0.0, min(1.0, t / T))
        tq = round(t, 6)

        # Exact sit_idle(0.0) at boundaries t = 0 and t = T.
        if f <= 1e-6 or f >= 1.0 - 1e-6:
            cup_path_by_t[tq] = [round(cup_base[0], 4), round(cup_base[1], 4), round(cup_base[2], 4)]
            return _solve_seated_frame(
                h, c, geom,
                pelvis_off=sb["pelvis_off"],
                pelvis_rot=pr0,
                spine=sp0,
                neck=nk0,
                hand_thigh_blend=1.0,
                foot_dangle=sb["foot_dangle"],
            )

        bst = _track(body_pts, f)
        s = _solve_seated_frame(
            h, c, geom,
            pelvis_off=sb["pelvis_off"],
            pelvis_rot=bst["pr"],
            spine=bst["sp"],
            neck=bst["nk"],
            hand_thigh_blend=1.0,
            foot_dangle=sb["foot_dangle"],
        )

        # Determine cup pose, hand grip target, pole, palm, wrist/finger wrap, and blend weight.
        over_table = False
        holding = False
        tilt_deg = 0.0
        cup_bot = cup_base
        blend_from_idle = 1.0
        hand_q_blend = 0.0
        wrap_blend = 0.0

        if f < f_clear:
            u = smoother(f / f_clear)
            blend_from_idle = smooth(min(1.0, f / (0.65 * f_clear)))
            # Rise vertically first while staying behind table edge.
            grip_tgt = (
                _mix(idle_grip[0], clear_pt[0], u),
                _mix(idle_grip[1], clear_pt[1], u),
                _mix(idle_grip[2], clear_pt[2], u),
            )
            pole = (msx * 0.58, -0.55, _mix(-0.75, -0.55, u))
            palm = norm((-msx * 0.85, _mix(-0.55, 0.0, u), 0.15))
        elif f <= f_lift:
            over_table = True
            u = smoother((f - f_clear) / max(1e-6, f_lift - f_clear))
            # Sweep forward strictly above table_height onto the cup's side grip.
            arc_y = 0.025 * sc * math.sin(math.pi * u)
            grip_tgt = (
                _mix(clear_pt[0], cup_grip_table[0], u),
                max(table_h + grip_h_f * h_cup, _mix(clear_pt[1], cup_grip_table[1], u) + arc_y),
                _mix(clear_pt[2], cup_grip_table[2], u),
            )
            pole = (msx * 0.58, -0.58, -0.52)
            palm = norm((-msx * 0.88, 0.02, -0.32))
            hand_q_blend = smooth(min(1.0, u / 0.78))
            wrap_blend = smooth(max(0.0, (u - 0.52) / 0.48))
            holding = (f >= f_lift - 1e-6)
        elif f < f_drink:
            over_table = True
            holding = True
            hand_q_blend = 1.0
            wrap_blend = 1.0
            u = smoother((f - f_lift) / max(1e-6, f_drink - f_lift))
            tilt_deg = 36.0 * (max(0.0, u) ** 1.35)
            cup_up, _ = _cup_frame(tilt_deg)
            arc_y = 0.032 * sc * math.sin(math.pi * u)
            arc_z = 0.020 * sc * math.sin(math.pi * u)
            cup_bot = (
                _mix(cup_base[0], cup_bot_drink[0], u),
                max(table_h, _mix(cup_base[1], cup_bot_drink[1], u) + arc_y),
                _mix(cup_base[2], cup_bot_drink[2], u) + arc_z,
            )
            grip_tgt = add(add(cup_bot, mul(cup_up, grip_h_f * h_cup)), (msx * grip_r, 0.0, 0.0))
            pole = (msx * _mix(0.58, 0.65, u), _mix(-0.58, -0.62, u), _mix(-0.52, -0.45, u))
            palm = norm((-msx * 0.88, -0.18 * u, -0.30))
        elif f <= f_sip_end:
            over_table = True
            holding = True
            hand_q_blend = 1.0
            wrap_blend = 1.0
            u = smoother((f - f_drink) / max(1e-6, f_sip_end - f_drink))
            tilt_deg = _mix(36.0, 42.0, u)
            cup_up, cup_back = _cup_frame(tilt_deg)
            # Track live posed lip position directly so rim stays within millimetres throughout sip.
            lip_w = s.where("Head", lip_rest)
            rim_tgt = add(lip_w, (0.0, -0.002 * sc, 0.006 * sc))
            cup_bot = sub(sub(rim_tgt, mul(cup_up, h_cup)), mul(cup_back, r_cup))
            cup_bot = (cup_bot[0], max(table_h, cup_bot[1]), cup_bot[2])
            grip_tgt = add(add(cup_bot, mul(cup_up, grip_h_f * h_cup)), (msx * grip_r, 0.0, 0.0))
            pole = (msx * 0.65, -0.62, -0.45)
            palm = norm((-msx * 0.86, -0.22, -0.28))
        elif f < f_set:
            over_table = True
            holding = True
            hand_q_blend = 1.0
            wrap_blend = 1.0
            u = smoother((f - f_sip_end) / max(1e-6, f_set - f_sip_end))
            tilt_deg = 42.0 * (max(0.0, 1.0 - u) ** 1.35)
            cup_up, _ = _cup_frame(tilt_deg)
            arc_y = 0.032 * sc * math.sin(math.pi * u)
            arc_z = 0.020 * sc * math.sin(math.pi * u)
            cup_bot = (
                _mix(cup_bot_sip_end[0], cup_base[0], u),
                max(table_h, _mix(cup_bot_sip_end[1], cup_base[1], u) + arc_y),
                _mix(cup_bot_sip_end[2], cup_base[2], u) + arc_z,
            )
            grip_tgt = add(add(cup_bot, mul(cup_up, grip_h_f * h_cup)), (msx * grip_r, 0.0, 0.0))
            pole = (msx * _mix(0.65, 0.58, u), _mix(-0.62, -0.58, u), _mix(-0.45, -0.52, u))
            palm = norm((-msx * 0.88, -0.20 * (1.0 - u), -0.30))
        elif f <= f_retract:
            over_table = True
            u = smoother((f - f_set) / max(1e-6, f_retract - f_set))
            arc_y = 0.025 * sc * math.sin(math.pi * u)
            grip_tgt = (
                _mix(cup_grip_table[0], clear_pt[0], u),
                max(table_h + grip_h_f * h_cup, _mix(cup_grip_table[1], clear_pt[1], u) + arc_y),
                _mix(cup_grip_table[2], clear_pt[2], u),
            )
            pole = (msx * 0.58, -0.58, -0.52)
            palm = norm((-msx * 0.88, 0.02, -0.32))
            wrap_blend = 1.0 - smooth(min(1.0, u / 0.48))
            hand_q_blend = 1.0 - smooth(max(0.0, (u - 0.22) / 0.78))
            holding = (f <= f_set + 1e-6)
        else:
            u = smoother((f - f_retract) / max(1e-6, 1.0 - f_retract))
            blend_from_idle = smooth(min(1.0, (1.0 - f) / max(1e-6, 0.65 * (1.0 - f_retract))))
            grip_tgt = (
                _mix(clear_pt[0], idle_grip[0], u),
                _mix(clear_pt[1], idle_grip[1], u),
                _mix(clear_pt[2], idle_grip[2], u),
            )
            pole = (msx * 0.58, -0.55, _mix(-0.55, -0.75, u))
            palm = norm((-msx * 0.85, _mix(0.0, -0.55, u), 0.15))

        cup_up_cur, cup_back_cur = _cup_frame(tilt_deg)
        cup_fwd_cur = mul(cup_back_cur, -1.0)
        hand_q_tgt = _cup_hand_world_q(h.g, main, cup_up_cur, cup_fwd_cur) if hand_q_blend > 1e-6 else None

        if blend_from_idle < 1.0 - 1e-6:
            s_ik = _solve_seated_frame(
                h, c, geom,
                pelvis_off=sb["pelvis_off"],
                pelvis_rot=bst["pr"],
                spine=bst["sp"],
                neck=bst["nk"],
                hand_thigh_blend=1.0,
                foot_dangle=sb["foot_dangle"],
            )
            _solve_hand_grip_ik(
                h, s_ik, main, grip_tgt,
                pole=pole, palm=palm,
                table_h=table_h if over_table else None,
                curl=45.0 if holding else 20.0,
                hand_q=hand_q_tgt,
                hand_q_blend=hand_q_blend,
            )
            _blend_arm_bones(s, s, s_ik, main, blend_from_idle)
        else:
            got = _solve_hand_grip_ik(
                h, s, main, grip_tgt,
                pole=pole, palm=palm,
                table_h=table_h if over_table else None,
                curl=48.0 if holding else 20.0,
                hand_q=hand_q_tgt,
                hand_q_blend=hand_q_blend,
            )
            # While carried in air (strictly between lift and set_down), tie cup_bot to reached grip.
            if holding and f_lift + 1e-6 < f < f_set - 1e-6:
                actual_bot = sub(sub(got, mul(cup_up_cur, grip_h_f * h_cup)), (msx * grip_r, 0.0, 0.0))
                cup_bot = (actual_bot[0], max(table_h, actual_bot[1]), actual_bot[2])
            if wrap_blend > 1e-6:
                _wrap_fingers_on_cylinder(
                    h, s, main, cup_bot, cup_up_cur, cup_fwd_cur, r_cup, h_cup, wrap_blend=wrap_blend
                )

        cup_path_by_t[tq] = [round(cup_bot[0], 4), round(cup_bot[1], 4), round(cup_bot[2], 4)]
        return s

    def finalize_extras(times: list[float], _solvers: list[Solver]) -> dict[str, Any]:
        path = []
        for tm in times:
            tq = round(tm, 6)
            path.append(cup_path_by_t.get(tq, [round(cup_base[0], 4), round(cup_base[1], 4), round(cup_base[2], 4)]))
        return {"cup_path": path}

    extras: dict[str, Any] = {
        "seat_point": geom["seat_point"],
        "events": {"lift": lift_t, "drink": drink_t, "set_down": set_t},
        "_grip_sides": (main,),
        "_finalize": finalize_extras,
    }
    return T, False, at_drink, extras


def _jug_dims(h: Human) -> tuple[float, float, float, float]:
    """Return `(scale, jug_height, jug_radius, handle_radius)` scaled to the body."""
    sc = min(1.0, max(0.55, h.height / 1.48))
    r_jug = 0.058 * sc
    return sc, 0.22 * sc, r_jug, r_jug + 0.025 * sc


def _jug_offsets(
    h_jug: float,
    r_jug: float,
    handle_r: float,
    sc: float,
    to_cup: V,
    tilt_axis: V,
    tilt_deg: float,
) -> tuple[V, V]:
    """Return `(handle_offset, spout_offset)` from jug bottom center at `tilt_deg` toward `to_cup`."""
    q_j = q_axis(tilt_axis, tilt_deg)
    j_up = q_rot(q_j, UP)
    j_fwd = q_rot(q_j, to_cup)
    handle_off = sub(mul(j_up, 0.52 * h_jug), mul(j_fwd, handle_r))
    spout_off = add(mul(j_up, h_jug), mul(j_fwd, r_jug + 0.015 * sc))
    return handle_off, spout_off


# ---------------------------------------------------------------------------------------------
# 10b. sit_pour (~3.5 s, one-shot chaining from & back to sit_idle)
# ---------------------------------------------------------------------------------------------


def _make_sit_pour(
    h: Human, c: HumanClips, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    geom = _seat_geometry(h, d)
    sb = _seated_base_params(h, c, geom)
    table_h = _resolve_table_height(h, geom, d)
    sp = d["speed"]
    main, off = c.main, c.off
    msx = h.sx[main]
    osx = h.sx[off]
    sc, h_cup, r_cup = _cup_dims(h)
    _, h_jug, r_jug, handle_r = _jug_dims(h)

    # Exact sit_idle(0.0) reference hand positions for both hands.
    s_idle0 = _solve_seated_frame(
        h, c, geom,
        pelvis_off=sb["pelvis_off"],
        pelvis_rot=sb["pelvis_rot"],
        spine=sb["spine"],
        neck=sb["neck"],
        hand_thigh_blend=1.0,
        foot_dangle=sb["foot_dangle"],
    )
    idle_grip_main = tuple(hand_grip_point(h, s_idle0, main))
    idle_grip_off = tuple(hand_grip_point(h, s_idle0, off))

    # Default cup slightly toward off-hand side; jug on handed side beside it, both on the table top.
    (default_cup_dx, default_cup_dz), (default_jug_dx, default_jug_dz) = _default_pour_props_rel(
        h, geom, s_idle0, table_h, main, off
    )

    cup_base = _resolve_prop_pos(geom, table_h, d.get("cup_at"), default_cup_dx, default_cup_dz)
    jug_base = _resolve_prop_pos(geom, table_h, d.get("jug_at"), default_jug_dx, default_jug_dz)

    # Horizontal pour direction from jug toward cup, and tilt axis tipping +Y toward to_cup.
    to_cup = norm((cup_base[0] - jug_base[0], 0.0, cup_base[2] - jug_base[2]), fallback=(-msx, 0.0, 0.0))
    tilt_axis = norm(cross(UP, to_cup), fallback=(0.0, 0.0, msx))

    h_off0, _ = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, 0.0)
    jug_grip_table = add(jug_base, h_off0)
    # Off hand steadies the cup from the side away from the jug (+to_cup).
    cup_steady = add(cup_base, add((0.0, 0.50 * h_cup, 0.0), mul(to_cup, r_cup)))

    # Target spout hovering cleanly above the cup rim during steep 68-88 deg pour, high enough
    # that the jug bottom rises >= 20 cm above table_height BEFORE tipping (and stays >= 20 cm).
    h_off_ps, s_off_ps = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, POUR_TILT_START_DEG)
    h_off_pe, s_off_pe = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, POUR_TILT_PEAK_DEG)
    min_rise = max(0.240, 0.245 * sc)
    spout_rise = max(h_cup + 0.125 * sc, min_rise + max(0.0, s_off_ps[1]))
    spout_tgt = (
        cup_base[0] - 0.015 * sc * to_cup[0],
        cup_base[1] + spout_rise,
        cup_base[2] - 0.015 * sc * to_cup[2],
    )
    jug_bot_ps = sub(spout_tgt, s_off_ps)
    jug_bot_ps = (jug_bot_ps[0], max(table_h + min_rise, jug_bot_ps[1]), jug_bot_ps[2])
    jug_bot_pe = sub(spout_tgt, s_off_pe)
    jug_bot_pe = (jug_bot_pe[0], max(table_h + min_rise, jug_bot_pe[1]), jug_bot_pe[2])
    jug_grip_ps = add(jug_bot_ps, h_off_ps)
    jug_grip_pe = add(jug_bot_pe, h_off_pe)

    # Upright hoist waypoint: lift jug >= 22 cm vertically BEFORE tipping into the pour.
    hoist_tilt = 8.0
    h_off_hoist, _ = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, hoist_tilt)
    sh_y0 = s_idle0.P[f"{main}UpperArm"][1]
    hoist_z_pull = 0.065 * sc if (table_h + min_rise > sh_y0 + 0.14) else 0.0
    jug_bot_hoist = (
        _mix(jug_base[0], jug_bot_ps[0], 0.55),
        max(table_h + min_rise, jug_bot_ps[1]),
        _mix(jug_base[2], jug_bot_ps[2], 0.55) - hoist_z_pull,
    )
    jug_grip_hoist = add(jug_bot_hoist, h_off_hoist)

    # Exact duration (~3.5 s) and 4 event keys aligned to the 24 fps grid.
    T = round(3.5 / math.sqrt(sp), 6)
    n = max(2, int(round(T * KEYS_PER_SECOND)))
    k_lift = max(2, min(n - 10, int(round(0.18 * n))))
    k_hoist = max(k_lift + 3, min(n - 8, int(round(0.30 * n))))
    k_ps = max(k_hoist + 3, min(n - 6, int(round(0.40 * n))))
    k_pe = max(k_ps + 3, min(n - 4, int(round(0.64 * n))))
    k_set = max(k_pe + 3, min(n - 2, int(round(0.80 * n))))

    f_clear = max(0.05, 0.45 * (k_lift / n))
    f_lift = k_lift / n
    f_hoist = k_hoist / n
    f_ps = k_ps / n
    f_pe = k_pe / n
    f_set = k_set / n
    f_retract = min(0.95, f_set + 0.48 * (1.0 - f_set))
    f_off_retract = min(f_retract, f_pe + 0.50 * (f_set - f_pe))

    lift_t = round(T * f_lift, 6)
    ps_t = round(T * f_ps, 6)
    pe_t = round(T * f_pe, 6)
    set_t = round(T * f_set, 6)

    # Clearance waypoints strictly above table_height and behind table edge.
    table_near_z = min(min(cup_base[2], jug_base[2]) - 0.08 * sc, max(idle_grip_main[2], idle_grip_off[2]) + 0.04 * sc)
    clear_main = (
        idle_grip_main[0] + msx * 0.04 * sc,
        max(table_h + 0.075 * sc, idle_grip_main[1] + 0.085 * sc),
        min(idle_grip_main[2] + 0.01 * sc, table_near_z - 0.01 * sc),
    )
    clear_off = (
        idle_grip_off[0] + osx * 0.03 * sc,
        max(table_h + 0.070 * sc, idle_grip_off[1] + 0.085 * sc),
        min(idle_grip_off[2] + 0.01 * sc, table_near_z - 0.01 * sc),
    )

    steady = bool(d.get("steady", True))
    # Adaptive torso lean scaled continuously with reach distance (~10-15 deg at default jug/cup).
    lean_jug, yaw_jug = _compute_reach_lean(h, c, geom, sb, s_idle0, main, jug_grip_table)
    lean_hoist, _ = _compute_reach_lean(h, c, geom, sb, s_idle0, main, jug_grip_hoist)
    lean_pour_ps, yaw_pour = _compute_reach_lean(h, c, geom, sb, s_idle0, main, jug_grip_ps)
    lean_pour_pe, _ = _compute_reach_lean(h, c, geom, sb, s_idle0, main, jug_grip_pe)
    lean_pour = max(lean_hoist, lean_pour_ps, lean_pour_pe)
    if steady:
        lean_cup, _ = _compute_reach_lean(h, c, geom, sb, s_idle0, off, cup_steady)
        reach_lean_table = max(lean_jug, lean_cup)
        reach_lean_pour = max(lean_pour, lean_cup)
        pour_yaw = max(-8.0, min(8.0, 0.45 * yaw_pour))
        table_yaw = max(-10.0, min(10.0, 0.50 * yaw_jug))
    else:
        reach_lean_table = lean_jug
        reach_lean_pour = lean_pour
        pour_yaw = max(-12.0, min(12.0, 0.65 * yaw_pour))
        table_yaw = max(-12.0, min(12.0, 0.65 * yaw_jug))

    hp0, np0 = s_idle0.P["Hips"], s_idle0.P["Neck"]
    rest_chord_deg = math.degrees(math.atan2(np0[2] - hp0[2], np0[1] - hp0[1]))
    upright_min = max(4.0, (2.2 - rest_chord_deg) / 0.72)
    clear_lean_p = max(upright_min, 0.55 * reach_lean_table)

    pr0 = sb["pelvis_rot"]
    sp0 = sb["spine"]
    nk0 = sb["neck"]

    body_pts = [
        (0.00, {"pr": pr0, "sp": sp0, "nk": nk0}),
        (f_clear, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * clear_lean_p, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * clear_lean_p, 0.35 * table_yaw, 0.0),
            "nk": (nk0[0] + 1.5 - 0.55 * clear_lean_p, -0.15 * table_yaw, 0.0),
        }),
        (f_lift, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * reach_lean_table, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * reach_lean_table, table_yaw, 0.0),
            "nk": (nk0[0] + 2.5 - 0.68 * reach_lean_table, -0.35 * table_yaw, 0.0),
        }),
        (f_hoist, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * reach_lean_pour, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * reach_lean_pour, pour_yaw, -1.0 * msx),
            "nk": (nk0[0] + 3.0 - 0.68 * reach_lean_pour, -0.35 * pour_yaw + 1.5 * osx, 0.0),
        }),
        (f_ps, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * reach_lean_pour, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * reach_lean_pour, pour_yaw, -2.0 * msx),
            "nk": (nk0[0] + 3.5 - 0.68 * reach_lean_pour, -0.35 * pour_yaw + 3.0 * osx, 0.0),
        }),
        (f_pe, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * reach_lean_pour, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * reach_lean_pour, pour_yaw, -2.5 * msx),
            "nk": (nk0[0] + 4.0 - 0.68 * reach_lean_pour, -0.35 * pour_yaw + 3.5 * osx, 0.0),
        }),
        (f_set, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * reach_lean_table, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * reach_lean_table, table_yaw, 0.0),
            "nk": (nk0[0] + 2.5 - 0.68 * reach_lean_table, -0.35 * table_yaw, 0.0),
        }),
        (f_retract, {
            "pr": (pr0[0] + _LEAN_PELVIS_SHARE * clear_lean_p, 0.0, 0.0),
            "sp": (sp0[0] + _LEAN_SPINE_SHARE * clear_lean_p, 0.35 * table_yaw, 0.0),
            "nk": (nk0[0] + 1.5 - 0.55 * clear_lean_p, -0.15 * table_yaw, 0.0),
        }),
        (1.00, {"pr": pr0, "sp": sp0, "nk": nk0}),
    ]

    jug_path_by_t: dict[float, list[float]] = {}

    def at_pour(t: float) -> Solver:
        f = max(0.0, min(1.0, t / T))
        tq = round(t, 6)

        if f <= 1e-6 or f >= 1.0 - 1e-6:
            jug_path_by_t[tq] = [round(jug_base[0], 4), round(jug_base[1], 4), round(jug_base[2], 4)]
            return _solve_seated_frame(
                h, c, geom,
                pelvis_off=sb["pelvis_off"],
                pelvis_rot=pr0,
                spine=sp0,
                neck=nk0,
                hand_thigh_blend=1.0,
                foot_dangle=sb["foot_dangle"],
            )

        bst = _track(body_pts, f)
        s = _solve_seated_frame(
            h, c, geom,
            pelvis_off=sb["pelvis_off"],
            pelvis_rot=bst["pr"],
            spine=bst["sp"],
            neck=bst["nk"],
            hand_thigh_blend=1.0,
            foot_dangle=sb["foot_dangle"],
        )

        # --- Main (pouring) hand and jug trajectory ---
        over_table_m = False
        holding_jug = False
        tilt_deg = 0.0
        jug_bot = jug_base
        blend_m = 1.0
        wrap_m = 0.0
        hand_q_blend_m = 0.0

        if f < f_clear:
            u = smoother(f / f_clear)
            blend_m = smooth(min(1.0, f / (0.65 * f_clear)))
            grip_m = lerp(idle_grip_main, clear_main, u)
            pole_m = (msx * 0.60, -0.52, _mix(-0.75, -0.52, u))
            palm_m = norm((-msx * 0.85, _mix(-0.55, 0.0, u), 0.15))
        elif f <= f_lift:
            over_table_m = True
            u = smoother((f - f_clear) / max(1e-6, f_lift - f_clear))
            arc_y = 0.025 * sc * math.sin(math.pi * u)
            grip_m = (
                _mix(clear_main[0], jug_grip_table[0], u),
                max(table_h + 0.45 * h_jug, _mix(clear_main[1], jug_grip_table[1], u) + arc_y),
                _mix(clear_main[2], jug_grip_table[2], u),
            )
            pole_m = (msx * 0.62, -0.52, -0.50)
            palm_m = norm((-msx * 0.92, 0.0, 0.22))
            hand_q_blend_m = smooth(min(1.0, u / 0.78))
            wrap_m = smooth(max(0.0, (u - 0.52) / 0.48))
            holding_jug = (f >= f_lift - 1e-6)
        elif f < f_hoist:
            over_table_m = True
            holding_jug = True
            hand_q_blend_m = 1.0
            wrap_m = 1.0
            u = smoother((f - f_lift) / max(1e-6, f_hoist - f_lift))
            tilt_deg = hoist_tilt * u
            h_off, _ = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, tilt_deg)
            jug_bot = (
                _mix(jug_base[0], jug_bot_hoist[0], u),
                max(table_h, _mix(jug_base[1], jug_bot_hoist[1], u)),
                _mix(jug_base[2], jug_bot_hoist[2], u),
            )
            grip_m = add(jug_bot, h_off)
            pole_m = (msx * _mix(0.62, 0.72, u), _mix(-0.52, -0.22, u), _mix(-0.50, -0.44, u))
            palm_m = norm((-msx * _mix(0.92, 0.75, u), -0.25 * u, 0.20))
        elif f < f_ps:
            over_table_m = True
            holding_jug = True
            hand_q_blend_m = 1.0
            wrap_m = 1.0
            u = smoother((f - f_hoist) / max(1e-6, f_ps - f_hoist))
            tilt_deg = _mix(hoist_tilt, POUR_TILT_START_DEG, u)
            h_off, _ = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, tilt_deg)
            jug_bot = (
                _mix(jug_bot_hoist[0], jug_bot_ps[0], u),
                max(table_h + min_rise, _mix(jug_bot_hoist[1], jug_bot_ps[1], u)),
                _mix(jug_bot_hoist[2], jug_bot_ps[2], u),
            )
            grip_m = add(jug_bot, h_off)
            pole_m = (msx * _mix(0.72, 0.80, u), _mix(-0.22, -0.05, u), _mix(-0.44, -0.38, u))
            palm_m = norm((-msx * _mix(0.75, 0.35, u), _mix(-0.25, -0.90, u), 0.18))
        elif f <= f_pe:
            over_table_m = True
            holding_jug = True
            hand_q_blend_m = 1.0
            wrap_m = 1.0
            u = smoother((f - f_ps) / max(1e-6, f_pe - f_ps))
            tilt_deg = _mix(POUR_TILT_START_DEG, POUR_TILT_PEAK_DEG, u)
            h_off, s_off = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, tilt_deg)
            jug_bot = sub(spout_tgt, s_off)
            jug_bot = (jug_bot[0], max(table_h, jug_bot[1]), jug_bot[2])
            grip_m = add(jug_bot, h_off)
            pole_m = (msx * 0.84, _mix(-0.05, 0.18, u), -0.36)
            palm_m = norm((-msx * _mix(0.35, 0.08, u), -0.96, 0.15))
        elif f < f_set:
            over_table_m = True
            holding_jug = True
            hand_q_blend_m = 1.0
            wrap_m = 1.0
            u = smoother((f - f_pe) / max(1e-6, f_set - f_pe))
            tilt_deg = POUR_TILT_PEAK_DEG * (max(0.0, 1.0 - u) ** 1.25)
            h_off, _ = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, tilt_deg)
            arc_y = 0.035 * sc * math.sin(math.pi * u)
            jug_bot = (
                _mix(jug_bot_pe[0], jug_base[0], u),
                max(table_h, _mix(jug_bot_pe[1], jug_base[1], u) + arc_y),
                _mix(jug_bot_pe[2], jug_base[2], u),
            )
            grip_m = add(jug_bot, h_off)
            pole_m = (msx * _mix(0.84, 0.62, u), _mix(0.18, -0.52, u), _mix(-0.36, -0.50, u))
            palm_m = norm((-msx * _mix(0.08, 0.90, u), -0.92 * (1.0 - u), 0.18))
        elif f <= f_retract:
            over_table_m = True
            u = smoother((f - f_set) / max(1e-6, f_retract - f_set))
            arc_y = 0.025 * sc * math.sin(math.pi * u)
            grip_m = (
                _mix(jug_grip_table[0], clear_main[0], u),
                max(table_h + 0.45 * h_jug, _mix(jug_grip_table[1], clear_main[1], u) + arc_y),
                _mix(jug_grip_table[2], clear_main[2], u),
            )
            pole_m = (msx * 0.62, -0.52, -0.50)
            palm_m = norm((-msx * 0.92, 0.0, 0.22))
            wrap_m = 1.0 - smooth(min(1.0, u / 0.48))
            hand_q_blend_m = 1.0 - smooth(max(0.0, (u - 0.22) / 0.78))
            holding_jug = (f <= f_set + 1e-6)
        else:
            u = smoother((f - f_retract) / max(1e-6, 1.0 - f_retract))
            blend_m = smooth(min(1.0, (1.0 - f) / max(1e-6, 0.65 * (1.0 - f_retract))))
            grip_m = lerp(clear_main, idle_grip_main, u)
            pole_m = (msx * 0.60, -0.52, _mix(-0.52, -0.75, u))
            palm_m = norm((-msx * 0.85, _mix(0.0, -0.55, u), 0.15))

        # Jug local frame at current tilt_deg for wrist alignment & handle wrap.
        q_jug = q_axis(tilt_axis, tilt_deg)
        j_up = q_rot(q_jug, UP)
        j_fwd = q_rot(q_jug, to_cup)
        # Tangent perpendicular to jug handle (-j_fwd is outward handle side):
        sign_m = 1.0 if main == "Right" else -1.0
        j_tan = norm(mul(cross(j_up, mul(j_fwd, -1.0)), sign_m), fallback=FRONT)
        hand_q_m = _cup_hand_world_q(h.g, main, j_up, j_tan, inward_deg=18.0) if hand_q_blend_m > 1e-6 else None

        # Solve main arm (natural upward shoulder shrug when lifting above shoulder height)
        sh_y_cur = s.head_if_placed(f"{main}UpperArm")[1]
        shrug_m = max(0.0, min(34.0, (grip_m[1] - sh_y_cur - 0.02) * 100.0)) if holding_jug else 0.0
        reach_m = 0.994 if (holding_jug and grip_m[1] > sh_y_cur + 0.14) else 0.988
        if blend_m < 1.0 - 1e-6:
            s_ik_m = _solve_seated_frame(
                h, c, geom,
                pelvis_off=sb["pelvis_off"],
                pelvis_rot=bst["pr"],
                spine=bst["sp"],
                neck=bst["nk"],
                hand_thigh_blend=1.0,
                foot_dangle=sb["foot_dangle"],
            )
            _solve_hand_grip_ik(
                h, s_ik_m, main, grip_m,
                pole=pole_m, palm=palm_m,
                table_h=table_h if over_table_m else None,
                shrug=shrug_m,
                curl=52.0 if holding_jug else 20.0,
                reach=reach_m,
                hand_q=hand_q_m,
                hand_q_blend=hand_q_blend_m,
            )
            _blend_arm_bones(s, s, s_ik_m, main, blend_m)
        else:
            got_m = _solve_hand_grip_ik(
                h, s, main, grip_m,
                pole=pole_m, palm=palm_m,
                table_h=table_h if over_table_m else None,
                shrug=shrug_m,
                curl=52.0 if holding_jug else 20.0,
                reach=reach_m,
                hand_q=hand_q_m,
                hand_q_blend=hand_q_blend_m,
            )
            if holding_jug and f_lift + 1e-6 < f < f_set - 1e-6:
                h_off, _ = _jug_offsets(h_jug, r_jug, handle_r, sc, to_cup, tilt_axis, tilt_deg)
                actual_bot = sub(got_m, h_off)
                jug_bot = (actual_bot[0], max(table_h, actual_bot[1]), actual_bot[2])
            if wrap_m > 1e-6:
                # Wrap fingers around a handle-centered cylinder tied to the reached grip so approach/release stay clear.
                hf_m = _hand_frame(h.g, main)
                hs_m = hf_m[3] if hf_m else 1.0
                handle_cyl_r = max(0.030 * sc, 0.036 * hs_m)
                handle_cyl_h = max(0.56 * h_jug, 0.11 * hs_m)
                handle_center = add(got_m, mul(j_fwd, handle_cyl_r))
                handle_bot = sub(handle_center, mul(j_up, 0.50 * handle_cyl_h))
                _wrap_fingers_on_cylinder(
                    h, s, main, handle_bot, j_up, j_tan, handle_cyl_r, handle_cyl_h, wrap_blend=wrap_m
                )

        # --- Off (cup-steadying) hand trajectory (only when steady=True; else rests on thigh) ---
        if steady:
            over_table_o = False
            steadying = False
            blend_o = 1.0
            wrap_o = 0.0
            hand_q_blend_o = 0.0
            if f < f_clear:
                u = smoother(f / f_clear)
                blend_o = smooth(min(1.0, f / (0.65 * f_clear)))
                grip_o = lerp(idle_grip_off, clear_off, u)
                pole_o = (osx * 0.56, -0.58, _mix(-0.75, -0.55, u))
                palm_o = norm((-osx * 0.85, _mix(-0.55, -0.10, u), 0.15))
            elif f <= f_lift:
                over_table_o = True
                u = smoother((f - f_clear) / max(1e-6, f_lift - f_clear))
                arc_y = 0.022 * sc * math.sin(math.pi * u)
                grip_o = (
                    _mix(clear_off[0], cup_steady[0], u),
                    max(table_h + 0.50 * h_cup, _mix(clear_off[1], cup_steady[1], u) + arc_y),
                    _mix(clear_off[2], cup_steady[2], u),
                )
                pole_o = (osx * 0.58, -0.60, -0.52)
                palm_o = norm((-osx * 0.90, -0.10, 0.25))
                hand_q_blend_o = smooth(min(1.0, u / 0.78))
                wrap_o = smooth(max(0.0, (u - 0.52) / 0.48))
                steadying = (f >= f_lift - 1e-6)
            elif f <= f_pe:
                over_table_o = True
                steadying = True
                hand_q_blend_o = 1.0
                wrap_o = 1.0
                grip_o = cup_steady
                pole_o = (osx * 0.58, -0.60, -0.52)
                palm_o = norm((-osx * 0.90, -0.10, 0.25))
            elif f <= f_off_retract:
                over_table_o = True
                u = smoother((f - f_pe) / max(1e-6, f_off_retract - f_pe))
                arc_y = 0.022 * sc * math.sin(math.pi * u)
                grip_o = (
                    _mix(cup_steady[0], clear_off[0], u),
                    max(table_h + 0.50 * h_cup, _mix(cup_steady[1], clear_off[1], u) + arc_y),
                    _mix(cup_steady[2], clear_off[2], u),
                )
                pole_o = (osx * 0.58, -0.60, -0.52)
                palm_o = norm((-osx * 0.90, -0.10, 0.25))
                wrap_o = 1.0 - smooth(min(1.0, u / 0.48))
                hand_q_blend_o = 1.0 - smooth(max(0.0, (u - 0.22) / 0.78))
            else:
                u = smoother((f - f_off_retract) / max(1e-6, 1.0 - f_off_retract))
                blend_o = smooth(min(1.0, (1.0 - f) / max(1e-6, 0.65 * (1.0 - f_off_retract))))
                grip_o = lerp(clear_off, idle_grip_off, u)
                pole_o = (osx * 0.56, -0.58, _mix(-0.55, -0.75, u))
                palm_o = norm((-osx * 0.85, _mix(-0.10, -0.55, u), 0.15))

            hand_q_o = _cup_hand_world_q(h.g, off, UP, FRONT) if hand_q_blend_o > 1e-6 else None
            if blend_o < 1.0 - 1e-6:
                s_ik_o = _solve_seated_frame(
                    h, c, geom,
                    pelvis_off=sb["pelvis_off"],
                    pelvis_rot=bst["pr"],
                    spine=bst["sp"],
                    neck=bst["nk"],
                    hand_thigh_blend=1.0,
                    foot_dangle=sb["foot_dangle"],
                )
                _solve_hand_grip_ik(
                    h, s_ik_o, off, grip_o,
                    pole=pole_o, palm=palm_o,
                    table_h=table_h if over_table_o else None,
                    curl=40.0 if steadying else 20.0,
                    hand_q=hand_q_o,
                    hand_q_blend=hand_q_blend_o,
                )
                _blend_arm_bones(s, s, s_ik_o, off, blend_o)
            else:
                _solve_hand_grip_ik(
                    h, s, off, grip_o,
                    pole=pole_o, palm=palm_o,
                    table_h=table_h if over_table_o else None,
                    curl=40.0 if steadying else 20.0,
                    hand_q=hand_q_o,
                    hand_q_blend=hand_q_blend_o,
                )
                if wrap_o > 1e-6:
                    _wrap_fingers_on_cylinder(
                        h, s, off, cup_base, UP, FRONT, r_cup, h_cup, wrap_blend=wrap_o
                    )

        jug_path_by_t[tq] = [round(jug_bot[0], 4), round(jug_bot[1], 4), round(jug_bot[2], 4)]
        return s

    def finalize_extras(times: list[float], _solvers: list[Solver]) -> dict[str, Any]:
        path = []
        cup_pt = [round(cup_base[0], 4), round(cup_base[1], 4), round(cup_base[2], 4)]
        cup_path = [list(cup_pt) for _ in times]
        for tm in times:
            tq = round(tm, 6)
            path.append(jug_path_by_t.get(tq, [round(jug_base[0], 4), round(jug_base[1], 4), round(jug_base[2], 4)]))
        return {"jug_path": path, "cup_path": cup_path}

    extras: dict[str, Any] = {
        "seat_point": geom["seat_point"],
        "events": {"lift": lift_t, "pour_start": ps_t, "pour_end": pe_t, "set_down": set_t},
        "_grip_sides": ("Left", "Right") if steady else (main,),
        "_finalize": finalize_extras,
    }
    return T, False, at_pour, extras


def make_drink_clip(
    h: Human, c: HumanClips, name: str, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    if name == "sit_drink":
        return _make_sit_drink(h, c, d)
    if name == "sit_pour":
        return _make_sit_pour(h, c, d)
    raise ValueError(f"unknown drink clip {name!r}")
