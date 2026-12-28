"""Slice 34: the web session's frozen carousel scripts without their work-arounds (string swaps on
the frozen copies in tests/assets/web_frozen/, which are never changed)."""

from __future__ import annotations

from pathlib import Path

FROZEN = Path(__file__).resolve().parent / "assets" / "web_frozen"


def swap(src: str, old: str, new: str) -> str:
    assert old in src, f"work-around not found in the frozen script: {old[:80]!r}"
    return src.replace(old, new)


def helmet_without_workarounds() -> str:
    """The knight's helmet with the rolled rim its agent first drew (the band blew up on it), eye
    slits and breathing holes cut with the knife instead of dark inlays, and no `mw.allow`."""
    src = (FROZEN / "knights_helmet.py").read_text(encoding="utf-8")
    src = swap(
        src,
        "(0.0, 0.0), (0.0985, 0.0), (0.098, 0.060)",
        "(0.0, 0.0), (0.099, 0.0), (0.103, 0.003), (0.103, 0.010), (0.100, 0.014), (0.098, 0.060)",
    )
    start = src.index("    slits = [plate(")
    end = src.index('    breaths = mw.merge("breathing_holes", *holes)\n')
    end += len('    breaths = mw.merge("breathing_holes", *holes)\n')
    cut = (
        "    front = helm.faces(facing=\"front\", within=75)\n"
        "    helm = helm.knife(mw.rect(0.058, 0.011), on=front, at=[(-0.044, 0.003), (0.044, 0.003)], depth=0,\n"
        "                      material=dark)\n"
        "    helm = helm.extrude(helm.faces(\"new\"), -0.004, material=dark)\n"
        "    spots = []\n"
        "    for row, up in enumerate((0.050, 0.072, 0.094)):\n"
        "        for col in range(3):\n"
        "            for sign in (1, -1):\n"
        "                d = sign * (24 + col * 12 + (6 if row == 1 else 0))\n"
        "                x, _ = helm_radius(d)\n"
        "                spots.append((x, up - 0.150))\n"
        "    front = helm.faces(facing=\"front\", within=75)\n"
        "    helm = helm.knife(mw.circle(0.0045, sides=10), on=front, at=spots, depth=0, material=dark)\n"
        "    helm = helm.extrude(helm.faces(\"new\"), -0.003, material=dark)\n"
        "    slits, breaths = [], []\n"
    )
    src = src[:start] + cut + src[end:]
    src = swap(
        src,
        '    mw.allow("hidden_parts", root, reason="the stalk the horsehair grows from; the hair covers it all round")\n',
        "",
    )
    return src


def cart_without_workarounds() -> str:
    """The fruit cart with the stuffed sack its agent wanted (it collapsed, so the agent turned a lathe),
    its form made without a colour, and fruit heaped with `pile=True` (slice 23c) for negative spacing."""
    src = (FROZEN / "fruit_cart.py").read_text(encoding="utf-8")
    src = src.replace("spacing=-0.02", "pile=True")
    src = swap(
        src,
        "    sack = mw.lathe([(0.12, 0.0), (0.19, 0.06), (0.2, 0.22), (0.16, 0.4), (0.07, 0.47), (0.06, 0.5), (0.1, 0.56)],\n"
        "                    sides=12, smooth=True, material=sack_mat, name=\"sack\").smooth(60)\n",
        "    sack = mw.stuffed(mw.cylinder(0.176, 0.5, name=\"sack_form\"), tie=\"top\", settle_on=\"ground\", slump=0.1,\n"
        "                      material=sack_mat, seed=seed, name=\"sack\")\n",
    )
    # The lathe sack was drawn large and scaled by 0.88; the stuffed form is drawn at that size.
    src = swap(src, "sack.place(\"bottom\", at=mw.ORIGIN), sack_tie).scale(0.88)", "sack.place(\"bottom\", at=mw.ORIGIN))")
    return src


def watermill_without_workarounds() -> str:
    """The watermill with stuffed sacks (its agent turned lathes: "mw.stuffed with tie="top" slumps to half
    its height"), each form made without a colour."""
    src = (FROZEN / "watermill.py").read_text(encoding="utf-8")
    start = src.index("    def sack(r: float, h: float, sd: int, name: str) -> mw.Part:\n")
    end = src.index("    sack_a = tied(")
    src = src[:start] + (
        "    def tied(r: float, h: float, sd: int, name: str) -> mw.Group:\n"
        "        body = mw.stuffed(mw.cylinder(r, h, name=name + \"_form\"), tie=\"top\", settle_on=\"ground\", slump=0.1,\n"
        "                          material=m_sack, seed=seed + sd, name=name)\n"
        "        return mw.group(name + \"_tied\", body.place(\"bottom\", at=mw.ORIGIN))\n\n"
    ) + src[end:]
    # The lathe sacks were sunk 2 to 3.5 cm into the yard; a stuffed sack settles on its own floor.
    # A settled sack stands on its own bottom, a little wider than the lathe, so the sacks stand upright
    # (no lean) and the second stands a little further off.
    src = swap(src, 'tied(0.23, 0.80, 91, "sack_a").turn(-7.0, about="left")', 'tied(0.23, 0.80, 91, "sack_a")')
    src = swap(src, 'tied(0.21, 0.72, 92, "sack_b").turn(8.0, about="front")', 'tied(0.21, 0.72, 92, "sack_b")')
    src = swap(src, 'tied(0.20, 0.74, 93, "sack_c").turn(84.0, about="front")', 'tied(0.20, 0.74, 93, "sack_c")')
    src = swap(src, "move(\n        up=G - 0.02, right=3.22", "move(\n        up=G, right=3.22")
    src = swap(src, "move(\n        up=G - 0.02, right=3.30, front=BZ1 + 0.84", "move(\n        up=G, right=3.30, front=BZ1 + 0.95")
    src = swap(src, "mw.Point(-2.85, G - 0.035, BZ1 + 1.02)", "mw.Point(-2.85, G, BZ1 + 1.02)")
    return src


def still_without_workarounds() -> str:
    """The alchemist's still with what its agent wanted first: a two-tone flame (a pale core inside each
    flame) and a jar label that says what is in the jar."""
    src = (FROZEN / "alchemists_still.py").read_text(encoding="utf-8")
    src = swap(
        src,
        "        .place(\"bottom\", at=at)\n    )\n    return outer",
        "        .place(\"bottom\", at=at)\n    )\n"
        "    core = (\n"
        "        mw.lathe([(0.0, 0.0), (w * 0.45, height * 0.12), (w * 0.55, height * 0.28), (w * 0.3, height * 0.5),\n"
        "                  (0.0, height * 0.62)], sides=10, color=\"#fff4c8\", name=name + \"_core\")\n"
        "        .smooth()\n"
        "        .glow(\"#fff4c8\", strength=strength * 1.5)\n"
        "        .place(\"bottom\", at=at.move(up=height * 0.04))\n"
        "    )\n"
        "    return mw.group(name + \"_two_tone\", outer, core)",
    )
    src = swap(src, '"flame_yellow": "#ffc247",', '"flame_yellow": "#ffc247",\n            "flame_core": "#fff4c8",')
    src = swap(
        src,
        'name="jar_label").smooth()',
        'name="jar_label").smooth().text("SAL\\nAMMON", on="front", height=0.009, color="#3a2414").texels(weight=3)',
    )
    return src
