"""Lowline film and interactive location mix. Sources stay in the private cook."""

import sys, subprocess as sp, wave, json
from pathlib import Path
from functools import lru_cache
import numpy as np

out = Path(sys.argv[1])
rate = 48000


def empty(duration):
    return np.zeros((round(rate * duration), 2), np.float32)


@lru_cache(None)
def cue(key):
    cmd = [
        "ffmpeg",
        "-v",
        "error",
        "-i",
        out / "sound" / (key + ".ogg"),
        "-t",
        "82",
        "-ac",
        "2",
        "-ar",
        str(rate),
        "-f",
        "f32le",
        "-",
    ]
    return np.frombuffer(sp.check_output(cmd), "<f4").reshape(-1, 2)


def insert(
    mix,
    name,
    start,
    rms,
    length=999,
    offset=0,
    speed=1.0,
    pan=0.0,
    end_pan=None,
    attack=0.015,
    release=0.064,
):
    src = cue(name)[int(offset * rate) :]
    start = int(start * rate)
    n = min(len(mix) - start, int(length * rate), int((len(src) - 1) / speed))
    if n <= 0:
        return
    if speed != 1:
        idx = np.arange(n, dtype=np.float32)[:, None] * speed
        k = idx.astype(int).ravel()
        sample = src[k] + (src[k + 1] - src[k]) * (idx - k[:, None])
    else:
        sample = src[:n].copy()
    v = np.arange(n) / rate
    envelope = np.minimum(np.minimum(1, v / attack), (v[-1] - v) / release)
    p = np.linspace(pan, end_pan if end_pan is not None else pan, n)
    gain = rms / max(0.001, float(np.sqrt(np.mean(sample**2))))
    mix[start : start + n] += (
        sample
        * np.stack([np.sqrt(1 - p), np.sqrt(1 + p)], 1)
        * envelope[:, None]
        * gain
    )


def render(name, mix):
    x = np.tanh(mix * 1.08) * 0.949
    with wave.open(str(out / (name + ".wav")), "wb") as stream:
        stream.setparams((2, 2, rate, len(x), "NONE", ""))
        stream.writeframes((x * 32767).astype("<i2").tobytes())
    print(name, len(x) / rate, "peak", abs(x).max(), "rms", np.sqrt(np.mean(x * x)))


def bed():
    audio = empty(40.0)
    insert(audio, "neon", 0, 0.097, offset=13.6, attack=1.61, release=1.94)
    insert(audio, "rain", 0, 0.036, offset=29.0, attack=0.26, release=0.95)
    insert(audio, "storm", 0, 0.038, offset=10.0, attack=0.6, release=1.42)
    insert(audio, "city", 0, 0.031, offset=15.0, attack=0.34, release=1.5)
    return audio


def effect(name):
    if name == "taxi":
        fx = empty(6.0)
        insert(
            fx,
            "hum",
            0,
            0.087,
            offset=3.0,
            speed=1.24,
            pan=0.82,
            end_pan=-0.78,
            attack=2.5,
            release=1.7,
        )
        insert(fx, "fly", 2.32, 0.096, speed=0.66, pan=0.76, end_pan=-0.89, attack=0.19)
        insert(fx, "fly", 2.78, 0.065, speed=1.46, pan=0.54, end_pan=-0.82)
        insert(
            fx,
            "hum",
            3.14,
            0.068,
            offset=41.0,
            speed=0.68,
            pan=-0.54,
            attack=0.36,
            release=1.46,
        )
    elif name == "gate":
        fx = empty(3.8)
        insert(fx, "lock", 0, 0.074, speed=0.75)
        insert(fx, "light", 1.94, 0.042, speed=0.83)
        insert(
            fx, "hum", 0.06, 0.052, offset=33.0, speed=1.5, attack=0.66, release=1.98
        )
    elif name.startswith("gas"):
        fx = empty(3.6)
        insert(fx, name, 0, 0.076, pan=0.29 if name == "gas2" else -0.37, release=0.68)
        insert(fx, "power", 0.38, 0.038, speed=0.73)
        insert(fx, "switch", 0.46, 0.053)
        insert(fx, "light", 0.89, 0.042, speed=1.16)
    else:
        fx = empty(0.65)
        insert(fx, name, 0, 0.043, speed=0.91)
        insert(
            fx,
            "rain",
            0,
            0.016,
            length=0.23,
            offset=1.7 * int(name[-1]),
            speed=1.28,
            release=0.17,
        )
    return fx


game = bed()
film = game.copy()
events = {
    "taxi": [14.1],
    "gate": [29.1],
    "gas1": [6.58],
    "gas2": [17.58],
    "gas3": [28.58],
}
steps = json.loads((out / "film/timings.json").read_text())["footsteps"]
events.update({f"foot{i + 1}": steps[i::4] for i in range(4)})
# One composite cue track, embedded in the client with offsets in seconds.
for key, offset in zip(events, [40.0, 46.0, 50.0, 54.0, 58.0, 62.0, 63.0, 64.0, 65.0]):
    fx = effect(key)
    for t in events[key]:
        i = round(t * rate)
        film[i : i + len(fx)] += fx
    game = np.concatenate([game, empty(offset - len(game) / rate), fx])
for t in (2.2, 11.85, 24.48, 34.79):
    insert(film, "gas3", t, 0.018, speed=0.86, pan=0.66, release=0.56)
insert(
    film,
    "hum",
    1.01,
    0.031,
    length=5.48,
    offset=48.0,
    pan=-0.56,
    end_pan=0.64,
    attack=1.41,
    release=1.4,
)
render("mix", film)
render("location", game)
sp.run(
    [
        "ffmpeg",
        "-y",
        "-v",
        "error",
        "-i",
        out / "location.wav",
        "-b:a",
        "144k",
        out / "location.mp3",
    ],
    check=True,
)
