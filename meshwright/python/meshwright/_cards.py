"""Slice 24: whiskers and stiff hair as thin tubes (`mw.whiskers`)."""

from __future__ import annotations

import math
from typing import Any

_DIRS = {
    "up": (0.0, 1.0, 0.0),
    "down": (0.0, -1.0, 0.0),
    "left": (1.0, 0.0, 0.0),
    "right": (-1.0, 0.0, 0.0),
    "front": (0.0, 0.0, 1.0),
    "back": (0.0, 0.0, -1.0),
}


def _vec(name: str, v: Any) -> tuple[float, float, float]:
    if isinstance(v, str):
        if v not in _DIRS:
            raise ValueError(f"{name}: unknown direction {v!r}; use one of {', '.join(_DIRS)} or a vector")
        return _DIRS[v]
    try:
        x, y, z = (float(c) for c in v)
    except (TypeError, ValueError):
        raise TypeError(f"{name}: expected a direction word or an (x, y, z) vector, got {v!r}") from None
    return (x, y, z)


def _norm(v: tuple[float, float, float]) -> tuple[float, float, float]:
    ln = math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
    if ln < 1e-12:
        raise ValueError("whiskers: direction must not be a zero vector")
    return (v[0] / ln, v[1] / ln, v[2] / ln)


def _cross(a: tuple[float, float, float], b: tuple[float, float, float]) -> tuple[float, float, float]:
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def whiskers(
    at: Any,
    *,
    toward: Any = "left",
    count: int = 5,
    length: float = 0.06,
    spread: float = 24.0,
    droop: float = 0.25,
    radius: float = 0.0005,
    color: Any = "#f2efe8",
    mirrored: bool = True,
    seed: int | None = None,
    name: str = "whiskers",
) -> Any:
    """Whiskers or stiff hairs as thin tapered tubes fanning out from `at` towards `toward`.

    `spread` fans them over that many degrees up and down; `droop` bends the tips down (a
    fraction of the length); `mirrored` adds the same fan on the asset's other side (across x = 0).
    Returns one merged Part (put it `.on(head_bone)` to move with a head).
    """
    import meshwright as mw

    if isinstance(count, bool) or not isinstance(count, int) or not 1 <= count <= 40:
        raise ValueError(f"whiskers: count must be a whole number 1 to 40, got {count!r}")
    for n, v, lo, hi in (("length", length, 0.002, 2.0), ("spread", spread, 0.0, 180.0),
                         ("droop", droop, 0.0, 1.0), ("radius", radius, 0.0001, 0.01)):
        if isinstance(v, bool) or not isinstance(v, (int, float)) or not lo <= float(v) <= hi:
            raise ValueError(f"whiskers: {n} must be between {lo} and {hi}, got {v!r}")
    p0 = tuple(float(c) for c in at)
    d = _norm(_vec("toward", toward))
    up = (0.0, 1.0, 0.0)
    side = _cross(d, up)
    if math.sqrt(sum(c * c for c in side)) < 1e-6:
        side = (1.0, 0.0, 0.0)
    side = _norm(side)
    rng = mw.Random(seed)
    tubes = []
    for i in range(count):
        f = 0.5 if count == 1 else i / (count - 1)
        ang = math.radians((f - 0.5) * spread + rng.uniform(-2.0, 2.0))
        # Fan in the plane of `toward` and the vertical (rotate about `side`).
        dv = tuple(d[k] * math.cos(ang) + up[k] * math.sin(ang) for k in range(3))
        ln = length * (0.85 + 0.3 * rng.random()) * (1.0 - 0.25 * abs(f - 0.5))
        pts = []
        for k, t in enumerate((0.0, 0.35, 0.7, 1.0)):
            sag = droop * ln * t * t
            pts.append(tuple(p0[c] + dv[c] * ln * t - up[c] * sag + side[c] * 0.0 for c in range(3)))
        tubes.append(mw.tube(mw.path(*pts), radius, end_radius=radius * 0.3, sides=4, color=color))
        if mirrored:
            mpts = [(-p[0], p[1], p[2]) for p in pts]
            tubes.append(mw.tube(mw.path(*mpts), radius, end_radius=radius * 0.3, sides=4, color=color))
    # No toon outline: an outline many times a whisker's width would draw black bars.
    return mw.merge(name, *tubes).detail("mid").outline(None)
