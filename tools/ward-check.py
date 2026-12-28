"""Verify a Last Ward reel and compare full battle traces from any quality tier."""
import argparse
import json
from pathlib import Path
import subprocess


def verify_film(path, small):
    info = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_streams", "-of", "json", path,
    ]))
    streams = info["streams"]
    video, = (s for s in streams if s["codec_type"] == "video")
    audio, = (s for s in streams if s["codec_type"] == "audio")
    expected = (512, 320, "20/1", 560) if small else (1600, 1000, "30/1", 840)
    if (video["width"], video["height"], video["r_frame_rate"], int(video["nb_frames"])) != expected:
        raise ValueError(f"unexpected resolution or frame count in {path}")
    if (video["codec_name"], video["pix_fmt"], audio["codec_name"],
            audio["sample_rate"], audio["channels"]) != ("h264", "yuv420p", "aac", "48000", 2):
        raise ValueError(f"unexpected streams in {path}")
    if any(abs(float(s["start_time"])) > 0.001 or abs(float(s["duration"]) - 28) > 0.001
           for s in [audio, video]):
        raise ValueError(f"duration mismatch in {path}")
    if small and path.stat().st_size >= 1_000_000:
        raise ValueError("compact reel exceeds transfer budget")
    subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", path, "-f", "null", "-"], check=True)
    print(f"{path} passed decode and timing checks ({path.stat().st_size} bytes)")


def battle(path):
    header, *frames = map(json.loads, path.read_text().splitlines())
    keys = ("tick", "launched", "hits", "blocked", "breaks", "heals", "fallen")
    sequence = [tuple(f["detail"][k] for k in keys) for f in frames]
    if len(frames) != 672 or any(f["frame"] != i or sequence[i][0] != 5*i
                                 for i, f in enumerate(frames)):
        raise ValueError(f"expected 672 frames at 24 fps in {path}")
    if sequence[-1][1:] != (94, 94, 23, 4, 7, 16):
        raise ValueError(f"battle did not resolve in {path}")
    if any(f["detail"]["cue_drops"] or f["detail"]["refused"] for f in frames):
        raise ValueError(f"lost primary cue in {path}")
    if any(f["detail"]["peak"] < f["detail"]["particles"] for f in frames):
        raise ValueError(f"invalid peak count in {path}")
    final = frames[-1]["detail"]
    costs = sorted(f["ms"] for f in frames[1:])
    timings = [round(costs[((len(costs)-1)*p+50)//100], 2) for p in [50, 95, 99]]
    print(path.name, header["adapter"], "median, p95, p99 ms", timings, final)
    return sequence


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("movie", type=Path)
    parser.add_argument("--small", action="store_true")
    parser.add_argument("--trace", nargs="+", type=Path, default=[])
    args = parser.parse_args()
    verify_film(args.movie, args.small)
    runs = [battle(path) for path in args.trace]
    if any(run != runs[0] for run in runs):
        raise ValueError("simulation differs between quality levels")
