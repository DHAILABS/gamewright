"""Copper, a mountain fox with a cream brush and oversized ears."""
import meshwright as mw


def build(seed=0):
    rig = mw.rig.quadruped(height=0.65, name="Copper")
    palette = mw.palette({"red": "#B04A1B", "cream": "#FFE5BC", "ink": "#201B19"})
    bones = {b.name: b for b in rig.bones}

    def segment(name, a, b):
        joint = bones[name]
        return mw.capsule(joint.head, joint.tail, radius=a, end_radius=b)

    def part(name, colour, *pieces, budget=850):
        return rig.bind(mw.blob(*pieces, blend=.022, detail=.009, budget=budget,
                                color=colour, name=name))

    body = [mw.ellipsoid(.145, .16, .38).move(up=.56, back=.08),
            segment("Neck1", .153, .108), segment("Neck2", .12, .103),
            mw.ellipsoid(.111, .105, .123).move(up=.723, front=.488),
            segment("Head", .075, .031)]
    socks = []
    for side, sign in [("Left", 1), ("Right", -1)]:
        body.extend([segment(side+"Thigh", .093, .052),
                     segment(side+"ShoulderBlade", .113, .061),
                     segment(side+"UpperArm", .064, .037),
                     mw.capsule((sign*.058, .78, .455), (sign*.113, .946, .427),
                                radius=.056, end_radius=.004)])
        for name in ("Shin", "Forearm"):
            socks.append(segment(side+name, .046, .026))
        for name in ("Hind", "Front"):
            socks.extend([segment(side+name+"Foot", .026, .023),
                          segment(side+name+"Toes", .033, .023)])
    parts = [part("russet", palette.red, *body, budget=4500),
             part("stockings", palette.ink, *socks, budget=1600),
             part("brush", palette.red, segment("Tail1", .062, .085),
                  segment("Tail2", .085, .105), segment("Tail3", .105, .079)),
             part("tip", palette.cream, segment("Tail4", .088, .024)),
             part("bib", palette.cream, mw.capsule((0, .68, .528), (0, .465, .223),
                                                    radius=.056, end_radius=.082))]
    for name, x, y, z, radius in [("nose", 0., .646, .699, .026),
                                  ("left", .071, .746, .574, .017),
                                  ("right", -.071, .746, .574, .017)]:
        parts.append(mw.blob(mw.sphere(radius), detail=.004, budget=96,
                             color=palette.ink, name=name).place("center", at=(x,y,z)).on(bones["Head"]))
    return mw.asset("copper", rig, parts, palette=palette, budget=12000,
                    clips=rig.clips(("idle", "walk", "trot", "run")), style="painted")
