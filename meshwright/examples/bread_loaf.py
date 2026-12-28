"""Crusty artisan sourdough bread loaf with blended dome, flat hearth base, asymmetric raised-ear baker's scores with paler rougher crumb, and fine top-down flour dusting."""

from __future__ import annotations

import math
import random

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)

    pal = mw.palette(
        {
            "crust": "#9c5926",
            "crumb": "#d3b588",
            "flour": "#efe5d2",
            "hearth": "#5a3316",
        }
    )

    mat_crust = mw.material("plaster", tint=pal.crust, wear=0.28, grime=0.20, seed=seed)
    mat_crumb = mw.material("plaster", tint=pal.crumb, wear=0.22, grime=0.26, seed=seed + 5)

    # Plump oval artisan batard loaf built from blended ellipsoids + flat hearth-bottom intersection.
    rx = 0.152 + rng.uniform(-0.004, 0.004)
    ry = 0.088 + rng.uniform(-0.003, 0.003)
    rz = 0.094 + rng.uniform(-0.003, 0.003)
    dome_cy = 0.056

    main_dome = mw.ellipsoid(rx, ry, rz).move(up=dome_cy)
    shoulder_l = mw.ellipsoid(rx * 0.56, ry * 0.78, rz * 0.85, blend=0.036).move(
        left=rx * 0.44, up=0.048
    )
    shoulder_r = shoulder_l.mirrored("left")

    # Intersect with a tall box whose bottom sits cleanly at y = 0 so the loaf rests flat on the hearth.
    hearth_clip = mw.rounded_box(rx * 3.0, 0.30, rz * 3.0, radius=0.009, blend=0.004).place(
        "bottom", at=mw.ORIGIN
    )

    # Three asymmetric diagonal baker's scores:
    # - A curved raised crust "ear" ridge blended along the back-left lip of each slash.
    # - A slanted tapered almond cavity subtracted beneath the ear so each cut opens asymmetrically.
    # - A paler, rougher blistered crumb mound nestled cleanly inside each opened score.
    score_yaw_deg = 28.0
    yaw_rad = math.radians(score_yaw_deg)
    # Unit vector perpendicular to the slash pointing toward the raised-ear side (-X, +Z)
    ear_nx = -math.cos(yaw_rad)
    ear_nz = math.sin(yaw_rad)

    ears: list[mw.BlobShape] = []
    slashes: list[mw.BlobShape] = []
    crumbs: list[mw.BlobShape] = []

    for x_off in (-0.070, 0.0, 0.070):
        jitter = rng.uniform(-0.0025, 0.0025)
        cx = x_off + jitter
        # Local crown height on the oval batard dome at cx
        u = min(0.92, abs(cx) / rx)
        crown_y = dome_cy + ry * math.sqrt(max(0.05, 1.0 - u * u))
        half_len = 0.054 if abs(x_off) < 0.01 else 0.046

        # 1. Raised crust ear along one edge (arched curved ridge peaking at center, tapering at tips)
        ex = cx + ear_nx * 0.011
        ez = ear_nz * 0.011
        dx_tip = math.sin(yaw_rad) * half_len * 0.82
        dz_tip = math.cos(yaw_rad) * half_len * 0.82
        ear_path = mw.path(
            (ex - dx_tip, crown_y - 0.018, ez - dz_tip),
            (ex, crown_y + 0.005, ez),
            (ex + dx_tip, crown_y - 0.018, ez + dz_tip),
        )
        ears.append(
            mw.capsule(ear_path, radius=0.0135, end_radius=0.0055, blend=0.011)
        )

        # 2. Asymmetric slanted almond cut undercutting the raised ear lip
        slash = (
            mw.ellipsoid(0.0145, 0.0145, half_len * 1.14, blend=0.002)
            .turn(30.0, about="front")   # tilt cut laterally under the raised ear
            .turn(score_yaw_deg, about="up")
            .move(left=cx - ear_nx * 0.003, up=crown_y + 0.001, front=-ear_nz * 0.003)
        )
        slashes.append(slash)

        # 3. Paler, rougher oven-spring crumb exposed inside the opened cut
        crumb = (
            mw.ellipsoid(0.0155, 0.012, half_len * 0.80, blend=0.005)
            .turn(22.0, about="front")
            .turn(score_yaw_deg, about="up")
            .move(left=cx - ear_nx * 0.0035, up=crown_y - 0.0145, front=-ear_nz * 0.0035)
        )
        crumbs.append(crumb)

    loaf_crust = (
        mw.blob(
            main_dome,
            shoulder_l,
            shoulder_r,
            ears,
            blend=0.036,
            intersect=[hearth_clip],
            intersect_blend=0.004,
            minus=slashes,
            minus_blend=0.002,
            detail=0.0046,
            budget=1450,
            noise=0.0022,
            noise_scale=0.038,
            noise_kind="smooth",
            material=mat_crust,
            crease=42.0,
            seed=seed,
            name="bread_loaf",
        )
        .place("bottom", at=mw.ORIGIN)
        .cover(
            pal.flour,
            kind="dust",
            facing="up",
            within=56.0,
            amount=0.40,
            soft=0.5,
            grain=0.024,
            seed=seed,
        )
        .stain(pal.hearth, from_ground=0.026, amount=0.52, seed=seed)
    )

    loaf_crumb = mw.blob(
        crumbs,
        blend=0.006,
        intersect=[hearth_clip],
        intersect_blend=0.004,
        detail=0.0048,
        budget=420,
        noise=0.0024,
        noise_scale=0.015,
        noise_kind="ridged",
        material=mat_crumb,
        crease=55.0,
        seed=seed + 5,
        name="loaf_crumb",
    )

    return mw.asset(
        "bread_loaf",
        loaf_crust,
        loaf_crumb,
        budget=2000,
        palette=pal,
        style="realistic",
        far="auto",
        far_budget=140,
    )
