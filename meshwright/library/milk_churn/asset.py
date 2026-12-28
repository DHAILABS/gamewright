"""Dented tin milk churn with two leather straps wrapped round it, a mushroom lid and a bent handle.

Slice 22's deformers: `push` dents the body where carts and gateposts knocked it, `mw.band_around`
wraps each strap onto the dented body (the upper strap dips into a dent), and a lattice bends the
left handle back. Build it in `realistic` (the default) or with `--style painted`.
"""

import math

import meshwright as mw


def surface_point(radius: float, height: float, degrees: float) -> mw.Point:
    """A point on a round body of `radius` at `height`, `degrees` round from the front toward the left."""
    a = math.radians(degrees)
    return mw.Point(radius * math.sin(a), height, radius * math.cos(a))


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "tin": "#b9bdc0",
            "tin_dark": "#8d9296",
            "leather": "#6b4226",
            "brass": "#b08a45",
        }
    )
    mat_tin = mw.material("steel", tint=pal.tin, coating="rust", wear=0.18, grime=0.35, seed=seed)
    mat_lid = mw.material("steel", tint=pal.tin_dark, wear=0.25, grime=0.30, seed=seed + 1)
    mat_leather = mw.material("leather", tint=pal.leather, wear=0.35, grime=0.25, scale=0.5, seed=seed + 2)
    mat_brass = mw.material("brass", tint=pal.brass, wear=0.30, grime=0.20, seed=seed + 3)

    # A 10-gallon churn: a straight body on a rolled foot, a sloping shoulder and a neck with a lip.
    r = 0.160
    body = (
        mw.lathe(
            [
                (0.148, 0.000),
                (0.156, 0.004),
                (0.161, 0.012),
                (0.160, 0.022),
                (r, 0.040),
                (r, 0.405),
                (0.157, 0.428),
                (0.147, 0.458),
                (0.128, 0.495),
                (0.108, 0.528),
                (0.096, 0.552),
                (0.094, 0.600),
                (0.104, 0.606),
                (0.104, 0.616),
            ],
            sides=48,
            material=mat_tin,
            name="body",
        )
        .smooth(40)
        .place("bottom", at=mw.ORIGIN)
    )

    # Dents: a big knock on the front left, one on the front right under the upper strap, a small
    # one low at the back and a sharp one on the shoulder.
    body = body.push(surface_point(r, 0.23, 35 + rng.jitter(0, 4)), radius=0.07, depth=0.016)
    body = body.push(surface_point(r, 0.37, -30), radius=0.05, depth=0.010)
    body = body.push(surface_point(r, 0.12, 200), radius=0.045, depth=0.008)
    body = body.push(surface_point(0.138, 0.48, -40), radius=0.035, depth=0.006, falloff="sharp")

    # Two leather straps round the dented body (each follows the dents under it), with buckles.
    straps = []
    for i, height in enumerate((0.10, 0.36)):
        strap = mw.band_around(body, at=height, width=0.034, thickness=0.004, material=mat_leather, name=f"strap_{i + 1}")
        buckle = (
            mw.box(0.03, 0.042, 0.006, material=mat_brass, bevel=0.002, name=f"buckle_{i + 1}")
            .seat(on=strap, at="right", axis="front")
        )
        straps += [strap, buckle]

    # Mushroom lid resting on the lip, with a turned knob.
    lid = (
        mw.lathe(
            [(0.102, 0.000), (0.116, 0.006), (0.117, 0.018), (0.108, 0.027), (0.075, 0.040), (0.030, 0.048), (0.0, 0.049)],
            sides=48,
            material=mat_lid,
            name="lid",
        )
        .smooth(40)
        .place("bottom", at=body.at("top"))
    )
    knob = (
        mw.lathe([(0.014, 0.0), (0.010, 0.008), (0.016, 0.018), (0.0, 0.022)], sides=24, material=mat_lid, name="lid_knob")
        .smooth(40)
        .place("bottom", at=lid.at("top").move(down=0.001))
    )

    # Side handles: loops from the body up to the shoulder. A lattice bends the left one back,
    # moving only its outer middle points so both ends stay where they meet the body.
    handles = []
    for side, sign in (("left", 1.0), ("right", -1.0)):
        loop = mw.arc(
            mw.Point(sign * 0.150, 0.415, 0.0),
            mw.Point(sign * 0.205, 0.468, 0.0),
            mw.Point(sign * 0.120, 0.512, 0.0),
        )
        handle = mw.tube(loop, 0.0075, material=mat_tin, name=f"handle_{side}").smooth(40)
        if side == "left":
            lat = mw.lattice(handle, divisions=(2, 3, 2)).move_point((1, 1, None), back=0.06, down=0.02)
            handle = handle.deform(lat)
        handles.append(handle)

    return mw.asset(
        "milk_churn",
        body,
        straps,
        lid,
        knob,
        handles,
        palette=pal,
        budget=16000,
        style="realistic",
    )
