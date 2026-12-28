"""The owner repairs old mechanisms too. Drawings are original atlas art."""

from parts import (
    Image,
    ImageDraw,
    ImageFont,
    R,
    V,
    X,
    Y,
    Z,
    arc,
    ball,
    box,
    brass,
    cable,
    coal,
    cos,
    ink,
    iron,
    ivory,
    mesh,
    orange,
    out,
    pi,
    ram,
    red,
    ring,
    rng,
    rod,
    ry,
    rz,
    sin,
    tau,
    tin,
    tube,
    wine,
)

from bench import bottle, icicle


def graphics():
    mono = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"
    heavy = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
    rust = "#b64523"
    mint = "#64ffeb"
    aqua = "#32a6aa"
    parchment = "#e3c692"
    dims = (1024, 640)
    atlas = Image.new("RGB", (2048, 1920))
    for slot in range(6):
        art = Image.new(
            "RGB",
            dims,
            ["#061113", "#080b0e", parchment, "#d8c18f", "#101517", "#1a2228"][slot],
        )
        d = ImageDraw.Draw(art)

        def label(x, y, title, pt, color=mint, font=mono, d=d):
            d.text((x, y), title, fill=color, font=ImageFont.truetype(font, pt))

        def circle(x, y, r, col, w=2, d=d):
            d.ellipse((x - r, y - r, x + r, y + r), outline=col, width=w)

        if slot in (0, 1):
            for x in range(8, 1024, 32):
                d.line((x, 0, x, 640), fill="#123334")
            for y in range(8, 640, 32):
                d.line((0, y, 1024, y), fill="#102e30")
            label(
                25,
                24,
                ["VISUAL CORTEX    /    ALIGN", "NARA   /   SECOND IMPRESSION"][slot],
                43,
                mint,
                heavy,
            )
            label(27, 565, "V P R     +    052     /   02     DUPLEX       NC-17", 27)
            d.rectangle((25, 90, 998, 537), outline=aqua, width=4)
            for j in range(6):
                x, y = 282, 318
                circle(
                    x,
                    y,
                    [33, 69, 75, 127, 164, 180][j],
                    [rust, mint, mint, aqua, mint, aqua][j],
                    3,
                )
            for j in range(96):
                a = tau * j / 96
                r = R(78, 116)
                d.line(
                    (
                        x + r * cos(a),
                        y + r * sin(a),
                        x + 125 * cos(a),
                        y + 125 * sin(a),
                    ),
                    fill=aqua,
                    width=3,
                )
                if j % 2 == 0:
                    d.line(
                        (
                            x + 183 * cos(a),
                            y + 183 * sin(a),
                            x + 194 * cos(a),
                            y + 194 * sin(a),
                        ),
                        fill=mint,
                        width=3,
                    )
            d.line((55, 318, 506, 318), fill=mint, width=2)
            d.line((282, 103, 282, 531), fill=mint, width=2)
            hot = "#ffae52"
            for j in range(25):
                x = 548 + 16 * j
                d.rectangle((x, 151, x + 9, 232), fill=mint if j < 19 else hot)
            for i, title in enumerate(
                ["OCULAR   0.839", "RETAIN   1.000", "CYCLE    02 / 02"]
            ):
                label(547, 256 + i * 49, title, 34, hot if i == 2 else aqua)
            d.line(
                [
                    (
                        550 + i,
                        466
                        + 21 * sin(i * 0.12)
                        + 42 * sin(i * 0.35) * cos(i * 0.047) ** 12,
                    )
                    for i in range(407)
                ],
                fill=mint,
                width=3,
            )
        elif slot == 2:
            black = "#271b19"
            label(39, 25, "VESPER   /   OPTICS", 62, black, heavy)
            label(40, 117, "WORK ORDER     004061     -    SECOND CAST", 32, black)
            d.line((40, 188, 972, 188), fill=black, width=4)
            label(35, 213, "NARA", 118, black, heavy)
            label(44, 366, "KEEP ORIGINAL ONLY UNTIL", 33, rust)
            label(44, 410, "REPLACEMENT IS AWAKE", 33, rust)
            d.rectangle((686, 221, 959, 472), outline=rust, width=7)
            label(715, 226, "02", 156, rust, heavy)
            for x in range(38, 969, 6):
                d.line((x, 535, x, 598), fill=black, width=rng.randint(1, 7))
        elif slot == 3:
            ink = "#3d281b"
            label(37, 19, "III   /   BOMBYX   -   1.92 V", 41, ink)
            for s in [-1, 1]:
                for j in range(36):
                    a = j / 35
                    d.line(
                        [
                            (512, 300),
                            (512 + s * (188 + 167 * a), 96 + 126 * a),
                            (512 + s * (230 + 109 * a), 250 + 61 * a),
                            (512, 358),
                        ],
                        fill=ink,
                        width=2,
                    )
                    d.line(
                        [
                            (512, 330),
                            (512 + s * (291 - 157 * a), 331 + 156 * a),
                            (512 + s * 101, 429),
                            (512, 330),
                        ],
                        fill=ink,
                        width=2,
                    )
                circle(512 + s * 197, 221, 53, rust, 9)
                circle(512 + s * 152, 382, 31, rust, 5)
            d.ellipse((482, 221, 542, 451), fill=ink)
            label(59, 532, "FIG  /  4    Modified spring drive", 37, rust)
        elif slot == 4:
            d.rectangle((17, 13, 1007, 626), outline="#e49a2b", width=12)
            for x in range(67, 961, 87):
                for y in [51, 477]:
                    d.polygon(
                        [(x, y + 77), (x + 42, y + 77), (x + 73, y), (x + 31, y)],
                        fill="#eeaa42",
                    )
            label(66, 158, "BIOSTATIC", 138, "#eca446", heavy)
            label(71, 349, "THERMAL SEAL    /    -36 C", 52, "#c5bea4")
        else:
            label(38, 27, "09    -    VESPER", 88, "#e4923b", heavy)
            label(42, 173, "O C U L A R   S E R V I C E", 42, "#ddd8cb")
            for i in range(12):
                d.line((45, 285 + 21 * i, 942, 285 + 21 * i), fill="#6f6860", width=3)
            label(47, 555, "ARMATURE     /     3.14 A", 34, "#c3cbc4")
        atlas.paste(art, (slot % 2 * 1024, slot // 2 * 640))
    atlas.save(out / "cards.png")


def card(center, w, h, slot, angle=0, roll=0, j=0):
    R = ry(angle) @ rz(roll)
    pts = V([[-1, 1, 0], [1, 1, 0], [1, -1, 0], [-1, -1, 0]]) * [w / 2, h / 2, 0]
    uv = (
        V([[0.003, 0.003], [0.997, 0.003], [0.997, 0.997], [0.003, 0.997]])
        + [slot % 2, slot // 2]
    ) / [2, 3]
    mesh(
        center + pts @ R.T,
        R @ (-Z),
        [0, 1, 2, 0, 2, 3],
        (1.0, 1.0, 1.0),
        21 if slot < 2 else 22,
        j,
        uv,
    )


def scope(p, width, angle=0, screen=0):
    # Thick cast housing, rubber face gasket, copper pins and instrument keys.
    R = ry(angle)

    def pos(x, y, z):
        return p + R @ V([x, y, z]) * width

    for scale, dep, depth, c, k in [
        (1.16, 0.093, 0.53, iron, 7),
        (1.1, -0.16, 0.08, coal, 1),
        (1.0, -0.21, 0.06, ink, 0),
    ]:
        box(
            pos(0, 0, dep),
            width * V([scale, 0.732 * scale, depth]),
            c,
            k,
            bevel=width * 0.034,
            rot=R,
        )
    card(pos(0, 0.032, -0.242), width * 0.933, width * 0.572, screen, angle)
    for i in range(12):
        x = -0.401 + i * 0.058
        box(
            pos(x, -0.317, -0.251),
            width * V([0.032, 0.024, 0.031]),
            [coal, iron, red, arc][i % 4],
            4 if i % 4 > 1 else 1,
            rot=R,
        )
    for x in [0.308, 0.404]:
        rod(pos(x, -0.308, -0.25), pos(x, -0.308, -0.29), 0.042 * width, tin, 2)
        rod(pos(x, -0.308, -0.29), pos(x, -0.308, -0.293), 0.036 * width, ink, 0)
    for i in range(8):
        box(
            pos(0.58, 0.195 - 0.042 * i, 0.06),
            width * V([0.012, 0.018, 0.34]),
            ink,
            0,
            rot=R,
        )


def moth():
    a = V([2.125, 1.631, -0.44])
    for i in range(7):
        ball(a + (i - 3) * 0.013 * Y, (0.012, 0.012, 0.014), brass if i % 2 else ink, 2)
    ball(a + 0.053 * Y, 0.019, brass, 2)
    for s in [-1, 1]:
        ball(a + [s * 0.012, 0.056, -0.014], 0.006, orange, 4, N=10)
        cable(
            [
                a + [s * 0.012, 0.064, 0],
                a + [s * 0.02, 0.08, 0],
                a + [s * 0.029, 0.096, 0],
                a + [s * 0.055, 0.098, 0],
            ],
            0.0014,
            tin,
            2,
        )
        for i in range(3):
            tube(
                [
                    a + [0, -i * 0.012, 0],
                    a + [s * 0.017, -0.014 - i * 0.012, 0],
                    a + [s * 0.033, -0.055, i * 0.007],
                ],
                0.0017,
                brass,
                2,
            )
        for upper in [True, False]:
            j = 80 + (s > 0)
            if upper:
                border = [
                    (0.005, 0.031),
                    (0.067, 0.081),
                    (0.116, 0.119),
                    (0.157, 0.127),
                    (0.167, 0.113),
                    (0.147, 0.036),
                    (0.128, 0.013),
                    (0.044, -0.008),
                    (0.007, 0.011),
                ]
                core = (0.103, 0.064)
            else:
                border = [
                    (0.004, 0.014),
                    (0.091, 0.008),
                    (0.128, -0.007),
                    (0.127, -0.036),
                    (0.095, -0.07),
                    (0.061, -0.078),
                    (0.042, -0.064),
                    (0.003, -0.014),
                ]
                core = (0.076, -0.03)
            loop = [a + [s * x, y, 0.01] for x, y in border]
            center = a + [s * core[0], core[1], 0]
            for i, q in enumerate(loop):
                q2 = loop[(i + 1) % len(loop)]
                mesh([a, q, q2], -Z, [0, 1, 2], (0.49, 0.108, 0.009), 23, j)
                tube([q, q2], 0.0024, brass, 2, j, N=6)
                tube([center, q], 0.0015, coal, 1, j, N=5)
                ball(q, 0.00255, orange, 4, j, 6)
            for h, r, c, k in [
                (0, 0.024, ink, 0),
                (-0.003, 0.018, brass, 2),
                (-0.005, 0.009, arc, 4),
            ]:
                rod(center + 0.011 * Z, center + h * Z, r, c, k, j, 18)
            ring(center - 0.002 * Z, 0.023, 0.0018, orange, 4, j, N=24)
    # Clockwork left hand balanced by an old instrument vice.
    wrist = V([2.132, 1.194, -0.424])
    for y, w, c in [(0, 0.122, iron), (0.035, 0.083, brass), (0.076, 0.059, coal)]:
        rod(wrist + y * Y, wrist + (y + 0.044) * Y, w, c, 2, N=24)
    for i in range(4):
        x = (i - 1.5) * 0.041
        p = wrist + [x, 0.13, 0]
        ram(wrist + [x * 0.59, 0.074, 0], p + 0.11 * Y, 0.018)
        b = p + 0.103 * Y
        for segment in range(3):
            q = b + [
                x * 0.071,
                (0.047 - 0.007 * abs(i - 1)) * (1 - segment * 0.02),
                -0.006 * segment,
            ]
            if i == 1 and segment == 2:
                q = a + [-0.021, -0.048, 0]
            ball(b, 0.021, coal, 1, N=16)
            rod(b, q, 0.014, brass, 2)
            rod(b - 0.014 * Z, q - 0.014 * Z, 0.0095, ivory, 3)
            for sign in [-1, 1]:
                rod(b, b + sign * 0.023 * X, 0.01, tin, 2, N=9)
            b = q
        ball(b, 0.014, ivory, 3, N=12)
    ram(wrist + [-0.029, 0.124, 0], wrist + [-0.118, 0.196, -0.012], 0.023)
    ram(wrist + [-0.118, 0.196, -0.012], wrist + [-0.124, 0.257, -0.076], 0.021)
    for i in range(3):
        a = wrist + [R(-0.048, 0.058), 0.106, 0.06]
        cable(
            [
                a,
                a + [0.21, 0.14, 0.05],
                a + [0.194, -0.081, -0.223],
                a + [0.42, -0.06, 0.09],
            ],
            0.009,
            [ink, red, brass][i],
            1,
        )


def alcove():
    graphics()
    box([2.357, 0.596, -0.286], (1.534, 1.181, 0.818), coal, 7, bevel=0.057)
    box([2.35, 1.153, -0.282], (1.571, 0.069, 0.867), tin, 1, bevel=0.021)
    box([2.34, 1.945, 0.237], (1.611, 1.64, 0.12), iron, 7)
    for x in [1.65, 3.03]:
        rod([x, 0.0, 0.059], [x, 2.87, 0.059], 0.044, brass, 2)
        ring([x, 2.29, 0.059], 0.051, 0.009, arc, 4, axis=Y, N=18)
    for i in range(9):
        x = 1.799 + 0.135 * i
        z = R(-0.033, 0.111)
        cable(
            [
                [x, 2.92, z],
                [x + 0.13, 2.21, z - 0.15],
                [x + 0.245, R(1.462, 2.614), z - 0.21],
                [x + 0.341, 2.52, z],
            ],
            R(0.005, 0.014),
            [ink, coal, wine, brass][i % 4],
            1,
        )
    card(V([1.894, 1.827, 0.131]), 0.347, 0.249, 3, roll=0.137)
    card(V([2.183, 1.796, 0.117]), 0.275, 0.194, 2, roll=-0.14)
    for x in [1.81, 2.21]:
        ball([x, 1.887, 0.103], 0.014, wine, 1)
    scope(V([2.679, 1.513, -0.157]), 0.576, 0.26)
    scope(V([2.72, 1.934, -0.137]), 0.407, 0.26, 1)
    for x in [1.736, 1.903, 2.89]:
        bottle(V([x, 1.191, -0.232]), 0.061, R(0.175, 0.31), 20 if x < 1.75 else 9)
    for i in range(8):
        a = V([1.762 + i * 0.076, 1.202, -0.661])
        rod(a, a + [0.047, 0, 0.136], 0.005, tin, 2)
        rod(a, a + [0.018, 0, 0.051], 0.013, brass if i % 2 else coal, 2)
    rod([1.6, 2.245, -0.41], [3.079, 2.245, -0.41], 0.026, arc, 4)
    moth()


def equipment():
    # A battered station built into the left gate jamb, ticket pockets and a reader.
    for i, s in enumerate([-1, 1]):
        x = s * 1.02
        j = 75 + i
        card(V([x, 0.898, -6.343]), 0.477, 0.272, 4, j=j)
        card(V([s * 0.44, 2.313, -6.347]), 0.525, 0.283, 5, j=j)
        for k in range(17):
            a = V([0.186 * s, 0.131 + k * 0.143, -6.342])
            rod(a, a - 0.024 * Z, 0.022, brass, 2, j, 8)
        for k in range(4):
            p = V([s * (1.58 + 0.161 * k), 3.55, -6.394])
            cable(
                [
                    p,
                    p + [-s * 0.42, -0.85, -0.31],
                    p + [-s * 0.15, -0.96, 0.04],
                    p + [s * 0.71, -1.0, -0.095],
                ],
                0.02,
                ink,
                0,
            )
        a = V([s * 1.423, 1.46, -6.479])
        box(a, (0.232, 0.527, 0.127), iron, 7, bevel=0.018)
        for bar in range(8):
            box(
                a + [0, 0.151 - bar * 0.041, -0.071],
                (0.133, 0.014, 0.017),
                arc if bar < 4 else red,
                4,
            )
    # Hydraulic compressor, arrays of inspection tickets, analogue faces.
    for i in range(4):
        x = -1.767 + 0.338 * i
        box([x, 0.649, -1.24], (0.306, 0.545, 0.047), iron, 7, bevel=0.022)
        for j in range(7):
            box([x, 0.686 - 0.042 * j, -1.266], (0.205, 0.016, 0.012), ink, 0)
        y = V([x, 0.821, -1.266])
        rod(y, y - 0.024 * Z, 0.082, coal, 2, N=21)
        rod(y - 0.024 * Z, y - 0.026 * Z, 0.069, ivory, 20, N=21)
        tube([y - 0.028 * Z, y + [-0.047 + i * 0.022, 0.032, -0.029]], 0.004, wine, 0)
        for j in range(12):
            a = j * pi / 11
            ball(y + [0.055 * cos(a), 0.055 * sin(a), -0.029], 0.004, ink, 0, N=6)
        cable(
            [
                y - 0.4 * Y,
                y + [-0.31, -0.63, -0.14],
                y + [0.19, -0.85, -0.066],
                y + [0.127, -0.823, -0.054],
            ],
            0.026,
            ink,
            0,
        )
    for s in [-1, 1]:
        angle = 0.41 * s
        scope(V([s * 1.145, 1.001, 0.094]), 0.421, angle, 0 if s < 0 else 1)
        for n in range(8):
            a = V([s * (1.157 + 0.043 * n), 1.19, 0.075])
            cable(
                [
                    a,
                    a + [s * 0.11, 0.81, -0.13],
                    a + [s * 0.54, -0.29, -0.059],
                    a + [s * 0.55, -0.82, -0.11],
                ],
                0.009,
                [wine, coal, brass][n % 3],
                1,
            )
    # Motorized impeller behind the counter.
    p = V([-1.572, 1.692, -3.766])
    rod(p - 0.067 * Z, p, 0.092, coal, 1, 79, N=21)
    for i in range(7):
        a = tau * i / 7
        box(
            p + V([cos(a), sin(a), 0]) * 0.185,
            (0.209, 0.092, 0.022),
            iron,
            1,
            79,
            0.011,
            rz(a + 0.34),
        )
    for n in range(11):
        h = (n - 5) * 0.05
        rod(p + [h, -0.295, 0.024], p + [h, 0.298, 0.024], 0.005, ink, 1, N=6)
    # Small order screen inside the counter. Paper proof in a spring clip.
    scope(V([-1.64, 1.553, -1.001]), 0.412, pi + 0.471, 1)
    card(V([-1.294, 1.246, -0.556]), 0.267, 0.17, 2, pi, -0.141)
    for k in range(4):
        a = V([-1.368 + k * 0.042, 1.11, -0.588])
        rod(a, a + [0, 0.159, 0.021], 0.006, brass, 2)
    # Galvanized tool rails, hanging goggles and loops of capillary tubing.
    for i in range(9):
        x = R(-1.91, -1.303)
        y = R(1.934, 2.39)
        p = V([x, y, -1.59])
        ring(p, 0.089, 0.007, brass if i % 3 == 0 else coal, 1, N=22)
        cable(
            [
                p + Y * 0.089,
                p + [0, 0.42, 0.095],
                p + [0.421, 0.66, 0.3],
                p + [0.171, 1.44, -0.07],
            ],
            0.004,
            iron,
            1,
        )
    for j, s in enumerate([-1, 1]):
        # Old buckled work lamps and insulated cable drops at the press.
        q = V([s * 0.86, 2.42, 0.03])
        for k in range(4):
            cable(
                [
                    q + [0.06 * k, 0.0, 0],
                    q + [s * 0.35, -1.17, -0.1],
                    q + [s * 0.38, 0.04, -0.21],
                    q + [s * 0.39, 0.61, -0.03],
                ],
                0.01,
                [ink, coal, tin, wine][k],
                1,
            )
        for y in [2.38, 2.55]:
            rod([s * 1.2, y, 0], [s * 1.66, y, 0.03], 0.012, brass, 2)
        icicle([s * 1.425, 2.46, 0], 13)

    # Finish the instrument shelf. Keep a clear silhouette around the hand.
    for i in range(6):
        p = V([2.385 + 0.089 * i, 1.188, -0.557])
        rod(p, p + Y * 0.064, 0.028, iron, 2, N=12)
        ring(p + Y * 0.058, 0.029, 0.003, brass, 2, axis=Y, N=10)
        rod(p + Y * 0.064, p + Y * (0.078 + 0.012 * i), 0.015, ink, 0, N=9)
        ball(p + Y * (0.081 + 0.012 * i), 0.012, [arc, orange, red][i % 3], 4, N=7)
    box([2.614, 1.231, -0.551], (0.548, 0.088, 0.125), wine, 7, bevel=0.009)
    card(V([2.602, 1.229, -0.619]), 0.118, 0.064, 5)
    for i in range(15):
        a = V([R(2.072, 2.326), 1.196, R(-0.658, -0.522)])
        rod(a, a + Y * 0.012, 0.012, brass if i % 3 else tin, 2, N=6)
        ring(a + 0.013 * Y, 0.008, 0.002, ink, 0, axis=Y, N=8, segs=4)
    for i in range(4):
        a = V([2.971, 1.303 + 0.093 * i, -0.259])
        q = a + [0.133, -0.108, 0.136]
        rod(a, q, 0.019, brass, 2)
        cable(
            [
                q,
                q + [0.29, -0.163, 0],
                q + [0, 0.198, -0.318],
                q + [0.127, 0.822, 0.326],
            ],
            0.011,
            [wine, coal, ink, iron][i],
            1,
        )
    for k in range(3):
        q = V([2.419 + 0.061 * k, 1.226, -0.325])
        p = V([2.316 + 0.044 * k, 1.211, -0.493])
        cable(
            [p, p + [-0.215, 0.103, 0.124], q + [-0.129, 0.126, -0.168], q],
            0.005,
            brass if k == 2 else coal,
            1,
        )
        rod(p, p - Z * 0.032, 0.012, tin, 2)
        ball(p - Z * 0.032, 0.008, red if k == 2 else coal, 4 if k == 2 else 0, N=7)
    # The work order has a spot-lit retaining clip and a nicked metal backing.
    for i in [-1, 1]:
        d = V([-1.294 + 0.09 * i, 1.246 - 0.0127 * i, -0.556])
        ball(d + 0.071 * Y + Z * 0.003, 0.004, brass, 2, 0, 12)
    box([-1.292, 1.332, -0.552], (0.054, 0.018, 0.018), tin, 2, 0, 0.003, rz(-0.141))
    box([-1.292, 1.349, -0.552], (0.027, 0.021, 0.009), iron, 1, 0, 0.003, rz(-0.141))
    # Vent grilles and pressure tubing break up the cooler fascia.
    for s in [-1, 1]:
        p = V([2.042 + 0.934 * s, 0.497, -2.969])
        for k in range(9):
            box(p - k * 0.03 * Y, (0.153, 0.018, 0.016), tin, 1)
        cable(
            [
                p + 0.129 * Y,
                p + [s * 0.262, 0.16, -0.368],
                p + [s * 0.192, 0.088, -0.261],
                p + [s * 0.16, -0.472, 0.012],
            ],
            0.027,
            ink,
            1,
        )
        icicle([2.126 + s * 0.737, 1.085, -2.887], 17)
    # Dripping cold traps just inside the lintel, with ceramic strain reliefs.
    for j in range(13):
        x = -1.21 + 0.199 * j
        icicle([x, 2.69, -5.964], 7)
        if j % 3 == 0:
            rod([x, 2.71, -5.98], [x, 3.74, -5.98], 0.053, iron, 7)
            ring([x, 2.868, -5.98], 0.073, 0.011, ivory, 20, axis=Y, N=16)
