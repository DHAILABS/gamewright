"""Slice 33: small vector and quaternion helpers for the standard rigs (`_rig.py`, `_rig_clips.py`).

Conventions match the Rust core (`anim.rs`): quaternions are (x, y, z, w); `q_mul(a, b)` applies
`b` then `a`; a bone's world rotation is its parent's world rotation times its local rotation; every
bone's rest rotation is the identity, so a bone points from head to tail in the rest frame.
"""

from __future__ import annotations

import math
from typing import Sequence

V = tuple[float, float, float]
Q = tuple[float, float, float, float]

QI: Q = (0.0, 0.0, 0.0, 1.0)
UP: V = (0.0, 1.0, 0.0)
FRONT: V = (0.0, 0.0, 1.0)
LEFT: V = (1.0, 0.0, 0.0)


def v(p: Sequence[float]) -> V:
    return (float(p[0]), float(p[1]), float(p[2]))


def add(a: V, b: V) -> V:
    return (a[0] + b[0], a[1] + b[1], a[2] + b[2])


def sub(a: V, b: V) -> V:
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def mul(a: V, s: float) -> V:
    return (a[0] * s, a[1] * s, a[2] * s)


def dot(a: V, b: V) -> float:
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def cross(a: V, b: V) -> V:
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def length(a: V) -> float:
    return math.sqrt(dot(a, a))


def norm(a: V, fallback: V = UP) -> V:
    n = length(a)
    if n < 1e-12:
        return fallback
    return (a[0] / n, a[1] / n, a[2] / n)


def lerp(a: V, b: V, t: float) -> V:
    return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t)


def perp(a: V, axis: V) -> V:
    """Component of `a` perpendicular to unit `axis`."""
    return sub(a, mul(axis, dot(a, axis)))


def q_axis(axis: V, deg: float) -> Q:
    a = norm(axis)
    h = math.radians(deg) * 0.5
    s = math.sin(h)
    return (a[0] * s, a[1] * s, a[2] * s, math.cos(h))


def q_mul(a: Q, b: Q) -> Q:
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    )


def q_conj(q: Q) -> Q:
    return (-q[0], -q[1], -q[2], q[3])


def q_norm(q: Q) -> Q:
    n = math.sqrt(q[0] ** 2 + q[1] ** 2 + q[2] ** 2 + q[3] ** 2)
    if n < 1e-15:
        return QI
    q = (q[0] / n, q[1] / n, q[2] / n, q[3] / n)
    # A canonical sign keeps keys stable (w >= 0).
    if q[3] < 0.0:
        q = (-q[0], -q[1], -q[2], -q[3])
    return q


def q_rot(q: Q, p: V) -> V:
    qv = (q[0], q[1], q[2])
    t = mul(cross(qv, p), 2.0)
    return add(add(p, mul(t, q[3])), cross(qv, t))


def q_from_cols(x: V, y: V, z: V) -> Q:
    """Rotation whose matrix has columns x, y, z (orthonormal)."""
    m00, m01, m02 = x[0], y[0], z[0]
    m10, m11, m12 = x[1], y[1], z[1]
    m20, m21, m22 = x[2], y[2], z[2]
    tr = m00 + m11 + m22
    if tr > 0.0:
        s = math.sqrt(tr + 1.0) * 2.0
        q = ((m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s)
    elif m00 > m11 and m00 > m22:
        s = math.sqrt(1.0 + m00 - m11 - m22) * 2.0
        q = (0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s)
    elif m11 > m22:
        s = math.sqrt(1.0 + m11 - m00 - m22) * 2.0
        q = ((m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s)
    else:
        s = math.sqrt(1.0 + m22 - m00 - m11) * 2.0
        q = ((m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s)
    return q_norm(q)


def frame(xa: V, ya: V) -> tuple[V, V, V]:
    """Orthonormal frame from a direction `ya` and a hint `xa` (made perpendicular)."""
    y = norm(ya)
    x = norm(perp(xa, y), fallback=norm(cross(y, FRONT), fallback=LEFT))
    z = cross(x, y)
    return x, y, z


def q_frames(x0: V, y0: V, x1: V, y1: V) -> Q:
    """Rotation taking the frame (x0, y0) onto the frame (x1, y1)."""
    a = frame(x0, y0)
    b = frame(x1, y1)
    qa = q_from_cols(*a)
    qb = q_from_cols(*b)
    return q_norm(q_mul(qb, q_conj(qa)))


def q_swing(a: V, b: V) -> Q:
    """Shortest rotation taking direction a onto direction b."""
    a = norm(a)
    b = norm(b)
    d = dot(a, b)
    if d > 1.0 - 1e-12:
        return QI
    if d < -1.0 + 1e-12:
        ax = norm(cross(a, LEFT), fallback=norm(cross(a, UP)))
        return q_axis(ax, 180.0)
    c = cross(a, b)
    return q_norm((c[0], c[1], c[2], 1.0 + d))


def q_slerp(a: Q, b: Q, t: float) -> Q:
    d = sum(a[i] * b[i] for i in range(4))
    if d < 0.0:
        b = (-b[0], -b[1], -b[2], -b[3])
        d = -d
    if d > 0.9995:
        return q_norm(tuple(a[i] + (b[i] - a[i]) * t for i in range(4)))  # type: ignore[arg-type]
    th = math.acos(max(-1.0, min(1.0, d)))
    s = math.sin(th)
    wa = math.sin((1 - t) * th) / s
    wb = math.sin(t * th) / s
    return q_norm(tuple(a[i] * wa + b[i] * wb for i in range(4)))  # type: ignore[arg-type]


def euler(pitch: float = 0.0, yaw: float = 0.0, roll: float = 0.0) -> Q:
    """Body rotation: yaw (turn toward the asset's left, about up), then pitch (lean forward, about
    left), then roll (lean to the asset's right, about front), composed as yaw * pitch * roll."""
    return q_norm(q_mul(q_axis(UP, yaw), q_mul(q_axis(LEFT, pitch), q_axis(FRONT, roll))))


def smooth(t: float) -> float:
    t = max(0.0, min(1.0, t))
    return t * t * (3.0 - 2.0 * t)


def smoother(t: float) -> float:
    t = max(0.0, min(1.0, t))
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0)


def two_bone(hip: V, target: V, l1: float, l2: float, pole: V, reach: float = 0.995) -> tuple[V, V, bool]:
    """Knee position for a two-bone chain from `hip` toward `target`, bending toward `pole`.

    Returns (knee, reached target, whether the target was in reach)."""
    d = sub(target, hip)
    dist = length(d)
    u = norm(d, fallback=(0.0, -1.0, 0.0))
    max_r = (l1 + l2) * reach
    min_r = abs(l1 - l2) * 1.02 + 1e-6
    ok = min_r <= dist <= max_r
    dist_c = max(min_r, min(max_r, dist))
    end = add(hip, mul(u, dist_c))
    a = (l1 * l1 - l2 * l2 + dist_c * dist_c) / (2.0 * dist_c)
    h = math.sqrt(max(0.0, l1 * l1 - a * a))
    side = norm(perp(pole, u), fallback=norm(perp(FRONT, u), fallback=LEFT))
    knee = add(add(hip, mul(u, a)), mul(side, h))
    return knee, end, ok
