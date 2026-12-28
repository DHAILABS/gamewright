# Frozen copy of web/video/assets/chrome_kitchen.py at 10cf8dd (the web session's film set piece on v2026.12.06.11, film findings 1). Slice 35 tests build this copy; never update it to follow web/.
"""A modern kitchen in chrome and brushed steel, open at the front, with a tiled floor and three walls.
A microwave oven stands on the worktop in the middle of the back wall with its door wide open and its cooking space empty."""

import math

import meshwright as mw

P = mw.Point

# ---- room (metres). Inside the room: x from -2.5 to 2.5, z from -2.0 (back wall) to 2.0 (open front).
ROOM_W, ROOM_D, WALL_H, WALL_T = 5.0, 4.0, 2.6, 0.15
SLAB_T, TILE_T = 0.04, 0.01
FY = SLAB_T + TILE_T            # top of the floor tiles
ZB = -ROOM_D / 2                # inner face of the back wall
XR, XL = -ROOM_W / 2, ROOM_W / 2  # inner faces of the right (-X) and left (+X) walls

# ---- counter along the back wall
CX0, CX1 = -1.70, XL            # counter runs from the fridge to the left wall
PLINTH_H, CARCASS_H, TOP_T = 0.10, 0.76, 0.04
WT = FY + PLINTH_H + CARCASS_H + TOP_T   # worktop top
CARCASS_D, FRONT_T, TOP_D = 0.60, 0.018, 0.64
ZF = ZB + CARCASS_D             # front of the carcass
SINK_X0, SINK_X1 = -1.55, -0.95
HOB_X = 1.00
WALLCAB_Y0, WALLCAB_Y1, WALLCAB_D = 1.55, 2.25, 0.34

# ---- microwave. The cooking space is centred on x = 0 so the camera can fly straight in.
MW_W, MW_H, MW_D = 0.52, 0.29, 0.42
MW_X0 = -0.21                   # the microwave's right side (the hinge side)
MW_FOOT = 0.012
MW_ZB = ZB + 0.04               # back of the body
MW_ZF = MW_ZB + MW_D            # front of the body
CAV_W, CAV_H, CAV_D = 0.36, 0.22, 0.34
MW_Y0 = WT + MW_FOOT            # underside of the body
CAV_Y0 = MW_Y0 + 0.035          # floor of the cooking space
CAV_ZC = MW_ZF - CAV_D / 2      # middle of the cooking space, front to back
PLATE_R = 0.15
PLATE_TOP = CAV_Y0 + 0.009 + 0.005   # flat top of the glass plate
DOOR_OPEN = 112.0               # degrees


def ball(radius: float, material, name: str, sides: int = 16, squash: float = 1.0) -> mw.Part:
    n = 8
    pts = [
        (max(radius * math.sin(math.pi * i / n), 0.0004), squash * (radius - radius * math.cos(math.pi * i / n)))
        for i in range(n + 1)
    ]
    return mw.lathe(pts, sides=sides, material=material, name=name).smooth()


def shared(proto: mw.Part) -> mw.Part:
    """A copy of the part that came out of `repeat`. Parts placed from it share one patch of the baked
    texture (the engine only shares between parts when one of them was made by a copy call)."""
    return proto.repeat(2, toward="up", spacing=1.0).parts[0].named(proto.name)


def bar_handle(a: mw.Point, b: mw.Point, material, name: str, stand: float = 0.032, r: float = 0.006) -> mw.Group:
    """A round bar from a to b (points on a cabinet front), standing `stand` m in front of it on two posts."""
    fa, fb = a.move(front=stand), b.move(front=stand)
    dx, dy = b.x - a.x, b.y - a.y
    ln = math.hypot(dx, dy)
    ux, uy = dx / ln, dy / ln
    over = 0.03
    bar = mw.rod(P(fa.x - ux * over, fa.y - uy * over, fa.z), P(fb.x + ux * over, fb.y + uy * over, fb.z), r,
                 sides=12, material=material, name=f"{name}_bar").smooth()
    posts = [mw.rod(p, p.move(front=stand), r * 0.8, sides=10, material=material, name=f"{name}_post_{i + 1}").smooth()
             for i, p in enumerate((a, b))]
    return mw.group(name, bar, posts)


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "wall": "#d6d2c8",
            "skirting": "#c9c6bf",
            "grout": "#6c6e70",
            "tile_light": "#cfcdc6",
            "tile_dark": "#3c4046",
            "splash_a": "#1f6f78",
            "splash_b": "#2a808a",
            "splash_c": "#185c66",
            "anthracite": "#34373c",
            "steel": "#c4c7cc",
            "chrome": "#d9dde2",
            "enamel": "#3a3f48",
            "black": "#2b2c30",
            "display": "#2a3a3c",
            "display_glow": "#5fe0c8",
            "light": "#ffe2b0",
            "orange": "#e8882a",
            "apple_red": "#b3261e",
            "apple_green": "#8fae3a",
            "banana": "#e3c443",
            "stem": "#5a4a2a",
            "walnut": "#6b4a2e",
            "board": "#a8794a",
            "iron": "#3a3c40",
            "clock_face": "#d8d6cf",
            "book_red": "#9c2f2a",
            "book_blue": "#2c4f7c",
            "book_mustard": "#c9982e",
            "book_green": "#3f6b4a",
            "book_cream": "#d4cbb4",
            "art_ground": "#d2cdbf",
        }
    )

    # ---- materials -------------------------------------------------------------------------
    wall_mat = mw.material("plaster", tint=pal.wall, seed=seed)
    # The built-in brushed_steel bakes broad dark streaks at this size of scene, so the steel here is
    # a plain satin base, and the worktop a brighter one with a cloudy duller layer.
    brushed = mw.material(mw.base(pal.steel, metal=1.0, roughness=0.4, anisotropy=0.7, name="satin_steel"), seed=seed)
    polished = mw.material(mw.base(pal.chrome, metal=1.0, roughness=0.26, name="polished_steel"), seed=seed)
    top_mat = mw.layers(polished, [
        mw.layer(brushed, mask=mw.mask.noise(0.12, kind="cloud", seed=seed + 1).remap(0.35, 0.8), opacity=0.6),
    ])
    # Flat chrome reflects one flat grey in this engine, so flat chrome parts use a bright steel.
    chrome = mw.material(mw.base(pal.chrome, metal=1.0, roughness=0.2, name="bright_chrome"), seed=seed)
    round_chrome = mw.material("chrome", seed=seed)
    carcass_mat = mw.material("plastic_matte", tint=pal.anthracite, seed=seed)
    black_gloss = mw.material(mw.base(pal.black, roughness=0.08, coat=1.0, coat_roughness=0.03, name="black_glass"), seed=seed)
    black_matte = mw.material("plastic_matte", tint=pal.black, seed=seed)
    rubber = mw.material("rubber", tint=pal.black, seed=seed)
    enamel = mw.material(mw.base(pal.enamel, roughness=0.3, coat=0.8, coat_roughness=0.08, name="dark_enamel"), seed=seed)
    glass = mw.material("glass", clarity=0.95, seed=seed)
    tile_light = mw.material("porcelain", tint=pal.tile_light, seed=seed)
    tile_dark = mw.material("porcelain", tint=pal.tile_dark, seed=seed)
    grout = mw.material("concrete", tint=pal.grout, seed=seed)
    splash = [mw.material("glazed_ceramic", tint=c, seed=seed) for c in (pal.splash_a, pal.splash_b, pal.splash_c)]
    iron = mw.material("cast_iron", coating="blacking", coating_tint=pal.iron, wear=0.1, seed=seed)
    oak = mw.material("oak", tint=pal.board, coating="varnish", seed=seed)
    walnut = mw.material("oak", tint=pal.walnut, coating="varnish", seed=seed)
    porcelain = mw.material("porcelain", seed=seed)

    # ---- floor and walls -------------------------------------------------------------------
    # Copies of one part share one patch of the baked texture, so the floor, the walls and the tiles
    # are made of repeated pieces. That leaves more of the texture for the things seen close by.
    ts, gap = 0.5, 0.004
    strip = shared(mw.box(ts, SLAB_T, ROOM_D + WALL_T, material=grout, name="floor_slab"))
    slab = [strip.place("bottom_right_front", at=P(XR + ts * i, 0, ROOM_D / 2)).named(f"floor_slab_{i + 1}") for i in range(10)]
    slab_edges = [mw.box(WALL_T, SLAB_T, ROOM_D + WALL_T, material=grout, name=f"floor_slab_edge_{nm}").place(
        anchor, at=P(x, 0, ROOM_D / 2)) for nm, anchor, x in (("r", "bottom_left_front", XR), ("l", "bottom_right_front", XL))]
    # Tiles share a patch only with tiles that have the same things standing on them, because the
    # baked contact shadows are averaged over the tiles that share. The engine shares between all
    # parts of the same shape and material, so each set gets a bevel a tenth of a millimetre different.
    floor_tiles = []
    protos: dict = {}
    for i in range(10):
        for k in range(8):
            nm = "dark" if (i + k) % 2 == 0 else "light"
            if i >= 8 and 3 <= k <= 6:
                zone = f"bar_{i}_{k}"          # under the bar and the stools: one of a kind
            else:
                zone = {0: "under_units", 1: "by_units"}.get(k, "open")
            key = (nm, zone)
            if key not in protos:
                t = mw.box(ts - gap, TILE_T, ts - gap, material=tile_dark if nm == "dark" else tile_light,
                           bevel=0.0012 + 0.0001 * (len(protos) // 2), name=f"floor_tile_{nm}")
                protos[key] = t if zone.startswith("bar") else shared(t)
            floor_tiles.append(protos[key].place("bottom", at=P(XR + ts * (i + 0.5), SLAB_T, ZB + ts * (k + 0.5))).named(
                f"floor_tile_{i + 1}_{k + 1}"))

    # Back wall: the lower part is hidden behind the units and the tiles, so it is five shared panels;
    # the part that shows above them is one piece without seams.
    low_h = 1.65 - SLAB_T
    back_panel = shared(mw.box((ROOM_W + 2 * WALL_T) / 5, low_h, WALL_T, material=wall_mat, name="back_wall_low"))
    back_wall = [back_panel.place("bottom_right_front", at=P(XR - WALL_T + back_panel.size[0] * i, SLAB_T, ZB)).named(f"back_wall_low_{i + 1}")
                 for i in range(5)]
    back_wall.append(mw.box(ROOM_W + 2 * WALL_T, WALL_H - low_h, WALL_T, material=wall_mat, name="back_wall_high").place(
        "bottom_front", at=P(0, SLAB_T + low_h, ZB)))
    side_wall = shared(mw.box(WALL_T, WALL_H, ROOM_D, material=wall_mat, name="side_wall"))
    left_wall = side_wall.place("bottom_right_back", at=P(XL, SLAB_T, ZB)).named("left_wall")
    right_wall = side_wall.place("bottom_left_back", at=P(XR, SLAB_T, ZB)).named("right_wall")
    skirt_mat = mw.material("plastic_matte", tint=pal.skirting, seed=seed)
    skirt_l = mw.box(0.012, 0.08, ROOM_D - CARCASS_D - 0.001, material=skirt_mat, bevel=0.002, name="skirting_left").place(
        "bottom_left_front", at=P(XL, FY, ROOM_D / 2))
    skirt_r = mw.box(0.012, 0.08, ROOM_D - 0.70, material=skirt_mat, bevel=0.002, name="skirting_right").place(
        "bottom_right_front", at=P(XR, FY, ROOM_D / 2))
    room = mw.group("room", slab, slab_edges, floor_tiles, back_wall, left_wall, right_wall, skirt_l, skirt_r)

    # ---- base cabinets ---------------------------------------------------------------------
    cab = []
    plinth = mw.box(CX1 - CX0, PLINTH_H, CARCASS_D - 0.06, material=black_matte, name="plinth").place(
        "bottom_right_back", at=P(CX0, FY, ZB))
    cab.append(plinth)
    cy0 = FY + PLINTH_H
    sink_h = 0.20
    cab.append(mw.box(SINK_X0 - CX0, CARCASS_H, CARCASS_D, material=carcass_mat, name="carcass_a").place("bottom_right_back", at=P(CX0, cy0, ZB)))
    cab.append(mw.box(SINK_X1 - SINK_X0, CARCASS_H + TOP_T - sink_h, CARCASS_D, material=carcass_mat, name="carcass_sink").place(
        "bottom_right_back", at=P(SINK_X0, cy0, ZB)))
    # The rest of the carcass is hidden behind the fronts, so it is five equal boxes that share a texture patch.
    cw = (CX1 - SINK_X1) / 5
    carcass = shared(mw.box(cw, CARCASS_H, CARCASS_D, material=carcass_mat, name="carcass"))
    cab += [carcass.place("bottom_right_back", at=P(SINK_X1 + cw * i, cy0, ZB)).named(f"carcass_b{i + 1}") for i in range(5)]

    fronts = []
    g = 0.004

    front_cache: dict = {}

    def front(name: str, x0: float, x1: float, y0: float, y1: float, handle: str | None, mat=None) -> mw.Part:
        key = (round(x1 - x0, 4), round(y1 - y0, 4), handle)
        if key not in front_cache:
            front_cache[key] = shared(mw.box(x1 - x0 - g, y1 - y0 - g, FRONT_T, material=mat or brushed,
                                             bevel=0.003 + 0.0002 * (len(front_cache) % 4), name=name))
        f = front_cache[key].place("bottom_right_back", at=P(x0 + g / 2, y0 + g / 2, ZF)).named(name)
        fronts.append(f)
        zf = ZF + FRONT_T
        if handle == "h":      # a drawer: a level bar near the top
            y = y1 - 0.05
            fronts.append(bar_handle(P(x0 + 0.12, y, zf), P(x1 - 0.12, y, zf), round_chrome, f"{name}_handle"))
        elif handle in ("vl", "vr"):   # a door: an upright bar near the edge that opens
            x = x1 - 0.05 if handle == "vl" else x0 + 0.05
            fronts.append(bar_handle(P(x, y1 - 0.28, zf), P(x, y1 - 0.06, zf), round_chrome, f"{name}_handle"))
        return f

    y0, y1 = cy0, cy0 + CARCASS_H
    front("door_sink_r", -1.70, -1.25, y0, y1, "vl")
    front("door_sink_l", -1.25, -0.80, y0, y1, "vr")
    dh = CARCASS_H / 3
    for k in range(3):
        front(f"drawer_a{k + 1}", -0.80, -0.20, y0 + dh * k, y0 + dh * (k + 1), "h")
    front("door_mid_r", -0.20, 0.25, y0, y1, "vl")
    front("door_mid_l", 0.25, 0.70, y0, y1, "vr")
    for k in range(3):
        front(f"drawer_b{k + 1}", 1.30, 1.90, y0 + dh * k, y0 + dh * (k + 1), "h")
    front("door_end", 1.90, 2.5, y0, y1, "vr")

    # The oven under the hob: a knob strip, a black glass door with a bar handle.
    ox0, ox1 = 0.70, 1.30
    oven_strip = front("oven_strip", ox0, ox1, y1 - 0.11, y1, None)
    oven_door = front("oven_door", ox0, ox1, y0 + 0.10, y1 - 0.11, None)
    front("oven_drawer", ox0, ox1, y0, y0 + 0.10, None)
    zf = ZF + FRONT_T
    oven_glass = mw.box(0.46, 0.34, 0.006, material=black_gloss, bevel=0.002, name="oven_glass").place(
        "back", at=P(HOB_X, oven_door.at("center").y - 0.03, zf))
    fronts.append(oven_glass)
    fronts.append(bar_handle(P(ox0 + 0.07, y1 - 0.17, zf), P(ox1 - 0.07, y1 - 0.17, zf), round_chrome, "oven_handle", stand=0.045, r=0.009))
    knob = mw.lathe([(0.019, 0.0), (0.019, 0.006), (0.015, 0.008), (0.015, 0.022), (0.013, 0.025), (0.0005, 0.025)],
                    sides=20, material=round_chrome, name="oven_knob").smooth().turn(90, about="left")
    for k in range(5):
        fronts.append(knob.place("back", at=P(ox0 + 0.10 + 0.10 * k, oven_strip.at("center").y, zf)).named(f"oven_knob_{k + 1}"))
    oven_clock = mw.box(0.07, 0.028, 0.004, material=black_gloss, bevel=0.001, name="oven_clock").place(
        "back", at=P(HOB_X, oven_strip.at("center").y + 0.03, zf))
    cab.append(fronts)

    # ---- worktop and sink ------------------------------------------------------------------
    top_y0 = WT - TOP_T
    tops = []
    for nm, x0, x1 in (("worktop_a", CX0, SINK_X0), ("worktop_b", SINK_X1, CX1)):
        tops.append(mw.box(x1 - x0, TOP_T, TOP_D, material=top_mat, name=nm).place("bottom_right_back", at=P(x0, top_y0, ZB)))
    sink = mw.box(SINK_X1 - SINK_X0, sink_h, TOP_D, material=top_mat, name="sink").place(
        "top_right_back", at=P(SINK_X0, WT, ZB))
    sink_c = sink.at("top")
    sink = sink.knife(mw.rect(0.48, 0.38, round=0.05), on=sink.faces("top"), at=(0, -0.04), depth=0)
    sink = sink.extrude(sink.faces("new"), -0.165)
    drain = mw.lathe([(0.0005, 0.0), (0.03, 0.0), (0.034, 0.003), (0.028, 0.004), (0.0005, 0.002)], sides=20,
                     material=round_chrome, name="sink_drain").smooth().place("bottom", at=P(sink_c.x, WT - 0.165, sink_c.z + 0.04))
    upstand = mw.box(CX1 - CX0, 0.012, 0.012, material=chrome, bevel=0.003, name="upstand").place(
        "bottom_right_back", at=P(CX0, WT, ZB + 0.008))
    # Tap: a gooseneck spout on a round base with a side lever.
    tx, tz = sink_c.x, ZB + 0.075
    tap_base = mw.lathe([(0.028, 0.0), (0.028, 0.006), (0.02, 0.012), (0.017, 0.07), (0.015, 0.075)], sides=24,
                        material=round_chrome, name="tap_base").smooth().place("bottom", at=P(tx, WT, tz))
    neck = mw.path(P(tx, WT + 0.07, tz), P(tx, WT + 0.26, tz), P(tx, WT + 0.36, tz + 0.05), P(tx, WT + 0.37, tz + 0.14),
                   P(tx, WT + 0.31, tz + 0.2), P(tx, WT + 0.25, tz + 0.205))
    tap_neck = mw.tube(neck, 0.012, sides=14, material=round_chrome, name="tap_neck").smooth()
    tap_tip = mw.cylinder(0.014, 0.02, sides=14, material=round_chrome, name="tap_tip").smooth().place(
        "top", at=P(tx, WT + 0.255, tz + 0.205))
    lever = mw.rod(P(tx + 0.014, WT + 0.045, tz), P(tx + 0.085, WT + 0.075, tz + 0.01), 0.006, sides=10,
                   material=round_chrome, name="tap_lever").smooth()
    worktop = mw.group("worktop", tops, sink, drain, upstand, tap_base, tap_neck, tap_tip, lever)

    # ---- splashback tiles ------------------------------------------------------------------
    sp_h = WALLCAB_Y0 - WT
    sp_board = mw.box(CX1 - CX0, sp_h, 0.004, material=grout, name="splash_grout").place("bottom_right_back", at=P(CX0, WT, ZB))
    rows, tsz = 4, sp_h / 4
    cols = int(round((CX1 - CX0) / tsz))
    tw = (CX1 - CX0) / cols
    sp_protos = [shared(mw.box(tw - 0.003, tsz - 0.003, 0.006, material=splash[m], bevel=0.0015, name=f"splash_tile_{'abc'[m]}")) for m in range(3)]
    sp_tiles = []
    for r in range(rows):
        for c in range(cols):
            m = rng.pick((0, 0, 1, 1, 2))
            sp_tiles.append(sp_protos[m].place("bottom_back", at=P(CX0 + tw * (c + 0.5), WT + tsz * r + 0.0015, ZB + 0.004)).named(
                f"splash_tile_{r + 1}_{c + 1}"))
    # One more row behind the hob, up to the hood.
    hi_cols = [c for c in range(cols) if CX0 + tw * (c + 1) > HOB_X - 0.44 and CX0 + tw * c < HOB_X + 0.38]
    hx0, hx1 = CX0 + tw * hi_cols[0], CX0 + tw * (hi_cols[-1] + 1)
    sp_board_hi = mw.box(hx1 - hx0, tsz, 0.004, material=grout, name="splash_grout_high").place("bottom_right_back", at=P(hx0, WT + sp_h, ZB))
    for c in hi_cols:
        m = rng.pick((0, 0, 1, 1, 2))
        sp_tiles.append(sp_protos[m].place("bottom_back", at=P(CX0 + tw * (c + 0.5), WT + tsz * rows + 0.0015, ZB + 0.004)).named(
            f"splash_tile_{rows + 1}_{c + 1}"))
    splashback = mw.group("splashback", sp_board, sp_board_hi, sp_tiles)

    # ---- hob, pot and extractor hood -------------------------------------------------------
    hob_z = ZB + 0.33
    hob = mw.box(0.58, 0.01, 0.50, material=chrome, bevel=0.003, name="hob_plate").place("bottom", at=P(HOB_X, WT, hob_z))
    hob_parts = [hob]
    hy = WT + 0.01
    burner = mw.lathe([(0.04, 0.0), (0.044, 0.004), (0.044, 0.012), (0.03, 0.014), (0.03, 0.02), (0.026, 0.023), (0.0005, 0.023)],
                      sides=24, material=iron, name="burner").smooth()
    spots = [(-0.14, -0.11), (0.14, -0.11), (-0.14, 0.12), (0.14, 0.12)]
    for i, (dx, dz) in enumerate(spots):
        hob_parts.append(burner.place("bottom", at=P(HOB_X + dx, hy, hob_z + dz)).named(f"burner_{i + 1}"))
    # Two cast iron pan supports, each a frame with fingers that reach over the burners.
    for side, sx in (("r", -0.14), ("l", 0.14)):
        gx = HOB_X + sx
        gy = hy + 0.034
        bars = []
        w2, d2 = 0.125, 0.225
        loop = mw.path(P(gx - w2, gy, hob_z - d2), P(gx + w2, gy, hob_z - d2), P(gx + w2, gy, hob_z + d2 + 0.01),
                       P(gx - w2, gy, hob_z + d2 + 0.01), smooth=False, closed=True)
        bars.append(mw.sweep(mw.rect(0.011, 0.011), loop, material=iron))
        zs = [hob_z - d2, hob_z - 0.11 - 0.035, hob_z - 0.11 + 0.035, hob_z + 0.12 - 0.035, hob_z + 0.12 + 0.035, hob_z + d2 + 0.01]
        for z0_, z1_ in ((zs[0], zs[1]), (zs[2], zs[3]), (zs[4], zs[5])):
            bars.append(mw.rod(P(gx, gy, z0_), P(gx, gy, z1_), 0.0055, sides=4, material=iron))
        bars.append(mw.rod(P(gx - w2, gy, hob_z + 0.005), P(gx + w2, gy, hob_z + 0.005), 0.0055, sides=4, material=iron))
        for dz in (-0.11, 0.12):
            for ax in (1, -1):
                bars.append(mw.rod(P(gx + ax * 0.035, gy, hob_z + dz), P(gx + ax * w2, gy, hob_z + dz), 0.0055, sides=4, material=iron))
        for cx_, cz_ in ((-w2, -d2), (w2, -d2), (-w2, d2 + 0.01), (w2, d2 + 0.01)):
            bars.append(mw.box(0.012, 0.034, 0.012, material=iron).place("bottom", at=P(gx + cx_, hy, hob_z + cz_)))
        hob_parts.append(mw.merge(f"pan_support_{side}", *bars))
    # A steel pot with a lid on the back burner on the asset's left.
    px, pz = HOB_X + 0.14, hob_z - 0.11
    pot_y = hy + 0.038
    pot = mw.lathe([(0.0005, 0.0), (0.095, 0.0), (0.10, 0.006), (0.10, 0.12), (0.104, 0.124)], sides=32, material=brushed,
                   name="pot").smooth().place("bottom", at=P(px, pot_y, pz))
    lid = mw.lathe([(0.105, 0.0), (0.105, 0.004), (0.08, 0.016), (0.03, 0.026), (0.0005, 0.028)], sides=32, material=chrome,
                   name="pot_lid").smooth().place("bottom", at=P(px, pot_y + 0.124, pz))
    lid_knob = mw.lathe([(0.008, 0.0), (0.008, 0.012), (0.018, 0.016), (0.018, 0.022), (0.0005, 0.026)], sides=16,
                        material=black_matte, name="pot_lid_knob").smooth().place("bottom", at=P(px, pot_y + 0.15, pz))
    pot_handles = []
    for sgn, nm in ((1, "l"), (-1, "r")):
        hp = mw.arc(P(px + sgn * 0.095, pot_y + 0.10, pz - 0.03), P(px + sgn * 0.135, pot_y + 0.10, pz), P(px + sgn * 0.095, pot_y + 0.10, pz + 0.03))
        pot_handles.append(mw.tube(hp, 0.005, sides=8, material=round_chrome, name=f"pot_handle_{nm}").smooth())
    hob_parts += [pot, lid, lid_knob, pot_handles]

    hood_y = WALLCAB_Y0 + sp_h / 4
    canopy = mw.box(0.72, 0.07, 0.48, material=brushed, bevel=0.006, name="hood_canopy").place(
        "bottom_back", at=P(HOB_X, hood_y, ZB))
    chimney = mw.box(0.30, SLAB_T + WALL_H - hood_y - 0.07, 0.26, material=brushed, bevel=0.004, name="hood_chimney").place(
        "bottom_back", at=P(HOB_X, hood_y + 0.07, ZB))
    hood_lip = mw.box(0.72, 0.014, 0.012, material=chrome, bevel=0.003, name="hood_lip").place(
        "bottom_back", at=P(HOB_X, hood_y + 0.01, ZB + 0.48))
    filt_mat = mw.material("brushed_steel", cutout="slots", scale=0.6, seed=seed)
    filters = [mw.box(0.30, 0.004, 0.34, material=filt_mat, name=f"hood_filter_{nm}").place(
        "top", at=P(HOB_X + sx, hood_y, ZB + 0.24)) for nm, sx in (("r", -0.16), ("l", 0.16))]
    filter_back = mw.box(0.64, 0.004, 0.36, material=black_matte, name="hood_filter_back").place("top", at=P(HOB_X, hood_y + 0.004, ZB + 0.24))
    lamp_mat = mw.material(mw.base(pal.light, roughness=0.3, name="lamp"), glow=pal.light, glow_strength=2.5, seed=seed)
    hood_lamps = [mw.cylinder(0.022, 0.004, sides=16, material=lamp_mat, name=f"hood_lamp_{nm}").place(
        "top", at=P(HOB_X + sx, hood_y, ZB + 0.44)) for nm, sx in (("r", -0.22), ("l", 0.22))]
    hood = mw.group("hood", canopy, chimney, hood_lip)

    # ---- wall cabinets ---------------------------------------------------------------------
    wall_cabs = []

    wc_w = 0.57
    # Two door patterns, because the handle sits on the other side on every second door.
    wc_doors = [shared(mw.box(wc_w - g, WALLCAB_Y1 - WALLCAB_Y0 - g, FRONT_T, material=brushed, bevel=0.003 + 0.0002 * k, name="wallcab_door")) for k in range(2)]

    wc_body = shared(mw.box(wc_w, WALLCAB_Y1 - WALLCAB_Y0, WALLCAB_D, material=carcass_mat, name="wallcab_body"))

    def wall_run(tag: str, x0: float, doors: int) -> None:
        x1 = x0 + wc_w * doors
        wall_cabs.extend(wc_body.place("bottom_right_back", at=P(x0 + wc_w * k, WALLCAB_Y0, ZB)).named(f"wallcab_{tag}_{k + 1}") for k in range(doors))
        zf_ = ZB + WALLCAB_D
        for k in range(doors):
            wall_cabs.append(wc_doors[k % 2].place("bottom_right_back", at=P(x0 + wc_w * k + g / 2, WALLCAB_Y0 + g / 2, zf_)).named(
                f"wallcab_{tag}_door_{k + 1}"))
            hx = x0 + wc_w * k + (wc_w - 0.05 if k % 2 == 0 else 0.05)
            wall_cabs.append(bar_handle(P(hx, WALLCAB_Y0 + 0.06, zf_ + FRONT_T), P(hx, WALLCAB_Y0 + 0.24, zf_ + FRONT_T), round_chrome,
                                        f"wallcab_{tag}_handle_{k + 1}", stand=0.028, r=0.005))
        strip = mw.box(x1 - x0 - 0.1, 0.006, 0.02, material=lamp_mat, name=f"wallcab_{tag}_light").place(
            "top", at=P((x0 + x1) / 2, WALLCAB_Y0, ZB + WALLCAB_D - 0.06))
        wall_cabs.append(strip)

    wall_run("a", CX0, 4)
    wall_run("b", HOB_X + 0.36, 2)

    # ---- fridge ----------------------------------------------------------------------------
    fr_w, fr_h, fr_d = 0.76, 1.98, 0.66
    fr_x = XR + 0.02 + fr_w / 2
    fridge_body = mw.box(fr_w, fr_h - 0.06, fr_d, material=carcass_mat, name="fridge_body").place(
        "bottom_back", at=P(fr_x, FY + 0.06, ZB + 0.02))
    fridge_base = mw.box(fr_w - 0.02, 0.06, fr_d - 0.05, material=black_matte, name="fridge_base").place(
        "bottom_back", at=P(fr_x, FY, ZB + 0.02))
    fzf = ZB + 0.02 + fr_d
    fy0 = FY + 0.06
    freezer_h = 0.64
    fr_freezer = mw.box(fr_w, freezer_h - 0.006, 0.05, material=brushed, round=0.012, name="fridge_door_lower").place(
        "bottom_back", at=P(fr_x, fy0, fzf))
    fr_door = mw.box(fr_w, fr_h - 0.06 - freezer_h, 0.05, material=brushed, round=0.012, name="fridge_door_upper").place(
        "bottom_back", at=P(fr_x, fy0 + freezer_h, fzf))
    hx = fr_x + fr_w / 2 - 0.06
    fr_handles = [
        bar_handle(P(hx, fy0 + freezer_h + 0.08, fzf + 0.05), P(hx, fy0 + freezer_h + 0.62, fzf + 0.05), round_chrome, "fridge_handle_upper", stand=0.045, r=0.011),
        bar_handle(P(hx, fy0 + freezer_h - 0.34, fzf + 0.05), P(hx, fy0 + freezer_h - 0.08, fzf + 0.05), round_chrome, "fridge_handle_lower", stand=0.045, r=0.011),
    ]
    fr_panel = mw.box(0.12, 0.05, 0.004, material=black_gloss, bevel=0.001, name="fridge_panel").place(
        "back", at=P(fr_x - 0.12, fy0 + freezer_h + 0.95, fzf + 0.05))
    fridge = mw.group("fridge", fridge_body, fridge_base, fr_freezer, fr_door, fr_handles, fr_panel)

    # ---- microwave -------------------------------------------------------------------------
    mx = MW_X0 + MW_W / 2
    body = mw.box(MW_W, MW_H, MW_D, material=brushed, bevel=0.006, name="microwave_body").place(
        "bottom_back", at=P(mx, MW_Y0, MW_ZB))
    cav_cy = CAV_Y0 + CAV_H / 2
    vent_side = body.faces("left")
    off = (0.0 - mx, cav_cy - (MW_Y0 + MW_H / 2))
    body = body.knife(mw.rect(CAV_W, CAV_H, round=0.012), on=body.faces("front"), at=off, depth=0)
    body = body.extrude(body.faces("new"), -CAV_D, material=enamel)
    # Vent slots in the side next to the controls.
    body = body.knife(mw.rect(0.006, 0.07, round=0.0025), on=vent_side, at=[(0.05 + 0.014 * k, 0.06) for k in range(8)], depth=0)
    body = body.extrude(body.faces("new"), -0.004, material=black_matte)
    # A black glass face round the opening, level with the control panel.
    fx0, fx1 = MW_X0 + 0.006, CAV_W / 2 + 0.024
    cav_y1 = CAV_Y0 + CAV_H
    face = [
        mw.box(fx1 - fx0, MW_Y0 + MW_H - 0.015 - cav_y1 - 0.001, 0.004, material=black_gloss, name="face_top").place(
            "bottom_right_back", at=P(fx0, cav_y1 + 0.001, MW_ZF)),
        mw.box(fx1 - fx0, CAV_Y0 - 0.001 - MW_Y0 - 0.015, 0.004, material=black_gloss, name="face_bottom").place(
            "top_right_back", at=P(fx0, CAV_Y0 - 0.001, MW_ZF)),
        mw.box(-CAV_W / 2 - 0.001 - fx0, CAV_H + 0.002, 0.004, material=black_gloss, name="face_hinge_side").place(
            "left_back", at=P(-CAV_W / 2 - 0.001, cav_cy, MW_ZF)),
        mw.box(fx1 - CAV_W / 2 - 0.001, CAV_H + 0.002, 0.004, material=black_gloss, name="face_panel_side").place(
            "right_back", at=P(CAV_W / 2 + 0.001, cav_cy, MW_ZF)),
    ]
    latch_slots = [mw.box(0.008, 0.018, 0.001, material=black_matte, name=f"latch_slot_{i + 1}").place(
        "back", at=P(CAV_W / 2 + 0.012, cav_cy + dy, MW_ZF + 0.004)) for i, dy in enumerate((0.07, -0.07))]
    feet = [mw.cylinder(0.016, MW_FOOT, sides=12, material=rubber, name=f"microwave_foot_{i + 1}").place(
        "bottom", at=P(mx + sx * (MW_W / 2 - 0.04), WT, MW_ZB + MW_D / 2 + sz * (MW_D / 2 - 0.045)))
        for i, (sx, sz) in enumerate(((1, 1), (-1, 1), (1, -1), (-1, -1)))]

    # Turntable: a drive hub, a roller ring with three wheels, and the glass plate.
    tc = P(0.0, CAV_Y0, CAV_ZC)
    hub = mw.lathe([(0.02, 0.0), (0.02, 0.005), (0.012, 0.009), (0.0005, 0.009)], sides=12, material=black_matte,
                   name="turntable_hub").place("bottom", at=tc)
    ring = mw.tube(mw.ring(tc.move(up=0.005), 0.10), 0.0025, sides=8, material=black_matte, name="turntable_ring").smooth()
    wheels = [mw.cylinder(0.0045, 0.006, sides=10, material=black_matte, name=f"turntable_wheel_{i + 1}").turn(90, about="front").turn(
        120 * i, about="up").place("bottom", at=P(tc.x + 0.10 * math.cos(math.radians(120 * i + 30)), CAV_Y0,
                                                    tc.z + 0.10 * math.sin(math.radians(120 * i + 30)))) for i in range(3)]
    plate = mw.lathe([(0.0005, 0.0), (0.122, 0.0), (PLATE_R, 0.008), (0.147, 0.010), (0.124, 0.005), (0.0005, 0.005)],
                     sides=48, material=glass, name="turntable_plate").smooth().place("bottom", at=tc.move(up=0.009))

    # Inside details: the cover of the wave guide on the wall next to the controls, and the lamp.
    wave_cover = mw.box(0.002, 0.07, 0.09, material=mw.material("paper", seed=seed), name="wave_guide_cover").place(
        "left", at=P(CAV_W / 2, CAV_Y0 + 0.13, CAV_ZC))
    cav_lamp = mw.box(0.03, 0.002, 0.03, material=lamp_mat, name="microwave_lamp").place(
        "top", at=P(0.11, CAV_Y0 + CAV_H, CAV_ZC - 0.08))

    # Pressed ribs on the back wall and a patch of vent holes on the wall by the hinge.
    rib = shared(mw.box(CAV_W - 0.08, 0.012, 0.003, material=enamel, bevel=0.0012, name="cavity_rib"))
    ribs = [rib.place("back", at=P(0.0, CAV_Y0 + 0.07 + 0.04 * k, MW_ZF - CAV_D)).named(f"cavity_rib_{k + 1}") for k in range(3)]
    hole = shared(mw.box(0.001, 0.005, 0.005, material=black_matte, name="cavity_vent"))
    vents = [hole.place("right", at=P(-CAV_W / 2, CAV_Y0 + 0.15 + 0.011 * r, CAV_ZC - 0.05 + 0.011 * c)).named(f"cavity_vent_{r * 8 + c + 1}")
             for r in range(4) for c in range(8)]

    # Control panel beside the opening.
    pz = MW_ZF
    pcx = (CAV_W / 2 + 0.02 + MW_X0 + MW_W - 0.01) / 2
    pw = MW_X0 + MW_W - 0.012 - (CAV_W / 2 + 0.024)
    panel = mw.box(pw, MW_H - 0.03, 0.005, material=black_gloss, bevel=0.0015, name="control_panel").place(
        "back", at=P(pcx, MW_Y0 + MW_H / 2, pz))
    ppz = pz + 0.005
    ptop = MW_Y0 + MW_H - 0.015
    display = mw.box(pw - 0.022, 0.032, 0.003, material=mw.material(mw.base(pal.display, roughness=0.1, coat=1.0, name="display_glass"), seed=seed),
                     bevel=0.001, name="display").place("back", at=P(pcx, ptop - 0.034, ppz))
    bezel = mw.box(pw - 0.014, 0.040, 0.002, material=chrome, bevel=0.0008, name="display_bezel").place("back", at=P(pcx, ptop - 0.034, ppz))
    buttons = []
    btn = mw.box(0.024, 0.014, 0.005, material=brushed, bevel=0.002)
    for r in range(3):
        for c in range(3):
            buttons.append(btn.place("back", at=P(pcx + (c - 1) * 0.029, ptop - 0.078 - r * 0.021, ppz)).named(f"button_{r * 3 + c + 1}"))
    dial_ring = mw.lathe([(0.027, 0.0), (0.027, 0.003), (0.024, 0.005), (0.0005, 0.005)], sides=28, material=chrome,
                         name="dial_ring").smooth().turn(90, about="left").place("back", at=P(pcx, ptop - 0.170, ppz))
    dial = mw.lathe([(0.021, 0.0), (0.021, 0.014), (0.018, 0.018), (0.0005, 0.018)], sides=28, material=round_chrome,
                    name="dial").smooth().turn(90, about="left").place("back", at=P(pcx, ptop - 0.170, ppz + 0.004))
    dial_mark = mw.box(0.003, 0.012, 0.002, material=black_matte, name="dial_mark").place("back", at=P(pcx, ptop - 0.160, ppz + 0.0215))
    start = mw.box(pw - 0.03, 0.02, 0.005, material=chrome, bevel=0.002, name="start_button").place("back", at=P(pcx, ptop - 0.222, ppz))
    controls = mw.group("controls", panel, bezel, display, buttons, dial_ring, dial, dial_mark, start)

    # The door, built shut and then swung open about its hinge on the microwave's right edge.
    door_w, door_h, door_t = CAV_W / 2 + 0.022 - MW_X0, MW_H - 0.012, 0.028
    dcx = MW_X0 + door_w / 2
    dcy = MW_Y0 + MW_H / 2
    dz0 = pz + 0.005
    slab_d = mw.box(door_w, door_h, door_t, material=black_gloss, bevel=0.003, name="door_slab").place("back", at=P(dcx, dcy, dz0))
    dzf = dz0 + door_t
    fw = 0.045
    skin = [
        mw.box(door_w - 0.004, fw, 0.003, material=brushed, bevel=0.001, name="door_frame_top").place("back", at=P(dcx, dcy + door_h / 2 - fw / 2 - 0.002, dzf)),
        mw.box(door_w - 0.004, fw, 0.003, material=brushed, bevel=0.001, name="door_frame_bottom").place("back", at=P(dcx, dcy - door_h / 2 + fw / 2 + 0.002, dzf)),
        mw.box(fw, door_h - 2 * fw - 0.004, 0.003, material=brushed, bevel=0.001, name="door_frame_hinge_side").place(
            "back", at=P(MW_X0 + fw / 2 + 0.002, dcy, dzf)),
        mw.box(fw + 0.02, door_h - 2 * fw - 0.004, 0.003, material=brushed, bevel=0.001, name="door_frame_handle_side").place(
            "back", at=P(MW_X0 + door_w - (fw + 0.02) / 2 - 0.002, dcy, dzf)),
    ]
    dhx = MW_X0 + door_w - 0.03
    door_handle = bar_handle(P(dhx, dcy - 0.075, dzf + 0.003), P(dhx, dcy + 0.075, dzf + 0.003), round_chrome, "door_handle", stand=0.03, r=0.007)
    # Inner side: a raised frame that fits the opening, a perforated screen, and two latch hooks.
    inner = mw.box(CAV_W - 0.02, CAV_H - 0.02, 0.006, material=black_matte, bevel=0.002, name="door_inner_frame").place(
        "front", at=P(0.0, cav_cy, dz0))
    screen = mw.box(CAV_W - 0.09, CAV_H - 0.08, 0.002, material=black_gloss, name="door_screen").place(
        "front", at=P(0.0, cav_cy, dz0 - 0.006))
    screen_rim = mw.box(CAV_W - 0.07, CAV_H - 0.06, 0.0012, material=mw.material("pewter", seed=seed), name="door_screen_rim").place(
        "front", at=P(0.0, cav_cy, dz0 - 0.006))
    hooks = [mw.box(0.008, 0.014, 0.014, material=black_matte, bevel=0.002, name=f"door_latch_{i + 1}").place(
        "front", at=P(CAV_W / 2 + 0.010, cav_cy + dy, dz0)) for i, dy in enumerate((0.07, -0.07))]
    hinge_pt = P(MW_X0 + 0.004, dcy, dz0 + 0.004)
    door = mw.group("microwave_door", slab_d, skin, door_handle, inner, screen, screen_rim, hooks).turn(-DOOR_OPEN, about="up", around=hinge_pt).move(front=0.003)
    knuckles = [mw.cylinder(0.006, 0.03, sides=12, material=black_matte, name=f"door_hinge_{i + 1}").place(
        "center", at=P(hinge_pt.x, dcy + dy, hinge_pt.z)) for i, dy in enumerate((door_h / 2 - 0.03, -door_h / 2 + 0.03))]
    microwave = mw.group("microwave", body, face, latch_slots, ribs, vents, feet, hub, ring, wheels, plate, wave_cover, cav_lamp, controls, door, knuckles)

    # ---- small things on the worktop -------------------------------------------------------
    props = []
    # Kettle.
    kx, kz = 0.50, ZB + 0.30
    k_base = mw.cylinder(0.092, 0.018, sides=28, material=black_matte, name="kettle_base").smooth().place("bottom", at=P(kx, WT, kz))
    k_body = mw.lathe([(0.0005, 0.0), (0.084, 0.0), (0.089, 0.008), (0.088, 0.05), (0.078, 0.13), (0.064, 0.185), (0.060, 0.195)],
                      sides=32, smooth=True, material=round_chrome, name="kettle_body").smooth().place("bottom", at=P(kx, WT + 0.018, kz))
    ky = WT + 0.018
    k_lid = mw.lathe([(0.061, 0.0), (0.058, 0.008), (0.035, 0.018), (0.0005, 0.021)], sides=32, material=round_chrome,
                     name="kettle_lid").smooth().place("bottom", at=P(kx, ky + 0.193, kz))
    k_knob = ball(0.014, black_matte, "kettle_knob").place("bottom", at=P(kx, ky + 0.211, kz))
    k_spout = mw.tube(mw.path(P(kx - 0.066, ky + 0.14, kz), P(kx - 0.095, ky + 0.165, kz), P(kx - 0.118, ky + 0.195, kz)), 0.02,
                      end_radius=0.011, sides=14, material=round_chrome, name="kettle_spout").smooth()
    k_handle = mw.tube(mw.path(P(kx + 0.055, ky + 0.185, kz), P(kx + 0.11, ky + 0.2, kz), P(kx + 0.145, ky + 0.15, kz),
                               P(kx + 0.135, ky + 0.07, kz), P(kx + 0.084, ky + 0.04, kz)), 0.011, sides=12,
                       material=black_matte, name="kettle_handle").smooth()
    props.append(mw.group("kettle", k_base, k_body, k_lid, k_knob, k_spout, k_handle).turn(-35, about="up", around=P(kx, WT, kz)))

    # Fruit bowl, with two bananas beside it.
    bx, bz = -0.55, ZB + 0.30
    bowl = mw.lathe([(0.045, 0.0), (0.055, 0.004), (0.10, 0.035), (0.135, 0.08)], sides=36, smooth=True, wall=0.005,
                    material=porcelain, name="fruit_bowl").smooth().place("bottom", at=P(bx, WT, bz))
    fruit_mats = {
        "orange": mw.material(mw.base(pal.orange, roughness=0.5, relief=0.3, relief_scale=0.003, name="orange_peel"), seed=seed),
        "apple_red": mw.material(mw.base(pal.apple_red, roughness=0.25, coat=0.4, name="apple_red_skin"), seed=seed),
        "apple_green": mw.material(mw.base(pal.apple_green, roughness=0.25, coat=0.4, name="apple_green_skin"), seed=seed),
    }
    stem_mat = mw.material("bark", tint=pal.stem, seed=seed)
    layout = [("orange", 0.044, 20, 0.009), ("apple_red", 0.044, 140, 0.009), ("orange", 0.044, 255, 0.009),
              ("apple_green", 0.012, 80, 0.062), ("orange", 0.034, 300, 0.058)]
    fruit = []
    for i, (kind, rad, ang, up) in enumerate(layout):
        a = math.radians(ang + rng.jitter(0.0, 8.0))
        c = P(bx + rad * math.cos(a), WT + up, bz + rad * math.sin(a))
        r = 0.036 if kind == "orange" else 0.034
        f = ball(r, fruit_mats[kind], f"{kind}_{i + 1}", sides=18, squash=0.94 if kind == "orange" else 0.9).place("bottom", at=c)
        fruit.append(f)
        if kind != "orange":
            top = f.at("top")
            fruit.append(mw.rod(top.move(down=0.006), top.move(up=0.012, left=0.004), 0.0015, sides=6, material=stem_mat, name=f"stem_{i + 1}"))
    banana_mat = mw.material(mw.base(pal.banana, roughness=0.55, name="banana_skin"), seed=seed)
    for i, dz in enumerate((0.0, 0.034)):
        x0, z0 = bx + 0.20, bz - 0.07 + dz
        yb = WT + 0.0165
        arc = mw.arc(P(x0, yb, z0), P(x0 + 0.085, yb, z0 + 0.03 + dz * 0.3), P(x0 + 0.17, yb, z0))
        fruit.append(mw.tube(arc, 0.0165, sides=10, material=banana_mat, name=f"banana_{i + 1}").smooth())
        for e, t in (("a", 0.0), ("b", 1.0)):
            pt, d = arc.at(t), arc.direction(t)
            sg = -1.0 if t == 0.0 else 1.0
            tip = P(pt.x + sg * d[0] * 0.02, pt.y + sg * d[1] * 0.02, pt.z + sg * d[2] * 0.02)
            back = P(pt.x - sg * d[0] * 0.004, pt.y, pt.z - sg * d[2] * 0.004)
            fruit.append(mw.rod(back, tip, 0.006, sides=6, material=stem_mat, name=f"banana_{i + 1}_tip_{e}"))
    props.append(mw.group("fruit", bowl, fruit))

    # Knife block: an oak block with a sloping face and five knives.
    nx, nz = 1.62, ZB + 0.06
    block = mw.extrude([(0.0, 0.0), (0.17, 0.0), (0.17, 0.09), (0.08, 0.23), (0.0, 0.19)], 0.11, material=walnut, bevel=0.004,
                       name="knife_block").turn(-90, about="up")
    block = block.place("bottom_back", at=P(nx, WT, nz))
    knives = []
    nrm = (0.841, 0.541)   # the sloping face's outward direction as (front, up)
    for i, (dx, t) in enumerate(((-0.03, 0.3), (0.0, 0.3), (0.03, 0.3), (-0.016, 0.72), (0.016, 0.72))):
        fz = nz + 0.17 + (0.08 - 0.17) * t
        fy = WT + 0.09 + (0.23 - 0.09) * t
        a = P(nx + dx, fy - nrm[1] * 0.004, fz - nrm[0] * 0.004)
        b = P(nx + dx, fy + nrm[1] * 0.014, fz + nrm[0] * 0.014)
        c = P(nx + dx, fy + nrm[1] * 0.105, fz + nrm[0] * 0.105)
        knives.append(mw.rod(a, b, 0.008, sides=8, material=round_chrome, name=f"knife_{i + 1}_bolster").smooth())
        knives.append(mw.rod(b, c, 0.0095, sides=8, material=black_matte, name=f"knife_{i + 1}_handle").smooth())
    props.append(mw.group("knives", block, knives))

    # A chopping board leaning against the tiles.
    lean = 14.0
    cb_zf = ZB + 0.010 + 0.02 * math.cos(math.radians(lean)) + 0.38 * math.sin(math.radians(lean)) - 0.0008
    board = mw.box(0.27, 0.38, 0.02, material=oak, bevel=0.004, name="chopping_board").place("bottom_front", at=P(2.12, WT, cb_zf))
    board = board.turn(-lean, about="left", around=P(2.12, WT, cb_zf))
    props.append(board)

    # A pot of cooking tools beside the hob.
    ux, uz = 1.45, ZB + 0.13
    upot = mw.lathe([(0.045, 0.0), (0.05, 0.004), (0.05, 0.13), (0.052, 0.134)], sides=28, wall=0.003, material=round_chrome,
                    name="tool_pot").smooth().place("bottom", at=P(ux, WT, uz))
    tools = []
    for i, (ang, tilt, kind) in enumerate(((20, 0.035, "spoon"), (150, 0.03, "turner"), (260, 0.036, "whisk"))):
        a = math.radians(ang)
        foot = P(ux - 0.02 * math.cos(a), WT + 0.004, uz - 0.02 * math.sin(a))
        head = P(ux + tilt * math.cos(a), WT + 0.27, uz + tilt * math.sin(a))
        tools.append(mw.rod(foot, head, 0.004, sides=8, material=round_chrome, name=f"tool_{kind}_shaft").smooth())
        if kind == "spoon":
            tools.append(ball(0.026, oak, "tool_spoon_head", sides=12, squash=0.45).place("center", at=head.move(up=0.01)))
        elif kind == "turner":
            tools.append(mw.box(0.055, 0.075, 0.004, material=black_matte, bevel=0.0015, name="tool_turner_head").place(
                "bottom", at=head.move(down=0.004)).turn(ang, about="up", around=head))
        else:
            tools.append(ball(0.024, round_chrome, "tool_whisk_head", sides=10, squash=1.6).place("bottom", at=head.move(down=0.006)))
    props.append(mw.group("tools", upot, tools))

    # A clock on the right wall.
    clock_c = P(XR, 1.95, 0.2)
    rim = mw.lathe([(0.15, 0.0), (0.16, 0.006), (0.16, 0.026), (0.15, 0.032)], sides=40, wall=0.012, material=round_chrome,
                   name="clock_rim").smooth().turn(-90, about="front").place("right", at=clock_c)
    clock_face = mw.cylinder(0.148, 0.014, sides=40, material=mw.material("paper", tint=pal.clock_face, seed=seed), name="clock_face").turn(
        -90, about="front").place("right", at=clock_c)
    fc = P(XR + 0.014, clock_c.y, clock_c.z)
    hands = [
        mw.box(0.003, 0.085, 0.012, material=black_matte, name="clock_hand_hour").place("bottom_right", at=fc).turn(50, about="left", around=fc),
        mw.box(0.003, 0.125, 0.008, material=black_matte, name="clock_hand_minute").place("bottom_right", at=fc).turn(-60, about="left", around=fc),
        mw.cylinder(0.01, 0.005, sides=12, material=round_chrome, name="clock_hub").turn(-90, about="front").place("right", at=fc),
    ]
    ticks = [mw.box(0.002, 0.02, 0.006, material=black_matte, name=f"clock_tick_{k + 1}").place(
        "top_right", at=P(XR + 0.014, clock_c.y + 0.138, clock_c.z)).turn(30 * k, about="left", around=fc) for k in range(12)]
    props.append(mw.group("clock", rim, clock_face, hands, ticks))

    # A narrow steel bar along the left wall with two stools.
    bar_z0, bar_len, bar_d, bar_y = -0.5, 1.7, 0.36, 1.02
    bar_top = mw.box(bar_d, 0.04, bar_len, material=top_mat, bevel=0.006, name="bar_top").place(
        "top_left_back", at=P(XL, bar_y, bar_z0))
    bar_legs = [mw.rod(P(XL - bar_d + 0.04, FY, z), P(XL - bar_d + 0.04, bar_y - 0.04, z), 0.02, sides=16, material=round_chrome,
                       name=f"bar_leg_{i + 1}").smooth() for i, z in enumerate((bar_z0 + 0.06, bar_z0 + bar_len - 0.06))]
    bar_feet = [mw.cylinder(0.05, 0.008, sides=20, material=round_chrome, name=f"bar_foot_{i + 1}").smooth().place(
        "bottom", at=P(XL - bar_d + 0.04, FY, z)) for i, z in enumerate((bar_z0 + 0.06, bar_z0 + bar_len - 0.06))]
    seat_mat = mw.material("leather_smooth", tint=pal.black, seed=seed)
    stools = []
    for i, z in enumerate((bar_z0 + 0.42, bar_z0 + 1.22)):
        sx = XL - bar_d - 0.22
        foot = mw.lathe([(0.0005, 0.0), (0.19, 0.0), (0.19, 0.008), (0.05, 0.03), (0.03, 0.04)], sides=32, material=round_chrome,
                        name=f"stool_{i + 1}_foot").smooth().place("bottom", at=P(sx, FY, z))
        post = mw.cylinder(0.022, 0.62, sides=16, material=round_chrome, name=f"stool_{i + 1}_post").smooth().place("bottom", at=P(sx, FY + 0.038, z))
        rest = mw.tube(mw.ring(P(sx, FY + 0.28, z), 0.14), 0.009, sides=10, material=round_chrome, name=f"stool_{i + 1}_footrest").smooth()
        spokes = [mw.rod(P(sx, FY + 0.28, z), P(sx + 0.14 * math.cos(math.radians(a_)), FY + 0.28, z + 0.14 * math.sin(math.radians(a_))), 0.006,
                         sides=8, material=round_chrome, name=f"stool_{i + 1}_spoke_{k + 1}").smooth() for k, a_ in enumerate((45, 165, 285))]
        seat = mw.lathe([(0.0005, 0.0), (0.15, 0.0), (0.17, 0.012), (0.175, 0.04), (0.16, 0.058), (0.0005, 0.066)], sides=32, smooth=True,
                        material=seat_mat, name=f"stool_{i + 1}_seat").smooth().place("bottom", at=P(sx, FY + 0.655, z))
        stools.append(mw.group(f"stool_{i + 1}", foot, post, rest, spokes, seat))
    props.append(mw.group("bar", bar_top, bar_legs, bar_feet, stools))

    # Two shelves with cookbooks and storage jars on the right wall.
    shelf_z0, shelf_len, shelf_d = 0.75, 1.1, 0.22
    book_mats = [mw.material("paper", tint=c, seed=seed) for c in (pal.book_red, pal.book_blue, pal.book_mustard, pal.book_green, pal.book_cream)]
    shelves = []
    for si, sy in enumerate((1.25, 1.62)):
        board_ = mw.box(shelf_d, 0.03, shelf_len, material=oak, bevel=0.003, name=f"shelf_{si + 1}").place("top_right_back", at=P(XR, sy, shelf_z0))
        shelves.append(board_)
        for bi, bzz in enumerate((shelf_z0 + 0.12, shelf_z0 + shelf_len - 0.12)):
            shelves.append(mw.box(shelf_d - 0.04, 0.012, 0.02, material=chrome, bevel=0.002, name=f"shelf_{si + 1}_bracket_{bi + 1}").place(
                "top_right", at=P(XR, sy - 0.03, bzz)))
        z = shelf_z0 + 0.04
        if si == 0:
            for bi in range(15):
                th = rng.pick((0.022, 0.028, 0.034, 0.04))
                hh = rng.pick((0.2, 0.22, 0.235, 0.25))
                dd = rng.pick((0.15, 0.165, 0.18))
                bk = mw.box(dd, hh, th, material=book_mats[rng.pick((0, 1, 2, 3, 4))], bevel=0.002, name=f"book_{bi + 1}").place(
                    "bottom_right_back", at=P(XR + 0.012, sy, z))
                shelves.append(bk)
                z += th + 0.0006
            leaning = mw.box(0.165, 0.23, 0.03, material=book_mats[0], bevel=0.002, name="book_leaning").place("bottom_right_back", at=P(XR + 0.012, sy, z))
            shelves.append(leaning.turn(-14, about="left", around=P(XR + 0.012, sy, z)))
        else:
            for ji, (jr, jh) in enumerate(((0.055, 0.17), (0.05, 0.13), (0.045, 0.1))):
                jz = shelf_z0 + 0.14 + ji * 0.16
                jar = mw.lathe([(0.0005, 0.0), (jr - 0.004, 0.0), (jr, 0.006), (jr, jh - 0.012), (jr - 0.008, jh)], sides=28, material=porcelain,
                               name=f"jar_{ji + 1}").smooth().place("bottom", at=P(XR + 0.11, sy, jz))
                jlid = mw.lathe([(jr - 0.004, 0.0), (jr - 0.002, 0.012), (0.012, 0.018), (0.012, 0.03), (0.0005, 0.032)], sides=28, material=round_chrome,
                                name=f"jar_{ji + 1}_lid").smooth().place("bottom", at=P(XR + 0.11, sy + jh, jz))
                shelves += [jar, jlid]
            stack = shelf_z0 + shelf_len - 0.2
            for bi, (hh, m) in enumerate(((0.035, 1), (0.03, 2), (0.026, 4))):
                shelves.append(mw.box(0.17 - 0.01 * bi, hh, 0.24 - 0.012 * bi, material=book_mats[m], bevel=0.002, name=f"book_flat_{bi + 1}").place(
                    "bottom_right", at=P(XR + 0.015, sy + sum(h_ for h_, _ in ((0.035, 1), (0.03, 2), (0.026, 4))[:bi]), stack)))
    props.append(mw.group("shelves", shelves))

    # A framed picture above the bar on the left wall: plain colour fields.
    pc = P(XL, 1.62, bar_z0 + bar_len / 2)
    frame = mw.box(0.03, 0.62, 0.92, material=walnut, bevel=0.004, name="picture_frame").place("left", at=pc)
    canvas = mw.box(0.006, 0.54, 0.84, material=mw.material("paper", tint=pal.art_ground, seed=seed), name="picture_ground").place(
        "left", at=pc.move(right=0.028))
    fields = []
    for fi, (col, hh, ww, dy, dz) in enumerate(((pal.splash_a, 0.30, 0.26, 0.06, -0.22), (pal.orange, 0.22, 0.22, -0.08, 0.08),
                                               (pal.tile_dark, 0.12, 0.34, 0.14, 0.2))):
        fields.append(mw.box(0.002, hh, ww, material=mw.material("paper", tint=col, seed=seed), name=f"picture_field_{fi + 1}").place(
            "left", at=pc.move(right=0.034, up=dy, front=dz)))
    props.append(mw.group("picture", frame, canvas, fields))

    mw.allow("hidden_parts", reason="a room seen from inside: the film camera sees parts that the five outside views cannot")
    mw.allow("glow_unlit", hood_lamps, reason="the hood lamps shine down on the hob; the film camera sees them from below")
    mw.allow("glow_unlit", cav_lamp, reason="the lamp is on the ceiling of the cooking space; the film camera ends inside and sees it")

    return mw.asset(
        "chrome_kitchen",
        room, cab, oven_clock, worktop, splashback, hob_parts, hood, filters, filter_back, hood_lamps, wall_cabs, fridge, microwave, props,
        palette=pal, style="realistic", budget=90000,
    )
