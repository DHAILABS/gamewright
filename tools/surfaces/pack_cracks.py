"""uv run --with pillow python3 tools/surfaces/pack_cracks.py INPUT_DIR"""
import json
import sys
from pathlib import Path

from PIL import Image

STYLES = "hairline fork branching wide stepped jagged crazed seam".split()
WIDTH = 1024
MARGIN = 16
OUT = Path(__file__).resolve().parents[1] / "world-viewer/assets/cracks"


def pack(source):
    OUT.mkdir(parents=True, exist_ok=True)
    boxes, rows = {}, {}
    y = 0
    for style in STYLES:
        with Image.open(source / f"{style}_albedo.png") as image:
            l, t, r, b = image.getchannel("A").getbbox()
            box = (max(0, l - MARGIN), max(0, t - MARGIN),
                   min(image.width, r + MARGIN), min(image.height, b + MARGIN))
        boxes[style] = box
        h = round(WIDTH * (box[3] - box[1]) / (box[2] - box[0]))
        rows[style] = [0, y, WIDTH, h]
        y += h
    for kind, mode in dict(albedo="RGBA", normal="RGB", height="L", orm="RGB").items():
        atlas = Image.new(mode, (WIDTH, y))
        for style, (x, top, w, h) in rows.items():
            with Image.open(source / f"{style}_{kind}.png") as image:
                tile = image.crop(boxes[style])
                # Keep neutral RGB even in fully transparent texels for mipmaps.
                bands = [band.resize((w, h), Image.Resampling.LANCZOS)
                         for band in tile.split()]
                atlas.paste(Image.merge(mode, bands), (x, top))
        # Drop the least significant colour bits, retaining full mask and relief.
        if kind == "albedo":
            atlas = atlas.point([min(255, (v + 2) & ~3) for v in range(256)] * 3
                                + list(range(256)))
        atlas.save(OUT / f"{kind}.png", optimize=True)
    (OUT / "rows.json").write_text(json.dumps(rows) + "\n")


if __name__ == "__main__":
    pack(Path(sys.argv[1]))
