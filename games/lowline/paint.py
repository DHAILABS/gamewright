"""Tileable packed weather field and purpose-drawn street graphics."""

from PIL import Image, ImageDraw, ImageFont, ImageFilter
from pathlib import Path
from math import sin, cos, pi
import sys
import numpy as np

out = Path(sys.argv[1])
rng = np.random.default_rng(172)
size = 1024


def octave(n):
    a = rng.random((n, n), dtype=np.float32)
    return np.array(
        Image.fromarray(np.tile(a, (3, 3))).resize(
            (size * 3, size * 3), Image.Resampling.BICUBIC
        )
    )[size : size * 2, size : size * 2]


def field(n):
    r = sum(octave(2**i) * 0.68 ** (i - n) for i in range(n, 11))
    return 0.5 + 0.195 * (r - r.mean()) / r.std()


Image.fromarray(
    (
        np.stack([field(3), field(6), field(9), field(2)], axis=-1).clip(0, 1) * 255
    ).astype("uint8")
).save(out / "grain.png")
atlas = Image.new("RGB", (2048, 2048))
cjk = "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"
font = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"


def label(txt, rect, fill="white", line=0, inner="#06060c", jp=False):
    x, y, w, h = rect
    f = ImageFont.truetype(cjk if jp else font, 168)
    a, b, c, e = f.getbbox(txt, stroke_width=line)
    sub = Image.new("RGBA", (c - a + 8, e - b + 8))
    ImageDraw.Draw(sub).text(
        (4 - a, 4 - b),
        txt,
        font=f,
        fill=fill if not line else inner,
        stroke_width=line,
        stroke_fill=fill,
    )
    sub = sub.resize((w, h), Image.Resampling.LANCZOS)
    tile.paste(sub, (x, y), sub)


def pipe(box, width=5, r=15):
    d.rounded_rectangle(box, radius=r, outline="white", width=width)


for i in range(16):
    tile = Image.new("RGB", (512, 512), "#0a0a0f")
    d = ImageDraw.Draw(tile)
    if i < 6:
        word = ["夜市", "電脳", "湯屋", "酒場", "雨宿", "食堂"][i]
        pipe((32, 9, 480, 503), 7, 27)
        if i % 2 == 0:
            pipe((50, 18, 462, 494), 3, 20)
        for j, c in enumerate(word):
            label(c, (70, 33 + j * 224, 365, 194), line=3 if i % 2 == 0 else 0, jp=True)
        d.line((88, 241, 426, 241), fill="white", width=4)
        label(["NIGHT", "VOLT", "BATH", "SAKE", "RAIN", "FOOD"][i], (108, 460, 296, 21))
    if i == 6:
        # Screenprinted two-tone carp on an orbital transit poster.
        d.ellipse((38, 28, 472, 462), fill="#ff2826")
        for j in range(13):
            d.arc(
                (-172, j * 12 + 231, 522, j * 12 + 460),
                179,
                345,
                fill="#ffaf6f",
                width=2,
            )

        def curve(t):
            return (217 + 83 * sin(5 * t + 0.42), 83 + 308 * t, 121 * (1 - t) ** 0.7)

        g = "#170e22"
        d.polygon(
            [(188, 349), (170, 451), (98, 488), (194, 468), (273, 483), (234, 429)],
            fill="#ffc776",
        )
        for side in [-1, 1]:
            for j in range(16):
                d.line(
                    (281 + side * 32, 178, 275 + side * (94 + 3 * j), 245 + 2 * j),
                    fill="#ffdec0",
                    width=3,
                )
        for j in reversed(range(130)):
            x, y, r = curve(j / 130)
            d.ellipse(
                (x - r * 0.59, y - r * 0.56, x + r * 0.59, y + r * 0.56), fill="#fff1c2"
            )
        for j in range(23):
            x, y, r = curve(0.15 + j / 27)
            for k in range(-3, 4):
                u = x + r * (k + (j % 2) * 0.48) * 0.16
                w = r * 0.084
                d.arc(
                    (u - w, y - w * 1.3, u + w, y + w * 1.3),
                    0,
                    180,
                    fill="#c53d27",
                    width=2,
                )
        for j in [0.01, 0.27, 0.52, 0.64]:
            x, y, r = curve(j)
            d.ellipse(
                (x - r * 0.34, y - r * 0.24, x + r * 0.08, y + r * 0.21), fill="#cf2015"
            )
        for x in [212, 295]:
            d.ellipse((x - 7, 67, x + 7, 82), fill=g)
            d.arc((x - 47, 1, x + 42, 109), 231, 350, fill="#fff9cb", width=4)
        label("鯉", (27, 52, 94, 135), jp=True)
        label("K O I    /    0 9", (280, 463, 210, 26))
    if i in [7, 8, 9, 10, 11, 12]:
        label(
            ["LOWLINE", "雨   音", "NOODLES", "KAI • 24", "東 口", "TRANSIT"][i - 7],
            (26, 85, 460, 280),
            line=4 if i in [7, 10, 9] else 0,
            jp=i in [8, 11],
        )
        label(
            [
                "DISTRICT    09",
                "MIDNIGHT     RADIO",
                "OPEN   ALL   NIGHT",
                "24    HOUR    SERVICE",
                "EAST    GATE",
                "NIGHT    SERVICE",
            ][i - 7],
            (65, 395, 382, 66),
        )
        pipe((8, 20, 504, 490), 6)
    if i == 13:
        for r in [223, 203, 89]:
            d.ellipse((256 - r, 256 - r, 256 + r, 256 + r), outline="white", width=8)
        d.polygon(
            [(276, 68), (135, 272), (231, 272), (197, 438), (368, 198), (275, 198)],
            fill="white",
        )
    if i == 14:
        label("09", (30, 59, 452, 291))
        label("RELAY", (40, 381, 423, 80))
    if i == 15:
        for j in range(4):
            for k in range(6):
                x, y = 20 + k * 81, 20 + j * 117
                c = ["#fc3e28", "#dcefee", "#65cde1", "#ffb131"][(k + j) % 4]
                d.rounded_rectangle((x, y, x + 50, y + 75), radius=10, fill=c)
                d.rectangle((x, y + 22, x + 50, y + 42), fill="#112234")
                d.rectangle((x - 8, y + 86, x + 56, y + 91), fill="#daffe7")
    tile = Image.blend(tile, tile.filter(ImageFilter.GaussianBlur(6)), 0.2)
    atlas.paste(tile, (512 * (i % 4), 512 * (i // 4)))
atlas.save(out / "signs.png")
