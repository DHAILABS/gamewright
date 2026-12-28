"""Slice 70 item 9: pushing and being pushed (shove, pushed, pushed_down, push_walk)."""

from __future__ import annotations

import math
from typing import Any, Callable

from meshwright._people_clips import solve_arm_ik
from meshwright._rig_clips import Human, HumanClips, Solver, _arm, _blend, _mix, _track
from meshwright._rig_math import (
    FRONT,
    LEFT,
    QI,
    UP,
    Q,
    V,
    add,
    euler,
    lerp,
    mul,
    norm,
    q_axis,
    q_rot,
    smooth,
    smoother,
    sub,
)

PUSH_CLIPS = ("shove", "pushed", "pushed_down", "push_walk")
PUSH_DIRECTIONS = ("front", "back", "left", "right")
SHOVE_DIALS = ("force",)
PUSHED_DIALS = ("force", "direction")
PUSH_WALK_DIALS = ("effort",)


def push_extra_dials_for(name: str) -> tuple[str, ...]:
    if name == "shove":
        return SHOVE_DIALS
    if name in ("pushed", "pushed_down"):
        return PUSHED_DIALS
    if name == "push_walk":
        return PUSH_WALK_DIALS
    return ()


def validate_push_dials(name: str, raw: dict[str, Any]) -> dict[str, Any]:
    out: dict[str, Any] = {}
    if name in ("shove", "pushed", "pushed_down"):
        default_force = 0.7 if name == "pushed_down" else 0.5
        f = raw.get("force", default_force)
        if isinstance(f, bool) or not isinstance(f, (int, float)) or not math.isfinite(f):
            raise TypeError(f"force: expected a number from 0 to 1, got {f!r}")
        ff = float(f)
        if not (0.0 <= ff <= 1.0):
            raise ValueError(f"force: {f} is outside 0 to 1")
        out["force"] = ff
    if name in ("pushed", "pushed_down"):
        dr = raw.get("direction", "front")
        if dr not in PUSH_DIRECTIONS:
            raise ValueError(f"direction: expected one of {', '.join(PUSH_DIRECTIONS)}, got {dr!r}")
        out["direction"] = dr
    if name == "push_walk":
        ef = raw.get("effort", 0.7)
        if isinstance(ef, bool) or not isinstance(ef, (int, float)) or not math.isfinite(ef):
            raise TypeError(f"effort: expected a number from 0 to 1, got {ef!r}")
        eff = float(ef)
        if not (0.0 <= eff <= 1.0):
            raise ValueError(f"effort: {ef} is outside 0 to 1")
        out["effort"] = eff
    return out


def _step_foot(
    h: Human,
    side: str,
    p0: tuple[float, float],
    p1: tuple[float, float],
    u: float,
    lift_h: float,
    yaw: float = 0.0,
) -> tuple[V, Q, Q]:
    """Step cleanly from ground offset p0=(dx0,dz0) to p1=(dx1,dz1) over u in [0, 1] with ZERO slide.

    Lifts vertically above FOOT_DOWN_M before moving horizontally, and descends vertically onto p1.
    """
    if u <= 0.0:
        return h.foot_on_ground(side, p0[1], 0.0, yaw=yaw, lift=0.0, dx=p0[0])
    if u >= 1.0:
        return h.foot_on_ground(side, p1[1], 0.0, yaw=yaw, lift=0.0, dx=p1[0])
    if u < 0.18:
        lu = smooth(u / 0.18)
        return h.foot_on_ground(side, p0[1], 0.0, yaw=yaw, lift=lift_h * lu, dx=p0[0])
    if u > 0.82:
        lu = 1.0 - smooth((u - 0.82) / 0.18)
        return h.foot_on_ground(side, p1[1], 0.0, yaw=yaw, lift=lift_h * lu, dx=p1[0])
    mu = smoother((u - 0.18) / 0.64)
    dx = _mix(p0[0], p1[0], mu)
    dz = _mix(p0[1], p1[1], mu)
    lift = lift_h * (1.0 + 0.35 * math.sin(math.pi * mu))
    pitch = 4.0 * math.sin(2.0 * math.pi * mu)
    return h.foot_on_ground(side, dz, pitch, yaw=yaw, lift=lift, dx=dx)


def _clamp_pelvis_y(h: Human, k: dict[str, Any], reach: float = 0.985) -> dict[str, Any]:
    """Lower pelvis Y just enough if any IK foot would exceed leg reach (accounting for root move)."""
    rx, ry, rz = k.get("root", (0.0, 0.0, 0.0))
    px, py, pz = k.get("pelvis", (0.0, 0.0, 0.0))
    k_world = dict(k)
    k_world["pelvis"] = (px + rx, py + ry, pz + rz)
    m = h.max_pelvis_y(k_world, reach=reach)
    if math.isfinite(m) and (py + ry) > m - 0.002 * h.leg:
        k = dict(k)
        k["pelvis"] = (px, m - ry - 0.002 * h.leg, pz)
    return k


# ---------------------------------------------------------------------------------------------
# 1. shove: step in, hands to chest/shoulder height, extend arms hard, recover
# ---------------------------------------------------------------------------------------------


def _make_shove(
    h: Human, c: HumanClips, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    from meshwright._rig_clips import KEYS_PER_SECOND

    L, H, w, sp = h.leg, h.height, c.w, d["speed"]
    force = float(d["force"])
    main, off = c.main, c.off
    msx = h.sx[main]
    osx = h.sx[off]
    sh_x = max(0.11 * H, abs(h.g.head["LeftUpperArm"][0]) * 0.90)
    chest_z_pad = 0.022 * w * H + 0.0024 * h.arm_clear * (H / 1.65)
    bust_x_pad = 0.0020 * h.arm_clear * (H / 1.65)

    T = round((1.22 + 0.24 * force) / (sp ** 0.5) * (1.0 + 0.10 * w), 6)
    n = max(2, int(round(T * KEYS_PER_SECOND)))
    k_contact = max(1, min(n - 2, int(round(0.36 * n))))
    contact_f = k_contact / n
    contact_t = round(T * contact_f, 6)

    step_z = (0.28 + 0.22 * force) * L
    lift_h = max(0.055 * L, 0.048)
    pel_fwd = (0.20 + 0.16 * force) * L
    lean_deg = 16.0 + 18.0 * force

    # Hand targets at chest/shoulder height, driving forward hard with the leaning trunk.
    hand_y_ready = 0.72 * H
    hand_y_push = (0.74 + 0.02 * force) * H
    z_gather = 0.15 * H + chest_z_pad
    z_contact = pel_fwd + (0.24 + 0.05 * force) * H + chest_z_pad
    z_extend = z_contact + (0.14 + 0.11 * force) * H
    hand_x_half = sh_x * 0.78 + bust_x_pad

    b = c.base()
    idle_y = b["pelvis"][1]

    def at_shove(t: float) -> Solver:
        f = max(0.0, min(1.0, t / T))
        # Main foot steps decisively forward in [0.04, 0.28], stays planted during shove, steps back in [0.68, 0.94].
        if f < 0.04:
            main_ft = h.foot_on_ground(main, 0.0, 0.0)
        elif f <= 0.28:
            main_ft = _step_foot(h, main, (0.0, 0.0), (msx * 0.02 * L, step_z), (f - 0.04) / 0.24, lift_h, yaw=msx * 4.0)
        elif f < 0.68:
            main_ft = h.foot_on_ground(main, step_z, 0.0, yaw=msx * 4.0, dx=msx * 0.02 * L)
        elif f <= 0.94:
            main_ft = _step_foot(h, main, (msx * 0.02 * L, step_z), (0.0, 0.0), (f - 0.68) / 0.26, lift_h, yaw=msx * 4.0 * (1.0 - (f - 0.68) / 0.26))
        else:
            main_ft = h.foot_on_ground(main, 0.0, 0.0)

        # Back (off) leg stays planted and drives from the ball/toes as pelvis lunges forward (straight driving leg, no squat!).
        ext_f = min(0.60, contact_f + 0.18)
        hold_f = min(0.68, ext_f + 0.08)
        off_pitch = _track(
            [(0.00, 0.0), (0.18, 4.0), (contact_f, 18.0 + 12.0 * force), (ext_f, 24.0 + 16.0 * force), (hold_f, 18.0 + 12.0 * force), (0.82, 0.0), (1.00, 0.0)],
            f,
        )
        if off_pitch > 0.5:
            off_ft = h.foot_on_ground(off, 0.0, off_pitch, pivot="ball", toe_pitch=0.0)
        else:
            off_ft = h.foot_on_ground(off, 0.0, 0.0)

        # Torso & pelvis trajectory: lunge forward over lead leg with straight driving back leg and strong forward lean.
        st_pts = [
            (0.00, {"px": 0.0, "py": idle_y, "pz": 0.0, "pr": (0.0, 0.0, 0.0), "sp": b["spine"], "nk": b["neck"], "arm_k": 0.0, "hy": hand_y_ready, "hz": z_gather}),
            (0.16, {"px": 0.01 * osx * L, "py": idle_y - 0.01 * L, "pz": 0.28 * pel_fwd, "pr": (4.0, 5.0 * msx, 0.0), "sp": (6.0 + c.slump * 0.3, 6.0 * msx, 0.0), "nk": (-5.0, -4.0 * msx, 0.0), "arm_k": 0.85, "hy": hand_y_ready, "hz": z_gather + 0.18 * pel_fwd}),
            (contact_f, {"px": 0.0, "py": idle_y - (0.018 + 0.018 * force) * L, "pz": 0.78 * pel_fwd, "pr": (lean_deg * 0.48, -3.0 * msx, 0.0), "sp": (lean_deg * 0.52, -3.0 * msx, 0.0), "nk": (-lean_deg * 0.72, 2.0 * msx, 0.0), "arm_k": 1.0, "hy": hand_y_push, "hz": z_contact}),
            (ext_f, {"px": 0.0, "py": idle_y - (0.022 + 0.022 * force) * L, "pz": pel_fwd, "pr": (lean_deg * 0.54, -4.0 * msx, 0.0), "sp": (lean_deg * 0.58, -4.0 * msx, 0.0), "nk": (-lean_deg * 0.78, 3.0 * msx, 0.0), "arm_k": 1.0, "hy": hand_y_push + 0.01 * H, "hz": z_extend}),
            (hold_f, {"px": 0.0, "py": idle_y - (0.018 + 0.018 * force) * L, "pz": 0.86 * pel_fwd, "pr": (lean_deg * 0.44, -3.0 * msx, 0.0), "sp": (lean_deg * 0.48, -3.0 * msx, 0.0), "nk": (-lean_deg * 0.65, 2.0 * msx, 0.0), "arm_k": 0.95, "hy": hand_y_push, "hz": z_extend - 0.02 * H}),
            (0.86, {"px": 0.0, "py": idle_y - 0.010 * L, "pz": 0.14 * pel_fwd, "pr": (1.5, 0.0, 0.0), "sp": (b["spine"][0] + 2.0, 0.0, 0.0), "nk": b["neck"], "arm_k": 0.18, "hy": hand_y_ready - 0.12 * H, "hz": z_gather}),
            (1.00, {"px": 0.0, "py": idle_y, "pz": 0.0, "pr": (0.0, 0.0, 0.0), "sp": b["spine"], "nk": b["neck"], "arm_k": 0.0, "hy": hand_y_ready - 0.18 * H, "hz": z_gather}),
        ]
        st = _track(st_pts, f)
        k = _clamp_pelvis_y(h, {
            "pelvis": (st["px"], st["py"], st["pz"]),
            "pelvis_rot": st["pr"],
            "spine": st["sp"],
            "neck": st["nk"],
            "feet": {main: main_ft, off: off_ft},
        }, reach=0.992)
        s = Solver(h.g)
        h.torso(s, k)
        h.stance(s, k)

        # Blend arms smoothly from idle hang into hard two-handed shove IK and back to idle hang.
        arm_k = st["arm_k"]
        if arm_k <= 0.02:
            for side in h.sides:
                h.arm(s, side, **c.hang)
        else:
            s_idle = Solver(h.g)
            h.torso(s_idle, k)
            for side in h.sides:
                h.arm(s_idle, side, **c.hang)
            for side in h.sides:
                sx = h.sx[side]
                w_idle = s_idle.P[f"{side}Hand"]
                w_push = (sx * hand_x_half, st["hy"], st["hz"])
                tgt = lerp(w_idle, w_push, arm_k)
                palm_dir = norm(lerp((-sx, 0.0, 0.0), FRONT, arm_k), fallback=FRONT)
                solve_arm_ik(
                    h, s, side, tgt,
                    pole=(sx * 0.72, -0.45, -0.52),
                    palm=palm_dir,
                    reach=0.992,
                )
        return s

    extras: dict[str, Any] = {
        "events": {"contact": contact_t},
        "_grip_sides": ("Left", "Right"),
    }
    return T, False, at_shove, extras


# ---------------------------------------------------------------------------------------------
# 2. pushed: snap back, stagger 1-3 steps (zero slide), recover to exact idle key 0
# ---------------------------------------------------------------------------------------------


def _make_pushed(
    h: Human, c: HumanClips, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    L, H, w, e, sp = h.leg, h.height, c.w, c.e, d["speed"]
    force = float(d["force"])
    direction = str(d["direction"])
    travel = bool(d["travel"])

    # Push direction -> stagger goes the opposite way.
    dir_map: dict[str, tuple[float, float]] = {
        "front": (0.0, -1.0),
        "back": (0.0, 1.0),
        "left": (-1.0, 0.0),
        "right": (1.0, 0.0),
    }
    dx_u, dz_u = dir_map[direction]

    # 1, 2, or 3 stagger steps depending on force, scaled to leg length.
    if force < 0.30:
        n_steps = 1
        total_dist = (0.26 + 0.65 * force) * L
    elif force < 0.72:
        n_steps = 2
        total_dist = (0.50 + 0.68 * force) * L
    else:
        n_steps = 3
        total_dist = (0.64 + 0.80 * force) * L

    disp_x = round(dx_u * total_dist, 4)
    disp_z = round(dz_u * total_dist, 4)
    T = round((1.15 + 0.30 * n_steps + 0.14 * force) / (sp ** 0.5) * (1.0 + 0.10 * w), 6)
    lift_h = max(0.055 * L, 0.048)

    # First stepping foot: for side pushes, step the foot on the stagger side first (never crossing legs!).
    if direction == "left":
        first_side = "Right"
    elif direction == "right":
        first_side = "Left"
    else:
        first_side = c.main
    second_side = "Left" if first_side == "Right" else "Right"

    # Build step schedule: list of (side, t_start, t_end, p0_world, p1_world)
    # In travel=True: feet progress monotonically from 0 to total_dist in world space while Root follows.
    # In travel=False: feet step cleanly out onto fixed ground spots, catch balance, and step cleanly back
    # to rest (0, 0) so every planted foot has 0.000 m slide and the clip stays in place.
    step_end_f = 0.68 if n_steps == 3 else (0.62 if n_steps == 2 else 0.52)
    step_start_f = 0.08
    steps_sched: list[tuple[str, float, float, tuple[float, float], tuple[float, float]]] = []
    root_pts: list[tuple[float, tuple[float, float]]] = [(0.0, (0.0, 0.0))]

    if travel:
        # Advance feet alternating along (dx_u, dz_u), finishing with both feet at (disp_x, disp_z).
        cur = {"Left": (0.0, 0.0), "Right": (0.0, 0.0)}
        # Step fractions of total_dist for n_steps + 1 final bring-together step.
        n_moves = n_steps + 1
        span_f = step_end_f - step_start_f
        for idx in range(n_moves):
            side = first_side if (idx % 2 == 0) else second_side
            f0 = step_start_f + span_f * (idx / n_moves)
            f1 = step_start_f + span_f * ((idx + 0.88) / n_moves)
            frac = 1.0 if idx >= n_moves - 2 else (idx + 1.0) / n_steps
            frac = min(1.0, frac)
            nxt = (dx_u * total_dist * frac, dz_u * total_dist * frac)
            steps_sched.append((side, f0, f1, cur[side], nxt))
            cur[side] = nxt
            mid_root = (
                0.5 * (cur["Left"][0] + cur["Right"][0]),
                0.5 * (cur["Left"][1] + cur["Right"][1]),
            )
            root_pts.append((f1, mid_root))
        root_pts.append((1.0, (disp_x, disp_z)))
    else:
        # In-place stagger steps: step out cleanly, alternate catch steps (for n_steps >= 2), then step back to rest.
        step_reach = min(0.28 * L, (0.16 + 0.14 * force) * L)
        cur = {"Left": (0.0, 0.0), "Right": (0.0, 0.0)}
        if n_steps == 1:
            # 1 step out and step back to idle rest.
            p_out = (dx_u * step_reach, dz_u * step_reach)
            steps_sched.append((first_side, 0.08, 0.30, (0.0, 0.0), p_out))
            steps_sched.append((first_side, 0.56, 0.82, p_out, (0.0, 0.0)))
        elif n_steps == 2:
            # Step 1: first foot catches back; Step 2: second foot joins partway; then both return cleanly.
            p1 = (dx_u * step_reach, dz_u * step_reach)
            p2 = (dx_u * step_reach * 0.55, dz_u * step_reach * 0.55)
            steps_sched.append((first_side, 0.07, 0.25, (0.0, 0.0), p1))
            steps_sched.append((second_side, 0.27, 0.44, (0.0, 0.0), p2))
            steps_sched.append((second_side, 0.52, 0.69, p2, (0.0, 0.0)))
            steps_sched.append((first_side, 0.71, 0.88, p1, (0.0, 0.0)))
        else:
            # 3 steps: wide stagger back, second foot steps back, first foot re-plants wider, then clean recovery.
            p1 = (dx_u * step_reach * 0.85, dz_u * step_reach * 0.85)
            p2 = (dx_u * step_reach * 0.65, dz_u * step_reach * 0.65)
            p3 = (dx_u * step_reach * 1.05, dz_u * step_reach * 1.05)
            steps_sched.append((first_side, 0.06, 0.20, (0.0, 0.0), p1))
            steps_sched.append((second_side, 0.22, 0.36, (0.0, 0.0), p2))
            steps_sched.append((first_side, 0.38, 0.52, p1, p3))
            steps_sched.append((second_side, 0.58, 0.73, p2, (0.0, 0.0)))
            steps_sched.append((first_side, 0.75, 0.90, p3, (0.0, 0.0)))

    # Idle's exact t=0 pose parameters so the clip ends in idle's first key within 0.000 deg per bone!
    _, _, idle_at = c.idle()
    idle0 = idle_at(0.0)
    idle_pel = idle0["pelvis"]
    idle_pr = idle0["pelvis_rot"]
    idle_sp = idle0["spine"]
    idle_nk = idle0["neck"]
    idle_arms = idle0["arms"]

    # Upper-body snap angles by push direction (positive X pitch leans forward, positive Z roll leans right/-X).
    snap_amp = 22.0 + 18.0 * force
    if direction == "front":
        snap_sp = (-snap_amp, 0.0, 0.0)
        snap_pr = (-snap_amp * 0.38, 0.0, 0.0)
        snap_nk = (snap_amp * 0.50, 0.0, 0.0)
    elif direction == "back":
        snap_sp = (snap_amp * 0.90, 0.0, 0.0)
        snap_pr = (snap_amp * 0.35, 0.0, 0.0)
        snap_nk = (-snap_amp * 0.55, 0.0, 0.0)
    elif direction == "left":
        snap_sp = (-6.0, -7.0 * force, snap_amp * 0.72)
        snap_pr = (-3.0, -3.5 * force, snap_amp * 0.25)
        snap_nk = (3.0, 4.5 * force, -snap_amp * 0.45)
    else:
        snap_sp = (-6.0, 7.0 * force, -snap_amp * 0.72)
        snap_pr = (-3.0, 3.5 * force, -snap_amp * 0.25)
        snap_nk = (3.0, -4.5 * force, snap_amp * 0.45)

    # Arms fly wide OUT and BACK for balance on front/side pushes (only forward on back-push stumble).
    flail_out = min(82.0, 52.0 + 28.0 * force + c.arm_out * 0.35)
    flail_fwd = (22.0 + 14.0 * force) if direction == "back" else -(18.0 + 18.0 * force)
    flail_elb = 16.0 + 10.0 * force

    def _foot_state(side: str, f: float) -> tuple[tuple[float, float], tuple[V, Q, Q]]:
        last_pos = (0.0, 0.0)
        for s_side, f0, f1, p0, p1 in steps_sched:
            if s_side != side:
                continue
            if f < f0:
                return last_pos, h.foot_on_ground(side, last_pos[1], 0.0, dx=last_pos[0])
            if f <= f1:
                u = (f - f0) / max(1e-6, f1 - f0)
                pos = (_mix(p0[0], p1[0], u), _mix(p0[1], p1[1], u))
                return pos, _step_foot(h, side, p0, p1, u, lift_h)
            last_pos = p1
        return last_pos, h.foot_on_ground(side, last_pos[1], 0.0, dx=last_pos[0])

    def at_pushed(t: float) -> Solver:
        f = max(0.0, min(1.0, t / T))
        if f >= 1.0 - 1e-9:
            k_end = dict(idle0)
            if travel:
                k_end["root"] = (disp_x, 0.0, disp_z)
                k_end["feet"] = {
                    s: h.foot_on_ground(s, disp_z, 0.0, dx=disp_x) for s in h.sides
                }
            return h.solve_state(k_end)

        pos_l, ft_l = _foot_state("Left", f)
        pos_r, ft_r = _foot_state("Right", f)
        feet_center_x = 0.5 * (pos_l[0] + pos_r[0])
        feet_center_z = 0.5 * (pos_l[1] + pos_r[1])

        if travel:
            rx, rz = _track(root_pts, f)
            root_off = (rx, 0.0, rz)
            pel_dx = (feet_center_x - rx) * 0.75
            pel_dz = (feet_center_z - rz) * 0.75
        else:
            root_off = (0.0, 0.0, 0.0)
            pel_dx = feet_center_x * 0.85
            pel_dz = feet_center_z * 0.85

        # Sharp recoil right after t=0 (contact), staggered sway during steps, smooth return to idle by f=0.95.
        recoil = _track(
            [(0.00, 0.15), (0.10, 1.00), (0.28, 0.80), (step_end_f, 0.35), (0.92, 0.0), (1.00, 0.0)],
            f,
        )
        # Extra chest retreat right after contact so the shover's extending hands stay outside the torso.
        pel_push_shift = (0.06 + 0.05 * force) * L * recoil
        pel_y_drop = (0.045 + 0.045 * force) * L * recoil

        # Subtle opposite-phase balance wave across the arms while staggering.
        wave = math.sin(2.0 * math.pi * f * (1.0 + 0.6 * n_steps)) * recoil
        pr = tuple(_mix(idle_pr[i], snap_pr[i], recoil) for i in range(3))
        sp_r = tuple(_mix(idle_sp[i], snap_sp[i], recoil) for i in range(3))
        nk_r = tuple(_mix(idle_nk[i], snap_nk[i], recoil) for i in range(3))

        # First instant can nudge arms slightly forward; immediately thereafter arms fly out and back for balance.
        first_inst = _track([(0.00, 0.0), (0.05, 1.0), (0.11, 0.0), (1.00, 0.0)], f) if direction != "back" else 0.0
        arms = {}
        for side in h.sides:
            sx = h.sx[side]
            ia = idle_arms[side]
            fwd_t = _mix(ia["fwd"], flail_fwd + 10.0 * sx * wave, recoil) + 12.0 * first_inst
            arms[side] = _arm(
                fwd_t,
                _mix(ia["out"], flail_out + 6.0 * abs(wave), recoil),
                _mix(ia["elbow"], flail_elb, recoil),
                shrug=_mix(ia.get("shrug", 0.0), 10.0 * recoil, recoil),
            )

        k: dict[str, Any] = {
            "pelvis": (
                idle_pel[0] + pel_dx + dx_u * pel_push_shift,
                idle_pel[1] - pel_y_drop,
                idle_pel[2] + pel_dz + dz_u * pel_push_shift,
            ),
            "pelvis_rot": pr,
            "spine": sp_r,
            "neck": nk_r,
            "arms": arms,
            "feet": {"Left": ft_l, "Right": ft_r},
        }
        if travel:
            k["root"] = root_off
        k = _clamp_pelvis_y(h, k, reach=0.985)
        return h.solve_state(k)

    extras: dict[str, Any] = {"displacement_m": [disp_x, disp_z]}
    return T, False, at_pushed, extras


# ---------------------------------------------------------------------------------------------
# 3. pushed_down: stagger, fall onto back or side, lie, and get up again (ground-fitted)
# ---------------------------------------------------------------------------------------------


def _make_pushed_down(
    h: Human, c: HumanClips, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    from meshwright._rig_clips import KEYS_PER_SECOND
    from meshwright._rig_math import q_slerp

    L, w, sp = h.leg, c.w, d["speed"]
    force = float(d["force"])
    direction = str(d["direction"])
    T = round((3.4 + 0.35 * force) / (sp ** 0.5) * (1.0 + 0.10 * w), 6)
    n = max(2, int(round(T * KEYS_PER_SECOND)))
    k_ground = max(2, min(n - 4, int(round(0.38 * n))))
    k_up = max(k_ground + 2, min(n - 1, int(round(0.92 * n))))
    ground_f = k_ground / n
    up_f = k_up / n
    ground_t = round(T * ground_f, 6)
    up_t = round(T * up_f, 6)

    b = c.base()
    hips_y = h.hips0[1]
    side_roll = 0.0
    side_yaw = 0.0
    if direction == "left":
        side_roll = 24.0
        side_yaw = -14.0
    elif direction == "right":
        side_roll = -24.0
        side_yaw = 14.0
    elif direction == "back":
        side_roll = 16.0
        side_yaw = 18.0

    # Knock-down sequence: upper body thrown back first, 2 stagger steps back, hips drop past the heels
    # onto backside and back with arms flung wide out, then clean get-up back to standing.
    lift_h = max(0.055 * L, 0.048)
    first_side = c.main
    second_side = c.off
    stagger_z1 = -0.22 * L
    stagger_z2 = -0.30 * L

    s_stand = {
        "pelvis": b["pelvis"],
        "pelvis_rot": (0.0, 0.0, 0.0),
        "spine": b["spine"],
        "neck": b["neck"],
        "arms": c.rest_arms(),
    }
    s_snap_back = {
        "pelvis": (0.0, -0.04 * L, -0.10 * L),
        "pelvis_rot": (-14.0, side_yaw * 0.3, side_roll * 0.3),
        "spine": (-30.0, side_yaw * 0.25, side_roll * 0.25),
        "neck": (20.0, 0.0, 0.0),
        "arms": {s: _arm(-26.0, min(80.0, c.arm_out + 56.0), 16.0) for s in h.sides},
    }
    s_stagger_fall = {
        "pelvis": (0.0, -0.26 * L, -0.34 * L),
        "pelvis_rot": (-38.0, side_yaw * 0.5, side_roll * 0.45),
        "spine": (-22.0, side_yaw * 0.2, side_roll * 0.2),
        "neck": (16.0, 0.0, 0.0),
        "arms": {s: _arm(-28.0, min(84.0, c.arm_out + 64.0), 14.0) for s in h.sides},
    }
    s_impact_hips = {
        "pelvis": (0.0, -hips_y + 0.09 * L, -0.46 * L),
        "pelvis_rot": (-62.0, side_yaw * 0.7, side_roll * 0.65),
        "spine": (-10.0, 0.0, 0.0),
        "neck": (14.0, 10.0, 0.0),
        "arms": {s: _arm(-16.0, min(84.0, c.arm_out + 66.0), 14.0) for s in h.sides},
    }
    s_lie = {
        "pelvis": (0.0, -hips_y + 0.06 * L, -0.52 * L),
        "pelvis_rot": (-88.0, side_yaw, side_roll),
        "spine": (4.0, 0.0, 0.0),
        "neck": (8.0, 22.0, 0.0),
        "arms": {s: _arm(-10.0, min(82.0, c.arm_out + 64.0), 16.0) for s in h.sides},
    }
    s_seated = {
        "pelvis": (0.0, -hips_y + 0.12 * L, -0.40 * L),
        "pelvis_rot": (-25.0, side_yaw * 0.5, side_roll * 0.4),
        "spine": (20.0, 0.0, 0.0),
        "neck": (-6.0, 10.0, 0.0),
        "arms": {s: _arm(22.0, c.arm_out + 26.0, 30.0) for s in h.sides},
    }
    s_crouch = {
        "pelvis": (0.0, -0.46 * L, -0.18 * L),
        "pelvis_rot": (8.0, 0.0, 0.0),
        "spine": (24.0, 0.0, 0.0),
        "neck": (-14.0, 0.0, 0.0),
        "arms": {s: _arm(40.0, c.arm_out + 14.0, 44.0) for s in h.sides},
    }
    s_rise = {
        "pelvis": (0.0, -0.12 * L, -0.04 * L),
        "pelvis_rot": (4.0, 0.0, 0.0),
        "spine": (10.0 + c.slump * 0.5, 0.0, 0.0),
        "neck": (-6.0, 0.0, 0.0),
        "arms": {s: _arm(14.0, c.arm_out + 4.0, 22.0) for s in h.sides},
    }

    # Precompute lying foot world transforms from relaxed FK legs (exact `die` pattern).
    lie_legs = {s: (-4.0, 8.0, 10.0, -22.0) for s in h.sides}
    sv = Solver(h.g)
    h.torso(sv, s_lie)
    for s in h.sides:
        h.leg_fk(sv, s, *lie_legs[s])
    lie_feet = {s: (sv.P[f"{s}Foot"], sv.W[f"{s}Foot"], sv.W[f"{s}Toes"]) for s in h.sides}

    body_pts = [
        (0.00, s_stand),
        (0.09, s_snap_back),
        (0.20, s_stagger_fall),
        (0.29, s_impact_hips),
        (0.36, s_lie),
        (0.56, s_lie),
        (0.66, s_seated),
        (0.76, s_crouch),
        (0.86, s_rise),
        (up_f, s_stand),
        (1.00, s_stand),
    ]

    def _arc_foot(a0: V, qf0: Q, qt0: Q, a1: V, qf1: Q, qt1: Q, raw_u: float) -> tuple[V, Q, Q]:
        """Lift vertically well above ground/back, translate/rotate while airborne, then descend vertically."""
        u = max(0.0, min(1.0, raw_u))
        h_arc = 0.18 * L
        if u < 0.25:
            lu = smooth(u / 0.25)
            return (a0[0], a0[1] + h_arc * lu, a0[2]), qf0, qt0
        if u > 0.75:
            lu = 1.0 - smooth((u - 0.75) / 0.25)
            return (a1[0], a1[1] + h_arc * lu, a1[2]), qf1, qt1
        uh = smoother((u - 0.25) / 0.50)
        arc = h_arc * (1.0 + 0.30 * math.sin(math.pi * uh))
        ankle = (
            a0[0] + (a1[0] - a0[0]) * uh,
            a0[1] + (a1[1] - a0[1]) * uh + arc,
            a0[2] + (a1[2] - a0[2]) * uh,
        )
        return ankle, q_slerp(qf0, qf1, uh), q_slerp(qt0, qt1, uh)

    def at_pushed_down(t: float) -> Solver:
        f = max(0.0, min(1.0, t / T))
        k = _track(body_pts, f)
        if ground_f <= f <= 0.52:
            k["legs"] = lie_legs
            return h.solve_state(k)
        feet = {}
        for s in h.sides:
            if f < 0.26:
                # Two zero-slide stagger steps back while upper body is thrown back and hips drop past heels.
                if s == first_side:
                    if f < 0.04:
                        feet[s] = h.foot_on_ground(s, 0.0, 0.0)
                    elif f <= 0.16:
                        feet[s] = _step_foot(h, s, (0.0, 0.0), (0.0, stagger_z1), (f - 0.04) / 0.12, lift_h)
                    else:
                        feet[s] = h.foot_on_ground(s, stagger_z1, 0.0)
                else:
                    if f < 0.12:
                        feet[s] = h.foot_on_ground(s, 0.0, 0.0)
                    elif f <= 0.24:
                        feet[s] = _step_foot(h, s, (0.0, 0.0), (0.0, stagger_z2), (f - 0.12) / 0.12, lift_h)
                    else:
                        feet[s] = h.foot_on_ground(s, stagger_z2, 0.0)
            elif f < ground_f:
                z_st = stagger_z1 if s == first_side else stagger_z2
                a0 = add(h.ankle0[s], (0.0, 0.0, z_st))
                a1, qf1, qt1 = lie_feet[s]
                feet[s] = _arc_foot(a0, QI, QI, a1, qf1, qt1, (f - 0.26) / max(1e-6, ground_f - 0.26))
            elif f < 0.66:
                a0, qf0, qt0 = lie_feet[s]
                feet[s] = _arc_foot(a0, qf0, qt0, h.ankle0[s], QI, QI, (f - 0.52) / (0.66 - 0.52))
            else:
                # Planted strictly at rest (0, 0) during get-up (zero foot slide!).
                feet[s] = h.foot_on_ground(s, 0.0, 0.0)
        k["feet"] = feet
        if f < 0.26:
            k = _clamp_pelvis_y(h, k, reach=0.985)
        return h.solve_state(k)

    extras: dict[str, Any] = {"events": {"ground": ground_t, "up": up_t}}
    return T, False, at_pushed_down, extras


# ---------------------------------------------------------------------------------------------
# 4. push_walk: leaning in, arms extended at chest height, short driving steps (loop)
# ---------------------------------------------------------------------------------------------


def _make_push_walk(
    h: Human, c: HumanClips, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    H, L, w = h.height, h.leg, c.w
    eff = float(d.get("effort", 0.7))
    sh_x = max(0.11 * H, abs(h.g.head["LeftUpperArm"][0]) * 0.90)
    chest_z_pad = 0.024 * w * H + 0.0024 * h.arm_clear * (H / 1.65)
    bust_x_pad = 0.0020 * h.arm_clear * (H / 1.65)

    # Effort 0: light trolley (~12 deg lean, brisk steps, relaxed elbows).
    # Effort 0.7 (default): heavy crate/cart (~34 deg forward lean, straight driving back leg, locked arms).
    # Effort 1.0: stuck wagon (~42 deg forward lean, very short driving steps, locked straight arms).
    lean_add = 11.0 + 37.0 * eff
    pel_z_off = (0.04 + 0.18 * eff) * L
    T, _S, v_fwd, base_at = c.walk_core(
        s_scale=0.76 - 0.34 * eff,
        t_scale=1.06 + 0.34 * eff,
        yaw_scale=0.55 - 0.25 * eff,
        lean_add=lean_add,
        duty_add=0.04 + 0.08 * eff,
        pelvis_z_off=pel_z_off,
        pelvis_lean_share=0.50 + 0.22 * eff,
        toe_off_add=10.0 * eff,
    )
    half_x = sh_x * 0.84 + bust_x_pad
    arm_len = 0.5 * (
        h.g.length("LeftUpperArm") + h.g.length("LeftLowerArm")
        + h.g.length("RightUpperArm") + h.g.length("RightLowerArm")
    )
    # Compute mean shoulder height/Z at mid-cycle so the locked pushing hands sit cleanly on a flat vertical push bar.
    s_ref = Solver(h.g)
    k_ref = base_at(0.25 * T)
    h.torso(s_ref, k_ref)
    s_ref.fill()
    sh_y_ref = 0.5 * (s_ref.P["LeftUpperArm"][1] + s_ref.P["RightUpperArm"][1])
    sh_z_ref = 0.5 * (s_ref.P["LeftUpperArm"][2] + s_ref.P["RightUpperArm"][2]) - k_ref.get("root", (0.0, 0.0, 0.0))[2]
    # Arm reach extension increases with effort: relaxed ~82% for trolley -> locked ~99% straight for heavy push.
    ext_frac = 0.78 + 0.21 * eff
    push_y = sh_y_ref - (0.08 - 0.05 * eff) * H
    push_z = sh_z_ref + arm_len * ext_frac + chest_z_pad * (1.0 - 0.5 * eff)
    ik_reach = 0.94 + 0.054 * eff

    def at_push_walk(t: float) -> Solver:
        k = base_at(t)
        # Keep head up looking at the object being pushed.
        nk = k["neck"]
        k["neck"] = (nk[0] - 4.0 * eff, nk[1], nk[2])
        s = Solver(h.g)
        h.torso(s, k)
        h.stance(s, k)
        px, py, _ = k["pelvis"]
        root_z = k.get("root", (0.0, 0.0, 0.0))[2]
        for side in h.sides:
            sx = h.sx[side]
            tgt = (sx * half_x + px * 0.30, push_y + py * 0.25, push_z + root_z)
            solve_arm_ik(
                h, s, side, tgt,
                pole=(sx * 0.70, -0.50, -0.50),
                palm=FRONT,
                reach=ik_reach,
            )
        return s

    extras: dict[str, Any] = {
        "speed_mps": round(v_fwd, 6),
        "_grip_sides": ("Left", "Right"),
    }
    return T, not d["travel"], at_push_walk, extras


def make_push_clip(
    h: Human, c: HumanClips, name: str, d: dict[str, Any]
) -> tuple[float, bool, Callable[[float], Solver], dict[str, Any]]:
    if name == "shove":
        return _make_shove(h, c, d)
    if name == "pushed":
        return _make_pushed(h, c, d)
    if name == "pushed_down":
        return _make_pushed_down(h, c, d)
    if name == "push_walk":
        return _make_push_walk(h, c, d)
    raise ValueError(f"unknown push clip {name!r}")
