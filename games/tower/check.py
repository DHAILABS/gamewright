"""Validate the actual animation samples and camera checkpoints of The Second Moon."""

import json
import sys
from pathlib import Path

import numpy as np

root = Path(sys.argv[1] if len(sys.argv) > 1 else "captures/tower")
pos = np.load(root / "pivots.npy")
rows = np.fromfile(root / "motion.bin", dtype="<f4").reshape(841, 96 * 16 + 8)
joints = rows[:, :1536].reshape(-1, 96, 4, 4).transpose(0, 1, 3, 2)
assert np.isfinite(rows).all()


def world(bone, point):
    return (joints[:, bone] @ np.append(point, 1))[:, :3]


def distance(p, q):
    return np.linalg.norm(p - q, axis=-1)


def pivot(i):
    return world(i, pos[i])


# Retain length through both arm solves, even around the rolling gesture.
for arm in [8, 31]:
    for i in [arm, arm + 1]:
        error = abs(distance(pivot(i), pivot(i + 1)) - distance(pos[i], pos[i + 1]))
        assert error.max() < 1e-5, (i, error.max())
# Check the index finger against the same line consumed by the particle pass.
finger = world(39, pos[39] + [-0.001, -0.016, 0.027])
drift = distance(finger[120:298], rows[120:298, 1536:1539] + [0, 0.007, 0])
assert drift.max() < 1e-5, drift.max()
# Keep two clearly different inputs for the independent-instance test. This
# measures the source track only. Rendering the two poses together is separate.
right_hand = pivot(33)
separation = distance(right_hand[120], right_hand[369])
assert separation > 0.30, separation
spindles = distance(world(85, [0, 0, 0]), world(86, [0, 0, 0]))
assert spindles[466] < 0.08 and spindles[599] > 0.48
assert np.all(np.diff(spindles[473:610]) >= -1e-5)
assert (pivot(4)[:83, 1] - pivot(6)[:83, 1]).min() > 0.24
assert (pivot(4)[:83, 1] - pivot(28)[:83, 1]).min() > 1.96
script = json.loads((root / "production.json").read_text())["script"]
total = sum(t["ticks"] for t in script["takes"].values())
assert total == 28 * script["hz"]
if (root / "mix.pcm").exists():
    mix = np.fromfile(root / "mix.pcm", dtype="<i2").astype(float).reshape(-1, 2)
    assert len(mix) == 48000 * 28
    assert np.abs(mix).max() < 32767 and np.std(mix) > 512
    assert np.std(mix[:, 0] - mix[:, 1]) > 100
print(
    f"{len(rows)} poses, {total} ticks, index effector drift {drift.max() * 1000:.4f} mm, "
    f"open span {spindles.max():.3f} m, right hand pose separation {separation:.3f} m"
)
