"""Warty toad sitting on a subdivided woodland mushroom with blended limbs, splayed toes, surface-hugging cap spots, and morph-driven pulsing throat idle clip."""

from __future__ import annotations

import math
import random

import meshwright as mw

Vec3 = tuple[float, float, float]


def _v_add(a: Vec3, b: Vec3) -> Vec3:
    return (a[0] + b[0], a[1] + b[1], a[2] + b[2])


def _v_sub(a: Vec3, b: Vec3) -> Vec3:
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def _v_scale(a: Vec3, s: float) -> Vec3:
    return (a[0] * s, a[1] * s, a[2] * s)


def _v_dot(a: Vec3, b: Vec3) -> float:
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def _v_cross(a: Vec3, b: Vec3) -> Vec3:
    return (
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )


def _v_norm(a: Vec3) -> Vec3:
    ln = math.sqrt(_v_dot(a, a))
    if ln <= 1e-12:
        return (0.0, 1.0, 0.0)
    return (a[0] / ln, a[1] / ln, a[2] / ln)


def _catmull_clark_step(
    verts: list[Vec3],
    faces: list[list[int]],
    creased: set[tuple[int, int]],
) -> tuple[list[Vec3], list[list[int]], set[tuple[int, int]]]:
    """One exact Catmull-Clark step with infinite-sharpness creased edges (mirrors subdiv.rs)."""
    n_verts = len(verts)
    # 1. Face points
    face_pts: list[Vec3] = []
    for f in faces:
        sx = sy = sz = 0.0
        for vi in f:
            sx += verts[vi][0]
            sy += verts[vi][1]
            sz += verts[vi][2]
        inv = 1.0 / len(f)
        face_pts.append((sx * inv, sy * inv, sz * inv))

    # Build edge adjacency
    edge_faces: dict[tuple[int, int], list[int]] = {}
    vert_faces: list[list[int]] = [[] for _ in range(n_verts)]
    vert_edges: list[list[tuple[int, int]]] = [[] for _ in range(n_verts)]
    for fi, f in enumerate(faces):
        m = len(f)
        for k in range(m):
            a, b = f[k], f[(k + 1) % m]
            ek = (a, b) if a < b else (b, a)
            edge_faces.setdefault(ek, []).append(fi)
            vert_faces[a].append(fi)
    for ek in edge_faces:
        vert_edges[ek[0]].append(ek)
        vert_edges[ek[1]].append(ek)

    # 2. Edge points
    edge_pt_idx: dict[tuple[int, int], int] = {}
    new_verts: list[Vec3] = list(verts)
    face_pt_base = len(new_verts)
    new_verts.extend(face_pts)

    for ek, fis in edge_faces.items():
        pa, pb = verts[ek[0]], verts[ek[1]]
        if ek in creased or len(fis) != 2:
            ep = _v_scale(_v_add(pa, pb), 0.5)
        else:
            fp0 = face_pts[fis[0]]
            fp1 = face_pts[fis[1]]
            ep = _v_scale(_v_add(_v_add(pa, pb), _v_add(fp0, fp1)), 0.25)
        edge_pt_idx[ek] = len(new_verts)
        new_verts.append(ep)

    # 3. Updated original vertices
    for vi in range(n_verts):
        inc_creased = [ek for ek in vert_edges[vi] if ek in creased]
        if len(inc_creased) >= 3:
            # Corner: keep fixed
            new_verts[vi] = verts[vi]
        elif len(inc_creased) == 2:
            # Smooth crease curve rule: (6*V + P0 + P1) / 8
            p0 = verts[inc_creased[0][1] if inc_creased[0][0] == vi else inc_creased[0][0]]
            p1 = verts[inc_creased[1][1] if inc_creased[1][0] == vi else inc_creased[1][0]]
            new_verts[vi] = _v_scale(_v_add(_v_scale(verts[vi], 6.0), _v_add(p0, p1)), 0.125)
        else:
            n = len(vert_edges[vi])
            if n < 3:
                new_verts[vi] = verts[vi]
            else:
                f_avg = (0.0, 0.0, 0.0)
                for fi in vert_faces[vi]:
                    f_avg = _v_add(f_avg, face_pts[fi])
                f_avg = _v_scale(f_avg, 1.0 / len(vert_faces[vi]))

                r_avg = (0.0, 0.0, 0.0)
                for ek in vert_edges[vi]:
                    mid = _v_scale(_v_add(verts[ek[0]], verts[ek[1]]), 0.5)
                    r_avg = _v_add(r_avg, mid)
                r_avg = _v_scale(r_avg, 1.0 / n)

                new_verts[vi] = _v_scale(
                    _v_add(_v_add(f_avg, _v_scale(r_avg, 2.0)), _v_scale(verts[vi], n - 3.0)),
                    1.0 / n,
                )

    # 4. New quad faces & inherited creases
    new_faces: list[list[int]] = []
    new_creased: set[tuple[int, int]] = set()
    for fi, f in enumerate(faces):
        m = len(f)
        fp_id = face_pt_base + fi
        for k in range(m):
            v_cur = f[k]
            v_next = f[(k + 1) % m]
            v_prev = f[(k - 1) % m]
            ek_next = (v_cur, v_next) if v_cur < v_next else (v_next, v_cur)
            ek_prev = (v_prev, v_cur) if v_prev < v_cur else (v_cur, v_prev)
            ep_next = edge_pt_idx[ek_next]
            ep_prev = edge_pt_idx[ek_prev]
            new_faces.append([v_cur, ep_next, fp_id, ep_prev])
            if ek_next in creased:
                c = (v_cur, ep_next) if v_cur < ep_next else (ep_next, v_cur)
                new_creased.add(c)
            if ek_prev in creased:
                c = (v_cur, ep_prev) if v_cur < ep_prev else (ep_prev, v_cur)
                new_creased.add(c)

    return new_verts, new_faces, new_creased


def _project_down_onto_tris(
    x: float,
    z: float,
    tris: list[tuple[Vec3, Vec3, Vec3, Vec3]],
) -> tuple[Vec3, Vec3]:
    """Intersect vertical ray at (x, z) with upward-facing cap dome triangles."""
    best_y = -1e9
    best_pt: Vec3 | None = None
    best_n: Vec3 = (0.0, 1.0, 0.0)
    eps = 1e-6
    for a, b, c, n in tris:
        if n[1] <= 0.05:
            continue
        # 2D barycentric test in XZ plane
        v0x, v0z = b[0] - a[0], b[2] - a[2]
        v1x, v1z = c[0] - a[0], c[2] - a[2]
        v2x, v2z = x - a[0], z - a[2]
        denom = v0x * v1z - v1x * v0z
        if abs(denom) < 1e-12:
            continue
        inv_d = 1.0 / denom
        u = (v2x * v1z - v1x * v2z) * inv_d
        v = (v0x * v2z - v2x * v0z) * inv_d
        w = 1.0 - u - v
        if u >= -eps and v >= -eps and w >= -eps:
            hy = w * a[1] + u * b[1] + v * c[1]
            if hy > best_y:
                best_y = hy
                best_pt = (x, hy, z)
                best_n = n
    if best_pt is not None:
        return best_pt, best_n

    # Fallback: nearest centroid in XZ among upward triangles
    best_d2 = 1e9
    for a, b, c, n in tris:
        if n[1] <= 0.05:
            continue
        cx = (a[0] + b[0] + c[0]) / 3.0
        cy = (a[1] + b[1] + c[1]) / 3.0
        cz = (a[2] + b[2] + c[2]) / 3.0
        d2 = (cx - x) ** 2 + (cz - z) ** 2
        if d2 < best_d2:
            best_d2 = d2
            best_pt = (cx, cy, cz)
            best_n = n
    return best_pt or (x, 0.16, z), best_n


def _build_mushroom_cap_cage(
    cap_y: float,
    cap_r: float,
    cap_h: float,
    rng: random.Random,
    material: mw.Material,
) -> tuple[mw.Part, list[tuple[Vec3, Vec3, Vec3, Vec3]]]:
    """Build an 8-sided low-poly quad cage for the mushroom cap, subdivided 2 levels, plus its exact dome triangles."""
    sides = 8
    verts: list[Vec3] = []

    ring_specs = [
        (cap_r * 0.42, cap_y - cap_h * 0.08, 0.000),  # ring 0: inner underside around gills
        (cap_r * 1.00, cap_y, 0.007),                  # ring 1: crisp bottom overhang rim
        (cap_r * 0.90, cap_y + cap_h * 0.56, 0.006),   # ring 2: broad dome shoulder
        (cap_r * 0.44, cap_y + cap_h * 1.00, 0.004),   # ring 3: gently domed top crown
    ]
    for ri, (rad, y_base, wob) in enumerate(ring_specs):
        for k in range(sides):
            ang = (k + 0.5) * (2.0 * math.pi / sides)
            r_j = rad + (rng.uniform(-wob, wob) if wob > 0.0 else 0.0)
            y_j = y_base + (rng.uniform(-wob * 0.45, wob * 0.45) if ri == 2 else 0.0)
            verts.append((math.sin(ang) * r_j, y_j, math.cos(ang) * r_j))

    faces: list[list[int]] = []
    for r in range(3):
        b0 = r * sides
        b1 = (r + 1) * sides
        for k in range(sides):
            k1 = (k + 1) % sides
            faces.append([b0 + k, b0 + k1, b1 + k1, b1 + k])

    # Top crown n-gon (outward +Y) & bottom inner recess n-gon (outward -Y)
    faces.append([3 * sides + k for k in range(sides)])
    faces.append([sides - 1 - k for k in range(sides)])

    cap_part = mw.cage(verts, faces, material=material, name="mushroom_cap").subdivide_smooth(
        levels=2,
        crease={"bottom": 1.0},
        crease_deg=45.0,
    )

    # Mirror the exact 2-level Catmull-Clark surface so cap spots and toes conform to < 1 mm!
    # Under crease={"bottom": 1.0}, edges along ring 0 and ring 1 (boundary of underside faces) are creased.
    creased: set[tuple[int, int]] = set()
    for ring_idx in (0, 1):
        base = ring_idx * sides
        for k in range(sides):
            a = base + k
            b = base + (k + 1) % sides
            creased.add((a, b) if a < b else (b, a))

    sv, sf, sc = verts, faces, creased
    for _ in range(2):
        sv, sf, sc = _catmull_clark_step(sv, sf, sc)

    # Triangulate quads and collect upward-facing dome triangles with smooth normals
    dome_tris: list[tuple[Vec3, Vec3, Vec3, Vec3]] = []
    for f in sf:
        v0 = sv[f[0]]
        for k in range(1, len(f) - 1):
            va, vb, vc = v0, sv[f[k]], sv[f[k + 1]]
            n = _v_norm(_v_cross(_v_sub(vb, va), _v_sub(vc, va)))
            dome_tris.append((va, vb, vc, n))

    return cap_part, dome_tris


def _build_conforming_cap_spot(
    center_x: float,
    center_z: float,
    radius: float,
    cap_tris: list[tuple[Vec3, Vec3, Vec3, Vec3]],
    rng: random.Random,
    material: mw.Material,
    name: str,
) -> mw.Part:
    """Build a closed curved fly-agaric wart patch directly on the cap dome (all verts <= 2.4 mm off cap)."""
    sides = 16
    p_c, n_c = _project_down_onto_tris(center_x, center_z, cap_tris)

    # Orthonormal tangent frame on the cap surface at spot center
    ref = (1.0, 0.0, 0.0) if abs(n_c[0]) < 0.85 else (0.0, 0.0, 1.0)
    t1 = _v_norm(_v_cross(n_c, ref))
    t2 = _v_norm(_v_cross(n_c, t1))

    phase = rng.uniform(0.0, math.tau)
    ecc = rng.uniform(0.87, 1.13)
    rim_h = -0.0006      # outer rim tucked 0.6 mm cleanly inside the red cap (zero plate overhang)
    mid_h = 0.0018       # gently raised mid-ring following the cap's exact curve
    crown_h = 0.0023     # soft peak 2.3 mm above dome
    bot_h = -0.0008      # underside center follows the dome curve 0.8 mm inside

    verts: list[Vec3] = []
    # Ring 0 (0..sides-1): outer rim on cap
    # Ring 1 (sides..2*sides-1): raised inner ring following cap curve
    for r_frac, h_off in ((1.0, rim_h), (0.55, mid_h)):
        for k in range(sides):
            ang = k * (math.tau / sides)
            wob = 1.0 + 0.08 * math.sin(2.0 * ang + phase) + 0.04 * math.cos(3.0 * ang - phase)
            dx = math.cos(ang) * radius * r_frac * wob * ecc
            dz = math.sin(ang) * radius * r_frac * wob / ecc
            q = _v_add(p_c, _v_add(_v_scale(t1, dx), _v_scale(t2, dz)))
            p_s, n_s = _project_down_onto_tris(q[0], q[2], cap_tris)
            verts.append(_v_add(p_s, _v_scale(n_s, h_off)))

    top_center_idx = len(verts)
    verts.append(_v_add(p_c, _v_scale(n_c, crown_h)))
    bot_center_idx = len(verts)
    verts.append(_v_add(p_c, _v_scale(n_c, bot_h)))

    e1 = _v_sub(verts[1], verts[0])
    e2 = _v_sub(verts[sides], verts[0])
    flip = _v_dot(_v_cross(e1, e2), n_c) < 0.0

    faces: list[list[int]] = []
    for k in range(sides):
        k1 = (k + 1) % sides
        if not flip:
            faces.append([k, k1, sides + k1, sides + k])
            faces.append([sides + k, sides + k1, top_center_idx])
            faces.append([k1, k, bot_center_idx])
        else:
            faces.append([k1, k, sides + k, sides + k1])
            faces.append([sides + k1, sides + k, top_center_idx])
            faces.append([k, k1, bot_center_idx])

    return mw.cage(verts, faces, material=material, name=name).smooth(28)


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)

    pal = mw.palette(
        {
            "toad_skin": "#5b6b3a",
            "toad_eye": "#d89c2e",
            "toad_pupil": "#282420",
            "cap_red": "#b5422e",
            "cap_spot": "#e2d6bc",
            "stem_cream": "#d5c8aa",
            "gill_tan": "#b79e78",
            "moss_soil": "#4d4332",
        }
    )

    mat_skin = mw.material("plaster", tint=pal.toad_skin, wear=0.22, grime=0.24, seed=seed)
    mat_eye = mw.material("glazed_ceramic", tint=pal.toad_eye, wear=0.04, grime=0.0, seed=seed)
    mat_pupil = mw.material("glazed_ceramic", tint=pal.toad_pupil, wear=0.0, grime=0.0, seed=seed)
    mat_cap = mw.material("terracotta", tint=pal.cap_red, wear=0.18, grime=0.16, seed=seed)
    mat_spot = mw.material("plaster", tint=pal.cap_spot, wear=0.08, grime=0.05, seed=seed)
    mat_stem = mw.material("plaster", tint=pal.stem_cream, wear=0.12, grime=0.20, seed=seed)
    mat_gill = mw.material("linen", tint=pal.gill_tan, wear=0.10, grime=0.18, seed=seed)

    # 1. Woodland mushroom (grounded at y = 0, subdivided cap from low-poly quad cage).
    stem_h = 0.145
    stem = (
        mw.lathe(
            [
                (0.052, 0.000),
                (0.058, 0.022),
                (0.045, 0.058),
                (0.036, 0.098),
                (0.042, 0.128),
                (0.052, stem_h),
            ],
            sides=16,
            smooth=True,
            material=mat_stem,
            name="mushroom_stem",
        )
        .smooth(50)
        .place("bottom", at=mw.ORIGIN)
        .stain(pal.moss_soil, from_ground=0.045, amount=0.55, seed=seed)
    )

    gills = (
        mw.cage(0.22, 0.026, 0.22, divisions=(1, 1, 1), taper=0.88, material=mat_gill, name="mushroom_gills")
        .subdivide_smooth(levels=2, crease={"bottom": 1.0, "top": 1.0})
        .place("bottom", at=(0.0, 0.118, 0.0))
        .outline(None)
    )

    cap_y = 0.132
    cap_r = 0.162
    cap_h = 0.072
    cap, cap_tris = _build_mushroom_cap_cage(cap_y, cap_r, cap_h, rng, mat_cap)
    cap_top_y = cap.bounds[1].y

    def cap_surf_y(x: float, z: float) -> float:
        p, _ = _project_down_onto_tris(x, z, cap_tris)
        return p[1]

    # Low raised fly-agaric cap spots that hug the exact subdivided cap curvature (<= 2.5 mm off surface).
    # Placed around the outer flanks & rim, clear of the toad's seated body and feet.
    spot_specs = [
        (0.04, 0.78, 0.017),   # front rim below throat
        (0.62, 0.76, 0.019),   # front-left flank
        (1.30, 0.77, 0.021),   # left shoulder
        (2.08, 0.74, 0.018),   # back-left
        (2.85, 0.72, 0.020),   # back center-left
        (3.55, 0.74, 0.019),   # back center-right
        (4.32, 0.77, 0.021),   # right shoulder
        (5.05, 0.76, 0.018),   # front-right flank
        (5.68, 0.79, 0.015),   # front-right lower rim
    ]
    spot_parts: list[mw.Part] = []
    for idx, (ang, r_frac, sr) in enumerate(spot_specs):
        a = ang + rng.uniform(-0.07, 0.07)
        ring_rad = cap_r * (r_frac + rng.uniform(-0.02, 0.02))
        sx = math.sin(a) * ring_rad
        sz = math.cos(a) * ring_rad
        spot_parts.append(
            _build_conforming_cap_spot(sx, sz, sr, cap_tris, rng, mat_spot, f"spot_{idx}")
        )
    cap_spots = mw.merge("cap_spots", *spot_parts).smooth(28).detail("mid").outline(None)

    # 2. Toad skeleton (torso root -> head -> vocal sac throat).
    seat_y = cap_top_y - 0.007  # seat toad firmly into dome crown
    torso_b = mw.bone("torso", (0.0, seat_y + 0.044, -0.022), (0.0, seat_y + 0.064, 0.028))
    head_b = mw.bone("head", torso_b.tail, (0.0, seat_y + 0.080, 0.082), parent=torso_b)
    throat_b = mw.bone(
        "throat",
        (0.0, seat_y + 0.056, 0.044),
        (0.0, seat_y + 0.026, 0.072),
        parent=head_b,
    )
    rig = mw.skeleton("toad_rig", torso_b, head_b, throat_b, root=torso_b)

    # 3. Seamless blended toad body (ellipsoids + capsules + spheres + warty skin bumps).
    body_core = (
        mw.ellipsoid(0.056, 0.042, 0.068)
        .turn(-18.0, about="left")
        .move(up=seat_y + 0.046, back=0.008)
        .displace(0.0022, scale=0.022, kind="smooth", seed=seed + 11)
        .on(torso_b)
    )
    rump = (
        mw.ellipsoid(0.048, 0.032, 0.042)
        .move(up=seat_y + 0.028, back=0.048)
        .on(torso_b)
    )
    head_shape = (
        mw.ellipsoid(0.046, 0.030, 0.044, blend=0.018)
        .move(up=seat_y + 0.068, front=0.046)
        .on(head_b)
    )
    snout = (
        mw.ellipsoid(0.034, 0.020, 0.026, blend=0.014)
        .move(up=seat_y + 0.062, front=0.076)
        .on(head_b)
    )
    throat_sac = (
        mw.ellipsoid(0.033, 0.024, 0.029, blend=0.013)
        .move(up=seat_y + 0.038, front=0.060)
        .on(throat_b)
    )

    # Raised eye brow turrets (left + mirrored right)
    brow_l = (
        mw.sphere(0.019, blend=0.009)
        .move(left=0.027, up=seat_y + 0.094, front=0.054)
        .on(head_b)
    )
    brow_r = brow_l.mirrored("left")

    # Folded muscular hind legs + rounded foot pads & splayed webbed toes hugging the mushroom cap
    thigh_l = mw.capsule(
        (0.042, seat_y + 0.034, -0.042),
        (0.070, seat_y + 0.030, 0.004),
        radius=0.022,
        end_radius=0.018,
        blend=0.014,
        bone=torso_b,
    )
    shank_l = mw.capsule(
        (0.070, seat_y + 0.030, 0.004),
        (0.056, cap_surf_y(0.056, -0.042) + 0.010, -0.042),
        radius=0.016,
        end_radius=0.012,
        blend=0.010,
        bone=torso_b,
    )
    hf_x, hf_z = 0.074, 0.002
    hf_y = cap_surf_y(hf_x, hf_z) + 0.006
    hind_foot_l = mw.capsule(
        (0.056, cap_surf_y(0.056, -0.042) + 0.010, -0.042),
        (hf_x, hf_y, hf_z),
        radius=0.011,
        end_radius=0.0095,
        blend=0.007,
        bone=torso_b,
    )
    hind_pad_l = (
        mw.ellipsoid(0.013, 0.007, 0.014, blend=0.006)
        .move(left=hf_x, up=hf_y, front=hf_z)
        .on(torso_b)
    )
    hind_toe_targets_l = [
        (0.088, 0.028),   # inner-front splayed hind toe
        (0.098, 0.012),   # middle splayed hind toe
        (0.092, -0.010),  # outer splayed hind toe
    ]
    hind_toes_l = [
        mw.capsule(
            (hf_x, hf_y, hf_z),
            (tx, cap_surf_y(tx, tz) + 0.0045, tz),
            radius=0.0068,
            end_radius=0.0048,
            blend=0.004,
            bone=torso_b,
        )
        for tx, tz in hind_toe_targets_l
    ]

    # Sturdy front arms ending in rounded flattened palm pads + 3 splayed toes resting on the cap
    fp_x, fp_z = 0.050, 0.068
    fp_y = cap_surf_y(fp_x, fp_z) + 0.0065
    arm_path_l = mw.path(
        (0.040, seat_y + 0.050, 0.036),
        (0.058, seat_y + 0.030, 0.050),
        (fp_x, fp_y + 0.003, fp_z),
    )
    arm_l = mw.capsule(
        arm_path_l,
        radius=0.015,
        end_radius=0.011,
        blend=0.010,
        bone=torso_b,
    )
    front_pad_l = (
        mw.ellipsoid(0.0135, 0.0075, 0.0125, blend=0.006)
        .move(left=fp_x, up=fp_y, front=fp_z)
        .on(torso_b)
    )
    front_toe_targets_l = [
        (0.038, 0.090),   # inward-front toe
        (0.056, 0.094),   # center-front toe
        (0.072, 0.084),   # outward-splayed toe
    ]
    front_toes_l = [
        mw.capsule(
            (fp_x, fp_y, fp_z),
            (tx, cap_surf_y(tx, tz) + 0.0045, tz),
            radius=0.0068,
            end_radius=0.0048,
            blend=0.004,
            bone=torso_b,
        )
        for tx, tz in front_toe_targets_l
    ]

    limbs: list[mw.BlobShape] = [
        thigh_l,
        thigh_l.mirrored("left"),
        shank_l,
        shank_l.mirrored("left"),
        hind_foot_l,
        hind_foot_l.mirrored("left"),
        hind_pad_l,
        hind_pad_l.mirrored("left"),
        arm_l,
        arm_l.mirrored("left"),
        front_pad_l,
        front_pad_l.mirrored("left"),
    ]
    for t in hind_toes_l:
        limbs.append(t)
        limbs.append(t.mirrored("left"))
    for t in front_toes_l:
        limbs.append(t)
        limbs.append(t.mirrored("left"))

    # Parotoid glands behind eyes + scattered dorsal warts
    gland_l = (
        mw.ellipsoid(0.012, 0.009, 0.018, blend=0.006)
        .turn(-14.0, about="left")
        .move(left=0.034, up=seat_y + 0.082, front=0.022)
        .on(torso_b)
    )
    wart_coords = [
        (0.000, 0.086, -0.006, 0.011),
        (0.024, 0.078, -0.024, 0.010),
        (-0.024, 0.077, -0.020, 0.010),
        (0.016, 0.066, -0.052, 0.010),
        (-0.017, 0.064, -0.048, 0.010),
        (0.046, 0.058, -0.016, 0.009),
        (-0.046, 0.058, -0.018, 0.009),
        (0.002, 0.082, 0.018, 0.009),
        (0.058, 0.046, -0.024, 0.008),
        (-0.058, 0.046, -0.024, 0.008),
    ]
    warts = [gland_l, gland_l.mirrored("left")]
    for wx, wy, wz, wr in wart_coords:
        warts.append(
            mw.sphere(wr + rng.uniform(-0.001, 0.001), blend=0.004)
            .move(left=wx, up=seat_y + wy, front=wz)
            .on(torso_b)
        )

    # Subtle mouth smile groove carved neatly along front snout lip
    mouth_cut = mw.capsule(
        mw.path(
            (-0.028, seat_y + 0.054, 0.084),
            (0.000, seat_y + 0.052, 0.098),
            (0.028, seat_y + 0.054, 0.084),
        ),
        radius=0.0032,
        blend=0.002,
    )

    toad_body = mw.blob(
        body_core,
        rump,
        head_shape,
        snout,
        throat_sac,
        brow_l,
        brow_r,
        limbs,
        warts,
        blend=0.014,
        minus=[mouth_cut],
        minus_blend=0.002,
        detail=0.0056,
        budget=1800,
        material=mat_skin,
        crease=65.0,
        seed=seed,
        name="toad_body",
    ).morph(
        "throat_swell",
        scale=(2.05, 1.85, 2.95),
        at=(0.0, seat_y + 0.030, 0.064),
        radius=0.040,
    )

    # 4. Expressive glossy amber eyes + horizontal toad pupils mounted rigidly on head bone.
    def _eye_pair(side: str, sign: float) -> list[mw.Part]:
        eye_pos = (sign * 0.030, seat_y + 0.096, 0.0645)
        eyeball = (
            mw.blob(
                mw.sphere(0.0135),
                detail=0.0045,
                budget=120,
                material=mat_eye,
                crease=65.0,
                name=f"eye_{side}",
            )
            .place("center", at=eye_pos)
            .on(head_b)
        )
        pupil = (
            mw.blob(
                mw.ellipsoid(0.0046, 0.0036, 0.0048),
                detail=0.0032,
                budget=64,
                material=mat_pupil,
                crease=65.0,
                name=f"pupil_{side}",
            )
            .turn(sign * 34.0, about="up")
            .place("center", at=(sign * 0.0355, seat_y + 0.0965, 0.0730))
            .outline(None)
            .on(head_b)
        )
        return [eyeball, pupil]

    eyes = mw.group("eyes", _eye_pair("l", 1.0), _eye_pair("r", -1.0))

    # 5. Idle clip: rhythmic vocal-sac swelling driven by the throat_swell morph + subtle breath nod.
    idle_clip = mw.clip(
        "idle",
        1.4,
        {
            0.00: mw.pose(),
            0.35: mw.pose(
                throat=("right", -8.0),
                head=("right", 2.0),
                torso=mw.Point(0.0, 0.0015, 0.0),
            ),
            0.70: mw.pose(throat=("right", -1.5), head=("right", 0.3)),
            1.05: mw.pose(
                throat=("right", -9.0),
                head=("right", 2.5),
                torso=mw.Point(0.0, 0.002, 0.0),
            ),
        },
        morphs={
            "throat_swell": [
                (0.00, 0.0),
                (0.35, 1.0),
                (0.70, 0.12),
                (1.05, 1.0),
                (1.40, 0.0),
            ]
        },
        loop=True,
    )

    mushroom = mw.group("mushroom", stem, gills, cap, cap_spots)
    return mw.asset(
        "toad",
        rig,
        mushroom,
        toad_body,
        eyes,
        budget=8000,
        palette=pal,
        style="realistic",
        clips=[idle_clip],
    )
