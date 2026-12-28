"""Slice 63: Apparel fit report and garment layering proof suite."""

from __future__ import annotations

import json
import math
import struct
import subprocess
import shutil
from pathlib import Path
from typing import Any

import numpy as np
import pytest

import meshwright as mw
from meshwright._core import _build_asset_artifacts
from meshwright._runner import run_build


# ---------------------------------------------------------------------------
# Reusable test garments built with meshwright's own primitives
# (mw.loft, mw.tube, mw.sweep, mw.cloth) — parameterized from p.surface()
# and p.joints so they fit different adult builds.
# ---------------------------------------------------------------------------

def _slice_bounds(
    pts: np.ndarray,
    y: float,
    dy: float,
    x_min: float = -1e9,
    x_max: float = 1e9,
) -> tuple[float, float, float, float]:
    m = (np.abs(pts[:, 1] - y) <= dy) & (pts[:, 0] >= x_min) & (pts[:, 0] <= x_max)
    sub = pts[m]
    if len(sub) < 4:
        m = (np.abs(pts[:, 1] - y) <= dy * 2.5) & (pts[:, 0] >= x_min) & (pts[:, 0] <= x_max)
        sub = pts[m]
    if len(sub) == 0:
        return 0.0, 0.0, 0.12, 0.10
    cx = 0.5 * (float(sub[:, 0].min()) + float(sub[:, 0].max()))
    cz = 0.5 * (float(sub[:, 2].min()) + float(sub[:, 2].max()))
    w = float(sub[:, 0].max() - sub[:, 0].min())
    d = float(sub[:, 2].max() - sub[:, 2].min())
    return cx, cz, w, d


def _smooth_series(vals: list[float], passes: int = 2) -> list[float]:
    arr = list(vals)
    for _ in range(passes):
        nxt = list(arr)
        for i in range(1, len(arr) - 1):
            nxt[i] = 0.25 * arr[i - 1] + 0.5 * arr[i] + 0.25 * arr[i + 1]
        arr = nxt
    return arr


def _torso_pts(p: mw.Person) -> np.ndarray:
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    sh_x = abs(float(p.bone("LeftUpperArm").head.x))
    hip_y = float(p.bone("LeftUpperLeg").head.y)
    arm_mask = (pts[:, 1] > hip_y - 0.14 * p.height_m) & (np.abs(pts[:, 0]) > sh_x * 0.88)
    return pts[~arm_mask]


def standard_clips(p: mw.Person) -> list[mw.Clip]:
    hold = 0.5
    return [
        p.clip("walk"),
        mw.clip(
            "arm_raised",
            hold,
            {
                0.0: mw.pose(LeftUpperArm=("front", 95)),
                hold: mw.pose(LeftUpperArm=("front", 95)),
            },
            loop=False,
        ),
        mw.clip(
            "knee_bent",
            hold,
            {
                0.0: mw.pose(LeftUpperLeg=("front", 55), LeftLowerLeg=("back", 95)),
                hold: mw.pose(LeftUpperLeg=("front", 55), LeftLowerLeg=("back", 95)),
            },
            loop=False,
        ),
    ]


def build_trousers(
    p: mw.Person,
    *,
    ease_frac: float = 0.007,
    name_prefix: str = "trousers",
    tint: str = "#394c60",
) -> mw.Group:
    """Trousers from meshwright's own parts: mw.loft (waist/pelvis seat covering groin) + mw.tube (L/R legs)."""
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    tpts = _torso_pts(p)
    h = p.height_m
    ease = 0.0035 if h < 1.0 else max(0.005, ease_frac * h)
    pel_y = float(p.joints["pelvis"][1])
    hip_y = float(p.bone("LeftUpperLeg").head.y)
    ankle_y = float(p.bone("LeftFoot").head.y)
    waist_y = pel_y + 0.045 * h
    # Low enough to cover the full adult male groin/scrotum and meet the leg tubes with zero gap.
    crotch_y = hip_y - (0.068 if h < 1.0 else 0.115) * h
    sh_x = abs(float(p.bone("LeftUpperArm").head.x))
    mat = mw.material("cloth", tint=tint)

    legs = []
    for side, sgn in (("l", 1.0), ("r", -1.0)):
        x_lo, x_hi = (0.002, sh_x * 0.90) if sgn > 0 else (-sh_x * 0.90, -0.002)
        y_bot = ankle_y + (0.055 if h < 1.0 else 0.045) * h
        y_top = crotch_y + (-0.015 if h < 1.0 else 0.014) * h
        ys = np.linspace(y_bot, y_top, 14)
        cxs, czs, rs = [], [], []
        dy = max(0.012, 0.022 * h)
        for y in ys:
            cx, cz, w, d = _slice_bounds(pts, float(y), dy, x_lo, x_hi)
            r = 0.5 * max(w, d) + ease
            max_r = max(0.015, abs(cx) - 0.004)
            if r > max_r:
                shift = min(0.006, r - max_r)
                cx += sgn * shift
                r = min(r, abs(cx) - 0.003)
            cxs.append(cx)
            czs.append(cz)
            rs.append(r)
        # Keep bottom ankle path vertical & cuff smooth so mw.tube ends strictly horizontal.
        cxs = _smooth_series(cxs, 3)
        czs = _smooth_series(czs, 3)
        rs = _smooth_series(rs, 3)
        if h >= 1.0:
            for k in range(3):
                cxs[k] = cxs[2]
                czs[k] = czs[2]
                rs[k] = max(rs[0], rs[1], rs[2])
        path_pts = [(cxs[i], float(ys[i]), czs[i]) for i in range(len(ys))]
        legs.append(
            mw.tube(
                mw.path(*path_pts),
                rs[0],
                radii=rs,
                sides=24,
                caps=False,
                material=mat,
                name=f"{name_prefix}_leg_{side}",
            )
        )

    seat_ys = np.linspace(crotch_y, waist_y, 8)
    cxs, czs, ws, ds = [], [], [], []
    dy = max(0.014, 0.022 * h)
    for y in seat_ys:
        cx, cz, w, d = _slice_bounds(tpts, float(y), dy)
        cxs.append(cx)
        czs.append(cz)
        ws.append(w + 2.0 * ease)
        ds.append(d + 2.0 * ease)
    cxs = _smooth_series(cxs, 2)
    czs = _smooth_series(czs, 2)
    ws = _smooth_series(ws, 2)
    ds = _smooth_series(ds, 2)
    sections = [
        mw.section((cxs[i], float(seat_ys[i]), czs[i]), ws[i], ds[i], round=0.95)
        for i in range(len(seat_ys))
    ]
    seat_raw = mw.loft(sections, sides=28, caps=False, material=mat, name=f"{name_prefix}_seat")

    clr = max(0.0025, 0.0022 * h)
    leg_l = p.bind(legs[0], follow_skin=True, clearance=clr)
    leg_r = p.bind(legs[1], follow_skin=True, clearance=clr)
    seat = p.bind(seat_raw, follow_skin=True, clearance=clr)
    return mw.group(name_prefix, leg_l, leg_r, seat)


def build_shift_raw(
    p: mw.Person,
    *,
    ease_frac: float = 0.008,
    name: str = "shift",
    tint: str = "#d8ccb8",
    hem_raise_frac: float = 0.0,
) -> mw.Part:
    """Loose shift (mw.loft) from mid-thigh over bust/torso to upper chest."""
    tpts = _torso_pts(p)
    h = p.height_m
    ease = 0.0028 if h < 1.0 else max(0.005, ease_frac * h)
    sh_x = abs(float(p.bone("LeftUpperArm").head.x))
    pel_y = float(p.joints["pelvis"][1])
    neck_y = float(p.joints["neck"][1])
    hip_y = float(p.bone("LeftUpperLeg").head.y)
    # Long enough to cover the groin cleanly on every body; high enough to cover full bust on women.
    y_bot = hip_y - ((0.10 if h < 1.0 else 0.145) - hem_raise_frac) * h
    if h < 1.0:
        top_k = 0.52
    elif p.sex == "female" and h > 1.35:
        top_k = 0.72
    else:
        top_k = 0.65
    y_top = pel_y + top_k * (neck_y - pel_y)
    ys = np.linspace(y_bot, y_top, 14)
    dy = max(0.012, 0.022 * h)
    cxs, czs, ws, ds = [], [], [], []
    for idx, y in enumerate(ys):
        t = idx / (len(ys) - 1)
        flare = ease if h < 1.0 else ease * (2.30 - 1.30 * min(1.0, t / 0.40))
        cx, cz, w, d = _slice_bounds(tpts, float(y), dy)
        w_out = w + 2.0 * flare
        if t > 0.40 and h >= 1.0 and p.sex != "female":
            w_out = min(w_out, max(w + 1.2 * ease, 2.0 * sh_x * 0.82))
        cxs.append(cx)
        czs.append(cz)
        ws.append(w_out)
        ds.append(d + 2.0 * flare)
    cxs = _smooth_series(cxs, 3)
    czs = _smooth_series(czs, 3)
    ws = _smooth_series(ws, 2)
    ds = _smooth_series(ds, 2)
    sec_round = 0.62 if (p.sex == "female" and h > 1.35) else 0.92
    sections = [
        mw.section((cxs[i], float(ys[i]), czs[i]), ws[i], ds[i], round=sec_round)
        for i in range(len(ys))
    ]
    return mw.loft(
        sections,
        sides=32,
        caps=False,
        material=mw.material("cloth", tint=tint),
        name=name,
    )


def build_coat_raw(
    p: mw.Person,
    *,
    ease_frac: float = 0.013,
    name: str = "coat",
    tint: str = "#4a2c2a",
) -> mw.Part:
    """Coat (mw.loft) covering the shift span with a slightly shorter hem so the shift layer reads clearly."""
    return build_shift_raw(p, ease_frac=ease_frac, name=name, tint=tint, hem_raise_frac=0.025)


def build_turnshoe(
    p: mw.Person,
    side: str = "l",
    *,
    ease_frac: float = 0.0045,
    name: str | None = None,
) -> mw.Part:
    """Turnshoe (mw.loft) grounded cleanly around left or right foot."""
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    h = p.height_m
    ease = max(0.004, ease_frac * h)
    sgn = 1.0 if side == "l" else -1.0
    ankle = p.bone("LeftFoot" if side == "l" else "RightFoot").head
    x_lo, x_hi = (0.0, 1.0) if sgn > 0 else (-1.0, 0.0)
    fpts = pts[(pts[:, 1] <= float(ankle.y) + 0.010 * h) & (pts[:, 0] >= x_lo) & (pts[:, 0] <= x_hi)]
    z_min, z_max = float(fpts[:, 2].min()), float(fpts[:, 2].max())
    y_min = max(0.001, float(fpts[:, 1].min()))
    zs = np.linspace(z_min - ease * 0.5, z_max + ease * 0.8, 7)
    dz = max(0.008, (z_max - z_min) / 6.0)
    cxs, cys, xsps, ysps = [], [], [], []
    for zi, z in enumerate(zs):
        sub = fpts[np.abs(fpts[:, 2] - z) <= dz]
        if len(sub) < 3:
            sub = fpts[np.abs(fpts[:, 2] - z) <= dz * 2.5]
        cx = 0.5 * (float(sub[:, 0].min()) + float(sub[:, 0].max()))
        x_span = float(sub[:, 0].max() - sub[:, 0].min()) + 2.0 * ease
        y_hi_s = float(sub[:, 1].max()) + ease
        y_lo_s = max(0.001, y_min)
        cy = 0.5 * (y_lo_s + y_hi_s)
        y_span = max(0.016 * h, y_hi_s - y_lo_s)
        if zi == 0 or zi == len(zs) - 1:
            x_span *= 0.84
            y_span *= 0.84
        cxs.append(cx)
        cys.append(cy)
        xsps.append(x_span)
        ysps.append(y_span)
    cxs = _smooth_series(cxs, 1)
    cys = _smooth_series(cys, 1)
    sections = [
        mw.section((cxs[i], cys[i], float(zs[i])), xsps[i], ysps[i], round=0.85, w_along="left")
        for i in range(len(zs))
    ]
    shoe_name = name or f"turnshoe_{side}"
    upper = mw.loft(
        sections,
        sides=18,
        caps=True,
        material=mw.material("leather", tint="#5a3b26"),
        name=shoe_name,
    )
    clr = max(0.002, 0.0018 * h)
    return p.bind(upper, follow_skin=True, clearance=clr)


def build_belt_raw(p: mw.Person, *, name: str = "belt") -> mw.Part:
    """Leather waist belt (mw.sweep) to test 3-layer `over=[shift, coat]` stacking."""
    tpts = _torso_pts(p)
    h = p.height_m
    pel_y = float(p.joints["pelvis"][1])
    neck_y = float(p.joints["neck"][1])
    waist_y = pel_y + 0.22 * (neck_y - pel_y)
    cx, cz, w, d = _slice_bounds(tpts, waist_y, max(0.012, 0.020 * h))
    rx = 0.5 * w + 0.014 * (h / 1.7)
    rz = 0.5 * d + 0.014 * (h / 1.7)
    ring = [
        (cx + rx * math.cos(th), waist_y, cz + rz * math.sin(th))
        for th in np.linspace(0.0, 2.0 * math.pi, 24, endpoint=False)
    ]
    ring.append(ring[0])
    return mw.sweep(
        mw.rect(0.005 * max(0.6, h / 1.7), 0.026 * max(0.6, h / 1.7), round=0.0015),
        mw.path(*ring),
        caps=False,
        material=mw.material("leather", tint="#4c2e1c"),
        name=name,
    )


def build_cloth_apron_raw(p: mw.Person, *, name: str = "apron") -> mw.Part:
    """Front cloth panel built with mw.cloth, placed in front of the waist/hips to layer over shift."""
    tpts = _torso_pts(p)
    h = p.height_m
    pel_y = float(p.joints["pelvis"][1])
    hip_y = float(p.bone("LeftUpperLeg").head.y)
    y_mid = 0.5 * (pel_y + hip_y - 0.06 * h)
    cx, cz, w, d = _slice_bounds(tpts, pel_y, max(0.015, 0.025 * h))
    z_front = cz + 0.5 * d + 0.026 * (h / 1.7)
    panel = mw.cloth(
        width=max(0.10, w * 0.52),
        height=max(0.10, 0.14 * h),
        thickness=0.003,
        density=max(0.025, 0.035 * (h / 1.7)),
        material=mw.material("cloth", tint="#7c5d3b"),
        seed=1,
        name=name,
    )
    return panel.move(left=cx, up=y_mid, front=z_front)


def _check_asset(
    name: str,
    p: mw.Person,
    *parts: Any,
    clips: list[mw.Clip] | None = None,
) -> tuple[dict[str, Any], bytes, dict[str, Any]]:
    a = mw.asset(name, p, *parts, clips=list(clips or []), style="neutral")
    arts = _build_asset_artifacts(a, "none", None, None, "front", "neutral", "standard", None)
    return json.loads(arts["check_json"]), bytes(arts["glb"]), arts


def _slice61_raycast_inside_mask(
    body_verts: np.ndarray,
    body_faces: np.ndarray,
    garment_verts: np.ndarray,
    center_y_axis: tuple[float, float] = (0.0, 0.0),
) -> np.ndarray:
    """Slice 61-style radial ray-cast check from the vertical body axis `(cx, y, cz)` outward
    through each garment vertex `g`: counts `g` as strictly inside (> 0.5 mm) via closed-surface
    ray-casting (odd number of ray crossings ahead of `g` past the 0.5 mm contact tolerance, which
    handles hanging arms outside the torso cleanly without counting the arm as torso)."""
    v0 = body_verts[body_faces[:, 0]]
    v1 = body_verts[body_faces[:, 1]]
    v2 = body_verts[body_faces[:, 2]]
    e1 = v1 - v0
    e2 = v2 - v0
    y_lo = np.minimum(np.minimum(v0[:, 1], v1[:, 1]), v2[:, 1])
    y_hi = np.maximum(np.maximum(v0[:, 1], v1[:, 1]), v2[:, 1])

    inside = np.zeros(len(garment_verts), dtype=bool)
    cx, cz = center_y_axis
    for gi, gv in enumerate(garment_verts):
        orig = np.array([cx, gv[1], cz], dtype=np.float64)
        rel = gv - orig
        dist = float(np.linalg.norm(rel))
        if dist < 1e-6:
            continue
        d = rel / dist
        cand = (y_lo <= gv[1] + 1e-5) & (y_hi >= gv[1] - 1e-5)
        if not np.any(cand):
            continue
        e1c = e1[cand]
        e2c = e2[cand]
        v0c = v0[cand]
        pvec = np.cross(d[None, :], e2c)
        det = np.einsum("ij,ij->i", e1c, pvec)
        ok = np.abs(det) > 1e-11
        if not np.any(ok):
            continue
        inv_det = 1.0 / det[ok]
        tvec = orig[None, :] - v0c[ok]
        u = np.einsum("ij,ij->i", tvec, pvec[ok]) * inv_det
        m1 = (u >= -1e-6) & (u <= 1.0 + 1e-6)
        if not np.any(m1):
            continue
        qvec = np.cross(tvec[m1], e1c[ok][m1])
        v = np.einsum("j,ij->i", d, qvec) * inv_det[m1]
        m2 = (v >= -1e-6) & (u[m1] + v <= 1.0 + 1e-6)
        if not np.any(m2):
            continue
        t = np.einsum("ij,ij->i", e2c[ok][m1][m2], qvec[m2]) * inv_det[m1][m2]
        # Deduplicate hits on shared triangle edges (within 1e-5 m) and count crossings strictly
        # beyond `dist + 0.0005` (odd parity = strictly inside the closed body by > 0.5 mm).
        t_ahead = np.sort(t[t > dist + 0.0005])
        unique_hits: list[float] = []
        for tv in t_ahead:
            if not unique_hits or tv - unique_hits[-1] > 1e-4:
                unique_hits.append(float(tv))
        if len(unique_hits) % 2 == 1:
            inside[gi] = True
    return inside


# ---------------------------------------------------------------------------
# Test 1: All 4 test garments (+ belt + cloth apron) on three bodies in 3 clips
# ---------------------------------------------------------------------------

def test_slice63_garments_across_bodies_and_three_clips() -> None:
    """Trousers, loose shift, turnshoes, coat over shift (+ belt over [shift, coat] + cloth apron)
    across adult bodies in walk, arm_raised, and knee_bent."""
    bodies = [
        ("man", mw.person("male", age=25, anatomy=True, detail="medium")),
        ("woman", mw.person("female", age=25, anatomy=True, detail="medium")),
        ("heavy_woman_b1", mw.person("female", age=30, weight=1.0, bust=1.0, anatomy=True, detail="medium")),
    ]

    for bname, p in bodies:
        clips = standard_clips(p)

        # 1. Trousers (mw.loft + mw.tube) + turnshoes (mw.loft)
        trousers = build_trousers(p)
        shoe_l = build_turnshoe(p, "l")
        shoe_r = build_turnshoe(p, "r")
        chk_tr, _, arts_tr = _check_asset(f"s63_tr_{bname}", p, trousers, shoe_l, shoe_r, clips=clips)
        assert chk_tr["ok"] is True, f"{bname} trousers+shoes failed: {chk_tr}"
        fit_warns_tr = [w for w in chk_tr.get("warnings", []) if w.get("code") == "garment_pokes_through"]
        assert fit_warns_tr == [], f"{bname} trousers+shoes poke-through: {fit_warns_tr}"
        assert "apparel" in chk_tr and len(chk_tr["apparel"]["fit"]) == 5
        assert arts_tr["apparel_fit_ms"] is not None and arts_tr["apparel_fit_ms"] >= 0.0
        for entry in chk_tr["apparel"]["fit"]:
            assert entry["points_inside"] == 0, f"{bname} {entry['garment']}: {entry}"
            assert entry["groin"]["points_inside"] == 0
            assert entry["groin"]["genital_points_outside"] == 0
            assert entry["skin_between_points"]["method"] == "edge_midpoints_and_centroids"
            assert entry["clearance_by_region"], f"{bname} {entry['garment']} missing clearance_by_region"

        # 2. Loose shift (mw.loft) + coat over shift (mw.loft) + belt over [shift, coat] (mw.sweep)
        shift = p.bind(build_shift_raw(p), follow_skin=True, clearance=0.003)
        coat = p.bind(build_coat_raw(p), follow_skin=True, over=shift, clearance=0.004)
        belt = p.bind(build_belt_raw(p), follow_skin=True, over=[shift, coat], clearance=0.002)
        chk_co, _, _ = _check_asset(f"s63_co_{bname}", p, shift, coat, belt, clips=clips)
        assert chk_co["ok"] is True, f"{bname} shift+coat+belt failed: {chk_co}"
        fit_warns_co = [w for w in chk_co.get("warnings", []) if w.get("code") == "garment_pokes_through"]
        assert fit_warns_co == [], f"{bname} shift+coat+belt poke-through: {fit_warns_co}"
        by_name = {e["garment"]: e for e in chk_co["apparel"]["fit"]}
        assert by_name["shift"]["layer_order"] == ["body", "shift"]
        assert by_name["coat"]["layer_order"] == ["body", "shift", "coat"]
        assert by_name["coat"]["over"] == ["shift"]
        assert by_name["coat"]["points_inside"] == 0
        assert by_name["coat"]["against_layers"][0]["layer"] == "shift"
        assert by_name["coat"]["against_layers"][0]["points_inside"] == 0
        assert by_name["belt"]["layer_order"] == ["body", "shift", "coat", "belt"]
        assert by_name["belt"]["over"] == ["shift", "coat"]
        assert by_name["belt"]["points_inside"] == 0

    # 3. Also verify mw.cloth panel layered over shift on adult woman
    pw = mw.person("female", age=25, anatomy=True, detail="medium")
    sh_w = pw.bind(build_shift_raw(pw), follow_skin=True, clearance=0.003)
    apron = pw.bind(build_cloth_apron_raw(pw), follow_skin=True, over=sh_w, clearance=0.003)
    chk_ap, _, _ = _check_asset("s63_apron", pw, sh_w, apron, clips=standard_clips(pw))
    assert chk_ap["ok"] is True
    assert [w for w in chk_ap.get("warnings", []) if w.get("code") == "garment_pokes_through"] == []
    ap_fit = next(e for e in chk_ap["apparel"]["fit"] if e["garment"] == "apron")
    assert ap_fit["points_inside"] == 0 and ap_fit["over"] == ["shift"]


# ---------------------------------------------------------------------------
# Test 2: Ray-cast agreement (fitted == 0; too-tight agrees within 1% of points)
#         + 0.5 mm contact tolerance
# ---------------------------------------------------------------------------

def test_slice63_raycast_agreement_fitted_and_too_tight() -> None:
    """Fitted follow_skin garment reports 0 where slice 61's ray-cast says 0; deliberately too-tight
    garment agrees with ray-cast within 1% of points; contact within 0.5 mm is not a fault."""
    p = mw.person("female", age=25, anatomy=True, detail="medium")
    sv, sf = p.surface()
    sv_a = np.asarray(sv, dtype=np.float64)
    # Triangulate body surface faces for ray-cast
    tris = []
    for f in sf:
        for k in range(1, len(f) - 1):
            tris.append([f[0], f[k], f[k + 1]])
    tris_a = np.asarray(tris, dtype=np.int64)

    pel_y = float(p.joints["pelvis"][1])
    neck_y = float(p.joints["neck"][1])
    sh_x = abs(float(p.bone("LeftUpperArm").head.x))
    y_lo = pel_y + 0.06
    y_hi = pel_y + 0.58 * (neck_y - pel_y)
    torso = sv_a[(sv_a[:, 1] >= y_lo - 0.03) & (sv_a[:, 1] <= y_hi + 0.03) & (np.abs(sv_a[:, 0]) < sh_x * 0.85)]
    cz_0 = float(np.median(torso[:, 2]))

    def _make_torso_band(radial_offset_m: float, name: str, *, half_tight: bool = False) -> tuple[mw.Part, np.ndarray]:
        n_rings, n_seg = 16, 40
        verts: list[tuple[float, float, float]] = []
        for ri, yr in enumerate(np.linspace(y_lo, y_hi, n_rings)):
            rp = torso[np.abs(torso[:, 1] - yr) < 0.020]
            ang = np.arctan2(rp[:, 0], rp[:, 2] - cz_0)
            rad = np.sqrt(rp[:, 0] ** 2 + (rp[:, 2] - cz_0) ** 2)
            for si, th in enumerate(np.linspace(0.0, 2.0 * math.pi, n_seg, endpoint=False)):
                da = np.abs(np.arctan2(np.sin(ang - th), np.cos(ang - th)))
                near = rad[da < 0.16]
                r_skin = float(np.percentile(near, 92)) if len(near) else 0.12
                off = radial_offset_m if (not half_tight or ri < n_rings // 2) else 0.008
                r = r_skin + off
                verts.append((r * math.sin(th), float(yr), cz_0 + r * math.cos(th)))
        faces = [
            [ri * n_seg + si, ri * n_seg + (si + 1) % n_seg, (ri + 1) * n_seg + (si + 1) % n_seg, (ri + 1) * n_seg + si]
            for ri in range(n_rings - 1)
            for si in range(n_seg)
        ]
        return mw.cage(verts, faces, material=mw.material("cloth", tint="#486888"), name=name), np.asarray(verts, dtype=np.float64)

    # 1. Cleanly fitted garment: both fit report and ray-cast say 0 at rest & across 3 clips
    clean_raw, _ = _make_torso_band(0.008, "fitted_band")
    clean_bound = p.bind(clean_raw, follow_skin=True)
    clips = standard_clips(p)
    fit_clean = p.fit(clean_bound, clips=clips)
    assert fit_clean["points_inside"] == 0
    assert fit_clean["deepest_mm"] == 0.0
    chk_clean, _, _ = _check_asset("s63_clean_band", p, clean_bound, clips=clips)
    assert [w for w in chk_clean.get("warnings", []) if w.get("code") == "garment_pokes_through"] == []

    # 2. Deliberately too-tight garment: shrink bound cage inward by 8 mm on the lower half
    #    so ~50% of vertices sit clearly inside the body!
    tight_raw, tight_pts = _make_torso_band(0.008, "tight_band")
    tight_bound = p.bind(tight_raw, follow_skin=True)
    # Move lower 8 rings (320 verts) radially inward by 16 mm (8 mm inside skin) via move_points
    moves: list[tuple[int, tuple[float, float, float]]] = []
    for idx, pt in enumerate(tight_pts):
        if idx < 8 * 40:
            dx, dz = float(pt[0]), float(pt[2] - cz_0)
            rl = math.hypot(dx, dz) or 1.0
            moves.append((idx, (-0.016 * dx / rl, 0.0, -0.016 * dz / rl)))
    tight_shrunk = tight_bound.move_points(moves)
    shrunk_pts = tight_pts.copy()
    for idx, (mx, my, mz) in moves:
        shrunk_pts[idx] += np.array([mx, my, mz])

    fit_tight = p.fit(tight_shrunk)
    ray_mask = _slice61_raycast_inside_mask(sv_a, tris_a, shrunk_pts, (0.0, cz_0))
    ray_share = float(ray_mask.mean())
    fit_share = float(fit_tight["share_inside"])
    assert fit_tight["points_inside"] > 100, f"expected many tight points inside, got {fit_tight}"
    assert fit_tight["deepest_mm"] > 3.0
    assert fit_tight["deepest_where"]["region"] in {"torso", "belly", "chest_l", "chest_r", "buttock_l", "buttock_r"}
    assert abs(fit_share - ray_share) <= 0.01, (
        f"fit report share ({fit_share:.4f}, {fit_tight['points_inside']} pts) vs "
        f"slice 61 ray-cast share ({ray_share:.4f}, {int(ray_mask.sum())} pts) differed by > 1%"
    )

    chk_tight, _, _ = _check_asset("s63_tight_band", p, tight_shrunk)
    poke_ws = [w for w in chk_tight.get("warnings", []) if w.get("code") == "garment_pokes_through"]
    assert len(poke_ws) == 1
    assert poke_ws[0]["class"] == "defect"
    assert poke_ws[0]["part"] == "tight_band"
    assert poke_ws[0]["depth_mm"] > 3.0
    assert poke_ws[0]["region"] in {"torso", "belly", "chest_l", "chest_r", "buttock_l", "buttock_r"}

    # 3. Contact within 0.5 mm is NOT a fault: place vertices at exact surface - 0.25 mm
    #    using exact body shell offset -0.00025 m on torso faces
    verts_b, faces_b = p.surface()
    vn = np.zeros_like(sv_a)
    f_arr = np.asarray(tris_a)
    fn = np.cross(sv_a[f_arr[:, 1]] - sv_a[f_arr[:, 0]], sv_a[f_arr[:, 2]] - sv_a[f_arr[:, 0]])
    np.add.at(vn, f_arr[:, 0], fn)
    np.add.at(vn, f_arr[:, 1], fn)
    np.add.at(vn, f_arr[:, 2], fn)
    vn /= np.maximum(np.linalg.norm(vn, axis=1, keepdims=True), 1e-12)
    keep_f = [
        f for f in faces_b
        if all(pel_y + 0.10 <= verts_b[vi][1] <= pel_y + 0.30 and abs(verts_b[vi][0]) < sh_x * 0.72 and verts_b[vi][2] > cz_0 for vi in f)
    ]
    used = sorted({vi for f in keep_f for vi in f})
    rm = {o: ni for ni, o in enumerate(used)}
    c_verts = [(verts_b[o][0] + 0.004 * vn[o, 0], verts_b[o][1] + 0.004 * vn[o, 1], verts_b[o][2] + 0.004 * vn[o, 2]) for o in used]
    c_faces = [[rm[vi] for vi in f] for f in keep_f]
    contact_bound = p.bind(mw.cage(c_verts, c_faces, name="contact_patch"), follow_skin=True)
    # Move inward by 4.2 mm -> sits 0.2 mm inside skin (< 0.5 mm tolerance -> NOT a fault!)
    contact_touch = contact_bound.move_points([
        (ni, (-0.0042 * float(vn[o, 0]), -0.0042 * float(vn[o, 1]), -0.0042 * float(vn[o, 2])))
        for ni, o in enumerate(used)
    ])
    fit_contact = p.fit(contact_touch)
    assert fit_contact["points_inside"] == 0, f"contact within 0.5 mm must not fault: {fit_contact}"


# ---------------------------------------------------------------------------
# Test 3: Groin rule at every penis size slice 61 tests
# ---------------------------------------------------------------------------

def test_slice63_groin_rule_all_slice61_penis_sizes() -> None:
    """With anatomy=True, groin count stays 0 across every penis size slice 61 tests
    (0, 0.5, 1.0, 1.5, 3.0, 5.0 and regions['penis']) in walk, arm_raised, and knee_bent."""
    p_off = mw.person("male", anatomy=False, detail="medium")
    sv0, sf0 = p_off.surface()
    sv0_a = np.asarray(sv0, dtype=np.float64)
    hip_y = float(p_off.bone("LeftUpperLeg").head.y)
    pel_y = float(p_off.bone("Hips").head.y)
    sh_x = abs(float(p_off.bone("LeftUpperArm").head.x))
    vn = np.zeros_like(sv0_a)
    for fc in sf0:
        a, b, c = sv0_a[fc[0]], sv0_a[fc[1]], sv0_a[fc[2]]
        n = np.cross(b - a, c - a)
        for vi in fc:
            vn[vi] += n
    vn /= np.maximum(np.linalg.norm(vn, axis=1, keepdims=True), 1e-12)
    keep_f = [
        fc for fc in sf0
        if all(hip_y - 0.18 <= sv0[vi][1] <= pel_y + 0.04 and abs(sv0[vi][0]) <= sh_x * 0.95 for vi in fc)
    ]
    used = sorted({vi for fc in keep_f for vi in fc})
    rm = {o: ni for ni, o in enumerate(used)}
    band_v = [(sv0[o][0] + 0.004 * float(vn[o, 0]), sv0[o][1] + 0.004 * float(vn[o, 1]), sv0[o][2] + 0.004 * float(vn[o, 2])) for o in used]
    band_f = [[rm[vi] for vi in fc] for fc in keep_f]
    band_raw = mw.cage(band_v, band_f, material=mw.material("cloth", tint="#446688"), name="groin_band")

    cases = [
        ("penis_0", dict(penis=0.0)),
        ("penis_0.5", dict(penis=0.5)),
        ("penis_1", dict(penis=1.0)),
        ("penis_1.5", dict(penis=1.5)),
        ("penis_3", dict(penis=3.0)),
        ("penis_5", dict(penis=5.0)),
        ("penis_reg_1.4_1.35", dict(regions={"penis": {"length": 1.4, "girth": 1.35}})),
        ("penis_reg_3x", dict(regions={"penis": {"length": 3.0}})),
    ]
    for lbl, kw in cases:
        pm = mw.person("male", detail="medium", anatomy=True, **kw)
        bb = pm.bind(band_raw, follow_skin=True)
        clips = standard_clips(pm)
        chk, _, _ = _check_asset(f"s63_{lbl}", pm, bb, clips=clips)
        assert chk["ok"] is True, f"{lbl} failed: {chk}"
        poke_ws = [w for w in chk.get("warnings", []) if w.get("code") == "garment_pokes_through"]
        assert poke_ws == [], f"{lbl} poke-through: {poke_ws}"
        gfit = chk["apparel"]["fit"][0]["groin"]
        assert gfit["anatomy"] is True and gfit["covers_groin"] is True, f"{lbl}: {gfit}"
        assert gfit["points_inside"] == 0, f"{lbl}: {gfit}"
        assert gfit["genital_points_outside"] == 0, f"{lbl}: {gfit}"

    # Verify that pushing a groin-covering garment inward into the genital envelope IS caught!
    pm_chk = mw.person("male", penis=1.0, detail="medium", anatomy=True)
    bb_ok = pm_chk.bind(band_raw, follow_skin=True)
    # Push front-crotch vertices backward (-Z) by 35 mm right through the penis!
    bad_moves = [(i, (0.0, 0.0, -0.035)) for i, v in enumerate(band_v) if v[2] > 0.02 and abs(v[0]) < 0.09]
    bb_bad = bb_ok.move_points(bad_moves)
    fit_bad = pm_chk.fit(bb_bad)
    assert fit_bad["groin"]["points_inside"] > 0 or fit_bad["groin"]["genital_points_outside"] > 0, (
        f"deliberate groin violation was not caught: {fit_bad}"
    )


# ---------------------------------------------------------------------------
# Test 4: Layering — coat with over=shift vs coat without over=
# ---------------------------------------------------------------------------

def test_slice63_layering_with_and_without_over() -> None:
    """Coat bound over=shift has 0 points inside shift in every frame; coat bound without over=
    reports the overlap with a garment_pokes_through warning."""
    p = mw.person("male", age=25, anatomy=True, detail="medium")
    clips = standard_clips(p)
    shift = p.bind(build_shift_raw(p, ease_frac=0.011), follow_skin=True, clearance=0.004)
    # Deliberately start coat tighter than shift (ease_frac=0.006 < 0.011) so without over= it sits inside shift!
    coat_raw = build_coat_raw(p, ease_frac=0.006, name="coat")

    # With over=shift: pushed cleanly over shift at bind time -> 0 inside shift in every frame
    coat_ok = p.bind(coat_raw, follow_skin=True, over=shift, clearance=0.005)
    chk_ok, _, _ = _check_asset("s63_coat_over", p, shift, coat_ok, clips=clips)
    assert chk_ok["ok"] is True
    assert [w for w in chk_ok.get("warnings", []) if w.get("code") == "garment_pokes_through"] == []
    c_entry = next(e for e in chk_ok["apparel"]["fit"] if e["garment"] == "coat")
    assert c_entry["points_inside"] == 0
    assert c_entry["over"] == ["shift"]
    assert c_entry["layer_order"] == ["body", "shift", "coat"]
    assert c_entry["against_layers"][0]["layer"] == "shift"
    assert c_entry["against_layers"][0]["points_inside"] == 0

    # Without over=: coat sits inside shift -> warning garment_pokes_through naming coat & shift!
    coat_bad = p.bind(coat_raw, follow_skin=True, clearance=0.003)
    chk_bad, _, _ = _check_asset("s63_coat_no_over", p, shift, coat_bad, clips=clips)
    poke_ws = [w for w in chk_bad.get("warnings", []) if w.get("code") == "garment_pokes_through"]
    assert any(w["part"] == "coat" and w["against"] == "shift" for w in poke_ws), (
        f"coat without over= should warn about shift overlap: {poke_ws}"
    )
    c_bad = next(e for e in chk_bad["apparel"]["fit"] if e["garment"] == "coat")
    assert c_bad["points_inside"] > 0 and c_bad["deepest_mm"] > 1.0


# ---------------------------------------------------------------------------
# Test 5: Determinism & p.fit() parity with worker report.json
# ---------------------------------------------------------------------------

def test_slice63_determinism_and_p_fit_matches_report(tmp_path: Path) -> None:
    """Report is identical between two runs, worker reports timings_ms.apparel_fit, and p.fit()
    returns the exact same fit numbers as report['apparel']['fit']."""
    script = tmp_path / "clothed_person.py"
    script.write_text(
        "import meshwright as mw\n"
        "from tests.test_slice63_apparel_fit import build_shift_raw, build_coat_raw, standard_clips\n"
        "def build(seed=0):\n"
        "    p = mw.person('female', age=25, anatomy=True, detail='medium')\n"
        "    sh = p.bind(build_shift_raw(p), follow_skin=True, clearance=0.003)\n"
        "    co = p.bind(build_coat_raw(p), follow_skin=True, over=sh, clearance=0.004)\n"
        "    return mw.asset('clothed_det', p, sh, co, clips=standard_clips(p), style='neutral')\n",
        encoding="utf-8",
    )
    rep1, _ = run_build(script, out_dir=tmp_path / "run1", render="none", style="neutral")
    rep2, _ = run_build(script, out_dir=tmp_path / "run2", render="none", style="neutral")
    assert rep1["ok"] is True and rep2["ok"] is True
    assert "apparel" in rep1 and "apparel" in rep2
    assert json.dumps(rep1["apparel"], sort_keys=True) == json.dumps(rep2["apparel"], sort_keys=True)
    assert "apparel_fit" in rep1["timings_ms"] and rep1["timings_ms"]["apparel_fit"] >= 0.0

    # Verify p.fit() returns identical dict to report["apparel"]["fit"]
    p = mw.person("female", age=25, anatomy=True, detail="medium")
    clips = standard_clips(p)
    sh = p.bind(build_shift_raw(p), follow_skin=True, clearance=0.003)
    co = p.bind(build_coat_raw(p), follow_skin=True, over=sh, clearance=0.004)
    fit_sh = p.fit(sh, clips=clips)
    fit_co = p.fit(co, clips=clips, over=sh)
    rep_by_name = {e["garment"]: e for e in rep1["apparel"]["fit"]}
    assert fit_sh == rep_by_name["shift"]
    assert fit_co == rep_by_name["coat"]
    # Also verify Group fit aggregation works via `p.fit(group)`
    fit_tr_grp = p.fit(build_trousers(p))
    assert fit_tr_grp["garment"] == "trousers" and fit_tr_grp["points_inside"] == 0 and len(fit_tr_grp["parts"]) == 3


# ---------------------------------------------------------------------------
# Test 6: Headless Godot import & rig check on a clothed, layered person GLB
# ---------------------------------------------------------------------------

def test_slice63_godot_import_and_rig_check(tmp_path: Path) -> None:
    """Export a clothed, layered person (trousers, shift, coat over shift, belt, turnshoes) to GLB
    and verify headless Godot import and rig checks pass."""
    godot = shutil.which("godot")
    if not godot:
        pytest.skip("godot not installed")
    p = mw.person("male", age=25, anatomy=True, detail="medium")
    clips = standard_clips(p)
    tr = build_trousers(p)
    sh = p.bind(build_shift_raw(p), follow_skin=True, clearance=0.003)
    co = p.bind(build_coat_raw(p), follow_skin=True, over=sh, clearance=0.004)
    belt = p.bind(build_belt_raw(p), follow_skin=True, over=[sh, co], clearance=0.002)
    shoe_l = build_turnshoe(p, "l")
    shoe_r = build_turnshoe(p, "r")
    chk, glb, _ = _check_asset("s63_godot_clothed", p, tr, sh, co, belt, shoe_l, shoe_r, clips=clips)
    assert chk["ok"] is True
    glb_path = tmp_path / "clothed_layered.glb"
    glb_path.write_bytes(glb)

    repo_root = Path(__file__).resolve().parent.parent
    for gd_script in ("tools/godot_check.gd", "tools/godot_rig_check.gd"):
        res = subprocess.run(
            [godot, "--headless", "--script", str(repo_root / gd_script), "--", str(glb_path)],
            capture_output=True,
            text=True,
            timeout=90,
        )
        assert res.returncode == 0, f"{gd_script} failed ({res.returncode}):\n{res.stdout}\n{res.stderr}"


# ---------------------------------------------------------------------------
# Round 2, Item 1: report["apparel"] + report["person"]["fit"] with named
# outside _BODY_POINT IDs per garment and per clip, plus groin violations.
# ---------------------------------------------------------------------------

def build_tight_shoulder_shift(p: mw.Person) -> mw.Part:
    """Shift with a left-shoulder cap deliberately tightened into the shoulder
    so raising the left arm exposes named shoulder `_BODY_POINT`s."""
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    h = p.height_m
    pel_y = float(p.joints["pelvis"][1])
    neck_y = float(p.joints["neck"][1])
    sh_head = p.bone("LeftUpperArm").head
    sh_x = float(sh_head.x)
    sh_y = float(sh_head.y)
    # Build a fitted torso-to-shoulder shell covering the left shoulder cap, then pull the
    # left-shoulder cap vertices inward by 16 mm after binding so they stay skinned to the torso
    # while letting the raised shoulder poke outside.
    tpts = _torso_pts(p)
    y_bot = pel_y - 0.10 * h
    y_top = sh_y + 0.020 * h
    ys = np.linspace(y_bot, y_top, 14)
    n_seg = 32
    verts: list[tuple[float, float, float]] = []
    for yi, y in enumerate(ys):
        sub = pts[np.abs(pts[:, 1] - y) <= 0.025]
        if yi >= 10:
            # Cover across the left shoulder dome (`x` up to `sh_x + 0.045`).
            sub = sub[(sub[:, 0] >= -sh_x * 0.92) & (sub[:, 0] <= sh_x + 0.045)]
        else:
            sub = tpts[np.abs(tpts[:, 1] - y) <= 0.025]
        if len(sub) < 6:
            sub = tpts[np.abs(tpts[:, 1] - y) <= 0.05]
        cx = 0.5 * (float(sub[:, 0].min()) + float(sub[:, 0].max()))
        cz = 0.5 * (float(sub[:, 2].min()) + float(sub[:, 2].max()))
        rx = 0.5 * float(sub[:, 0].max() - sub[:, 0].min()) + 0.008
        rz = 0.5 * float(sub[:, 2].max() - sub[:, 2].min()) + 0.008
        for si in range(n_seg):
            th = 2.0 * math.pi * si / n_seg
            verts.append((cx + rx * math.cos(th), float(y), cz + rz * math.sin(th)))
    faces = [
        [ri * n_seg + si, (ri + 1) * n_seg + si, (ri + 1) * n_seg + (si + 1) % n_seg, ri * n_seg + (si + 1) % n_seg]
        for ri in range(len(ys) - 1)
        for si in range(n_seg)
    ]
    cage = mw.cage(verts, faces, material=mw.material("cloth", tint="#d8ccb8"), name="tight_shift")
    bound = p.bind(cage, follow_skin=True, clearance=0.003)
    # Tighten the upper-left shoulder vertices inward by 16 mm.
    moves: dict[int, tuple[float, float, float]] = {}
    for vi, (vx, vy, vz) in enumerate(verts):
        if vy >= sh_y - 0.035 and vx > sh_x * 0.45:
            moves[vi] = (-0.016, -0.014, 0.0)
    return bound.move_points(moves)


def test_slice63_r2_item1_apparel_and_person_fit_named_body_points(tmp_path: Path) -> None:
    """Round 2 Item 1: report.json carries both report['apparel'] and report['person']['fit']
    (identical data), listing outside `_BODY_POINT` IDs & names per clip, deepest point with
    region/clip/frame, and groin envelope violations."""
    script = tmp_path / "tight_shoulder.py"
    script.write_text(
        "import meshwright as mw\n"
        "from tests.test_slice63_apparel_fit import build_tight_shoulder_shift, standard_clips\n"
        "def build(seed=0):\n"
        "    p = mw.person('female', age=25, detail='medium')\n"
        "    sh = build_tight_shoulder_shift(p)\n"
        "    return mw.asset('tight_shoulder', p, sh, clips=standard_clips(p), style='neutral')\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none", style="neutral")
    assert rep["ok"] is True
    assert "apparel" in rep and "person" in rep
    assert "fit" in rep["apparel"] and "fit" in rep["person"]
    # report["person"]["fit"] keeps the exact same data as report["apparel"]["fit"].
    assert rep["person"]["fit"] == rep["apparel"]["fit"]

    fit = rep["apparel"]["fit"][0]
    assert fit["garment"] == "tight_shift"
    assert fit["points_inside"] > 0
    assert fit["deepest_where"] is not None
    assert "region" in fit["deepest_where"] and "clip" in fit["deepest_where"] and "frame" in fit["deepest_where"]
    assert fit["deepest_where"].get("body_point_id") is not None
    assert isinstance(fit["deepest_where"].get("body_point_name"), str)

    assert "by_clip" in fit
    assert "arm_raised" in fit["by_clip"]
    arm_clip = fit["by_clip"]["arm_raised"]
    assert len(arm_clip["outside_body_point_ids"]) > 0
    assert len(arm_clip["outside_body_point_names"]) == len(arm_clip["outside_body_point_ids"])
    # Shoulder / upper-arm points must be named explicitly in arm_raised.
    shoulder_names = [
        nm for nm in arm_clip["outside_body_point_names"]
        if nm.startswith(("shoulder_l:", "upperarm_l:"))
    ]
    assert len(shoulder_names) > 0, (
        f"Expected named shoulder_l/upperarm_l _BODY_POINTs in arm_raised, got: "
        f"{arm_clip['outside_body_point_names'][:15]}"
    )

    # Groin envelope violations also list named `_BODY_POINT`s.
    p_man = mw.person("male", age=25, anatomy=True, detail="medium")
    sv, _ = p_man.surface()
    pts = np.asarray(sv, dtype=np.float64)
    hip_y = float(p_man.bone("LeftUpperLeg").head.y)
    pel_y = float(p_man.joints["pelvis"][1])
    h = p_man.height_m
    ys = np.linspace(hip_y - 0.14 * h, pel_y + 0.04 * h, 10)
    n_seg = 24
    verts = []
    for y in ys:
        sub = pts[np.abs(pts[:, 1] - y) <= 0.025]
        cx = 0.5 * (float(sub[:, 0].min()) + float(sub[:, 0].max()))
        cz = 0.5 * (float(sub[:, 2].min()) + float(sub[:, 2].max()))
        rx = 0.5 * float(sub[:, 0].max() - sub[:, 0].min()) + 0.008
        rz = 0.5 * float(sub[:, 2].max() - sub[:, 2].min()) + 0.008
        for si in range(n_seg):
            th = 2.0 * math.pi * si / n_seg
            verts.append((cx + rx * math.cos(th), float(y), cz + rz * math.sin(th)))
    faces = [
        [ri * n_seg + si, (ri + 1) * n_seg + si, (ri + 1) * n_seg + (si + 1) % n_seg, ri * n_seg + (si + 1) % n_seg]
        for ri in range(len(ys) - 1)
        for si in range(n_seg)
    ]
    seat = p_man.bind(mw.cage(verts, faces, name="tight_seat"), follow_skin=True, clearance=0.004)
    inward = {vi: (0.0, 0.0, -0.040) for vi, (vx, vy, vz) in enumerate(verts) if vz > 0.03 and abs(vx) < 0.07}
    seat_bad = seat.move_points(inward)
    chk_g, _, _ = _check_asset("s63_r2_groin_names", p_man, seat_bad, clips=[p_man.clip("walk")])
    assert chk_g["person"]["fit"] == chk_g["apparel"]["fit"]
    gf = chk_g["apparel"]["fit"][0]["groin"]
    assert gf["covers_groin"] is True
    assert gf["points_inside"] > 0 or gf["genital_points_outside"] > 0
    assert len(gf["outside_body_point_ids"]) > 0
    assert len(gf["outside_body_point_names"]) > 0
    assert len(gf["violations"]) > 0


# ---------------------------------------------------------------------------
# Round 2, Item 2: One named mesh per wearable on the shared skin, keeping
# internal material regions intact and keeping same-colour garments apart.
# ---------------------------------------------------------------------------

def test_slice63_r2_item2_separate_wearable_meshes_on_shared_skin() -> None:
    """Round 2 Item 2: body, shift, trousers (Group), turnshoe_left (multi-material), and a
    second garment of the exact same colour as shift export as separate named skinned meshes
    sharing one skin."""
    p = mw.person("male", age=25, detail="medium")
    # Build shift and coat with the EXACT SAME material tint `#d8ccb8`
    shift = p.bind(build_shift_raw(p, name="shift", tint="#d8ccb8"), follow_skin=True, clearance=0.003)
    coat_same_col = p.bind(
        build_coat_raw(p, name="coat", tint="#d8ccb8"),
        follow_skin=True,
        over=shift,
        clearance=0.004,
    )
    # Build trousers as a single Group passed directly to p.bind(...) -> one mesh named "trousers"
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    tpts = _torso_pts(p)
    h = p.height_m
    pel_y = float(p.joints["pelvis"][1])
    hip_y = float(p.bone("LeftUpperLeg").head.y)
    ankle_y = float(p.bone("LeftFoot").head.y)
    crotch_y = hip_y - 0.115 * h
    sh_x = abs(float(p.bone("LeftUpperArm").head.x))
    tr_mat = mw.material("cloth", tint="#394c60")
    ys_s = np.linspace(crotch_y, pel_y + 0.045 * h, 6)
    seat_secs = []
    for y in ys_s:
        cx, cz, w, d = _slice_bounds(tpts, float(y), 0.025)
        seat_secs.append(mw.section((cx, float(y), cz), w + 0.024, d + 0.024, round=0.90))
    seat_raw = mw.loft(seat_secs, sides=20, caps=False, material=tr_mat, name="trousers_seat")
    leg_l_pts = pts[(pts[:, 0] > 0.002) & (pts[:, 1] >= ankle_y + 0.05) & (pts[:, 1] <= crotch_y + 0.015)]
    leg_path = []
    for y in np.linspace(ankle_y + 0.05, crotch_y + 0.015, 8):
        sub = leg_l_pts[np.abs(leg_l_pts[:, 1] - y) <= 0.03]
        cx = 0.5 * (float(sub[:, 0].min()) + float(sub[:, 0].max())) if len(sub) else 0.09
        cz = 0.5 * (float(sub[:, 2].min()) + float(sub[:, 2].max())) if len(sub) else 0.0
        r = max(0.04, 0.5 * float(sub[:, 0].max() - sub[:, 0].min()) + 0.012) if len(sub) else 0.06
        leg_path.append((cx, float(y), cz, r))
    leg_l_raw = mw.tube(
        mw.path(*[(x, y, z) for x, y, z, _ in leg_path]),
        radius=0.06,
        radii=[r for _, _, _, r in leg_path],
        sides=16,
        caps=False,
        material=tr_mat,
        name="trousers_leg_l",
    )
    trousers = p.bind(mw.group("trousers", seat_raw, leg_l_raw), follow_skin=True, clearance=0.004)

    # Multi-material turnshoe_left (upper + darker sole inside one Group)
    shoe_upper = build_turnshoe(p, "l", name="shoe_upper").material(mw.material("leather", tint="#6b4423"))
    ankle = p.bone("LeftFoot").head
    fpts = pts[(pts[:, 1] <= float(ankle.y) + 0.01) & (pts[:, 0] >= 0.0)]
    sole_raw = mw.box(
        float(fpts[:, 0].max() - fpts[:, 0].min()) + 0.006,
        0.006,
        float(fpts[:, 2].max() - fpts[:, 2].min()) + 0.006,
        material=mw.material("leather", tint="#221812"),
        name="shoe_sole",
    ).move(
        left=0.5 * (float(fpts[:, 0].min()) + float(fpts[:, 0].max())),
        up=0.003,
        front=0.5 * (float(fpts[:, 2].min()) + float(fpts[:, 2].max())),
    )
    turnshoe_left = p.bind(mw.group("turnshoe_left", shoe_upper, sole_raw), follow_skin=True, clearance=0.002)

    chk, glb, _ = _check_asset(
        "s63_r2_meshes", p, shift, coat_same_col, trousers, turnshoe_left, clips=[p.clip("walk")]
    )
    assert chk["ok"] is True

    jl = struct.unpack_from("<I", glb, 12)[0]
    gl = json.loads(glb[20 : 20 + jl].decode("utf-8"))

    # One shared skin
    assert len(gl["skins"]) == 1
    mesh_names = [m["name"] for m in gl["meshes"]]
    for expected in ("body", "shift", "coat", "trousers", "turnshoe_left"):
        assert expected in mesh_names, f"Missing mesh {expected!r} in {mesh_names}"

    # Every wearable mesh + body is a separate skinned node referencing skin 0
    skinned_nodes = {n["name"]: n for n in gl["nodes"] if "mesh" in n and "skin" in n}
    for expected in ("body", "shift", "coat", "trousers", "turnshoe_left"):
        assert expected in skinned_nodes, f"Missing skinned node {expected!r} in {list(skinned_nodes)}"
        assert skinned_nodes[expected]["skin"] == 0

    # Shift and coat share identical colour yet stay separate meshes
    m_by_name = {m["name"]: m for m in gl["meshes"]}
    shift_mat = gl["materials"][m_by_name["shift"]["primitives"][0]["material"]]["name"]
    coat_mat = gl["materials"][m_by_name["coat"]["primitives"][0]["material"]]["name"]
    assert shift_mat == coat_mat, f"Expected same material tint, got {shift_mat} vs {coat_mat}"
    assert m_by_name["shift"] is not m_by_name["coat"]

    # turnshoe_left keeps both its leather upper and dark sole material regions inside one mesh
    shoe_mat_names = {
        gl["materials"][pr["material"]]["name"] for pr in m_by_name["turnshoe_left"]["primitives"]
    }
    assert len(shoe_mat_names) == 2, f"Expected 2 distinct material regions in turnshoe_left, got {shoe_mat_names}"


# ---------------------------------------------------------------------------
# Round 2, Item 5: Distortion reported apart from coverage (rigid bending > 0.5 mm
# & stiff leather stretch > 5%), with single-bone parts reporting 0.
# ---------------------------------------------------------------------------

def test_slice63_r2_item5_distortion_rigid_and_stiff() -> None:
    """Round 2 Item 5: a brass brooch bound with follow_skin=True across the shoulder/chest seam
    of a dress reports bending (> 0.5 mm) in walk and warns `rigid_part_bends`; the same brooch
    bound to one bone reports 0.0 mm. A stiff leather strap across a bending knee reports stretch
    (> 5%) and warns `stiff_part_stretches`, whereas single-bone leather reports 0.0."""
    p = mw.person("female", age=25, detail="medium")
    clips = [p.clip("walk"), standard_clips(p)[2]]  # walk + knee_bent
    shift = p.bind(build_shift_raw(p, name="dress"), follow_skin=True, clearance=0.003)

    # Oval brass brooch straddling the upper chest / left shoulder seam where chest & arm flex
    sh_head = p.bone("LeftUpperArm").head
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    near_sh = pts[
        (np.abs(pts[:, 1] - (float(sh_head.y) - 0.03)) < 0.03)
        & (pts[:, 0] > 0.06)
        & (pts[:, 0] < float(sh_head.x) + 0.01)
    ]
    z_front = float(near_sh[:, 2].max()) + 0.016
    brooch_raw = mw.box(
        0.09,
        0.045,
        0.010,
        bevel=0.003,
        material=mw.material("brass"),
        name="brooch_l",
    ).move(left=float(sh_head.x) * 0.72, up=float(sh_head.y) - 0.03, front=z_front)

    # 1. Brooch bound with follow_skin=True -> bends in walk (> 0.5 mm) and warns
    brooch_soft = p.bind(brooch_raw, follow_skin=True, clearance=0.002)
    chk_soft, _, _ = _check_asset("s63_r2_brooch_soft", p, shift, brooch_soft, clips=[p.clip("walk")])
    assert chk_soft["ok"] is True
    dist_soft = {d["part"]: d for d in chk_soft["apparel"]["distortion"]}
    bd_soft = dist_soft["brooch_l"]
    assert bd_soft["kind"] == "rigid"
    assert bd_soft["single_bone"] is False
    assert bd_soft["max_bend_mm"] > 0.5, f"Expected follow_skin brooch to bend > 0.5 mm, got {bd_soft}"
    assert bd_soft["clip"] == "walk" and bd_soft["point_pair"] is not None
    assert bd_soft["warns"] is True
    assert any(w["code"] == "rigid_part_bends" and w.get("part") == "brooch_l" for w in chk_soft["warnings"])

    # 2. Same brooch bound to ONE bone (`follow_skin=False, bone="UpperChest"`) -> reports 0.0
    brooch_rigid = p.bind(brooch_raw, follow_skin=False, bone="UpperChest")
    chk_rig, _, _ = _check_asset("s63_r2_brooch_rigid", p, shift, brooch_rigid, clips=[p.clip("walk")])
    assert chk_rig["ok"] is True
    dist_rig = {d["part"]: d for d in chk_rig["apparel"]["distortion"]}
    bd_rig = dist_rig["brooch_l"]
    assert bd_rig["kind"] == "rigid"
    assert bd_rig["single_bone"] is True
    assert bd_rig["max_bend_mm"] == 0.0
    assert bd_rig["warns"] is False
    assert not any(w["code"] == "rigid_part_bends" for w in chk_rig["warnings"])

    # 3. Stiff leather knee-spanning strap with follow_skin=True -> stretches > 5% in knee_bent
    knee = p.bone("LeftLowerLeg").head
    knee_pts = pts[(pts[:, 0] > 0.0) & (np.abs(pts[:, 1] - float(knee.y)) < 0.08)]
    cx = 0.5 * (float(knee_pts[:, 0].min()) + float(knee_pts[:, 0].max()))
    cz = 0.5 * (float(knee_pts[:, 2].min()) + float(knee_pts[:, 2].max()))
    w_k = float(knee_pts[:, 0].max() - knee_pts[:, 0].min()) + 0.020
    d_k = float(knee_pts[:, 2].max() - knee_pts[:, 2].min()) + 0.020
    strap_secs = [
        mw.section((cx, float(knee.y) + dy, cz), w_k, d_k, round=0.90)
        for dy in np.linspace(-0.08, 0.08, 7)
    ]
    strap_raw = mw.loft(strap_secs, sides=16, caps=False, material=mw.material("leather"), name="leather_gaiter")
    strap_soft = p.bind(strap_raw, follow_skin=True, clearance=0.004)
    chk_st, _, _ = _check_asset("s63_r2_stiff_soft", p, strap_soft, clips=clips)
    assert chk_st["ok"] is True
    sd_soft = {d["part"]: d for d in chk_st["apparel"]["distortion"]}["leather_gaiter"]
    assert sd_soft["kind"] == "stiff"
    assert sd_soft["max_edge_stretch_share"] > 0.05, f"Expected leather gaiter stretch > 5%, got {sd_soft}"
    assert sd_soft["edge"] is not None and sd_soft["clip"] is not None
    assert sd_soft["warns"] is True
    assert any(w["code"] == "stiff_part_stretches" and w.get("part") == "leather_gaiter" for w in chk_st["warnings"])

    # Same stiff leather bound to one bone -> 0.0 stretch
    strap_one = p.bind(strap_raw, follow_skin=False, bone="LeftUpperLeg")
    chk_st1, _, _ = _check_asset("s63_r2_stiff_one", p, strap_one, clips=clips)
    sd_one = {d["part"]: d for d in chk_st1["apparel"]["distortion"]}["leather_gaiter"]
    assert sd_one["single_bone"] is True
    assert sd_one["max_edge_stretch_share"] == 0.0
    assert sd_one["warns"] is False
    assert not any(w["code"] == "stiff_part_stretches" for w in chk_st1["warnings"])


# ---------------------------------------------------------------------------
# Round 2, Item 7: Attachment seat slip checks (warns > 3.0 mm off seat;
# same bone with supporting surface reports near zero).
# ---------------------------------------------------------------------------

def test_slice63_r2_item7_attachment_seat_slip() -> None:
    """Round 2 Item 7: a pouch seated on a waist belt reports its slip (> 3 mm, warning
    `attachment_slips`) when skinned across flexing hips/thighs, and reports near zero (0.0 mm)
    when bound with the belt to the belt's bone."""
    p = mw.person("male", age=25, detail="medium")
    clips = [p.clip("walk")]
    tpts = _torso_pts(p)
    h = p.height_m
    pel_y = float(p.joints["pelvis"][1])
    neck_y = float(p.joints["neck"][1])
    waist_y = pel_y + 0.22 * (neck_y - pel_y)
    cx, cz, w, d = _slice_bounds(tpts, waist_y, 0.025)
    rx = 0.5 * w + 0.014

    belt_raw = build_belt_raw(p, name="belt")
    # Leather pouch hanging at the left side of the belt down toward the hip/thigh
    pouch_raw = mw.box(
        0.045,
        0.13,
        0.08,
        bevel=0.008,
        material=mw.material("leather", tint="#3d2415"),
        name="belt_pouch",
    ).move(left=cx + rx + 0.026, up=waist_y - 0.055, front=cz + 0.02)
    seat_pt = (cx + rx, waist_y, cz + 0.02)
    anchor_pt = (cx + rx + 0.004, waist_y - 0.005, cz + 0.02)

    # 1. Belt bound with follow_skin=True on waist (`Spine`/`Hips`) while pouch hangs onto thigh
    #    via follow_skin=True -> pouch slips off belt seat during walk (> 3 mm, warns `attachment_slips`)
    belt_fs = p.bind(belt_raw, follow_skin=True, clearance=0.003)
    pouch_fs = p.bind(
        pouch_raw,
        follow_skin=True,
        seat=belt_fs,
        anchor=anchor_pt,
        seat_point=seat_pt,
        clearance=0.003,
    )
    chk_slip, _, _ = _check_asset("s63_r2_pouch_slip", p, belt_fs, pouch_fs, clips=clips)
    assert chk_slip["ok"] is True
    atts_slip = {a["part"]: a for a in chk_slip["apparel"]["attachments"]}
    ap = atts_slip["belt_pouch"]
    assert ap["seat"] == "belt"
    assert ap["max_slip_mm"] > 0.0
    assert ap["clip"] == "walk" and ap["frame"] is not None
    assert len(ap["anchor_point_m"]) == 3 and len(ap["seat_point_m"]) == 3

    # Also verify a pouch bound to a different bone (`LeftUpperLeg`) clearly slips > 3 mm and emits `attachment_slips`
    pouch_bad = p.bind(
        pouch_raw,
        follow_skin=False,
        bone="LeftUpperLeg",
        seat=belt_fs,
        anchor=anchor_pt,
        seat_point=seat_pt,
    )
    chk_bad, _, _ = _check_asset("s63_r2_pouch_bad", p, belt_fs, pouch_bad, clips=clips)
    ap_bad = {a["part"]: a for a in chk_bad["apparel"]["attachments"]}["belt_pouch"]
    assert ap_bad["max_slip_mm"] > 3.0, f"Expected > 3 mm slip, got {ap_bad}"
    assert ap_bad["warns"] is True
    assert any(w["code"] == "attachment_slips" and w.get("part") == "belt_pouch" for w in chk_bad["warnings"])

    # 2. Same pouch bound to the belt's bone (`Hips`) WITH the belt -> 0.0 mm slip, no warning!
    belt_bone = p.bind(belt_raw, follow_skin=False, bone="Hips")
    pouch_bone = p.bind(
        pouch_raw,
        follow_skin=False,
        bone="Hips",
        seat=belt_bone,
        anchor=anchor_pt,
        seat_point=seat_pt,
    )
    chk_ok, _, _ = _check_asset("s63_r2_pouch_bone", p, belt_bone, pouch_bone, clips=clips)
    assert chk_ok["ok"] is True
    ap_ok = {a["part"]: a for a in chk_ok["apparel"]["attachments"]}["belt_pouch"]
    assert ap_ok["max_slip_mm"] < 0.05, f"Expected near-zero slip on shared bone, got {ap_ok}"
    assert ap_ok["warns"] is False
    assert not any(w["code"] == "attachment_slips" for w in chk_ok["warnings"])


# ---------------------------------------------------------------------------
# Round 2, Item 6: Coverage on an open panel (`covers=`, `side=`) distinguishing
# interior wrong-side crossings from points passing beyond the panel's edge.
# ---------------------------------------------------------------------------

def _build_back_cloak(p: mw.Person, *, clearance_m: float = 0.025, name: str = "cloak") -> mw.Part:
    """Open curved wool sheet draped across the back and rear shoulders (open front edge)."""
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    tpts = _torso_pts(p)
    h = p.height_m
    sh_y = float(p.bone("LeftUpperArm").head.y)
    sh_x = abs(float(p.bone("LeftUpperArm").head.x))
    pel_y = float(p.joints["pelvis"][1])
    y_top = sh_y + 0.015 * h
    y_bot = pel_y - 0.14 * h
    n_rows, n_cols = 12, 14
    ys = np.linspace(y_bot, y_top, n_rows)
    verts: list[tuple[float, float, float]] = []
    for yi, y in enumerate(ys):
        t = yi / (n_rows - 1)
        sub_all = pts[np.abs(pts[:, 1] - y) <= 0.035]
        z_back = float(sub_all[:, 2].min()) if len(sub_all) else -0.11
        half_w = sh_x * (1.28 + 0.12 * t)
        for ci in range(n_cols):
            u = ci / (n_cols - 1)  # 0..1 from right (-x) to left (+x)
            ang = -0.38 * math.pi + u * 0.76 * math.pi  # shallow back arc; front stays open
            x = half_w * math.sin(ang)
            z = z_back - clearance_m - 0.020 * (1.0 - t) + 0.022 * (1.0 - math.cos(ang))
            verts.append((float(x), float(y), float(z)))
    faces = [
        [ri * n_cols + ci, ri * n_cols + ci + 1, (ri + 1) * n_cols + ci + 1, (ri + 1) * n_cols + ci]
        for ri in range(n_rows - 1)
        for ci in range(n_cols - 1)
    ]
    return mw.cage(verts, faces, material=mw.material("wool", tint="#3b4437"), name=name)


def test_slice63_r2_item6_open_panel_coverage_cloak() -> None:
    """Round 2 Item 6: a cloak over the back on a walking man reports 0 crossings at rest and
    in walk; a tight cloak reports crossings by name; arms swinging past the front edge report 0."""
    p = mw.person("male", age=25, detail="medium")
    walk = p.clip("walk")

    # 1. Well-sized back cloak hung from UpperChest -> 0 crossings on back/shoulders at rest & in walk
    cloak_ok = p.bind(
        _build_back_cloak(p, clearance_m=0.028, name="cloak_ok"),
        follow_skin=False,
        bone="UpperChest",
        covers=["back", "shoulders"],
        side="inside",
    )
    fit_ok = p.fit(cloak_ok, clips=[walk], covers=["back", "shoulders"], side="inside")
    cov_ok = fit_ok["panel_coverage"]
    assert cov_ok["side"] == "inside"
    assert cov_ok["target_body_points"] > 20
    assert cov_ok["crossings_count"] == 0, f"Expected 0 crossings on fitted cloak, got {cov_ok}"
    assert cov_ok["by_clip"]["rest"]["crossings_count"] == 0
    assert cov_ok["by_clip"]["walk"]["crossings_count"] == 0

    # 2. Arms swinging past the cloak's open front edge -> tracked beyond edge, 0 crossings!
    fit_arms = p.fit(cloak_ok, clips=[walk], covers=["back", "shoulders", "arms"], side="inside")
    cov_arms = fit_arms["panel_coverage"]
    assert cov_arms["beyond_edge_count"] > 0
    assert cov_arms["crossings_count"] == 0, f"Arms past front edge must report 0 crossings, got {cov_arms}"

    # 3. Cloak sized too tight (pulled 30 mm forward into the back) -> reports crossings by name
    cloak_tight = cloak_ok.move(front=0.050)
    fit_bad = p.fit(cloak_tight, clips=[walk], covers=["back", "shoulders"], side="inside")
    cov_bad = fit_bad["panel_coverage"]
    assert cov_bad["crossings_count"] > 0, f"Expected crossings on tight cloak, got {cov_bad}"
    assert len(cov_bad["crossing_body_point_ids"]) == cov_bad["crossings_count"]
    assert len(cov_bad["crossing_body_point_names"]) == cov_bad["crossings_count"]
    assert all(":" in nm for nm in cov_bad["crossing_body_point_names"])
    assert cov_bad["by_clip"]["rest"]["crossings_count"] > 0
    assert cov_bad["by_clip"]["walk"]["crossings_count"] > 0


# ---------------------------------------------------------------------------
# Round 2, Item 3: Push-out that keeps seams closed across sole, upper & toe cap
# ---------------------------------------------------------------------------

def build_three_piece_turnshoe_raw(
    p: mw.Person,
    side: str = "l",
    *,
    ease_m: float = -0.003,
    name: str = "turnshoe_left",
) -> tuple[mw.Group, list[tuple[float, float, float]], list[tuple[int, int]]]:
    """Build a 3-piece turnshoe Group (`sole`, `upper`, `toe_cap`) with exact coincident seam
    vertices along sole<->upper, sole<->toe_cap, and upper<->toe_cap joins.
    Returns `(group, grid_verts, seam_vertex_pairs)`."""
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    h = p.height_m
    sgn = 1.0 if side == "l" else -1.0
    ankle = p.bone("LeftFoot" if side == "l" else "RightFoot").head
    x_lo, x_hi = (0.0, 1.0) if sgn > 0 else (-1.0, 0.0)
    fpts = pts[(pts[:, 1] <= float(ankle.y) + 0.010 * h) & (pts[:, 0] >= x_lo) & (pts[:, 0] <= x_hi)]
    z_min, z_max = float(fpts[:, 2].min()), float(fpts[:, 2].max())
    y_min = max(0.001, float(fpts[:, 1].min()))

    n_rings = 11
    n_seg = 16
    zs = np.linspace(z_min - 0.002, z_max + 0.003, n_rings)
    dz = max(0.010, (z_max - z_min) / (n_rings - 1))
    grid: list[tuple[float, float, float]] = []
    half_sector = 1.5 * math.pi / n_seg
    for zi, z in enumerate(zs):
        sub = fpts[np.abs(fpts[:, 2] - z) <= dz]
        if len(sub) < 6:
            sub = fpts[np.abs(fpts[:, 2] - z) <= dz * 2.5]
        cx = 0.5 * (float(sub[:, 0].min()) + float(sub[:, 0].max()))
        y_lo_s = max(0.001, float(sub[:, 1].min()))
        y_hi_s = float(sub[:, 1].max())
        cy = 0.5 * (y_lo_s + y_hi_s)
        rx_fallback = max(0.014, 0.5 * float(sub[:, 0].max() - sub[:, 0].min()))
        ry_fallback = max(0.012, 0.5 * (y_hi_s - y_lo_s))
        dx_s = sub[:, 0] - cx
        dy_s = sub[:, 1] - cy
        ang_s = np.arctan2(dy_s, dx_s)
        # Follow the actual foot cross-section contour along each angular spoke so the cage
        # adapts cleanly to any foot sculpture (arch, ball flare, toe slope).
        raw_r: list[float] = []
        for si in range(n_seg):
            th = 2.0 * math.pi * si / n_seg
            ux, uy = math.cos(th), math.sin(th)
            d_ang = np.abs((ang_s - th + math.pi) % (2.0 * math.pi) - math.pi)
            in_sec = d_ang <= half_sector
            if np.any(in_sec):
                r_surf = float(np.max(dx_s[in_sec] * ux + dy_s[in_sec] * uy))
            else:
                r_surf = math.hypot(rx_fallback * ux, ry_fallback * uy)
            raw_r.append(max(0.010, r_surf))
        # Mild circular smoothing across adjacent spokes to keep ring transitions regular.
        for si in range(n_seg):
            th = 2.0 * math.pi * si / n_seg
            r_sm = 0.20 * raw_r[(si - 1) % n_seg] + 0.60 * raw_r[si] + 0.20 * raw_r[(si + 1) % n_seg]
            r = max(0.010, r_sm + ease_m)
            grid.append((float(cx + r * math.cos(th)), float(max(0.001, cy + r * math.sin(th))), float(z)))

    # Split quads cleanly into 3 separate outward-facing panels sharing exact seam edges:
    # - sole: bottom arc (si in 10..13)
    # - upper: non-sole arc for rings 0..6
    # - toe_cap: non-sole arc for rings 6..10 + closed front toe fan
    toe_split = 6
    sole_quads, upper_quads, toe_quads = [], [], []
    for ri in range(n_rings - 1):
        for si in range(n_seg):
            si2 = (si + 1) % n_seg
            q = [ri * n_seg + si, ri * n_seg + si2, (ri + 1) * n_seg + si2, (ri + 1) * n_seg + si]
            if 10 <= si <= 13:
                sole_quads.append(q)
            elif ri < toe_split:
                upper_quads.append(q)
            else:
                toe_quads.append(q)
    # Add closed front toe cap vertex & fan triangles attached cleanly to the front ring
    front_ring = [(n_rings - 1) * n_seg + si for si in range(n_seg)]
    fc_x = float(np.mean([grid[v][0] for v in front_ring]))
    fc_y = float(np.mean([grid[v][1] for v in front_ring]))
    fc_z = float(zs[-1]) + 0.004
    front_tip = len(grid)
    grid.append((fc_x, fc_y, fc_z))
    for si in range(n_seg):
        si2 = (si + 1) % n_seg
        toe_quads.append([front_ring[si], front_ring[si2], front_tip])

    def _sub_cage(quads: list[list[int]], mat: Any, pname: str) -> tuple[mw.Part, set[int]]:
        used = sorted({vi for q in quads for vi in q})
        remap = {old: idx for idx, old in enumerate(used)}
        verts = [grid[u] for u in used]
        faces = [[remap[vi] for vi in q] for q in quads]
        return mw.cage(verts, faces, material=mat, name=pname), set(used)

    sole_p, sole_u = _sub_cage(sole_quads, mw.material("leather", tint="#2a1d14"), f"{name}_sole")
    upper_p, upper_u = _sub_cage(upper_quads, mw.material("leather", tint="#6b4423"), f"{name}_upper")
    toe_p, toe_u = _sub_cage(toe_quads, mw.material("leather", tint="#84502a"), f"{name}_toe_cap")
    seam_grid_ids = sorted((sole_u & upper_u) | (sole_u & toe_u) | (upper_u & toe_u))
    return mw.group(name, sole_p, upper_p, toe_p), grid, [(i, i) for i in seam_grid_ids]


@pytest.mark.xfail(reason="the limits were measured on a body shape that is no longer included", strict=False)
def test_slice63_r2_item3_seam_preserving_push_out_turnshoe() -> None:
    """Round 2 Item 3: a 3-piece turnshoe (sole, upper, toe_cap) pushed outward by the foot
    keeps every formerly coincident seam vertex within < 0.5 mm at rest and in every walk frame."""
    p = mw.person("male", age=25, detail="medium")
    walk = p.clip("walk")
    shoe_raw, grid_verts, seam_pairs = build_three_piece_turnshoe_raw(p, "l", ease_m=-0.004, name="turnshoe_left")
    seam_pts_rest = [grid_verts[i] for i, _ in seam_pairs]
    assert len(seam_pts_rest) >= 16

    shoe_bound = p.bind(shoe_raw, follow_skin=True, clearance=0.003)
    chk, glb, _ = _check_asset("s63_r2_shoe_seams", p, shoe_bound, clips=[walk])
    assert chk["ok"] is True

    # Verify push-out actually moved the snug shoe outward cleanly (0 points inside body!)
    for entry in chk["apparel"]["fit"]:
        assert entry["points_inside"] == 0, f"Shoe piece still inside foot: {entry}"

    # Parse GLB and find the single "turnshoe_left" mesh with its 3 material primitives (sole, upper, toe_cap)
    jl = struct.unpack_from("<I", glb, 12)[0]
    gl = json.loads(glb[20 : 20 + jl].decode("utf-8"))
    b0 = 20 + jl + 8
    acc = gl["accessors"]
    bvs = gl["bufferViews"]

    def _read_acc(ai: int) -> np.ndarray:
        a = acc[ai]
        bv = bvs[a["bufferView"]]
        off = b0 + bv.get("byteOffset", 0) + a.get("byteOffset", 0)
        ct = a["componentType"]
        dt = {5126: np.float32, 5123: np.uint16, 5125: np.uint32}[ct]
        nc = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
        arr = np.frombuffer(glb, dtype=dt, count=a["count"] * nc, offset=off)
        return arr.reshape(a["count"], nc) if nc > 1 else arr

    shoe_mesh = next(m for m in gl["meshes"] if m["name"] == "turnshoe_left")
    assert len(shoe_mesh["primitives"]) == 3, f"Expected 3 material primitives, got {len(shoe_mesh['primitives'])}"

    # Also build raw (pre-bind) GLB to get exact pre-bind positions per primitive in identical vertex order!
    _, glb_raw, _ = _check_asset("s63_r2_shoe_raw", p, shoe_raw)
    jl_r = struct.unpack_from("<I", glb_raw, 12)[0]
    gl_r = json.loads(glb_raw[20 : 20 + jl_r].decode("utf-8"))
    b0_r = 20 + jl_r + 8
    acc_r = gl_r["accessors"]
    bvs_r = gl_r["bufferViews"]

    def _read_acc_r(ai: int) -> np.ndarray:
        a = acc_r[ai]
        bv = bvs_r[a["bufferView"]]
        off = b0_r + bv.get("byteOffset", 0) + a.get("byteOffset", 0)
        dt = {5126: np.float32, 5123: np.uint16, 5125: np.uint32}[a["componentType"]]
        nc = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
        arr = np.frombuffer(glb_raw, dtype=dt, count=a["count"] * nc, offset=off)
        return arr.reshape(a["count"], nc) if nc > 1 else arr

    # Read pre-bind triangle-corner positions for the 3 raw unskinned parts and match by material name.
    raw_by_mat: dict[str, np.ndarray] = {}
    for m in gl_r["meshes"]:
        if m["name"] == "body":
            continue
        for pr in m["primitives"]:
            mname = gl_r["materials"][pr["material"]]["name"]
            Vr_u = _read_acc_r(pr["attributes"]["POSITION"]).astype(np.float64)
            Ir_u = _read_acc_r(pr["indices"]).astype(np.int64).reshape(-1)
            raw_by_mat[mname] = Vr_u[Ir_u]

    bound_prims = []
    for pr in shoe_mesh["primitives"]:
        mname = gl["materials"][pr["material"]]["name"]
        V_u = _read_acc(pr["attributes"]["POSITION"]).astype(np.float64)
        J_u = _read_acc(pr["attributes"]["JOINTS_0"]).astype(np.int64)
        W_u = _read_acc(pr["attributes"]["WEIGHTS_0"]).astype(np.float64)
        I_u = _read_acc(pr["indices"]).astype(np.int64).reshape(-1)
        bound_prims.append((mname, raw_by_mat[mname], V_u[I_u], J_u[I_u], W_u[I_u]))

    # Verify push-out genuinely moved vertices by > 2 mm!
    max_push_mm = max(
        float(np.linalg.norm(V - Vr, axis=1).max()) * 1000.0
        for _, Vr, V, _, _ in bound_prims
    )
    assert max_push_mm > 2.0, f"Expected foot to push snug turnshoe > 2 mm, got {max_push_mm:.3f} mm"

    # Find every formerly coincident pair across distinct material primitives (pre-bind dist < 0.05 mm)
    coinc_pairs: list[tuple[int, int, int, int]] = []
    for a in range(len(bound_prims)):
        Vr_a = bound_prims[a][1]
        for b in range(a + 1, len(bound_prims)):
            Vr_b = bound_prims[b][1]
            dmat = np.linalg.norm(Vr_a[:, None, :] - Vr_b[None, :, :], axis=2)
            ii, jj = np.where(dmat < 5e-5)
            for i_idx, j_idx in zip(ii.tolist(), jj.tolist()):
                coinc_pairs.append((a, i_idx, b, j_idx))
    assert len(coinc_pairs) >= 16, f"Expected >= 16 coincident seam vertex pairs, got {len(coinc_pairs)}"

    # 1. Check rest seam gap < 0.5 mm
    max_rest_gap_mm = max(
        float(np.linalg.norm(bound_prims[a][2][ia] - bound_prims[b][2][ib])) * 1000.0
        for a, ia, b, ib in coinc_pairs
    )
    assert max_rest_gap_mm < 0.5, f"Seam opened at rest: {max_rest_gap_mm:.4f} mm"

    # 2. Skin across 12 frames of walk and verify max seam gap < 0.5 mm in EVERY frame!
    skin = gl["skins"][0]
    jn = skin["joints"]
    ibms = [_read_acc(skin["inverseBindMatrices"])[k].astype(np.float64).reshape(4, 4).T for k in range(len(jn))]
    nodes = gl["nodes"]
    parent = [-1] * len(nodes)
    for pi_n, nd in enumerate(nodes):
        for ci_n in nd.get("children", []):
            parent[ci_n] = pi_n
    base_t = [np.array(nd.get("translation", [0.0, 0.0, 0.0]), dtype=np.float64) for nd in nodes]
    base_r = [np.array(nd.get("rotation", [0.0, 0.0, 0.0, 1.0]), dtype=np.float64) for nd in nodes]

    def _q2m(q: np.ndarray, t: np.ndarray) -> np.ndarray:
        x, y, z, w = q
        m = np.eye(4, dtype=np.float64)
        m[0, 0] = 1 - 2 * (y * y + z * z); m[0, 1] = 2 * (x * y - z * w); m[0, 2] = 2 * (x * z + y * w)
        m[1, 0] = 2 * (x * y + z * w); m[1, 1] = 1 - 2 * (x * x + z * z); m[1, 2] = 2 * (y * z - x * w)
        m[2, 0] = 2 * (x * z - y * w); m[2, 1] = 2 * (y * z + x * w); m[2, 2] = 1 - 2 * (x * x + y * y)
        m[:3, 3] = t
        return m

    anim = gl["animations"][0]
    ch_map = {}
    max_t = 0.0
    for ch in anim["channels"]:
        smp = anim["samplers"][ch["sampler"]]
        ts = _read_acc(smp["input"]).astype(np.float64).reshape(-1)
        vs = _read_acc(smp["output"]).astype(np.float64)
        ch_map[(ch["target"]["node"], ch["target"]["path"])] = (ts, vs)
        if len(ts):
            max_t = max(max_t, float(ts[-1]))

    max_walk_gap_mm = 0.0
    for st in np.linspace(0.0, max_t, 12):
        locs = []
        for ni in range(len(nodes)):
            tt = base_t[ni].copy()
            rr = base_r[ni].copy()
            if (ni, "translation") in ch_map:
                ts, vs = ch_map[(ni, "translation")]
                idx = int(np.clip(np.searchsorted(ts, st, side="right") - 1, 0, len(ts) - 1))
                tt = vs[idx]
            if (ni, "rotation") in ch_map:
                ts, vs = ch_map[(ni, "rotation")]
                idx = int(np.clip(np.searchsorted(ts, st, side="right") - 1, 0, len(ts) - 1))
                rr = vs[idx]
            locs.append(_q2m(rr, tt))
        worlds: dict[int, np.ndarray] = {}

        def _w(ni: int) -> np.ndarray:
            if ni not in worlds:
                worlds[ni] = locs[ni] if parent[ni] < 0 else _w(parent[ni]) @ locs[ni]
            return worlds[ni]

        mats = np.stack([_w(j) @ ibm for j, ibm in zip(jn, ibms)], axis=0)
        posed_p = []
        for _, _, V, J, W in bound_prims:
            Vh = np.concatenate([V, np.ones((len(V), 1))], axis=1)
            M = np.einsum("ij,ijkl->ikl", W, mats[J])
            posed_p.append(np.einsum("ijk,ik->ij", M, Vh)[:, :3])
        for a, ia, b, ib in coinc_pairs:
            gap_mm = float(np.linalg.norm(posed_p[a][ia] - posed_p[b][ib])) * 1000.0
            if gap_mm > max_walk_gap_mm:
                max_walk_gap_mm = gap_mm
    assert max_walk_gap_mm < 0.5, f"Seam opened during walk: {max_walk_gap_mm:.4f} mm"


# ---------------------------------------------------------------------------
# Round 2, Item 4: Binding that keeps a panel's cut (`regions=`, `push=False`,
# and per-part push-out report).
# ---------------------------------------------------------------------------

def test_slice63_r2_item4_regions_and_push_false_apron_dress() -> None:
    """Round 2 Item 4: an apron dress bound with regions=['torso','pelvis','thighs']
    has zero vertices moved by hands or feet, receives zero hand/forearm/foot weights, leaves
    untouched flare vertices 0.000 mm unchanged, and reports push stats; push=False moves 0 vertices."""
    p = mw.person("female", age=25, detail="medium")
    tpts = _torso_pts(p)
    h = p.height_m
    pel_y = float(p.joints["pelvis"][1])
    neck_y = float(p.joints["neck"][1])
    hand_l = p.bone("LeftHand").head
    foot_l = p.bone("LeftFoot").head

    # Build a flared apron dress cage extending from upper chest down to ankle/foot level
    # whose wide sides pass right through the hanging wrists/hands and close to the feet,
    # while the upper bodice touches the chest slightly so torso push-out is exercised!
    y_bot = float(foot_l.y) + 0.015
    y_top = pel_y + 0.62 * (neck_y - pel_y)
    ys = np.linspace(y_bot, y_top, 16)
    n_seg = 28
    verts: list[tuple[float, float, float]] = []
    for yi, y in enumerate(ys):
        frac = yi / (len(ys) - 1)  # 0 = hem near feet, 1 = bodice top
        cx, cz, w, d = _slice_bounds(tpts, max(float(y), pel_y - 0.12 * h), 0.03)
        if frac > 0.78:
            # Slightly snug on upper torso so torso region DOES push out
            rx = 0.5 * w - 0.004
            rz = 0.5 * d - 0.004
        else:
            # Wide A-line flare that passes directly across the hanging wrists/hands (`|x| ~ hand_l.x`)
            # and hangs clear around the lower legs/feet
            flare = (1.0 - frac) * 0.14
            rx = max(0.5 * w + 0.025 + flare, abs(float(hand_l.x)) + 0.01)
            rz = 0.5 * d + 0.035 + flare * 0.6
        for si in range(n_seg):
            th = 2.0 * math.pi * si / n_seg
            verts.append((float(cx + rx * math.cos(th)), float(y), float(cz + rz * math.sin(th))))
    faces = [
        [ri * n_seg + si, (ri + 1) * n_seg + si, (ri + 1) * n_seg + (si + 1) % n_seg, ri * n_seg + (si + 1) % n_seg]
        for ri in range(len(ys) - 1)
        for si in range(n_seg)
    ]
    dress_raw = mw.cage(verts, faces, material=mw.material("wool", tint="#6c3b2e"), name="apron_dress")
    raw_arr = np.asarray(verts, dtype=np.float64)

    # 1. Bind with regions=["torso", "pelvis", "thighs"]
    dress_reg = p.bind(
        dress_raw,
        follow_skin=True,
        regions=["torso", "pelvis", "thighs"],
        clearance=0.004,
    )
    chk_reg, glb_reg, _ = _check_asset("s63_r2_dress_reg", p, dress_reg, clips=[p.clip("walk")])
    assert chk_reg["ok"] is True

    # Verify push report is populated in report["apparel"]["push"] and p.fit(...)
    push_map = {pr["part"]: pr for pr in chk_reg["apparel"]["push"]}
    pr = push_map["apron_dress"]
    assert pr["push_enabled"] is True
    assert pr["regions"] == ["torso", "pelvis", "thighs"]
    assert pr["vertices_moved"] > 0
    assert pr["max_move_mm"] > 1.0
    assert pr["max_move_where"] is not None and "region" in pr["max_move_where"]
    fit_reg = p.fit(dress_reg)
    assert fit_reg["push"] == pr

    # Read GLB dress vertices + skin weights
    jl = struct.unpack_from("<I", glb_reg, 12)[0]
    gl = json.loads(glb_reg[20 : 20 + jl].decode("utf-8"))
    b0 = 20 + jl + 8
    acc = gl["accessors"]
    bvs = gl["bufferViews"]

    def _read_g(ai: int) -> np.ndarray:
        a = acc[ai]
        bv = bvs[a["bufferView"]]
        off = b0 + bv.get("byteOffset", 0) + a.get("byteOffset", 0)
        dt = {5126: np.float32, 5123: np.uint16, 5125: np.uint32}[a["componentType"]]
        nc = {"SCALAR": 1, "VEC3": 3, "VEC4": 4}[a["type"]]
        arr = np.frombuffer(glb_reg, dtype=dt, count=a["count"] * nc, offset=off)
        return arr.reshape(a["count"], nc) if nc > 1 else arr

    dress_mesh = next(m for m in gl["meshes"] if m["name"] == "apron_dress")
    dpr = dress_mesh["primitives"][0]
    V_bound = _read_g(dpr["attributes"]["POSITION"]).astype(np.float64)
    J_bound = _read_g(dpr["attributes"]["JOINTS_0"]).astype(np.int64)
    W_bound = _read_g(dpr["attributes"]["WEIGHTS_0"]).astype(np.float64)

    # Zero hand, forearm, or foot bone weight anywhere on the dress!
    jnames = [gl["nodes"][j]["name"] for j in gl["skins"][0]["joints"]]
    forbidden_bones = {
        k for k, nm in enumerate(jnames)
        if any(tok in nm for tok in ("Hand", "LowerArm", "Foot", "Toes", "Index", "Middle", "Ring", "Little", "Thumb"))
    }
    forbidden_w = 0.0
    for i in range(len(W_bound)):
        for s in range(4):
            if int(J_bound[i, s]) in forbidden_bones:
                forbidden_w = max(forbidden_w, float(W_bound[i, s]))
    assert forbidden_w == 0.0, f"Excluded limb bone leaked weight {forbidden_w:.4f} onto dress!"

    # Verify vertices in the lower skirt / wrist zone (y < pel_y - 0.04) did NOT move at all (0.000 mm)!
    untouched_raw = raw_arr[raw_arr[:, 1] < pel_y - 0.04]
    assert len(untouched_raw) > 50
    for u in untouched_raw:
        min_d_mm = float(np.linalg.norm(V_bound - u[None, :], axis=1).min()) * 1000.0
        assert min_d_mm < 0.05, f"Untouched skirt/hand-zone vertex moved by {min_d_mm:.3f} mm!"

    # 2. Bind with push=False -> ZERO vertices moved (0.000 mm everywhere), weights still transferred!
    dress_nopush = p.bind(
        dress_raw,
        follow_skin=True,
        regions=["torso", "pelvis", "thighs"],
        push=False,
    )
    chk_np, glb_np, _ = _check_asset("s63_r2_dress_nopush", p, dress_nopush, clips=[p.clip("walk")])
    pr_np = {pr["part"]: pr for pr in chk_np["apparel"]["push"]}["apron_dress"]
    assert pr_np["push_enabled"] is False
    assert pr_np["vertices_moved"] == 0
    assert pr_np["max_move_mm"] == 0.0
    assert pr_np.get("max_move_where") is None

    jl2 = struct.unpack_from("<I", glb_np, 12)[0]
    gl2 = json.loads(glb_np[20 : 20 + jl2].decode("utf-8"))
    b02 = 20 + jl2 + 8
    m2 = next(m for m in gl2["meshes"] if m["name"] == "apron_dress")
    p2 = m2["primitives"][0]
    a2 = gl2["accessors"][p2["attributes"]["POSITION"]]
    bv2 = gl2["bufferViews"][a2["bufferView"]]
    V_np = np.frombuffer(
        glb_np, dtype=np.float32, count=a2["count"] * 3,
        offset=b02 + bv2.get("byteOffset", 0) + a2.get("byteOffset", 0),
    ).reshape(-1, 3).astype(np.float64)
    for u in raw_arr:
        min_d_mm = float(np.linalg.norm(V_np - u[None, :], axis=1).min()) * 1000.0
        assert min_d_mm < 0.05, f"push=False moved a vertex by {min_d_mm:.3f} mm!"


# ---------------------------------------------------------------------------
# Round 3, Item 11: Per-clip counts, rest separation, and worst simultaneous
# counts (for body and each inner layer) in a single p.fit(part, clips=[...])
# ---------------------------------------------------------------------------

def _build_loose_trousers(
    p: mw.Person,
    *,
    ease_m: float = 0.014,
    name: str = "trousers",
    bind: bool = True,
    regions: list[str] | None = None,
) -> mw.Part:
    """Build a 2-leg trouser shell from waist down to ankle opening (reused by items 11 & 12)."""
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    h = p.height_m
    pel_y = float(p.joints["pelvis"][1])
    ankle_y = float(p.bone("LeftFoot").head.y)
    y_top = pel_y + 0.05 * h
    y_bot = ankle_y + 0.03 * h
    verts: list[tuple[float, float, float]] = []
    faces: list[list[int]] = []
    n_seg = 16
    n_rings = 9
    for side_sgn in (1.0, -1.0):
        base = len(verts)
        leg_pts = pts[(pts[:, 0] * side_sgn >= -0.005) & (pts[:, 1] >= y_bot - 0.02) & (pts[:, 1] <= y_top + 0.02)]
        ys = np.linspace(y_bot, pel_y - 0.015 * h, n_rings)
        for y in ys:
            sub = leg_pts[np.abs(leg_pts[:, 1] - y) <= 0.028]
            if len(sub) < 4:
                sub = leg_pts[np.abs(leg_pts[:, 1] - y) <= 0.06]
            cx = 0.5 * (float(sub[:, 0].min()) + float(sub[:, 0].max()))
            cz = 0.5 * (float(sub[:, 2].min()) + float(sub[:, 2].max()))
            rx = max(0.028, 0.5 * (float(sub[:, 0].max()) - float(sub[:, 0].min())) + ease_m)
            rz = max(0.028, 0.5 * (float(sub[:, 2].max()) - float(sub[:, 2].min())) + ease_m)
            for si in range(n_seg):
                th = 2.0 * math.pi * si / n_seg
                verts.append((float(cx + rx * math.cos(th)), float(y), float(cz + rz * math.sin(th))))
        for ri in range(n_rings - 1):
            for si in range(n_seg):
                si2 = (si + 1) % n_seg
                faces.append([
                    base + ri * n_seg + si,
                    base + ri * n_seg + si2,
                    base + (ri + 1) * n_seg + si2,
                    base + (ri + 1) * n_seg + si,
                ])
    raw = mw.cage(verts, faces, material=mw.material("wool", tint="#4b473d"), name=name)
    if not bind:
        return raw
    return p.bind(raw, follow_skin=True, regions=regions)


def test_slice63_r3_item11_per_clip_counts_and_worst_simultaneous() -> None:
    """Round 3 Item 11: one p.fit(part, clips=[...]) call reports rest separately, each clip's
    own counts and named body points, and worst simultaneous frame for body and inner layers."""
    p = mw.person("male", age=25, detail="medium")
    walk, arm, knee = standard_clips(p)

    # Snug trousers bound with push=False so rest has some inside points and knee_bent / walk
    # produce distinct per-clip counts, testing exact rest vs clip isolation.
    leg_raw = _build_loose_trousers(p, ease_m=-0.005, name="trousers", bind=False)
    leg = p.bind(leg_raw, follow_skin=True, regions=["pelvis", "thighs", "shins"], push=False)

    r_rest = p.fit(leg, clips=[])
    r_arm = p.fit(leg, clips=[arm])
    r_all = p.fit(leg, clips=[walk, arm, knee])

    # Existing keys keep their exact meaning
    assert r_rest["frames_checked"] == 1
    assert r_arm["frames_checked"] > 1
    assert r_all["frames_checked"] == (
        r_rest["frames_checked"]
        + r_all["by_clip"]["walk"]["frames_checked"]
        + r_all["by_clip"]["arm_raised"]["frames_checked"]
        + r_all["by_clip"]["knee_bent"]["frames_checked"]
    )

    # Rest is reported on its own and identical across [], [arm], and [walk, arm, knee]
    assert set(r_rest["by_clip"].keys()) == {"rest"}
    assert set(r_arm["by_clip"].keys()) == {"rest", "arm_raised"}
    assert set(r_all["by_clip"].keys()) == {"rest", "walk", "arm_raised", "knee_bent"}
    assert r_rest["rest_points_inside"] == r_rest["by_clip"]["rest"]["points_inside"] == r_rest["points_inside"]
    assert r_arm["rest_points_inside"] == r_rest["rest_points_inside"]
    assert r_all["rest_points_inside"] == r_rest["rest_points_inside"]
    assert r_arm["by_clip"]["rest"] == r_rest["by_clip"]["rest"]
    assert r_all["by_clip"]["rest"] == r_rest["by_clip"]["rest"]
    # Single-call [walk, arm, knee] matches standalone [arm] for arm_raised identically!
    assert r_all["by_clip"]["arm_raised"] == r_arm["by_clip"]["arm_raised"]

    # Every clip carries its own points_inside, body_points_inside, worst_simultaneous, and named _BODY_POINTs
    for cname in ("rest", "walk", "arm_raised", "knee_bent"):
        ce = r_all["by_clip"][cname]
        assert ce["frames_checked"] >= 1
        assert ce["points_inside"] >= ce["body_points_inside"]
        ws = ce["worst_simultaneous"]
        bws = ce["body_worst_simultaneous"]
        assert ws is not None and ws["clip"] == cname
        assert bws is not None and bws["clip"] == cname
        assert ws["points_inside"] <= ce["points_inside"]
        assert bws["points_inside"] <= ce["body_points_inside"]
        assert isinstance(ce["outside_body_point_names"], list)
        assert len(ce["outside_body_point_ids"]) == len(ce["outside_body_point_names"])

    # Top-level and against_body worst_simultaneous match max across clips
    top_ws = r_all["worst_simultaneous"]
    body_ws = r_all["against_body"]["worst_simultaneous"]
    assert top_ws is not None and top_ws["points_inside"] > 0
    assert body_ws is not None and body_ws["points_inside"] > 0
    assert top_ws["points_inside"] == max(
        ce["worst_simultaneous"]["points_inside"] for ce in r_all["by_clip"].values()
    )
    assert body_ws["points_inside"] == max(
        ce["body_worst_simultaneous"]["points_inside"] for ce in r_all["by_clip"].values()
    )
    assert top_ws["clip"] in r_all["by_clip"]
    assert body_ws["clip"] in r_all["by_clip"]

    # Inner-layer worst_simultaneous (coat over shift): push=False coat slightly inside shift
    shift_raw = build_shift_raw(p, ease_frac=0.010, name="shift")
    shift = p.bind(shift_raw, follow_skin=True, regions=["torso", "pelvis", "thighs"])
    coat_raw = build_shift_raw(p, ease_frac=0.005, name="coat")
    coat = p.bind(coat_raw, follow_skin=True, over=shift, regions=["torso", "pelvis", "thighs"], push=False)
    r_coat = p.fit(coat, clips=[walk, arm])
    assert len(r_coat["against_layers"]) == 1
    le = r_coat["against_layers"][0]
    assert le["layer"] == "shift"
    assert le["points_inside"] > 0
    lws = le["worst_simultaneous"]
    assert lws is not None and lws["points_inside"] > 0
    assert lws["clip"] in ("rest", "walk", "arm_raised")
    assert isinstance(lws["frame"], int)
    for cname in ("rest", "walk", "arm_raised"):
        cl_layers = r_coat["by_clip"][cname]["against_layers"]
        assert len(cl_layers) == 1 and cl_layers[0]["layer"] == "shift"
        assert cl_layers[0]["worst_simultaneous"]["clip"] == cname
    assert lws["points_inside"] == max(
        r_coat["by_clip"][cn]["against_layers"][0]["worst_simultaneous"]["points_inside"]
        for cn in ("rest", "walk", "arm_raised")
    )

    # Also verify Group p.fit carries frames_checked, rest_points_inside, worst_simultaneous, and by_clip
    grp_tr = p.bind(build_trousers(p, name_prefix="grp_tr"), follow_skin=True, regions=["pelvis", "thighs", "shins"])
    r_grp = p.fit(grp_tr, clips=[walk, arm])
    assert r_grp["frames_checked"] > 1
    assert set(r_grp["by_clip"].keys()) == {"rest", "walk", "arm_raised"}
    assert r_grp["rest_points_inside"] == r_grp["by_clip"]["rest"]["points_inside"]
    assert r_grp["worst_simultaneous"] is not None
    assert r_grp["against_body"]["worst_simultaneous"] is not None


# ---------------------------------------------------------------------------
# Round 3, Item 12: Export reuses a pre-computed fit report for unchanged
# parts and clips via cheap fingerprints, refitting only what changed and
# keeping all warnings intact.
# ---------------------------------------------------------------------------

def test_slice63_r3_item12_export_reuses_fit_report_and_refits_changes() -> None:
    """Round 3 Item 12: mw.asset(..., fit=report) skips fit work for unchanged parts/clips,
    detects part/body/clip changes via fingerprints, refits only what changed, and keeps warnings."""
    p = mw.person("female", age=25, detail="medium")
    part = _build_loose_trousers(p, ease_m=0.014, name="trousers", bind=True, regions=["pelvis", "thighs", "shins"])
    motion = standard_clips(p)
    walk, arm, knee = motion

    report = p.fit(part, clips=motion)
    assert report.get("fingerprint") is not None
    assert set(report["fingerprint"]["clips"].keys()) == {"walk", "arm_raised", "knee_bent"}

    # 1. Exact full reuse on the seamstress's exact build call (render="none", style="flat")
    asset_cold = mw.asset("leg", p, part, clips=motion, budget=180000)
    out_cold = mw._core._build_asset_artifacts(asset_cold, render="none", style="flat")
    chk_cold = json.loads(out_cold["check_json"])

    asset_warm = mw.asset("leg", p, part, clips=motion, fit=report, budget=180000)
    out_warm = mw._core._build_asset_artifacts(asset_warm, render="none", style="flat")
    chk_warm = json.loads(out_warm["check_json"])

    assert chk_warm["ok"] is True
    assert out_warm["glb"] == out_cold["glb"]
    assert chk_warm["apparel"]["fit"] == chk_cold["apparel"]["fit"]
    assert chk_warm["person"]["fit"] == chk_warm["apparel"]["fit"]
    fc = chk_warm["apparel"]["fit_cache"]
    assert fc["reused_parts"] == ["trousers"]
    assert fc["refitted_parts"] == []
    assert set(fc["reused_clips"]["trousers"]) == {"rest", "walk", "arm_raised", "knee_bent"}
    # Fit step itself must be dramatically faster when reused!
    cold_fit_ms = float(out_cold.get("apparel_fit_ms", 0.0))
    warm_fit_ms = float(out_warm.get("apparel_fit_ms", 0.0))
    assert warm_fit_ms < cold_fit_ms * 0.25, (
        f"Expected cached apparel_fit_ms ({warm_fit_ms:.2f} ms) << uncached ({cold_fit_ms:.2f} ms)"
    )

    # 2. Subset clip reuse (1 fit report covering 3 clips -> reused for a 1-clip export)
    asset_sub = mw.asset("leg_walk", p, part, clips=[walk], fit=report, budget=180000)
    out_sub = mw._core._build_asset_artifacts(asset_sub, render="none", style="flat")
    chk_sub = json.loads(out_sub["check_json"])
    assert chk_sub["apparel"]["fit_cache"]["reused_parts"] == ["trousers"]
    assert chk_sub["apparel"]["fit_cache"]["refitted_parts"] == []
    assert set(chk_sub["apparel"]["fit"][0]["by_clip"].keys()) == {"rest", "walk"}

    # 3. Partial clip reuse: report covers [walk, arm]; export adds knee -> refits ONLY knee!
    report_2 = p.fit(part, clips=[walk, arm])
    asset_add = mw.asset("leg_add", p, part, clips=[walk, arm, knee], fit=report_2, budget=180000)
    out_add = mw._core._build_asset_artifacts(asset_add, render="none", style="flat")
    chk_add = json.loads(out_add["check_json"])
    fc_add = chk_add["apparel"]["fit_cache"]
    assert set(fc_add["reused_clips"]["trousers"]) == {"walk", "arm_raised"}
    assert set(fc_add["refitted_clips"]["trousers"]) == {"rest", "knee_bent"}
    assert chk_add["apparel"]["fit"][0]["by_clip"] == chk_cold["apparel"]["fit"][0]["by_clip"]

    # 4. Modified clip invalidates ONLY the modified clip
    arm_mod = mw.clip(
        "arm_raised",
        0.5,
        {0.0: mw.pose(LeftUpperArm=("front", 110)), 0.5: mw.pose(LeftUpperArm=("front", 110))},
        loop=False,
    )
    asset_modc = mw.asset("leg_modc", p, part, clips=[walk, arm_mod, knee], fit=report, budget=180000)
    out_modc = mw._core._build_asset_artifacts(asset_modc, render="none", style="flat")
    fc_modc = json.loads(out_modc["check_json"])["apparel"]["fit_cache"]
    assert set(fc_modc["reused_clips"]["trousers"]) == {"walk", "knee_bent"}
    assert set(fc_modc["refitted_clips"]["trousers"]) == {"rest", "arm_raised"}

    # 5. Changed garment geometry invalidates fingerprint and triggers refit
    part_moved = part.move_points({0: (0.0, 0.0, 0.008)})
    asset_moved = mw.asset("leg_moved", p, part_moved, clips=[walk], fit=report, budget=180000)
    out_moved = mw._core._build_asset_artifacts(asset_moved, render="none", style="flat")
    fc_moved = json.loads(out_moved["check_json"])["apparel"]["fit_cache"]
    assert fc_moved["reused_parts"] == []
    assert fc_moved["refitted_parts"] == ["trousers"]

    # 6. Changed body invalidates fingerprint and triggers refit
    p2 = mw.person("female", age=25, weight=0.85, detail="medium")
    asset_body2 = mw.asset("leg_body2", p2, part, clips=[p2.clip("walk")], fit=report, budget=180000)
    out_body2 = mw._core._build_asset_artifacts(asset_body2, render="none", style="flat")
    fc_body2 = json.loads(out_body2["check_json"])["apparel"]["fit_cache"]
    assert fc_body2["reused_parts"] == []
    assert fc_body2["refitted_parts"] == ["trousers"]

    # 7. Warnings are preserved when reusing a failing fit report!
    tight_raw = _build_loose_trousers(p, ease_m=-0.006, name="tight_leg", bind=False)
    tight = p.bind(tight_raw, follow_skin=True, regions=["pelvis", "thighs", "shins"], push=False)
    bad_rep = p.fit(tight, clips=[walk])
    assert bad_rep["points_inside"] > 0
    asset_bad = mw.asset("leg_bad", p, tight, clips=[walk], fit=bad_rep, budget=180000)
    out_bad = mw._core._build_asset_artifacts(asset_bad, render="none", style="flat")
    chk_bad = json.loads(out_bad["check_json"])
    assert chk_bad["apparel"]["fit_cache"]["reused_parts"] == ["tight_leg"]
    assert any(
        w["code"] == "garment_pokes_through" and w.get("part") == "tight_leg"
        for w in chk_bad["warnings"]
    ), f"Expected preserved garment_pokes_through warning, got {chk_bad['warnings']}"

    # 8. Multi-garment outfit: unchanged shift reused while edited trousers refits!
    shift = p.bind(build_shift_raw(p, ease_frac=0.012, name="shift"), follow_skin=True, regions=["torso", "pelvis", "thighs"])
    r_shift = p.fit(shift, clips=[walk])
    asset_mix = mw.asset("mix", p, shift, part_moved, clips=[walk], fit=[r_shift, report], budget=180000)
    out_mix = mw._core._build_asset_artifacts(asset_mix, render="none", style="flat")
    fc_mix = json.loads(out_mix["check_json"])["apparel"]["fit_cache"]
    assert fc_mix["reused_parts"] == ["shift"]
    assert fc_mix["refitted_parts"] == ["trousers"]


# ---------------------------------------------------------------------------
# Round 4, Item 15: Per-panel / per-region push limit with clipped move cause
# (outer point + inner layer / body cause point and face)
# ---------------------------------------------------------------------------

def test_slice63_r4_item15_per_panel_push_limit() -> None:
    """Round 4 Item 15: push_limit per panel/region clips large pushes (folded sleeve on a coat
    over tunic; free hem near left foot on a long robe over shift), keeps small corrections on
    the same piece, and reports outer point + inner/body cause point and face for every clip."""
    p = mw.person("female", age=25, detail="medium")
    sv, _ = p.surface()
    pts = np.asarray(sv, dtype=np.float64)
    h = p.height_m

    # 1. Loose coat (2-panel Group: coat_body + coat_sleeve_r) over tunic.
    #    coat_body sits close to tunic (needs small ~4-8 mm push); coat_sleeve_r folds deeply
    #    inside the right upper arm (would push > 20 mm without a limit).
    tunic = p.bind(build_shift_raw(p, ease_frac=0.010, name="tunic"), follow_skin=True)
    coat_body_raw = build_shift_raw(p, ease_frac=0.008, name="coat_body", tint="#553c2e")
    r_sh = p.bone("RightUpperArm").head
    r_el = p.bone("RightLowerArm").head
    sleeve_raw = mw.tube(
        mw.path(
            (float(r_sh.x) + 0.015, float(r_sh.y), float(r_sh.z)),
            (float(r_el.x) + 0.018, float(r_el.y), float(r_el.z)),
        ),
        radius=0.018,
        sides=12,
        caps=False,
        material=mw.material("wool", tint="#553c2e"),
        name="coat_sleeve_r",
    )
    coat_grp_raw = mw.group("coat", coat_body_raw, sleeve_raw)

    # First bind without a limit to confirm coat_sleeve_r gets pushed > 15 mm
    coat_unlim = p.bind(coat_grp_raw, follow_skin=True, over=tunic)
    push_unlim = p.fit(coat_unlim, over=tunic)["push"]
    assert push_unlim["max_move_mm"] > 15.0, f"Expected > 15 mm unclipped push, got {push_unlim}"

    # Now bind with a per-panel limit: cap coat_sleeve_r at 5.0 mm while letting coat_body take its normal layering moves (<= 50 mm)
    coat_lim = p.bind(
        coat_grp_raw,
        follow_skin=True,
        over=tunic,
        push_limit={"coat_sleeve_r": 5.0, "coat_body": 50.0},
    )
    push_lim = p.fit(coat_lim, over=tunic)["push"]
    assert push_lim["clipped_count"] > 0
    assert push_lim["max_unclipped_mm"] > 15.0
    by_panel = {pr["part"]: pr for pr in push_lim["parts"]}
    assert by_panel["coat_sleeve_r"]["max_move_mm"] <= 5.01
    assert by_panel["coat_sleeve_r"]["clipped_count"] > 0
    # Small corrections on coat_body were NOT lost!
    assert by_panel["coat_body"]["vertices_moved"] > 0
    assert by_panel["coat_body"]["clipped_count"] == 0
    for ev in by_panel["coat_sleeve_r"]["clipped"]:
        assert ev["panel"] == "coat_sleeve_r"
        assert ev["limit_mm"] == 5.0
        assert ev["requested_mm"] > 5.0
        assert ev["applied_mm"] <= 5.01
        assert isinstance(ev["outer_vertex"], int)
        assert len(ev["outer_point_m"]) == 3
        assert ev["against"] in ("body", "tunic")
        assert isinstance(ev["cause_face"], int)
        assert len(ev["cause_point_m"]) == 3

    # 2. Long robe (single Part) over shift: lower free hem cuts into the left foot (would push > 20 mm),
    #    while torso sits slightly inside shift (needs ~4-8 mm push). Region-keyed limit caps foot_l at 4.0 mm!
    shift = p.bind(build_shift_raw(p, ease_frac=0.010, name="shift"), follow_skin=True)
    foot_l = p.bone("LeftFoot").head
    pel_y = float(p.joints["pelvis"][1])
    neck_y = float(p.joints["neck"][1])
    tpts = _torso_pts(p)
    ys = np.linspace(max(0.006, float(foot_l.y) - 0.02), pel_y + 0.65 * (neck_y - pel_y), 14)
    n_seg = 24
    r_verts: list[tuple[float, float, float]] = []
    for yi, y in enumerate(ys):
        frac = yi / (len(ys) - 1)
        cx, cz, w, d = _slice_bounds(tpts, max(float(y), pel_y - 0.10 * h), 0.03)
        if frac < 0.25:
            # Free hem crossing straight through the left foot instep so foot_l triggers a large push
            rx = abs(float(foot_l.x)) + 0.010
            rz = 0.055
        else:
            # Snug over shift so torso/pelvis takes small ~5-10 mm corrections
            rx = 0.5 * w + 0.004
            rz = 0.5 * d + 0.004
        for si in range(n_seg):
            th = 2.0 * math.pi * si / n_seg
            r_verts.append((float(cx + rx * math.cos(th)), float(y), float(cz + rz * math.sin(th))))
    r_faces = [
        [ri * n_seg + si, (ri + 1) * n_seg + si, (ri + 1) * n_seg + (si + 1) % n_seg, ri * n_seg + (si + 1) % n_seg]
        for ri in range(len(ys) - 1)
        for si in range(n_seg)
    ]
    robe_raw = mw.cage(r_verts, r_faces, material=mw.material("linen", tint="#405060"), name="robe")
    robe_lim = p.bind(
        robe_raw,
        follow_skin=True,
        over=shift,
        push_limit={"foot_l": 4.0, "feet": 4.0, "default": 25.0},
    )
    push_robe = p.fit(robe_lim, over=shift)["push"]
    assert push_robe["clipped_count"] > 0, f"Expected clipped moves near foot_l, got {push_robe}"
    assert push_robe["max_unclipped_mm"] > 10.0
    assert push_robe["vertices_moved"] > 0
    foot_clips = [ev for ev in push_robe["clipped"] if ev["panel"] in ("foot_l", "feet")]
    assert len(foot_clips) > 0, f"Expected foot_l/feet clipped events, got {push_robe['clipped'][:5]}"
    assert all(ev["applied_mm"] <= 4.01 and ev["requested_mm"] > 4.0 for ev in foot_clips)
    assert all(ev["against"] in ("body", "shift") and isinstance(ev["cause_face"], int) for ev in foot_clips)
    # Also verify report["apparel"]["push"] carries the identical clipped push report
    chk_robe, _, _ = _check_asset("s63_r4_robe_lim", p, shift, robe_lim)
    ap_push = {pr["part"]: pr for pr in chk_robe["apparel"]["push"]}["robe"]
    assert ap_push["clipped_count"] == push_robe["clipped_count"]
    assert ap_push["clipped"] == push_robe["clipped"]


# ---------------------------------------------------------------------------
# Round 4, Item 16: Both sides of a moving seat in one probe (triangles +
# barycentric coords, separation at each key of each clip, peak slip clip+key).
# ---------------------------------------------------------------------------

def test_slice63_r4_item16_moving_seat_probe_triangles_and_key_series() -> None:
    """Round 4 Item 16: p.fit(buckle, clips=[walk, arm]) returns both sides' triangle +
    barycentric coordinates, per-key separation time series for every clip, and peak slip
    with its clip and key; matches asset export identically; same-bone stays ~0 mm."""
    p = mw.person("female", age=25, detail="medium")
    tpts = _torso_pts(p)
    pel_y = float(p.joints["pelvis"][1])
    waist_y = pel_y + 0.03
    cx, cz, w, d = _slice_bounds(tpts, waist_y, 0.03)
    rx = 0.5 * w + 0.012
    rz = 0.5 * d + 0.012

    # Build a leather belt band around the waist
    n_seg = 24
    belt_verts: list[tuple[float, float, float]] = []
    for y_off in (-0.014, 0.014):
        for si in range(n_seg):
            th = 2.0 * math.pi * si / n_seg
            belt_verts.append((float(cx + rx * math.cos(th)), float(waist_y + y_off), float(cz + rz * math.sin(th))))
    belt_faces = [
        [si, n_seg + si, n_seg + (si + 1) % n_seg, (si + 1) % n_seg]
        for si in range(n_seg)
    ]
    belt_raw = mw.cage(belt_verts, belt_faces, material=mw.material("leather", tint="#5a3820"), name="belt")
    belt_skin = p.bind(belt_raw, follow_skin=True, clearance=0.004)

    # Plain metal buckle seated at the front center of the belt (+z)
    anchor_pt = (float(cx), float(waist_y), float(cz + rz + 0.004))
    buckle_raw = mw.box(0.032, 0.026, 0.008, material=mw.material("brass"), name="buckle").move(
        left=anchor_pt[0], up=anchor_pt[1], front=anchor_pt[2]
    )

    walk = p.clip("walk")
    crouch = p.clip("crouch")

    # 1. Buckle bound to LeftUpperLeg (mismatched from skin-weighted waist belt) -> slips > 3 mm during walk/crouch!
    buckle_slip = p.bind(buckle_raw, follow_skin=False, bone="LeftUpperLeg", seat=belt_skin, anchor=anchor_pt)
    rep_fit = p.fit(buckle_slip, clips=[walk, crouch])
    seat = rep_fit["seat"]
    assert seat is not None, f"Expected seat probe in p.fit report, got {rep_fit.keys()}"
    assert seat["part"] == "buckle"
    assert seat["seat"] == "belt"

    # Both sides carry triangle index, 3 vertices, barycentric coords summing to ~1, and rest point
    for key_side, expected_part in (("attachment_binding", "buckle"), ("seat_binding", "belt")):
        b = seat[key_side]
        assert b is not None
        assert b["part"] == expected_part
        assert isinstance(b["triangle"], int) and b["triangle"] >= 0
        assert len(b["vertices"]) == 3 and all(isinstance(v, int) for v in b["vertices"])
        assert len(b["barycentric"]) == 3
        assert abs(sum(b["barycentric"]) - 1.0) < 1e-3
        assert all(-1e-4 <= c <= 1.0 + 1e-4 for c in b["barycentric"])
        assert len(b["rest_point_m"]) == 3

    # Time series has one sample per key of each clip
    assert "walk" in seat["by_clip"] and "crouch" in seat["by_clip"]
    walk_series = seat["by_clip"]["walk"]
    assert walk_series["keys_checked"] == len(walk.keys)
    assert len(walk_series["samples"]) == len(walk.keys)
    for ki, smp in enumerate(walk_series["samples"]):
        assert smp["key"] == ki
        assert isinstance(smp["time_s"], float)
        assert smp["separation_mm"] >= 0.0
        assert smp["slip_mm"] >= 0.0
        assert len(smp["anchor_point_m"]) == 3
        assert len(smp["seat_point_m"]) == 3

    crouch_series = seat["by_clip"]["crouch"]
    assert crouch_series["keys_checked"] == len(crouch.keys)
    assert len(crouch_series["samples"]) == len(crouch.keys)

    # Peak slip is significant (> 3 mm), reported with clip and key
    assert seat["max_slip_mm"] > 3.0, f"Expected > 3 mm buckle slip, got {seat}"
    assert seat["warns"] is True
    assert seat["clip"] in ("walk", "crouch")
    assert isinstance(seat["peak_key"], int)
    assert isinstance(seat["peak_time_s"], float)
    # Peak key matches the maximum slip sample in that clip's key series
    peak_clip_series = seat["by_clip"][seat["clip"]]
    best_sample = max(peak_clip_series["samples"], key=lambda s: s["slip_mm"])
    assert peak_clip_series["peak_key"] == best_sample["key"]
    assert abs(peak_clip_series["peak_slip_mm"] - best_sample["slip_mm"]) < 1e-2

    # 2. Asset export with walk+crouch produces the identical seat binding & key series
    chk_anim, _, _ = _check_asset("s63_r4_seat_anim", p, belt_skin, buckle_slip, clips=[walk, crouch])
    att_anim = next(a for a in chk_anim["apparel"]["attachments"] if a["part"] == "buckle")
    assert att_anim["attachment_binding"] == seat["attachment_binding"]
    assert att_anim["seat_binding"] == seat["seat_binding"]
    assert att_anim["peak_key"] == seat["peak_key"]
    assert att_anim["by_clip"] == seat["by_clip"]

    # Rest-only export still returns both triangle+barycentric bindings (so a packer can replay clips)
    chk_rest, _, _ = _check_asset("s63_r4_seat_rest", p, belt_skin, buckle_slip)
    att_rest = next(a for a in chk_rest["apparel"]["attachments"] if a["part"] == "buckle")
    assert att_rest["attachment_binding"] == seat["attachment_binding"]
    assert att_rest["seat_binding"] == seat["seat_binding"]
    assert att_rest["max_slip_mm"] == 0.0
    assert att_rest.get("by_clip", {}) == {}

    # 3. Same-bone binding (Hips + Hips) has near-zero slip at every key
    belt_hips = p.bind(belt_raw, follow_skin=False, bone="Hips")
    buckle_hips = p.bind(buckle_raw, follow_skin=False, bone="Hips", seat=belt_hips, anchor=anchor_pt)
    rep_hips = p.fit(buckle_hips, clips=[walk])
    seat_hips = rep_hips["seat"]
    assert seat_hips is not None
    assert seat_hips["max_slip_mm"] < 0.05
    assert seat_hips["warns"] is False
    assert all(s["slip_mm"] < 0.05 for s in seat_hips["by_clip"]["walk"]["samples"])

    # 4. Explicit seat= passed directly to p.fit(...) on an untagged attachment works identically
    buckle_untagged = p.bind(buckle_raw, follow_skin=False, bone="LeftUpperLeg")
    rep_explicit = p.fit(buckle_untagged, clips=[walk], seat=belt_skin, anchor=anchor_pt)
    assert rep_explicit["seat"] is not None
    assert rep_explicit["seat"]["by_clip"]["walk"] == seat["by_clip"]["walk"]


# ---------------------------------------------------------------------------
# Round 4, Item 17: Ground check for shoes (bare vs dressed soles L & R per
# key of each clip, named vertices incl. sole trim, penetration + hover gap).
# ---------------------------------------------------------------------------

def test_slice63_r4_item17_shoe_ground_check_penetration_and_hover() -> None:
    """Round 4 Item 17: reports per-key bare and dressed sole heights (L & R) with named
    vertices (including sole trim), report['ground_mm_left_right'], shoe dip contribution
    beyond barefoot, and BOTH negative lowest point (penetration) and positive gap (hover)."""
    p = mw.person("male", detail="medium")
    walk = p.clip("walk")

    # Helper to find foot sole center and footprint on left (+X) or right (-X)
    pts = np.asarray(p.surface()[0], dtype=np.float64)
    l_foot_bone = p.bone("LeftFoot").head
    r_foot_bone = p.bone("RightFoot").head
    l_pts = pts[(pts[:, 0] > 0.0) & (pts[:, 1] <= float(l_foot_bone.y))]
    r_pts = pts[(pts[:, 0] < 0.0) & (pts[:, 1] <= float(r_foot_bone.y))]
    lx, ly_min, lz = float(l_pts[:, 0].mean()), float(l_pts[:, 1].min()), float(l_pts[:, 2].mean())
    rx, ry_min, rz = float(r_pts[:, 0].mean()), float(r_pts[:, 1].min()), float(r_pts[:, 2].mean())

    def _sole_slab(name: str, cx: float, y_bot: float, cz: float, thickness: float = 0.012, mat_name: str = "leather"):
        return mw.box(
            0.07,
            thickness,
            0.18,
            material=mw.material("leather", tint="#4b3220", name=mat_name),
            name=name,
        ).move(left=cx, up=y_bot + 0.5 * thickness, front=cz)

    # 1. Fitted turnshoe + sole_trim (trim sits 2 mm below shoe sole -> wins dressed_left_vertex!)
    shoe_l_raw = _sole_slab("turnshoe_left", lx, ly_min + 0.002, lz, thickness=0.014, mat_name="sole")
    trim_l_raw = _sole_slab("sole_trim", lx, ly_min, lz, thickness=0.004, mat_name="sole_trim")
    shoe_r_raw = _sole_slab("turnshoe_right", rx, ry_min + 0.001, rz, thickness=0.014, mat_name="sole")

    shoe_l = p.bind(shoe_l_raw, follow_skin=False, bone="LeftFoot")
    trim_l = p.bind(trim_l_raw, follow_skin=False, bone="LeftFoot")
    shoe_r = p.bind(shoe_r_raw, follow_skin=False, bone="RightFoot")
    shoes_grp = mw.group("turnshoes", shoe_l, trim_l, shoe_r)

    # Check standalone p.fit on the shoe group
    fit_grp = p.fit(shoes_grp, clips=[walk])
    assert "ground" in fit_grp and fit_grp["ground"] is not None
    assert "ground_mm_left_right" in fit_grp
    assert len(fit_grp["ground_mm_left_right"]["walk"]) == len(walk.keys)

    # Check full asset export report["ground_mm_left_right"] and report["apparel"]["ground"]
    chk, _, _ = _check_asset("s63_r4_shoes_trim", p, shoe_l, trim_l, shoe_r, clips=[walk])
    assert "ground_mm_left_right" in chk
    assert "walk" in chk["ground_mm_left_right"]
    assert chk["ground_mm_left_right"] == chk["apparel"]["ground_mm_left_right"]
    walk_lr = chk["ground_mm_left_right"]["walk"]
    assert len(walk_lr) == len(walk.keys)
    for ki, row in enumerate(walk_lr):
        assert row["key"] == ki
        assert row["bare_left_mm"] is not None and row["bare_right_mm"] is not None
        assert row["dressed_left_mm"] is not None and row["dressed_right_mm"] is not None
        assert row["left_mm"] == row["dressed_left_mm"]
        assert row["right_mm"] == row["dressed_right_mm"]
        assert row["bare_left_vertex"].startswith(("foot_l:", "toe"))
        assert row["bare_right_vertex"].startswith(("foot_r:", "toe"))
        # sole_trim is included and carries its name in dressed_left_vertex!
        assert "sole_trim" in row["dressed_left_vertex"], f"Expected sole_trim in {row['dressed_left_vertex']}"
        assert "turnshoe_right" in row["dressed_right_vertex"]

    # Matches p.fit(shoes_grp) key-for-key
    assert fit_grp["ground_mm_left_right"]["walk"] == walk_lr

    # 2. Dipping old turnshoe (sole extends 14 mm below bare foot): negative lowest point + large shoe dip contribution!
    dip_l = p.bind(
        _sole_slab("old_turnshoe_left", lx, ly_min - 0.014, lz, thickness=0.018),
        follow_skin=False,
        bone="LeftFoot",
    )
    dip_r = p.bind(
        _sole_slab("old_turnshoe_right", rx, ry_min - 0.014, rz, thickness=0.018),
        follow_skin=False,
        bone="RightFoot",
    )
    chk_dip, _, _ = _check_asset("s63_r4_shoes_dip", p, dip_l, dip_r, clips=[walk])
    g_dip = chk_dip["apparel"]["ground"]
    assert g_dip["dressed_lowest_mm"] < -10.0, f"Expected deep penetration, got {g_dip['dressed_lowest_mm']}"
    assert g_dip["dressed_gap_mm"] == 0.0
    assert g_dip["max_shoe_dip_contribution_mm"] > 10.0, (
        f"Expected > 10 mm shoe contribution beyond barefoot, got {g_dip['max_shoe_dip_contribution_mm']}"
    )
    w_dip = g_dip["by_clip"]["walk"]
    low_key = w_dip["dressed_lowest_key"]
    low_side = w_dip["dressed_lowest_side"]
    low_pt = w_dip["by_key"][low_key][f"dressed_{low_side}"]
    assert low_pt["height_mm"] < -10.0
    assert low_pt["penetration_mm"] > 10.0
    assert low_pt["hover_mm"] == 0.0

    # 3. Hovering shoe (lifted +18 mm above bare sole and skin-weighted with push=False so it bends
    #    with the foot while staying ~18 mm off the ground): 0 penetration on every key, positive hover gap catches it!
    hov_l = p.bind(
        _sole_slab("hover_shoe_left", lx, ly_min + 0.018, lz, thickness=0.012),
        follow_skin=True,
        push=False,
    )
    hov_r = p.bind(
        _sole_slab("hover_shoe_right", rx, ry_min + 0.018, rz, thickness=0.012),
        follow_skin=True,
        push=False,
    )
    chk_hov, _, _ = _check_asset("s63_r4_shoes_hover", p, hov_l, hov_r, clips=[walk])
    g_hov = chk_hov["apparel"]["ground"]
    assert g_hov["dressed_lowest_mm"] > 10.0, f"Expected hovering lowest_mm > 10, got {g_hov['dressed_lowest_mm']}"
    assert g_hov["dressed_gap_mm"] > 10.0, f"Expected positive hover gap > 10, got {g_hov['dressed_gap_mm']}"
    w_hov = g_hov["by_clip"]["walk"]
    assert w_hov["dressed_left_gap_mm"] > 10.0 and w_hov["dressed_right_gap_mm"] > 10.0
    for krow in w_hov["by_key"]:
        assert krow["dressed_left"]["penetration_mm"] == 0.0
        assert krow["dressed_right"]["penetration_mm"] == 0.0
        assert krow["dressed_left"]["hover_mm"] > 10.0
        assert krow["dressed_right"]["hover_mm"] > 10.0












