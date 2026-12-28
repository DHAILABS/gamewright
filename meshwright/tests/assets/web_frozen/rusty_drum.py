# Frozen copy of web/frontend/scripts/assets/rusty_drum.py at 4d5648f (the web session's hosted test of deformers
# and scatter on v2026.12.06.7). Slice 23b's tests build this copy; never update it to follow web/.
"""An abandoned oil drum in a yard: dented by knocks (`push`), bulged where it froze (`pull`), held
by a rusted steel band (`mw.band_around`), with a bent filler pipe (`mw.lattice`), limpets of
lichen-like fungus on its sides, rivets round the rims and gravel on the ground (`mw.scatter`)."""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"paint": "#3f6a8a", "steel": "#8d9296", "rust": "#7a4526", "cap": "#c9b27a",
                      "stem": "#e6dcc0", "stone": "#77746c", "soil": "#4a3b2b"})
    painted = mw.material("steel", tint=pal.paint, coating="rust", wear=0.45, grime=0.4, seed=seed)
    bare = mw.material("steel", tint=pal.steel, coating="rust", wear=0.6, grime=0.5, seed=seed + 1)

    r, h = 0.29, 0.88
    profile = [(0.0, 0.0), (r - 0.01, 0.0), (r + 0.006, 0.006), (r + 0.006, 0.022), (r, 0.03)]
    for y in (0.30, 0.58):                       # the two rolled hoops of a steel drum
        profile += [(r, y - 0.02), (r + 0.009, y), (r, y + 0.02)]
    profile += [(r, h - 0.03), (r + 0.006, h - 0.022), (r + 0.006, h - 0.004), (r - 0.012, h), (0.0, h)]
    drum = mw.lathe(profile, sides=56, material=painted, name="drum").smooth(40).place("bottom", at=mw.ORIGIN)

    # Knocks and one bulge. Dents first, so the band below follows them.
    drum = drum.push(drum.at("front").move(up=0.02, left=0.08), radius=0.16, depth=0.045)
    drum = drum.push(drum.at("right").move(up=0.17), radius=0.09, depth=0.022, falloff="sharp")
    drum = drum.push(drum.at("back").move(down=0.2, right=0.1), radius=0.12, depth=0.02)
    drum = drum.pull(drum.at("left").move(down=0.1), radius=0.14, depth=0.014, falloff="sphere")

    band = mw.band_around(drum, at=0.44, width=0.04, thickness=0.004, material=bare, name="band")

    # A filler pipe on the lid, bent over by a knock.
    pipe = mw.cylinder(0.022, 0.16, sides=14, material=bare, name="filler_pipe").place(
        "bottom", at=drum.at("top").move(down=0.004, left=0.14, front=0.05))
    pipe = pipe.deform(mw.lattice(pipe, divisions=(2, 4, 2)).move_point("top", right=0.06, down=0.015))

    def fungus(cap_r: float, name: str) -> mw.Group:
        stem = mw.cylinder(cap_r * 0.3, cap_r * 0.5, sides=6, color=pal.stem, name=f"{name}_stem").place("bottom", at=mw.ORIGIN)
        cap = mw.lathe([(0.0, 0.0), (cap_r, 0.0), (cap_r * 0.8, cap_r * 0.35), (0.0, cap_r * 0.5)], sides=10,
                       color=pal.cap, name=f"{name}_cap").place("bottom", at=stem.at("top").move(down=cap_r * 0.1))
        return mw.group(name, stem, cap)

    fungi = mw.scatter([fungus(0.03, "fungus_big"), fungus(0.018, "fungus_small")], over=drum, facing="sides",
                       height=(0.05, 0.8), avoid=band, clusters=(4, 0.16), count=26, spacing=0.004,
                       scale=(0.7, 1.3), weights=[1.0, 2.0], align=0.6, tilt=8.0, name="fungi", seed=seed)

    stone = mw.material("granite", tint=pal.stone, grime=0.2, seed=seed)
    kinds = [mw.rock(0.05, 0.028, 0.04, seed=seed + i, kind="pebble", budget=40, material=stone, name=f"pebble_{i + 1}")
             for i in range(3)]
    gravel = mw.scatter(kinds, region=0.75, avoid=drum, count=45, scale=(0.5, 1.3), merge=True, name="gravel", seed=seed + 5)

    return mw.asset("rusty_drum", drum, band, pipe, fungi, gravel, budget=30000, palette=pal, style="realistic")
