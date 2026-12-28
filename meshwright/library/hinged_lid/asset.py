"""Reusable hinged lid part for meshwright."""

from __future__ import annotations

import math

import meshwright as mw

_HINGE_AXIS = {
    "back": ("bottom_back", "right"),
    "front": ("bottom_front", "left"),
    "left": ("bottom_left", "back"),
    "right": ("bottom_right", "front"),
}


def _vault_outline(span: float, base_h: float, arch_h: float, steps: int) -> list[tuple[float, float]]:
    half = span * 0.5
    pts: list[tuple[float, float]] = [(-half, 0.0), (half, 0.0)]
    for i in range(steps + 1):
        angle = math.pi * (i / steps)  # 0 -> pi (right to left over top)
        pts.append((half * math.cos(angle), base_h + arch_h * math.sin(angle)))
    return pts


def make(
    width: float = 0.72,
    depth: float = 0.44,
    thickness: float = 0.05,
    rounded: bool = False,
    arch_height: float = 0.09,
    arch_steps: int = 6,
    hinge_edge: str = "back",
    open_degrees: float = 85.0,
    color: mw.Color | str = "#7a5434",
    trim_color: mw.Color | str = "#303338",
    name: str = "hinged_lid",
) -> mw.Group:
    """Flat or barrel-vaulted lid with hinge hardware, hinged along one edge to swing upward open.

    width: left-to-right width of the lid in metres (default 0.72).
    depth: front-to-back depth of the lid in metres (default 0.44).
    thickness: thickness of a flat lid, or rim height below the arch when rounded=True, in metres (default 0.05).
    rounded: build a vaulted arched lid using extrude() when True, or a flat lid when False (default False).
    arch_height: height of the curved arch above thickness when rounded=True, in metres (default 0.09).
    arch_steps: number of segments across the rounded arch curve when rounded=True (default 6).
    hinge_edge: horizontal edge carrying the hinge ('back', 'front', 'left', or 'right'; default 'back').
    open_degrees: maximum upward opening angle in degrees (default 85.0).
    color: main lid colour (default '#7a5434').
    trim_color: accent colour for the two hinge plates along the hinged edge (default '#303338').
    name: group name for the returned hinged Group (default 'hinged_lid').
    """
    edge = hinge_edge.strip().lower()
    if edge not in _HINGE_AXIS:
        raise ValueError(
            f"hinged_lid: hinge_edge must be one of 'back', 'front', 'left', 'right' (got {hinge_edge!r})"
        )
    if open_degrees <= 0:
        raise ValueError(f"hinged_lid: open_degrees must be > 0 (got {open_degrees})")

    prefix = "" if name == "hinged_lid" else f"{name}_"
    if rounded:
        if edge in ("back", "front"):
            outline = _vault_outline(depth, thickness, arch_height, max(3, arch_steps))
            lid = (
                mw.extrude(outline, width, color=color, name=f"{prefix}lid")
                .turn(90, about="up")
                .place("bottom", at=mw.ORIGIN)
            )
        else:
            outline = _vault_outline(width, thickness, arch_height, max(3, arch_steps))
            lid = mw.extrude(outline, depth, color=color, name=f"{prefix}lid").place(
                "bottom", at=mw.ORIGIN
            )
    else:
        lid = mw.box(width, thickness, depth, color=color, name=f"{prefix}lid").place(
            "bottom", at=mw.ORIGIN
        )

    # Two small hinge plates along the hinged edge mark the pivot side visually.
    plate_h = max(0.014, min(0.028, thickness * 0.65))
    plate_t = 0.012
    parts: list[mw.Part] = [lid]
    if edge in ("back", "front"):
        plate_w = max(0.04, min(0.09, width * 0.14))
        offset = width * 0.30
        anchor_self = "bottom_front" if edge == "back" else "bottom_back"
        anchor_lid = "bottom_back" if edge == "back" else "bottom_front"
        for idx, dx in enumerate((-offset, offset)):
            plate = mw.box(
                plate_w, plate_h, plate_t, color=trim_color, name=f"{prefix}hinge_{idx + 1}"
            ).place(anchor_self, at=lid.at(anchor_lid).move(left=dx))
            parts.append(plate)
    else:
        plate_d = max(0.04, min(0.09, depth * 0.14))
        offset = depth * 0.30
        anchor_self = "bottom_right" if edge == "left" else "bottom_left"
        anchor_lid = "bottom_left" if edge == "left" else "bottom_right"
        for idx, dz in enumerate((-offset, offset)):
            plate = mw.box(
                plate_t, plate_h, plate_d, color=trim_color, name=f"{prefix}hinge_{idx + 1}"
            ).place(anchor_self, at=lid.at(anchor_lid).move(front=dz))
            parts.append(plate)

    pivot_anchor, about_axis = _HINGE_AXIS[edge]
    return mw.group(name, parts).hinge(at=lid.at(pivot_anchor), about=about_axis, max=open_degrees)
