"""Build original temp dialogue locally. Reference phoneme events stay outside the game."""

import ctypes as c
from pathlib import Path
import json, sys
import numpy as np
from scipy.signal import resample_poly

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
lib = c.CDLL("libespeak-ng.so.1")


class Event(c.Structure):
    _fields_ = [
        ("type", c.c_int),
        ("uid", c.c_uint),
        ("pos", c.c_int),
        ("length", c.c_int),
        ("ms", c.c_int),
        ("sample", c.c_int),
        ("user", c.c_void_p),
        ("id", c.c_char * 8),
    ]


@c.CFUNCTYPE(c.c_int, c.POINTER(c.c_short), c.c_int, c.POINTER(Event))
def record(wav, n, events):
    if n:
        sound.append(np.ctypeslib.as_array(wav, (n,)).copy())
    i = 0
    while events[i].type:
        e = events[i]
        if e.type == 7:
            refs.append([e.ms, e.id.decode()])
        i += 1
    return 0


hz = lib.espeak_Initialize(2, 0, None, 1)
assert hz > 0
lib.espeak_SetSynthCallback(record)
lines = [
    "You're soaked through. Will you stay a while?",
    "A bowl of stew, please.",
    "Any news from the pass?",
    "Warm yourself by the fire. I'll bring it over.",
    "Nobody has come down since the bells stopped.",
    "Keep your voice down. She knows the road.",
    "My brother went up before the snow.",
    "Did you hear that?",
    "Mind the glass on the floor.",
    "Another round for the musicians!",
    "The ferryman left at dawn.",
    "Please move the blue pitcher.",
    "My boots are full of water.",
    "Where have all the ravens gone?",
    "Before noon we must leave.",
    "Wait here beside the old oak.",
    "Fetch me a blanket from the barn.",
    "The moon is bright above the mountain.",
    "Tell them I paid in silver.",
    "What will become of us now?",
    "Bring out the lanterns.",
    "Leave a coin for the fiddler.",
    "Someone has taken our horses.",
    "The bread is fresh.",
    "My sister sent a letter.",
    "It's almost time for the ferry.",
    "Put the key beneath the bowl.",
    "Please keep a place by the hearth.",
    "Who is that by the window?",
    "Snow has covered the bridge.",
    "Please bring a map.",
    "The bag is packed.",
    "My name is Pearl.",
    "Remember the boat.",
    "Is the bridge safe?",
    "A pot of beans.",
    "Mind the path.",
    "We met by the gate.",
    "How far to the pass?",
    "Bring some bread.",
    "Pack the lantern.",
    "Bar the door.",
    "Come back before dark.",
    "Pick a card.",
    "Where is my coat?",
    "Send for the blacksmith.",
    "A place by the fire.",
    "Please wait.",
    "Keep the change.",
    "Bring water for the horses.",
]
durations = []
for i, text in enumerate(lines):
    sound = []
    refs = []
    name = b"en+m3" if i in (0, 3, 4, 7, 8) or i % 3 == 0 else b"en+f3"
    if i >= 20:
        name = b"en-us+m2" if i % 2 else b"en-us+f2"
    if i >= 30:
        name = b"en+m1" if i % 2 else b"en+f4"
    if lib.espeak_SetVoiceByName(name):
        raise RuntimeError(name)
    lib.espeak_SetParameter(1, 149 + i % 4 * 6, 0)
    data = text.encode()
    if lib.espeak_Synth(data, len(data) + 1, 0, 1, 0, 1, None, None):
        raise RuntimeError(text)
    x = resample_poly(np.concatenate(sound).astype(float), 48000, hz)
    pcm = np.clip(x * 0.81, -32000, 32000).astype("<i2")
    np.repeat(pcm, 2).tofile(out / f"voice{i}.pcm")
    durations.append((text, (len(x) + 799) // 800))
    (out / f"ref{i}.json").write_text(json.dumps(refs))
(out / "lines.json").write_text(json.dumps(durations))
# A plucked string phrase and a glass hitting a wooden floor.
r = np.random.default_rng(91)
t = np.arange(48000) / 48000
x = r.normal(size=len(t)) * np.exp(-t * 32) * 0.23
for i in range(12):
    u = t - r.uniform(0, 0.28)
    x += (
        0.1
        * np.sin(6.283 * u * r.uniform(760, 6400))
        * np.exp(-np.maximum(0, u) * r.uniform(7, 24))
        * (u > 0)
    )
np.repeat(np.clip(x * 23500, -32000, 32000).astype("<i2"), 2).tofile(out / "glass.pcm")
music = np.zeros(48000 * 8)
for i, k in enumerate(
    [
        0,
        7,
        10,
        14,
        12,
        7,
        3,
        7,
        5,
        12,
        14,
        17,
        14,
        12,
        10,
        7,
        3,
        10,
        12,
        15,
        14,
        12,
        10,
        7,
        -2,
        5,
        10,
        14,
        12,
        7,
        5,
        2,
    ]
):
    u = np.arange(72000) / 48000
    f = 146.83 * 2 ** (k / 12)
    s = sum(
        np.sin(2 * np.pi * f * u * h + 0.04 * h) * np.exp(-u * (2.8 + h * 0.8)) / h
        for h in range(1, 7)
    )
    np.add.at(
        music, (np.arange(len(s)) + i * 12000) % len(music), s * np.minimum(1, u * 420)
    )
np.repeat((music * 4000).astype("<i2"), 2).tofile(out / "lute.pcm")
