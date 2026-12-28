"""Write the one-kilometre level/Design Mode test place. Python 3, no packages."""
from array import array
import json
import math
from pathlib import Path
import shutil
import struct
import sys


def sample(x, z):
    # The 450 m face runs east, then bends south-east. The apron below
    # the face stays level so the change really is 450000 mm in one step.
    gap = z + 270 - max(0, x - 150)
    if gap < 0:
        return 454000, 0, 0, 1
    if -235 <= x < -98:
        if gap < 9:
            return 294000, 0, 0, 1
        if gap < 18:
            return 104000, 0, 0, 1
    if z >= 180 and abs(x) >= 66:
        return 250000, 0, 1, 1
    if 298 <= z < 303:
        return 250000, 0, 1, 1
    # A flat patch surrounds two shelving basins and the stair landing.
    r = math.hypot(x + 66, z)
    d = min(r - 36, math.hypot(x - 23, z - 36) - 22)
    if d < 16:
        h = round(max(-3.5, 0.25 * d) * 1000)
        return h, max(0, -h), int(h >= -600), int(d < 1)
    fade = max(0, min(1, (gap - 25) / 50, (d - 20) / 50))
    rise = 6 + 3 * math.cos(x / 29) + 3 * math.sin(z / 14 + x / 37)
    return 4000 + round(1000 * fade * rise), 0, 1, int(gap < 12 or rise > 10)


def generate(out):
    out.mkdir(parents=True, exist_ok=True)
    heights, water, stand, paint = array('i'), array('I'), bytearray(), bytearray()
    beds, levels = array('i'), array('i')
    for row in range(1000):
        for col in range(1000):
            x, z = col - 500, row - 500
            h, w, s, p = sample(x, z)
            beds.append(h)
            levels.append(h + w if w else -2147483648)
            if -71 <= x < -61 and 30 <= z < 55:
                h, w, s = 5000, 0, 1
                if ((x in (-71, -67) and 45 <= z < 51) or
                    (z == 50 and -71 <= x < -66) or
                    (z == 45 and -71 <= x < -66 and x not in (-69, -68))):
                    s = 0
            elif -68 <= x < -64 and 55 <= z < 58:
                h, w, s = 4750 - 250 * (z - 55), 0, 1
            elif -321 <= x <= -300 and 339 <= z <= 360:
                # The chamber is a disconnected island of walking cells.
                h, w = 2500, 0
                s = int(-320 <= x < -300 and 340 <= z < 360)
            heights.append(h)
            water.append(w)
            stand.append(s)
            paint.append(p)
    assert heights.itemsize == water.itemsize == 4
    if sys.byteorder != 'little':
        beds.byteswap()
        levels.byteswap()
        heights.byteswap()
        water.byteswap()
    with (out / 'moor.ground').open('wb') as f:
        f.write(struct.pack('<8sIIiiIIII24x', b'GWGROUND', 1, 64, -500, -500,
                            1000, 1000, 1000, 0))
        heights.tofile(f)
        water.tofile(f)
        f.write(stand)
    with (out / 'moor.scene').open('wb') as f:
        f.write(struct.pack('<8siiII', b'GWSCENE1', -500, -500, 1000, 1000))
        beds.tofile(f)
        levels.tofile(f)
        f.write(bytes(1000000))
        f.write(paint)
    textures = Path(__file__).resolve().parents[3] / 'examples/ground'
    surfaces = {}
    for name, size in [('grass', 3), ('rock', 5)]:
        surfaces[name] = dict(size=size, projection='world')
        for channel in ['albedo', 'normal', 'arm']:
            file = f'{name}_{channel}.jpg'
            shutil.copyfile(textures / file, out / file)
            surfaces[name]['orm' if channel == 'arm' else channel] = file

    def cells(*xyz):
        return [round(v * 4) for v in xyz]

    def box(x, y, z, x1, y1, z1, paint='wood'):
        return dict(op='add', min=cells(x, y, z), max=cells(x1, y1, z1), paint=paint)

    deck = [box(-71, 4.75, 30, -61, 5, 55)]
    for x in [-70, -62]:
        for z in [31, 39, 47, 54]:
            deck.append(box(x, -2, z, x + .5, 4.75, z + .5, 'beam'))
    stairs = [box(-68, 4, 55 + i, -64, 4.75 - i*.25, 56 + i)
              for i in range(3)]
    hut = [
        box(-71, 5, 45, -70.75, 8, 51, 'beam'),
        box(-66.25, 5, 45, -66, 8, 51, 'beam'),
        box(-71, 5, 50.75, -66, 8, 51),
        box(-71, 5, 45, -69.5, 8, 45.25),
        box(-67.5, 5, 45, -66, 8, 45.25),
        box(-69.5, 7.5, 45, -67.5, 8, 45.25),
        box(-71.5, 8, 44.5, -65.5, 8.25, 51.5, 'ceiling-roof'),
    ]
    chamber = [
        box(-321, 2.25, 339, -299, 2.5, 361, 'rock'),
        box(-321, 6.5, 339, -299, 6.75, 361, 'rock'),
        box(-321, 2.5, 339, -320, 6.5, 361, 'rock'),
        box(-300, 2.5, 339, -299, 6.5, 361, 'rock'),
        box(-320, 2.5, 339, -300, 6.5, 340, 'rock'),
        box(-320, 2.5, 360, -300, 6.5, 361, 'rock'),
        box(-313, 2.5, 340, -307, 6.5, 340.25, 'beam'),
    ]
    plan = dict(
        version=1, unit=.25, haze_start=120, haze_full=900, draw_distance=1000,
        terrain=dict(zone='test-moor', travel='walk-test', file='moor.ground', materials=['grass', 'rock'],
                     scene='moor.scene', cliff=1),
        palette={'grass': [.21, .29, .12], 'rock': [.34, .32, .30],
                 'wood': [.45, .26, .12], 'beam': [.22, .12, .055],
                 'ceiling-roof': [.16, .11, .07]},
        surfaces=surfaces, parts=dict(landing=deck + stairs + hut + [
            dict(op='mark', kind='room', at=cells(-68.5, 5, 48))]),
        connections={'down': {}, 'up': {}},
        steps=chamber + [dict(op='place', part='landing', at=[0, 0, 0]),
               dict(op='mark', kind='site:Landing', at=cells(-65, 5, 42)),
               dict(op='mark', kind='site:Barrow chamber', at=cells(-310, 2.5, 350)),
               dict(op='mark', kind='exit:down', at=cells(-62.5, 5, 40.5)),
               dict(op='mark', kind='entry:down', at=cells(-309.5, 2.5, 355.5)),
               dict(op='mark', kind='exit:up', at=cells(-309.5, 2.5, 357.5)),
               dict(op='mark', kind='entry:up', at=cells(-62.5, 5, 42.5), yaw=180),
               dict(op='mark', kind='spawn', at=cells(-65, 5, 42))])
    eyes = [
        ('foot', '-42.5,5.65,-251.5,346,58'),
        ('prospect', '-302.5,251.65,182.5,21,-19'),
        ('diagonal', '284.5,5.65,-128.5,310,13'),
        ('crossing', '-53.5,251.65,300.5,82,-15'),
        ('shore', '-28.5,2.03,0.5,260,-9'),
        ('site_flight', '-65,17,64,0,-25'),
        ('chamber', '-310,4.15,350,0,0'),
        ('exit_down', '-62.5,6.65,42.5,0,-18'),
        ('exit_up', '-309.5,4.15,355.5,180,-18'),
        ('deck', '-64,6.65,35,199,-10'),
    ]
    for file, data in [('moor.plan.json', plan), ('eyes.json', [
            dict(file=name + '.png', at=at) for name, at in eyes])]:
        (out / file).write_text(json.dumps(data, indent=2) + '\n')


if __name__ == '__main__':
    generate(Path(sys.argv[1]))
