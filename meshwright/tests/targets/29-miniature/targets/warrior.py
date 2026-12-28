# request: the tall skeleton warrior from the duel as a 32 mm resin miniature on a 25 mm round base, mid-chop
# purpose: print
# style: realistic
"""Slice 29, target 1: one fighter of `examples/skeleton_duel.py`, posed at the key of its chop
(a short `strike` clip from guard to the chop), printed 32 mm tall in high-detail resin on a 25 mm
round base. Thin bones and loose pieces are the test.

    uv run meshwright build tests/targets/29-miniature/targets/warrior.py --render "front left, print"
"""

from __future__ import annotations

import importlib.util
from pathlib import Path

import meshwright as mw

_spec = importlib.util.spec_from_file_location("skeleton_duel", Path(__file__).resolve().parents[4] / "examples" / "skeleton_duel.py")
duel = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(duel)


def build(seed: int = 0) -> mw.Asset:
    mats = {
        "bone": mw.material("limestone", tint=duel.PAL.bone, grime=0.5, seed=seed),
        "dark": mw.material("plaster", tint=duel.PAL.socket, grime=0.8, seed=seed + 1),
        "iron": mw.material("cast_iron", coating="rust", wear=0.9, grime=0.6, seed=seed + 2),
        "grip": mw.material("leather", tint=duel.PAL.grip, wear=0.5, grime=0.5, seed=seed + 3),
    }
    rig, parts = duel.fighter("tall", mats, "sword", duel.TALL, 0.0, mw.Point(0.0, 0.0, -duel.HOME))
    guard = duel.place("tall", 1.0, 0.0, duel.guard(), duel.TALL)
    chop = duel.place(
        "tall", 1.0, 0.0,
        duel.stance(20, lean=22, upper_arm_r=duel.R(70), forearm_r=duel.R(20), hand_r=duel.R(-10),
                    upper_arm_l=duel.R(-30), jaw=duel.R(-24), step=18),
        duel.TALL,
    )
    strike = mw.clip("strike", 0.4, {0.0: mw.pose(**guard), 0.4: mw.pose(**chop)}, loop=False)
    return mw.asset(
        "skeleton_warrior",
        mw.group("tall", *parts),
        rigs=[rig],
        palette=duel.PAL,
        detail="low",
        clips=[strike],
        print=mw.print(height_mm=32, process="resin_fine", base="round25", clip="strike", time=0.4),
    )
