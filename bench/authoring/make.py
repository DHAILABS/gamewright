"""Build the hidden scripts and their expected observations from the reference rules."""
import json, os, sys
sys.path.insert(0, os.path.dirname(__file__))
from reference import LEVEL1, legs, run

LEVEL2 = {
    "arena": [320, 180], "start": [30, 150], "lives": 2,
    "walls": [[70, 60, 10, 120], [70, 0, 10, 30], [150, 40, 80, 10], [150, 120, 10, 60], [260, 90, 60, 10]],
    "lanterns": [[40, 20], [120, 90], [190, 20], [290, 60], [200, 160]],
    "wardens": [{"a": [100, 90], "b": [140, 90], "speed": 0.5}, {"a": [245, 20], "b": [245, 160], "speed": 2.0},
                {"a": [180, 100], "b": [180, 160], "speed": 1.0}],
    "gate": [296, 150, 20, 20],
}
WIN = [("up", 40), ("right", 27), ("down", 62), ("right", 60), ("down", 18), ("left", 14), ("up", 74), ("right", 14),
       ("right", 50), ("down", 74), ("right", 23), ("right", 7), ("up", 84), ("right", 17), ("", 10)]
HIT = [("down", 22), ("right", 107), ("up", 56), ("right", 46), ("", 210)]
cases = {
    1: {
        "idle": legs([("", 260)], 20),
        "walls": legs([("right", 60), ("right up", 30), ("up", 100), ("left down", 25), ("left right up down", 5)], 5),
        "caught": legs(HIT * 3 + [("left", 20)], 30),
        "win": legs(WIN, 10),
        "mixed": {"inputs": [{"from": 1, "to": 30, "keys": ["right"]}, {"from": 11, "to": 20, "keys": ["left"]},
                             {"from": 15, "to": 40, "keys": ["down"]}, {"from": 500, "to": 600, "keys": ["up"]}],
                  "observe": [0, 1, 10, 11, 20, 21, 33, 40, 41, 97]},
    },
    2: {
        "idle": legs([("", 260)], 20),
        "win-walk": legs(WIN, 10),
        "caught": legs(HIT * 3 + [("left", 20)], 30),
        "dash": legs([("right dash", 3), ("right", 20), ("dash right", 30), ("right", 5), ("dash", 1), ("", 1), ("dash down", 12),
                      ("", 60), ("dash left up", 14), ("", 40)], 1),
        "dash-wall": legs([("right", 45), ("dash right", 12), ("", 50), ("up dash", 30), ("left", 3), ("dash", 2), ("up", 60)], 2),
    },
}
level2 = {
    "idle": legs([("", 330)], 15),
    "douse": legs([("up", 70), ("right", 60), ("down", 28), ("up", 20), ("", 60), ("down", 20), ("", 60), ("", 40), ("up", 70),
                   ("right", 60), ("down", 30), ("", 100), ("left", 10)], 3),
    "roam": legs([("up", 87), ("right", 4), ("down", 17), ("right", 69), ("up", 17), ("right", 34), ("right dash", 12),
                  ("right", 40), ("down", 27), ("", 20), ("left dash", 5), ("left", 60), ("down left", 40), ("down", 80),
                  ("", 30)], 4),
}
os.makedirs("scripts", exist_ok=True)
os.makedirs("expected", exist_ok=True)
json.dump(LEVEL2, open("level2.json", "w"))
json.dump(LEVEL1, open("level1.json", "w"))
summary = {}
for phase, group in cases.items():
    for name, script in group.items():
        key = f"p{phase}-{name}"
        json.dump(script, open(f"scripts/{key}.json", "w"))
        out = run(script, LEVEL1, phase)
        json.dump(out, open(f"expected/{key}.json", "w"))
        summary[key] = out["observations"][-1]
for name, script in level2.items():
    key = f"p2-level2-{name}"
    json.dump(script, open(f"scripts/{key}.json", "w"))
    out = run(script, LEVEL2, 2)
    json.dump(out, open(f"expected/{key}.json", "w"))
    summary[key] = out["observations"][-1]
    summary[key + "/states"] = sorted({(o["lit"], o["lives"], o["state"]) for o in out["observations"]})
for key, last in summary.items():
    print(key, json.dumps(last)[:230])
