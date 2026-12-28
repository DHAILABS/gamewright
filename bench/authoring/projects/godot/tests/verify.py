#!/usr/bin/env python3
"""Cross-checks ./check and ./shot against tests/reference.py.

    python3 tests/verify.py [RANDOM_CASES]     (run from anywhere; default 200)

It checks the worked examples against their expected files, then hand-made
cases (a win, a loss, dousing, dash edge cases) and a batch of random scripts
on the default level, the sample level and random levels, and last the pixels
of a number of screenshots. Everything it writes goes to tests/out/.
"""
import json
import os
import random
import struct
import subprocess
import sys
import zlib
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import reference  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "tests", "out")
ENV = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
TOLERANCE = 0.6
MOVES = ["left", "right", "up", "down"]


def load(*parts):
    with open(os.path.join(ROOT, *parts)) as f:
        return json.load(f)


DEFAULT = load("example2", "level.json")  # ./check must use this when no level is named
SAMPLE = load("example2", "sample-level.json")


# ---- making scripts and levels ----------------------------------------------

def compress(per_tick):
    """Turns a list of key sets (index 0 = tick 1) into input entries."""
    entries, start = [], 0
    for i in range(1, len(per_tick) + 1):
        if i == len(per_tick) or per_tick[i] != per_tick[start]:
            if per_tick[start]:
                entries.append({"from": start + 1, "to": i, "keys": sorted(per_tick[start])})
            start = i
    return entries


def drive(level, waypoints, max_ticks=4000, linger=0, rng=None, dash=0.0):
    """Steers the reference game through waypoints and returns the keys held each tick.

    With dash above zero, the dash key is pressed now and then for a few ticks.
    A waypoint (x, y, n) stands still for n ticks once it is reached.
    """
    game, per_tick, dash_hold = reference.Game(level), [], 0
    for waypoint in waypoints:
        (wx, wy), stuck = waypoint[:2], 0
        while game.state == "playing" and len(per_tick) < max_ticks:
            keys = set()
            if abs(game.p[0] - wx) > 0.8:
                keys.add("right" if wx > game.p[0] else "left")
            if abs(game.p[1] - wy) > 0.8:
                keys.add("down" if wy > game.p[1] else "up")
            if not keys:
                break
            if dash_hold > 0:
                dash_hold -= 1
                keys.add("dash")
            elif rng is not None and rng.random() < dash:
                dash_hold = rng.randint(0, 12)
                keys.add("dash")
            before = list(game.p)
            game.tick(keys)
            per_tick.append(keys)
            stuck = stuck + 1 if game.p == before else 0
            if stuck > 20:
                break
        for _ in range(waypoint[2] if len(waypoint) > 2 else 0):
            game.tick(set())
            per_tick.append(set())
    per_tick += [set()] * linger
    return per_tick


def script_from(per_tick, rng=None, extra=30):
    last = len(per_tick) + extra
    if rng is None:
        observe = list(range(0, last + 1))
    else:
        observe = sorted(rng.sample(range(0, last + 1), min(last + 1, 40)))
    return {"inputs": compress(per_tick), "observe": observe}


def mash(rng):
    """Raw key mashing with overlapping entries."""
    inputs, t = [], 1
    for _ in range(rng.randint(1, 40)):
        length = rng.randint(1, 120)
        keys = rng.sample(MOVES, rng.randint(0, 3))
        if rng.random() < 0.3:
            keys.append("dash")
        inputs.append({"from": t, "to": t + length, "keys": keys})
        t += rng.randint(0, length + 20)
    return {"inputs": inputs, "observe": sorted(rng.sample(range(0, t + 200), 30))}


def tour(level, rng):
    """Visits the lanterns in some order, then the gate, with random detours."""
    w, h = level["arena"]
    points = [tuple(p) for p in level["lanterns"]]
    rng.shuffle(points)
    gate = level["gate"]
    points.append((gate[0] + gate[2] / 2, gate[1] + gate[3] / 2))
    for _ in range(rng.randint(0, 6)):
        points.insert(rng.randint(0, len(points)), (rng.uniform(0, w), rng.uniform(0, h)))
    return script_from(drive(level, points, rng=rng, dash=rng.choice([0, 0.02, 0.1]),
                             linger=rng.randint(0, 150)), rng)


def half(rng, low, high):
    """A random number that is a whole or a half, so pixel rounding has no ties."""
    return rng.randint(int(low * 2), int(high * 2)) / 2


def random_level(rng):
    w, h = (320, 180) if rng.random() < 0.7 else (rng.randint(130, 400), rng.randint(60, 260))
    level = {"arena": [w, h], "lives": rng.randint(1, 4)}
    level["walls"] = [[half(rng, 0, w - 10), half(rng, 0, h - 10), half(rng, 3, 60), half(rng, 3, 60)]
                      for _ in range(rng.randint(0, 5))]
    level["lanterns"] = [[half(rng, 6, w - 6), half(rng, 6, h - 6)] for _ in range(rng.randint(0, 6))]
    level["gate"] = [half(rng, 0, w - 20), half(rng, 0, h - 20), half(rng, 6, 30), half(rng, 6, 30)]
    level["wardens"] = []
    for _ in range(rng.randint(0, 4)):
        a = [half(rng, 0, w), half(rng, 0, h)]
        b = [half(rng, 0, w), half(rng, 0, h)]
        if level["lanterns"] and rng.random() < 0.5:  # walk over a lantern, to douse it
            lx, ly = rng.choice(level["lanterns"])
            reach = half(rng, 5, 50)
            a, b = ([lx - reach, ly], [lx + reach, ly]) if rng.random() < 0.5 else ([lx, ly - reach], [lx, ly + reach])
        level["wardens"].append({"a": a, "b": b, "speed": rng.choice([0.5, 0.7, 1.0, 1.0, 1.5, 2.0, 3.3])})
    probe = reference.Game(dict(level, start=[0, 0]))
    for _ in range(1000):
        level["start"] = [half(rng, 5, w - 5), half(rng, 5, h - 5)]
        if probe.free(*level["start"]):
            break
    return level


WIN_ROUTE = [(60, 30), (60, 125), (150, 150), (185, 150), (185, 55), (150, 40), (225, 40), (225, 150),
             (260, 150), (282, 150), (282, 25), (310, 25)]
TO_WARDEN = [(60, 125), (185, 150), (185, 55), (250, 60)]  # after a catch the driver gets stuck, then starts over
# A warden that walks over the only lantern, right next to the gate.
DOUSE = {"arena": [200, 100], "start": [20, 50], "lives": 3, "walls": [], "lanterns": [[60, 50]],
         "wardens": [{"a": [60, 10], "b": [60, 46], "speed": 0.5}], "gate": [68, 44, 12, 12]}
BARE = {"arena": [100, 60], "start": [10, 10], "gate": [50, 20, 10, 10]}  # nothing to light: the gate is open


def keys(spec):
    """'1-12 left dash, 13-42 left' -> input entries."""
    entries = []
    for part in spec.split(","):
        span, *names = part.split()
        first, _, last = span.partition("-")
        entries.append({"from": int(first), "to": int(last or first), "keys": names})
    return entries


def every(n):
    return list(range(n + 1))


def fixed_cases():
    """(name, script, level or None for the default level)."""
    yield "example1", load("example1", "script.json"), None
    yield "example2", load("example2", "script.json"), None
    yield "example2_sample", load("example2", "script.json"), SAMPLE
    yield "win", script_from(drive(DEFAULT, WIN_ROUTE)), None
    yield "lose", script_from(drive(DEFAULT, TO_WARDEN * 3, linger=50), extra=200), None
    yield "caught_once", script_from(drive(DEFAULT, TO_WARDEN, linger=40)), None
    yield "closed_gate", script_from(drive(DEFAULT, [(60, 125), (185, 150), (185, 55), (225, 40), (282, 150),
                                                     (282, 25), (310, 25)])), None
    yield "corners", script_from(drive(DEFAULT, [(0, 0), (0, 180), (95, 180), (95, 0)])), None
    yield "opposite_keys", {"inputs": keys("1-50 left right down, 20-60 up, 30 right bogus"),
                            "observe": [0, 1, 19, 20, 30, 31, 50, 51, 60, 61]}, None
    yield "long", {"inputs": [], "observe": [0, 99, 100, 101, 199, 200, 201, 5000, 100000]}, None
    yield "empty", {"inputs": [], "observe": []}, None
    yield "no_keys", {}, None
    # Dash: held throughout gives one dash only; a press during the cooldown is wasted;
    # a press on the tick the cooldown runs out works; dashes go diagonally and without moving.
    yield "dash_held", {"inputs": keys("1-200 dash right down")}, None
    yield "dash_repress", {"inputs": keys("1-3 dash, 1-150 down, 20-30 dash, 43-44 dash, 46 dash, 60-95 dash, 97 dash"),
                           "observe": every(160)}, None
    yield "dash_hold_through", {"inputs": keys("1-3 dash, 40-50 dash, 60 dash"), "observe": every(120)}, None
    yield "dash_idle", {"inputs": keys("1 dash, 30-80 right, 47 dash, 48-49 up dash"), "observe": every(120)}, None
    yield "dash_into_warden", script_from(drive(DEFAULT, [(60, 125), (185, 150), (185, 55)])
                                          + [{"right", "dash"}] * 40 + [{"right"}] * 80), None
    yield "sample_tour", script_from(drive(SAMPLE, [(100, 90), (160, 60), (160, 90), (280, 150), (20, 160)])), SAMPLE
    yield "sample_lose", script_from(drive(SAMPLE, [(160, 60)] * 6, linger=200)), SAMPLE
    # Dousing: light the lantern, let the warden put it out, light it again and step into the gate.
    yield "douse", script_from(drive(DOUSE, [(56, 50), (40, 50, 45), (56, 50), (70, 50)], linger=20)), DOUSE
    # The same, but too late: the gate has closed again and blocks the way in.
    yield "douse_blocked", script_from(drive(DOUSE, [(56, 50), (30, 50), (56, 50), (56, 62), (80, 62), (80, 56)],
                                             linger=120)), DOUSE
    yield "douse_wait", script_from(drive(DOUSE, [(56, 50)], linger=400)), DOUSE
    yield "bare", script_from(drive(BARE, [(60, 10), (60, 25)])), BARE
    yield "still_warden", {"inputs": keys("1-90 right"), "observe": every(100)}, dict(
        DOUSE, wardens=[{"a": [60, 50], "b": [60, 50], "speed": 1}, {"a": [150, 90], "b": [190, 10], "speed": 3}])


def random_case(rng):
    kind = rng.random()
    level = None if kind < 0.3 else SAMPLE if kind < 0.45 else random_level(rng)
    actual = level or DEFAULT
    if rng.random() < 0.3:
        return mash(rng), level
    return tour(actual, rng), level


# ---- running and comparing --------------------------------------------------

def run_tool(tool, name, script, level, suffix):
    script_path = os.path.join(OUT, name + ".script.json")
    out = os.path.join(OUT, name + suffix)
    with open(script_path, "w") as f:
        json.dump(script, f)
    command = [os.path.join(ROOT, tool), script_path, out]
    if level is not None:
        command.append(os.path.join(OUT, name + ".level.json"))
        with open(command[-1], "w") as f:
            json.dump(level, f)
    subprocess.run(command, check=True, env=ENV, cwd=ROOT)
    return out


def run_check(name, script, level):
    with open(run_tool("check", name, script, level, ".out.json")) as f:
        return json.load(f)


def compare(got, want):
    """Returns (problem or None, largest position difference)."""
    worst = 0.0
    if set(got) != {"observations"} or len(got["observations"]) != len(want["observations"]):
        return "wrong shape", worst
    for g, w in zip(got["observations"], want["observations"]):
        if set(g) != set(w):
            return "tick %s: keys %s" % (w["tick"], sorted(g)), worst
        for key in ("tick", "lit", "lives", "state", "time", "lanterns", "dash_ready"):
            if g[key] != w[key] or type(g[key]) is not type(w[key]):
                return "tick %s: %s is %r, expected %r" % (w["tick"], key, g[key], w[key]), worst
        if len(g["wardens"]) != len(w["wardens"]):
            return "tick %s: %d wardens" % (w["tick"], len(g["wardens"])), worst
        for a, b in zip([g["player"]] + g["wardens"], [w["player"]] + w["wardens"]):
            worst = max(worst, abs(a[0] - b[0]), abs(a[1] - b[1]))
        if worst > TOLERANCE:
            return "tick %s: position off by %.3f" % (w["tick"], worst), worst
    return None, worst


# ---- screenshots ------------------------------------------------------------

def read_png(path):
    """Decodes an 8-bit RGB or RGBA PNG into (width, height, rows of (r, g, b))."""
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    pos, idat, head = 8, b"", None
    while pos < len(data):
        length, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            head = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
    width, height, depth, colour = head[:4]
    assert depth == 8 and colour in (2, 6), "unsupported PNG format"
    n = 3 if colour == 2 else 4
    raw, stride, rows, prev = zlib.decompress(idat), width * n, [], bytearray(width * n)
    for y in range(height):
        f = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - n] if i >= n else 0
            b, c = prev[i], (prev[i - n] if i >= n else 0)
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + b) & 255
            elif f == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append([tuple(line[x * n:x * n + 3]) for x in range(width)])
        prev = line
    return width, height, rows


def rgb(text):
    return tuple(int(text[i:i + 2], 16) for i in (1, 3, 5))


def check_shot(name, script, level):
    """Paints the expected picture (without the HUD) and compares it to ./shot."""
    width, height, rows = read_png(run_tool("shot", name, script, level, ".png"))
    level = level or DEFAULT
    full_w, full_h = level["arena"][0] * 2, level["arena"][1] * 2
    if (width, height) != (full_w, full_h):
        return "size is %dx%d" % (width, height)

    game, t = reference.Game(level), 0
    for wanted in script.get("observe", [])[-1:]:
        while t < wanted:
            t += 1
            game.tick(reference.keys_at(script, t))
    want = [[rgb("#14161C")] * full_w for _ in range(full_h)]

    def fill(x, y, w, h, colour):
        for py in range(max(0, round(y * 2)), min(full_h, round(y * 2) + round(h * 2))):
            for px in range(max(0, round(x * 2)), min(full_w, round(x * 2) + round(w * 2))):
                want[py][px] = rgb(colour)

    for wall in level.get("walls", []):
        fill(*wall, "#5B6C7D")
    fill(*level["gate"], "#6BCB77" if all(game.lit) else "#7A4E2D")
    for (lx, ly), on in zip(level.get("lanterns", []), game.lit):
        fill(lx - 2, ly - 2, 4, 4, "#FFE9A8" if on else "#3A3F4B")
    for wx, wy in game.wardens:
        fill(wx - 5, wy - 5, 10, 10, "#D1495B")
    fill(game.p[0] - 5, game.p[1] - 5, 10, 10, "#F2C14E")

    hud_pixels = 0
    for y in range(full_h):
        for x in range(full_w):
            if rows[y][x] != want[y][x]:
                if x < 240 and y >= full_h - 16:
                    hud_pixels += 1
                else:
                    return "pixel (%d, %d) is %s, expected %s" % (x, y, rows[y][x], want[y][x])
    if hud_pixels == 0:
        return "the HUD is empty"
    return None


# ---- main -------------------------------------------------------------------

def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 200
    os.makedirs(OUT, exist_ok=True)
    rng = random.Random(20261214)
    cases = list(fixed_cases())
    fixed = len(cases)
    cases += [("random%03d" % i,) + random_case(rng) for i in range(count)]
    for case in cases:
        case[1].setdefault("observe", every(200)) if case[1] else None

    def one(case):
        name, script, level = case
        want = reference.simulate(script, level or DEFAULT)
        problem, worst = compare(run_check(name, script, level), want)
        return name, problem, worst, want["observations"]

    failures, worst_all, endings, doused, dashes = 0, 0.0, {}, 0, 0
    with ThreadPoolExecutor(max_workers=8) as pool:
        for name, problem, worst, seen in pool.map(one, cases):
            worst_all = max(worst_all, worst)
            if seen:
                endings[seen[-1]["state"]] = endings.get(seen[-1]["state"], 0) + 1
                doused += any(a["lit"] > b["lit"] for a, b in zip(seen, seen[1:]))
                dashes += any(not o["dash_ready"] for o in seen)
            if problem:
                failures += 1
                print("FAIL check %s: %s" % (name, problem))
    print("check: %d cases, %d failed, largest position difference %g" % (len(cases), failures, worst_all))
    print("endings: %s; a lantern was seen doused in %d cases, a dash in %d"
          % (", ".join("%s x%d" % kv for kv in sorted(endings.items())), doused, dashes))

    for name, script, level, expected in (
            ("example2", cases[1][1], None, load("example2", "expected-default-level.json")),
            ("example2_sample", cases[1][1], SAMPLE, load("example2", "expected-sample-level.json"))):
        problem, worst = compare(run_check(name, script, level), expected)
        print("%s against its expected file: %s" % (name, problem or "ok (largest difference %g)" % worst))
        failures += bool(problem)

    shots = cases[:fixed] + cases[len(cases) - min(count, 30):]
    with ThreadPoolExecutor(max_workers=8) as pool:
        for case, problem in zip(shots, pool.map(lambda c: check_shot(*c), shots)):
            if problem:
                failures += 1
                print("FAIL shot %s: %s" % (case[0], problem))
    print("shot: %d pictures compared pixel by pixel outside the HUD" % len(shots))
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
