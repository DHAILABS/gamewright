"""Validate and summarize a 30 Hz twenty-minute Living Kingdom benchmark."""
import argparse
import json
from pathlib import Path


def distribution(times):
    times = sorted(times)
    if not times:
        raise ValueError("empty sample")
    return {"frames": len(times), **{f"p{p}_ms": round(times[(len(times) - 1) * p // 100], 3)
                                    for p in [50, 95, 99, 100]},
            "over_60hz": sum(x > 1000 / 60 for x in times),
            "over_30hz": sum(x > 1000 / 30 for x in times)}


def analyse(path):
    frames, closures, publications = [], [], []
    modes = dict.fromkeys(["indoors", "mounted", "swimming", "climbing"], 0)
    peaks = dict.fromkeys(["cpu_payload", "gpu_payload", "triangles", "instances"], 0)
    rss = previous = 0
    stages = set()
    with path.open() as f:
        header = json.loads(next(f))
        if header["sample"] != "The Living Kingdom":
            raise ValueError("wrong sample")
        for i, line in enumerate(f):
            frame = json.loads(line)
            d, ms = frame["detail"], frame["ms"]
            if (i != frame["frame"] or i != d["tick"] or d["residents"] != 32
                    or not 0 < ms < float("inf") or d["terrain_changes"] - previous not in (0, 1)):
                raise ValueError(f"unexpected frame {i}")
            if i == 0:
                cold = ms
            else:
                frames.append(ms)
                if i % 450 == 0:
                    closures.append(ms)
                if d["terrain_changes"] != previous:
                    publications.append(ms)
            previous = d["terrain_changes"]
            stages.add(d["stage"])
            rss = max(rss, frame["peak_rss_kib"])
            for key in modes:
                modes[key] += int(d[key])
            for key in peaks:
                peaks[key] = max(peaks[key], d[key])
    if (len(frames) != 36000 or stages != set(range(35)) or not all(modes.values())
            or not d["complete"] or d["bells"] != 4 or d["visits"] != 4 or d["metres"] < 3600
            or peaks["cpu_payload"] > 6 * 2**20 or peaks["gpu_payload"] > 5 * 2**20):
        raise ValueError("incomplete day or exceeded terrain budget")
    return dict(adapter=header["adapter"], backend=header["backend"], cold_ms=round(cold, 3),
                warm=distribution(frames), switches=distribution(closures),
                terrain_changes=previous, streamed=distribution(publications), peak_rss_kib=rss,
                peak=peaks, mode_frames=modes, metres=round(d["metres"], 2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("traces", nargs="+", type=Path)
    print(json.dumps({path.name: analyse(path) for path in parser.parse_args().traces}, indent=2))
