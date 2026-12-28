#!/usr/bin/env python3
"""Check ./check and ./shot against a second implementation of the brief.

Usage: python3 tools/verify.py [COUNT] [SEED]
Runs the worked examples, two authored routes on the default level (a win and a
loss) and COUNT random scripts, most of them on random levels. Observations must
agree with the Python rules below, and every pixel of each shot outside the HUD
box must equal the picture rasterised here.
Uses only the standard library. Writes its scratch files under out/verify/.
"""
import json
import math
import os
import random
import struct
import subprocess
import sys
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "out", "verify")
HUD_PIXELS = (240, 16)  # bottom-left 120 x 8 units at 2 pixels per unit
DIRECTIONS = ["left", "right", "up", "down"]


def hits(cx, cy, size, rect):
    """Brief's overlap rule for a square held by its centre and an [x, y, w, h] rectangle."""
    x, y, w, h = rect
    return abs(cx - (x + w / 2)) < (size + w) / 2 and abs(cy - (y + h / 2)) < (size + h) / 2


class Game:
    def __init__(self, level):
        self.level = level
        self.px, self.py = (float(v) for v in level["start"])
        self.wardens = [[float(w["a"][0]), float(w["a"][1]), "b"] for w in level["wardens"]]
        self.lit = [False] * len(level["lanterns"])
        self.lives = level["lives"]
        self.state = "playing"
        self.time = 0
        self.cooldown = self.dashing = 0
        self.dash_was_held = False
        self.events = {"dash": 0, "douse": 0, "caught": 0}

    def free(self, x, y):
        width, height = self.level["arena"]
        if x - 5 < 0 or x + 5 > width or y - 5 < 0 or y + 5 > height:
            return False
        if any(hits(x, y, 10, wall) for wall in self.level["walls"]):
            return False
        return all(self.lit) or not hits(x, y, 10, self.level["gate"])

    def tick(self, keys):
        if self.state != "playing":
            return
        self.time += 1
        if self.cooldown > 0:
            self.cooldown -= 1
        if "dash" in keys and not self.dash_was_held and self.cooldown == 0:
            self.dashing, self.cooldown = 10, 45
            self.events["dash"] += 1
        self.dash_was_held = "dash" in keys
        step = 1.5
        if self.dashing:
            step = 4.5
            self.dashing -= 1
        dx = ("right" in keys) - ("left" in keys)
        dy = ("down" in keys) - ("up" in keys)
        if dx and dy:
            step *= 0.7071
        if self.free(self.px + dx * step, self.py):
            self.px += dx * step
        if self.free(self.px, self.py + dy * step):
            self.py += dy * step
        for warden, patrol in zip(self.wardens, self.level["wardens"]):
            target = patrol[warden[2]]
            for axis in (0, 1):
                if abs(target[axis] - warden[axis]) <= patrol["speed"]:
                    warden[axis] = float(target[axis])
                elif target[axis] > warden[axis]:
                    warden[axis] += patrol["speed"]
                else:
                    warden[axis] -= patrol["speed"]
            if warden[:2] == list(target):
                warden[2] = "a" if warden[2] == "b" else "b"
        for i, (lx, ly) in enumerate(self.level["lanterns"]):
            if abs(self.px - lx) <= 5 and abs(self.py - ly) <= 5:
                self.lit[i] = True
        for i, (lx, ly) in enumerate(self.level["lanterns"]):
            if self.lit[i] and any(abs(w[0] - lx) <= 5 and abs(w[1] - ly) <= 5 for w in self.wardens):
                self.lit[i] = False
                self.events["douse"] += 1
        if any(abs(self.px - w[0]) < 10 and abs(self.py - w[1]) < 10 for w in self.wardens):
            self.lives -= 1
            self.px, self.py = (float(v) for v in self.level["start"])
            self.dashing = 0
            self.events["caught"] += 1
            if self.lives <= 0:
                self.state = "lost"
                return
        if all(self.lit) and hits(self.px, self.py, 10, self.level["gate"]):
            self.state = "won"

    def observation(self, tick):
        return {"tick": tick, "player": [self.px, self.py], "wardens": [w[:2] for w in self.wardens],
                "lanterns": list(self.lit), "lit": sum(self.lit), "lives": self.lives,
                "state": self.state, "time": self.time, "dash_ready": self.cooldown == 0}


def reference(script, level):
    """Observations and the game after the last observed tick."""
    game, rows = Game(level), []
    watch = script["observe"]
    for tick in range(0, max(watch, default=0) + 1):
        if tick:
            keys = set()
            for hold in script["inputs"]:
                if hold["from"] <= tick <= hold["to"]:
                    keys.update(hold["keys"])
            game.tick(keys)
        rows += [game.observation(tick)] * watch.count(tick)
    return rows, game


def picture(game):
    """Rows of (r, g, b) at 2 pixels per unit, shapes snapped to whole pixels, without the HUD."""
    level = game.level
    width, height = (int(v * 2 + 0.5) for v in level["arena"])

    def colour(text):
        return tuple(bytes.fromhex(text))
    rows = [[colour("14161C")] * width for _ in range(height)]

    def fill(x, y, w, h, text):
        left, top = math.floor(x * 2 + 0.5), math.floor(y * 2 + 0.5)
        for row in rows[max(top, 0):max(top + int(h * 2), 0)]:
            for column in range(max(left, 0), min(left + int(w * 2), width)):
                row[column] = colour(text)
    for wall in level["walls"]:
        fill(*wall, "5B6C7D")
    fill(*level["gate"], "6BCB77" if all(game.lit) else "7A4E2D")
    for (lx, ly), lit in zip(level["lanterns"], game.lit):
        fill(lx - 2, ly - 2, 4, 4, "FFE9A8" if lit else "3A3F4B")
    for warden in game.wardens:
        fill(warden[0] - 5, warden[1] - 5, 10, 10, "D1495B")
    fill(game.px - 5, game.py - 5, 10, 10, "F2C14E")
    return rows


def read_png(path):
    """Decode an 8-bit RGB or RGBA, non-interlaced PNG into rows of (r, g, b)."""
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    at, packed, header = 8, b"", None
    while at < len(data):
        length, kind = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + length]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            packed += body
        at += 12 + length
    width, height, depth, kind, _, _, interlace = header
    assert depth == 8 and kind in (2, 6) and interlace == 0, header
    n = 3 if kind == 2 else 4
    raw, stride = zlib.decompress(packed), width * n
    rows, previous = [], bytearray(stride)
    for y in range(height):
        base = y * (stride + 1)
        mode, line = raw[base], bytearray(raw[base + 1:base + 1 + stride])
        for i in range(stride):
            a = line[i - n] if i >= n else 0
            b, c = previous[i], previous[i - n] if i >= n else 0
            if mode == 1:
                line[i] = (line[i] + a) & 255
            elif mode == 2:
                line[i] = (line[i] + b) & 255
            elif mode == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif mode == 4:
                p = a + b - c
                near = min((abs(p - a), 0, a), (abs(p - b), 1, b), (abs(p - c), 2, c))[2]
                line[i] = (line[i] + near) & 255
        rows.append([tuple(line[i:i + 3]) for i in range(0, stride, n)])
        previous = line
    return width, height, rows


def run(tool, *args, cwd=ROOT):
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    subprocess.run([os.path.join(ROOT, tool), *args], check=True, cwd=cwd, env=env)


def differences(name, got, want):
    """Compare observation lists: positions to a hair, everything else exactly, types included."""
    if len(got) != len(want):
        return ["%s: %d observations, expected %d" % (name, len(got), len(want))]
    problems = []
    for a, b in zip(got, want):
        if sorted(a) != sorted(b):
            problems.append("%s tick %s: keys are %s" % (name, b["tick"], sorted(a)))
            continue
        for key in b:
            if key in ("player", "wardens"):
                pairs_a, pairs_b = ([a[key]], [b[key]]) if key == "player" else (a[key], b[key])
                flat_a, flat_b = [n for p in pairs_a for n in p], [n for p in pairs_b for n in p]
                same = len(flat_a) == len(flat_b) and all(abs(p - q) <= 1e-9 for p, q in zip(flat_a, flat_b))
            else:
                same = a[key] == b[key] and type(a[key]) is type(b[key])
            if not same:
                problems.append("%s tick %s: %s is %r, expected %r" % (name, b["tick"], key, a[key], b[key]))
    return problems


def verify(name, script, level=None, shot=True):
    """Return the problems found for one script and the reference game it ended in.

    With no level the tools are run without a level argument and must use level.json.
    """
    path = os.path.join(OUT, name + ".json")
    seen, image = os.path.join(OUT, name + ".out.json"), os.path.join(OUT, name + ".png")
    with open(path, "w") as file:
        json.dump(script, file)
    extra = []
    if level is None:
        level = json.load(open(os.path.join(ROOT, "level.json")))
    else:
        extra = [os.path.join(OUT, name + ".level.json")]
        with open(extra[0], "w") as file:
            json.dump(level, file)
    want, game = reference(script, level)
    run("check", path, seen, *extra)
    problems = differences(name, json.load(open(seen))["observations"], want)
    if shot:
        run("shot", path, image, *extra)
        width, height, rows = read_png(image)
        plain = picture(game)
        if (width, height) != (len(plain[0]), len(plain)):
            return problems + ["%s: shot is %d x %d" % (name, width, height)], game
        wrong = inked = 0
        for y in range(height):
            for x in range(width):
                differs = rows[y][x] != plain[y][x]
                if x < HUD_PIXELS[0] and y >= height - HUD_PIXELS[1]:
                    inked += differs
                elif differs:
                    wrong += 1
                    if wrong == 1:
                        problems.append("%s: pixel %d,%d is %s, expected %s" % (name, x, y, rows[y][x], plain[y][x]))
        if wrong:
            problems.append("%s: %d pixels differ outside the HUD" % (name, wrong))
        if inked < 100:
            problems.append("%s: only %d HUD pixels drawn" % (name, inked))
    return problems, game


def holds(moves, start=1):
    """Turn [(keys, ticks), ...] into input entries laid end to end."""
    inputs, tick = [], start
    for keys, ticks in moves:
        if keys:
            inputs.append({"from": tick, "to": tick + ticks - 1, "keys": keys.split()})
        tick += ticks
    return inputs, tick - 1


# Routes on the default level. The first dashes at the start, which saves 20 ticks.
WIN = [("up dash", 1), ("up", 19), ("right", 24), ("down", 60), ("right", 63), ("down", 17), ("left", 11),
       ("up", 67), ("right", 61), ("down", 70), ("right", 43), ("up", 74), ("right", 4)]
# Walk into the warden's lane and wait to be caught. The lap takes two patrol periods, so
# repeating it from the start position is caught at the same moment and spends every life.
CAUGHT = [("left", 30), ("down", 20), ("right", 86), ("up", 50), ("right", 78), ("", 136)]


def random_level(rng):
    """Walls, lanterns and wardens scattered so that lighting, dousing and catching all happen."""
    width, height = rng.choice([(320, 180)] * 6 + [(200, 120), (400, 260), (160, 90)])

    def point():
        return [rng.randrange(8, width - 7), rng.randrange(8, height - 7)]
    start = point()
    walls = []
    for _ in range(rng.randrange(0, 5)):
        w, h = rng.choice([(10, rng.randrange(20, height // 2)), (rng.randrange(20, width // 2), 10), (20, 20)])
        wall = [rng.randrange(0, width - w), rng.randrange(0, height - h), w, h]
        if not hits(start[0], start[1], 12, wall):
            walls.append(wall)
    lanterns = [point() for _ in range(rng.randrange(0, 6))]
    wardens = []
    for _ in range(rng.randrange(0, 4)):
        a = point()
        b = rng.choice([point(), [a[0], point()[1]], [point()[0], a[1]], a] + lanterns)
        if rng.random() < 0.3 and lanterns:
            a = [v + rng.choice([-30, 0, 30, 5.5]) for v in rng.choice(lanterns)]
        wardens.append({"a": a, "b": b, "speed": rng.choice([0.3, 0.5, 1, 1.0, 1.5, 2, 2.5])})
    gate = [rng.randrange(0, width - 20), rng.randrange(0, height - 30),
            rng.choice([10, 14, 20]), rng.choice([10, 20, 30])]
    return {"arena": [width, height], "start": start, "lives": rng.randrange(1, 5), "walls": walls,
            "lanterns": lanterns, "wardens": wardens, "gate": gate}


def as_holds(per_tick):
    """Run-length encode a list of key sets, one per tick from tick 1, into input entries."""
    inputs, tick = [], 1
    while tick <= len(per_tick):
        end, keys = tick, per_tick[tick - 1]
        while end < len(per_tick) and per_tick[end] == keys:
            end += 1
        if keys:
            inputs.append({"from": tick, "to": end, "keys": sorted(keys)})
        tick = end + 1
    return inputs


def seeking_script(rng, level):
    """Steer at the nearest dark lantern, then the gate, with dashes and stray wandering."""
    game, per_tick, wander, dash = Game(level), [], (0, set()), 0
    for _ in range(rng.randrange(50, 900)):
        if wander[0] == 0 and rng.random() < 0.03:
            wander = (rng.randrange(5, 60), set(rng.sample(DIRECTIONS, rng.randrange(0, 3))))
        if wander[0]:
            keys, wander = set(wander[1]), (wander[0] - 1, wander[1])
        else:
            dark = [p for p, lit in zip(level["lanterns"], game.lit) if not lit]
            gate = level["gate"]
            goals = dark or [[gate[0] + gate[2] / 2, gate[1] + gate[3] / 2]]
            gx, gy = min(goals, key=lambda p: abs(p[0] - game.px) + abs(p[1] - game.py))
            keys = set()
            if abs(gx - game.px) > 2:
                keys.add("right" if gx > game.px else "left")
            if abs(gy - game.py) > 2:
                keys.add("down" if gy > game.py else "up")
        if dash == 0 and rng.random() < 0.03:
            dash = rng.randrange(1, 70)
        if dash:
            keys.add("dash")
            dash -= 1
        per_tick.append(keys)
        game.tick(keys)
    watch = sorted(rng.sample(range(0, len(per_tick) + 20), rng.randrange(1, 12)))
    return {"inputs": as_holds(per_tick), "observe": watch}


def random_script(rng):
    """Mostly long, purposeful holds so runs get past the walls, with some overlap and noise."""
    inputs, tick = [], 1
    if rng.random() < 0.5:
        prefix, tick = holds(rng.choice([WIN, CAUGHT * 3])[:rng.randrange(1, 19)])
        inputs += prefix
        tick += 1
    for _ in range(rng.randrange(1, 40)):
        length = rng.choice([1, 2, 5, 20, 60, 120])
        keys = rng.sample(DIRECTIONS, rng.choice([0, 1, 1, 1, 2, 2, 3, 4])) + rng.choice([[], [], ["dash"]])
        start = max(1, tick - rng.choice([0, 0, 0, 3, 15]))
        inputs.append({"from": start, "to": start + length - 1, "keys": keys})
        tick = start + length
    rng.shuffle(inputs)
    watch = sorted(rng.sample(range(0, tick + 30), min(tick + 30, rng.randrange(1, 12))))
    return {"inputs": inputs, "observe": watch}


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 200
    rng = random.Random(int(sys.argv[2]) if len(sys.argv) > 2 else 1)
    os.makedirs(OUT, exist_ok=True)
    problems, endings, events = [], {}, {}

    def load(*parts):
        return json.load(open(os.path.join(ROOT, *parts)))
    default, sample = load("level.json"), load("example2", "sample-level.json")
    if default != load("example2", "level.json"):
        problems.append("level.json is not example2/level.json")

    # The worked examples, as files: the Python rules and the tools must both reproduce them.
    script, seen = load("example2", "script.json"), os.path.join(OUT, "example2.out.json")
    cases = ((default, [], "expected-default-level.json"),
             (default, [os.path.join(ROOT, "example2", "level.json")], "expected-default-level.json"),
             (sample, [os.path.join("example2", "sample-level.json")], "expected-sample-level.json"))
    for level, argument, expected in cases:
        want = load("example2", expected)["observations"]
        problems += differences("python rules, " + expected, reference(script, level)[0], want)
        run("check", os.path.join("example2", "script.json"), seen, *argument)
        problems += differences("check, " + expected, json.load(open(seen))["observations"], want)
    problems += verify("example2-default", script)[0]
    problems += verify("example2-sample", script, sample)[0]
    old = load("example1", "script.json")
    for a, b in zip(reference(old, default)[0], load("example1", "expected.json")["observations"]):
        a = dict(a, warden=a["wardens"][0])
        close = all(abs(p - q) <= 1e-9 for key in ("player", "warden") for p, q in zip(a[key], b[key]))
        if not close or any(a[key] != b[key] for key in ("tick", "lit", "lives", "state", "time")):
            problems.append("example1 tick %s: the Python rules disagree with expected.json" % b["tick"])
    problems += verify("example1", old)[0]
    # The wrappers find the default level from any working directory.
    run("check", os.path.join(ROOT, "example2", "script.json"), seen, cwd=OUT)
    want = load("example2", "expected-default-level.json")["observations"]
    problems += differences("check from another directory", json.load(open(seen))["observations"], want)

    win, end = holds(WIN)
    found, game = verify("win", {"inputs": win, "observe": [0, 44, 270, 413, 513, end, end + 50]})
    problems += found + ([] if game.state == "won" and game.time == end else ["win: not won at %d" % end])
    lose, end = holds(CAUGHT * 3)
    found, game = verify("lose", {"inputs": lose, "observe": list(range(0, end + 1, 100)) + [end]})
    problems += found + ([] if game.state == "lost" and game.lives == 0 else ["lose: not lost"])

    for i in range(count):
        kind = i % 4
        if kind == 0:
            level, script = None, random_script(rng)
        else:
            level = sample if kind == 1 and rng.random() < 0.5 else random_level(rng)
            script = seeking_script(rng, level) if rng.random() < 0.8 else random_script(rng)
        found, game = verify("random%03d" % i, script, level, shot=i % 3 == 0)
        problems += found
        endings[game.state] = endings.get(game.state, 0) + 1
        for key, n in game.events.items():
            events[key] = events.get(key, 0) + n
    print("endings:", dict(sorted(endings.items())), "events:", events)
    for line in problems[:40]:
        print("FAIL", line)
    print("%d scripts checked, %d problems" % (count + 5, len(problems)))
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
