"""Nara, maintenance runner. All garment dimensions below are in metres."""

import meshwright as mw
import numpy as np
from foundry import export, Model, Path
import sys, json

out = Path(sys.argv[1])
p = mw.person(
    "female",
    height=1.78,
    age=32,
    detail="high",
    anatomy=False,
    expressions=None,
    name="nara",
)
parts = []
amber = "#ee9c23"
coal = "#292536"
silver = "#bfc6d3"


def cloth(part, over=None):
    g = p.bind(
        part,
        follow_skin=True,
        over=over,
        push=part.name == "shell",
        push_limit=36.0,
        clearance=0.004,
    )
    parts.append(g)
    return g


def seam(name, rings, c, over=None):
    return cloth(
        mw.loft(
            [mw.section((0, y, z), w, d, round=0.87) for y, z, w, d in rings],
            sides=56,
            color=c,
            name=name,
        ),
        over,
    )


coat = seam(
    "shell",
    [
        (0.827, 0.023, 0.48, 0.374),
        (0.845, 0.023, 0.47, 0.367),
        (0.90, 0.022, 0.459, 0.358),
        (0.964, 0.02, 0.45, 0.342),
        (1.02, 0.018, 0.412, 0.324),
        (1.04, 0.018, 0.387, 0.285),
        (1.13, 0.018, 0.325, 0.255),
        (1.18, 0.021, 0.36, 0.287),
        (1.24, 0.029, 0.373, 0.32),
        (1.31, 0.03, 0.392, 0.322),
        (1.38, 0.025, 0.42, 0.281),
        (1.429, 0.02, 0.422, 0.246),
        (1.47, 0.02, 0.358, 0.194),
        (1.5, 0.023, 0.179, 0.16),
    ],
    amber,
)
seam("belt", [(1.017, 0.018, 0.429, 0.336), (1.073, 0.018, 0.416, 0.326)], coal, coat)
seam("trim", [(0.85, 0.023, 0.482, 0.378), (0.865, 0.023, 0.48, 0.378)], silver, coat)
seam(
    "hood",
    [
        (1.407, -0.012, 0.39, 0.337),
        (1.445, -0.012, 0.426, 0.38),
        (1.485, -0.012, 0.386, 0.388),
        (1.497, -0.012, 0.338, 0.373),
        (1.51, -0.012, 0.298, 0.349),
    ],
    coal,
    coat,
)
seam("hood_edge", [(1.496, -0.012, 0.365, 0.409), (1.523, -0.012, 0.322, 0.38)], amber)


def at(b):
    return np.array(tuple(b), float)


for s, k in [("Left", 1), ("Right", -1)]:

    def tube(name, pts, radii, c):
        return cloth(
            mw.tube(
                mw.path([tuple(v) for v in pts], smooth=False),
                radii[0],
                radii=radii,
                sides=32,
                color=c,
                name=name + s,
            )
        )

    a, b, c = [at(p.bone(s + n).head) for n in ["UpperArm", "LowerArm", "Hand"]]
    arm = np.array(
        [
            a + (b - a) * t
            for t in [-0.13, 0.03, 0.25, 0.45, 0.51, 0.57, 0.62, 0.77, 0.95]
        ]
        + [
            b + (c - b) * t
            for t in [0.04, 0.2, 0.32, 0.43, 0.49, 0.57, 0.72, 0.91, 1.0]
        ]
    )
    tube(
        "sleeve",
        arm,
        [
            0.066,
            0.094,
            0.092,
            0.083,
            0.09,
            0.08,
            0.087,
            0.073,
            0.071,
            0.076,
            0.079,
            0.071,
            0.064,
            0.074,
            0.063,
            0.07,
            0.055,
            0.05,
        ],
        amber,
    )
    for i, t in enumerate([0.25, 0.34]):
        tube(
            f"band{i}",
            [a + (b - a) * f for f in (t, t + 0.067)],
            [0.095, 0.094],
            silver if i else coal,
        )
    tube(
        "cuff",
        [b + (c - b) * t for t in (0.81, 0.84, 1.01)],
        [0.069, 0.069, 0.052],
        coal,
    )
    a, b, c = [at(p.bone(s + n).head) for n in ["UpperLeg", "LowerLeg", "Foot"]]
    leg = [a + (b - a) * t for t in [-0.06, 0, 0.22, 0.48, 0.74, 0.88, 0.96]] + [
        b + (c - b) * t for t in [0.05, 0.15, 0.23, 0.41, 0.58, 0.82, 1.0]
    ]
    tube(
        "pants",
        leg,
        [
            0.105,
            0.11,
            0.112,
            0.107,
            0.088,
            0.086,
            0.079,
            0.088,
            0.077,
            0.083,
            0.074,
            0.065,
            0.064,
            0.059,
        ],
        coal,
    )
    tube(
        "boot",
        [b + (c - b) * t for t in (0.47, 0.52, 0.59, 0.9, 1.06)],
        [0.089, 0.09, 0.084, 0.072, 0.076],
        "#161623",
    )
    tube("buckle", [b + (c - b) * t for t in (0.57, 0.595)], [0.089, 0.089], silver)
    for name, h, y, col in [
        ("sole", 0.041, 0.021, coal),
        ("leather", 0.114, 0.085, "#212133"),
    ]:
        parts.append(
            mw.box(0.146, h, 0.326, bevel=h * 0.29, name=name + s, color=col)
            .move(left=c[0], up=y, front=0.10)
            .on(p.bone(s + "Foot"))
        )
for name, x, y, z, w, h, d, col in [
    ("pack", 0, 1.24, -0.157, 0.294, 0.371, 0.138, coal),
    ("flap", 0, 1.341, -0.222, 0.267, 0.124, 0.043, "#4a4852"),
    ("pack_led", 0, 1.341, -0.247, 0.184, 0.013, 0.008, "#89ddff"),
    ("module", 0, 1.184, -0.225, 0.224, 0.127, 0.036, "#131324"),
    ("lock", 0, 1.226, -0.247, 0.126, 0.031, 0.018, silver),
]:
    parts.append(
        mw.box(w, h, d, bevel=min(d, w, h) * 0.22, color=col, name=name)
        .move(left=x, up=y, front=z)
        .on(p.bone("Chest"))
    )
for k in [-1, 1]:
    cloth(
        mw.tube(
            mw.path(
                (k * 0.13, 1.032, 0.134),
                (k * 0.14, 1.306, 0.169),
                (k * 0.146, 1.45, 0.095),
                (k * 0.131, 1.493, 0.008),
                (k * 0.12, 1.445, -0.09),
                (k * 0.12, 1.251, -0.14),
            ),
            0.022,
            sides=14,
            color=coal,
            name="strap" + str(k + 2),
        )
    )
# Zip, sealed placket and reflective chest piping follow the shell.
for num, x in enumerate([-0.013, 0.0, 0.013]):
    cloth(
        mw.tube(
            mw.path(
                [
                    (x, y, z)
                    for y, z in [
                        (0.84, 0.218),
                        (0.954, 0.198),
                        (1.026, 0.185),
                        (1.13, 0.151),
                        (1.21, 0.184),
                        (1.307, 0.198),
                        (1.378, 0.171),
                        (1.432, 0.151),
                    ]
                ],
                smooth=False,
            ),
            0.004 if x else 0.008,
            sides=8,
            color=silver if x else coal,
            name=f"zip{num}",
        )
    )
walk = p.clip("walk")
idle = p.clip("idle")
export(mw.asset("courier", p, *parts, style="neutral"), out / "courier")
model = Model(out / "courier.glb")
names = [model.g["nodes"][i]["name"] for i in model.g["skins"][0]["joints"]]
print(len(names), names[:20])
report = p.fit(coat, clips=[walk])
(out / "fit.json").write_text(json.dumps(report, default=str))
print("Fit", str(report)[:320])
print(len(walk.keys), walk.speed_mps, len(idle.keys))
