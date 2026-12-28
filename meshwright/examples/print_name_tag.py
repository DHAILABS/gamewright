# request: a key-ring name tag with the name raised, to print on a filament printer
# purpose: print
# style: flat
# Sizes (mm): tag 60 long, 22 wide, 4 thick, lying flat; ring hole 5 across; letters 9 tall, 0.8 proud;
# a line 0.6 deep cut under the name.
import meshwright as mw

MM = 0.001  # write every size in millimetres: 60 * MM is 60 mm


def build(seed: int) -> mw.Asset:
    # The tag lies flat on the ground, its edges rounded so it is kind in a pocket.
    tag = mw.box(60 * MM, 4 * MM, 22 * MM, color="#3a7bc8", bevel=1 * MM, name="tag")
    tag = tag.place("bottom", at=mw.ORIGIN)

    # The ring hole, drilled straight down through the tag near its left-hand end as seen from above
    # (at= is right and up as the face is seen, from the face's middle).
    tag = tag.drill(5 * MM, on="top", at=(-23 * MM, 0))

    # A line cut 0.6 mm into the top under the name, then the name raised 0.8 mm above it.
    tag = tag.engrave(mw.rect(36 * MM, 1.2 * MM), 0.6 * MM, on="top", at=(5 * MM, -7 * MM))
    name = mw.text("ASTRID", 9 * MM, weight=0.16)
    tag = tag.emboss(name, 0.8 * MM, on="top", at=(5 * MM, 1.5 * MM), color="#f4f1e8")

    return mw.asset("model", tag, detail="medium", print=mw.print(process="fdm"))
