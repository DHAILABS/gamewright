"""A small bench for the notes tests (slice 30): a library top, legs made in a helper, a merged
brace, a lid on a hinge and rivets copied along an edge."""

import meshwright as mw

LEG_H = 0.42


def leg(name: str, x: float, z: float) -> mw.Part:
    """One leg, made in a helper (the script line chain names both calls)."""
    return mw.box(0.05, LEG_H, 0.05, color="#6b4f32", name=name).place("bottom", at=(x, 0, z))


def build(seed: int = 0) -> mw.Asset:
    lib = mw.library()
    top = lib.part("planked_top")(width=0.9, depth=0.4, thickness=0.04, boards=3, seed=seed, name="top")
    top = top.place("bottom", at=(0, LEG_H, 0))
    legs = [leg(f"leg_{i}", x, z) for i, (x, z) in enumerate([(-0.4, -0.15), (0.4, -0.15), (-0.4, 0.15), (0.4, 0.15)])]
    rail = mw.box(0.8, 0.04, 0.03, color="#5a4029", name="rail")
    strut = mw.box(0.03, 0.2, 0.03, color="#5a4029", name="strut")
    brace = mw.merge(
        "brace",
        rail.place("center", at=(0, 0.12, 0)),
        strut.place("bottom", at=(0, 0.12, 0)),
    )
    box = mw.box(0.3, 0.1, 0.25, color="#3b3d40", name="box").place("bottom", at=(0, LEG_H + 0.04, 0))
    lid = mw.box(0.3, 0.03, 0.25, color="#24262a", name="box_lid").place("bottom", at=(0, LEG_H + 0.14, 0))
    lid_group = mw.group("lid_hinge", lid).hinge((0, LEG_H + 0.14, -0.125), about="right", max=100)
    stud = mw.cylinder(0.008, 0.01, color="#cfa84c", name="stud").turn(90, about="front")
    studs = stud.repeat(5, toward="left", spacing=0.15, name="studs").place("center", at=(0, LEG_H + 0.02, 0.2 + 0.005))
    return mw.asset("notes_bench", top, *legs, brace, box, lid_group, studs)
