"""A second, independent implementation of the Lantern Run rules, written from the brief.

It exists only to cross-check the Godot simulation (see tests/verify.py).
A level is the parsed level JSON, used as it is.
"""


def overlap(a, b):
    """a and b are (left, top, w, h)."""
    acx, acy = a[0] + a[2] / 2, a[1] + a[3] / 2
    bcx, bcy = b[0] + b[2] / 2, b[1] + b[3] / 2
    return abs(acx - bcx) < (a[2] + b[2]) / 2 and abs(acy - bcy) < (a[3] + b[3]) / 2


def square(cx, cy):
    return (cx - 5, cy - 5, 10, 10)


def near(p, q):
    return abs(p[0] - q[0]) <= 5 and abs(p[1] - q[1]) <= 5


def approach(value, target, speed):
    if abs(target - value) <= speed:
        return target
    return value + speed if target > value else value - speed


class Game:
    def __init__(self, level):
        self.level = level
        self.p = [float(v) for v in level["start"]]
        self.wardens = [[float(v) for v in w["a"]] for w in level.get("wardens", [])]
        self.heading = ["b"] * len(self.wardens)
        self.lit = [False] * len(level.get("lanterns", []))
        self.lives = level.get("lives", 3)
        self.state = "playing"
        self.time = 0
        self.cooldown = 0
        self.dash_left = 0
        self.dash_before = False

    def free(self, x, y):
        w, h = self.level["arena"]
        if x - 5 < 0 or y - 5 < 0 or x + 5 > w or y + 5 > h:
            return False
        solid = list(self.level.get("walls", []))
        if not all(self.lit):
            solid.append(self.level["gate"])
        return not any(overlap(square(x, y), s) for s in solid)

    def tick(self, keys):
        if self.state != "playing":
            return
        self.time += 1

        if self.cooldown > 0:
            self.cooldown -= 1
        dash = "dash" in keys
        if dash and not self.dash_before and self.cooldown == 0:
            self.dash_left, self.cooldown = 10, 45
        self.dash_before = dash
        step = 1.5
        if self.dash_left:
            step = 4.5
            self.dash_left -= 1

        dx = ("right" in keys) - ("left" in keys)
        dy = ("down" in keys) - ("up" in keys)
        if dx and dy:
            step = step * 0.7071
        if self.free(self.p[0] + dx * step, self.p[1]):
            self.p[0] += dx * step
        if self.free(self.p[0], self.p[1] + dy * step):
            self.p[1] += dy * step

        for i, spec in enumerate(self.level.get("wardens", [])):
            target = spec[self.heading[i]]
            speed = spec.get("speed", 1.0)
            pos = self.wardens[i]
            pos[0] = approach(pos[0], target[0], speed)
            pos[1] = approach(pos[1], target[1], speed)
            if pos[0] == target[0] and pos[1] == target[1]:
                self.heading[i] = "a" if self.heading[i] == "b" else "b"

        lanterns = self.level.get("lanterns", [])
        for i, lantern in enumerate(lanterns):
            if near(self.p, lantern):
                self.lit[i] = True
        for i, lantern in enumerate(lanterns):
            if any(near(w, lantern) for w in self.wardens):
                self.lit[i] = False

        if any(overlap(square(*self.p), square(*w)) for w in self.wardens):
            self.lives -= 1
            self.p = [float(v) for v in self.level["start"]]
            self.dash_left = 0
            if self.lives <= 0:
                self.state = "lost"
                return

        if all(self.lit) and overlap(square(*self.p), self.level["gate"]):
            self.state = "won"

    def observe(self, tick):
        return {"tick": tick, "player": list(self.p), "wardens": [list(w) for w in self.wardens],
                "lanterns": list(self.lit), "lit": sum(self.lit), "lives": self.lives,
                "state": self.state, "time": self.time, "dash_ready": self.cooldown == 0}


def keys_at(script, t):
    held = set()
    for entry in script.get("inputs", []):
        if entry["from"] <= t <= entry["to"]:
            held.update(entry["keys"])
    return held


def simulate(script, level):
    game, t, out = Game(level), 0, []
    for wanted in script.get("observe", []):
        while t < wanted:
            t += 1
            game.tick(keys_at(script, t))
        out.append(game.observe(wanted))
    return {"observations": out}
