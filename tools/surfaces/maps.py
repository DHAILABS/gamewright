"""Normal, ORM and height maps for a painted tiling albedo.

A painted albedo already carries its relief as light: top edges are painted
light and joints dark. This reads that back as a height field, then writes a
tangent-space normal map (+Y up, as Gamewright's block-out surfaces take it),
an ORM map (occlusion, roughness, metal in red, green, blue) and an 8-bit grey
height picture (light high) that line up with the albedo exactly and tile as it
does.

    uv run --with pillow --with numpy tools/surfaces/maps.py ALBEDO.png \\
        --out DIR [--strength 1] [--rough 0.7] [--metal 0] [--wet R] [--name NAME]

writes DIR/NAME_normal.png, DIR/NAME_orm.png and DIR/NAME_height.png, NAME
being the albedo's file name without its extension unless given. With --wet,
the joints and anything painted slime yellow-green get roughness R, a soft wet
sheen, while the stone faces keep the given roughness.
"""

import argparse
from pathlib import Path

import numpy as np
from PIL import Image


def blur(a: np.ndarray, sigma: float) -> np.ndarray:
    """Gaussian blur that wraps around the edges, so the result tiles."""
    h, w = a.shape
    fy = np.fft.fftfreq(h)[:, None]
    fx = np.fft.fftfreq(w)[None, :]
    kernel = np.exp(-2 * (np.pi * sigma) ** 2 * (fx**2 + fy**2))
    return np.real(np.fft.ifft2(np.fft.fft2(a) * kernel))


def linear(srgb: np.ndarray) -> np.ndarray:
    return np.where(srgb <= 0.04045, srgb / 12.92, ((srgb + 0.055) / 1.055) ** 2.4)


def spread(a: np.ndarray, low: float = 1, high: float = 99) -> np.ndarray:
    lo, hi = np.percentile(a, [low, high])
    return np.clip((a - lo) / max(hi - lo, 1e-6), 0, 1)


def wet(rgb: np.ndarray, height: np.ndarray, k: float) -> np.ndarray:
    """How wet each point is, 0 to 1: slime and the joints between stones."""
    # Slime is painted yellow-green: red and green above blue, against the
    # stone's grey and teal.
    yellow = (np.minimum(rgb[..., 0], rgb[..., 1]) - rgb[..., 2]) / (
        rgb.max(axis=-1) + 0.02
    )
    slime = np.clip((yellow - 0.15) / 0.15, 0, 1)
    joints = np.clip((0.3 - height) / 0.15, 0, 1)
    return np.clip(blur(np.maximum(slime, joints), 1.5 * k), 0, 1)


def maps(
    albedo: Image.Image,
    strength: float,
    rough: float,
    metal: float,
    wet_rough: float | None = None,
):
    rgb = np.asarray(albedo.convert("RGB"), dtype=np.float64) / 255
    size = max(rgb.shape[:2])
    k = size / 1024  # Blur radii below are for a 1024 picture.
    lum = linear(rgb) @ np.array([0.2126, 0.7152, 0.0722])
    lum = np.sqrt(lum)  # Closer to how bright it is painted.
    # Relief at two scales: whole stones and joints, then brush detail. Each
    # is the lightness against its neighbourhood, so a dark stone is not low.
    stones = lum - blur(lum, 40 * k)
    detail = lum - blur(lum, 6 * k)
    height = spread(blur(0.75 * stones + 0.25 * detail, 1.0 * k))

    gx = (np.roll(height, -1, 1) - np.roll(height, 1, 1)) / 2
    gy = (np.roll(height, -1, 0) - np.roll(height, 1, 0)) / 2
    # Scale so a typical joint edge leans about 55 degrees at strength 1.
    steep = np.percentile(np.hypot(gx, gy), 95)
    scale = strength * 1.4 / max(steep, 1e-6)
    # Image rows run down while the map's +Y is up.
    n = np.stack([-gx * scale, gy * scale, np.ones_like(height)], axis=-1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    normal = np.round((n * 0.5 + 0.5) * 255).astype(np.uint8)

    # Occlusion: darker where the surface sits below its surroundings.
    cavity = np.clip(blur(height, 10 * k) - height, 0, None)
    occlusion = 1 - 0.45 * cavity / max(np.percentile(cavity, 99), 1e-6)
    # Deep, dark gaps (joints, openings) also get less of the sky. The albedo
    # already paints the joints dark, so keep this light.
    occlusion = np.clip(occlusion * (0.85 + 0.15 * height), 0.55, 1)
    # Roughness: the given base, a little smoother on raised, worn faces.
    roughness = rough + 0.12 * (0.5 - height)
    if wet_rough is not None:
        w = wet(rgb, height, k)
        roughness = roughness * (1 - w) + wet_rough * w
    roughness = np.clip(roughness, 0.02, 1)
    # Metal: bare where the colour is grey, none where it is rust or paint.
    saturation = rgb.max(axis=-1) - rgb.min(axis=-1)
    lit = np.clip((lum - 0.15) / 0.15, 0, 1)  # Black gaps are not metal.
    metalness = metal * np.clip(1 - saturation * 4, 0, 1) * lit
    orm = np.stack([occlusion, roughness, metalness], axis=-1)
    orm = np.round(orm * 255).astype(np.uint8)
    height_img = np.round(height * 255).astype(np.uint8)
    return (
        Image.fromarray(normal, "RGB"),
        Image.fromarray(orm, "RGB"),
        Image.fromarray(height_img, "L"),
        n,
    )


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("albedo", type=Path)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--name")
    p.add_argument("--strength", type=float, default=1.0)
    p.add_argument("--rough", type=float, default=0.7)
    p.add_argument("--metal", type=float, default=0.0)
    p.add_argument("--wet", type=float, help="roughness in slime and joints")
    a = p.parse_args()
    name = a.name or a.albedo.stem
    normal, orm, height_img, n = maps(
        Image.open(a.albedo), a.strength, a.rough, a.metal, a.wet
    )
    a.out.mkdir(parents=True, exist_ok=True)
    normal.save(a.out / f"{name}_normal.png", optimize=True)
    orm.save(a.out / f"{name}_orm.png", optimize=True)
    height_img.save(a.out / f"{name}_height.png", optimize=True)
    blue = float(np.asarray(normal)[..., 2].mean())
    print(f"{name}: normal mean blue {blue:.0f}, flat {np.mean(n[..., 2] > 0.95):.0%}")


if __name__ == "__main__":
    main()
