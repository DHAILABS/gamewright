"""Validate the full 60 Hz journey and separate first visits, page changes and steady frames."""
import argparse
import json
import math
from pathlib import Path


def stats(samples):
    ordered = sorted(samples)

    def percentile(p):
        return round(ordered[((len(ordered) - 1) * p + 50) // 100], 3)

    return dict(n=len(samples), median_ms=percentile(50), p95_ms=percentile(95),
                p99_ms=percentile(99), max_ms=percentile(100),
                over_60hz=sum(ms > 1000 / 60 for ms in samples))


def summarize(lines):
    report = json.loads(next(lines, "{}"))
    if report.get("sample") != "The Long Road" or report.get("exercise"):
        raise ValueError("use a scripted Long Road trace")
    frames, changes, visits = [], [], {}
    peak, rss, worst = 0, 0, {}
    previous = -1
    for index, line in enumerate(lines):
        row = json.loads(line)
        d, ms = row["detail"], row["ms"]
        if (row["frame"] != index or d["tick"] != index or not math.isfinite(ms) or ms < 0):
            raise ValueError(f"missing or invalid frame {index}, run from zero at 60 Hz")
        page = d["page"]
        if (page < 0 or page not in (previous, previous + 1) or d["publications"] != page + 1
                or abs(math.floor(d["metres"] / 40) - page) > 1):
            raise ValueError(f"discontinuous publication at {index}")
        if (not (0 < d["bytes"] <= d["peak_bytes"] <= 2 * 1024 ** 2 <= d["payload_bound"])
                or d["peak_bytes"] < peak):
            raise ValueError(f"residency violation at {index}")
        peak = max(peak, d["peak_bytes"])
        rss = max(rss, row.get("peak_rss_kib") or 0)
        visits.setdefault(d["district"], dict(frame=index, ms=round(ms, 3)))
        if not index:
            report["first_frame_ms"] = round(ms, 3)
        else:
            frames.append(ms)
            if ms > worst.get("ms", -1):
                worst = dict(frame=index, ms=ms, district=d["district"], page=page,
                             changed=page != previous, submit_ms=row["submit_ms"], gpu=row["gpu"])
            if page != previous:
                changes.append(ms)
        previous = page
    if (len(frames) != 37439 or len(visits) != 10 or previous != 46
            or not d["complete"] or d["stage"] != 14 or d["lights"] != 37):
        raise ValueError("expected 37440 frames with 10 districts, 47 publications, 14 stops and 37 lights")
    return dict(**report, warm=stats(frames), page_changes=stats(changes), first_visits=visits,
                worst=worst, peak_resident_bytes=peak, peak_rss_kib=rss or None)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("trace", type=Path)
    with cli.parse_args().trace.open() as lines:
        print(json.dumps(summarize(lines), indent=2))
