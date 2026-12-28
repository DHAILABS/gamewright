# Frozen copy of web/frontend/scripts/assets/knights_helmet.py at 893279b (the web session's carousel helmet on
# v2026.12.06.10, with its hair plume). Slice 24b's tests build this copy; never update it to follow web/.
"""A battle-worn knight's great helm on a turned oak display stand.

The steel is dented and rusty, with a brass cross on the face, a riveted brow band, a leather chin strap and a red horsehair plume.
"""

from __future__ import annotations

import math

import meshwright as mw

HELM_H = 0.300
RX, RZ = 0.100, 0.118  # half width and half depth of the helm at the brow


def helm_radius(deg: float, scale: float = 1.0) -> tuple[float, float]:
    """(x, z) on the helm's oval at `deg` round from the front toward the asset's left."""
    a = math.radians(deg)
    return RX * scale * math.sin(a), RZ * scale * math.cos(a)


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "steel": "#8a8f94",
            "steel_dark": "#6f7479",
            "rust": "#7a4526",
            "brass": "#b08a45",
            "leather": "#5b3a22",
            "oak": "#4a3120",
            "plume": "#8e1f1c",
            "plume_tip": "#c8443a",
            "plume_root": "#4a1512",
            "slit": "#2a2826",
            "felt": "#3c4a34",
        }
    )

    # Steel under rust and scratches. Rust sits on edges and in hollows; scratches are thin
    # streaks of brighter steel.
    rust_mask = (mw.mask.edges(0.009) + mw.mask.cavity() * 0.9) * mw.mask.noise(0.035, kind="spots", seed=seed)
    blotch = mw.mask.noise(0.09, kind="cloud", seed=seed + 4).threshold(0.75) * 0.38
    scratch = mw.mask.noise(0.006, kind="streaks", seed=seed + 2).threshold(0.86)
    rust_mat = mw.material("cast_iron", tint=pal.rust, coating="rust", wear=0.9, seed=seed)
    steel = mw.layers(
        mw.material("steel", tint=pal.steel, coating="rust", wear=0.3, grime=0.35, seed=seed),
        [
            mw.layer(rust_mat, mask=blotch),
            mw.layer(mw.material("steel", seed=seed + 1), mask=scratch, opacity=0.5),
            mw.layer(rust_mat, mask=rust_mask),
        ],
    )
    band_steel = mw.layers(
        mw.material("steel", tint=pal.steel_dark, coating="rust", wear=0.45, grime=0.4, seed=seed + 3),
        [mw.layer(rust_mat, mask=mw.mask.edges(0.006) * mw.mask.noise(0.03, kind="spots", seed=seed + 5))],
    )
    brass = mw.material("brass", tint=pal.brass, coating="verdigris", wear=0.25, grime=0.35, seed=seed + 6)
    leather = mw.material("leather_smooth", tint=pal.leather, wear=0.45, grime=0.3, seed=seed + 7)
    oak = mw.material("oak", tint=pal.oak, coating="varnish", wear=0.3, grime=0.25, seed=seed + 8)
    dark = mw.material(mw.base(pal.slit, roughness=0.95, name="shadow"))

    # ---- The stand: a round moulded base, a turned baluster post and a padded cap. ----
    base = (
        mw.lathe(
            [
                (0.0, 0.0), (0.118, 0.0), (0.122, 0.004), (0.122, 0.014), (0.116, 0.019), (0.112, 0.021),
                (0.104, 0.030), (0.090, 0.034), (0.088, 0.039), (0.078, 0.043), (0.050, 0.046), (0.0, 0.047),
            ],
            sides=48, material=oak, name="stand_base",
        )
        .smooth(40)
        .place("bottom", at=mw.ORIGIN)
    )
    post = (
        mw.lathe(
            [
                (0.0, 0.0), (0.034, 0.0), (0.036, 0.006), (0.030, 0.012), (0.024, 0.016), (0.030, 0.026),
                (0.034, 0.040), (0.031, 0.056), (0.022, 0.074), (0.017, 0.092), (0.016, 0.104), (0.022, 0.108),
                (0.024, 0.113), (0.018, 0.118), (0.017, 0.130), (0.024, 0.142), (0.040, 0.148), (0.0, 0.149),
            ],
            sides=32, material=oak, name="stand_post",
        )
        .smooth(40)
        .scale(1.0, 0.74, 1.0)
        .place("bottom", at=base.at("top").move(down=0.001))
    )
    pad = (
        mw.lathe([(0.0, 0.0), (0.060, 0.0), (0.064, 0.004), (0.062, 0.009), (0.0, 0.009)], sides=32,
                 material=mw.material("felt", tint=pal.felt, seed=seed), name="stand_pad")
        .smooth(40)
        .place("bottom", at=post.at("top").move(down=0.001))
    )
    y0 = pad.at("top").y  # the helm's lower rim

    # ---- The helm: a sugarloaf great helm, turned, then made oval and given a keel at the face. ----
    helm = (
        mw.lathe(
            [
                (0.0, 0.0), (0.0985, 0.0), (0.098, 0.060), (0.099, 0.120), (0.100, 0.150), (0.099, 0.176), (0.094, 0.204),
                (0.085, 0.230), (0.071, 0.254), (0.053, 0.274), (0.032, 0.289), (0.014, 0.297), (0.0, 0.300),
            ],
            sides=64, material=steel, name="helm",
        )
        .smooth(40)
        .scale(1.0, 1.0, RZ / RX)
        .place("bottom", at=(0.0, y0, 0.0))
    )
    # The keel: pull the middle of the front forward so the face comes to a soft prow.
    keel = mw.lattice(helm, divisions=(3, 3, 3)).move_point((1, 0, 2), front=0.016).move_point((1, 1, 2), front=0.022)
    helm = helm.deform(keel)

    def on_helm(deg: float, up: float, out: float = 1.0) -> mw.Point:
        x, z = helm_radius(deg, out)
        return mw.Point(x, y0 + up, z)

    # Blows: one big dent high on the front left, a sharp cut on the right of the dome, a glancing
    # dent at the back, a ding low on the left cheek and a small one on the crown.
    helm = helm.push(on_helm(48 + rng.jitter(0, 3), 0.205, 0.95), radius=0.075, depth=0.024)
    helm = helm.push(on_helm(-62, 0.232, 0.85), radius=0.040, depth=0.012, falloff="sharp")
    helm = helm.push(on_helm(170, 0.150), radius=0.060, depth=0.013)
    helm = helm.push(on_helm(80, 0.070), radius=0.032, depth=0.008, falloff="sharp")
    helm = helm.push(on_helm(-20, 0.268, 0.55), radius=0.030, depth=0.007)

    def rivet_on(target: mw.Part, deg: float, up: float, name: str, material: mw.Material, r: float = 0.0042) -> mw.Part:
        """A dome-headed rivet shot onto `target` from outside, toward the helm's axis."""
        x, z = helm_radius(deg, 1.6)
        head = mw.lathe([(0.0, 0.0), (r, 0.0), (r * 0.85, r * 0.4), (r * 0.45, r * 0.68), (0.0, r * 0.75)], sides=8,
                        material=material, name=name).smooth(40)
        return head.seat(on=target, at=(x, y0 + up, z), along=(-x, 0.0, -z))

    def plate(width: float, height: float, deg: float, up: float, thickness: float, material: mw.Material,
              name: str, round_: float = 0.0) -> mw.Part:
        """A thin plate laid onto the helm at `deg` round and `up` above the rim, following dents."""
        x, z = helm_radius(deg, 1.6)
        p = mw.box(width, height, thickness, material=material, bevel=min(thickness * 0.3, 0.001), name=name)
        p = p.seat(on=helm, at=(x, y0 + up, z), along=(-x, 0.0, -z), axis="front")
        return p.wrap_onto(helm, offset=0.0004)

    # Brow band and rim band, wrapped after the dents so they dip into them.
    brow = mw.band_around(helm, at=0.184, width=0.022, thickness=0.003, material=band_steel, name="brow_band")
    rim = mw.band_around(helm, at=0.016, width=0.018, thickness=0.003, material=brass, name="rim_band")
    studs = [rivet_on(brow, d, 0.184, f"brow_rivet_{i + 1}", brass) for i, d in enumerate(range(-165, 181, 30))]
    brow_rivets = mw.merge("brow_rivets", *studs)
    rim_rivets = mw.merge("rim_rivets", *[rivet_on(rim, d, 0.016, f"rim_rivet_{i + 1}", band_steel, r=0.0036)
                                          for i, d in enumerate(range(-160, 181, 40))])

    # Brass cross on the face: an upright along the keel and an arm under the eye slits.
    upright = plate(0.020, 0.146, 0.0, 0.098, 0.0035, brass, "cross_upright")
    arm = plate(0.150, 0.018, 0.0, 0.128, 0.0035, brass, "cross_arm")
    bosses = [rivet_on(arm, d, 0.128, f"cross_boss_{i + 1}", brass, r=0.0075) for i, d in enumerate((-38, 38))]
    bosses += [rivet_on(upright, 0.0, u, f"cross_stud_{i + 1}", band_steel, r=0.0034) for i, u in enumerate((0.04, 0.085, 0.128))]

    # Eye slits (dark inlays between the cross arm and the brow band) and breathing holes.
    slits = [plate(0.058, 0.011, d, 0.153, 0.0012, dark, f"eye_slit_{side}") for side, d in (("left", 27), ("right", -27))]
    holes = []
    for row, up in enumerate((0.050, 0.072, 0.094)):
        for col in range(3):
            for sign in (1, -1):
                d = sign * (24 + col * 12 + (6 if row == 1 else 0))
                x, z = helm_radius(d, 1.6)
                h = mw.cylinder(0.0045, 0.0012, sides=10, material=dark, name=f"breath_{row}_{col}_{'l' if sign > 0 else 'r'}")
                holes.append(h.seat(on=helm, at=(x, y0 + up, z), along=(-x, 0.0, -z)))
    breaths = mw.merge("breathing_holes", *holes)

    # Chin strap: two leather straps riveted to the rim band, hanging down each side; the left
    # one carries the buckle.
    straps = []
    for side, sign, drop in (("left", 1.0, 0.086), ("right", -1.0, 0.124)):
        x0 = sign * (0.098 + 0.0030 + 0.0014)   # helm side, rim band, half the strap
        path = mw.path(
            (x0, y0 + 0.026, -0.010), (x0, y0 + 0.008, -0.010), (x0 - sign * 0.001, y0 - 0.020, -0.009),
            (x0 - sign * 0.006, y0 - drop * 0.55, -0.004), (x0 - sign * 0.010, y0 - drop * 0.85, 0.004),
            (x0 - sign * 0.006, y0 - drop, 0.012),
        )
        strap = mw.sweep(mw.rect(0.018, 0.003), path, material=leather, name=f"chin_strap_{side}")
        straps.append(strap)
        straps.append(rivet_on(strap, sign * 94.8, 0.016, f"strap_rivet_{side}", brass, r=0.005))
        if side == "left":
            end, d = path.at(1.0), path.direction(1.0)
            frame = mw.path(
                (end.x, end.y + 0.004, end.z - 0.013), (end.x, end.y + 0.004, end.z + 0.013),
                (end.x, end.y - 0.022, end.z + 0.013), (end.x, end.y - 0.022, end.z - 0.013),
                smooth=False, closed=True,
            )
            straps.append(mw.tube(frame, 0.0022, sides=6, material=brass, name="buckle"))
            straps.append(mw.rod((end.x, end.y + 0.004, end.z), (end.x + sign * 0.001, end.y - 0.022, end.z), 0.0013,
                                 sides=6, material=band_steel, name="buckle_prong"))

    # Plume: a brass holder on the crown and red horsehair combed over toward the left and back.
    crown = mw.Point(0.0, y0 + HELM_H, 0.0)
    holder = (
        mw.lathe([(0.0, 0.0), (0.020, 0.0), (0.021, 0.004), (0.013, 0.010), (0.010, 0.030), (0.013, 0.034), (0.011, 0.038),
                  (0.0, 0.038)], sides=16, material=brass, name="plume_holder")
        .smooth(40)
        .place("bottom", at=crown.move(down=0.008))
    )
    top = holder.at("top")
    # The stalk rises from the holder and arcs over; the hair is combed along it, like a horse's tail.
    arc = mw.path(
        (top.x, top.y - 0.006, top.z), (top.x + 0.006, top.y + 0.026, top.z - 0.004),
        (top.x + 0.038, top.y + 0.042, top.z - 0.020), (top.x + 0.080, top.y + 0.022, top.z - 0.042),
    )
    root = mw.blob(mw.capsule(arc, radius=0.010, end_radius=0.006), detail=0.004, budget=400,
                   material=mw.material("felt", tint=pal.plume_root, seed=seed), name="plume_root")
    mw.allow("hidden_parts", root, reason="the stalk the horsehair grows from; the hair covers it all round")
    plume = root.hair(0.085, 85000, width=0.006, segments=3, color=pal.plume, tip=pal.plume_tip, seed=seed, name="plume",
                      groom=mw.groom(along=arc, lift=0.22, clump=0.3, droop=0.7, spread=18))

    return mw.asset("knights_helmet", base, post, pad, helm, brow, rim, brow_rivets, rim_rivets, upright, arm, bosses, slits, breaths, straps, holder, root, plume,
                    palette=pal, budget=40000, style="realistic")
