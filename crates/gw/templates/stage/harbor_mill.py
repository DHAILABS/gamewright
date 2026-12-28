"""Painted mill kit. One rigid building, one group spinning on its own axle."""
import meshwright as mw


def build():
    cream, ink, oak = "#ffedbe", "#253349", "#82442b"
    tile, brass, teal = "#c0412c", "#ffb945", "#1a8387"
    # Profile heights are local. Ground the tower before seating the roof.
    tower = mw.lathe([(1.05, 0), (1.05, .25), (.77, 3.4), (.77, 3.55)],
                     sides=24, color=cream).place("bottom", at=mw.ORIGIN)
    parts = [tower, mw.cylinder(1.12, .23, color=ink).place("bottom", at=mw.ORIGIN)]
    for h, radius, color in [(.28, 1.10, brass), (1.60, .986, teal),
                             (3.19, .87, oak), (3.44, .96, ink), (3.54, 1.04, brass)]:
        parts.append(mw.cylinder(radius, .10, color=color).move(up=h))
    roof = mw.lathe([(1.15, 0), (1.06, .14), (.76, .29), (.44, .63), (.22, .85), (.05, 1.16)],
                    sides=20, color=tile).place("bottom", at=tower.at("top"))
    parts.extend([roof, mw.cylinder(.108, .26, color=brass).place("bottom", at=roof.at("top"))])
    # A window on each side, with a sill and muntins.
    for a in range(0, 360, 60):
        for size, tint, y, z in [
            ((.41, .73, .16), ink, 2.22, .89), ((.30, .57, .05), brass, 2.22, .983),
            ((.46, .08, .20), teal, 1.85, .96), ((.035, .6, .04), oak, 2.22, 1.02),
            ((.33, .04, .04), oak, 2.30, 1.02)
        ]:
            part = mw.box(*size, color=tint).move(up=y, front=z)
            parts.append(part.turn(a, around=mw.ORIGIN))
    parts += [mw.box(.68, 1.23, .18, color=oak).move(up=.85, front=1.02),
              mw.box(.52, 1.10, .08, color=teal).move(up=.82, front=1.15),
              mw.box(.085, .085, .09, color=brass).move(up=.82, front=1.20, left=.15)]
    axle = mw.Point(0, 3.12, 1.50)

    def shaft(radius, depth, color, z):
        return mw.cylinder(radius, depth, color=color).turn(90, about="left").move(up=axle.y, front=z)

    parts.append(shaft(.14, .97, ink, 1.07))
    vanes = [shaft(.32, .33, oak, axle.z), shaft(.22, .11, brass, 1.70),
             shaft(.095, .06, teal, 1.78)]
    for a in range(24, 384, 90):
        pieces = [(.13, 2.63, .12, 0, 1.35, oak), (.48, 1.84, .06, .275, 1.65, cream),
                  (.48, .22, .08, .275, 2.37, tile), (.05, 1.91, .08, .53, 1.66, brass)]
        pieces += [(.56, .045, .085, .27, .73 + i * .37, oak) for i in range(6)]
        for w, h, d, x, y, color in pieces:
            slat = mw.box(w, h, d, color=color).move(left=x, up=y+axle.y, front=axle.z)
            vanes.append(slat.turn(a, about="front", around=axle))

    # spin exports a translated glTF group. Descendants use that local frame.
    sails = mw.group("Sails", *vanes).spin(at=axle, about="front")
    return mw.asset("HarborMill", mw.group("Tower", *parts), sails,
                    style="neutral", budget=9000)
