"""Check one complete 60 Hz route or a four-route endurance log."""
import argparse
import json
import math
from pathlib import Path

from kingdom_metrics import distribution


def summarise(times):
    return dict(distribution(times), over_50ms=sum(x > 50 for x in times),
                mean_ms=round(sum(times) / len(times), 3))


def journey(path):
    modes = {key: [] for key in ("indoors", "mounted", "swimming", "climbing", "vault")}
    peaks = dict.fromkeys(["cpu_payload", "gpu_payload", "triangles", "instances"], 0)
    times, publications, stages = [], [], set()
    streamed = rss = tick = last_stage = 0
    worst = (0, 0)
    with path.open() as file:
        header = json.loads(next(file))
        if header["sample"] != "The Shattered Kingdom" or header["exercise"]:
            raise ValueError("unexpected game or input")
        for i, line in enumerate(file):
            row = json.loads(line)
            d, ms = row["detail"], row["ms"]
            if (row["frame"] != i or abs(d["tick"] * 2 - i) > 1 or d["tick"] < tick
                    or d["stage"] - last_stage not in (0, 1) or d["residents"] != 32
                    or d["terrain_changes"] - streamed not in (0, 1) or not 0 < ms < math.inf):
                raise ValueError(f"invalid trace frame {i}")
            if not i:
                cold = ms
            else:
                times.append(ms)
                worst = max(worst, (ms, i))
                if d["terrain_changes"] != streamed:
                    publications.append(ms)
                for key, costs in modes.items():
                    if d[key]:
                        costs.append(ms)
            tick, last_stage = d["tick"], d["stage"]
            streamed = d["terrain_changes"]
            rss = max(rss, row["peak_rss_kib"] or 0)
            stages.add(last_stage)
            for key in peaks:
                peaks[key] = max(peaks[key], d[key])
    if (len(times) != 108000 or stages != set(range(54)) or tick != 54000 or not d["complete"]
            or d["bells"] != 4 or d["rescued"] != 2 or d["wards"] != 2 or d["visits"] != 4
            or d["metres"] < 5700 or d["damage"]["wet"] != 1 or d["damage"]["age"].count(50) != 7
            or peaks["cpu_payload"] > 6 * 2**20 or peaks["gpu_payload"] > 5 * 2**20):
        raise ValueError("incomplete route or terrain allocation above budget")
    return dict(adapter=header["adapter"], backend=header["backend"], driver=header["driver"],
                cold_ms=round(cold, 3), warm=summarise(times), worst_frame=worst[1],
                streamed=summarise(publications), peak=peaks, peak_rss_kib=rss,
                terrain_changes=streamed, metres=round(d["metres"], 2),
                modes={k: summarise(v) for k, v in modes.items()})


def endurance(path, paced):
    rows = [json.loads(line) for line in path.read_text().splitlines()]
    if len(rows) != 121:
        raise ValueError("expected 120 minute samples and a final report")
    result = rows.pop()
    if (not result["passed"] or result["real_time"] != paced or result["frames"] != 36000
            or result["ticks"] != 216000 or result["restores"] != 24
            or not math.isfinite(result["elapsed"]) or result["elapsed"] <= 0
            or (paced and result["elapsed"] < 7200)):
        raise ValueError("incomplete endurance run")
    previous = 0
    for i, row in enumerate(rows):
        if (row["route"] != i // 30 + 1 or row["frame"] != (i + 1) * 300
                or row["tick"] != (i % 30 + 1) * 1800 or row["stage"] != rows[i % 30]["stage"]
                or (i % 30 == 29 and row["stage"] != 53)
                or not previous < row["elapsed"] <= result["elapsed"]
                or (paced and row["elapsed"] < (i + 1) * 60)):
            raise ValueError(f"bad sample at minute {i + 1}")
        previous = row["elapsed"]
    rss = [row["rss_kib"] for row in rows if row["rss_kib"] is not None]
    if rss and (max(rss) != result["max_rss_kib"] or max(rss) >= 1024 * 1024):
        raise ValueError("inconsistent peak memory")
    return dict(result, minute_samples=len(rows), route_end_kib=[x["rss_kib"] for x in rows[29::30]],
                terrain_changes=[x["terrain_changes"] for x in rows[29::30]])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--route", type=Path)
    parser.add_argument("--soak", type=Path)
    parser.add_argument("--accelerated", type=Path)
    parser.add_argument("--gate", action="store_true", help="require p95 under 16.67 ms and no warm frame over 50 ms")
    args = parser.parse_args()
    summary = {}
    if args.route:
        summary["route"] = journey(args.route)
    if args.soak:
        summary["soak"] = endurance(args.soak, True)
    if args.accelerated:
        summary["accelerated"] = endurance(args.accelerated, False)
    if not summary or args.gate and not args.route:
        parser.error("select a log and include --route for --gate")
    print(json.dumps(summary, indent=2))
    if args.gate:
        warm = summary["route"]["warm"]
        if warm["p95_ms"] > 1000 / 60 or warm["over_50ms"]:
            raise SystemExit("frame budget exceeded")
