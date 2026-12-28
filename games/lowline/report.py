"""Summarize a replay. Intervals exclude readback, CPU and display presentation."""

import json
from pathlib import Path
from math import ceil
import sys


def analyze(folder):
    log = json.loads((folder / "timings.json").read_text())
    rows = log["gpu_ms"]
    assert rows and log["frames"] == len(rows)
    assert all(len(row) == len(log["passes"]) and min(row) >= 0.0 for row in rows)
    assert all(
        abs(a - b) < 0.05 for a, b in zip(log["events"], [7, 18, 29], strict=True)
    )
    totals = sorted(map(sum, rows))

    def percentile(sample, p):
        return round(sample[ceil(p * 0.01 * len(sample)) - 1], 2)

    return {
        "quality": log["quality"],
        "output": log["resolution"],
        "frames": len(rows),
        "setup_seconds": round(log["setup_seconds"], 3),
        "pass_sum_ms": {p: percentile(totals, p) for p in (50, 95, 99, 100)},
        "over_16_67_ms": sum(t > 1000 / 60 for t in totals),
        "pass_p95_ms": {
            k: percentile(sorted(col), 95) for k, col in zip(log["passes"], zip(*rows))
        },
    }


if __name__ == "__main__":
    print(json.dumps([analyze(Path(folder)) for folder in sys.argv[1:]], indent=2))
