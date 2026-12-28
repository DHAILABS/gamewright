"""Publish selected aggregate and frame timings to the loopback gallery."""
import argparse
import json
import math
import os
from pathlib import Path
import re
import tempfile

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "target" / "frame-profiles"
NAME = re.compile(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}")
COUNTERS = ("kit_resident_bytes","kit_excess_bytes","kits_evicted",
            "camera_queries", "camera_candidates", "camera_samples", "camera_blocked",
            "building_bytes", "kit_deferrals", "kits_uploaded", "model_batches",
            "placements_updated", "resident_models", "resident_overlaps", "skinned_poses", "stream_allocations",
            "stream_bytes_written", "steps", "discarded_intervals")
STAGES = {"input", "movement", "journal", "scenery", "interactions", "network",
          "stream and focus", "simulation"}
MODES = {"field", "builder", "map", "orbit", "walk", "build", "arcade"}


def number(value):
    if type(value) not in (int, float) or not 0 <= value <= 1e15 or not math.isfinite(value):
        raise ValueError("invalid measurement")
    return round(value, 6)


def integer(value, low, high):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("invalid count")
    return value


def metrics(row, count):
    detail = row.get("detail") or {}
    counters = detail.get("counters", {})
    stages = row.get("stages_ms") or detail.get("stages_ms") or []
    sample = {k: number(row[k + "_ms"]) for k in ("frame", "update", "acquire", "draw", "present")}
    sample["index"] = integer(row["index"], 0, count - 1)
    sample["between"] = max(0, round(sample["frame"] - sum(sample[k] for k in ("update", "acquire", "draw", "present")), 6))
    sample["gpu"] = None if detail.get("gpu_main_ms") is None else number(detail["gpu_main_ms"])
    sample["passes"] = {k: number(detail["gpu_" + k + "_ms"])
                        for k in ("reflection", "shadow", "cascades", "local_shadows",
                                  "scene", "post", "hud", "scale")
                        if detail.get("gpu_" + k + "_ms") is not None}
    sample["counters"] = {k: number(counters[k]) for k in COUNTERS if k in counters}
    sample["stages"] = [[k, number(v)] for k, v in stages if k in STAGES]
    return sample


def group(row):
    if row.get("lost_intervals_before", 0):
        raise ValueError("incomplete trace, writer dropped intervals")
    dist = row["frame_ms"]
    count = integer(dist["samples"], 1, 120)
    full = row.get("timeline") is not None
    rows = row["timeline"] if full else row.get("hitch_context", [])
    if len(rows) > count:
        raise ValueError("excess intervals")
    samples = {}
    for item in rows:
        sample = metrics(item, count)
        if sample["index"] in samples:
            raise ValueError("duplicate interval")
        samples[sample["index"]] = sample
    if full and len(samples) != count:
        raise ValueError("incomplete timeline")
    worst = metrics(row["slowest"], count)
    index = worst["index"]
    if index in samples:
        if abs(worst["frame"] - samples[index]["frame"]) > 0.00001:
            raise ValueError("inconsistent slowest frame")
        if worst["stages"]:
            samples[index]["stages"] = worst["stages"]
    else:
        samples[index] = worst
    over = integer(row["over_20ms"], 0, count)
    mode = row["mode"]
    return {"mode": mode if mode in MODES else "other",
            "size": [integer(row[k], 1, 65535) for k in ("width", "height")],
            "n": count, "over": over, "worst": index,
            "p50": number(dist["p50"]), "p95": number(dist["p95"]), "max": number(dist["max"]),
            "gpu": number(row["gpu_main_ms"]["p95"]) if row.get("gpu_main_ms") else None,
            "latency": number(row["input_to_present_call_ms"]["p95"]) if row.get("input_to_present_call_ms") else None,
            "intervals": [samples.get(i) for i in range(count)]}


def report(path):
    if path.stat().st_size > 64 * 1024 * 1024:
        raise ValueError("split traces above 64 MiB")
    with path.open() as stream:
        groups = [group(json.loads(line)) for line in stream if line.strip()]
    if not 1 <= len(groups) <= 500:
        raise ValueError("expected 1–500 interval groups")
    worst = max(range(len(groups)), key=lambda i: groups[i]["max"])
    return {"version": 1, "worst": worst, "samples": sum(g["n"] for g in groups),
            "over": sum(g["over"] for g in groups), "peak_group_p95": max(g["p95"] for g in groups),
            "groups": groups}


def publish(path, name, output=OUTPUT):
    if not NAME.fullmatch(name):
        raise ValueError("use a short profile name with letters, digits, dashes or underscores")
    data = report(path)
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile("w", dir=output, delete=False) as tmp:
        try:
            json.dump(data, tmp, allow_nan=False, separators=(",", ":"))
            tmp.close()
            os.replace(tmp.name, output / (name + ".json"))
        finally:
            Path(tmp.name).unlink(missing_ok=True)
    summary = {k: v for k, v in data.items() if k != "groups"}
    g = data["groups"][data["worst"]]
    summary["slowest"] = g["intervals"][g["worst"]]
    summary["url"] = "http://127.0.0.1:7463/frames#" + name
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("name")
    args = parser.parse_args()
    try:
        print(json.dumps(publish(args.trace, args.name)))
    except (OSError, ValueError, TypeError, AttributeError, KeyError) as error:
        parser.error(str(error))
