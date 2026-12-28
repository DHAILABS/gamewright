"""Small pitched timber shelter with a soft snow shell, dusted stone bases, and eaves icicles."""

from __future__ import annotations

import math

import meshwright as mw

PALETTE = mw.palette(
    {
        "stone": "#767b80",
        "timber": "#7a5436",
        "timber_dark": "#5c3d25",
        "shingle": "#4c392c",
        "snow": "#eef3f8",
        "ice": "#b9d7ea",
        "ice_tip": "#8fb9d6",
    }
)


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)

    span_w = round(rng.jitter(1.80, 0.14), 3)
    span_d = round(rng.jitter(1.30, 0.10), 3)
    post_h = round(rng.jitter(1.45, 0.08), 3)
    pitch_deg = round(rng.uniform(30.0, 38.0), 1)
    snow_shell = round(rng.uniform(0.045, 0.075), 3)
    snow_amount = round(rng.uniform(0.84, 0.96), 2)

    plinth_w, plinth_h = 0.22, 0.16
    post_w = 0.11
    beam_h = 0.12
    eaves = 0.22
    overhang = 0.18
    roof_t = 0.07

    hx = span_w * 0.5 - plinth_w * 0.5
    hz = span_d * 0.5 - plinth_w * 0.5

    # Grounded stone footings with a soft snow dusting on their upper surfaces.
    plinths = []
    posts = []
    corners = [
        ("fl", hx, hz),
        ("fr", -hx, hz),
        ("bl", hx, -hz),
        ("br", -hx, -hz),
    ]
    for tag, cx, cz in corners:
        plinth = (
            mw.box(plinth_w, plinth_h, plinth_w, color=PALETTE.stone, taper=0.88, name=f"plinth_{tag}")
            .place("bottom", at=(cx, 0.0, cz))
            .cover(PALETTE.snow, facing="up", within=35.0, amount=0.65, soft=0.45)
        )
        post = mw.box(post_w, post_h, post_w, color=PALETTE.timber, name=f"post_{tag}").place(
            "bottom", at=plinth.at("top")
        )
        plinths.append(plinth)
        posts.append(post)

    top_y = posts[0].at("top").y

    # Timber wall-plates and tie-beams supporting the roof.
    plate_front = mw.box(span_w, beam_h, post_w, color=PALETTE.timber_dark, name="plate_front").place(
        "bottom", at=(0.0, top_y, hz)
    )
    plate_back = mw.box(span_w, beam_h, post_w, color=PALETTE.timber_dark, name="plate_back").place(
        "bottom", at=(0.0, top_y, -hz)
    )
    tie_left = mw.box(post_w, beam_h, span_d - 2 * post_w, color=PALETTE.timber_dark, name="tie_left").place(
        "bottom", at=(hx, top_y, 0.0)
    )
    tie_right = mw.box(post_w, beam_h, span_d - 2 * post_w, color=PALETTE.timber_dark, name="tie_right").place(
        "bottom", at=(-hx, top_y, 0.0)
    )
    frame = mw.group("frame", plate_front, plate_back, tie_left, tie_right)

    # Low timber bench tucked between the back posts.
    bench_seat = (
        mw.box(span_w - 0.30, 0.07, 0.34, color=PALETTE.timber, name="bench_seat")
        .place("bottom", at=(0.0, 0.38, -hz + 0.08))
        .cover(PALETTE.snow, facing="up", within=35.0, amount=0.45, soft=0.4)
    )
    bench_leg_l = mw.box(0.09, 0.38, 0.28, color=PALETTE.timber_dark, name="bench_leg_l").place(
        "top", at=bench_seat.at("bottom_left").move(right=0.14)
    )
    bench_leg_r = mw.box(0.09, 0.38, 0.28, color=PALETTE.timber_dark, name="bench_leg_r").place(
        "top", at=bench_seat.at("bottom_right").move(left=0.14)
    )
    bench = mw.group("bench", bench_seat, bench_leg_l, bench_leg_r)

    # Triangular timber gable ends seated cleanly on the frame (kept uncovered under the roof).
    pitch_rad = math.radians(pitch_deg)
    gable_rise = (span_d * 0.5) * math.tan(pitch_rad)
    gable_outline = [(-span_d * 0.5, 0.0), (span_d * 0.5, 0.0), (0.0, gable_rise)]
    gable_left = (
        mw.extrude(gable_outline, post_w, color=PALETTE.timber_dark, name="gable_left")
        .turn(90, about="up")
        .place("bottom", at=(hx, frame.at("top").y, 0.0))
    )
    gable_right = gable_left.mirrored("left", name="gable_right")

    # Pitched gable roof slabs with a soft closed snow shell sitting on both slopes.
    raw_roof = mw.roof(
        frame,
        pitch=pitch_deg,
        thickness=roof_t,
        color=PALETTE.shingle,
        overhang=overhang,
        eaves=eaves,
        ridge="left",
        kind="gable",
        name="roof",
    )
    roof = raw_roof.cover(
        PALETTE.snow,
        facing="up",
        within=45.0,
        amount=snow_amount,
        soft=0.35,
        shell=snow_shell,
    )

    # Snow-capped ridge beam along the apex.
    ridge_len = span_w + 2.0 * overhang
    ridge_cap = (
        mw.box(ridge_len, 0.06, 0.14, color=PALETTE.snow, taper=(1.0, 0.55), name="ridge_cap")
        .place("bottom", at=raw_roof.ridge_point("center").move(down=0.015))
    )

    # Icicles hanging cleanly along both front and back eaves.
    eave_z = span_d * 0.5 + eaves - 0.035
    eave_y = frame.at("top").y - math.tan(pitch_rad) * (eaves - 0.035) + 0.035
    icicle_count = 9
    x_span = ridge_len - 0.16

    def make_icicle_row(row_name: str, z_pos: float) -> mw.Part:
        pieces = []
        for i in range(icicle_count):
            frac = i / (icicle_count - 1) - 0.5
            ix = frac * x_span + rng.uniform(-0.025, 0.025)
            ih = round(rng.uniform(0.12, 0.28), 3)
            ir = round(rng.uniform(0.015, 0.025), 3)
            cone = mw.lathe(
                [(0.0, 0.0), (ir * 0.55, ih * 0.52), (ir, ih)],
                sides=6,
                color=PALETTE.ice,
                name=f"{row_name}_{i + 1}",
            ).place("top", at=(ix, eave_y, z_pos))
            pieces.append(cone)
        return mw.merge(row_name, pieces).gradient(PALETTE.ice_tip, PALETTE.snow, along="up")

    icicles_front = make_icicle_row("icicles_front", eave_z)
    icicles_back = make_icicle_row("icicles_back", -eave_z)

    return mw.asset(
        "snowy_roof",
        mw.group("footings", plinths),
        mw.group("posts", posts),
        frame,
        mw.group("gables", gable_left, gable_right),
        bench,
        roof,
        ridge_cap,
        mw.group("icicles", icicles_front, icicles_back),
        budget=900,
        palette=PALETTE,
    )
