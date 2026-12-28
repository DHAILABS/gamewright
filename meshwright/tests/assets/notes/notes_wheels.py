"""The seam wheels (slice 29's reference glb, imported into models/) on a plinth, for the notes
tests: a note on an imported model names the model part and the script line that placed it."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    plinth = mw.box(0.16, 0.02, 0.1, color="#8a8178", name="plinth")
    wheels = mw.mesh("seam_wheels", name="wheels").place("bottom", at=(0, 0.02, 0))
    return mw.asset("notes_wheels", plinth, wheels)
