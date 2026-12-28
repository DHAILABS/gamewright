#!/usr/bin/env python3
"""Profile the three local samples and compare repeated captures on the same GPU."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

from showcase_metrics import measure

ROOT = Path(__file__).resolve().parents[1]
SAMPLES = ("observatory", "city", "wilderness")


def repeat(binary, directory):
    def capture():
        subprocess.run([binary, "--record", directory, "--quality", "low", "--frames", "3"],
                       check=True, stdout=subprocess.PIPE, timeout=180)
        return [hashlib.sha256((directory / f"{i:05}.png").read_bytes()).hexdigest()
                for i in range(3)]
    first = capture()
    if first != capture() or len(set(first)) == 1:
        raise ValueError(f"repeat capture mismatch or frozen camera in {binary}")
    return first


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bin-dir", type=Path, default=ROOT / "tools/world-viewer/target/debug")
    p.add_argument("--output", type=Path, default=ROOT / "captures/runtime/showcases.json")
    p.add_argument("--soak", type=int, default=1200, help="input frames per game")
    p.add_argument("--baseline", type=Path)
    p.add_argument("--tolerance", type=float, default=0.30)
    p.add_argument("--max-growth-kib", type=int, default=65536)
    a = p.parse_args()
    if a.soak < 48 or not 0 <= a.tolerance < 10:
        p.error("choose at least 48 frames and a tolerance between 0 and 10")
    baseline = json.loads(a.baseline.read_text()) if a.baseline else None
    report, failures = {}, []
    for name in SAMPLES:
        binary = a.bin_dir / (name + (".exe" if os.name == "nt" else ""))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            item = report[name] = {"sha256": repeat(binary, path)}
            if baseline and baseline[name]["sha256"] != item["sha256"]:
                failures.append(f"{name} image changed")
            for key, quality, count, fps in [("low", "low", 48, 4), ("high", "high", 48, 4),
                                             ("soak", "low", a.soak, 24)]:
                result = item[key] = measure(binary, quality, count, fps, key == "soak", path)
                print(name, key, json.dumps(result), flush=True)
                if key == "soak" and (result["growth_kib"] or 0) > a.max_growth_kib:
                    failures.append(f"{name} peak memory growth")
                if baseline:
                    old = baseline[name][key]
                    if any(old[k] != result[k] for k in ["gpu", "quality", "fps", "frames", "mode"]):
                        raise ValueError(f"incompatible baseline for {name} {key}")
                    if any(k in old and old[k] != result.get(k) for k in ("backend", "driver")):
                        raise ValueError(f"incompatible graphics backend or driver for {name} {key}")
                    if old.get("gpu_timing") != result["gpu_timing"]:
                        raise ValueError(f"incompatible timestamp mode for {name} {key}")
                    for metric in ("median_ms", "p95_ms", "peak_rss_kib"):
                        if old[metric] and (not result[metric] or result[metric] > old[metric] * (1 + a.tolerance)):
                            failures.append(f"{name} {key} {metric}")
    a.output.parent.mkdir(exist_ok=True, parents=True)
    a.output.write_text(json.dumps(report, indent=2) + "\n")
    if failures:
        raise SystemExit(", ".join(failures))


if __name__ == "__main__":
    main()
