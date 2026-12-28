"""Slice 74 (faces F4): additive face clips (`blink`, `talk`, one-shots, `look_around`).

All face-only clips set `face_layer=True` so glTF exports ONLY their morph `weights` channel and
touched face bones (`LeftEye`, `RightEye`, `Jaw`), never body bones or `Root` translation, and
every clip with morphs writes `extras.meshwright.active_morphs` for additive playback over body clips.
"""

from __future__ import annotations

import hashlib
import json
import math
from typing import Any

from meshwright import _core, _poses
from meshwright._rig_math import LEFT, UP, q_axis, q_mul

FACE_CLIPS: tuple[str, ...] = (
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

FACE_ONLY_CLIPS: tuple[str, ...] = (
    "blink",
    "smile",
    "frown",
    "angry",
    "sad",
    "surprised",
    "afraid",
    "disgusted",
    "look_around",
)

_ONESHOT_RECIPES: dict[str, tuple[dict[str, float], float]] = {
    # clip_name -> ({morph_name: peak_ratio}, jaw_open_deg_at_peak)
    "smile": ({"happy": 1.0}, 0.0),
    "frown": ({"sad": 0.78, "angry": 0.35}, 0.0),
    "angry": ({"angry": 1.0}, 0.0),
    "sad": ({"sad": 1.0}, 0.0),
    "surprised": ({"surprised": 1.0}, 10.0),
    "afraid": ({"afraid": 1.0}, 6.0),
    "disgusted": ({"disgusted": 1.0}, 0.0),
}


def _unit_hash(seed: int, tag: str) -> float:
    """Deterministic float in [0, 1) from integer seed and tag."""
    h = hashlib.sha256(f"mw-face-clip:{seed}:{tag}".encode("utf-8")).digest()
    return int.from_bytes(h[:8], "big") / float(1 << 64)


def _validate_speed_strength(speed: float, strength: float) -> tuple[float, float]:
    sp = float(speed)
    st = float(strength)
    if not math.isfinite(sp) or sp < 0.25 or sp > 3.0:
        raise ValueError(f"speed: expected a number in 0.25..3.0, got {speed!r}")
    if not math.isfinite(st) or st < 0.0 or st > 1.0:
        raise ValueError(f"strength: expected a number in 0..1, got {strength!r}")
    return sp, st


def _has_bone(person: Any, name: str) -> bool:
    return any(b.name == name for b in person.rig.bones)


def _pose_bone_quats(rot_map: dict[str, tuple[float, float, float, float]]) -> Any:
    return _core._pose_from_quats(rot_map, {})


def _make_blink_clip(speed: float, seed: int) -> _core.Clip:
    # Deterministic seeded jitter so two people with different seeds never blink in unison.
    u_dur = _unit_hash(seed, "blink-dur")
    u_phase = _unit_hash(seed, "blink-phase")
    dur = round((3.2 + 1.2 * u_dur) / speed, 4)  # 3.2..4.4 s at speed=1
    close_s = 0.07 / speed
    hold_s = 0.03 / speed
    open_s = 0.12 / speed
    total_blink = close_s + hold_s + open_s
    # Keep blink window comfortably inside (0.15*dur, dur - total_blink - 0.15*dur)
    lo = max(0.20, 0.15 * dur)
    hi = max(lo + 0.05, dur - total_blink - 0.15 * dur)
    t0 = round(lo + (hi - lo) * u_phase, 4)
    t1 = round(t0 + close_s, 4)
    t2 = round(t1 + hold_s, 4)
    t3 = round(min(dur - 0.01, t2 + open_s), 4)
    track = [
        (0.0, 0.0),
        (t0, 0.0),
        (t1, 1.0),
        (t2, 1.0),
        (t3, 0.0),
        (dur, 0.0),
    ]
    c = _poses.clip("blink", dur, None, loop=True, morphs={"blink": track})
    return _core._clip_face_layer(c)


def _speech_tracks_and_jaw(
    dur: float,
    cycles: int,
    strength: float,
    seed: int,
) -> tuple[dict[str, list[tuple[float, float]]], list[tuple[float, float]]]:
    """Build smooth looping 6-syllable vowel morph tracks (`aa..oh`) + `Jaw` angle samples (deg)."""
    base_seq = [
        ("ih", 0.68, 5.5),
        ("aa", 0.85, 11.0),
        ("ou", 0.74, 6.0),
        ("ee", 0.72, 5.0),
        ("oh", 0.82, 9.5),
        ("ih", 0.62, 4.5),
    ]
    # Rotate syllable starting phase deterministically with seed when seed != 0
    shift = int(_unit_hash(seed, "talk-shift") * len(base_seq)) if seed != 0 else 0
    seq = base_seq[shift:] + base_seq[:shift]
    n_syl = len(seq) * max(1, cycles)
    step = dur / float(n_syl)

    vowels = ("aa", "ih", "ou", "ee", "oh")
    morph_tracks: dict[str, list[tuple[float, float]]] = {v: [(0.0, 0.0)] for v in vowels}
    jaw_samples: list[tuple[float, float]] = [(0.0, 0.0)]

    for i in range(n_syl):
        vname, peak, jaw_deg = seq[i % len(seq)]
        ts = i * step
        t_rise = round(ts + 0.14 * step, 5)
        t_peak = round(ts + 0.46 * step, 5)
        t_fall = round(ts + 0.86 * step, 5)
        w = round(peak * strength, 4)
        j = round(jaw_deg * strength, 3)

        # Ensure every vowel has crisp onset/peak/release without overlapping timestamps
        for v in vowels:
            val = w if v == vname else 0.0
            if t_rise > morph_tracks[v][-1][0] + 1e-4:
                morph_tracks[v].append((t_rise, 0.0))
            if t_peak > morph_tracks[v][-1][0] + 1e-4:
                morph_tracks[v].append((t_peak, val))
            if t_fall > morph_tracks[v][-1][0] + 1e-4:
                morph_tracks[v].append((t_fall, 0.0))

        if t_rise > jaw_samples[-1][0] + 1e-4:
            jaw_samples.append((t_rise, 0.0))
        if t_peak > jaw_samples[-1][0] + 1e-4:
            jaw_samples.append((t_peak, j))
        if t_fall > jaw_samples[-1][0] + 1e-4:
            jaw_samples.append((t_fall, 0.0))

    for v in vowels:
        if dur > morph_tracks[v][-1][0] + 1e-4:
            morph_tracks[v].append((round(dur, 5), 0.0))
        else:
            morph_tracks[v][-1] = (round(dur, 5), 0.0)
    if dur > jaw_samples[-1][0] + 1e-4:
        jaw_samples.append((round(dur, 5), 0.0))
    else:
        jaw_samples[-1] = (round(dur, 5), 0.0)
    return morph_tracks, jaw_samples


def _sample_scalar_track(track: list[tuple[float, float]], t: float) -> float:
    if not track:
        return 0.0
    if t <= track[0][0]:
        return track[0][1]
    if t >= track[-1][0]:
        return track[-1][1]
    for (t0, v0), (t1, v1) in zip(track, track[1:]):
        if t <= t1:
            if t1 - t0 <= 1e-9:
                return v1
            u = (t - t0) / (t1 - t0)
            return v0 + (v1 - v0) * u
    return track[-1][1]


def _make_talk_face_clip(person: Any, speed: float, strength: float, seed: int) -> _core.Clip:
    dur = round(2.4 / speed, 4)
    morphs, jaw_samples = _speech_tracks_and_jaw(dur, cycles=1, strength=strength, seed=seed)
    keys = None
    if _has_bone(person, "Jaw"):
        keys = {t: _pose_bone_quats({"Jaw": q_axis(LEFT, deg)}) for t, deg in jaw_samples}
    c = _poses.clip("talk", dur, keys, loop=True, morphs=morphs)
    return _core._clip_face_layer(c)


def overlay_talk_speech(
    person: Any,
    body_clip: _core.Clip,
    *,
    speed: float = 1.0,
    strength: float = 0.85,
    seed: int = 0,
) -> _core.Clip:
    """Layer looping `aa..oh` visemes + `Jaw` bone motion onto Slice 70's standing `talk` body clip."""
    _, st = _validate_speed_strength(speed, strength)
    dur = float(body_clip.seconds)
    cycles = max(1, int(round(dur / 2.4)))
    morphs, jaw_samples = _speech_tracks_and_jaw(dur, cycles=cycles, strength=st, seed=int(seed))
    has_jaw = _has_bone(person, "Jaw")
    new_keys: dict[float, Any] = {}
    for t, pose in body_clip.keys.items():
        rots, moves = _core._pose_quats(pose)
        if has_jaw:
            deg = _sample_scalar_track(jaw_samples, float(t))
            rots["Jaw"] = q_axis(LEFT, deg)
        new_keys[float(t)] = _core._pose_from_quats(rots, moves)
    made = _poses.clip(body_clip.name, dur, new_keys, loop=bool(body_clip.loop), morphs=morphs)
    extras = dict(body_clip.extras) if getattr(body_clip, "extras", None) else {}
    if extras:
        made = _core._clip_with_extras(made, json.dumps(extras))
    return made


def _make_oneshot_clip(person: Any, name: str, speed: float, strength: float) -> _core.Clip:
    recipe, jaw_peak = _ONESHOT_RECIPES[name]
    dur = round(1.1 / speed, 4)
    # Smooth ease-in (0..0.22), hold (0.22..0.72), ease-out (0.72..1.0)
    t_in1 = round(0.11 * dur, 4)
    t_in2 = round(0.22 * dur, 4)
    t_hold = round(0.72 * dur, 4)
    t_out1 = round(0.86 * dur, 4)
    env = [
        (0.0, 0.0),
        (t_in1, 0.55),
        (t_in2, 1.0),
        (t_hold, 1.0),
        (t_out1, 0.45),
        (dur, 0.0),
    ]
    morphs = {
        mname: [(t, round(e * ratio * strength, 4)) for t, e in env]
        for mname, ratio in recipe.items()
    }
    keys = None
    if jaw_peak > 0.0 and _has_bone(person, "Jaw"):
        keys = {
            t: _pose_bone_quats({"Jaw": q_axis(LEFT, e * jaw_peak * strength)})
            for t, e in env
        }
    c = _poses.clip(name, dur, keys, loop=False, morphs=morphs)
    return _core._clip_face_layer(c)


def _eye_quat(yaw_deg: float, pitch_up_deg: float) -> tuple[float, float, float, float]:
    # +Y yaw left, -X pitch up, +X pitch down (matching anim.rs::clamp_gaze_rotation)
    return q_mul(q_axis(UP, yaw_deg), q_axis(LEFT, -pitch_up_deg))


def _make_look_around_clip(person: Any, speed: float, seed: int) -> _core.Clip:
    dur = round(4.0 / speed, 4)
    fr = person.face_rig
    sc = fr.get("safe_clamp", {})
    max_yaw = float(sc.get("yaw_deg", 24.0))
    max_up = float(sc.get("pitch_up_deg", 14.0))
    max_down = float(sc.get("pitch_down_deg", 15.0))

    # Saccadic shifts: straight -> left -> right -> up -> down (triggers lid follow!) -> straight
    y_l = min(18.0, max_yaw * 0.85)
    y_r = -min(16.0, max_yaw * 0.80)
    p_u = min(10.0, max_up * 0.85)
    p_d = -min(14.0, max_down * 0.90)

    # Seeded mild timing/direction jitter when seed != 0
    if seed != 0 and _unit_hash(seed, "look-flip") > 0.5:
        y_l, y_r = -y_l, -y_r

    # Sharp 80 ms saccades followed by steady fixations
    waypoints = [
        (0.00, 0.0, 0.0),
        (0.14, 0.0, 0.0),
        (0.17, y_l, 0.0),
        (0.36, y_l, 0.0),
        (0.39, y_r, 0.0),
        (0.58, y_r, 0.0),
        (0.61, 0.0, p_u),
        (0.75, 0.0, p_u),
        (0.78, 0.0, p_d),
        (0.92, 0.0, p_d),
        (0.95, 0.0, 0.0),
        (1.00, 0.0, 0.0),
    ]
    has_l = _has_bone(person, "LeftEye")
    has_r = _has_bone(person, "RightEye")
    keys: dict[float, Any] = {}
    for frac, yaw, pitch in waypoints:
        t = round(frac * dur, 4)
        q = _eye_quat(yaw, pitch)
        rots: dict[str, tuple[float, float, float, float]] = {}
        if has_l:
            rots["LeftEye"] = q
        if has_r:
            rots["RightEye"] = q
        keys[t] = _pose_bone_quats(rots)
    c = _poses.clip("look_around", dur, keys, loop=True)
    return _core._clip_face_layer(c)


def make_face_clip(person: Any, name: str, **dials: Any) -> _core.Clip:
    """Build one of `FACE_CLIPS` for `person`."""
    speed = dials.pop("speed", 1.0)
    strength = dials.pop("strength", 0.85)
    seed = int(dials.pop("seed", 0))
    dials.pop("face_only", None)
    dials.pop("weight", None)
    if dials:
        bad = ", ".join(sorted(dials))
        raise TypeError(f"clip {name!r}: unexpected dial(s): {bad}")
    sp, st = _validate_speed_strength(speed, strength)
    if name == "blink":
        return _make_blink_clip(sp, seed)
    if name == "talk":
        return _make_talk_face_clip(person, sp, st, seed)
    if name in _ONESHOT_RECIPES:
        return _make_oneshot_clip(person, name, sp, st)
    if name == "look_around":
        return _make_look_around_clip(person, sp, seed)
    raise ValueError(f"clip: unknown face clip {name!r}; choose one of {', '.join(FACE_CLIPS)}")
