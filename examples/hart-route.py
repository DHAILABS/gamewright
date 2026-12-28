"""An independent 24-second input tape for The Copper Hart.

Run from the repository root with prepared assets and a built tavern example.
The keyboard schedule is deliberately independent of the ten-minute audit.
"""
from pathlib import Path
import hashlib
import json
import subprocess


def controls(t):
    # Match the native keyboard rates. Move sideways to watch the exchange,
    # then break off a second attempt and interrupt the next line.
    return dict(
        forward=int(52 <= t < 235) - int(1080 <= t < 1263),
        right=int(260 <= t < 280) - int(1040 <= t < 1060),
        turn=(1.85 / 60)
        * (
            int(287 <= t < 306 or 672 <= t < 709 or 883 <= t < 904)
            - int(596 <= t < 652 or 757 <= t < 778)
        ),
        pitch=1.26 / 60 * (int(552 <= t < 559) - int(312 <= t < 319)),
        door=t in (7, 1290),
        chair=t in (97, 801),
        talk=t in (148, 888),
        choice=True if t == 348 else None,
        serve=t in (378, 710),
        skip=t in (358, 739, 959),
        drop=t == 808,
        direct=t in (879, 976),
    )


if __name__ == "__main__":
    folder = Path("captures/tavern/side")
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / "keyboard.json"
    path.write_text(json.dumps([controls(t) for t in range(1440)]))
    subprocess.run(
        ["bash", "games/tavern/film.sh", folder, "768", "432", "720", "--replay", path],
        check=True,
    )
    trace = (folder / "camera.trace").read_bytes()
    frames = json.loads(trace)
    if len(frames) != 720 or frames[-1][4] != 1:
        raise RuntimeError("expected one delivery and one cancellation")
    print(folder / "hart.mp4", hashlib.sha256(trace).hexdigest())
