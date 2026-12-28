"""Meshwright AeroCab 29. Twin rails, four ducted lift fans, wraparound glass."""

from foundry import mw, export, Path, sin, cos, tau
import sys

parts = []


def add(kind, fn, *args, **kw):
    p = fn(*args, color="#777777", name=kind + "_" + str(len(parts)), **kw)
    parts.append(p)


def panel(k, x, y, z, w, h, d, b=0.012):
    add(k, mw.box, w, h, d, bevel=min(b, w * 0.35, h * 0.35, d * 0.35))
    parts[-1] = parts[-1].move(left=x, up=y, front=z)


def hull(k, sections, r):
    add(
        k,
        mw.loft,
        [
            mw.section((0, y, z), w, h, round=r, w_along="left")
            for z, y, w, h in sections
        ],
        sides=32,
    )


def rim(k, x, y, z, r, s):
    add(k, mw.tube, mw.ring((x, y, z), r), s, sides=10)


def line(k, pts, w):
    add(k, mw.tube, mw.path(pts), w, sides=10)


hull(
    "paint",
    [
        (-2.23, 0, 1.62, 0.35),
        (-2.12, 0, 1.91, 0.55),
        (-1.7, 0, 2.01, 0.62),
        (-1.16, 0, 2.04, 0.66),
        (-0.4, 0, 1.88, 0.58),
        (0.7, 0, 1.93, 0.62),
        (1.32, 0, 2.06, 0.57),
        (1.92, 0, 1.97, 0.45),
        (2.23, 0, 1.66, 0.28),
    ],
    0.31,
)
hull(
    "window",
    [
        (-1.72, 0.33, 1.52, 0.13),
        (-1.08, 0.33, 1.68, 0.76),
        (-0.72, 0.33, 1.63, 1.01),
        (0.11, 0.33, 1.61, 1.06),
        (0.54, 0.33, 1.68, 0.85),
        (1.39, 0.33, 1.69, 0.039),
    ],
    0.51,
)
panel("paint", 0, 0.844, -0.32, 1.27, 0.067, 1.18)
panel("iron", 0, 0.907, -0.1, 0.82, 0.065, 0.27)
panel("amber", 0, 0.973, -0.1, 0.68, 0.093, 0.171)
panel("iron", 0, -0.27, 0, 1.59, 0.27, 3.81, 0.09)
panel("rubber", 0, 0.019, 2.19, 1.75, 0.22, 0.122, 0.036)
panel("beam", 0, 0.095, 2.256, 1.68, 0.025, 0.022)
panel("rubber", 0, 0.041, -2.2, 1.78, 0.32, 0.146, 0.036)
panel("tail", 0, 0.097, -2.281, 1.71, 0.053, 0.028)
panel("tail", 0, -0.026, -2.281, 1.63, 0.021, 0.027)
panel("paint", 0, -0.043, -2.304, 0.46, 0.139, 0.03)
for i in range(12):
    panel("iron", -0.478 + i * 0.087, -0.066, 2.265, 0.014, 0.106, 0.023)
    panel("rubber", 0, -0.408, -1.71 + i * 0.306, 1.24, 0.09, 0.059)
for s in [-1, 1]:
    x = s * 0.84
    line(
        "paint",
        [
            (x, 0.29, -1.65),
            (x * 0.89, 0.744, -0.92),
            (x * 0.74, 0.858, -0.56),
            (x * 0.75, 0.848, 0.1),
            (x, 0.331, 1.37),
        ],
        0.045,
    )
    line(
        "chrome",
        [(s * 1.014, 0.17, -1.79), (s * 0.97, 0.19, -0.22), (s * 1.004, 0.19, 1.69)],
        0.022,
    )
    line(
        "rubber",
        [(s * 0.99, 0.14, -0.51), (s * 0.82, 0.41, -0.46), (s * 0.75, 0.813, -0.44)],
        0.044,
    )
    panel("amber", s * 0.91, 0.01, 2.05, 0.072, 0.048, 0.27)
    panel("beam", s * 0.712, 0.023, 2.255, 0.299, 0.086, 0.032)
    panel("beam", s * 0.588, -0.184, 1.989, 0.241, 0.061, 0.035)
    panel("paint", s * 1.02, 0.39, 0.71, 0.24, 0.11, 0.23, 0.04)
    panel("amber", s * 1.122, 0.412, 0.782, 0.05, 0.03, 0.047)
    panel("rubber", s * 0.943, -0.047, 0.01, 0.077, 0.352, 1.556)
    panel("paint", s * 0.98, -0.05, 0.033, 0.057, 0.299, 1.507)
    panel("chrome", s * 1.02, 0.04, -0.425, 0.032, 0.049, 0.288)
    panel("rubber", s * 0.634, 0.426, -1.75, 0.083, 0.32, 0.114)
    panel("paint", 0, 0.601, -1.79, 2.03, 0.082, 0.254) if s == 1 else None
    for z in [-1.37, 1.344]:
        x = 1.085 * s
        panel("iron", x, -0.095, z, 0.49, 0.32, 0.838, 0.08)
        panel("paint", x, 0.123, z, 0.55, 0.17, 0.88, 0.063)
        for i in range(7):
            panel("rubber", x, 0.211, z - 0.28 + i * 0.081, 0.395, 0.027, 0.036)
        for y, r, w, k in [
            (-0.286, 0.387, 0.069, "rubber"),
            (-0.379, 0.39, 0.041, "chrome"),
            (-0.44, 0.334, 0.045, "rubber"),
            (-0.47, 0.307, 0.02, "beam"),
            (-0.48, 0.19, 0.017, "amber"),
        ]:
            rim(k, x, y, z, r, w)
        for i in range(14):
            a = i * tau / 14
            line(
                "iron",
                [
                    (x, -0.49, z),
                    (x + 0.166 * cos(a), -0.49, z + 0.166 * sin(a)),
                    (x + 0.303 * cos(a + 0.3), -0.47, z + 0.303 * sin(a + 0.3)),
                ],
                0.021,
            )
        panel("chrome", x, -0.51, z, 0.164, 0.089, 0.164)
        for i in range(5):
            panel(
                "amber", x + s * 0.276, 0.108, z - 0.22 + i * 0.102, 0.028, 0.059, 0.035
            )
export(mw.asset("aerocab", *parts, style="neutral"), Path(sys.argv[1]) / "taxi")
