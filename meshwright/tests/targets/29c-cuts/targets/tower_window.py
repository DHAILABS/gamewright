# request: a round stone tower with an arched window cut right through it
# purpose: game
# style: realistic
"""Slice 29c, target 5: a turned tower (granite plinth, plaster shaft, slate cap: three materials
on one part, merged before the cut) with a window cut through it. The faces the cut leaves keep
their own material and UVs; the window's reveal takes the cutter's (dark timber).

    uv run meshwright build tests/targets/29c-cuts/targets/tower_window.py --render "front left, front"
"""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    granite = mw.material("granite", tint="#6c6e70", wear=0.2, seed=seed)
    plaster = mw.material("plaster", tint="#e6dfd0", wear=0.25, grime=0.3, seed=seed + 1)
    slate = mw.material("slate", tint="#4a5058", seed=seed + 2)
    timber = mw.material("oak", tint="#5a3e28", seed=seed + 3)
    # A lathe is centred on its own height, so each is moved up to its profile's middle.
    plinth = mw.lathe([(0.0, 0.0), (1.3, 0.0), (1.3, 0.6), (1.15, 0.8), (0.0, 0.8)], sides=32, material=granite, name="tower")
    shaft = mw.lathe([(0.0, 0.7), (1.05, 0.7), (0.95, 4.2), (0.0, 4.2)], sides=48, material=plaster)
    cap = mw.lathe([(0.0, 4.1), (1.25, 4.1), (0.0, 5.6)], sides=32, material=slate)
    tower = plinth.move(up=0.4).union([shaft.move(up=2.45), cap.move(up=4.85)])
    # An arched window: a box and a cylinder lying front to back, through both sides of the shaft.
    sill = mw.box(0.5, 0.7, 3.0, material=timber).move(up=2.55)
    arch = mw.cylinder(0.25, 3.0, sides=32, material=timber).turn(90, about="left").move(up=2.9)
    window = tower.cut([sill.union(arch)])
    return mw.asset("tower_window", window)
