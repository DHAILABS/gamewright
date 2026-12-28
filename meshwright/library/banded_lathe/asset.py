"""Reusable banded lathe part for meshwright."""

from __future__ import annotations

from typing import Sequence

import meshwright as mw

DEFAULT_PROFILE = (
    (0.22, 0.00),
    (0.26, 0.20),
    (0.28, 0.40),
    (0.26, 0.60),
    (0.22, 0.80),
)


def make(
    profile: Sequence[tuple[float, float]] | None = None,
    sides: int = 12,
    bands: int = 3,
    band_height: float = 0.045,
    band_thickness: float = 0.012,
    band_margin: float = 0.07,
    body_color: mw.Color | str | Sequence[mw.Color | str] = ("#91663c", "#7b5431", "#654224"),
    cap_color: mw.Color | str | None = "#855d37",
    band_color: mw.Color | str = "#303338",
    name: str = "banded_lathe",
) -> mw.Group:
    """Turned lathe solid wrapped with evenly spaced bands following its profile.

    profile: sequence of (radius, height) pairs from bottom to top in metres (default 0.80 m bulged vessel).
    sides: number of flat sides around the lathe and bands (default 12).
    bands: number of evenly spaced bands wrapped around the lathe (default 3; 0 for none).
    band_height: vertical height of each band in metres (default 0.045).
    band_thickness: radial distance each band protrudes beyond the lathe surface in metres (default 0.012).
    band_margin: vertical inset from the profile ends to the outermost bands in metres (default 0.07).
    body_color: single colour or sequence of stave colours applied around the lathe sides.
    cap_color: optional colour for flat top and bottom caps (default '#855d37').
    band_color: colour for every band (default '#303338').
    name: group name for the returned Group (default 'banded_lathe').
    """
    pts = list(profile) if profile is not None else list(DEFAULT_PROFILE)
    if len(pts) < 2:
        raise ValueError("banded_lathe: profile must contain at least 2 (radius, height) pairs")
    if bands < 0:
        raise ValueError(f"banded_lathe: bands must be >= 0 (got {bands})")

    total_h = pts[-1][1] - pts[0][1]
    if total_h <= 0:
        raise ValueError("banded_lathe: profile height must be positive")

    prefix = "" if name == "banded_lathe" else f"{name}_"
    body = mw.lathe(
        pts,
        sides=sides,
        color=body_color,
        cap_color=cap_color,
        name=f"{prefix}body",
    ).place("bottom", at=mw.ORIGIN)

    band_parts: list[mw.Part] = []
    if bands == 1:
        center = total_h * 0.5
        lo = max(0.0, center - band_height * 0.5)
        hi = min(total_h, lo + band_height)
        band_parts.append(
            body.band(lo, hi, thickness=band_thickness, color=band_color, name=f"{prefix}band_1")
        )
    elif bands >= 2:
        lo_center = min(total_h * 0.5, band_margin + band_height * 0.5)
        hi_center = max(total_h * 0.5, total_h - band_margin - band_height * 0.5)
        for i in range(bands):
            t = i / (bands - 1)
            center = lo_center + t * (hi_center - lo_center)
            lo = max(0.0, center - band_height * 0.5)
            hi = min(total_h, lo + band_height)
            band_parts.append(
                body.band(
                    lo,
                    hi,
                    thickness=band_thickness,
                    color=band_color,
                    name=f"{prefix}band_{i + 1}",
                )
            )

    return mw.group(name, body, *band_parts)
