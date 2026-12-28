"""Exercise a trusted, locally extracted Kingdom game. Requires Python 3.11+."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile


def adapter(report):
    name = report.get("adapter") or report.get("gpu")
    kind = report.get("device_type")
    if not name or not report.get("backend"):
        raise ValueError("missing adapter identity")
    virtual = ("llvmpipe", "lavapipe", "swiftshader", "virtual", "vmware", "virgl",
               "basic render", "basic display", "warp", "software", "parallels")
    if kind in ("Cpu", "VirtualGpu") or any(token in name.lower() for token in virtual):
        return "software-or-virtual"
    if kind in ("DiscreteGpu", "IntegratedGpu"):
        return "hardware-reported"
    return "unclassified"


def validate(results, backend, physical):
    expected = None
    for report in results:
        name = report.get("adapter") or report.get("gpu")
        device = adapter(report)
        key = (report["backend"].lower(), name, device)
        if key[0] != backend or expected and expected != key:
            raise ValueError("backend or adapter changed between passes")
        if report["sample"] != "The Shattered Kingdom":
            raise ValueError("wrong game")
        if "presented" in report:
            if report["presented"] < 3:
                raise ValueError("incomplete window run")
        else:
            costs = [report[k] for k in ("median_ms", "p95_ms", "p99_ms", "max_ms")]
            if costs != sorted(costs) or not all(math.isfinite(x) and x > 0 for x in costs):
                raise ValueError("invalid timing samples")
        expected = key
    if not expected or physical and (expected[2] != "hardware-reported"
                                     or not any("presented" in r for r in results)):
        raise ValueError("physical validation requires a hardware adapter and a presented window")
    return expected[2]


def run(game, output, backend, window=False, physical=False, quick=False):
    if physical and quick:
        raise ValueError("use full timing segments on a physical desktop")
    game = game.resolve(strict=True)
    with game.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    output.mkdir(parents=True, exist_ok=False)
    output = output.resolve()
    env = {k: v for k, v in os.environ.items() if not k.startswith("GW_KINGDOM_")}
    env["WGPU_BACKEND"] = backend

    with tempfile.TemporaryDirectory() as work:
        def launch(label, *args, timeout=600, **options):
            print(f"Testing {label} on {backend}", file=sys.stderr, flush=True)
            try:
                raw = subprocess.check_output([game, *args], env={**env, **options},
                                              cwd=work, timeout=timeout)
            except subprocess.TimeoutExpired as exc:
                raise RuntimeError(f"{label} did not finish within {timeout} seconds") from exc
            return json.loads(raw)
        cpu = launch("quest route", "--check")
        if len(cpu["stops"]) != 53 or cpu["state"]["tick"] != 53991:
            raise ValueError("CPU route changed")
        if hashlib.sha256(game.read_bytes()).hexdigest() != digest:
            raise ValueError("executable changed during test")
        reports = []
        for label, start, frames in [("tour", 0, 31), ("market", 0, 1801), ("river", 104000, 601)]:
            trace = output / (label + ".jsonl")
            tour = label == "tour"
            if quick and not tour:
                frames = 61
            args = ["--record", output / "frames"] if tour else ["--benchmark"]
            options = {"GW_KINGDOM_RATE": "60"} if tour else {"GW_KINGDOM_HD": "1"}
            result = launch(label, "--quality", "low", *args, "--start", str(start), "--frames", str(frames),
                            "--fps", "1" if tour else "60", "--trace", trace, **options)
            rows = list(map(json.loads, trace.read_text().splitlines()))
            header = rows.pop(0)
            if (header["adapter"] != result["gpu"] or header["backend"] != result["backend"]
                    or header.get("device_type") != result.get("device_type")
                    or result["frames"] != frames or len(rows) != frames or result["start"] != start
                    or result["fps"] != (1 if tour else 60)):
                raise ValueError("inconsistent trace for " + label)
            for i, row in enumerate(rows, start):
                tick = row["detail"]["tick"]
                if row["frame"] != i or (tick != i * 1800 if tour else abs(tick * 2 - i) > 1):
                    raise ValueError(f"unexpected clock at {label} frame {i}")
            if tour:
                files = sorted((output / "frames").glob("*.png"))
                images = [f.read_bytes() for f in files]
                if (len(files) != frames or len(set(images)) != frames
                        or any(data[:8] != b"\x89PNG\r\n\x1a\n" for data in images)
                        or not rows[-1]["detail"]["complete"]):
                    raise ValueError("incomplete graphical tour")
            reports.append(dict(result, segment=label))
        if window or physical:
            reports.append(launch("window presentation", "--quality", "low", "--smoke-window", timeout=90))
        if hashlib.sha256(game.read_bytes()).hexdigest() != digest:
            raise ValueError("executable changed during test")
    classification = validate(reports, backend, physical)
    result = dict(system=platform.system(), arch=platform.machine(), sha256=digest, reports=reports,
                  adapter_class=classification, physical_attested=physical, quick=quick, ticks=cpu["state"]["tick"])
    (output / "report.json").write_text(json.dumps(result, indent=2) + "\n")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path, help="new directory for images, traces and report")
    parser.add_argument("--backend", choices=("vulkan", "dx12", "metal", "gl"), required=True)
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--quick", action="store_true", help="short compatibility check on virtual desktops")
    parser.add_argument("--physical", action="store_true",
                        help="operator confirms this is a physical desktop. Requires device type and window")
    a = parser.parse_args()
    print(json.dumps(run(a.binary, a.output, a.backend, a.window, a.physical, a.quick)))
