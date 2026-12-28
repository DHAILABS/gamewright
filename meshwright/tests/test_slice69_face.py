"""Slice 69 Stage A & B tests: face landmarks, 37 face dials, cross-talk, joints, ages, mixes, timing."""

from __future__ import annotations

import hashlib
import json
import math
import time
import pytest

import meshwright as mw
from meshwright._core import _build_asset_artifacts

EXPECTED_LANDMARKS = (
    "forehead_top",
    "brow_inner_l",
    "brow_inner_r",
    "brow_mid_l",
    "brow_mid_r",
    "brow_outer_l",
    "brow_outer_r",
    "eye_inner_l",
    "eye_inner_r",
    "eye_outer_l",
    "eye_outer_r",
    "eye_upper_lid_l",
    "eye_upper_lid_r",
    "eye_lower_lid_l",
    "eye_lower_lid_r",
    "cheekbone_l",
    "cheekbone_r",
    "nose_root",
    "nose_bridge",
    "nose_tip",
    "nose_wing_l",
    "nose_wing_r",
    "nostril_l",
    "nostril_r",
    "lip_upper",
    "lip_lower",
    "mouth_corner_l",
    "mouth_corner_r",
    "chin",
    "jaw_angle_l",
    "jaw_angle_r",
    "ear_top_l",
    "ear_top_r",
    "ear_tip_l",
    "ear_tip_r",
    "ear_lobe_l",
    "ear_lobe_r",
    "ear_root_l",
    "ear_root_r",
)

BILATERAL_PAIRS = (
    ("brow_inner", "brow_inner_l", "brow_inner_r"),
    ("brow_mid", "brow_mid_l", "brow_mid_r"),
    ("brow_outer", "brow_outer_l", "brow_outer_r"),
    ("eye_inner", "eye_inner_l", "eye_inner_r"),
    ("eye_outer", "eye_outer_l", "eye_outer_r"),
    ("eye_upper_lid", "eye_upper_lid_l", "eye_upper_lid_r"),
    ("eye_lower_lid", "eye_lower_lid_l", "eye_lower_lid_r"),
    ("cheekbone", "cheekbone_l", "cheekbone_r"),
    ("nose_wing", "nose_wing_l", "nose_wing_r"),
    ("nostril", "nostril_l", "nostril_r"),
    ("mouth_corner", "mouth_corner_l", "mouth_corner_r"),
    ("jaw_angle", "jaw_angle_l", "jaw_angle_r"),
    ("ear_top", "ear_top_l", "ear_top_r"),
    ("ear_tip", "ear_tip_l", "ear_tip_r"),
    ("ear_lobe", "ear_lobe_l", "ear_lobe_r"),
    ("ear_root", "ear_root_l", "ear_root_r"),
)


@pytest.mark.parametrize("sex", ["male", "female"])
@pytest.mark.parametrize("age", [25, 80])
def test_face_landmarks_present_on_stage_a_bodies(sex: str, age: int) -> None:
    p = mw.person(sex, age=age)
    lm = p.face_landmarks
    assert set(lm.keys()) == set(EXPECTED_LANDMARKS)

    sv, _ = p.surface()
    bp_to_idx = {bp: i for i, bp in enumerate(p.body_point_ids)}

    for name in EXPECTED_LANDMARKS:
        entry = lm[name]
        pt = entry["point"]
        bp = entry["body_point"]
        assert isinstance(pt, mw.Point)
        assert isinstance(bp, int)
        assert 0 <= bp < p.body_point_count
        vx, vy, vz = sv[bp_to_idx[bp]]
        err_m = math.dist((pt.x, pt.y, pt.z), (vx, vy, vz))
        assert err_m < 1e-9, f"{name}: point does not match surface vertex for body_point {bp}"

    y = lambda k: lm[k]["point"].y
    assert (
        y("forehead_top")
        > y("brow_mid_l")
        > y("eye_upper_lid_l")
        > y("eye_lower_lid_l")
        > y("nose_tip")
        > y("lip_upper")
        > y("lip_lower")
        > y("chin")
    )
    assert y("brow_mid_l") > y("nose_root") > y("nose_bridge") > y("nose_tip")
    assert lm["ear_top_l"]["point"].y > lm["ear_lobe_l"]["point"].y
    assert lm["ear_top_r"]["point"].y > lm["ear_lobe_r"]["point"].y
    assert lm["mouth_corner_l"]["point"].x > 0.0
    assert lm["mouth_corner_r"]["point"].x < 0.0
    assert lm["nose_wing_l"]["point"].x > lm["nostril_l"]["point"].x
    assert lm["nose_wing_r"]["point"].x < lm["nostril_r"]["point"].x


def test_face_landmarks_symmetric_mirror_within_1mm() -> None:
    p = mw.person("male", age=25)
    lm = p.face_landmarks
    for base, lk, rk in BILATERAL_PAIRS:
        pl = lm[lk]["point"]
        pr = lm[rk]["point"]
        err_mm = math.dist((pl.x, pl.y, pl.z), (-pr.x, pr.y, pr.z)) * 1000.0
        assert err_mm <= 1.0, f"{base}: mirror error {err_mm:.2f} mm > 1.0 mm"


def test_face_landmarks_detail_anatomy_and_asymmetry() -> None:
    for detail in ("low", "medium", "high"):
        p = mw.person("male", age=25, anatomy=False, detail=detail)
        assert set(p.face_landmarks.keys()) == set(EXPECTED_LANDMARKS)

    p_off = mw.person("male", age=25, anatomy=False)
    p_on = mw.person("male", age=25, anatomy=True)
    for name in EXPECTED_LANDMARKS:
        assert p_off.face_landmarks[name]["body_point"] == p_on.face_landmarks[name]["body_point"]

    p_asym = mw.person("male", age=25, regions={"ear_l": {"move": (0.0, 0.025, 0.0)}})
    dy_mm = (
        p_asym.face_landmarks["ear_top_l"]["point"].y
        - p_asym.face_landmarks["ear_top_r"]["point"].y
    ) * 1000.0
    assert dy_mm >= 20.0

    # Deterministic rebuild.
    p_a = mw.person("female", age=25)
    p_b = mw.person("female", age=25)
    assert p_a.face_landmarks == p_b.face_landmarks
    assert p_a.surface() == p_b.surface()


# ---------------------------------------------------------------------------
# Stage B tests: 37 face genes, cross-talk, groups/advice/parity, joints, ages, mixes, timing
# ---------------------------------------------------------------------------

_FEATURE_GROUPS = (
    ("eye_l", ("eye_inner_l", "eye_outer_l", "eye_upper_lid_l", "eye_lower_lid_l")),
    ("eye_r", ("eye_inner_r", "eye_outer_r", "eye_upper_lid_r", "eye_lower_lid_r")),
    ("brow_l", ("brow_inner_l", "brow_mid_l", "brow_outer_l")),
    ("brow_r", ("brow_inner_r", "brow_mid_r", "brow_outer_r")),
    ("nose_bridge", ("nose_root", "nose_bridge")),
    ("nostril_l", ("nose_wing_l", "nostril_l")),
    ("nostril_r", ("nose_wing_r", "nostril_r")),
    ("lips", ("lip_upper", "lip_lower")),
    ("mouth_corners", ("mouth_corner_l", "mouth_corner_r")),
    ("ear_l", ("ear_root_l", "ear_top_l", "ear_tip_l", "ear_lobe_l")),
    ("ear_r", ("ear_root_r", "ear_top_r", "ear_tip_r", "ear_lobe_r")),
)

_EYE_LMS = (
    "eye_inner_l", "eye_inner_r", "eye_outer_l", "eye_outer_r",
    "eye_upper_lid_l", "eye_upper_lid_r", "eye_lower_lid_l", "eye_lower_lid_r",
)
_BROW_LMS = ("brow_inner_l", "brow_inner_r", "brow_mid_l", "brow_mid_r", "brow_outer_l", "brow_outer_r")
_NOSE_LMS = ("nose_root", "nose_bridge", "nose_tip", "nose_wing_l", "nose_wing_r", "nostril_l", "nostril_r")
_NOSTRIL_LMS = ("nose_wing_l", "nose_wing_r", "nostril_l", "nostril_r")
_MOUTH_LMS = ("lip_upper", "lip_lower", "mouth_corner_l", "mouth_corner_r")
_EAR_LMS = ("ear_top_l", "ear_top_r", "ear_tip_l", "ear_tip_r", "ear_lobe_l", "ear_lobe_r", "ear_root_l", "ear_root_r")

# (id, name, region, field, kind, lo, hi, own_lms, lo_sc, hi_sc)
_ALL_37_GENES = (
    (1, "head size", "head", "size", "coarse", 0.85, 1.15, EXPECTED_LANDMARKS, (0.85, 0.85, 0.85), (1.15, 1.15, 1.15)),
    (2, "head length", "head", "length", "coarse", 0.86, 1.16, EXPECTED_LANDMARKS, (1.0, 0.86, 1.0), (1.0, 1.16, 1.0)),
    (3, "skull width", "head", "width", "coarse", 0.85, 1.18, EXPECTED_LANDMARKS, (0.85, 1.0, 1.0), (1.18, 1.0, 1.0)),
    (4, "jaw width", "jaw", "width", "coarse", 0.78, 1.25, ("jaw_angle_l", "jaw_angle_r", "chin"), (0.78, 1.0, 1.0), (1.25, 1.0, 1.0)),
    (5, "jaw square", "jaw", "square", "fine", -1.0, 1.0, ("jaw_angle_l", "jaw_angle_r"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (6, "chin length", "chin", "length", "fine", 0.70, 1.40, ("chin",), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (7, "chin forward", "chin", "depth", "fine", 0.65, 1.45, ("chin",), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (8, "cheekbone height", "cheekbones", "move", "fine", (0.0, -0.008, 0.0), (0.0, 0.008, 0.0), ("cheekbone_l", "cheekbone_r"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (9, "cheekbone width", "cheekbones", "width", "fine", 0.75, 1.30, ("cheekbone_l", "cheekbone_r"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (10, "forehead height", "forehead", "length", "fine", 0.75, 1.30, ("forehead_top",), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (11, "eye size", "eyes", "size", "fine", 0.75, 1.30, _EYE_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (12, "eye spacing", "eyes", "move", "fine", (-0.005, 0.0, 0.0), (0.005, 0.0, 0.0), _EYE_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (13, "eye angle", "eyes", "angle", "fine", -12.0, 12.0, _EYE_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (14, "eye depth", "eyes", "depth", "fine", 0.65, 1.45, _EYE_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (15, "eyelid fold", "eyes", "fold", "fine", -1.0, 1.0, _EYE_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (16, "brow height", "brows", "move", "fine", (0.0, -0.007, 0.0), (0.0, 0.008, 0.0), _BROW_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (17, "brow weight", "brows", "depth", "fine", 0.65, 1.45, _BROW_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (18, "brow angle", "brows", "angle", "fine", -15.0, 15.0, _BROW_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (19, "nose length", "nose", "length", "coarse", 0.80, 1.25, _NOSE_LMS, (1.0, 0.80, 1.0), (1.0, 1.25, 1.0)),
    (20, "nose width", "nose", "width", "coarse", 0.75, 1.30, _NOSE_LMS, (0.75, 1.0, 1.0), (1.30, 1.0, 1.0)),
    (21, "nose bridge depth", "nose_bridge", "depth", "fine", 0.65, 1.45, ("nose_root", "nose_bridge"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (22, "nose bridge curve", "nose_bridge", "curve", "fine", -1.0, 1.0, ("nose_root", "nose_bridge"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (23, "nose tip height", "nose_tip", "move", "fine", (0.0, -0.008, 0.0), (0.0, 0.008, 0.0), ("nose_tip",), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (24, "nose tip size", "nose_tip", "size", "fine", 0.70, 1.40, ("nose_tip",), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (25, "nostril width", "nostrils", "width", "fine", 0.75, 1.35, _NOSTRIL_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (26, "nostril flare", "nostrils", "flare", "fine", -1.0, 1.0, _NOSTRIL_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (27, "mouth width", "mouth", "width", "coarse", 0.80, 1.25, _MOUTH_LMS, (0.80, 1.0, 1.0), (1.25, 1.0, 1.0)),
    (28, "lip fullness", "lips", "fullness", "fine", 0.65, 1.45, ("lip_upper", "lip_lower"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (29, "upper lip size", "lip_upper", "size", "fine", 0.70, 1.40, ("lip_upper",), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (30, "lower lip size", "lip_lower", "size", "fine", 0.70, 1.40, ("lip_lower",), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (31, "mouth corners", "mouth_corners", "move", "fine", (0.0, -0.006, 0.0), (0.0, 0.006, 0.0), ("mouth_corner_l", "mouth_corner_r"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (32, "mouth height", "mouth", "move", "coarse", (0.0, -0.008, 0.0), (0.0, 0.008, 0.0), _MOUTH_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (33, "ear size", "ears", "size", "coarse", 0.75, 1.35, _EAR_LMS, (0.75, 0.75, 0.75), (1.35, 1.35, 1.35)),
    (34, "ear stick out", "ears", "flare", "ear_rigid", -1.0, 1.0, _EAR_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (35, "ear angle", "ears", "angle", "ear_rigid", -15.0, 15.0, _EAR_LMS, (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (36, "earlobe size", "ear_lobes", "size", "fine", 0.70, 1.45, ("ear_lobe_l", "ear_lobe_r"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
    (37, "ear tip point", "ear_tips", "point", "fine", -0.5, 1.0, ("ear_tip_l", "ear_tip_r", "ear_top_l", "ear_top_r"), (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
)


def _vsub(a: tuple[float, float, float], b: tuple[float, float, float]) -> tuple[float, float, float]:
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def _vlen(a: tuple[float, float, float]) -> float:
    return math.sqrt(a[0] * a[0] + a[1] * a[1] + a[2] * a[2])


@pytest.mark.parametrize("sex,age", [("male", 25), ("female", 25)])
def test_face_dials_crosstalk_all_37_genes(sex: str, age: int) -> None:
    """Check cross-talk across all 37 face genes on adult men and women."""
    base = mw.person(sex, age=age)
    bv, _ = base.surface()
    bp_to_idx = {bp: i for i, bp in enumerate(base.body_point_ids)}
    lm_idx = {k: bp_to_idx[v["body_point"]] for k, v in base.face_landmarks.items()}

    violations: list[str] = []
    for gid, name, reg, fld, kind, lo, hi, own_lms, lo_sc, hi_sc in _ALL_37_GENES:
        own_set = set(own_lms)
        max_other = 0.0
        worst_other = ""
        max_shape = 0.0
        worst_shape = ""
        max_ext_shape = 0.0
        worst_ext_shape = ""

        for tag, val, sc in (("lo", lo, lo_sc), ("hi", hi, hi_sc)):
            p = mw.person(sex, age=age, regions={reg: {fld: val}})
            assert p.self_check["open_edges"] == 0, f"{sex} age={age} #{gid} {name}({tag})"
            assert p.self_check["coincident"] == 0, f"{sex} age={age} #{gid} {name}({tag})"
            pv, _ = p.surface()
            for k in EXPECTED_LANDMARKS:
                if k not in own_set:
                    dm = _vlen(_vsub(pv[lm_idx[k]], bv[lm_idx[k]])) * 1000.0
                    if dm > max_other:
                        max_other = dm
                        worst_other = f"{k}({tag})"
            if kind in ("coarse", "ear_rigid"):
                for fg, lms in _FEATURE_GROUPS:
                    if (gid == 19 and fg == "nose_bridge") or (gid == 27 and fg == "mouth_corners"):
                        continue
                    is_carried = (
                        reg == "head"
                        or (reg == "nose" and fg in ("nose_bridge", "nostril_l", "nostril_r"))
                        or (reg == "mouth" and fg in ("lips", "mouth_corners"))
                        or (reg == "ears" and fg in ("ear_l", "ear_r"))
                    )
                    eff_iso = None
                    if gid == 33 and is_carried:
                        num = sum(
                            _vlen(_vsub(bv[lm_idx[lms[b]]], bv[lm_idx[lms[a]]]))
                            * _vlen(_vsub(pv[lm_idx[lms[b]]], pv[lm_idx[lms[a]]]))
                            for a in range(len(lms))
                            for b in range(a + 1, len(lms))
                        )
                        den = sum(
                            _vlen(_vsub(bv[lm_idx[lms[b]]], bv[lm_idx[lms[a]]])) ** 2
                            for a in range(len(lms))
                            for b in range(a + 1, len(lms))
                        )
                        if den > 1e-12:
                            eff_iso = num / den
                    for a in range(len(lms)):
                        for b in range(a + 1, len(lms)):
                            va, vb = lm_idx[lms[a]], lm_idx[lms[b]]
                            db = _vsub(bv[vb], bv[va])
                            d_now = _vlen(_vsub(pv[vb], pv[va])) * 1000.0
                            if eff_iso is not None:
                                d_exp = _vlen(db) * eff_iso * 1000.0
                            elif is_carried:
                                d_exp = _vlen((db[0] * sc[0], db[1] * sc[1], db[2] * sc[2])) * 1000.0
                            else:
                                d_exp = _vlen(db) * 1000.0
                            err = abs(d_now - d_exp)
                            if err > max_shape:
                                max_shape = err
                                worst_shape = f"{lms[a]}-{lms[b]}({tag})"
                            if not is_carried and err > max_ext_shape:
                                max_ext_shape = err
                                worst_ext_shape = f"{lms[a]}-{lms[b]}({tag})"

        if kind == "fine":
            if max_other > 0.50:
                violations.append(f"{sex} #{gid} {name}: other={max_other:.2f}mm ({worst_other})")
        elif kind == "ear_rigid":
            if max_other > 0.50 or max_shape > 0.50:
                violations.append(f"{sex} #{gid} {name}: ext={max_other:.2f}mm, int={max_shape:.2f}mm ({worst_shape})")
        else:
            lim = 0.85 if gid in (20, 32, 33) else 0.50
            if max_ext_shape > 0.50 or max_shape > lim:
                violations.append(
                    f"{sex} #{gid} {name}: ext={max_ext_shape:.2f}mm ({worst_ext_shape}), shape={max_shape:.2f}mm ({worst_shape})"
                )

    assert not violations, "Cross-talk violations:\n" + "\n".join(violations)


def test_face_dials_parity_groups_mirroring_and_advice() -> None:
    """Identity parity, fixed point layout, group/side override, bilateral mirroring, and soft limits."""
    def _glb(p_obj: mw.Person) -> bytes:
        return bytes(
            _build_asset_artifacts(
                mw.asset("p", p_obj, style="neutral"),
                "none", None, None, "front", "neutral", "standard", None,
            )["glb"]
        )

    base = mw.person("male", age=25)
    ident_regions = {
        "forehead": {"length": 1.0},
        "brows": {"move": (0.0, 0.0, 0.0), "depth": 1.0, "angle": 0.0},
        "cheekbones": {"width": 1.0, "move": (0.0, 0.0, 0.0)},
        "chin": {"length": 1.0, "depth": 1.0},
        "jaw": {"square": 0.0},
        "eyes": {"size": 1.0, "move": (0.0, 0.0, 0.0), "angle": 0.0, "depth": 1.0, "fold": 0.0},
        "nose_bridge": {"depth": 1.0, "curve": 0.0},
        "nose_tip": {"size": 1.0, "move": (0.0, 0.0, 0.0)},
        "nostrils": {"width": 1.0, "flare": 0.0},
        "lips": {"fullness": 1.0},
        "lip_upper": {"size": 1.0},
        "lip_lower": {"size": 1.0},
        "mouth_corners": {"move": (0.0, 0.0, 0.0)},
        "ears": {"flare": 0.0, "angle": 0.0},
        "ear_lobes": {"size": 1.0},
        "ear_tips": {"point": 0.0},
    }
    p_ident = mw.person("male", age=25, regions=ident_regions)
    assert hashlib.sha256(_glb(base)).hexdigest() == hashlib.sha256(_glb(p_ident)).hexdigest()

    # Point layout stays fixed (needed for Slice 68 shape keys).
    p_elf = mw.person("male", age=25, regions={"ear_tips": {"point": 1.5}})
    assert len(p_elf.surface()[0]) == len(base.surface()[0])
    assert p_elf.body_point_ids == base.body_point_ids

    # Per-field group inheritance: lips.fullness applies to both lips while lip_upper/lip_lower sizes differ.
    p_lips = mw.person(
        "male", age=25,
        regions={"lips": {"fullness": 1.35}, "lip_upper": {"size": 0.75}, "lip_lower": {"size": 1.35}},
    )
    p_lips_only = mw.person("male", age=25, regions={"lips": {"fullness": 1.35}})
    # Both lips project forward from lips.fullness, while lower lip drops further than upper lip.
    assert p_lips.face_landmarks["lip_upper"]["point"].z > base.face_landmarks["lip_upper"]["point"].z + 0.002
    assert p_lips.face_landmarks["lip_lower"]["point"].z > base.face_landmarks["lip_lower"]["point"].z + 0.002
    assert p_lips.face_landmarks["lip_lower"]["point"].y < p_lips_only.face_landmarks["lip_lower"]["point"].y - 0.001

    # Explicit side overrides group on same field.
    p_eye_ovr = mw.person(
        "male", age=25,
        regions={"eyes": {"fold": 1.0}, "eye_l": {"fold": 0.0}},
    )
    bl = base.face_landmarks
    ol = p_eye_ovr.face_landmarks
    assert _vlen(_vsub((ol["eye_upper_lid_l"]["point"].x, ol["eye_upper_lid_l"]["point"].y, ol["eye_upper_lid_l"]["point"].z),
                       (bl["eye_upper_lid_l"]["point"].x, bl["eye_upper_lid_l"]["point"].y, bl["eye_upper_lid_l"]["point"].z))) < 1e-4
    assert _vlen(_vsub((ol["eye_upper_lid_r"]["point"].x, ol["eye_upper_lid_r"]["point"].y, ol["eye_upper_lid_r"]["point"].z),
                       (bl["eye_upper_lid_r"]["point"].x, bl["eye_upper_lid_r"]["point"].y, bl["eye_upper_lid_r"]["point"].z))) > 0.003

    # Bilateral X-mirroring on eyes.move: +x widens IPD, -x narrows IPD.
    p_wide = mw.person("male", age=25, regions={"eyes": {"move": (0.005, 0.0, 0.0)}})
    p_close = mw.person("male", age=25, regions={"eyes": {"move": (-0.005, 0.0, 0.0)}})
    ipd_base = 0.5 * (bl["eye_inner_l"]["point"].x + bl["eye_outer_l"]["point"].x) - 0.5 * (
        bl["eye_inner_r"]["point"].x + bl["eye_outer_r"]["point"].x
    )
    wl = p_wide.face_landmarks
    cl = p_close.face_landmarks
    ipd_wide = 0.5 * (wl["eye_inner_l"]["point"].x + wl["eye_outer_l"]["point"].x) - 0.5 * (
        wl["eye_inner_r"]["point"].x + wl["eye_outer_r"]["point"].x
    )
    ipd_close = 0.5 * (cl["eye_inner_l"]["point"].x + cl["eye_outer_l"]["point"].x) - 0.5 * (
        cl["eye_inner_r"]["point"].x + cl["eye_outer_r"]["point"].x
    )
    assert ipd_wide > ipd_base + 0.008
    assert ipd_close < ipd_base - 0.007

    # Soft limits emit beyond_human advice and still build sound.
    for reg, fld, val in (
        ("eyes", "fold", 2.0),
        ("ear_tips", "point", 1.8),
        ("lips", "fullness", 2.1),
        ("jaw", "square", 1.8),
    ):
        p_bh = mw.person("male", age=25, regions={reg: {fld: val}})
        arts = _build_asset_artifacts(
            mw.asset("bh", p_bh, style="neutral"),
            "none", None, None, "front", "neutral", "standard", None,
        )
        rep = json.loads(arts["check_json"])
        assert rep["ok"] is True
        assert any(w["code"] == "beyond_human" and w["class"] == "advice" for w in rep["warnings"])

    # Invalid values still raise ValueError.
    with pytest.raises(ValueError):
        mw.person(regions={"lips": {"fullness": 0.0}})
    with pytest.raises(ValueError):
        mw.person(regions={"eyes": {"unknown_field": 1.0}})


def test_face_dials_joints_follow_shape() -> None:
    """Eye, lid, jaw, and mouth joints track face dial displacements."""
    base = mw.person("male", age=25)
    bj = base.joints

    p_eyes = mw.person(
        "male", age=25,
        regions={"eyes": {"move": (0.005, 0.0, 0.0), "depth": 1.45, "fold": 1.0}},
    )
    assert p_eyes.joints["l-eye"].x - bj["l-eye"].x > 0.003
    assert p_eyes.joints["r-eye"].x - bj["r-eye"].x < -0.003
    assert p_eyes.joints["l-eye"].z - bj["l-eye"].z < -0.003
    assert p_eyes.joints["l-upperlid"].y - bj["l-upperlid"].y < -0.002

    p_chin = mw.person("male", age=25, regions={"chin": {"length": 1.40, "depth": 1.45}})
    assert p_chin.joints["jaw"].y - bj["jaw"].y < -0.001
    assert p_chin.joints["jaw"].z - bj["jaw"].z > 0.002

    p_lips = mw.person("male", age=25, regions={"lips": {"fullness": 1.45}})
    assert p_lips.joints["mouth"].z - bj["mouth"].z > 0.001


def _all_face_regions() -> dict[str, dict[str, object]]:
    return {
        "head": {"size": 1.06, "width": 1.08, "length": 0.95},
        "jaw": {"width": 1.12, "square": 0.85},
        "chin": {"length": 1.25, "depth": 1.30},
        "cheekbones": {"width": 1.20, "move": (0.0, 0.005, 0.0)},
        "forehead": {"length": 1.20},
        "eyes": {"size": 1.15, "move": (0.003, 0.0, 0.0), "angle": 8.0, "depth": 1.25, "fold": 0.75},
        "brows": {"move": (0.0, -0.004, 0.0), "depth": 1.30, "angle": 10.0},
        "nose": {"length": 1.12, "width": 1.10},
        "nose_bridge": {"depth": 1.25, "curve": 0.70},
        "nose_tip": {"move": (0.0, 0.004, 0.0), "size": 1.20},
        "nostrils": {"width": 1.20, "flare": 0.75},
        "mouth": {"width": 1.12, "move": (0.0, -0.004, 0.0)},
        "lips": {"fullness": 1.25},
        "lip_upper": {"size": 1.20},
        "lip_lower": {"size": 1.20},
        "mouth_corners": {"move": (0.0, 0.004, 0.0)},
        "ears": {"size": 1.15, "flare": 0.65, "angle": 8.0},
        "ear_lobes": {"size": 1.25},
        "ear_tips": {"point": 0.85},
    }


def test_face_dials_ages_below_neck_and_timing() -> None:
    """Fine face dials work cleanly at ages 25 and 80, leave below-neck untouched, and add < 0.30 s."""
    fine_only = {k: dict(v) for k, v in _all_face_regions().items() if k not in ("head", "nose", "mouth")}
    fine_only["jaw"] = {"square": 0.85}
    fine_only["ears"] = {"flare": 0.65, "angle": 8.0}

    for sex in ("male", "female"):
        for age in (25, 80):
            base = mw.person(sex, age=age)
            p = mw.person(sex, age=age, regions=fine_only)
            assert p.self_check["open_edges"] == 0
            assert p.self_check["coincident"] == 0
            neck_y = base.joints["neck"].y
            bv, _ = base.surface()
            pv, _ = p.surface()
            for i in range(len(bv)):
                if bv[i][1] < neck_y:
                    assert _vlen(_vsub(pv[i], bv[i])) < 1e-9, f"{sex} age={age} moved below-neck v={i}"

    # Timing: all 37 face dials set adds < 0.30 s at default detail (best of 5 runs).
    mw.person("male", age=25)
    all_reg = _all_face_regions()
    t_base = []
    t_all = []
    for _ in range(5):
        t0 = time.perf_counter()
        mw.person("male", age=25)
        t_base.append(time.perf_counter() - t0)
        t1 = time.perf_counter()
        mw.person("male", age=25, regions=all_reg)
        t_all.append(time.perf_counter() - t1)
    added = min(t_all) - min(t_base)
    assert added < 0.30, f"All face dials added {added:.3f}s (base={min(t_base):.3f}s, all={min(t_all):.3f}s)"


def _run_random_mixes(count: int) -> None:
    rng = 0x69_FACE_5EED_2026

    def next_u01() -> float:
        nonlocal rng
        rng ^= (rng << 13) & 0xFFFFFFFFFFFFFFFF
        rng ^= (rng >> 7) & 0xFFFFFFFFFFFFFFFF
        rng ^= (rng << 17) & 0xFFFFFFFFFFFFFFFF
        return rng / float(0xFFFFFFFFFFFFFFFF)

    def lerp(lo: float, hi: float) -> float:
        return lo + (hi - lo) * next_u01()

    sexes = ("male", "female")
    ages = (25, 80)
    base_cache: dict[tuple[str, int], tuple[object, dict[str, int]]] = {}

    for idx in range(count):
        sex = sexes[idx % 2]
        age = ages[(idx // 2) % len(ages)]
        key = (sex, age)
        if key not in base_cache:
            b = mw.person(sex, age=age)
            bmap = {int(bp): i for i, bp in enumerate(b.body_point_ids)}
            blm = b.face_landmarks
            base_cache[key] = (
                b,
                {k: bmap[int(blm[k]["body_point"])] for k in ("nose_tip", "chin", "lip_upper", "lip_lower", "nostril_l", "nostril_r")},
            )
        b_ref, b_idx = base_cache[key]
        regions = {
            "head": {"size": lerp(0.85, 1.15), "length": lerp(0.86, 1.16), "width": lerp(0.85, 1.18)},
            "jaw": {"width": lerp(0.78, 1.25), "square": lerp(-1.0, 1.0)},
            "chin": {"length": lerp(0.70, 1.40), "depth": lerp(0.65, 1.45)},
            "cheekbones": {"width": lerp(0.75, 1.30), "move": (0.0, lerp(-0.008, 0.008), 0.0)},
            "forehead": {"length": lerp(0.75, 1.30)},
            "eyes": {
                "size": lerp(0.75, 1.30),
                "move": (lerp(-0.005, 0.005), 0.0, 0.0),
                "angle": lerp(-12.0, 12.0),
                "depth": lerp(0.65, 1.45),
                "fold": lerp(-1.0, 1.0),
            },
            "brows": {"move": (0.0, lerp(-0.007, 0.008), 0.0), "depth": lerp(0.65, 1.45), "angle": lerp(-15.0, 15.0)},
            "nose": {"length": lerp(0.80, 1.25), "width": lerp(0.75, 1.30)},
            "nose_bridge": {"depth": lerp(0.65, 1.45), "curve": lerp(-1.0, 1.0)},
            "nose_tip": {"move": (0.0, lerp(-0.008, 0.008), 0.0), "size": lerp(0.70, 1.40)},
            "nostrils": {"width": lerp(0.75, 1.35), "flare": lerp(-1.0, 1.0)},
            "mouth": {"width": lerp(0.80, 1.25), "move": (0.0, lerp(-0.008, 0.008), 0.0)},
            "lips": {"fullness": lerp(0.65, 1.45)},
            "lip_upper": {"size": lerp(0.70, 1.40)},
            "lip_lower": {"size": lerp(0.70, 1.40)},
            "mouth_corners": {"move": (0.0, lerp(-0.006, 0.006), 0.0)},
            "ears": {"size": lerp(0.75, 1.35), "flare": lerp(-1.0, 1.0), "angle": lerp(-15.0, 15.0)},
            "ear_lobes": {"size": lerp(0.70, 1.45)},
            "ear_tips": {"point": lerp(-0.5, 1.0)},
        }
        p = mw.person(sex, age=age, regions=regions)
        assert p.self_check["open_edges"] == 0, f"mix #{idx} open_edges"
        assert p.self_check["coincident"] == 0, f"mix #{idx} coincident"
        lm = p.face_landmarks
        assert lm["eye_upper_lid_l"]["point"].y > lm["eye_lower_lid_l"]["point"].y + 0.0005, f"mix #{idx} L lid"
        assert lm["eye_upper_lid_r"]["point"].y > lm["eye_lower_lid_r"]["point"].y + 0.0005, f"mix #{idx} R lid"
        assert lm["lip_upper"]["point"].y > lm["lip_lower"]["point"].y + 0.001, f"mix #{idx} lips"
        assert lm["nostril_l"]["point"].x > lm["nostril_r"]["point"].x + 0.0025, f"mix #{idx} nostrils"
        # Round 3 Mix Look Guard: lips stay behind nose_tip -> chin E-line and nostrils stay open.
        sv = p._surface_points
        bv = b_ref._surface_points
        nt_p, ch_p = sv[b_idx["nose_tip"]], sv[b_idx["chin"]]
        dy = max(nt_p[1] - ch_p[1], 0.02)
        for lk in ("lip_upper", "lip_lower"):
            lp = sv[b_idx[lk]]
            t = max(-0.1, min(1.1, (lp[1] - ch_p[1]) / dy))
            z_line = ch_p[2] + t * (nt_p[2] - ch_p[2])
            assert (lp[2] - z_line) * 1000.0 <= 0.25, f"mix #{idx} {lk} overshot E-line"
        base_span = max(bv[b_idx["nostril_l"]][0] - bv[b_idx["nostril_r"]][0], 0.004)
        cur_span = sv[b_idx["nostril_l"]][0] - sv[b_idx["nostril_r"]][0]
        assert cur_span / base_span >= 0.60, f"mix #{idx} nostril span ratio {cur_span / base_span:.2f}"


def test_face_dials_seeded_mixes_200() -> None:
    """200 seeded random mixes of all 37 face dials across sexes and ages."""
    _run_random_mixes(200)


def test_round3_ear_guard_jaw_and_neck() -> None:
    """Check ear locality, jaw outline and neck girth."""
    # 1. Ear small-move guard: small z-move stays on the ears, never feathers onto eye sockets.
    base = mw.person("male")
    mod = mw.person("male", regions={"ears": {"width": 1.3, "move": (0.0, 0.0, -0.004)}})
    vb, vm = base._surface_points, mod._surface_points
    moved = sum(1 for a, b in zip(vb, vm) if math.dist(a, b) > 5e-5)
    assert moved < 1200, f"ears small move leaked onto {moved} points"
    bmap = {int(bp): i for i, bp in enumerate(base.body_point_ids)}
    for k in ("eye_inner_l", "eye_outer_l", "cheekbone_l", "brow_outer_l"):
        vi = bmap[int(base.face_landmarks[k]["body_point"])]
        assert math.dist(vb[vi], vm[vi]) * 1000.0 < 0.1, f"ears small move shifted {k}"

    # 2. jaw.width moves gonial angles clearly with zero nose bleed.
    for sex, age in (("male", 25.0), ("female", 25.0)):
        base = mw.person(sex, age=age)
        vb = base._surface_points
        bmap = {int(bp): i for i, bp in enumerate(base.body_point_ids)}
        jal = bmap[int(base.face_landmarks["jaw_angle_l"]["body_point"])]
        for w, min_dx in ((0.5, 10.0), (1.25, 5.0), (1.8, 13.0)):
            mod = mw.person(sex, age=age, regions={"jaw": {"width": w}})
            vm = mod._surface_points
            dx = (vm[jal][0] - vb[jal][0]) * 1000.0 * (1.0 if w > 1.0 else -1.0)
            assert dx >= min_dx, f"{sex} age={age} jaw.width={w} jaw_angle dx={dx:.2f} mm"
            for nk in ("nose_tip", "nose_wing_l", "nostril_l", "mouth_corner_l"):
                ni = bmap[int(base.face_landmarks[nk]["body_point"])]
                assert math.dist(vb[ni], vm[ni]) * 1000.0 <= 0.15

    # 3. neck.width & neck.depth visibly change neck girth without jutting the chin.
    for sex in ("male", "female"):
        base = mw.person(sex)
        vb = base._surface_points
        bmap = {int(bp): i for i, bp in enumerate(base.body_point_ids)}
        chin_i = bmap[int(base.face_landmarks["chin"]["body_point"])]
        chin_y = vb[chin_i][1]
        neck_y = base.bone("Neck").head.y
        col = [
            i for i, v in enumerate(vb)
            if neck_y - 0.015 <= v[1] <= max(chin_y - 0.010, neck_y + 0.020)
            and abs(v[0]) < 0.125
            and v[2] < vb[chin_i][2] - 0.03
        ]
        w_lo = mw.person(sex, regions={"neck": {"width": 0.7}})._surface_points
        w_hi = mw.person(sex, regions={"neck": {"width": 1.4}})._surface_points
        dx = ((max(w_hi[i][0] for i in col) - min(w_hi[i][0] for i in col))
              - (max(w_lo[i][0] for i in col) - min(w_lo[i][0] for i in col))) * 1000.0
        assert dx >= 14.0, f"{sex} neck width sweep only {dx:.1f} mm"
        d_lo = mw.person(sex, regions={"neck": {"depth": 0.7}})._surface_points
        d_hi = mw.person(sex, regions={"neck": {"depth": 1.4}})._surface_points
        dz = ((max(d_hi[i][2] for i in col) - min(d_hi[i][2] for i in col))
              - (max(d_lo[i][2] for i in col) - min(d_lo[i][2] for i in col))) * 1000.0
        assert dz >= 10.0, f"{sex} neck depth sweep only {dz:.1f} mm"
        assert math.dist(vb[chin_i], d_hi[chin_i]) * 1000.0 <= 5.0
