"""A rigid test leaf with a stationary lamp socket and asymmetric brass handle."""

import meshwright as mw


def doorway(prefix="", modern=False):
    palette = mw.palette(
        {
            "stone": "#778596",
            "oak": "#9e5035",
            "iron": "#243144",
            "brass": "#ffc34f",
            "cap": "#485873",
        }
    )

    if modern:
        palette = mw.palette(
            {
                "stone": "#292b2c",
                "cap": "#242729",
                "iron": "#17191c",
                "oak": "#895e41",
                "brass": "#dbab70",
            }
        )

    def box(name, color, size, x, y, z=0):
        return mw.box(*size, color=color, name=prefix + name).place(
            "bottom", at=mw.ORIGIN.move(left=x, up=y, front=z)
        )

    posts = []
    for side, x in [("west", -0.60), ("east", 0.60)]:
        posts.append(box(side, palette.stone, (0.2, 2, 0.24), x, 0))
        posts.append(box(side + "_foot", palette.cap, (0.21, 0.2, 0.3), x, 0))
    beam = box("lintel", palette.cap, (1.45, 0.19, 0.3), 0, 2)
    lamp = mw.socket(prefix + "lantern", beam.at("top"), facing="up")
    boards = [
        box("board_" + str(i), palette.oak, (0.154, 1.98, 0.06), -0.4 + 0.16 * i, 0.01)
        for i in range(6)
    ]
    braces = [
        box("strap_" + str(i), palette.iron, (0.96, 0.09, 0.02), 0, y, 0.04)
        for i, y in enumerate([0.25, 1.67])
    ]
    latch = box("latch", palette.brass, (0.13, 0.11, 0.06), 0.34, 0.95, 0.06)
    rear = box("rear_latch", palette.brass, (0.13, 0.11, 0.06), 0.34, 0.95, -0.06)
    if modern:
        braces = [box("backing", palette.iron, (0.95, 1.97, 0.012), 0, 0.015, -0.022)]
        for i, z in enumerate((-0.054, 0.054)):
            for j, y in enumerate((0.735, 1.285)):
                braces.append(
                    box(f"mount_{i}_{j}", palette.iron, (0.044, 0.04, 0.06), 0.34, y, z)
                )
        for i, z in enumerate([-0.032, 0.032]):
            braces.extend(
                [
                    box(
                        f"edge_{i}",
                        palette.brass,
                        (0.007, 1.97, 0.007),
                        0.235,
                        0.015,
                        z,
                    ),
                    box(f"kick_{i}", palette.iron, (0.951, 0.104, 0.012), 0, 0.014, z),
                ]
            )
        latch = mw.cylinder(
            0.021, 0.71, sides=24, color=palette.brass, name=prefix + "latch"
        ).move(left=0.34, up=1.025, front=0.087)
        rear = box(
            "rear_latch", palette.brass, (0.032, 0.71, 0.036), 0.34, 0.67, -0.087
        )
    pin = box("hinge", palette.iron, (0.04, 0.2, 0.04), -0.49, 0.9)
    leaf = mw.group(prefix + "gate_leaf", *boards, *braces, latch, rear, pin).hinge(
        at=mw.ORIGIN.move(right=0.49, up=1), about="down", max=100
    )
    return palette, [*posts, beam, leaf, lamp]


def build(seed: int = 0) -> mw.Asset:
    palette, parts = doorway()
    return mw.asset("courtyard", *parts, budget=300, palette=palette)
