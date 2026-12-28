"""Retro cartoon toy rocket with smooth lathe fuselage, three fins, porthole window, and glowing exhaust."""

import math
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    fin_spin = rng.uniform(-8.0, 8.0)

    pal = mw.palette(
        {
            "hull_cream": "#e8dfd0",
            "stripe_red": "#d63e34",
            "fin_red": "#c8352c",
            "brass": "#d9b04c",
            "steel": "#aeb6c0",
            "glass_blue": "#66c4e8",
            "engine_iron": "#5c626c",
            "flame_glow": "#ffaa33",
            "shadow": "#3a4a6a",
            "ink": "#1d1b22",
        }
    )

    mat_hull = mw.material(
        "steel", coating="paint", coating_tint=pal.hull_cream, wear=0.22, grime=0.10, seed=seed
    )
    mat_red = mw.material(
        "steel", coating="paint", coating_tint=pal.stripe_red, wear=0.28, grime=0.12, seed=seed
    )
    mat_fin = mw.material(
        "steel", coating="paint", coating_tint=pal.fin_red, wear=0.30, grime=0.15, seed=seed
    )
    mat_brass = mw.material("brass", tint=pal.brass, wear=0.35, grime=0.10, seed=seed)
    mat_steel = mw.material("steel", tint=pal.steel, wear=0.30, grime=0.12, seed=seed)
    mat_glass = mw.material("glazed_ceramic", tint=pal.glass_blue, wear=0.05, grime=0.0, seed=seed)
    mat_engine = mw.material("cast_iron", tint=pal.engine_iron, wear=0.35, grime=0.25, seed=seed)
    mat_flame = mw.material(
        "glazed_ceramic",
        tint=pal.flame_glow,
        glow=pal.flame_glow,
        glow_strength=2.8,
        seed=seed,
    )

    # 1. Smooth turned fuselage body (gentle barrel curve keeping lathe UV stretch < 1.5x in PBR)
    fuselage_profile = [
        (0.152, 0.00),
        (0.186, 0.10),
        (0.208, 0.24),
        (0.214, 0.38),
        (0.204, 0.50),
        (0.178, 0.60),
        (0.148, 0.68),
    ]
    body = (
        mw.lathe(fuselage_profile, sides=20, material=mat_hull, name="fuselage")
        .smooth()
        .place("bottom", at=mw.Point(0.0, 0.28, 0.0))
    )

    # Painted decorative red belly band wrapping the fuselage
    red_band = (
        body.band(0.14, 0.27, thickness=0.008, color=pal.stripe_red, name="red_stripe")
        .material(mat_red)
        .smooth()
    )

    # Single smooth turned red nose cone + brass spire tip (continuous silhouette, zero stacked rings)
    nose_cone = (
        mw.lathe(
            [
                (0.148, 0.000),
                (0.134, 0.055),
                (0.112, 0.115),
                (0.086, 0.170),
                (0.060, 0.215),
                (0.040, 0.252),
            ],
            sides=20,
            material=mat_red,
            name="nose_cone",
        )
        .smooth()
        .place("bottom", at=body.at("top").move(down=0.005))
    )

    nose_tip = (
        mw.lathe(
            [
                (0.040, 0.00),
                (0.028, 0.022),
                (0.016, 0.044),
                (0.024, 0.064),
                (0.018, 0.080),
                (0.0, 0.090),
            ],
            sides=24,
            material=mat_brass,
            name="nose_tip",
        )
        .smooth()
        .place("bottom", at=nose_cone.at("top").move(down=0.004))
    )

    # 2. Three chunky swept fins evenly spaced at 120 deg (one back, two front-left / front-right)
    fin_outline = [
        (0.13, 0.28),
        (0.25, 0.05),
        (0.34, 0.05),
        (0.34, 0.18),
        (0.28, 0.37),
        (0.19, 0.54),
        (0.13, 0.52),
    ]
    fin_blade = (
        mw.extrude(fin_outline, 0.044, material=mat_fin, bevel=0.010, name="fin_blade")
        .place("bottom_right", at=mw.Point(0.13, 0.05, 0.0))
    )
    fin_pod = (
        mw.lathe(
            [
                (0.028, 0.00),
                (0.038, 0.030),
                (0.040, 0.095),
                (0.036, 0.155),
                (0.026, 0.200),
            ],
            sides=16,
            material=mat_steel,
            name="fin_pod",
        )
        .smooth()
        .place("bottom", at=mw.Point(0.312, 0.0, 0.0))
    )
    fin_pod_tip = (
        mw.lathe(
            [(0.026, 0.0), (0.018, 0.022), (0.0, 0.040)],
            sides=16,
            material=mat_brass,
            name="fin_pod_tip",
        )
        .smooth()
        .place("bottom", at=fin_pod.at("top").move(down=0.004))
    )
    fin_unit = mw.group("fin", fin_blade, fin_pod, fin_pod_tip)
    # Start at 90 deg: fins sit at 90 (-Z back), 210 (front-right), 330 (front-left) -> front (+Z) wide open!
    fins = fin_unit.around(3, about="up", at=mw.ORIGIN, start=90.0 + fin_spin, name="fins")

    # 3. Round porthole window on the front (+Z)
    port_y = 0.69
    port_z = 0.206
    port_rim = (
        mw.lathe(
            [
                (0.072, 0.00),
                (0.088, 0.006),
                (0.090, 0.020),
                (0.082, 0.032),
                (0.064, 0.036),
            ],
            sides=16,
            material=mat_brass,
            name="porthole_rim",
        )
        .smooth()
        .turn(90, about="left")
        .place("center", at=mw.Point(0.0, port_y, port_z))
    )

    dome_pts: list[tuple[float, float]] = [(0.064, 0.0)]
    for i in range(1, 6):
        t = i / 5.0
        ang = t * (math.pi * 0.5)
        dome_pts.append((0.064 * math.cos(ang), 0.028 * math.sin(ang)))
    port_glass = (
        mw.lathe(dome_pts, sides=16, material=mat_glass, name="porthole_glass")
        .smooth()
        .turn(90, about="left")
        .place("back", at=mw.Point(0.0, port_y, port_z - 0.004))
    )

    # 4. Flared engine nozzle bell + bright glowing thruster exhaust plume (visible in all views!)
    nozzle = (
        mw.lathe(
            [
                (0.132, 0.00),
                (0.112, 0.042),
                (0.098, 0.082),
                (0.118, 0.112),
            ],
            sides=16,
            material=mat_engine,
            name="engine_nozzle",
        )
        .smooth()
        .place("top", at=body.at("bottom").move(up=0.022))
    )

    exhaust_core = (
        mw.lathe(
            [
                (0.012, 0.000),
                (0.036, 0.045),
                (0.060, 0.095),
                (0.082, 0.148),
                (0.088, 0.195),
            ],
            sides=20,
            material=mat_flame,
            name="exhaust_glow",
        )
        .smooth()
        .outline(None)
        .place("top", at=nozzle.at("bottom").move(up=0.032))
    )

    porthole = mw.group("porthole", port_rim, port_glass)
    propulsion = mw.group("propulsion", nozzle, exhaust_core)

    return mw.asset(
        "toy_rocket",
        body,
        red_band,
        nose_cone,
        nose_tip,
        fins,
        porthole,
        propulsion,
        palette=pal,
        detail="medium",
        style="toon",
        toon=mw.toon(
            bands=3,
            shadow=pal.shadow,
            shadow_amount=0.35,
            rim=0.32,
            outline=0.010,
            outline_color=pal.ink,
        ),
        budget=5500,
    )
