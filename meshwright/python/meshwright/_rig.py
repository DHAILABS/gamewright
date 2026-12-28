"""Slice 33: standard rigs fitted from a few landmarks, with automatic skinning and ready-made clips.

    rig = mw.rig.humanoid(height=1.8, build="stocky")            # the size form
    rig = mw.rig.humanoid(hips=..., neck=..., head=..., shoulder=..., elbow=..., wrist=...,
                          knee=..., ankle=..., toe=...)            # landmarks, one side mirrored
    body = rig.bind(body)                                         # automatic weights
    clips = rig.clips(["idle", "walk", "run"], weight=0.8)        # fitted to the body

A rig is an ordinary `mw.Skeleton`; the humanoid's bone names are those of Godot's
`SkeletonProfileHumanoid`, so engines map it with no work. Landmarks are points in asset space
(tuples, `mw.Point`s, or named points on parts such as `body.at("top")`). The asset's left is +X.
"""

from __future__ import annotations

import math
from typing import Any, Mapping, Sequence

from meshwright import _core
from meshwright import _poses
from meshwright._rig_math import (
    V,
    add,
    cross,
    dot,
    length,
    lerp,
    mul,
    norm,
    perp,
    sub,
    v,
)

HUMANOID_BONES = (
    "Root", "Hips", "Spine", "Chest", "UpperChest", "Neck", "Head",
    "LeftShoulder", "LeftUpperArm", "LeftLowerArm", "LeftHand",
    "RightShoulder", "RightUpperArm", "RightLowerArm", "RightHand",
    "LeftUpperLeg", "LeftLowerLeg", "LeftFoot", "LeftToes",
    "RightUpperLeg", "RightLowerLeg", "RightFoot", "RightToes",
)
FINGERS = ("Thumb", "Index", "Middle", "Ring", "Little")
QUADRUPED_BONES = (
    "Root", "Hips", "Spine1", "Spine2", "Chest", "Neck1", "Neck2", "Head", "Jaw",
    "Tail1", "Tail2", "Tail3", "Tail4",
    "LeftThigh", "LeftShin", "LeftHindFoot", "LeftHindToes",
    "RightThigh", "RightShin", "RightHindFoot", "RightHindToes",
    "LeftShoulderBlade", "LeftUpperArm", "LeftForearm", "LeftFrontFoot", "LeftFrontToes",
    "RightShoulderBlade", "RightUpperArm", "RightForearm", "RightFrontFoot", "RightFrontToes",
)

# Standard proportions as fractions of height (T-pose, the asset's left side).
_HUMAN = {
    "average": dict(hips=0.53, neck=0.82, shoulder_x=0.115, shoulder_y=0.81, upper_arm=0.186, forearm=0.146,
                    hip_x=0.055, knee=0.285, knee_x=0.058, ankle=0.045, toe=0.11, heel=0.04, depth=0.0),
    "slender": dict(hips=0.545, neck=0.83, shoulder_x=0.105, shoulder_y=0.815, upper_arm=0.188, forearm=0.15,
                    hip_x=0.05, knee=0.295, knee_x=0.052, ankle=0.045, toe=0.105, heel=0.038, depth=0.0),
    "stocky": dict(hips=0.49, neck=0.80, shoulder_x=0.135, shoulder_y=0.785, upper_arm=0.18, forearm=0.14,
                   hip_x=0.065, knee=0.255, knee_x=0.07, ankle=0.045, toe=0.115, heel=0.042, depth=0.01),
    "heavy": dict(hips=0.45, neck=0.77, shoulder_x=0.15, shoulder_y=0.755, upper_arm=0.215, forearm=0.19,
                  hip_x=0.08, knee=0.225, knee_x=0.09, ankle=0.04, toe=0.12, heel=0.045, depth=0.03),
}
_BUILDS = tuple(_HUMAN)

# Four-legged proportions as fractions of the height at the withers (the asset's left side; +Z is
# the head end).
_QUAD_POINTS = dict(
    hips=(0.0, 0.95, -0.50), withers=(0.0, 1.0, 0.30), head=(0.0, 1.08, 0.78), nose=(0.0, 0.98, 1.06),
    tail_root=(0.0, 0.93, -0.64), tail_tip=(0.0, 0.45, -1.0),
    hip=(0.14, 0.80, -0.52), stifle=(0.15, 0.50, -0.38), hock=(0.14, 0.24, -0.62), hind_foot=(0.14, 0.05, -0.58),
    shoulder=(0.15, 0.70, 0.40), elbow=(0.15, 0.48, 0.30), wrist=(0.14, 0.18, 0.36), fore_foot=(0.14, 0.05, 0.38),
)
# Per build: (width scale, length scale).
_QUAD = {"average": (1.0, 1.0), "slender": (0.85, 1.05), "heavy": (1.35, 1.1)}


class RigError(ValueError):
    """Landmarks that cannot make a rig; the message says what to move."""


# A draped breast shorter than this from base to apex gets no sway bone.
BREAST_BONE_MIN_M = 0.03


def _pt(name: str, p: Any) -> V:
    if p is None:
        raise RigError(f"{name}: missing landmark")
    if isinstance(p, _core.Point):
        return (p.x, p.y, p.z)
    if isinstance(p, (tuple, list)) and len(p) == 3 and all(isinstance(c, (int, float)) and not isinstance(c, bool) for c in p):
        out = v(p)
        if not all(math.isfinite(c) for c in out):
            raise RigError(f"{name}: coordinates must be finite, got {tuple(p)}")
        return out
    raise RigError(f"{name}: expected a point (x, y, z) or mw.Point, got {type(p).__name__} {p!r}")


def _side_pair(name: str, p: Any, mirror: bool) -> tuple[V, V]:
    """(left, right) points of a one-side landmark."""
    if mirror:
        a = _pt(name, p)
        return a, (-a[0], a[1], a[2])
    if isinstance(p, Mapping):
        left, right = _pt(f"{name}['left']", p.get("left")), _pt(f"{name}['right']", p.get("right"))
    elif isinstance(p, (tuple, list)) and len(p) == 2:
        left, right = _pt(f"{name}[0] (left)", p[0]), _pt(f"{name}[1] (right)", p[1])
    else:
        raise RigError(f"{name}: with mirror=False give both sides, (left, right) or {{'left': ..., 'right': ...}}")
    if left[0] <= 0.0:
        raise RigError(
            f"joint on the wrong side: left {name} has x = {left[0]:.3f}; the asset's left is +X, so give it x > 0"
        )
    if right[0] >= 0.0:
        raise RigError(
            f"joint on the wrong side: right {name} has x = {right[0]:.3f}; the asset's right is -X, so give it x < 0"
        )
    return left, right


def _one_side(names_points: list[tuple[str, V]]) -> float:
    """The side (+1 left, -1 right) of mirrored one-side landmarks; all must agree."""
    first_name, first = names_points[0]
    if abs(first[0]) < 1e-3:
        raise RigError(f"{first_name} lies on the middle line (x = {first[0]:.4f}); give the side's landmarks x away from 0")
    s = 1.0 if first[0] > 0 else -1.0
    for n, p in names_points[1:]:
        if p[0] * s <= 0.0:
            raise RigError(
                f"joint on the wrong side: {n} has x = {p[0]:.3f} but {first_name} has x = {first[0]:.3f}; "
                "give every one-side landmark on the same side (the other is mirrored)"
            )
    return s


def _ensure_bend(name: str, top: V, mid: V, end: V, fold: V, limb: str) -> V:
    """`mid` moved, if needed, so the joint bends at least 3 degrees toward `fold` (the way the joint
    folds); refuse a joint clearly bent the other way."""
    axis = norm(sub(end, top))
    off = perp(sub(mid, top), axis)
    f = norm(perp(fold, axis))
    along = dot(off, f)
    span = length(sub(end, top))
    if along < -max(0.01, 0.02 * span):
        raise RigError(
            f"{name} bends the wrong way: it lies {abs(along):.3f} m against the way a {limb} folds; "
            f"move it {abs(along) + 0.02:.3f} m the other way"
        )
    want = math.tan(math.radians(3.0)) * 0.5 * span
    if along < want:
        mid = add(mid, mul(f, want - along))
    return mid


def _check_ratio(what: str, a: float, b: float, limit: float) -> None:
    if a <= 1e-6 or b <= 1e-6:
        raise RigError(f"{what}: a limb segment has no length")
    r = max(a, b) / min(a, b)
    if r > limit:
        raise RigError(f"limbs of very unequal length: {what} ({a:.3f} m against {b:.3f} m, {r:.2f}x; at most {limit}x)")


def _bone(
    name: str,
    head: V,
    tail: V,
    parent: Any = None,
    gaze_clamp: tuple[float, float, float] | None = None,
) -> Any:
    if parent is None:
        return _core.bone(name, head, tail, gaze_clamp=gaze_clamp)
    return _core.bone(name, head, tail, parent=parent, gaze_clamp=gaze_clamp)


# ---------------------------------------------------------------------------------------------
# The humanoid
# ---------------------------------------------------------------------------------------------


def _human_size(height: float, build: str, pose: str) -> dict[str, V]:
    if build not in _HUMAN:
        raise RigError(f"build: unknown {build!r}; choose one of {', '.join(_BUILDS)}")
    if not (isinstance(height, (int, float)) and not isinstance(height, bool) and 0.05 <= float(height) <= 100.0):
        raise RigError(f"height: expected metres between 0.05 and 100, got {height!r}")
    h = float(height)
    p = _HUMAN[build]
    sx, sy = p["shoulder_x"] * h, p["shoulder_y"] * h
    ua, fa = p["upper_arm"] * h, p["forearm"] * h
    dz = p["depth"] * h
    if pose == "A":
        c, s = math.cos(math.radians(45.0)), math.sin(math.radians(45.0))
        elbow = (sx + ua * c, sy - ua * s, -0.012 * h)
        wrist = (sx + (ua + fa) * c, sy - (ua + fa) * s, 0.0)
    else:
        elbow = (sx + ua, sy, -0.012 * h)
        wrist = (sx + ua + fa, sy, 0.0)
    ankle_z = -0.01 * h
    return {
        "hips": (0.0, p["hips"] * h, 0.0),
        "neck": (0.0, p["neck"] * h, dz),
        "head": (0.0, h, 0.01 * h + dz),
        "shoulder": (sx, sy, 0.0),
        "elbow": elbow,
        "wrist": wrist,
        "hip": (p["hip_x"] * h, p["hips"] * h - 0.035 * h, 0.0),
        "knee": (p["knee_x"] * h, p["knee"] * h, 0.012 * h),
        "ankle": (p["knee_x"] * h, p["ankle"] * h, ankle_z),
        "toe": (p["knee_x"] * h * 1.05, 0.012 * h, ankle_z + p["toe"] * h),
    }


def humanoid(
    *,
    hips: Any = None,
    neck: Any = None,
    head: Any = None,
    shoulder: Any = None,
    elbow: Any = None,
    wrist: Any = None,
    knee: Any = None,
    ankle: Any = None,
    toe: Any = None,
    hip: Any = None,
    thumb: Any = None,
    fingers: Any = None,
    height: float | None = None,
    build: str = "average",
    pose: str = "T",
    mirror: bool = True,
    name: str = "rig",
    _soft_limits: bool = False,
    _genital_chain: Sequence[V] | None = None,
    _breast_axes: Sequence[tuple[V, V]] | None = None,
    _face_bones: Sequence[tuple[V, V]] | None = None,
    _eye_gaze_clamp: tuple[float, float, float] | None = None,
    _hand_joints: Mapping[str, Any] | None = None,
    _person: bool = False,
) -> Any:
    """A humanoid rig (Godot `SkeletonProfileHumanoid` bone names) fitted from landmarks.

    Landmarks: `hips` (pelvis centre), `neck` (base of the neck), `head` (top of the head), and on
    one side `shoulder`, `elbow`, `wrist`, `knee`, `ankle`, `toe` (tip), optionally `hip` (the leg's
    joint), `thumb` and `fingers` (tips: a thumb and four fingers). The other side is mirrored; with
    `mirror=False` give each one-side landmark as (left, right). `height=` with `build=` ("average",
    "slender", "stocky", "heavy") and `pose=` ("T" or "A") places every landmark not given by
    standard proportions. Bad landmarks raise a `ValueError` saying what to move.
    """
    if pose not in ("T", "A"):
        raise RigError(f"pose: expected 'T' or 'A', got {pose!r}")
    given = dict(hips=hips, neck=neck, head=head, shoulder=shoulder, elbow=elbow, wrist=wrist, knee=knee,
                 ankle=ankle, toe=toe, hip=hip)
    if height is not None:
        std = _human_size(height, build, pose)
        for k, val in std.items():
            if given.get(k) is None:
                given[k] = val if mirror else (val, (-val[0], val[1], val[2]))
    elif build != "average":
        raise RigError("build: give height= with build= (the size form)")
    missing = [k for k in ("hips", "neck", "head", "shoulder", "elbow", "wrist", "knee", "ankle", "toe") if given.get(k) is None]
    if missing:
        raise RigError(f"humanoid: missing landmarks {missing}; give them, or height= for standard proportions")
    H = _pt("hips", given["hips"])
    N = _pt("neck", given["neck"])
    T = _pt("head", given["head"])
    if not (T[1] > N[1] > H[1] > 0.0):
        raise RigError(
            f"humanoid: the head top (y = {T[1]:.3f}) must be above the neck (y = {N[1]:.3f}), above the hips (y = {H[1]:.3f}), above the ground"
        )
    one = ["shoulder", "elbow", "wrist", "knee", "ankle", "toe"] + [k for k in ("hip",) if given.get(k) is not None]
    one += [k for k, val in (("thumb", thumb), ("fingers", fingers)) if val is not None]
    raw = dict(given, thumb=thumb, fingers=fingers)
    pairs = {k: _side_pair(k, raw[k], mirror) for k in one}
    if mirror:
        _one_side([(k, _pt(k, raw[k])) for k in one])
        side = 1.0 if _pt("shoulder", raw["shoulder"])[0] > 0 else -1.0
        if side < 0:
            pairs = {k: (b, a) for k, (a, b) in pairs.items()}
    height_m = T[1]
    bones: list[Any] = []
    by: dict[str, Any] = {}

    def add_bone(
        nm: str,
        hd: V,
        tl: V,
        parent: str | None,
        gaze_clamp: tuple[float, float, float] | None = None,
    ) -> None:
        b = _bone(nm, hd, tl, by[parent] if parent else None, gaze_clamp=gaze_clamp)
        by[nm] = b
        bones.append(b)

    L = sub(N, H)
    add_bone("Root", (0.0, 0.0, 0.0), (0.0, 0.0, 0.1 * height_m), None)
    add_bone("Hips", H, add(H, mul(L, 0.12)), "Root")
    add_bone("Spine", add(H, mul(L, 0.12)), add(H, mul(L, 0.40)), "Hips")
    add_bone("Chest", add(H, mul(L, 0.40)), add(H, mul(L, 0.66)), "Spine")
    add_bone("UpperChest", add(H, mul(L, 0.66)), N, "Chest")
    head_base = lerp(N, T, 0.33)
    add_bone("Neck", N, head_base, "UpperChest")
    add_bone("Head", head_base, T, "Neck")
    sides = (("Left", 0), ("Right", 1))
    for sname, i in sides:
        S = pairs["shoulder"][i]
        E0 = pairs["elbow"][i]
        W = pairs["wrist"][i]
        sgn = 1.0 if i == 0 else -1.0
        if abs(S[0]) < 0.02 * height_m:
            raise RigError(f"{sname.lower()} shoulder is {abs(S[0]):.3f} m from the middle line; put it at the edge of the chest")
        if S[1] <= H[1]:
            raise RigError(f"{sname.lower()} shoulder (y = {S[1]:.3f}) must be above the hips (y = {H[1]:.3f})")
        # Elbows fold the forearm toward the front: the elbow sits a little behind the line.
        E = _ensure_bend(f"{sname.lower()} elbow", S, E0, W, (0.0, 0.0, -1.0), "elbow")
        if not _soft_limits:
            _check_ratio(f"{sname.lower()} upper arm against forearm", length(sub(E, S)), length(sub(W, E)), 2.5)
        clav = (0.18 * S[0], S[1], S[2])
        add_bone(f"{sname}Shoulder", clav, S, "UpperChest")
        add_bone(f"{sname}UpperArm", S, E, f"{sname}Shoulder")
        add_bone(f"{sname}LowerArm", E, W, f"{sname}UpperArm")
        fore = norm(sub(W, E))
        hand_len = 0.105 * height_m
        F = pairs["fingers"][i] if "fingers" in pairs else None
        hand_tail = lerp(W, F, 0.45) if F is not None else add(W, mul(fore, hand_len))
        add_bone(f"{sname}Hand", W, hand_tail, f"{sname}LowerArm")
        if _hand_joints is not None:
            for finger, digit in enumerate(("Thumb", "Index", "Middle", "Ring", "Little"), 1):
                chain = [_pt(digit, _hand_joints[f"{sname[0].lower()}-finger-{finger}-{k}"]) for k in range(1, 5)]
                suffixes = ("Metacarpal", "Proximal", "Distal") if finger == 1 else ("Proximal", "Intermediate", "Distal")
                parent = f"{sname}Hand"
                for k, suffix in enumerate(suffixes):
                    bone_name = f"{sname}{digit}{suffix}"
                    add_bone(bone_name, chain[k], chain[k + 1], parent)
                    parent = bone_name
        elif F is not None:
            Tt = pairs["thumb"][i] if "thumb" in pairs else None
            _fingers(add_bone, sname, W, hand_tail, F, Tt, sgn)
        # Leg.
        K0 = pairs["knee"][i]
        A = pairs["ankle"][i]
        O = pairs["toe"][i]
        if "hip" in pairs:
            HJ = pairs["hip"][i]
        else:
            hx = max(abs(K0[0]), 0.035 * height_m) * sgn
            HJ = (hx, H[1] - 0.035 * height_m, H[2])
        if not (HJ[1] > K0[1] > A[1] >= -1e-9):
            raise RigError(
                f"{sname.lower()} leg: the hip joint (y = {HJ[1]:.3f}) must be above the knee (y = {K0[1]:.3f}), above the ankle (y = {A[1]:.3f}), on or above the ground"
            )
        if O[2] <= A[2]:
            raise RigError(f"{sname.lower()} toe (z = {O[2]:.3f}) must be in front of the ankle (z = {A[2]:.3f}); the front is +Z")
        K = _ensure_bend(f"{sname.lower()} knee", HJ, K0, A, (0.0, 0.0, 1.0), "knee")
        if not _soft_limits:
            _check_ratio(f"{sname.lower()} thigh against shin", length(sub(K, HJ)), length(sub(A, K)), 2.0)
        ball = (A[0] + 0.75 * (O[0] - A[0]), max(O[1], 0.012 * height_m), A[2] + 0.72 * (O[2] - A[2]))
        add_bone(f"{sname}UpperLeg", HJ, K, "Hips")
        add_bone(f"{sname}LowerLeg", K, A, f"{sname}UpperLeg")
        add_bone(f"{sname}Foot", A, ball, f"{sname}LowerLeg")
        add_bone(f"{sname}Toes", ball, O, f"{sname}Foot")
    if not mirror and not _soft_limits:
        for a, b in (("UpperArm", "upper arms"), ("LowerArm", "forearms"), ("UpperLeg", "thighs"), ("LowerLeg", "shins")):
            la, lb = by["Left" + a].length, by["Right" + a].length
            _check_ratio(f"left and right {b}", la, lb, 1.2)
    if _genital_chain is not None and len(_genital_chain) == 4:
        p0, p1, p2, p3 = (_pt(f"genital-{k}", _genital_chain[k]) for k in range(4))
        if length(sub(p1, p0)) > 1e-4 and length(sub(p2, p1)) > 1e-4 and length(sub(p3, p2)) > 1e-4:
            add_bone("Penis1", p0, p1, "Hips")
            add_bone("Penis2", p1, p2, "Penis1")
            add_bone("Penis3", p2, p3, "Penis2")
    if _breast_axes is not None and len(_breast_axes) == 2:
        # Slice 61, stage 4e: a sway bone from the middle of each draped breast's base to its apex.
        axes = [(_pt(f"breast-{k}-0", a), _pt(f"breast-{k}-1", b)) for k, (a, b) in enumerate(_breast_axes)]
        if all(length(sub(b, a)) >= BREAST_BONE_MIN_M for a, b in axes):
            for sname, (a, b) in zip(("Left", "Right"), axes):
                add_bone(f"{sname}Breast", a, b, "UpperChest")
    if _face_bones is not None and len(_face_bones) == 3:
        # Slice 71 (faces F1): Godot SkeletonProfileHumanoid face bones under Head.
        for bname, (hpt, tpt) in zip(("LeftEye", "RightEye", "Jaw"), _face_bones):
            a, b = _pt(f"{bname}-head", hpt), _pt(f"{bname}-tail", tpt)
            if length(sub(b, a)) > 1e-4:
                gc = _eye_gaze_clamp if bname in ("LeftEye", "RightEye") else None
                add_bone(bname, a, b, "Head", gaze_clamp=gc)
    sk = _poses.skeleton(name, *bones, root=by["Root"])
    _remember(sk, {"kind": "humanoid", "surface_hands": _hand_joints is not None, "person": _person, "pose": _rest_pose(by), "build": build if height is not None else None})
    return sk


def _fingers(add_bone: Any, side: str, W: V, knuckle: V, F: V, Tt: V | None, sgn: float) -> None:
    """A thumb and four fingers fanned round the middle finger, from the middle fingertip `F`."""
    d = norm(sub(F, knuckle))
    flen = length(sub(F, knuckle))
    hand = sub(knuckle, W)
    # The palm's width runs toward the thumb: from the thumb tip if given, else the front.
    toward = sub(Tt, W) if Tt is not None else (0.0, 0.0, 1.0)
    across = norm(perp(toward, d), fallback=(0.0, 0.0, 1.0))
    spacing = 0.22 * length(hand)
    for j, (fname, off, scale) in enumerate((("Index", 1.0, 0.95), ("Middle", 0.0, 1.0), ("Ring", -1.0, 0.94), ("Little", -2.0, 0.76))):
        base = add(knuckle, mul(across, off * spacing))
        if fname != "Middle":
            base = add(base, mul(d, -0.06 * flen * abs(off)))
        L = flen * scale
        p1 = add(base, mul(d, 0.45 * L))
        p2 = add(base, mul(d, 0.75 * L))
        p3 = add(base, mul(d, L))
        add_bone(f"{side}{fname}Proximal", base, p1, f"{side}Hand")
        add_bone(f"{side}{fname}Intermediate", p1, p2, f"{side}{fname}Proximal")
        add_bone(f"{side}{fname}Distal", p2, p3, f"{side}{fname}Intermediate")
    tip = Tt if Tt is not None else add(add(W, mul(across, 1.2 * spacing)), mul(norm(hand), 0.9 * length(hand)))
    tb = add(W, mul(across, 0.4 * spacing))
    add_bone(f"{side}ThumbMetacarpal", tb, lerp(tb, tip, 0.4), f"{side}Hand")
    add_bone(f"{side}ThumbProximal", lerp(tb, tip, 0.4), lerp(tb, tip, 0.72), f"{side}ThumbMetacarpal")
    add_bone(f"{side}ThumbDistal", lerp(tb, tip, 0.72), tip, f"{side}ThumbProximal")


def _rest_pose(by: Mapping[str, Any]) -> str:
    ua = by["LeftUpperArm"]
    d = norm(sub(v((ua.tail.x, ua.tail.y, ua.tail.z)), v((ua.head.x, ua.head.y, ua.head.z))))
    ang = math.degrees(math.asin(max(-1.0, min(1.0, -d[1]))))
    return "T" if ang < 22.5 else "A"


# ---------------------------------------------------------------------------------------------
# The four-legged animal
# ---------------------------------------------------------------------------------------------


def _quad_size(height: float, build: str) -> dict[str, V]:
    if build not in _QUAD:
        raise RigError(f"build: unknown {build!r} for a four-legged rig; choose one of {', '.join(_QUAD)}")
    if not (isinstance(height, (int, float)) and not isinstance(height, bool) and 0.05 <= float(height) <= 100.0):
        raise RigError(f"height: expected metres at the withers between 0.05 and 100, got {height!r}")
    h = float(height)
    wx, lz = _QUAD[build]
    return {k: (x * wx * h, y * h, z * lz * h) for k, (x, y, z) in _QUAD_POINTS.items()}


def quadruped(
    *,
    hips: Any = None,
    withers: Any = None,
    head: Any = None,
    nose: Any = None,
    tail_root: Any = None,
    tail_tip: Any = None,
    hip: Any = None,
    stifle: Any = None,
    hock: Any = None,
    hind_foot: Any = None,
    shoulder: Any = None,
    elbow: Any = None,
    wrist: Any = None,
    fore_foot: Any = None,
    knee: Any = None,
    carpus: Any = None,
    height: float | None = None,
    build: str = "average",
    mirror: bool = True,
    name: str = "rig",
    _soft_limits: bool = False,
) -> Any:
    """A four-legged rig fitted from landmarks (the head toward +Z).

    Landmarks: `hips` and `withers` (the spine over the hind and front legs), `head` (centre of the
    skull), `nose` (tip of the muzzle, optional), `tail_root`, `tail_tip`, and on one side `hip`
    (joint), `stifle` (the hind knee; `knee=` also works), `hock`, `hind_foot` (where the paw
    starts), `shoulder` (joint), `elbow`, `wrist` (the carpus, the front knee; `carpus=` also
    works) and `fore_foot`. `height=` (at the withers) with `build=` ("average", "slender", "heavy")
    places every landmark not given.
    """
    if knee is not None:
        stifle = stifle if stifle is not None else knee
    if carpus is not None:
        wrist = wrist if wrist is not None else carpus
    given = dict(hips=hips, withers=withers, head=head, nose=nose, tail_root=tail_root, tail_tip=tail_tip, hip=hip,
                 stifle=stifle, hock=hock, hind_foot=hind_foot, shoulder=shoulder, elbow=elbow, wrist=wrist,
                 fore_foot=fore_foot)
    one = ("hip", "stifle", "hock", "hind_foot", "shoulder", "elbow", "wrist", "fore_foot")
    if height is not None:
        std = _quad_size(height, build)
        for k, val in std.items():
            if given.get(k) is None:
                given[k] = val if (mirror or k not in one) else (val, (-val[0], val[1], val[2]))
    elif build != "average":
        raise RigError("build: give height= with build= (the size form)")
    missing = [k for k in ("hips", "withers", "head", "tail_root", "tail_tip") + one if given.get(k) is None]
    if missing:
        raise RigError(f"quadruped: missing landmarks {missing}; give them, or height= for standard proportions")
    Hp = _pt("hips", given["hips"])
    Wt = _pt("withers", given["withers"])
    Hd = _pt("head", given["head"])
    if Wt[2] <= Hp[2]:
        raise RigError(f"quadruped: the withers (z = {Wt[2]:.3f}) must be in front of the hips (z = {Hp[2]:.3f}); the head end is +Z")
    if Hd[2] <= Wt[2] - 0.05 * length(sub(Wt, Hp)):
        raise RigError(f"quadruped: the head (z = {Hd[2]:.3f}) must be at the front, ahead of the withers (z = {Wt[2]:.3f})")
    span = length(sub(Wt, Hp))
    Ns = _pt("nose", given["nose"]) if given.get("nose") is not None else add(Hd, (0.0, -0.08 * span, 0.35 * span))
    TR = _pt("tail_root", given["tail_root"])
    TT = _pt("tail_tip", given["tail_tip"])
    pairs = {k: _side_pair(k, given[k], mirror) for k in one}
    if mirror:
        _one_side([(k, _pt(k, given[k])) for k in one])
        if _pt("hip", given["hip"])[0] < 0:
            pairs = {k: (b, a) for k, (a, b) in pairs.items()}
    bones: list[Any] = []
    by: dict[str, Any] = {}

    def add_bone(
        nm: str,
        hd: V,
        tl: V,
        parent: str | None,
        gaze_clamp: tuple[float, float, float] | None = None,
    ) -> None:
        b = _bone(nm, hd, tl, by[parent] if parent else None, gaze_clamp=gaze_clamp)
        by[nm] = b
        bones.append(b)

    S = sub(Wt, Hp)
    add_bone("Root", (0.0, 0.0, 0.0), (0.0, 0.0, 0.25 * span), None)
    add_bone("Hips", Hp, add(Hp, mul(S, 0.25)), "Root")
    add_bone("Spine1", add(Hp, mul(S, 0.25)), add(Hp, mul(S, 0.5)), "Hips")
    add_bone("Spine2", add(Hp, mul(S, 0.5)), add(Hp, mul(S, 0.75)), "Spine1")
    add_bone("Chest", add(Hp, mul(S, 0.75)), Wt, "Spine2")
    hb = add(Hd, mul(sub(Hd, Ns), 0.35))
    add_bone("Neck1", Wt, lerp(Wt, hb, 0.5), "Chest")
    add_bone("Neck2", lerp(Wt, hb, 0.5), hb, "Neck1")
    add_bone("Head", hb, Ns, "Neck2")
    hl = length(sub(Ns, hb))
    jaw_down = (0.0, -0.12 * hl, 0.0)
    add_bone("Jaw", add(lerp(hb, Ns, 0.3), jaw_down), add(Ns, jaw_down), "Head")
    prev = "Hips"
    for k in range(4):
        a, b = lerp(TR, TT, k / 4.0), lerp(TR, TT, (k + 1) / 4.0)
        add_bone(f"Tail{k + 1}", a, b, prev)
        prev = f"Tail{k + 1}"
    for sname, i in (("Left", 0), ("Right", 1)):
        HJ, St0, Hk0, HF = pairs["hip"][i], pairs["stifle"][i], pairs["hock"][i], pairs["hind_foot"][i]
        SJ, El0, Wr0, FF = pairs["shoulder"][i], pairs["elbow"][i], pairs["wrist"][i], pairs["fore_foot"][i]
        if not (HJ[1] > St0[1] > Hk0[1] > HF[1] >= -1e-9):
            raise RigError(f"{sname.lower()} hind leg: hip, stifle, hock and hind foot must go down in that order (y = {HJ[1]:.3f}, {St0[1]:.3f}, {Hk0[1]:.3f}, {HF[1]:.3f})")
        if not (SJ[1] > El0[1] > Wr0[1] > FF[1] >= -1e-9):
            raise RigError(f"{sname.lower()} front leg: shoulder, elbow, wrist and fore foot must go down in that order (y = {SJ[1]:.3f}, {El0[1]:.3f}, {Wr0[1]:.3f}, {FF[1]:.3f})")
        # The stifle folds forward, the hock back, the elbow back, the carpus forward.
        St = _ensure_bend(f"{sname.lower()} stifle", HJ, St0, Hk0, (0.0, 0.0, 1.0), "stifle (hind knee)")
        Hk = _ensure_bend(f"{sname.lower()} hock", St, Hk0, HF, (0.0, 0.0, -1.0), "hock")
        El = _ensure_bend(f"{sname.lower()} elbow", SJ, El0, Wr0, (0.0, 0.0, -1.0), "front elbow")
        Wr = _ensure_bend(f"{sname.lower()} wrist", El, Wr0, FF, (0.0, 0.0, 1.0), "carpus (front knee)")
        _check_ratio(f"{sname.lower()} thigh against shin", length(sub(St, HJ)), length(sub(Hk, St)), 2.5)
        _check_ratio(f"{sname.lower()} upper arm against forearm", length(sub(El, SJ)), length(sub(Wr, El)), 2.5)
        paw = 0.45 * length(sub(Hk, HF))
        add_bone(f"{sname}Thigh", HJ, St, "Hips")
        add_bone(f"{sname}Shin", St, Hk, f"{sname}Thigh")
        add_bone(f"{sname}HindFoot", Hk, HF, f"{sname}Shin")
        add_bone(f"{sname}HindToes", HF, (HF[0], min(HF[1], 0.01 * span), HF[2] + paw), f"{sname}HindFoot")
        blade = (0.45 * SJ[0], Wt[1] - 0.06 * span, Wt[2] - 0.12 * span)
        add_bone(f"{sname}ShoulderBlade", blade, SJ, "Chest")
        add_bone(f"{sname}UpperArm", SJ, El, f"{sname}ShoulderBlade")
        add_bone(f"{sname}Forearm", El, Wr, f"{sname}UpperArm")
        fpaw = 0.5 * length(sub(Wr, FF))
        add_bone(f"{sname}FrontFoot", Wr, FF, f"{sname}Forearm")
        add_bone(f"{sname}FrontToes", FF, (FF[0], min(FF[1], 0.01 * span), FF[2] + fpaw), f"{sname}FrontFoot")
    if not mirror:
        for a, b in (("Thigh", "thighs"), ("Shin", "shins"), ("UpperArm", "upper arms"), ("Forearm", "forearms")):
            _check_ratio(f"left and right {b}", by["Left" + a].length, by["Right" + a].length, 1.2)
    sk = _poses.skeleton(name, *bones, root=by["Root"])
    _remember(sk, {"kind": "quadruped", "build": build if height is not None else None})
    return sk


# ---------------------------------------------------------------------------------------------
# Rig info, binding and clips on Skeleton
# ---------------------------------------------------------------------------------------------

_INFO: dict[int, tuple[Any, dict[str, Any]]] = {}


def _remember(sk: Any, info: dict[str, Any]) -> None:
    _INFO[id(sk)] = (sk, info)
    if len(_INFO) > 256:
        del _INFO[next(iter(_INFO))]


def kind_of(sk: Any) -> str | None:
    """'humanoid', 'quadruped' or None, from the bone names (works for hand-made skeletons too)."""
    names = {b.name for b in sk.bones}
    if {"Hips", "LeftUpperLeg", "LeftLowerLeg", "LeftFoot", "RightUpperLeg", "RightLowerLeg", "RightFoot",
        "LeftUpperArm", "LeftLowerArm", "RightUpperArm", "RightLowerArm", "Head"} <= names:
        return "humanoid"
    if {"Hips", "LeftThigh", "LeftShin", "LeftHindFoot", "RightThigh", "RightShin", "RightHindFoot",
        "LeftUpperArm", "LeftForearm", "LeftFrontFoot", "RightUpperArm", "RightForearm", "RightFrontFoot", "Head"} <= names:
        return "quadruped"
    return None


def info(sk: Any) -> dict[str, Any]:
    hit = _INFO.get(id(sk))
    if hit is not None and hit[0] is sk:
        return dict(hit[1])
    return {"kind": kind_of(sk)}


def _bind(self: Any, *items: Any) -> Any:
    """Bind parts, groups (every part inside) and sockets to this rig with automatic weights.

    Returns the bound item, or a list of them when given several. Rigid pieces that sit within
    one bone (a helmet, a boot, an eye) go wholly on that bone."""
    flat: list[Any] = []
    for it in items:
        if isinstance(it, (list, tuple)):
            flat.extend(it)
        else:
            flat.append(it)
    if not flat:
        raise TypeError("bind: give at least one part")
    out = [_core._skin_auto(it, self) for it in flat]
    return out[0] if len(items) == 1 and not isinstance(items[0], (list, tuple)) else out


def _bone_of(self: Any, name: str) -> Any:
    """The rig's bone called `name` (for `.on(rig.bone("RightHand"))`)."""
    return self[name]


def _clip(self: Any, name: str, **dials: Any) -> Any:
    from meshwright import _rig_clips

    return _rig_clips.make_clip(self, name, **dials)


def _clips(self: Any, names: Sequence[str] | None = None, **dials: Any) -> list[Any]:
    from meshwright import _rig_clips

    return _rig_clips.make_clips(self, names, **dials)


_ORIG_PART_SKIN = _core.Part.skin


def _part_skin(self: Any, *bones: Any, **kw: Any) -> Any:
    if len(bones) == 1 and isinstance(bones[0], _core.Skeleton):
        if kw:
            raise TypeError(f"skin(rig): takes no other arguments, got {sorted(kw)}")
        return _core._skin_auto(self, bones[0])
    return _ORIG_PART_SKIN(self, *bones, **kw)


_part_skin.__doc__ = _ORIG_PART_SKIN.__doc__


class _RigNamespace:
    """`mw.rig`: standard rigs fitted from landmarks (`humanoid`, `quadruped`)."""

    humanoid = staticmethod(humanoid)
    quadruped = staticmethod(quadruped)
    four_legged = staticmethod(quadruped)
    Error = RigError

    @staticmethod
    def clips(rig: Any, names: Sequence[str] | None = None, **dials: Any) -> list[Any]:
        """Every named clip (all of the rig's clips when `names` is None), fitted to `rig`."""
        return _clips(rig, names, **dials)

    @staticmethod
    def kind(rig: Any) -> str | None:
        return kind_of(rig)

    @property
    def HUMANOID_CLIPS(self) -> tuple[str, ...]:
        from meshwright import _rig_clips

        return _rig_clips.HUMANOID_CLIPS

    @property
    def PEOPLE_CLIPS(self) -> tuple[str, ...]:
        from meshwright import _rig_clips

        return _rig_clips.PEOPLE_CLIPS

    @property
    def FACE_CLIPS(self) -> tuple[str, ...]:
        from meshwright import _rig_clips

        return _rig_clips.FACE_CLIPS

    @property
    def QUADRUPED_CLIPS(self) -> tuple[str, ...]:
        from meshwright import _rig_clips

        return _rig_clips.QUADRUPED_CLIPS

    def __repr__(self) -> str:
        return "mw.rig (humanoid, quadruped, clips)"


rig = _RigNamespace()


def install() -> None:
    _core.Skeleton.bind = _bind  # type: ignore[attr-defined]
    _core.Skeleton.bone = _bone_of  # type: ignore[attr-defined]
    _core.Skeleton.clip = _clip  # type: ignore[attr-defined]
    _core.Skeleton.clips = _clips  # type: ignore[attr-defined]
    _core.Part.skin = _part_skin  # type: ignore[method-assign]
