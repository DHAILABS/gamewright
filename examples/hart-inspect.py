"""Check the interior of each visit in a completed --characters recording.

Run with the artifact directory from cast-build. Uses only ffmpeg, ffprobe
and Python's standard library. Never writes to the qualification report.
"""
from argparse import ArgumentParser
from hashlib import sha256
import json
from pathlib import Path
import subprocess


def require(condition, message):
    if not condition:
        raise ValueError(message)


def inspect(folder):
    movie = folder / "player/hart.mp4"
    camera = json.loads((folder / "player/camera.trace").read_bytes())
    require(len(camera) == 18000, "missing recorded poses")
    info = subprocess.check_output([
        "ffprobe", "-v", "error", "-show_streams", "-of", "json", movie
    ])
    streams = json.loads(info)["streams"]
    for kind in ("video", "audio"):
        require(any(s["codec_type"] == kind and abs(float(s["duration"]) - 600) < 0.04
                    for s in streams), f"missing or short {kind}")
    # Sample luma *from the delivered film*, not a fresh render. Use the
    # uncompressed camera log separately to verify location and ownership.
    visits = []
    last, same, longest = None, 0, 0
    base = ["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "2",
            "-i", movie, "-filter_threads", "1"]
    with subprocess.Popen([*base, "-vf", "scale=80:45:flags=area,format=gray",
                           "-fps_mode", "passthrough", "-f", "rawvideo", "-"],
                          stdout=subprocess.PIPE) as ff:
        try:
            for n, (tick, eye, target, _, deliveries, _) in enumerate(camera):
                pixels = ff.stdout.read(80 * 45)
                require(len(pixels) == 3600 and max(pixels) > 8, f"dark or missing frame {n}")
                same = same + 1 if pixels == last else 0
                longest = max(longest, same)
                last = pixels
                visit, i = divmod(n, 900)
                require(tick == (n + 1) * 2, f"clock jump at {n}")
                require(deliveries == visit + int(i >= 360), f"transfer timing at {n}")
                if i == 0:
                    require(eye[2] > 6.4, f"missing entry at {n}")
                    outside = sum(pixels)
                    samples = {}
                if i in (150, 320, 360, 462, 772):
                    require(eye[2] < 4.0 and sum(pixels) > outside * 1.3,
                            f"missing interior at {n}")
                    samples[n] = sha256(pixels).hexdigest()
                if i == 320:
                    require((target[0] - eye[0]) * (-1) ** visit > 0.25,
                            f"wrong turn at {n}")
                if i == 899:
                    require(eye[2] > 6.4, f"missing exit at {n}")
                    require(len(set(samples.values())) == 5, f"frozen visit {visit}")
                    visits.append(samples)
            require(not ff.stdout.read(1), "extra frames")
        finally:
            ff.stdout.close()
        require(ff.wait() == 0, "decode failed")
    require(longest < 30, "image frozen for a second")
    # One view of the exchange in every visit for manual comparison.
    subprocess.run([*base, "-vf", "select=eq(mod(n\\,900)\\,360),scale=224:126,"
                    "tile=4x5:padding=2", "-frames:v", "1", "-q:v", "2", "-y",
                    folder / "interiors.jpg"], check=True)
    report = dict(frames=len(camera), longest_repeat=longest, visits=visits)
    (folder / "interiors.json").write_text(json.dumps(report, indent=2) + "\n")
    print(len(camera), "frames,", len(visits), "visits, longest repeat", longest)


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    inspect(parser.parse_args().folder)
