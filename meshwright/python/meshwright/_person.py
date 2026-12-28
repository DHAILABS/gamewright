"""Parametric rigged adult person (`mw.person`, slice 61)."""

from __future__ import annotations

from dataclasses import dataclass
import json
import os
import struct
from typing import Any, Mapping, Sequence

ENV_ANATOMY_DEFAULT = "MESHWRIGHT_ANATOMY_DEFAULT"


def _anatomy_default() -> tuple[bool, str]:
    """Read the default anatomy setting from `MESHWRIGHT_ANATOMY_DEFAULT` (`off` when unset)."""
    raw = os.environ.get(ENV_ANATOMY_DEFAULT)
    if raw is None or not raw.strip():
        return False, "off"
    val = raw.strip().lower()
    if val in ("on", "1", "true", "yes"):
        return True, "on"
    if val in ("off", "0", "false", "no"):
        return False, "off"
    raise ValueError(f"{ENV_ANATOMY_DEFAULT}: expected 'on' or 'off', got {raw!r}")

from meshwright import _core
from meshwright._person_bust import resolve as _resolve_bust_shape
from meshwright._person_keys import (
    normalize_morphs as _normalize_morphs_impl,
    resolve_morph_specs_for_core as _resolve_morph_specs_for_core,
)
from meshwright._rig import humanoid as _rig_humanoid

# Full range of human skin tones (default is neutral mid tone `"medium"`).
SKIN_TONES: dict[str, str] = {
    "porcelain": "#f0d7c4",
    "fair": "#e3bfa5",
    "light": "#d4a684",
    "warm": "#c4916c",
    "olive": "#b68c67",
    "tan": "#b5845e",
    "medium": "#a67a5b",
    "brown": "#8b5d40",
    "rich": "#70472f",
    "deep": "#563422",
    "ebony": "#3c2317",
}
_TONE_RAMP: tuple[str, ...] = (
    SKIN_TONES["porcelain"],
    SKIN_TONES["light"],
    SKIN_TONES["medium"],
    SKIN_TONES["brown"],
    SKIN_TONES["deep"],
    SKIN_TONES["ebony"],
)
_DEFAULT_SKIN_TONE = "medium"

# Slice 74 (faces F3): standard 15 facial expression & speech keys (VRM 1.0's 13 + afraid/disgusted).
VRM_EXPRESSIONS: tuple[str, ...] = (
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "blink",
    "blinkLeft",
    "blinkRight",
    "aa",
    "ih",
    "ou",
    "ee",
    "oh",
)
STANDARD_EXPRESSIONS: tuple[str, ...] = (
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "afraid",
    "disgusted",
    "blink",
    "blinkLeft",
    "blinkRight",
    "aa",
    "ih",
    "ou",
    "ee",
    "oh",
)


def _normalize_expressions(expressions: str | Sequence[str] | None) -> list[str]:
    if expressions is None:
        return []
    if isinstance(expressions, str):
        key = expressions.strip().lower()
        if key == "standard":
            return list(STANDARD_EXPRESSIONS)
        if key == "vrm":
            return list(VRM_EXPRESSIONS)
        if key in ("none", ""):
            return []
        raw = expressions.strip()
        if raw in STANDARD_EXPRESSIONS:
            return [raw]
        raise ValueError(
            f"expressions: unknown preset {expressions!r}; choose 'standard', 'vrm', 'none', "
            f"or a list of names from {', '.join(STANDARD_EXPRESSIONS)}"
        )
    if isinstance(expressions, (list, tuple, set)):
        out: list[str] = []
        seen: set[str] = set()
        for item in expressions:
            if not isinstance(item, str):
                raise TypeError(f"expressions: expected expression name str, got {type(item).__name__}")
            nm = item.strip()
            if nm not in STANDARD_EXPRESSIONS:
                raise ValueError(
                    f"expressions: unknown expression {item!r}; choose from {', '.join(STANDARD_EXPRESSIONS)}"
                )
            if nm not in seen:
                seen.add(nm)
                out.append(nm)
        return out
    raise TypeError(
        f"expressions: expected 'standard', 'vrm', 'none', or a list of names, got {type(expressions).__name__}"
    )

# Preset lever extremes for `morphs=["age", "weight", ...]` shorthand.
_MORPH_PRESETS: dict[str, tuple[str, dict[str, float]]] = {
    "age": ("age_90", {"age": 90.0}),
    "age_18": ("age_18", {"age": 18.0}),
    "age_57": ("age_57", {"age": 57.5}),
    "age_90": ("age_90", {"age": 90.0}),
    "weight": ("weight_1", {"weight": 1.0}),
    "weight_0": ("weight_0", {"weight": 0.0}),
    "weight_1": ("weight_1", {"weight": 1.0}),
    "weight_1.5": ("weight_1.5", {"weight": 1.5}),
    "weight_2": ("weight_2", {"weight": 2.0}),
    "muscle": ("muscle_1", {"muscle": 1.0}),
    "muscle_0": ("muscle_0", {"muscle": 0.0}),
    "muscle_1": ("muscle_1", {"muscle": 1.0}),
    "height": ("height_1", {"height": 1.0}),
    "height_0": ("height_0", {"height": 0.0}),
    "height_1": ("height_1", {"height": 1.0}),
    "head": ("head_1", {"head": 1.0}),
    "head_-1": ("head_-1", {"head": -1.0}),
    "head_1": ("head_1", {"head": 1.0}),
    "frame": ("frame_1", {"frame": 1.0}),
    "frame_-1": ("frame_-1", {"frame": -1.0}),
    "frame_1": ("frame_1", {"frame": 1.0}),
    "hips": ("hips_1", {"hips": 1.0}),
    "hips_-1": ("hips_-1", {"hips": -1.0}),
    "hips_1": ("hips_1", {"hips": 1.0}),
    "legs": ("legs_1", {"legs": 1.0}),
    "legs_-1": ("legs_-1", {"legs": -1.0}),
    "legs_1": ("legs_1", {"legs": 1.0}),
    "hunch": ("hunch_1", {"hunch": 1.0}),
    "hunch_0.5": ("hunch_0.5", {"hunch": 0.5}),
    "hunch_1": ("hunch_1", {"hunch": 1.0}),
    "bust": ("bust_1", {"bust": 1.0}),
    "bust_0": ("bust_0", {"bust": 0.0}),
    "bust_1": ("bust_1", {"bust": 1.0}),
    "firmness": ("firmness_0", {"firmness": 0.0}),
    "firmness_0": ("firmness_0", {"firmness": 0.0}),
    "firmness_1": ("firmness_1", {"firmness": 1.0}),
    "penis": ("penis_1", {"penis": 1.0}),
    "penis_0": ("penis_0", {"penis": 0.0}),
    "penis_1": ("penis_1", {"penis": 1.0}),
}

# Stepped preset expansion: minimal steps per lever keeping every span's worst in-between error
# strictly under 2.0 mm on both sexes (male & female).
_STEPPED_MORPH_PRESETS: dict[str, tuple[tuple[str, dict[str, float]], ...]] = {
    "age": (("age_18", {"age": 18.0}), ("age_57", {"age": 57.5}), ("age_90", {"age": 90.0})),
    "weight": (("weight_0", {"weight": 0.0}), ("weight_0.25", {"weight": 0.25}), ("weight_1", {"weight": 1.0})),
    "muscle": (("muscle_0", {"muscle": 0.0}), ("muscle_1", {"muscle": 1.0})),
    "height": (
        ("height_0", {"height": 0.0}),
        ("height_0.25", {"height": 0.25}),
        ("height_0.75", {"height": 0.75}),
        ("height_1", {"height": 1.0}),
    ),
    "head": (("head_-1", {"head": -1.0}), ("head_1", {"head": 1.0})),
    "frame": (("frame_-1", {"frame": -1.0}), ("frame_1", {"frame": 1.0})),
    "hips": (("hips_-1", {"hips": -1.0}), ("hips_1", {"hips": 1.0})),
    "legs": (("legs_-1", {"legs": -1.0}), ("legs_1", {"legs": 1.0})),
    "hunch": (
        ("hunch_0.25", {"hunch": 0.25}),
        ("hunch_0.5", {"hunch": 0.5}),
        ("hunch_0.75", {"hunch": 0.75}),
        ("hunch_1", {"hunch": 1.0}),
    ),
    "bust": (
        ("bust_0", {"bust": 0.0}),
        ("bust_0.25", {"bust": 0.25}),
        ("bust_0.75", {"bust": 0.75}),
        ("bust_1", {"bust": 1.0}),
    ),
    "firmness": (("firmness_0", {"firmness": 0.0}), ("firmness_1", {"firmness": 1.0})),
}


def _hex_to_rgb(h: str) -> tuple[int, int, int]:
    s = h.lstrip("#")
    return (int(s[0:2], 16), int(s[2:4], 16), int(s[4:6], 16))


def resolve_skin_tone(tone: str | float | int | None) -> str:
    """Resolve a skin tone name, `#rrggbb` hex, or `0..1` float (0=porcelain, 0.5=medium, 1=ebony)."""
    if tone is None:
        return SKIN_TONES[_DEFAULT_SKIN_TONE]
    if isinstance(tone, (int, float)) and not isinstance(tone, bool):
        t = float(tone)
        if not (0.0 <= t <= 1.0):
            raise ValueError(f"tone: numeric tone {t} must be between 0.0 (lightest) and 1.0 (darkest)")
        pos = t * (len(_TONE_RAMP) - 1)
        idx = min(int(pos), len(_TONE_RAMP) - 2)
        frac = pos - idx
        c0 = _hex_to_rgb(_TONE_RAMP[idx])
        c1 = _hex_to_rgb(_TONE_RAMP[idx + 1])
        r = int(round(c0[0] + (c1[0] - c0[0]) * frac))
        g = int(round(c0[1] + (c1[1] - c0[1]) * frac))
        b = int(round(c0[2] + (c1[2] - c0[2]) * frac))
        return f"#{r:02x}{g:02x}{b:02x}"
    if isinstance(tone, str):
        key = tone.strip().lower()
        if key in SKIN_TONES:
            return SKIN_TONES[key]
        if key.startswith("#") and len(key) == 7:
            int(key[1:], 16)
            return key
        raise ValueError(
            f"tone: unknown skin tone {tone!r}; choose from {', '.join(SKIN_TONES)}, "
            "pass a '#rrggbb' hex, or a float from 0.0 (lightest) to 1.0 (darkest)"
        )
    raise TypeError(f"tone: expected str, float, or None, got {type(tone).__name__}")


def _pt_tuple(p: Any) -> tuple[float, float, float]:
    return (float(p.x), float(p.y), float(p.z))


def _align_hinge(
    top: tuple[float, float, float],
    mid: tuple[float, float, float],
    end: tuple[float, float, float],
    fold_dir: tuple[float, float, float],
    min_bend_m: float = 0.022,
) -> tuple[float, float, float]:
    """Project `mid` onto the hinge plane spanned by `(end - top)` and `fold_dir`.

    Guarantees that the rest hinge axis `n0 = (mid - top) x (end - mid)` is strictly orthogonal
    to `fold_dir` (zero Z-tilt on knees/elbows) across every body shape, preventing
    `joint_bends_backward` on knock-kneed or wide-hip bodies.
    """
    ax = (end[0] - top[0], end[1] - top[1], end[2] - top[2])
    l2 = ax[0] * ax[0] + ax[1] * ax[1] + ax[2] * ax[2]
    if l2 < 1e-12:
        return mid
    rel = (mid[0] - top[0], mid[1] - top[1], mid[2] - top[2])
    t = (rel[0] * ax[0] + rel[1] * ax[1] + rel[2] * ax[2]) / l2
    on_line = (top[0] + t * ax[0], top[1] + t * ax[1], top[2] + t * ax[2])
    fd_dot = (fold_dir[0] * ax[0] + fold_dir[1] * ax[1] + fold_dir[2] * ax[2]) / l2
    f = (fold_dir[0] - fd_dot * ax[0], fold_dir[1] - fd_dot * ax[1], fold_dir[2] - fd_dot * ax[2])
    fl = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]) ** 0.5
    if fl < 1e-12:
        return mid
    fu = (f[0] / fl, f[1] / fl, f[2] / fl)
    bend = (mid[0] - on_line[0]) * fu[0] + (mid[1] - on_line[1]) * fu[1] + (mid[2] - on_line[2]) * fu[2]
    bend = max(bend, min_bend_m)
    return (on_line[0] + bend * fu[0], on_line[1] + bend * fu[1], on_line[2] + bend * fu[2])


def _landmarks_from_joints(
    joints: Mapping[str, Any],
    *,
    fingers: bool,
    asymmetric: bool = False,
) -> tuple[dict[str, Any], bool]:
    """Build `mw.rig.humanoid` landmarks from the cage's blended joints and exact surface fingertips.

    When `asymmetric=True` and left/right joints differ (e.g. an asymmetric `regions=` pull),
    returns `(landmarks, False)` with explicit `(left, right)` pairs for `mirror=False`.
    """
    sh_l = _pt_tuple(joints["l-shoulder"])
    el_l = _pt_tuple(joints["l-elbow"])
    wr_l = _pt_tuple(joints["l-hand"])
    hip_l = _pt_tuple(joints["l-upper-leg"])
    kn_l = _pt_tuple(joints["l-knee"])
    an_l = _pt_tuple(joints["l-ankle"])
    toe_l = _pt_tuple(joints["l-foot-1"])
    head_y = _pt_tuple(joints["head"])[1]
    bend_k = min(1.0, max(0.35, head_y / 1.65))
    el_l_a = _align_hinge(sh_l, el_l, wr_l, (0.0, 0.0, -1.0), min_bend_m=0.020 * bend_k)
    kn_l_a = _align_hinge(hip_l, kn_l, an_l, (0.0, 0.0, 1.0), min_bend_m=0.022 * bend_k)

    if asymmetric and "r-shoulder" in joints:
        sh_r = _pt_tuple(joints["r-shoulder"])
        el_r = _pt_tuple(joints["r-elbow"])
        wr_r = _pt_tuple(joints["r-hand"])
        hip_r = _pt_tuple(joints["r-upper-leg"])
        kn_r = _pt_tuple(joints["r-knee"])
        an_r = _pt_tuple(joints["r-ankle"])
        toe_r = _pt_tuple(joints["r-foot-1"])
        # Check whether left & right actually diverge (> 0.5 mm after X mirror).
        def _diff_lr(a: tuple[float, float, float], b: tuple[float, float, float]) -> bool:
            return abs(a[0] + b[0]) > 5e-4 or abs(a[1] - b[1]) > 5e-4 or abs(a[2] - b[2]) > 5e-4

        is_asym = any(
            _diff_lr(l_p, r_p)
            for l_p, r_p in (
                (sh_l, sh_r),
                (el_l, el_r),
                (wr_l, wr_r),
                (hip_l, hip_r),
                (kn_l, kn_r),
                (an_l, an_r),
                (toe_l, toe_r),
            )
        )
        if fingers and not is_asym and "r-middle-tip" in joints and "r-thumb-tip" in joints:
            is_asym = _diff_lr(_pt_tuple(joints["l-middle-tip"]), _pt_tuple(joints["r-middle-tip"])) or _diff_lr(
                _pt_tuple(joints["l-thumb-tip"]), _pt_tuple(joints["r-thumb-tip"])
            )
        if is_asym:
            el_r_a = _align_hinge(sh_r, el_r, wr_r, (0.0, 0.0, -1.0), min_bend_m=0.020 * bend_k)
            kn_r_a = _align_hinge(hip_r, kn_r, an_r, (0.0, 0.0, 1.0), min_bend_m=0.022 * bend_k)
            lm_a: dict[str, Any] = {
                "hips": _pt_tuple(joints["pelvis"]),
                "neck": _pt_tuple(joints["neck"]),
                "head": _pt_tuple(joints["head"]),
                "shoulder": (sh_l, sh_r),
                "elbow": (el_l_a, el_r_a),
                "wrist": (wr_l, wr_r),
                "hip": (hip_l, hip_r),
                "knee": (kn_l_a, kn_r_a),
                "ankle": (an_l, an_r),
                "toe": (toe_l, toe_r),
            }
            if fingers:
                lm_a["fingers"] = (_pt_tuple(joints["l-middle-tip"]), _pt_tuple(joints["r-middle-tip"]))
                lm_a["thumb"] = (_pt_tuple(joints["l-thumb-tip"]), _pt_tuple(joints["r-thumb-tip"]))
            return lm_a, False

    lm: dict[str, Any] = {
        "hips": _pt_tuple(joints["pelvis"]),
        "neck": _pt_tuple(joints["neck"]),
        "head": _pt_tuple(joints["head"]),
        "shoulder": sh_l,
        "elbow": el_l_a,
        "wrist": wr_l,
        "hip": hip_l,
        "knee": kn_l_a,
        "ankle": an_l,
        "toe": toe_l,
    }
    if fingers:
        lm["fingers"] = _pt_tuple(joints["l-middle-tip"])
        lm["thumb"] = _pt_tuple(joints["l-thumb-tip"])
    return lm, True


def _normalize_morphs(
    morphs: str | Sequence[str] | Mapping[str, Mapping[str, Any]] | None,
    *,
    stepped: bool = False,
) -> dict[str, dict[str, Any]] | None:
    return _normalize_morphs_impl(
        morphs,
        presets=_MORPH_PRESETS,
        stepped_presets=_STEPPED_MORPH_PRESETS,
        stepped=stepped,
    )


def _merge_point_moves(
    existing: tuple[tuple[int, tuple[float, float, float]], ...],
    extra: Mapping[int, Any] | Sequence[tuple[int, Any]] | None,
) -> tuple[tuple[int, tuple[float, float, float]], ...]:
    acc: dict[int, list[float]] = {i: [v[0], v[1], v[2]] for i, v in existing}
    if extra is None:
        return existing
    items = extra.items() if isinstance(extra, Mapping) else extra
    for idx_raw, vec in items:
        idx = int(idx_raw)
        if hasattr(vec, "x") and hasattr(vec, "y") and hasattr(vec, "z"):
            dx, dy, dz = float(vec.x), float(vec.y), float(vec.z)
        else:
            dx, dy, dz = float(vec[0]), float(vec[1]), float(vec[2])
        if idx in acc:
            acc[idx][0] += dx
            acc[idx][1] += dy
            acc[idx][2] += dz
        else:
            acc[idx] = [dx, dy, dz]
    return tuple((k, (v[0], v[1], v[2])) for k, v in sorted(acc.items()))


@dataclass(frozen=True)
class Person:
    """A rigged adult human figure returned by `mw.person(...)`.

    Pass directly to `mw.asset("name", p, clips=[p.clip("walk")])` (expands to `[p.rig, p.body]`).
    """

    name: str
    sex: str
    body: _core.Part
    rig: _core.Skeleton
    joints: dict[str, _core.Point]
    creases: dict[str, list[_core.Point]]
    height_m: float
    weight: float
    hunch: float
    self_check: dict[str, Any]
    stretch: dict[str, Any]
    morph_errors: dict[str, float]
    beyond_human: tuple[dict[str, Any], ...]
    body_point_count: int
    _ground_dy: float
    _build_kwargs: dict[str, Any]
    _plan: Any
    _cache: dict[str, Any]

    @property
    def anatomy(self) -> bool:
        return bool(self._plan.anatomy)

    @property
    def anatomy_default(self) -> str:
        return str(self._plan.anatomy_default)

    @property
    def advice(self) -> tuple[str, ...]:
        return tuple(self._plan.advice)

    @property
    def body_point_ids(self) -> tuple[int, ...]:
        v = self._cache.get("body_point_ids")
        if v is None:
            v = tuple(self._plan.body_point_ids)
            self._cache["body_point_ids"] = v
        return v

    @property
    def crotch_anchors(self) -> dict[int, dict[str, Any]]:
        v = self._cache.get("crotch_anchors")
        if v is None:
            v = {int(a["point"]): dict(a) for a in self._plan.crotch_anchors}
            self._cache["crotch_anchors"] = v
        return v

    @property
    def face_landmarks(self) -> dict[str, dict[str, Any]]:
        """Anatomical face landmarks on the outer body surface: `{name: {"point": Point, "body_point": int}}`."""
        v = self._cache.get("face_landmarks")
        if v is None:
            v = {str(k): dict(val) for k, val in self._plan.face_landmarks.items()}
            self._cache["face_landmarks"] = v
        return v

    @property
    def expressions(self) -> tuple[str, ...]:
        """Ordered facial expression and speech shape key names built on this person."""
        return tuple(_normalize_expressions(self._build_kwargs.get("expressions", "standard")))

    @property
    def face_rig(self) -> dict[str, Any]:
        """Eye and jaw look-at rig geometry in the `Head` bone's frame (centres, forward/up axes,
        gaze limits `±30°` yaw / `+20°` up / `-25°` down, per-socket safe clamp, and upper-lid follow)."""
        v = self._cache.get("face_rig")
        if v is None:
            raw = _core._person_face_rig_json(self._plan, self.rig)
            v = json.loads(raw) if raw else {}
            self._cache["face_rig"] = v
        return json.loads(json.dumps(v))

    @property
    def _cage_points(self) -> tuple[tuple[float, float, float], ...]:
        v = self._cache.get("cage_points")
        if v is None:
            v = tuple(self._plan.cage_points)
            self._cache["cage_points"] = v
        return v

    @property
    def _cage_faces(self) -> tuple[tuple[int, ...], ...]:
        v = self._cache.get("cage_faces")
        if v is None:
            v = tuple(tuple(f) for f in self._plan.cage_faces)
            self._cache["cage_faces"] = v
        return v

    @property
    def _surface_points(self) -> tuple[tuple[float, float, float], ...]:
        v = self._cache.get("surface_points")
        if v is None:
            v = tuple(self._plan.surface_points)
            self._cache["surface_points"] = v
        return v

    @property
    def _surface_faces(self) -> tuple[tuple[int, ...], ...]:
        v = self._cache.get("surface_faces")
        if v is None:
            v = tuple(tuple(f) for f in self._plan.surface_faces)
            self._cache["surface_faces"] = v
        return v

    def bone(self, name: str) -> _core.Bone:
        return self.rig.bone(name)

    def bind(
        self,
        *parts: Any,
        follow_skin: bool = False,
        bone: Any = None,
        over: Any = None,
        regions: Sequence[str] | str | None = None,
        push: bool = True,
        push_limit: float | Mapping[str, float] | None = None,
        seat: Any = None,
        anchor: Any = None,
        seat_point: Any = None,
        covers: Sequence[str | int] | None = None,
        side: str = "inside",
        point_map: Mapping[int, int] | Sequence[int] | None = None,
        anchors: Mapping[int, Any] | Sequence[Any] | None = None,
        point_space: str = "point",
        clearance: float | None = None,
        hides: bool | Sequence[str] | str | None = None,
    ) -> Any:
        """Bind parts or groups to this person's rig.

        With `follow_skin=True`, each garment point is tied to the nearest point on the body's
        surface (a triangle and barycentric weights blending those three body points' skin weights),
        and any garment point that sits inside the skin or closer than `clearance` (default: the
        garment's own median clearance, at least 1.5 mm) is pushed outward over the skin/anatomy
        at bind time so one garment fits both `anatomy=False` and `anatomy=True`.

        Pass `over=shirt` (or `over=[undershirt, shirt]` in inner-to-outer order) to layer an outer
        garment over one or more inner garments: outer vertices inside or closer than `clearance`
        to the inner layer(s) are pushed out over them at bind time, and the outer garment follows
        the inner layer's deformation.

        Pass `anchors` (`{garment_idx: ((b0, b1, b2), (w0, w1, w2))}` or `PointAnchor` dicts) to
        supply explicit barycentric triangle ties, or `point_map` for single-point ties. Set
        `point_space="body"` when indices are `_BODY_POINT` numbers (which are disjoint across
        `anatomy=False` and `anatomy=True`: shared body points are `0..body_point_count-1`,
        anatomy points follow immediately, and the smooth crotch cap of `anatomy=False` is
        numbered after the last anatomy number of that sex).
        """
        def _to_xyz(pt: Any) -> tuple[float, float, float]:
            if hasattr(pt, "x") and hasattr(pt, "y") and hasattr(pt, "z"):
                return (float(pt.x), float(pt.y), float(pt.z))
            if isinstance(pt, (list, tuple)) and len(pt) == 3:
                return (float(pt[0]), float(pt[1]), float(pt[2]))
            raise TypeError(f"expected Point or (x, y, z) tuple, got {type(pt).__name__}")

        def _split_covers(cov: Any) -> tuple[list[str], list[int]]:
            if cov is None:
                return [], []
            if isinstance(cov, (str, int)):
                cov = [cov]
            regs: list[str] = []
            bps: list[int] = []
            for item in cov:
                if isinstance(item, int) and not isinstance(item, bool):
                    bps.append(int(item))
                else:
                    regs.append(str(item))
            return regs, bps

        def _maybe_tag_seat(bound_obj: Any) -> Any:
            out_obj = bound_obj
            if seat is not None:
                seat_name = seat if isinstance(seat, str) else getattr(seat, "name", None)
                if not seat_name:
                    raise ValueError("seat: expected a named Part, Group, or part name string")
                anc_t = None if anchor is None else _to_xyz(anchor)
                sp_t = None if seat_point is None else _to_xyz(seat_point)
                s_parts_obj = None if isinstance(seat, str) else seat
                out_obj = _core._tag_attachment(out_obj, str(seat_name), anc_t, sp_t, s_parts_obj)
            if covers is not None:
                cov_regs, cov_bps = _split_covers(covers)
                out_obj = _core._tag_panel_cover(out_obj, cov_regs, cov_bps, str(side))
            if hides is not None:
                if isinstance(hides, bool):
                    out_obj = _core._tag_hide_mask(out_obj, "all" if hides else "disabled", None)
                elif isinstance(hides, str):
                    out_obj = _core._tag_hide_mask(out_obj, "regions", [hides])
                else:
                    h_regs = [str(r) for r in hides]
                    out_obj = _core._tag_hide_mask(
                        out_obj,
                        "regions" if h_regs else "disabled",
                        h_regs,
                    )
            return out_obj

        if not follow_skin and over is None and point_map is None and anchors is None:
            flat_nb: list[Any] = []
            for it in parts:
                if isinstance(it, (list, tuple)):
                    flat_nb.extend(it)
                else:
                    flat_nb.append(it)
            if not flat_nb:
                raise TypeError("bind: give at least one part")
            out_w = []
            for it in flat_nb:
                wname = getattr(it, "name", None) or "garment"
                if bone is not None:
                    b_obj = self.bone(bone) if isinstance(bone, str) else bone
                    bound_it = it.on(b_obj)
                elif getattr(it, "bone", None) is not None:
                    bound_it = it
                else:
                    bound_it = self.rig.bind(it)
                out_w.append(_maybe_tag_seat(_core._tag_wearable(bound_it, str(wname))))
            return out_w[0] if len(parts) == 1 and not isinstance(parts[0], (list, tuple)) else out_w
        ps = point_space.strip().lower()
        if ps not in ("point", "body"):
            raise ValueError(f"point_space: unknown {point_space!r}; choose 'point' or 'body'")
        body_to_pt = {bid: pid for pid, bid in enumerate(self.body_point_ids)} if ps == "body" else None

        eff_map = point_map
        if eff_map is not None and body_to_pt is not None:
            if isinstance(eff_map, Mapping):
                eff_map = {
                    int(k): body_to_pt[int(v)]
                    for k, v in eff_map.items()
                    if int(v) in body_to_pt
                }
            else:
                eff_map = {
                    i: body_to_pt[int(v)]
                    for i, v in enumerate(eff_map)
                    if int(v) in body_to_pt
                }

        eff_anchors: dict[int, tuple[tuple[int, int, int], tuple[float, float, float]]] | None = None
        if anchors is not None:
            eff_anchors = {}
            items = anchors.items() if isinstance(anchors, Mapping) else enumerate(anchors)
            for gi_raw, entry in items:
                if entry is None:
                    continue
                gi = int(gi_raw)
                if isinstance(entry, Mapping):
                    raw_pts = entry.get("body_points", entry.get("points"))
                    raw_wts = entry.get("weights")
                else:
                    raw_pts, raw_wts = entry
                if raw_pts is None or raw_wts is None or len(raw_pts) != 3 or len(raw_wts) != 3:
                    raise ValueError(f"anchors[{gi}]: expected 3 body point indices and 3 weights")
                if body_to_pt is not None:
                    if not all(int(b) in body_to_pt for b in raw_pts):
                        # Smooth-cap or anatomy-only ID not on this body: let closest-surface barycentric tie handle it.
                        continue
                    pts3 = (body_to_pt[int(raw_pts[0])], body_to_pt[int(raw_pts[1])], body_to_pt[int(raw_pts[2])])
                else:
                    pts3 = (int(raw_pts[0]), int(raw_pts[1]), int(raw_pts[2]))
                wts3 = (float(raw_wts[0]), float(raw_wts[1]), float(raw_wts[2]))
                eff_anchors[gi] = (pts3, wts3)

        flat: list[Any] = []
        for it in parts:
            if isinstance(it, (list, tuple)):
                flat.extend(it)
            else:
                flat.append(it)
        if not flat:
            raise TypeError("bind: give at least one part")
        reg_list: list[str] | None = None
        if regions is not None:
            reg_list = [regions] if isinstance(regions, str) else [str(r) for r in regions]
        out = [
            _maybe_tag_seat(
                _core._person_bind_layered(
                    self.body,
                    self.rig,
                    it,
                    over,
                    eff_map,
                    eff_anchors,
                    None if clearance is None else float(clearance),
                    reg_list,
                    bool(push),
                    push_limit,
                )
            )
            for it in flat
        ]
        return out[0] if len(parts) == 1 and not isinstance(parts[0], (list, tuple)) else out

    def fit(
        self,
        garment: Any,
        *,
        clips: Any = None,
        over: Any = None,
        covers: Sequence[str | int] | None = None,
        side: str = "inside",
        seat: Any = None,
        anchor: Any = None,
        seat_point: Any = None,
    ) -> dict[str, Any]:
        """Measure garment fit against this person (and any `over=` inner layers) at rest and in `clips`.

        Pass `covers=["back", "shoulders"]` (region names and/or `_BODY_POINT` IDs) and
        `side="inside"|"outside"` for open panels (cloaks, capes, aprons) to measure interior
        wrong-side crossings separately from points passing beyond the panel's perimeter edge.

        Pass `seat=belt` (with optional `anchor=`/`seat_point=`) or fit an attachment bound with
        `seat=` to include both sides' triangles, barycentric coordinates, and per-key separation
        series under `report["seat"]`.
        """
        if isinstance(garment, _core.Group):
            gparts = list(garment.parts)
            if len(gparts) == 1:
                garment = gparts[0]
            elif not gparts:
                raise ValueError("fit: group contains no parts")
            else:
                entries = [
                    self.fit(
                        gp,
                        clips=clips,
                        over=over,
                        covers=covers,
                        side=side,
                        seat=seat,
                        anchor=anchor,
                        seat_point=seat_point,
                    )
                    for gp in gparts
                ]
                total_pts = sum(e["total_points"] for e in entries)
                pts_in = sum(e["points_inside"] for e in entries)
                rest_pts_in = sum(e.get("rest_points_inside", 0) for e in entries)
                frames_checked = max((e.get("frames_checked", 1) for e in entries), default=1)
                deepest = max((e["deepest_mm"] for e in entries), default=0.0)
                worst = max(entries, key=lambda e: e["deepest_mm"])
                by_bp: dict[int, dict[str, Any]] = {}
                for e in entries:
                    for bp in e.get("outside_body_points", ()):
                        bid = int(bp["id"])
                        if bid not in by_bp or bp["depth_mm"] > by_bp[bid]["depth_mm"]:
                            by_bp[bid] = dict(bp)
                sorted_ids = sorted(by_bp.keys())
                # Aggregate per-clip breakdown (`by_clip`) and worst simultaneous counts across parts.
                clip_names: list[str] = sorted({cn for e in entries for cn in e.get("by_clip", {})})
                by_clip_agg: dict[str, dict[str, Any]] = {}
                for cn in clip_names:
                    c_list = [e["by_clip"][cn] for e in entries if cn in e.get("by_clip", {})]
                    c_bp: dict[int, dict[str, Any]] = {}
                    c_groin: dict[int, dict[str, Any]] = {}
                    for ce in c_list:
                        for bp in ce.get("outside_body_points", ()):
                            bid = int(bp["id"])
                            if bid not in c_bp or bp["depth_mm"] > c_bp[bid]["depth_mm"]:
                                c_bp[bid] = dict(bp)
                        for gv in ce.get("groin_violations", ()):
                            bid = int(gv["id"])
                            if bid not in c_groin or gv["depth_mm"] > c_groin[bid]["depth_mm"]:
                                c_groin[bid] = dict(gv)
                    c_ids = sorted(c_bp.keys())
                    c_worst = max(c_list, key=lambda ce: ce["deepest_mm"])
                    c_ws_list = [ce["worst_simultaneous"] for ce in c_list if ce.get("worst_simultaneous")]
                    c_bws_list = [ce["body_worst_simultaneous"] for ce in c_list if ce.get("body_worst_simultaneous")]
                    by_clip_agg[cn] = {
                        "frames_checked": max((ce["frames_checked"] for ce in c_list), default=1),
                        "points_inside": sum(ce["points_inside"] for ce in c_list),
                        "body_points_inside": sum(ce.get("body_points_inside", 0) for ce in c_list),
                        "worst_simultaneous": (
                            max(c_ws_list, key=lambda w: w["points_inside"]) if c_ws_list else None
                        ),
                        "body_worst_simultaneous": (
                            max(c_bws_list, key=lambda w: w["points_inside"]) if c_bws_list else None
                        ),
                        "deepest_mm": c_worst["deepest_mm"],
                        "deepest_where": c_worst.get("deepest_where"),
                        "outside_body_point_ids": c_ids,
                        "outside_body_point_names": [c_bp[bid]["name"] for bid in c_ids],
                        "outside_body_points": [c_bp[bid] for bid in c_ids],
                        "groin_violations": [c_groin[bid] for bid in sorted(c_groin.keys())],
                    }
                ws_all = [e["worst_simultaneous"] for e in entries if e.get("worst_simultaneous")]
                bws_all = [
                    e["against_body"]["worst_simultaneous"]
                    for e in entries
                    if e.get("against_body", {}).get("worst_simultaneous")
                ]
                push_entries = [e["push"] for e in entries if e.get("push")]
                push_agg = None
                if push_entries:
                    worst_p = max(push_entries, key=lambda pr: pr.get("max_move_mm", 0.0))
                    all_clipped = [ev for pr in push_entries for ev in pr.get("clipped", ())]
                    all_clipped.sort(key=lambda ev: (-ev.get("requested_mm", 0.0), ev.get("outer_vertex", 0)))
                    merged_lims: dict[str, float] = {}
                    for pr in push_entries:
                        merged_lims.update(pr.get("limits_mm", {}))
                    push_agg = {
                        "part": garment.name,
                        "push_enabled": any(pr.get("push_enabled", True) for pr in push_entries),
                        "regions": list(push_entries[0].get("regions", ())),
                        "total_vertices": sum(pr.get("total_vertices", 0) for pr in push_entries),
                        "vertices_moved": sum(pr.get("vertices_moved", 0) for pr in push_entries),
                        "max_move_mm": worst_p.get("max_move_mm", 0.0),
                        "max_move_where": worst_p.get("max_move_where"),
                        "limits_mm": merged_lims,
                        "clipped_count": len(all_clipped),
                        "max_unclipped_mm": max((pr.get("max_unclipped_mm", 0.0) for pr in push_entries), default=0.0),
                        "clipped": all_clipped,
                        "parts": push_entries,
                    }
                seat_entries = [e["seat"] for e in entries if e.get("seat")]
                seat_worst = (
                    max(seat_entries, key=lambda s: s.get("max_slip_mm", 0.0))
                    if seat_entries
                    else None
                )
                ground_entries = [e["ground"] for e in entries if e.get("ground")]
                ground_agg = None
                ground_lr_agg: dict[str, Any] = {}
                if ground_entries:
                    def _pick_lower(a: Any, b: Any) -> Any:
                        if a is None:
                            return b
                        if b is None:
                            return a
                        return a if a["height_mm"] <= b["height_mm"] else b

                    def _merge_row(rows: list[dict[str, Any]]) -> tuple[dict[str, Any], dict[str, Any]]:
                        base = rows[0]
                        bl = base.get("bare_left")
                        br = base.get("bare_right")
                        dl = None
                        dr = None
                        for r in rows:
                            dl = _pick_lower(dl, r.get("dressed_left"))
                            dr = _pick_lower(dr, r.get("dressed_right"))
                        dip = 0.0
                        if bl and dl:
                            dip = max(dip, max(0.0, bl["height_mm"] - dl["height_mm"]))
                        if br and dr:
                            dip = max(dip, max(0.0, br["height_mm"] - dr["height_mm"]))
                        bl_mm = bl["height_mm"] if bl else None
                        br_mm = br["height_mm"] if br else None
                        dl_mm = dl["height_mm"] if dl else None
                        dr_mm = dr["height_mm"] if dr else None
                        krow = {
                            "key": base["key"],
                            "time_s": base["time_s"],
                            "bare_left": bl,
                            "bare_right": br,
                            "dressed_left": dl,
                            "dressed_right": dr,
                            "bare_left_right_mm": [bl_mm, br_mm],
                            "dressed_left_right_mm": [dl_mm, dr_mm],
                            "shoe_dip_contribution_mm": round(dip, 3),
                        }
                        lrow = {
                            "key": base["key"],
                            "time_s": base["time_s"],
                            "bare_left_mm": bl_mm,
                            "bare_right_mm": br_mm,
                            "dressed_left_mm": dl_mm,
                            "dressed_right_mm": dr_mm,
                            "left_mm": dl_mm if dl_mm is not None else bl_mm,
                            "right_mm": dr_mm if dr_mm is not None else br_mm,
                            "bare_left_vertex": bl["vertex_name"] if bl else None,
                            "bare_right_vertex": br["vertex_name"] if br else None,
                            "dressed_left_vertex": dl["vertex_name"] if dl else None,
                            "dressed_right_vertex": dr["vertex_name"] if dr else None,
                        }
                        return krow, lrow

                    rest_k, rest_lr = _merge_row([g["rest"] for g in ground_entries])
                    ground_lr_agg["rest"] = [rest_lr]
                    parts_l: list[str] = []
                    parts_r: list[str] = []
                    for g in ground_entries:
                        for pn in g.get("dressed_parts_left", []):
                            if pn not in parts_l:
                                parts_l.append(pn)
                        for pn in g.get("dressed_parts_right", []):
                            if pn not in parts_r:
                                parts_r.append(pn)
                    by_clip_g: dict[str, Any] = {}
                    ov_dl: tuple[float, str, int, str] | None = None
                    ov_dip = (0.0, None, None, None)
                    clip_names_g = list(ground_entries[0].get("by_clip", {}).keys())
                    for cn in clip_names_g:
                        n_keys = len(ground_entries[0]["by_clip"][cn]["by_key"])
                        m_rows = []
                        m_lrs = []
                        c_dl: tuple[float, int, str] | None = None
                        c_dl_l: float | None = None
                        c_dl_r: float | None = None
                        c_dip = (0.0, None, None)
                        for ki in range(n_keys):
                            kr, lr = _merge_row([g["by_clip"][cn]["by_key"][ki] for g in ground_entries])
                            m_rows.append(kr)
                            m_lrs.append(lr)
                            for side, bpt, dpt in (
                                ("left", kr["bare_left"], kr["dressed_left"]),
                                ("right", kr["bare_right"], kr["dressed_right"]),
                            ):
                                if dpt is not None:
                                    h_mm = dpt["height_mm"]
                                    if c_dl is None or h_mm < c_dl[0]:
                                        c_dl = (h_mm, ki, side)
                                    if side == "left":
                                        c_dl_l = h_mm if c_dl_l is None else min(c_dl_l, h_mm)
                                    else:
                                        c_dl_r = h_mm if c_dl_r is None else min(c_dl_r, h_mm)
                                    if ov_dl is None or h_mm < ov_dl[0]:
                                        ov_dl = (h_mm, cn, ki, side)
                                    if bpt is not None:
                                        contrib = round(max(0.0, bpt["height_mm"] - h_mm), 3)
                                        if contrib > c_dip[0]:
                                            c_dip = (contrib, ki, side)
                                        if contrib > ov_dip[0]:
                                            ov_dip = (contrib, cn, ki, side)
                        ground_lr_agg[cn] = m_lrs
                        base_c = ground_entries[0]["by_clip"][cn]
                        by_clip_g[cn] = {
                            "keys_checked": len(m_rows),
                            "bare_lowest_mm": base_c.get("bare_lowest_mm"),
                            "bare_lowest_key": base_c.get("bare_lowest_key"),
                            "bare_lowest_side": base_c.get("bare_lowest_side"),
                            "bare_gap_mm": base_c.get("bare_gap_mm"),
                            "dressed_lowest_mm": c_dl[0] if c_dl else None,
                            "dressed_lowest_key": c_dl[1] if c_dl else None,
                            "dressed_lowest_side": c_dl[2] if c_dl else None,
                            "dressed_gap_mm": round(max(0.0, c_dl[0]), 3) if c_dl else None,
                            "dressed_left_lowest_mm": c_dl_l,
                            "dressed_left_gap_mm": round(max(0.0, c_dl_l), 3) if c_dl_l is not None else None,
                            "dressed_right_lowest_mm": c_dl_r,
                            "dressed_right_gap_mm": round(max(0.0, c_dl_r), 3) if c_dl_r is not None else None,
                            "max_shoe_dip_contribution_mm": c_dip[0],
                            "max_shoe_dip_key": c_dip[1],
                            "max_shoe_dip_side": c_dip[2],
                            "by_key": m_rows,
                        }
                    if not clip_names_g:
                        for side, bpt, dpt in (
                            ("left", rest_k["bare_left"], rest_k["dressed_left"]),
                            ("right", rest_k["bare_right"], rest_k["dressed_right"]),
                        ):
                            if dpt is not None:
                                h_mm = dpt["height_mm"]
                                if ov_dl is None or h_mm < ov_dl[0]:
                                    ov_dl = (h_mm, "rest", 0, side)
                                if bpt is not None:
                                    contrib = round(max(0.0, bpt["height_mm"] - h_mm), 3)
                                    if contrib > ov_dip[0]:
                                        ov_dip = (contrib, "rest", 0, side)
                    g0 = ground_entries[0]
                    ground_agg = {
                        "dressed_parts_left": parts_l,
                        "dressed_parts_right": parts_r,
                        "rest": rest_k,
                        "bare_lowest_mm": g0.get("bare_lowest_mm"),
                        "bare_lowest_clip": g0.get("bare_lowest_clip"),
                        "bare_lowest_key": g0.get("bare_lowest_key"),
                        "bare_lowest_side": g0.get("bare_lowest_side"),
                        "bare_gap_mm": g0.get("bare_gap_mm"),
                        "dressed_lowest_mm": ov_dl[0] if ov_dl else None,
                        "dressed_lowest_clip": ov_dl[1] if ov_dl else None,
                        "dressed_lowest_key": ov_dl[2] if ov_dl else None,
                        "dressed_lowest_side": ov_dl[3] if ov_dl else None,
                        "dressed_gap_mm": round(max(0.0, ov_dl[0]), 3) if ov_dl else None,
                        "max_shoe_dip_contribution_mm": ov_dip[0],
                        "max_shoe_dip_clip": ov_dip[1],
                        "max_shoe_dip_key": ov_dip[2],
                        "max_shoe_dip_side": ov_dip[3],
                        "by_clip": by_clip_g,
                        "ground_mm_left_right": ground_lr_agg,
                    }
                out_grp: dict[str, Any] = {
                    "garment": garment.name,
                    "parts": entries,
                    "total_points": total_pts,
                    "frames_checked": frames_checked,
                    "points_inside": pts_in,
                    "rest_points_inside": rest_pts_in,
                    "worst_simultaneous": (
                        max(ws_all, key=lambda w: w["points_inside"]) if ws_all else None
                    ),
                    "share_inside": round(pts_in / total_pts, 4) if total_pts else 0.0,
                    "deepest_mm": deepest,
                    "deepest_where": worst.get("deepest_where"),
                    "against_body": {
                        "points_inside": sum(e.get("against_body", {}).get("points_inside", 0) for e in entries),
                        "worst_simultaneous": (
                            max(bws_all, key=lambda w: w["points_inside"]) if bws_all else None
                        ),
                    },
                    "outside_body_point_ids": sorted_ids,
                    "outside_body_point_names": [by_bp[bid]["name"] for bid in sorted_ids],
                    "outside_body_points": [by_bp[bid] for bid in sorted_ids],
                    "by_clip": by_clip_agg,
                    "push": push_agg,
                    "seat": seat_worst,
                    "hidden_triangles": sum(int(e.get("hidden_triangles", 0)) for e in entries),
                }
                if ground_agg is not None:
                    out_grp["ground"] = ground_agg
                    out_grp["ground_mm_left_right"] = ground_lr_agg
                key_names_agg: list[str] = sorted({kn for e in entries for kn in e.get("by_key", {})})
                if key_names_agg:
                    by_key_agg: dict[str, dict[str, Any]] = {}
                    for kn in key_names_agg:
                        k_list = [e["by_key"][kn] for e in entries if kn in e.get("by_key", {})]
                        k_worst = max(k_list, key=lambda ke: ke["deepest_mm"])
                        k_entry: dict[str, Any] = {
                            "points_inside": sum(ke["points_inside"] for ke in k_list),
                            "deepest_mm": k_worst["deepest_mm"],
                        }
                        if k_worst.get("deepest_where") is not None:
                            k_entry["deepest_where"] = k_worst["deepest_where"]
                        by_key_agg[kn] = k_entry
                    out_grp["by_key"] = by_key_agg
                return out_grp
        cov_regs: list[str] | None = None
        cov_bps: list[int] | None = None
        if covers is not None:
            items_c = [covers] if isinstance(covers, (str, int)) else list(covers)
            cov_regs = [str(x) for x in items_c if not (isinstance(x, int) and not isinstance(x, bool))]
            cov_bps = [int(x) for x in items_c if isinstance(x, int) and not isinstance(x, bool)]

        def _fit_xyz(pt: Any) -> tuple[float, float, float]:
            if hasattr(pt, "x") and hasattr(pt, "y") and hasattr(pt, "z"):
                return (float(pt.x), float(pt.y), float(pt.z))
            if isinstance(pt, (list, tuple)) and len(pt) == 3:
                return (float(pt[0]), float(pt[1]), float(pt[2]))
            raise TypeError(f"expected Point or (x, y, z) tuple, got {type(pt).__name__}")

        seat_name_s: str | None = None
        seat_parts_arg: Any = None
        if seat is not None:
            seat_name_s = seat if isinstance(seat, str) else getattr(seat, "name", None)
            if not seat_name_s:
                raise ValueError("seat: expected a named Part, Group, or part name string")
            seat_parts_arg = None if isinstance(seat, str) else seat
        anc_arg = None if anchor is None else _fit_xyz(anchor)
        sp_arg = None if seat_point is None else _fit_xyz(seat_point)

        rep_json, _elapsed_ms = _core._person_fit(
            self.body,
            self.rig,
            garment,
            over,
            clips,
            cov_regs,
            cov_bps,
            side if covers is not None else None,
            seat_name_s,
            seat_parts_arg,
            anc_arg,
            sp_arg,
        )
        return json.loads(rep_json)

    def surface(self) -> tuple[list[tuple[float, float, float]], list[list[int]]]:
        """Return `(verts, faces)` of the subdivided body surface in exact `_POINT` order."""
        return (list(self._surface_points), [list(f) for f in self._surface_faces])

    def cage(self) -> tuple[list[tuple[float, float, float]], list[list[int]]]:
        """Return `(verts, faces)` of the unsubdivided control cage in exact point order."""
        return (list(self._cage_points), [list(f) for f in self._cage_faces])

    def move_points(
        self,
        moves: Mapping[int, Any] | Sequence[tuple[int, Any]],
        *,
        space: str = "surface",
    ) -> Person:
        """Return a new `Person` with selected points offset by `(dx, dy, dz)` metres, keeping `_POINT`.

        - `space="surface"` (default): moves subdivided surface vertices directly after smoothing.
        - `space="cage"`: moves control-cage vertices before Catmull-Clark smoothing and re-subdivides.
        """
        sp = space.strip().lower()
        if sp == "surface":
            new_body = self.body.move_points(moves)
            merged_s = _merge_point_moves(self._build_kwargs.get("surface_moves") or (), moves)
            new_s_pts = list(self._surface_points)
            items = moves.items() if isinstance(moves, Mapping) else moves
            for idx_raw, vec in items:
                idx = int(idx_raw)
                dx, dy, dz = (
                    (float(vec.x), float(vec.y), float(vec.z))
                    if hasattr(vec, "x")
                    else (float(vec[0]), float(vec[1]), float(vec[2]))
                )
                ox, oy, oz = new_s_pts[idx]
                new_s_pts[idx] = (ox + dx, oy + dy, oz + dz)
            kw = dict(self._build_kwargs)
            kw["surface_moves"] = merged_s
            new_cache = dict(self._cache)
            new_cache["surface_points"] = tuple(new_s_pts)
            new_cache.pop("face_landmarks", None)
            return Person(
                name=self.name,
                sex=self.sex,
                body=new_body,
                rig=self.rig,
                joints=self.joints,
                creases=self.creases,
                height_m=self.height_m,
                weight=self.weight,
                hunch=self.hunch,
                self_check=self.self_check,
                stretch=self.stretch,
                morph_errors=self.morph_errors,
                beyond_human=self.beyond_human,
                body_point_count=self.body_point_count,
                _ground_dy=self._ground_dy,
                _build_kwargs=kw,
                _plan=self._plan,
                _cache=new_cache,
            )
        if sp == "cage":
            kw = dict(self._build_kwargs)
            kw["cage_moves"] = _merge_point_moves(kw.get("cage_moves") or (), moves)
            return person(**kw)
        raise ValueError(f"space: unknown {space!r}; choose 'surface' or 'cage'")

    def hand(
        self, side: str, pose: str, *, amount: float = 1.0,
        diameter: float | None = None, name: str | None = None,
    ) -> _core.Clip:
        """Finger-only layer for left, right or both hands. Grip diameter is in metres."""
        from ._hand_poses import layer
        return layer(self, side, pose, amount, diameter, name)

    def _walk_clearance(self, clip: _core.Clip) -> _core.Clip:
        # As the flanks widen, keep the forearms from sweeping through
        # them on broader bodies. Leave the leg and root tracks intact.
        amount = self._build_kwargs["pregnancy"]
        if not amount or clip.name not in ("walk", "walk_travel"):
            return clip
        from ._rig_math import FRONT, q_axis, q_mul

        # Blend from the original walk over the first quarter. Above
        # weight 1 the overweight rule adds substantially more girth.
        build = 5 * max(0., self.weight - .5) + 14 * max(0., self.weight - 1)
        spread = min(30., 4 * amount + min(1., 4 * amount) * build)
        keys = {}
        for t, pose in clip.keys.items():
            rotations, moves = _core._pose_quats(pose)
            for name, sign in (("LeftUpperArm", 1), ("RightUpperArm", -1)):
                rotations[name] = q_mul(q_axis(FRONT, sign * spread), rotations[name])
            keys[t] = _core._pose_from_quats(rotations, moves)
        return clip.with_keys(keys)

    def clip(self, name: str, **dials: Any) -> _core.Clip:
        from ._face_clips import FACE_ONLY_CLIPS, make_face_clip, overlay_talk_speech

        if name == "kneel":
            from ._kneel import kneel
            return kneel(self, **dials)
        if name in ("clasp", "prayer"):
            from ._hand_poses import together
            return together(self, name, **dials)
        if name in FACE_ONLY_CLIPS:
            return make_face_clip(self, name, **dials)
        if name == "talk":
            face_only = bool(dials.pop("face_only", False))
            if face_only:
                return make_face_clip(self, "talk", **dials)
            seed = int(dials.pop("seed", 0))
            strength = float(dials.pop("strength", 0.85))
            if "weight" not in dials:
                dials["weight"] = max(0.0, min(1.0, self.weight))
            base = self._walk_clearance(self.rig.clip("talk", **dials))
            return overlay_talk_speech(
                self,
                base,
                speed=float(dials.get("speed", 1.0)),
                strength=strength,
                seed=seed,
            )
        if "weight" not in dials:
            dials["weight"] = max(0.0, min(1.0, self.weight))
        return self._walk_clearance(self.rig.clip(name, **dials))

    def clips(self, names: Sequence[str] | None = None, **dials: Any) -> list[_core.Clip]:
        from ._face_clips import FACE_CLIPS

        if names == "all":
            from meshwright._rig_clips import PEOPLE_CLIPS

            return [self.clip(n, **({} if n == "kneel" else dials)) for n in PEOPLE_CLIPS]
        if names == "face":
            out = []
            for n in FACE_CLIPS:
                kw = dict(dials)
                if n == "talk" and "face_only" not in kw:
                    kw["face_only"] = True
                out.append(self.clip(n, **kw))
            return out
        if isinstance(names, str):
            names = [names]
        if names is not None and any(n in ("clasp", "prayer", "kneel", *FACE_CLIPS) for n in names):
            return [self.clip(n, **dials) for n in names]
        if "weight" not in dials:
            dials["weight"] = max(0.0, min(1.0, self.weight))
        return [self._walk_clearance(c) for c in self.rig.clips(names, **dials)]

    def _transform_group(self) -> _core.Group:
        return _core.group(self.name, self.rig, self.body)

    def move(self, **kwargs: Any) -> _core.Group:
        return self._transform_group().move(**kwargs)

    def turn(self, degrees: float, **kwargs: Any) -> _core.Group:
        return self._transform_group().turn(degrees, **kwargs)

    def place(self, anchor: str, *, at: Any) -> _core.Group:
        return self._transform_group().place(anchor, at=at)

    def at(self, anchor: str = "center") -> _core.Point:
        return self.body.at(anchor)

    def __repr__(self) -> str:
        return f"Person({self.name!r}, sex={self.sex!r}, height_m={self.height_m:.3f})"


def _read_scalar_attr(
    glb_bytes: bytes,
    bin_start: int,
    accessors: list[dict[str, Any]],
    views: list[dict[str, Any]],
    acc_idx: int,
) -> list[int]:
    acc = accessors[int(acc_idx)]
    bv = views[int(acc["bufferView"])]
    comp = int(acc["componentType"])
    count = int(acc["count"])
    off = bin_start + int(bv.get("byteOffset", 0)) + int(acc.get("byteOffset", 0))
    if comp == 5123:  # UNSIGNED_SHORT
        stride = int(bv.get("byteStride", 2))
        return [int(struct.unpack_from("<H", glb_bytes, off + i * stride)[0]) for i in range(count)]
    if comp == 5126:  # FLOAT
        stride = int(bv.get("byteStride", 4))
        return [int(round(struct.unpack_from("<f", glb_bytes, off + i * stride)[0])) for i in range(count)]
    stride = int(bv.get("byteStride", 4))
    return [int(struct.unpack_from("<I", glb_bytes, off + i * stride)[0]) for i in range(count)]


def extract_glb_point_map(glb_bytes: bytes) -> dict[str, Any] | None:
    """Extract `_POINT` (reference `subdiv.py` order) and `_BODY_POINT` (shared across `anatomy=False/True`)
    maps from an exported GLB (slice 61).

    Returns `None` if no primitive carries `_POINT`; otherwise returns a JSON-serializable dict
    mapping every GLB vertex (including UV-seam duplicates) to its surface point index and
    shared body point index.
    """
    if len(glb_bytes) < 28 or glb_bytes[:4] != b"glTF":
        return None
    json_len = struct.unpack_from("<I", glb_bytes, 12)[0]
    doc = json.loads(glb_bytes[20 : 20 + json_len].decode("utf-8"))
    bin_start = 20 + json_len + 8
    accessors = doc.get("accessors") or []
    views = doc.get("bufferViews") or []
    entries: list[dict[str, Any]] = []
    total_verts = 0
    has_body_attr = False

    for mi, mesh in enumerate(doc.get("meshes") or []):
        mname = mesh.get("name") or f"mesh_{mi}"
        for pi, prim in enumerate(mesh.get("primitives") or []):
            attrs = prim.get("attributes") or {}
            if "_POINT" not in attrs:
                continue
            pts = _read_scalar_attr(glb_bytes, bin_start, accessors, views, attrs["_POINT"])
            entry: dict[str, Any] = {
                "mesh": mi,
                "primitive": pi,
                "name": mname,
                "vertex_count": len(pts),
                "points": pts,
            }
            if "_BODY_POINT" in attrs:
                has_body_attr = True
                entry["body_points"] = _read_scalar_attr(
                    glb_bytes, bin_start, accessors, views, attrs["_BODY_POINT"]
                )
            entries.append(entry)
            total_verts += len(pts)

    if not entries:
        return None
    out: dict[str, Any] = {
        "attribute": "_POINT",
        "order": "subdiv_old_edge_face",
        "glb_vertices": total_verts,
        "meshes": entries,
    }
    if has_body_attr:
        out["body_attribute"] = "_BODY_POINT"
    return out


def expand_parts(items: Sequence[Any]) -> list[Any]:
    """Expand any `Person` instances inside `*parts` into `(p.rig, p.body)` for `mw.asset`/`mw.group`."""
    out: list[Any] = []
    for it in items:
        if isinstance(it, Person):
            out.append(it.rig)
            out.append(it.body)
        elif isinstance(it, (list, tuple)):
            out.extend(expand_parts(it))
        else:
            out.append(it)
    return out


def person(
    sex: str = "female",
    *,
    age: float = 25.0,
    height: float | None = None,
    weight: float = 0.5,
    muscle: float = 0.5,
    frame: float = 0.0,
    hips: float = 0.0,
    legs: float = 0.0,
    head: float = 0.0,
    bust: float | None = None,
    firmness: float | None = None,
    bust_shape: str | None = None,
    bust_projection: float | None = None,
    bust_upper_fullness: float | None = None,
    bust_lower_fullness: float | None = None,
    bust_height: float | None = None,
    bust_spacing: float | None = None,
    bust_outward: float | None = None,
    bust_asymmetry: float | None = None,
    seed: int | None = None,
    penis: float | None = None,
    areola_size: float | None = None,
    nipple_size: float | None = None,
    nipple_projection: float | None = None,
    nipple_ratio: float | None = None,
    areola_color: Any = None,
    nipple_color: Any = None,
    hunch: float | None = None,
    pregnancy: float = 0.0,
    anatomy: bool | None = None,
    gravity: bool = True,
    detail: str = "medium",
    fingers: bool = True,
    morphs: str | Sequence[str] | Mapping[str, Mapping[str, Any]] | None = None,
    morph_steps: bool = False,
    expressions: str | Sequence[str] | None = "standard",
    tone: str | float | None = None,
    color: Any = None,
    material: Any = None,
    cage_moves: Mapping[int, Any] | Sequence[tuple[int, Any]] | None = None,
    surface_moves: Mapping[int, Any] | Sequence[tuple[int, Any]] | None = None,
    regions: Mapping[str, Mapping[str, Any]] | None = None,
    name: str = "person",
) -> Person:
    """Build a rigged human body from parametric levers.

    Adult female bodies accept `pregnancy=0..1` (none through full term).
    The shared fit surface follows the abdomen. The bust dial is independent.

    Weight scale (`-0.5` to `2.0`, MakeHuman parity preserved on `0..1`):
        `-0.5` gaunt, `0` thin, `0.5` average, `1.0` heavy-set, `1.5` obese, `2.0` very obese.

    Height & legs (`height=`, `legs=`):
        `height=` accepts EITHER a `0.0..1.0` lever (inclusive — `height=1.0` is the lever
        maximum, NOT 1.0 metre!) OR a target stature in metres strictly above `1.0` (e.g.
        `height=1.75`).
        `legs=` (`-1.0` short-legged to `1.0` long-legged, default `0.0`) shifts hips, knees,
        and spine proportion while keeping total height, feet, shoulders, and head fixed.

    Age & posture:
        `age` must be at least 18. Leaving `hunch=None` (default) adds realistic aging posture
        (0 below 50, rising smoothly to ~0.30 at 85) and body aging (rolled shoulders, thicker
        waist, flattened buttocks, thinner legs, jaw/neck droop). Pass an explicit `hunch`
        (e.g. `hunch=0.0`) to disable automatic age posture and match the reference's levers exactly.

    Bust shape (adult women above `bust=0.5`; `bust` is the size, `firmness` how it hangs):
        Six dials, each `0..1` with `0.5` the default shape: `bust_projection` (0 a wide shallow
        base, 1 a narrow base projecting far), `bust_upper_fullness` (0 a straight to slightly
        hollow upper slope, 1 a full round upper half), `bust_lower_fullness` (0 tight, 1 a full
        round lower half), `bust_height` (0 set low on the chest, 1 high), `bust_spacing`
        (0 close together, 1 wide apart), `bust_outward` (0 pointing straight ahead, 1 pointing
        apart). `bust_shape=` names a shape over them (`"round"`, `"teardrop"`,
        `"conical"`, `"torpedo"`, `"slender"`, `"shallow"`, `"wide-set"`, `"close-set"`,
        `"east-west"`); a dial you pass wins over the name. `bust_asymmetry` (0 matched, the
        default, to 1) makes the two sides differ in size, height and direction the way one
        woman's do. `seed=` gives each woman her own small spread around the shape (and her own
        mismatch), so a crowd does not share one bust. The nipples follow the shape.

    Shape keys (`morphs=`, `morph_steps=`):
        Levers are piecewise-linear across MakeHuman's table steps and curved by procedural rules,
        so a single key at weight 0.5 can miss the half-lever body. Pass `morphs="stepped"`
        for eight keys covering age, weight and muscle. Use `morph_steps=True` to expand
        selected presets, or list explicit keys like `["age_57", "age_90"]` to blend the
        spans piecewise. Each key's worst in-between error (mm) is reported in
        `p.morph_errors` and `report["person"]["morph_errors_mm"]`.

    Point numbering (`_POINT` and `_BODY_POINT`):
        Exported GLBs have 20-30% more vertices than surface points due to UV seams. Always tie
        garments using the `_POINT` attribute (reference `subdiv.py` order) or `_BODY_POINT` (shared
        canonical body numbers `0..body_point_count-1` identical across `anatomy=False` and
        `anatomy=True`, with crotch-only points after it) — never the raw GLB vertex index.

    Skin tone:
        `tone` selects a human skin tone (`"porcelain"`, `"fair"`, `"light"`, `"warm"`, `"olive"`,
        `"tan"`, `"medium"`, `"brown"`, `"rich"`, `"deep"`, `"ebony"`, a `#rrggbb` hex, or a
        float `0.0..1.0`), defaulting to neutral mid tone `"medium"` (`#a67a5b`) with the
        `skin` material across every style.

    Point numbering (`_BODY_POINT`), `crotch_anchors`, & diagnostics:
        Shared body surface points keep identical `_BODY_POINT` IDs `0..body_point_count-1`
        across `anatomy=False` and `anatomy=True`. Anatomy-only points take the next range
        immediately after `body_point_count - 1`; on `anatomy=False`, the smooth crotch-cap
        points are numbered strictly *after* the last anatomy `_BODY_POINT` of that sex
        (`smooth_cap_body_point_start` in `points.json`), so no body number ever refers to
        two different places. Shared pubic points reshaped by more than 1 mm when `anatomy=True`
        keep the same `_BODY_POINT` number and are listed with their distances in `points.json`
        under `moved_by_anatomy`. On `anatomy=True`, `p.crotch_anchors` places each of the 49
        smooth-cap points on the outer surface of the smooth convex genital garment envelope
        (joined smoothly to pubis, groin, and inner thighs, within 0.5 mm — never inside or behind
        the genitals), and `p.bind(..., follow_skin=True)` drapes groin-covering garments smoothly
        over that envelope.
        `p.stretch` reports cage edge stretch ratios vs the base body.

    Per-point moves:
        `cage_moves` offsets control-cage points before smoothing; `surface_moves` offsets
        subdivided surface points after smoothing. Both preserve `_POINT` and `_BODY_POINT`.

    Region dials (`regions=`) & soft limits:
        Pass `regions={region: {"size": ..., "width": ..., "length": ..., "depth": ..., "move": (x, y, z)}}`
        to smoothly scale or shift any named body region (`head`, `neck`, `jaw`, `nose`, `mouth`,
        `ear_l`/`ear_r`, `upperarm_l`/`r`, `forearm_l`/`r`, `hand_l`/`r`, `finger1_l`..`finger5_r`,
        `torso`, `thigh_l`/`r`, `shin_l`/`r`, `foot_l`/`r`, `toe1_l`..`toe5_r`, `breast_l`/`r`,
        `chest_l`/`r`, `belly`, `buttock_l`/`r`) or bilateral group (`ears`, `hands`, `feet`,
        `arms`, `legs`, `fingers`, `toes`, `breasts`, `chest`, `buttocks`, `upperarms`,
        `forearms`, `thighs`, `shins`). Explicit side keys override their group; factors default
        to `1.0` and `move` is in metres (+X person's left, +Y up, +Z forward). Whole-body dials
        extrapolate past the human range instead of refusing, recording `beyond_human` advice in
        `p.beyond_human` and `report["person"]["beyond_human"]`. Only meaningless inputs refuse
        (`age < 18`, `height < 0`, factors `<= 0`, or unknown region names).

    Returns a `Person` carrying `p.body`, `p.rig` (Godot `SkeletonProfileHumanoid`), `p.joints`,
    `p.creases`, `p.surface()`, `p.move_points(...)`, `p.bind(..., follow_skin=True)`, and
    `p.clip(...)`. Pass `p` directly to `mw.asset(...)`.
    """
    if tone is not None and (color is not None or material is not None):
        raise ValueError("person: pass tone= OR color=/material=, not both")
    eff_color = color
    eff_material = material
    if color is None and material is None:
        tone_hex = resolve_skin_tone(tone)
        eff_material = _core.material("skin", tint=tone_hex)

    age_f = float(age)
    if not age_f >= 18.0:
        raise ValueError(f"person: people are adults, age 18 or more (got {age_f:g})")
    sex_norm = "male" if sex.strip().lower() in ("m", "male", "man") else "female"
    reg_dict = None if regions is None else {str(k): dict(v) for k, v in regions.items()}

    # Anatomy is off unless anatomy=True or MESHWRIGHT_ANATOMY_DEFAULT=on asks for it.
    env_anat_bool, env_anat_label = _anatomy_default()
    advice_list: list[str] = []
    eff_anatomy = env_anat_bool if anatomy is None else bool(anatomy)
    eff_bust = 0.5 if bust is None else float(bust)
    eff_firmness = 0.5 if firmness is None else float(firmness)

    # The bust's shape.
    shape_dials = {
        "bust_projection": bust_projection,
        "bust_upper_fullness": bust_upper_fullness,
        "bust_lower_fullness": bust_lower_fullness,
        "bust_height": bust_height,
        "bust_spacing": bust_spacing,
        "bust_outward": bust_outward,
    }
    shape_asked = bust_shape is not None or bust_asymmetry is not None or any(v is not None for v in shape_dials.values())
    eff_bust_shape = None
    if sex_norm == "female":
        eff_bust_shape, _ = _resolve_bust_shape(bust_shape, shape_dials, bust_asymmetry, seed)
    elif shape_asked:
        _resolve_bust_shape(bust_shape, shape_dials, bust_asymmetry, None)  # refuse what is meaningless
        advice_list.append(
            "bust_shape, the bust shape dials and bust_asymmetry apply to women only; ignored."
        )

    has_penis_reg = bool(reg_dict and "penis" in reg_dict)
    if penis is not None or has_penis_reg:
        if sex_norm != "male" or not eff_anatomy:
            advice_list.append(
                "penis dial applies to adult males with anatomy=True only; ignored."
            )
            eff_penis = 0.5
        else:
            eff_penis = 0.5 if penis is None else float(penis)
    else:
        eff_penis = 0.5

    # A size dial left unset goes to the core as None: its default then grows with the bust.
    has_nipple_dial = any(
        x is not None
        for x in (
            areola_size,
            nipple_size,
            nipple_projection,
            nipple_ratio,
            areola_color,
            nipple_color,
        )
    )
    if has_nipple_dial:
        if not eff_anatomy:
            advice_list.append(
                "nipple and areola dials apply when anatomy=True only; ignored."
            )
            eff_areola_size = None
            eff_nipple_size = None
            eff_nipple_proj = None
            eff_nipple_ratio = None
            eff_areola_color = None
            eff_nipple_color = None
        else:
            eff_areola_size = None if areola_size is None else float(areola_size)
            eff_nipple_size = None if nipple_size is None else float(nipple_size)
            eff_nipple_proj = None if nipple_projection is None else float(nipple_projection)
            eff_nipple_ratio = None if nipple_ratio is None else float(nipple_ratio)
            eff_areola_color = areola_color
            eff_nipple_color = nipple_color
    else:
        eff_areola_size = None
        eff_nipple_size = None
        eff_nipple_proj = None
        eff_nipple_ratio = None
        eff_areola_color = None
        eff_nipple_color = None

    plan = _core._person_plan(
        sex,
        age=age_f,
        height_m=None if height is None else float(height),
        weight=float(weight),
        muscle=float(muscle),
        frame=float(frame),
        hips=float(hips),
        legs=float(legs),
        head=float(head),
        bust=eff_bust,
        firmness=eff_firmness,
        bust_shape=eff_bust_shape,
        penis=eff_penis,
        areola_size=eff_areola_size,
        nipple_size=eff_nipple_size,
        nipple_projection=eff_nipple_proj,
        nipple_ratio=eff_nipple_ratio,
        areola_color=eff_areola_color,
        nipple_color=eff_nipple_color,
        hunch=None if hunch is None else float(hunch),
        pregnancy=float(pregnancy),
        anatomy=eff_anatomy,
        anatomy_default=env_anat_label,
        gravity=bool(gravity),
        detail=str(detail),
        color=eff_color,
        material=eff_material,
        name=str(name),
        cage_moves=cage_moves,
        surface_moves=surface_moves,
        regions=reg_dict,
        advice=advice_list,
    )

    joints = dict(plan.joints)
    creases = dict(plan.creases)
    rig_name = "rig" if name == "person" else f"{name}_rig"
    def _is_ident_dial(d: Mapping[str, Any]) -> bool:
        for fk, fv in d.items():
            if fk in ("size", "width", "length", "depth", "fullness"):
                if abs(float(fv) - 1.0) > 1e-9:
                    return False
            elif fk in ("angle", "curve", "square", "fold", "point", "flare"):
                if abs(float(fv)) > 1e-9:
                    return False
            elif fk == "move":
                mv = (float(fv.x), float(fv.y), float(fv.z)) if hasattr(fv, "x") else (float(fv[0]), float(fv[1]), float(fv[2]))
                if abs(mv[0]) > 1e-9 or abs(mv[1]) > 1e-9 or abs(mv[2]) > 1e-9:
                    return False
            else:
                return False
        return True

    has_regions = bool(reg_dict and any(not _is_ident_dial(d) for d in reg_dict.values()))
    lm, mirror = _landmarks_from_joints(joints, fingers=bool(fingers), asymmetric=has_regions)
    gen_chain = None
    if all(f"genital-{k}" in joints for k in range(4)):
        gen_chain = tuple(_pt_tuple(joints[f"genital-{k}"]) for k in range(4))
    breast_axes = None
    if all(f"breast-{s}-{k}" in joints for s in "lr" for k in (0, 1)):
        breast_axes = tuple((_pt_tuple(joints[f"breast-{s}-0"]), _pt_tuple(joints[f"breast-{s}-1"])) for s in "lr")
    face_bones = None
    if all(k in joints for k in ("l-eye", "l-eye-tail", "r-eye", "r-eye-tail", "jaw-pivot", "jaw")):
        face_bones = (
            (_pt_tuple(joints["l-eye"]), _pt_tuple(joints["l-eye-tail"])),
            (_pt_tuple(joints["r-eye"]), _pt_tuple(joints["r-eye-tail"])),
            (_pt_tuple(joints["jaw-pivot"]), _pt_tuple(joints["jaw"])),
        )
    rig = _rig_humanoid(
        pose="A",
        name=rig_name,
        mirror=mirror,
        _soft_limits=has_regions or bool(plan.beyond_human),
        _genital_chain=gen_chain,
        _breast_axes=breast_axes,
        _face_bones=face_bones,
        _eye_gaze_clamp=plan.eye_gaze_clamp,
        _hand_joints=joints if fingers else None,
        _person=True,
        **lm,
    )

    norm_morphs = _normalize_morphs(morphs, stepped=bool(morph_steps))
    core_morphs = _resolve_morph_specs_for_core(
        norm_morphs,
        {
            "sex_norm": sex_norm,
            "age": age_f,
            "pregnancy": float(pregnancy),
            "bust_shape": bust_shape,
            **shape_dials,
            "bust_asymmetry": bust_asymmetry,
            "seed": seed,
        },
    )
    resolved_exprs = _normalize_expressions(expressions)
    body = _core._person_finish(plan, rig, core_morphs, resolved_exprs)
    morph_errors = dict(_core._person_morph_errors(body))

    build_kwargs: dict[str, Any] = {
        "sex": sex,
        "age": age_f,
        "height": height,
        "weight": float(weight),
        "muscle": float(muscle),
        "frame": float(frame),
        "hips": float(hips),
        "legs": float(legs),
        "head": float(head),
        "bust": bust,
        "firmness": firmness,
        "bust_shape": bust_shape,
        **shape_dials,
        "bust_asymmetry": bust_asymmetry,
        "seed": seed,
        "penis": penis,
        "areola_size": areola_size,
        "nipple_size": nipple_size,
        "nipple_projection": nipple_projection,
        "nipple_ratio": nipple_ratio,
        "areola_color": areola_color,
        "nipple_color": nipple_color,
        "hunch": hunch,
        "pregnancy": float(pregnancy),
        "anatomy": anatomy,
        "gravity": bool(gravity),
        "detail": str(detail),
        "fingers": bool(fingers),
        "morphs": morphs,
        "morph_steps": bool(morph_steps),
        "expressions": expressions,
        "tone": tone,
        "color": color,
        "material": material,
        "cage_moves": _merge_point_moves((), cage_moves),
        "surface_moves": _merge_point_moves((), surface_moves),
        "regions": reg_dict,
        "name": str(name),
    }
    return Person(
        name=str(name),
        sex=sex_norm,
        body=body,
        rig=rig,
        joints=joints,
        creases=creases,
        height_m=float(plan.stature_m),
        weight=float(weight),
        hunch=float(plan.effective_hunch),
        self_check=dict(plan.self_check),
        stretch=dict(plan.stretch),
        morph_errors=morph_errors,
        beyond_human=tuple(dict(b) for b in plan.beyond_human),
        body_point_count=int(plan.body_point_count),
        _ground_dy=float(plan.ground_dy),
        _build_kwargs=build_kwargs,
        _plan=plan,
        _cache={},
    )
