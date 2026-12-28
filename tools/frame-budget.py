#!/usr/bin/env python3
"""Check gamewright frame probe JSON or live trace JSONL against a p95 budget."""
import argparse
import json
import math
from pathlib import Path

from frame_trace import frame_reports


def measurements(path, width):
    text = path.read_text()
    try:
        doc = json.loads(text)
    except json.JSONDecodeError:
        doc = None
    if doc and "runs" in doc:
        for r in doc["runs"]:
            if width and width != r["width"]:
                continue
            frame = r["ms"]["frame"]
            yield r, r["variant"], frame["median"], frame["p95"]
    else:
        for r in frame_reports(text.splitlines()):
            if r.get("lost_intervals_before", 0):
                raise ValueError("incomplete trace, writer dropped intervals")
            if width and width != r["width"]:
                continue
            frame = r["frame_ms"]
            yield r, "live/" + r["mode"], frame["p50"], frame["p95"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", type=Path, nargs="+")
    parser.add_argument("--width", type=int)
    parser.add_argument("--budget", type=float, default=20.0, help="milliseconds")
    parser.add_argument("--max-frame", type=float, help="also fail on any individual frame above this many ms")
    parser.add_argument("--max-uploads", type=int, help="require a per-frame mesh kit limit on a live trace")
    parser.add_argument("--max-stream-allocations", type=int, help="cap total dynamic vertex buffer allocations per measured run or live group")
    parser.add_argument("--max-rss-mib",type=float,help="require process peak resident memory within this limit")
    parser.add_argument("--gpu-budget", type=float, help="require a live main GPU p95 in ms")
    parser.add_argument("--hitches", action="store_true", help="print recorded intervals around 20 ms stalls")
    args = parser.parse_args()
    if args.max_rss_mib is not None and (not math.isfinite(args.max_rss_mib) or args.max_rss_mib<=0):
        parser.error("memory budget must be finite and positive")
    if args.gpu_budget is not None and (not math.isfinite(args.gpu_budget) or args.gpu_budget <= 0):
        parser.error("GPU budget must be finite and positive")
    if args.max_stream_allocations is not None and args.max_stream_allocations < 0:
        parser.error("allocation limit must be nonnegative")
    if args.max_uploads is not None and args.max_uploads < 0:
        parser.error("upload limit must be nonnegative")
    if any(v is not None and not math.isfinite(v) for v in [args.budget, args.max_frame]):
        parser.error("budgets must be finite")
    if args.budget <= 0 or (args.max_frame is not None and args.max_frame <= 0):
        parser.error("budgets must be positive")
    passed = True
    for path in args.reports:
        print(f"{path}   resolution       variant     median       p95")
        checked = 0
        try:
            rows = list(measurements(path, args.width))
        except (ValueError, KeyError, OSError) as e:
            parser.error(f"{path} {e}")
        for r, mode, median, p95 in rows:
            result = "control"
            counters = r.get("totals", r)
            allocations = counters.get("stream_allocations")
            if mode in ("full", "repeat", "orbit") or mode.startswith("live/"):
                checked += 1
                ok = p95 <= args.budget
                if args.max_rss_mib is not None:
                    rss=r.get("peak_rss_kib")
                    if type(rss) is not int or rss<=0:
                        parser.error(f"{path} missing peak RSS")
                    print(f"  Peak memory {rss / 1024:.1f} MiB")
                    ok &= rss <= args.max_rss_mib * 1024
                worst = r.get("slowest", {})
                peak = worst.get("ms", r.get("frame_ms", {}).get("max"))
                if args.max_frame is not None:
                    if peak is None:
                        parser.error(f"no maximum frame measurement in {path}")
                    ok &= peak <= args.max_frame
                if args.max_uploads is not None:
                    peak_uploads = r.get("peaks", {}).get("kits_uploaded")
                    if peak_uploads is None:
                        parser.error(f"no mesh upload counters in {path}")
                    ok &= peak_uploads <= args.max_uploads
                if args.max_stream_allocations is not None:
                    if allocations is None:
                        parser.error(f"no dynamic buffer counters in {path}")
                    ok &= allocations <= args.max_stream_allocations
                if args.gpu_budget is not None:
                    gpu = r.get("gpu_main_ms")
                    if not gpu or not gpu["samples"]:
                        parser.error(f"no live GPU main pass measurement in {path}")
                    ok &= gpu["p95"] <= args.gpu_budget
                passed &= ok
                result = "pass" if ok else "over"
            size = f'{r["width"]}x{r["height"]}'
            if mode == "orbit" and "slowest" in r:
                worst = r["slowest"]
                print(f'  Slowest view at +{360*worst["index"]/r["samples"]:.1f}° took {worst["ms"]:.2f} ms')
            if mode.startswith("live/") and "slowest" in r and worst["frame_ms"] > args.budget:
                phases = list(worst["stages_ms"])
                phases.extend((k, worst[k+"_ms"]) for k in ("between", "acquire", "draw", "present"))
                phases.append(("other update", max(0., worst["update_ms"] - sum(v for _, v in worst["stages_ms"]))))
                name, duration = max(phases, key=lambda pair: pair[1])
                print(f'  Slowest frame {worst["index"]+1} took {worst["frame_ms"]:.2f} ms, {name} took {duration:.2f} ms')
            if first := r.get("first_draw"):
                gpu = first["detail"]["gpu_main_ms"]
                main = f"{gpu:.2f} ms" if gpu is not None else "unavailable"
                print(f'  Initial {first["mode"]} draw through present {first["total_ms"]:.2f} ms, main GPU {main}')
            if allocations is not None:
                print(f'  Dynamic vertices {allocations} buffer allocations, {counters["stream_bytes_written"]:,} bytes written')
            if "kits_uploaded" in r.get("peaks", {}):
                print(f'  Model kits uploaded {r["totals"]["kits_uploaded"]}, peak per frame {r["peaks"]["kits_uploaded"]}, deferred attempts {r["totals"]["kit_deferrals"]}')
            gpu = r.get("gpu_main_ms")
            if gpu:
                print(f'  Main GPU p95 {gpu["p95"]:.2f} ms, max {gpu["max"]:.2f} ms in {gpu["samples"]} draws')
            for names in (("reflection", "shadow", "cascades", "local_shadows"),
                          ("scene", "post", "hud", "scale")):
                parts = []
                for name in names:
                    dist = r.get(f"gpu_{name}_ms")
                    if dist:
                        parts.append(f"{name} {dist['p95']:.2f} ms ({dist['samples']})")
                if parts:
                    print("  GPU pass p95    " + "    ".join(parts))
            if args.hitches and r.get("hitch_context"):
                print("     No   Frame    Update   Acquire    Draw   Present   GPU main   Kits    Building B   Rebuilt")
                for row in r["hitch_context"]:
                    ms = row["detail"]["gpu_main_ms"]
                    cells = "".join(f'{row[col+"_ms"]:9.2f}' for col in ("frame","update","acquire","draw","present"))
                    stamp = f"{ms:9.2f}" if ms is not None else "        -"
                    detail = row["detail"]["counters"]
                    kits = detail.get("kits_uploaded", "-")
                    uploaded = detail.get("building_bytes", "-")
                    rebuilt = detail.get("placements_updated", "-")
                    print(f'  {row["index"]+1:5d}{cells}{stamp}    {kits}  {uploaded:>12}   {rebuilt:>7}')
            camera = r.get("input_to_present_call_ms")
            latency = f"  input to present call p95 {camera['p95']:.2f} ms" if camera else ""
            print(f"{size:>12} {mode:>13} {median:8.2f} ms {p95:8.2f} ms  {result}{latency}")
        if not checked:
            parser.error(f"no matching frames in {path}")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
