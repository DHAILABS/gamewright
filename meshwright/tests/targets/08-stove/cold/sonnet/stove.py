"""Cast-iron schoolroom wood stove on a brick hearth."""

import math

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette("palette.json")
    rng = mw.Random(seed)

    # materials
    # True metal: cast_iron keeps its natural colour (the palette's iron is too dark to tint a
    # metal, metal_tint) and carries an iron-coloured blacking film that leaves metal showing.
    iron = mw.material("cast_iron", coating="soot", coating_tint=pal.iron, wear=1.0, grime=0.4)
    # rust only goes on thin seams modelled in the crevices
    rust = mw.material("cast_iron", coating="rust", wear=0.96, grime=0.3)
    # smoke stains: a feathery outer layer and a dense matte core
    soot_thin = mw.material("plaster", tint=pal.iron, coating="soot", coating_tint=pal.soot,
                            wear=0.85, grime=0.2, scale=0.12)
    soot_heavy = mw.material("plaster", tint=pal.soot, coating="soot", coating_tint=pal.soot,
                             wear=1.0, grime=0.2, scale=0.3)
    brass_bright = mw.material("brass", tint=pal.brass, wear=0.0, grime=0.0)
    # tarnish is a patchy brown film: a crevice deposit leaves an open round rail bright
    brass_worn = mw.material("brass", tint=pal.brass, coating="paint", coating_tint=pal.floor_dirt,
                             wear=0.82, grime=0.4, scale=0.4)
    brass_dull = mw.material("brass", tint=pal.brass, coating="paint", coating_tint=pal.floor_dirt,
                             wear=0.28, grime=0.7, scale=0.4)
    mortar = mw.material("plaster", tint=pal.mortar, grime=0.25)

    def brick_mat(tint, low):
        if low:
            return mw.material("granite", tint=tint, coating="soot", coating_tint=pal.floor_dirt,
                               wear=0.65, grime=0.55, scale=0.5)
        return mw.material("granite", tint=tint, coating="soot", coating_tint=pal.floor_dirt,
                           wear=0.15, grime=0.25, scale=0.5)

    # ---------------- hearth ----------------
    hw, hd, hh = 1.0, 0.9, 0.12
    joint = 0.01
    low_h = 0.050
    top_h = hh - low_h - joint
    core = mw.box(hw - 0.012, hh - 0.004, hd - 0.012, color=pal.mortar,
                  name="mortar_bed").material(mortar).place("bottom", at=mw.ORIGIN)

    groups = {(t, low): [] for t in (0, 1) for low in (False, True)}

    def brick(x0, x1, z0, z1, y0, h, low):
        t = 1 if rng.pick([0, 0, 1]) else 0
        b = mw.box(x1 - x0, h, z1 - z0, color=pal.brick)
        groups[(t, low)].append(b.place("bottom", at=mw.Point((x0 + x1) / 2, y0, (z0 + z1) / 2)))

    def split(a, b, n, offset=False):
        step = (b - a + joint) / n
        edges = [a + i * step for i in range(n + 1)]
        if offset:
            edges = [a] + [a + (i + 0.5) * step for i in range(n)] + [b + joint]
        return [(edges[i], edges[i + 1] - joint) for i in range(len(edges) - 1)]

    # lower course: ring of bricks round the edge
    bw = 0.1025
    for x0, x1 in split(-hw / 2, hw / 2, 4):
        brick(x0, x1, hd / 2 - bw, hd / 2, 0.0, low_h, True)
        brick(x0, x1, -hd / 2, -hd / 2 + bw, 0.0, low_h, True)
    for z0, z1 in split(-hd / 2 + bw + joint, hd / 2 - bw - joint, 3):
        brick(-hw / 2, -hw / 2 + bw, z0, z1, 0.0, low_h, True)
        brick(hw / 2 - bw, hw / 2, z0, z1, 0.0, low_h, True)
    # top course: paving in running bond
    for r, (z0, z1) in enumerate(split(-hd / 2, hd / 2, 8)):
        for x0, x1 in split(-hw / 2, hw / 2, 4, offset=bool(r % 2)):
            brick(x0, x1, z0, z1, low_h + joint, top_h, False)

    bricks = []
    for (t, low), items in groups.items():
        tint = pal.brick_dark if t else pal.brick
        name = f"bricks_{'low' if low else 'top'}_{'dark' if t else 'red'}"
        bricks.append(mw.merge(name, [b.named(f"{name}_{i}") for i, b in enumerate(items)])
                      .material(brick_mat(tint, low)))

    # ---------------- stove body ----------------
    zc = -0.10                     # stove centre, set back on the hearth
    W, D = 0.60, 0.50
    leg_h = 0.12
    y0 = hh + leg_h                # underside of body
    zf = zc + D / 2                # front face
    zback = zc - D / 2
    front_t = 0.012
    shell_t = 0.014

    legs = []
    for sx, lx in ((1, "left"), (-1, "right")):
        for sz, lz in ((1, "front"), (-1, "back")):
            x, z = sx * 0.24, zc + sz * 0.19
            foot = mw.box(0.072, 0.022, 0.072, bevel=0.007, color=pal.iron).place(
                "bottom", at=mw.Point(x + sx * 0.012, hh, z + sz * 0.012))
            shank = mw.rod((x + sx * 0.012, hh + 0.018, z + sz * 0.012), (x, y0 - 0.035, z),
                           0.022, sides=8, color=pal.iron)
            knee = mw.box(0.062, 0.045, 0.062, taper=1.4, color=pal.iron).place(
                "top", at=mw.Point(x, y0, z))
            legs.append(mw.merge(f"leg_{lz}_{lx}", foot.named("f"), shank.named("s"),
                                 knee.named("k")).material(iron))

    def slab(name, w, h, d, y, mat, bevel=0.0):
        return mw.box(w, h, d, color=pal.iron, bevel=bevel, name=name).place(
            "bottom", at=mw.Point(0, y, zc)).material(mat)

    # ---------------- firebox ----------------
    dw, dh = 0.36, 0.34
    dyc = y0 + 0.335
    ow, oh = 0.29, 0.27            # firebox mouth
    by0, bh = y0 + 0.030, 0.620

    shell = mw.box(W, bh, D - front_t, wall=shell_t, open="front", color=pal.iron,
                   name="shell").place("bottom_back", at=mw.Point(0, by0, zback))
    face = mw.wall((-W / 2, by0, zf - front_t / 2), (W / 2, by0, zf - front_t / 2),
                   height=bh, thickness=front_t, color=pal.iron, name="face",
                   openings=[mw.opening(W / 2, ow, oh, sill=dyc - oh / 2 - by0, name="mouth")])
    body = mw.merge("body", shell, face).material(iron)

    # sooty lining, grate, ash and two charred logs inside
    lw = W - 2 * shell_t - 0.002
    ld = D - front_t - shell_t
    liner = mw.box(lw, bh - 2 * shell_t - 0.002, ld, wall=0.004, open="front", color=pal.soot,
                   name="firebox_lining").place(
        "bottom_front", at=mw.Point(0, by0 + shell_t, zf - front_t)).material(soot_heavy)
    gry = dyc - oh / 2 - 0.012
    grate = mw.merge(
        "fire_grate",
        [mw.rod((-lw / 2 + 0.002, gry, zf - 0.04 - i * 0.07), (lw / 2 - 0.002, gry, zf - 0.04 - i * 0.07),
                0.008, sides=4, color=pal.iron, name=f"grate_{i}") for i in range(5)],
    ).material(iron)
    logs = mw.merge(
        "charred_logs",
        mw.rod((-0.12, gry + 0.034, zf - 0.07), (0.11, gry + 0.034, zf - 0.13), 0.028, sides=7,
               color=pal.soot, name="log_a"),
        mw.rod((-0.10, gry + 0.032, zf - 0.17), (0.12, gry + 0.032, zf - 0.09), 0.026, sides=7,
               color=pal.soot, name="log_b").move(up=0.042),
    ).material(mw.material("bark", tint=pal.soot, coating="soot", coating_tint=pal.soot, wear=0.7))

    base_mould = slab("base_moulding", 0.63, 0.030, 0.53, y0, iron, 0.008)
    neck = slab("top_bead", 0.622, 0.018, 0.522, y0 + 0.650, iron, 0.006)
    top = slab("top_plate", 0.656, 0.032, 0.556, y0 + 0.668, iron, 0.012)
    ytop = y0 + 0.70

    # frame round the mouth, with the same opening
    sw, sh = 0.45, 0.43
    st = 0.010
    sy0 = dyc - sh / 2
    surround = mw.wall((-sw / 2, sy0, zf + st / 2), (sw / 2, sy0, zf + st / 2), height=sh,
                       thickness=st, color=pal.iron, name="door_surround",
                       openings=[mw.opening(sw / 2, ow, oh, sill=dyc - oh / 2 - sy0, name="mouth")]
                       ).material(soot_thin)
    zs = zf + st
    dt = 0.022
    panel = mw.box(dw, dh, dt, bevel=0.006, color=pal.iron, name="door_panel").place(
        "back", at=mw.Point(0, dyc, zs)).material(iron)
    zd = zs + dt

    def bx(name, w, h, d, x, y, z, mat):
        return mw.box(w, h, d, color=pal.iron, name=name).place(
            "back", at=mw.Point(x, y, z)).material(mat)

    # ---------------- smoke stains ----------------
    def plate(name, pts, z, depth, mat):
        """Irregular flat stain on a front-facing surface; pts are absolute (x, y)."""
        xs, ys = [p[0] for p in pts], [p[1] for p in pts]
        cx, cy = (min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2
        return mw.extrude([(x - cx, y - cy) for x, y in pts], depth, color=pal.soot,
                          name=name).place("back", at=mw.Point(cx, cy, z)).material(mat)

    stop = sy0 + sh
    lim = y0 + 0.650
    plume_outer = plate("soot_plume", [
        (-0.255, stop), (0.250, stop), (0.236, stop + 0.012), (0.190, stop + 0.017),
        (0.165, lim), (0.090, lim - 0.004), (0.040, lim), (-0.070, lim), (-0.120, lim - 0.006),
        (-0.185, lim), (-0.205, stop + 0.020), (-0.245, stop + 0.013)], zf, 0.0016, soot_thin)
    plume_core = plate("soot_plume_core", [
        (-0.165, stop), (0.150, stop), (0.118, stop + 0.014), (0.075, stop + 0.012),
        (0.045, lim - 0.002), (-0.015, stop + 0.022), (-0.060, lim - 0.003),
        (-0.100, stop + 0.015), (-0.140, stop + 0.018)], zf + 0.0016, 0.0012, soot_heavy)
    licks = []
    for s, side in ((1, "left"), (-1, "right")):
        e = s * sw / 2
        licks.append(plate(f"soot_lick_{side}", [
            (e, dyc - 0.11), (e + s * 0.016, dyc - 0.05), (e + s * 0.011, dyc + 0.01),
            (e + s * 0.034, dyc + 0.08), (e + s * 0.024, dyc + 0.13), (e + s * 0.048, dyc + 0.19),
            (e + s * 0.030, stop), (e, stop)], zf, 0.0016, soot_thin))

    # black tongues across the head of the frame and door
    head = plate("soot_door_head", [
        (-0.145, dyc + oh / 2 + 0.036), (0.145, dyc + oh / 2 + 0.036), (0.176, dyc + 0.182),
        (0.200, stop - 0.008), (0.120, stop), (-0.130, stop), (-0.205, stop - 0.012),
        (-0.172, dyc + 0.185)], zs, 0.0014, soot_heavy)
    door_soot = plate("soot_on_door", [
        (-0.168, dyc + 0.163), (-0.170, dyc + 0.142), (-0.120, dyc + 0.150), (-0.080, dyc + 0.138),
        (-0.030, dyc + 0.152), (0.020, dyc + 0.139), (0.060, dyc + 0.154), (0.115, dyc + 0.142),
        (0.168, dyc + 0.148), (0.168, dyc + 0.163)], zd, 0.0012, soot_heavy)

    # ---------------- door furniture ----------------
    gw, gh = 0.23, 0.12
    gy = dyc - 0.07
    recess = bx("grille_shadow", gw, gh, 0.002, 0, gy, zd, soot_heavy)
    frame = [
        bx("gf_top", gw + 0.03, 0.015, 0.013, 0, gy + gh / 2 + 0.0075, zd, iron),
        bx("gf_bot", gw + 0.03, 0.015, 0.013, 0, gy - gh / 2 - 0.0075, zd, iron),
        bx("gf_l", 0.015, gh, 0.013, gw / 2 + 0.0075, gy, zd, iron),
        bx("gf_r", 0.015, gh, 0.013, -gw / 2 - 0.0075, gy, zd, iron),
    ]
    bars = [bx(f"bar_{i}", 0.012, gh, 0.010, -gw / 2 + (i + 1) * gw / 7, gy, zd, iron) for i in range(6)]
    cross = bx("bar_cross", gw, 0.010, 0.012, 0, gy, zd, iron)
    grille = mw.merge("door_grille", frame, bars, cross).material(iron)

    moulding = mw.merge(
        "door_moulding",
        bx("m_top", 0.25, 0.012, 0.007, 0.025, dyc + 0.124, zd, iron),
        bx("m_bot", 0.25, 0.012, 0.007, 0.025, dyc + 0.040, zd, iron),
        bx("m_l", 0.012, 0.072, 0.007, 0.144, dyc + 0.082, zd, iron),
        bx("m_r", 0.012, 0.072, 0.007, -0.094, dyc + 0.082, zd, iron),
    ).material(iron)

    kx, ky = -0.138, dyc + 0.045
    rose = mw.cylinder(0.022, 0.006, sides=12, color=pal.brass, name="knob_rose").turn(
        90, about="left").place("back", at=mw.Point(kx, ky, zd)).material(brass_worn)
    knob = mw.lathe([(0.009, 0.0), (0.008, 0.016), (0.019, 0.022), (0.023, 0.033),
                     (0.018, 0.043), (0.006, 0.048)], sides=12, color=pal.brass,
                    name="knob").turn(90, about="left").place(
        "back", at=mw.Point(kx, ky, zd + 0.005)).material(brass_bright).smooth(50)

    # latch: a bar on the door drops in front of a keeper standing on the frame
    keep_x0, keep_x1 = -0.216, -0.186
    latch = mw.merge(
        "latch_catch",
        mw.box(keep_x1 - keep_x0, 0.042, zd - zs, color=pal.iron, name="keeper_post").place(
            "back", at=mw.Point((keep_x0 + keep_x1) / 2, ky, zs)),
        mw.box(0.010, 0.042, 0.014, color=pal.iron, name="keeper_lip").place(
            "back", at=mw.Point(keep_x0 + 0.005, ky, zd)),
    ).material(iron)
    latch_bar = mw.box(kx - (keep_x0 + 0.010), 0.014, 0.007, color=pal.iron,
                       name="latch_bar").place(
        "back_right", at=mw.Point(keep_x0 + 0.010, ky, zd)).material(iron)

    # hinges on the stove's own left (+X)
    hx, hz = dw / 2 + 0.008, zs + 0.016
    moving, fixed = [], []
    for i, hy in enumerate((dyc + 0.11, dyc - 0.11)):
        up = mw.cylinder(0.011, 0.034, sides=8, color=pal.iron, name=f"knuckle_{i}").place(
            "bottom", at=mw.Point(hx, hy, hz))
        strap = mw.box(0.10, 0.022, 0.007, color=pal.iron, name=f"strap_{i}").place(
            "back_left", at=mw.Point(hx, hy + 0.017, zd))
        neck_s = mw.box(0.012, 0.022, 0.016, color=pal.iron, name=f"strap_neck_{i}").place(
            "back", at=mw.Point(hx - 0.004, hy + 0.017, zs + 0.012))
        moving += [up, strap, neck_s]
        lo = mw.cylinder(0.011, 0.034, sides=8, color=pal.iron, name=f"pin_{i}").place(
            "top", at=mw.Point(hx, hy, hz))
        lug = mw.box(0.036, 0.030, 0.012, color=pal.iron, name=f"lug_{i}").place(
            "back", at=mw.Point(hx + 0.012, hy - 0.017, zs))
        fixed += [lo, lug]
    door_hinges = mw.merge("door_hinge_straps", moving).material(iron)
    frame_hinges = mw.merge("frame_hinge_pins", fixed).material(iron)

    ash = mw.box(0.34, 0.052, 0.014, bevel=0.004, color=pal.iron, name="ash_lip").place(
        "back", at=mw.Point(0, y0 + 0.073, zf)).material(iron)

    # ---------------- rust in the crevices ----------------
    seams, door_seams = [], []

    def seam(store, a, b, r=0.0035, cover=0.8):
        """Broken run of rust lying in the corner along a -> b."""
        r *= 1.45
        n = max(1, round(math.dist(a, b) / 0.11))
        for i in range(n):
            t0 = (i + rng.jitter(0.08, 0.07)) / n
            t1 = (i + rng.jitter(cover + 0.08, 0.1)) / n
            p0 = tuple(a[j] + (b[j] - a[j]) * t0 for j in range(3))
            p1 = tuple(a[j] + (b[j] - a[j]) * min(t1, 1.0) for j in range(3))
            store.append(mw.rod(p0, p1, rng.jitter(r, r * 0.35), sides=4, color=pal.iron,
                                name=f"r_{len(seams) + len(door_seams)}"))

    # above the base moulding and under the top bead, all four faces
    for y in (by0, y0 + 0.650):
        seam(seams, (-W / 2, y, zf), (W / 2, y, zf))
        seam(seams, (-W / 2, y, zback), (W / 2, y, zback))
        seam(seams, (W / 2, y, zback), (W / 2, y, zf))
        seam(seams, (-W / 2, y, zback), (-W / 2, y, zf))
    # round the frame
    seam(seams, (-sw / 2, sy0, zf), (sw / 2, sy0, zf))
    for x in (-sw / 2, sw / 2):
        seam(seams, (x, sy0, zf + 0.002), (x, dyc - 0.11, zf + 0.002))
    # under the ash lip
    seam(seams, (-0.17, y0 + 0.047, zf), (0.17, y0 + 0.047, zf))
    # where the legs meet the body
    for sx in (1, -1):
        for sz in (1, -1):
            x, z = sx * 0.24, zc + sz * 0.19
            for dz in (-0.043, 0.043):
                seam(seams, (x - 0.043, y0, z + dz), (x + 0.043, y0, z + dz), cover=0.9)
    # at the roots of the rail brackets
    ry = ytop - 0.068
    for x in (-0.25, 0.25):
        for z in (zf, zback):
            seam(seams, (x - 0.016, ry - 0.010, z), (x + 0.016, ry - 0.010, z), 0.0045, 0.9)
    for z in (zc - 0.19, zc + 0.19):
        for x in (W / 2, -W / 2):
            seam(seams, (x, ry - 0.010, z - 0.016), (x, ry - 0.010, z + 0.016), 0.0045, 0.9)
    # on the door: along the grille frame and raised panel
    seam(door_seams, (-0.130, gy - gh / 2 - 0.015, zd), (0.130, gy - gh / 2 - 0.015, zd), 0.003)
    seam(door_seams, (-0.115, gy - gh / 2, zd + 0.002), (0.115, gy - gh / 2, zd + 0.002), 0.003)
    seam(door_seams, (-0.100, dyc + 0.034, zd), (0.150, dyc + 0.034, zd), 0.003)
    body_rust = mw.merge("rust_seams", seams).material(rust)
    door_rust = mw.merge("door_rust_seams", door_seams).material(rust)

    door = mw.group("door", panel, recess, grille, moulding, rose, knob, latch_bar, door_hinges,
                    door_soot, door_rust).hinge(at=mw.Point(hx, dyc, hz), about="up", max=105)

    # ---------------- brass rail ----------------
    out = 0.055
    ex = W / 2 + out
    za, zb = zf + out, zback - out
    c = 0.04
    k = c * (1 - 0.7071)
    grip, turn = 0.17, 0.25

    def run(name, path, mat):
        return mw.tube(path, 0.011, sides=10, color=pal.brass, name=name).material(mat).smooth(50)

    def line(a, b):
        return mw.path(a, b, smooth=False)

    # polished where hands rest, half-worn beyond, tarnished round the sides and back
    front_rail = run("rail_front", line((-grip, ry, za), (grip, ry, za)), brass_bright)
    worn = mw.merge("rail_front_ends",
                    run("worn_l", line((grip, ry, za), (turn, ry, za)), brass_worn),
                    run("worn_r", line((-turn, ry, za), (-grip, ry, za)), brass_worn)
                    ).material(brass_worn).smooth(50)
    p = line((turn, ry, za), (ex - c, ry, za))
    p = p.then(mw.arc((ex - c, ry, za), (ex - k, ry, za - k), (ex, ry, za - c)))
    p = p.then(line((ex, ry, za - c), (ex, ry, zb + c)))
    p = p.then(mw.arc((ex, ry, zb + c), (ex - k, ry, zb + k), (ex - c, ry, zb)))
    p = p.then(line((ex - c, ry, zb), (-ex + c, ry, zb)))
    p = p.then(mw.arc((-ex + c, ry, zb), (-ex + k, ry, zb + k), (-ex, ry, zb + c)))
    p = p.then(line((-ex, ry, zb + c), (-ex, ry, za - c)))
    p = p.then(mw.arc((-ex, ry, za - c), (-ex + k, ry, za - k), (-ex + c, ry, za)))
    p = p.then(line((-ex + c, ry, za), (-turn, ry, za)))
    rest_rail = run("rail_sides_back", p, brass_dull)

    brk = []
    for x in (-0.25, 0.25):
        brk.append(((x, ry, zf - 0.004), (x, ry, za)))
        brk.append(((x, ry, zback + 0.004), (x, ry, zb)))
    for z in (zc - 0.19, zc + 0.19):
        brk.append(((W / 2 - 0.004, ry, z), (ex, ry, z)))
        brk.append(((-W / 2 + 0.004, ry, z), (-ex, ry, z)))
    bparts = []
    for i, (a, b) in enumerate(brk):
        bparts.append(mw.rod(a, b, 0.0075, sides=6, color=pal.iron, name=f"stem_{i}"))
        d = [b[j] - a[j] for j in range(3)]
        n = math.hypot(*d)
        u = [v / n for v in d]
        bparts.append(mw.rod(tuple(b[j] - u[j] * 0.018 for j in range(3)),
                             tuple(b[j] + u[j] * 0.004 for j in range(3)),
                             0.014, sides=8, color=pal.iron, name=f"eye_{i}"))
    # sleeves round the rail over the front brackets, covering the joints
    for x in (-turn, turn):
        bparts.append(mw.rod((x - 0.014, ry, za), (x + 0.014, ry, za), 0.0142, sides=10,
                             color=pal.iron, name=f"sleeve_{len(bparts)}"))
    brackets = mw.merge("rail_brackets", bparts).material(iron)

    # ---------------- stove pipe ----------------
    pz = zc - 0.12
    pr = 0.075

    def ring(name, r, y, h, mat, sides=20):
        return mw.cylinder(r, h, sides=sides, color=pal.iron, name=name).place(
            "bottom", at=mw.Point(0, y, pz)).material(mat).smooth(40)

    # ragged soot on the top plate round the collar
    def stain(name, radii, y, thick, mat):
        pts = []
        for i, r in enumerate(radii):
            a = 2 * math.pi * i / len(radii)
            pts.append((r * math.cos(a), r * math.sin(a)))
        s = mw.extrude(pts, thick, color=pal.soot, name=name).turn(90, about="left")
        xs = [p[0] for p in pts]
        zs_ = [-p[1] for p in pts]
        c0 = s.at("center")
        # keep the outline's own origin on the pipe axis
        cz = (min(-v for v in zs_) + max(-v for v in zs_)) / 2
        return s.move(left=(min(xs) + max(xs)) / 2 - c0.x, up=y + thick / 2 - c0.y,
                      front=pz + cz - c0.z).material(mat)

    outer_r = [0.155, 0.138, 0.175, 0.150, 0.205, 0.160, 0.190, 0.148, 0.200, 0.170, 0.215,
               0.158, 0.150, 0.136, 0.152, 0.134, 0.150, 0.140, 0.172, 0.145]
    # the plate ends 0.155 m behind the pipe: clip the stain there
    outer_r = [min(r, 0.153 / max(1e-6, abs(math.sin(2 * math.pi * i / len(outer_r)))))
               if math.sin(2 * math.pi * i / len(outer_r)) < 0 else r
               for i, r in enumerate(outer_r)]
    core_r = [0.128, 0.112, 0.142, 0.118, 0.150, 0.120, 0.138, 0.114, 0.146, 0.122,
              0.134, 0.110, 0.132, 0.116, 0.128, 0.112]
    soot_ring = stain("soot_on_top", outer_r, ytop, 0.0014, soot_thin)
    soot_plate = stain("soot_on_top_core", core_r, ytop + 0.0014, 0.0012, soot_heavy)
    flange = ring("collar_flange", 0.108, ytop + 0.0026, 0.007, soot_heavy)
    collar_y = ytop + 0.0096
    collar = mw.lathe([(0.100, 0.0), (0.100, 0.014), (0.087, 0.022), (0.087, 0.055),
                       (0.092, 0.060), (0.092, 0.070), (0.078, 0.074)], sides=20,
                      color=pal.iron, name="pipe_collar").place(
        "bottom", at=mw.Point(0, collar_y, pz)).material(soot_heavy).smooth(35)
    soot_y = collar_y + 0.072
    split_y = ytop + 0.42
    pipe_foot = ring("pipe_foot", pr, soot_y, 0.10, soot_heavy)
    pipe_low = ring("pipe_lower", pr, soot_y + 0.10, split_y - soot_y - 0.10, soot_thin)
    pipe_up = mw.lathe([(pr, 0.0), (pr, 2.2 - split_y)], sides=20, wall=0.004, color=pal.iron,
                       name="pipe_upper").place("bottom", at=mw.Point(0, split_y, pz)).material(iron).smooth(40)
    flue = mw.lathe([(0.0712, 0.0), (0.0712, 0.30)], sides=20, wall=0.0022, color=pal.soot,
                    name="flue_soot").place("top", at=mw.Point(0, 2.199, pz)).material(soot_heavy).smooth(40)
    seam_a = ring("pipe_joint_low", pr + 0.006, split_y - 0.015, 0.032, iron)
    seam_b = ring("pipe_joint_high", pr + 0.006, 1.80, 0.028, iron)
    pipe_rust = mw.merge(
        "pipe_joint_rust",
        [ring(f"pr_{i}", pr + 0.0022, y, 0.006, rust)
         for i, y in enumerate((split_y + 0.017, 1.794, 1.828))],
    ).material(rust).smooth(40)

    return mw.asset(
        "stove",
        mw.group("hearth", core, bricks),
        mw.group("legs", legs),
        mw.group("carcass", base_mould, body, neck, top, surround, frame_hinges, latch, ash,
                 body_rust),
        mw.group("firebox", liner, grate, logs),
        mw.group("smoke_stains", plume_outer, plume_core, licks, head),
        door,
        mw.group("rail", front_rail, worn, rest_rail, brackets),
        mw.group("flue", soot_ring, soot_plate, flange, collar, pipe_foot, pipe_low, pipe_up, flue,
                 seam_a, seam_b, pipe_rust),
        budget=6000,
        palette=pal,
        style="realistic",
    )
