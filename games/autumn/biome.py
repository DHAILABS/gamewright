"""Cook the wet Norwegian woodland with Meshwright Nature."""

import sys
from pathlib import Path

import meshwright as mw

pack = mw.biome(
    "boreal",
    age="mature",
    season="autumn",
    moisture=0.81,
    exposure=0.28,
    size=(26, 26),
    style="realistic",
    seed=712,
    platform="pc",
)
pack.write(Path(sys.argv[1]) / "boreal", render="none")
