"""Reference rules for Lantern Run, phases 1 and 2. Hidden from the builders."""
import json

LEVEL1 = {
    "arena": [320, 180], "start": [20, 90], "lives": 3,
    "walls": [[100, 0, 10, 110], [200, 70, 10, 110], [140, 85, 30, 10]],
    "lanterns": [[60, 30], [150, 150], [150, 40], [260, 150]],
    "wardens": [{"a": [250, 20], "b": [250, 120], "speed": 1.0}],
    "gate": [300, 10, 14, 30],
}


def overlaps(cx, cy, rect):
    x, y, w, h = rect
    return abs(cx - (x + w / 2)) < (10 + w) / 2 and abs(cy - (y + h / 2)) < (10 + h) / 2


class Game:
    def __init__(self, level, phase):
        self.level, self.phase = level, phase
        self.p = list(map(float, level["start"]))
        self.w = [list(map(float, w["a"])) for w in level["wardens"]]
        self.toward_b = [True] * len(self.w)
        self.lit = [False] * len(level["lanterns"])
        self.lives, self.state, self.time, self.tick = level["lives"], "playing", 0, 0
        self.dash_ticks = self.cooldown = 0
        self.dash_held = False

    def blocked(self, x, y):
        aw, ah = self.level["arena"]
        if x < 5 or x > aw - 5 or y < 5 or y > ah - 5:
            return True
        rects = list(self.level["walls"])
        if not all(self.lit):
            rects.append(self.level["gate"])
        return any(overlaps(x, y, r) for r in rects)

    def step(self, keys):
        self.tick += 1
        if self.state != "playing":
            return
        self.time += 1
        step = 1.5
        if self.phase == 2:
            if self.cooldown > 0:
                self.cooldown -= 1
            held = "dash" in keys
            if held and not self.dash_held and self.cooldown == 0:
                self.dash_ticks, self.cooldown = 10, 45
            self.dash_held = held
            if self.dash_ticks > 0:
                step = 4.5
                self.dash_ticks -= 1
        dx = ("right" in keys) - ("left" in keys)
        dy = ("down" in keys) - ("up" in keys)
        if dx and dy:
            step *= 0.7071
        if dx and not self.blocked(self.p[0] + dx * step, self.p[1]):
            self.p[0] += dx * step
        if dy and not self.blocked(self.p[0], self.p[1] + dy * step):
            self.p[1] += dy * step
        for i, spec in enumerate(self.level["wardens"]):
            goal = spec["b"] if self.toward_b[i] else spec["a"]
            for axis in (0, 1):
                delta = goal[axis] - self.w[i][axis]
                move = max(-spec["speed"], min(spec["speed"], delta))
                self.w[i][axis] += move
            if self.w[i][0] == goal[0] and self.w[i][1] == goal[1]:
                self.toward_b[i] = not self.toward_b[i]
        for i, (lx, ly) in enumerate(self.level["lanterns"]):
            if abs(self.p[0] - lx) <= 5 and abs(self.p[1] - ly) <= 5:
                self.lit[i] = True
        if self.phase == 2:
            for wx, wy in self.w:
                for i, (lx, ly) in enumerate(self.level["lanterns"]):
                    if abs(wx - lx) <= 5 and abs(wy - ly) <= 5:
                        self.lit[i] = False
        if any(abs(self.p[0] - wx) < 10 and abs(self.p[1] - wy) < 10 for wx, wy in self.w):
            self.lives -= 1
            self.p = list(map(float, self.level["start"]))
            self.dash_ticks = 0
            if self.lives == 0:
                self.state = "lost"
                return
        if all(self.lit) and overlaps(self.p[0], self.p[1], self.level["gate"]):
            self.state = "won"

    def observe(self):
        out = {"tick": self.tick, "player": self.p[:], "lit": sum(self.lit), "lives": self.lives,
               "state": self.state, "time": self.time}
        if self.phase == 1:
            out["warden"] = self.w[0][:]
        else:
            out["wardens"] = [w[:] for w in self.w]
            out["lanterns"] = self.lit[:]
            out["dash_ready"] = self.cooldown == 0
        return out


def run(script, level, phase):
    game = Game(level, phase)
    last = max(script["observe"])
    out = []
    if 0 in script["observe"]:
        out.append(game.observe())
    for tick in range(1, last + 1):
        keys = set()
        for entry in script["inputs"]:
            if entry["from"] <= tick <= entry["to"]:
                keys |= set(entry["keys"])
        game.step(keys)
        if tick in script["observe"]:
            out.append(game.observe())
    return {"observations": out}


def legs(parts, observe_every=None, extra=()):
    """Build a script from (keys, ticks) legs."""
    inputs, tick = [], 0
    for keys, count in parts:
        if keys:
            inputs.append({"from": tick + 1, "to": tick + count, "keys": keys.split()})
        tick += count
    observe = sorted(set(([0] if observe_every else []) + list(range(observe_every or tick, tick + 1, observe_every or tick)) + [tick] + list(extra)))
    return {"inputs": inputs, "observe": observe}


if __name__ == "__main__":
    import sys
    script = json.load(open(sys.argv[1]))
    level = json.load(open(sys.argv[3])) if len(sys.argv) > 3 else LEVEL1
    print(json.dumps(run(script, level, int(sys.argv[2]))))
