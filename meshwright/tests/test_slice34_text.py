"""Slice 34: text on things with the engine's own font (`part.text(...)`)."""

from __future__ import annotations

import struct
import zlib
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._library_files import collect_used_files
from meshwright._runner import run_build


def _png_rgb(path: Path) -> tuple[int, int, bytes]:
    raw = path.read_bytes()
    pos, idat = 8, bytearray()
    width = height = color_type = 0
    while pos < len(raw):
        length = struct.unpack_from(">I", raw, pos)[0]
        ctype = raw[pos + 4 : pos + 8]
        chunk = raw[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            width, height, _, color_type = struct.unpack(">IIBB", chunk[:10])
        elif ctype == b"IDAT":
            idat.extend(chunk)
    bpp = 3 if color_type == 2 else 4
    stride = width * bpp
    data = zlib.decompress(bytes(idat))
    out, prev, src = bytearray(), bytearray(stride), 0
    for _ in range(height):
        flt = data[src]
        src += 1
        row = bytearray(data[src : src + stride])
        src += stride
        for i in range(stride):
            a = row[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            if flt == 1:
                row[i] = (row[i] + a) & 0xFF
            elif flt == 2:
                row[i] = (row[i] + b) & 0xFF
            elif flt == 3:
                row[i] = (row[i] + ((a + b) >> 1)) & 0xFF
            elif flt == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                row[i] = (row[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 0xFF
        for x in range(width):
            out += row[x * bpp : x * bpp + 3]
        prev = row
    return width, height, bytes(out)


SIGN = """
import meshwright as mw

def build(seed=0):
    board = mw.box(0.8, 0.4, 0.02, color="#f4f1ea", name="board").place("bottom", at=mw.ORIGIN)
    board = board.text("SHOP", on="front", at=AT, height=0.06, color="#101010")
    return mw.asset("sign", board)
"""


def _build(tmp_path: Path, name: str, body: str, **kw):
    script = tmp_path / f"{name}.py"
    script.write_text(body, encoding="utf-8")
    out = tmp_path / f"out_{name}"
    rep, _ = run_build(script, seed=0, out_dir=out, **kw)
    return rep, out


def test_same_text_gives_the_same_bytes(tmp_path: Path) -> None:
    a, out_a = _build(tmp_path, "a", SIGN.replace("AT", "(0.0, 0.0)"), render="none", style="painted")
    b, out_b = _build(tmp_path, "b", SIGN.replace("AT", "(0.0, 0.0)"), render="none", style="painted")
    assert a["ok"] and a["clean"], a["warnings"]
    assert (out_a / "sign.glb").read_bytes() == (out_b / "sign.glb").read_bytes()
    img = a["images"][0]
    assert img["name"] == 'text "SHOP"' and img["source"].startswith("meshwright built-in")
    # A text picture is made by the engine: the library has no file to look for.
    assert collect_used_files(a, [tmp_path]) == []


def _ink_centre(png: Path) -> tuple[float, float, int]:
    w, h, rgb = _png_rgb(png)
    xs = ys = n = 0
    for y in range(h // 10, h, 2):  # below the view's own label
        for x in range(0, w, 2):
            k = (y * w + x) * 3
            if rgb[k] < 60 and rgb[k + 1] < 60 and rgb[k + 2] < 60:
                xs += x
                ys += y
                n += 1
    assert n > 50, "no ink found"
    return xs / n, ys / n, w


def test_text_lands_where_it_is_asked(tmp_path: Path) -> None:
    """`at=(u, v)` in metres from the face's centre: +u toward the viewer's right on the front (the
    asset's +X), +v up. The ink's centre moves by the asked offset in the front view."""
    centres = {}
    for key, at in {"mid": (0.0, 0.0), "right_up": (0.2, 0.1), "left_down": (-0.2, -0.1)}.items():
        rep, out = _build(tmp_path, key, SIGN.replace("AT", repr(at)), render="front", style="flat")
        assert rep["ok"], rep["errors"]
        centres[key] = _ink_centre(out / "sign.png")
    (mx, my, w), (rx, ry, _), (lx, ly, _) = centres["mid"], centres["right_up"], centres["left_down"]
    assert abs(mx - w / 2) < w * 0.03 and abs(my - centres["mid"][1]) < 1e-9
    assert rx > mx + w * 0.05 and lx < mx - w * 0.05  # right of the middle, then left
    assert ry < my - w * 0.02 and ly > my + w * 0.02  # up (smaller y in the picture), then down
    # Symmetric: the two offsets move the ink the same distance.
    assert abs((rx - mx) - (mx - lx)) < w * 0.01 and abs((my - ry) - (ly - my)) < w * 0.01


@pytest.mark.parametrize("style", ["flat", "toon", "painted", "realistic"])
def test_a_label_and_a_sign_build_clean_in_every_style(tmp_path: Path, style: str) -> None:
    rep, _ = _build(tmp_path, "label", """
import meshwright as mw

def build(seed=0):
    jar = mw.lathe([(0.0, 0.0), (0.06, 0.0), (0.065, 0.01), (0.065, 0.12), (0.04, 0.15), (0.0, 0.15)],
                   sides=32, material=mw.material("pine", coating="paint", coating_tint="#3c6e4a"), name="jar")
    jar = jar.smooth(40).place("bottom", at=mw.ORIGIN)
    label = mw.lathe([(0.066, 0.0), (0.066, 0.05)], sides=32, material=mw.material("linen", tint="#efe6cf"),
                     name="label").smooth(40).place("bottom", at=(0, 0.04, 0))
    label = label.text("ELIXIR", on="front", height=0.016).text("No. 7", at=(0.0, -0.015), height=0.008)
    sign = mw.group("sign", mw.box(0.3, 0.1, 0.02, color="#6b4a2c", name="board").place("bottom", at=(0.3, 0, 0)))
    sign = sign.text("Shop\\nOpen", height=0.03, color="#f2e2b0", layer="paint")
    return mw.asset("label", jar, label, sign, apart=True)
""", render="none", style=style)
    assert rep["ok"], rep["errors"]
    assert rep["clean"], rep["warnings"]
    assert len(rep["images"]) == 3


def test_text_explains_what_the_font_cannot_draw() -> None:
    b = mw.box(0.2, 0.1, 0.02, color="#888888", name="b")
    with pytest.raises(ValueError, match="no 'é'"):
        b.text("Café")
    with pytest.raises(ValueError, match="no 'ß'"):
        b.text("Straße")
    with pytest.raises(ValueError, match="empty"):
        b.text("  ")
    with pytest.raises(ValueError, match="height"):
        b.text("A", height=0)
