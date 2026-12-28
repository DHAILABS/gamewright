"""Reusable four-legged wooden underframe part for meshwright."""

from __future__ import annotations

import meshwright as mw


def make(
    width: float = 0.86,
    depth: float = 0.86,
    height: float = 0.70,
    leg_width: float = 0.08,
    inset: float = 0.045,
    rails: bool = True,
    rail_height: float = 0.11,
    rail_thickness: float = 0.04,
    leg_color: mw.Color | str = "#5b4530",
    rail_color: mw.Color | str = "#49382a",
    name: str = "leg_frame",
) -> mw.Group:
    """Four vertical square legs set in from the corners of a rectangle, with optional top rails.

    width: outer rectangle width (left to right) that the frame supports, in metres (default 0.86).
    depth: outer rectangle depth (front to back) that the frame supports, in metres (default 0.86).
    height: leg height from floor to top face in metres (default 0.70).
    leg_width: square cross-section width of each leg in metres (default 0.08).
    inset: inward setback of the legs from each edge of the width x depth footprint, in metres (default 0.045).
    rails: include four horizontal apron rails flush with the leg tops when True (default True).
    rail_height: vertical height of each rail in metres (default 0.11).
    rail_thickness: thickness of each rail in metres (default 0.04).
    leg_color: colour for the four legs (default '#5b4530').
    rail_color: colour for the four rails when rails=True (default '#49382a').
    name: group name for the returned Group (default 'leg_frame').
    """
    span_w = width - 2.0 * inset
    span_d = depth - 2.0 * inset
    if span_w <= 2.0 * leg_width or span_d <= 2.0 * leg_width:
        raise ValueError(
            f"leg_frame: width={width}, depth={depth}, inset={inset}, leg_width={leg_width} "
            "leaves no clear span between legs"
        )
    if rails and rail_height > height:
        raise ValueError(f"leg_frame: rail_height ({rail_height}) cannot exceed height ({height})")

    prefix = "" if name == "leg_frame" else f"{name}_"
    half_x = span_w * 0.5 - leg_width * 0.5
    half_z = span_d * 0.5 - leg_width * 0.5

    leg_fl = mw.box(leg_width, height, leg_width, color=leg_color, name=f"{prefix}leg_front_left").place(
        "bottom", at=mw.Point(half_x, 0.0, half_z)
    )
    leg_fr = mw.box(leg_width, height, leg_width, color=leg_color, name=f"{prefix}leg_front_right").place(
        "bottom", at=mw.Point(-half_x, 0.0, half_z)
    )
    leg_bl = mw.box(leg_width, height, leg_width, color=leg_color, name=f"{prefix}leg_back_left").place(
        "bottom", at=mw.Point(half_x, 0.0, -half_z)
    )
    leg_br = mw.box(leg_width, height, leg_width, color=leg_color, name=f"{prefix}leg_back_right").place(
        "bottom", at=mw.Point(-half_x, 0.0, -half_z)
    )

    items: list[mw.Part | mw.Group] = [leg_fl, leg_fr, leg_bl, leg_br]
    if rails:
        rail_len_x = span_w - 2.0 * leg_width
        rail_len_z = span_d - 2.0 * leg_width
        rail_front = mw.box(
            rail_len_x, rail_height, rail_thickness, color=rail_color, name=f"{prefix}rail_front"
        ).place("top_left", at=leg_fl.at("top_right"))
        rail_back = mw.box(
            rail_len_x, rail_height, rail_thickness, color=rail_color, name=f"{prefix}rail_back"
        ).place("top_left", at=leg_bl.at("top_right"))
        rail_left = mw.box(
            rail_thickness, rail_height, rail_len_z, color=rail_color, name=f"{prefix}rail_left"
        ).place("top_front", at=leg_fl.at("top_back"))
        rail_right = mw.box(
            rail_thickness, rail_height, rail_len_z, color=rail_color, name=f"{prefix}rail_right"
        ).place("top_front", at=leg_fr.at("top_back"))
        items.extend([rail_front, rail_back, rail_left, rail_right])

    return mw.group(name, items).place("bottom", at=mw.ORIGIN)
