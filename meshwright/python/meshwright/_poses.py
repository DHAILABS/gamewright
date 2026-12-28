"""Slice 9c: planted feet for single poses, and loose pieces for clips and groups.

- `pose.plant(feet=[...], root=mw.Point(...))` solves the leg chains so the named feet stay at
  their rest place (or at a stated move from it) while the root moves.
- `mw.clip(..., loose=True)` and `mw.group(..., loose=True)` declare pieces that part a little
  when moved (the bones of a skeleton, chain links): `floating_when_moved` is allowed for them,
  through the same allowances as `mw.allow`, so the report lists it with its reason.
"""

from __future__ import annotations

from typing import Any, Mapping, Sequence

from meshwright import _core

_CLIP_LOOSE_REASON = "pieces declared loose (clip loose=True): they part a little as the clip moves them"
_GROUP_LOOSE_REASON = "pieces declared loose (group loose=True): they part a little when moved"

# Skeletons made in this process, newest last, so `pose.plant` can find the rig by its bone names.
_SKELETONS: list[Any] = []
_MAX_SKELETONS = 64


def skeleton(*args: Any, **kwargs: Any) -> _core.Skeleton:
    sk = _core.skeleton(*args, **kwargs)
    _SKELETONS.append(sk)
    if len(_SKELETONS) > _MAX_SKELETONS:
        del _SKELETONS[0]
    return sk


skeleton.__doc__ = _core.skeleton.__doc__


def _loose_reason(loose: Any, default: str) -> str | None:
    if loose is None or loose is False:
        return None
    if loose is True:
        return default
    if isinstance(loose, str) and loose.strip():
        return loose.strip()
    raise TypeError(f"loose: got {type(loose).__name__} {loose!r}; expected True, False or a reason string")


# Planted poses made in this process: id(pose) -> (pose, [(rig, {foot: move from rest}), ...]).
# A pose may be planted on several rigs in turn (`mw.asset(..., rigs=[...])`): one entry per rig.
_Feet = dict[str, tuple[float, float, float]]
_PLANTED: dict[int, tuple[Any, list[tuple[Any, _Feet]]]] = {}
_MAX_PLANTED = 4096
# Keys a second between a planted key and its neighbours, so the feet stay put between keys too
# (a clip, and a game engine, interpolate joint angles, which lets a planted foot dip or slide).
PLANT_KEYS_PER_SECOND = 30.0


def _remember_planted(pose: Any, plants: list[tuple[Any, _Feet]]) -> None:
    _PLANTED[id(pose)] = (pose, plants)
    if len(_PLANTED) > _MAX_PLANTED:
        del _PLANTED[next(iter(_PLANTED))]


def _planted(pose: Any) -> list[tuple[Any, _Feet]] | None:
    hit = _PLANTED.get(id(pose))
    if hit is None or hit[0] is not pose:
        return None
    return hit[1]


def _densify_planted(keys: Mapping[float, Any], seconds: float) -> dict[float, Any]:
    """Add planted in-between keys wherever a planted key meets its neighbour, rig by rig."""
    items = sorted((float(t), p) for t, p in keys.items())
    out: dict[float, Any] = {t: p for t, p in items}
    for (t0, p0), (t1, p1) in zip(items, items[1:]):
        a, b = _planted(p0) or [], _planted(p1) or []
        if not a and not b:
            continue
        rigs: list[Any] = []
        for rig, _ in a + b:
            if not any(rig is r for r in rigs):
                rigs.append(rig)
        plans = []
        for rig in rigs:
            off0 = next((f for r, f in a if r is rig), {})
            off1 = next((f for r, f in b if r is rig), {})
            names = sorted(set(off0) | set(off1))
            try:
                fk0 = dict(zip(names, _core._pose_bone_offsets(p0, rig, names)))
                fk1 = dict(zip(names, _core._pose_bone_offsets(p1, rig, names)))
            except ValueError:
                continue
            plans.append((rig, names, off0, off1, fk0, fk1))
        if not plans:
            continue
        steps = int(-(-(t1 - t0) * PLANT_KEYS_PER_SECOND // 1))
        for k in range(1, steps):
            u = k / steps
            t = round(t0 + (t1 - t0) * u, 6)
            # One rig's in-between carries the other rigs' bones by name; each rig then plants its feet.
            mid = _core._pose_between(p0, p1, u, plans[0][0])
            for rig, names, off0, off1, fk0, fk1 in plans:
                pairs = []
                for n in names:
                    s = off0.get(n, fk0[n])
                    e = off1.get(n, fk1[n])
                    pairs.append((n, tuple(s[i] + (e[i] - s[i]) * u for i in range(3))))
                try:
                    mid = _core._pose_plant(mid, rig, pairs, None)
                except ValueError:
                    pass
            out[t] = mid
    return out


def clip(name: str, seconds: float, keys: Any = None, *, loop: bool = True, morphs: Any = None, loose: Any = False) -> _core.Clip:
    """Create a keyframed animation Clip; `loose=True` (or a reason) allows `floating_when_moved` for it.

    Keys made with `pose.plant(...)` get planted in-between keys (30 a second) to their neighbours.
    """
    reason = _loose_reason(loose, _CLIP_LOOSE_REASON)
    if isinstance(keys, Mapping) and any(_planted(p) is not None for p in keys.values()):
        keys = _densify_planted(keys, float(seconds))
    made = _core.clip(name, seconds, keys, loop=loop, morphs=morphs)
    if reason is not None:
        _core.allow("floating_when_moved", f"clip:{made.name}", reason=reason)
    return made


def group(name: str, *parts: Any, loose: Any = False) -> _core.Group:
    """Create a named Group; `loose=True` (or a reason) allows `floating_when_moved` among its pieces."""
    from meshwright._person import expand_parts as _expand_person_parts

    reason = _loose_reason(loose, _GROUP_LOOSE_REASON)
    made = _core.group(name, *_expand_person_parts(parts))
    if reason is not None:
        _core.allow("floating_when_moved", made, reason=reason)
    return made


def _bone_names(sk: Any) -> set[str]:
    return {b.name for b in sk.bones}


def _find_rig(feet: Sequence[str]) -> Any:
    for sk in reversed(_SKELETONS):
        if all(f in _bone_names(sk) for f in feet):
            return sk
    raise ValueError(
        f"plant: no skeleton made in this script has the bones {list(feet)}; pass rig=<the mw.skeleton(...)>"
    )


def _plant(
    self: _core.Pose,
    feet: Sequence[str] | Mapping[str, Any],
    root: Any = None,
    *,
    rig: Any = None,
) -> _core.Pose:
    """Solve the leg chains so the named feet stay at their rest place while the root moves.

    `feet` is a list of foot bone names (each stays where it is at rest, level), or a dict of foot
    name -> move from its rest place (`{"foot_l": mw.Point(0, 0, 0.3)}`: a step forward).
    `root` moves the root bone (as `"root": mw.Point(...)` in `mw.pose`); without it the pose's own
    root move is kept. The leg is the foot bone's parent and grandparent; the knee bends the way it
    bends at rest. `rig` is found by the bone names when not given.
    """
    if isinstance(feet, str):
        feet = [feet]
    if isinstance(feet, Mapping):
        pairs = []
        for k, v in feet.items():
            if isinstance(v, (_core.Point, tuple, list)):
                pairs.append((str(k), tuple(v) if not isinstance(v, _core.Point) else (v.x, v.y, v.z)))
            else:
                raise TypeError(f"feet[{k!r}]: expected a move mw.Point(x, y, z), got {type(v).__name__}")
    else:
        pairs = [(str(f), (0.0, 0.0, 0.0)) for f in feet]
    if not pairs:
        raise ValueError("plant: feet must name at least one foot bone")
    sk = rig if rig is not None else _find_rig([p[0] for p in pairs])
    planted = _core._pose_plant(self, sk, pairs, root)
    # Plants made earlier on other rigs (a several-rig asset) stay; this rig's replace its own.
    earlier = [(r, f) for r, f in (_planted(self) or []) if r is not sk]
    _remember_planted(planted, earlier + [(sk, {n: tuple(float(c) for c in m) for n, m in pairs})])
    return planted


def install() -> None:
    _core.Pose.plant = _plant  # type: ignore[attr-defined]
