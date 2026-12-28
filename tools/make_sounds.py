"""Make the world starter's spoken line and the two tones of the audio stream test.

    uv run --with numpy --with scipy tools/make_sounds.py

Needs the eSpeak NG library and ffmpeg with libvorbis. The files are in the
repository, so run this only to change them.
"""
import ctypes as c
import json
from pathlib import Path
import subprocess

import numpy as np
from scipy.signal import resample_poly

ROOT = Path(__file__).resolve().parents[1]
WORLD = ROOT / "crates/gw/templates/world"


def speak(text, voice=b"en+m3", speed=150):
    lib, parts = c.CDLL("libespeak-ng.so.1"), []

    @c.CFUNCTYPE(c.c_int, c.POINTER(c.c_short), c.c_int, c.c_void_p)
    def keep(wave, count, _):
        if count:
            parts.append(np.ctypeslib.as_array(wave, (count,)).copy())
        return 0

    rate = lib.espeak_Initialize(2, 0, None, 0)
    lib.espeak_SetSynthCallback(keep)
    if rate <= 0 or lib.espeak_SetVoiceByName(voice):
        raise RuntimeError("eSpeak NG or its English voice is missing")
    lib.espeak_SetParameter(1, speed, 0)
    data = text.encode()
    lib.espeak_Synth(data, len(data) + 1, 0, 1, 0, 1, None, None)
    return resample_poly(np.concatenate(parts).astype(float), 16000, rate)


def tone(name, hertz, samples, sounding):
    t = np.arange(samples)
    wave = 0.4 * np.sin(2 * np.pi * hertz * t / 48000) * (t < sounding)
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i", "-",
         "-c:a", "libvorbis", "-fflags", "+bitexact", ROOT / "crates/audio/fixtures" / name],
        input=np.repeat(wave.astype("<f4"), 2).tobytes(), check=True)


line = json.loads((WORLD / "world.json").read_text())["objects"]["keeper"]["line"]
np.clip(speak(line) * 0.81, -32000, 32000).astype("<i2").tofile(WORLD / "guide.pcm")
tone("first.ogg", 330, 9601, 4800)
tone("again.ogg", 275, 3001, 3001)
