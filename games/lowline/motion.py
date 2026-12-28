"""Bake Meshwright skeleton-space animation keys and rest pivots for the native/WebGPU sampler."""

import sys
import meshwright as mw
from foundry import Model, Path, np, json

out = Path(sys.argv[1])
g = Model(out / "courier.glb").g
names = [g["nodes"][i]["name"] for i in g["skins"][0]["joints"]]
p = mw.person(
    "female",
    height=1.78,
    age=32,
    detail="high",
    anatomy=False,
    expressions=None,
    name="nara",
)
rest = mw._core._pose_world(p.rig, mw.pose())
# The Rust contact solver addresses the packed joints directly.
assert len(names) == 56 and names[1] == "Hips"
for side, index in (("Left", 26), ("Right", 49)):
    assert names[index : index + 4] == [
        side + name for name in ("UpperLeg", "LowerLeg", "Foot", "Toes")
    ]
    assert abs(rest[side + "Foot"][0][1] - 0.079) < 0.001


def sample(clip, t):
    keys = sorted(clip.keys.items())
    for (a, v), (b, w) in zip(keys, keys[1:]):
        if t <= b + 1e-6:
            break

    def data(pose):
        d = mw._core._pose_world(p.rig, pose)
        return np.array([(*d[n][0], *d[n][1]) for n in names])

    va, vb = data(v), data(w)
    vb[(va[:, 3:] * vb[:, 3:]).sum(axis=1) < 0, 3:] *= -1
    key = va + (vb - va) * ((t - a) / (b - a))
    key[:, 3:] /= np.linalg.norm(key[:, 3:], axis=1)[:, None]
    return key


def rotate(key, group, pivot, axis, angle):
    """Turn a complete chain, including all finger and facial pivots."""
    xyz = np.eye(3)[axis] * np.sin(angle * 0.5)
    w = np.cos(angle * 0.5)
    offsets = key[group, :3] - key[pivot, :3]
    key[group, :3] += 2 * np.cross(xyz, np.cross(xyz, offsets) + w * offsets)
    q = key[group, 3:6].copy()
    key[group, 3:6] = w * q + xyz * key[group, 6:7] + np.cross(xyz, q)
    key[group, 6] = w * key[group, 6] - q @ xyz


def travel(key, phase):
    # A loaded pack damps the vertical impact. Transfer the torso onto the
    # weight-bearing side, lowering it just after each heel strike.
    turn = 2 * np.pi * phase
    key[1:, 1] += 0.900 - 0.018 * np.cos(2 * turn - 0.49) - key[1, 1]
    key[1:, 0] += 0.012 * np.sin(turn - 0.19)
    body = [*range(3, 26), *range(30, 49), 53, 54, 55]
    swivel = 0.071 * np.cos(turn - 0.20)
    rotate(key, body, 3, 1, swivel)
    rotate(key, body, 3, 0, 0.038)
    rotate(key, [6, 53, 54, 55], 6, 1, -0.85 * swivel)
    rotate(key, [6, 53, 54, 55], 6, 0, -0.021 + 0.014 * np.sin(2 * turn - 0.6))
    # Open the elbows away from the shell. Let the wrists lag the shoulder
    # swing and curl the fingers loosely, with a little asymmetry.
    for side, start in [(1, 8), (-1, 31)]:
        arm = slice(start, start + 18)
        rotate(key, arm, start, 2, side * 0.083)
        rotate(key, arm, start, 0, 0.047 + side * 0.068 * np.cos(turn - 0.32))
        rotate(
            key,
            slice(start + 1, start + 18),
            start + 1,
            0,
            -0.028 + 0.049 * side * np.sin(turn - 0.49),
        )


def relax(key):
    for side, wrist in [(1, 10), (-1, 33)]:
        for finger in range(4):
            start = wrist + 4 + 3 * finger
            for i, amount in enumerate((0.23, 0.43, 0.20)):
                rotate(
                    key,
                    slice(start + i, start + 3),
                    start + i,
                    2,
                    -side * (amount + 0.027 * finger),
                )


walk, idle = p.clip("walk"), p.clip("idle")
print("walk", walk.speed_mps, walk.seconds, "idle", idle.seconds)
values = [len(names), walk.speed_mps * walk.seconds, idle.seconds]
for name in names:
    values.extend(rest[name][0])
for clip in [walk, idle]:
    for i in range(32):
        key = sample(clip, clip.seconds * i / 32)
        if clip is walk:
            travel(key, i / 32)
        relax(key)
        values.extend(key.ravel())
np.array(values, "<f").tofile(out / "motion.bin")
(out / "landmarks.json").write_text(
    json.dumps({k: tuple(v["point"]) for k, v in p.face_landmarks.items()})
)
