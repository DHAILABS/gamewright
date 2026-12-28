"""Frame and GPU timing checks shared by the hardware and showcase runs."""
import json
import math
import subprocess


def timings(rows, gpu_timing):
    result = {}
    for group, fields in [(None, ("submit_ms", "wait_ms")),
                          ("gpu", ("shadow_ms", "cascades_ms", "local_shadows_ms",
                                   "reflection_ms", "scene_ms", "post_ms", "hud_ms")),
                          ("detail", ("terrain_ms", "forest_ms"))]:
        for field in fields:
            samples = []
            for row in rows:
                source = row if group is None else (row.get(group) or {})
                value = source.get(field)
                if value is None:
                    if group is None or (gpu_timing and field == "scene_ms"):
                        raise ValueError(f"missing {field} at frame {row['frame']}")
                    continue
                if not math.isfinite(value) or value < 0:
                    raise ValueError(f"invalid {field} at frame {row['frame']}")
                samples.append((value, row["frame"]))
            if not samples:
                result[field] = None
                continue
            samples.sort()
            n = len(samples)
            result[field] = dict(samples=n, median=samples[n // 2][0],
                                 p95=samples[((n - 1) * 95 + 50) // 100][0],
                                 maximum=samples[-1][0], worst_frame=samples[-1][1])
    return result


def measure(binary, quality, frames, fps, exercise, directory):
    trace = directory / "frames.jsonl"
    args = [binary, "--trace", trace, "--frames", str(frames), "--fps", str(fps),
            "--quality", quality, "--exercise" if exercise else "--benchmark"]
    data = json.loads(subprocess.check_output(args, timeout=1800))
    meta, *rows = map(json.loads, trace.read_text().splitlines())
    if (meta["adapter"] != data["gpu"] or len(rows) != frames
            or any(key in data and meta.get(key) != data[key]
                   for key in ("backend", "driver", "gpu_timing"))
            or any(r["frame"] != i or not math.isfinite(r["ms"]) or r["ms"] <= 0
                   for i, r in enumerate(rows))):
        raise ValueError(f"invalid frame trace from {binary}")
    start, end = (rows[k]["peak_rss_kib"] for k in (frames // 4, -1))
    data["growth_kib"] = end - start if end and start else None
    data["over_60hz"] = sum(r["ms"] > 1000 / 60 for r in rows[1:])
    data["gpu_timing"] = meta["gpu_timing"]
    data["timings"] = timings(rows[1:], meta["gpu_timing"])
    data["worst_frame"] = max(rows[1:], key=lambda r: r["ms"])
    data["mode"] = "input" if exercise else "film"
    return data
