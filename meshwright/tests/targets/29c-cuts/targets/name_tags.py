# request: two key-ring name tags to print on a filament printer, one with the name cut in, one with it raised
# purpose: print
# style: flat
"""Slice 29c, target 3: the same key-ring tag twice, side by side: the name engraved 0.8 mm into
the first, and embossed 0.8 mm above the second. Each has a 5 mm ring hole drilled through.
`examples/print_name_tag.py` is the embossed one with an engraved line under the name.

    uv run meshwright build tests/targets/29c-cuts/targets/name_tags.py --render "top, print" --process fdm
"""

import meshwright as mw

MM = 0.001
NAME = "ASTRID"


def tag(name: str, raised: bool) -> mw.Part:
    plate = mw.box(60 * MM, 4 * MM, 22 * MM, color="#3a7bc8", bevel=1 * MM, name=name)
    plate = plate.place("bottom", at=mw.ORIGIN).drill(5 * MM, on="top", at=(-23 * MM, 0))
    if raised:
        letters = mw.text(NAME, 9 * MM, weight=0.16)
        return plate.emboss(letters, 0.8 * MM, on="top", at=(5 * MM, 0), color="#f4f1e8")
    # Cut in, the ridges left inside the letters (an A's or an R's small counter) are the walls:
    # lighter strokes leave them at least the filament printer's 1 mm.
    letters = mw.text(NAME, 9 * MM, weight=0.12, spacing=0.1)
    return plate.engrave(letters, 0.8 * MM, on="top", at=(5 * MM, 0), color="#14304f")


def build(seed: int = 0) -> mw.Asset:
    cut_in = tag("engraved_tag", raised=False).move(front=14 * MM)
    raised = tag("embossed_tag", raised=True).move(back=14 * MM)
    return mw.asset(
        "name_tags",
        cut_in,
        raised,
        mw.allow("floating_parts", reason="two tags, printed as two objects"),
        print=mw.print(process="fdm"),
    )
