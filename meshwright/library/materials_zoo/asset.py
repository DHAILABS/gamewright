"""Materials zoo (slice 32): every named base on the object that suits its family (plastics on a
moulded block, metals on a turned cup, organics on a ball, minerals on a slab, cloth and leather on
a cushion), one row per family, a row of parametric bases that use each glTF extension, and
a row of layers (rust on edges, moss on a rock, a painted stripe, a worn tyre tread).
Build it in each style (and look) to get one sheet per style."""

import math

import meshwright as mw

FAMILIES = {
    "plastic": ["plastic_glossy", "plastic_matte", "soft_touch", "translucent_plastic", "rubber",
                "rubber_worn", "vinyl"],
    "metal": ["aluminium", "chrome", "gold", "silver", "galvanised", "pewter", "brushed_steel",
              "oil_film"],
    "organic": ["skin", "wax", "bone", "horn", "paper", "cardboard", "cork"],
    "mineral": ["concrete", "asphalt", "marble", "porcelain", "ice", "gem", "jade"],
    "cloth": ["velvet", "satin", "denim", "knit", "felt", "leather_smooth", "leather_pebbled",
              "suede"],
}

SPACING = 0.16


def ball(radius: float, material: mw.Material, name: str) -> mw.Part:
    pts = [
        (max(radius * math.sin(math.pi * i / 12), 0.0005), radius - radius * math.cos(math.pi * i / 12))
        for i in range(13)
    ]
    return mw.lathe(pts, sides=20, material=material, name=name).smooth()


def cup(material: mw.Material, name: str) -> mw.Part:
    profile = [(0.040, 0.0), (0.046, 0.006), (0.042, 0.03), (0.036, 0.06), (0.040, 0.085),
               (0.045, 0.095)]
    return mw.lathe(profile, sides=24, material=material, name=name).smooth()


def specimen(family: str, mat: mw.Material, name: str, at: mw.Point) -> list:
    if family == "plastic":
        return [mw.box(0.10, 0.07, 0.10, bevel=0.012, material=mat, name=name).place("bottom", at=at)]
    if family == "metal":
        return [cup(mat, name).place("bottom", at=at)]
    if family == "organic":
        return [ball(0.05, mat, name).place("bottom", at=at)]
    if family == "mineral":
        return [mw.box(0.11, 0.05, 0.11, bevel=0.004, material=mat, name=name).place("bottom", at=at)]
    # Cloth and leather: a soft cushion (a draped 13 cm square crumples at this scale; see NOTES).
    return [mw.box(0.11, 0.045, 0.11, bevel=0.018, material=mat, name=name).place("bottom", at=at)]


def tyre(material: mw.Material, name: str) -> mw.Part:
    """A small tyre (a turned ring standing on its tread)."""
    r_in, r_out, w = 0.025, 0.055, 0.04
    profile = [(r_in, 0.0), (r_out - 0.006, 0.0), (r_out, 0.006), (r_out, w - 0.006), (r_out - 0.006, w),
               (r_in, w)]
    return mw.lathe(profile, sides=28, material=material, name=name).smooth().turn(90, about="front")


def layered_examples(seed: int, z: float) -> list:
    """The four layer examples: rust on edges, moss on a rock, a painted stripe, a worn tread."""
    rust = mw.layers(
        mw.material("brushed_steel", seed=seed),
        [mw.layer(mw.material("cast_iron", coating="rust", wear=0.8, seed=seed),
                  mask=(mw.mask.edges(0.008) * mw.mask.noise(0.03, kind="spots", seed=seed)).remap(0.1, 0.5))],
    )
    moss = mw.layers(
        mw.material("granite", seed=seed),
        [mw.layer(mw.material("felt", tint="#4f6b2a", seed=seed),
                  mask=(mw.mask.facing("up") * (mw.mask.cavity() + mw.mask.noise(0.04, seed=seed) * 0.6))
                  .threshold(0.45, soft=0.15))],
    )
    stripe = mw.layers(
        mw.material("plastic_glossy", tint="#2a62c8", seed=seed),
        [mw.layer(mw.material("plastic_glossy", tint="#f4f1ea", seed=seed),
                  mask=mw.mask.stripes("u", width=0.012, gap=0.024, offset=0.0))],
    )
    tread = mw.layers(
        mw.material("rubber", seed=seed),
        [mw.layer(mw.material("rubber_worn", seed=seed),
                  mask=mw.mask.stripes("u", width=0.026, offset=0.037) * mw.mask.noise(0.02, seed=seed).remap(0.2, 0.8))],
    )
    xs = [(-1.5 + i) * SPACING for i in range(4)]
    return [
        mw.box(0.10, 0.08, 0.10, bevel=0.01, material=rust, name="layer_rust").place("bottom", at=mw.Point(xs[0], 0.0, z)),
        mw.rock(0.12, 0.07, 0.11, seed=seed, kind="cobble", material=moss, name="layer_moss").place(
            "bottom", at=mw.Point(xs[1], 0.0, z)),
        ball(0.05, stripe, "layer_stripe").place("bottom", at=mw.Point(xs[2], 0.0, z)),
        tyre(tread, "layer_tread").place("bottom", at=mw.Point(xs[3], 0.0, z)),
    ]


def build(seed: int = 0) -> mw.Asset:
    parts = []
    for row, (family, names) in enumerate(FAMILIES.items()):
        z = -row * SPACING
        for col, base in enumerate(names):
            x = (col - (len(names) - 1) / 2) * SPACING
            mat = mw.material(base, seed=seed)
            parts.extend(specimen(family, mat, base, mw.Point(x, 0.0, z)))

    # One parametric base per extension: sheen, specular, anisotropy, iridescence, diffuse
    # transmission (subsurface), dispersion, clear coat, transmission with attenuation.
    custom = [
        mw.base("#3a1d5c", roughness=0.7, sheen=1.0, sheen_color="#c8a0ff", name="sheen_cloth"),
        mw.base("#20242a", roughness=0.3, specular=1.0, name="hot_specular"),
        mw.base("#b8bcc2", metal=1.0, roughness=0.3, anisotropy=0.8, anisotropy_angle=0.0,
                name="anisotropic_metal"),
        mw.base("#1a1c22", metal=1.0, roughness=0.15, iridescence=1.0,
                iridescence_thickness=(250.0, 600.0), name="iridescent_film"),
        mw.base("#e8c8a8", roughness=0.45, subsurface=0.7, subsurface_color="#d0503a",
                name="subsurface_soap"),
        mw.base("#ffffff", roughness=0.0, transmission=1.0, ior=2.4, dispersion=1.0,
                thickness=0.03, name="dispersive_crystal"),
        mw.base("#0d3b66", roughness=0.5, coat=1.0, coat_roughness=0.05, name="car_paint"),
        mw.base("#ffffff", roughness=0.05, transmission=1.0, thickness=0.05,
                attenuation="#7fd1a8", name="tinted_glass"),
    ]
    z = -len(FAMILIES) * SPACING
    for col, b in enumerate(custom):
        x = (col - (len(custom) - 1) / 2) * SPACING
        parts.append(ball(0.05, mw.material(b, seed=seed), b.name).place("bottom", at=mw.Point(x, 0.0, z)))
    parts.extend(layered_examples(seed, z - SPACING))

    # Every sample stands apart on the ground (slice 32b): no floating_parts.
    return mw.asset("materials_zoo", *parts, style="realistic", apart=True)
