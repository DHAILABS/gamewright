"""Original chamber score, pendulum, quill and paper foley. 48 kHz stereo PCM."""

import numpy as np
from scipy.signal import butter, sosfilt

rate = 48000
tau = 2 * np.pi
rng = np.random.default_rng(734)


def time(seconds):
    return np.arange(round(rate * seconds)) / rate


def envelope(t, attack, release):
    return np.minimum(1, t / attack) * np.minimum(1, (t[-1] - t) / release)


def noise(t, low, high):
    v = sosfilt(
        butter(3, [low, high], fs=rate, btype="bandpass", output="sos"),
        rng.standard_normal(len(t)),
    )
    return v / max(0.00001, v.std())


def ring(freq, t):
    x = t * freq * tau
    return sum(
        np.sin(x * k) * np.exp(-d * t) * v
        for k, d, v in [
            (1, 1.8, 0.69),
            (2.009, 3.4, 0.23),
            (3.018, 4.5, 0.08),
            (5.42, 5.3, 0.069),
        ]
    ) * envelope(t, 0.01, 0.13)


def layer(signal, start, voice, pan=0.5):
    a = round(rate * start)
    n = min(len(signal) - a, len(voice))
    if signal.ndim == 1:
        signal[a : a + n] += voice[:n]
    else:
        signal[a : a + n] += voice[:n, None] * np.sqrt([1 - pan, pan])


def score(out):
    clips = {}

    def save(name, wave):
        if wave.ndim == 1:
            wave = np.repeat(wave[:, None], 2, axis=1)
        file = name + ".pcm"
        (np.tanh(wave) * 31100).astype("<i2").tofile(out / file)
        clips[name] = file

    t = time(28)
    room = np.zeros((len(t), 2))
    for c in [0, 1]:
        room[:, c] = noise(t, 67, 289) * (
            0.015 + 0.006 * np.sin(t * 1.19)
        ) + 0.0019 * noise(t, 800, 4730)
    for i in range(300):
        v = time(rng.uniform(0.007, 0.049))
        layer(
            room,
            rng.uniform(0, 27.89),
            noise(v, 530, 6510) * np.exp(-v * 131) * rng.uniform(0.002, 0.026),
            rng.uniform(0.04, 0.94),
        )
    for i in range(39):
        v = time(0.138)
        layer(
            room,
            0.31 + i * 0.713,
            noise(v, 830 + i % 2 * 200, 2110) * 0.018 * np.exp(-v * 94)
            + ring(541 + i % 2 * 113, v) * np.exp(-v * 35) * 0.044,
            0.18 + i % 2 * 0.1,
        )
    # Slowly bowed fifths and inharmonic struck glass. Stagger the entrances.
    for i, (start, notes) in enumerate(
        [
            (0, [73.42, 110, 220, 329.63]),
            (6.9, [58.27, 116.54, 174.61, 293.66]),
            (13.91, [65.41, 98, 196, 329.63]),
            (20.75, [73.42, 146.83, 220, 369.99]),
        ]
    ):
        for j, f in enumerate(notes):
            v = time(8.29)
            x = f * tau * v + 0.13 * np.sin(v * 21 + j) + 0.45 * np.sin(v * 2.1 + i)
            pressure = (
                0.83 + 0.16 * np.sin(v * 2.67 + j) + 0.05 * np.sin(v * 5.04)
            ) * envelope(v, 1.87, 2.9)
            bowed = sum(np.sin(x * h + 0.34 * j) * h**-2.25 for h in range(1, 8))
            layer(
                room,
                start + 0.067 * j,
                bowed * pressure * [0.119, 0.059, 0.043, 0.023][j],
                [0.41, 0.68, 0.21, 0.82][j],
            )
    for start, n in [
        (1.33, 62),
        (2.99, 69),
        (5.47, 65),
        (7.85, 72),
        (10.31, 74),
        (10.76, 77),
        (11.81, 81),
        (13.21, 69),
        (16.1, 62),
        (18.97, 64),
        (19.8, 67),
        (21.35, 69),
        (24.2, 73),
        (24.95, 74),
        (25.17, 81),
        (25.46, 86),
        (26.1, 90),
    ]:
        v = time(3.75)
        f = 440 * 2 ** ((n - 69) / 12)
        for d, p in [(0, 0.63), (0.097, 0.28), (0.37, 0.76), (0.73, 0.31)]:
            layer(
                room, start + d, ring(f, v) * (0.17 if not d else 0.035 * np.exp(-d)), p
            )
    save("room", room * envelope(t, 0.6, 1.15)[:, None])
    save("chime", ring(933, time(1.8)) * 0.29)
    t = time(6.3)
    rough = noise(t, 1900, 6710) * 0.043 + noise(t, 473, 706) * 0.052
    ink = (
        rough * (0.7 + 0.26 * np.sin(15 * t) + 0.2 * np.sin(t * 29.3))
        + np.sin(tau * t * (657 + t * 37)) * 0.029
    )
    for i in range(6):
        layer(ink, 3 + 0.592 * i, ring(884 + i * 99, time(0.4)) * 0.151)
    save("scribe", ink * envelope(t, 0.075, 0.33))
    t = time(6.0)
    hit = np.maximum(0, t - 1.215)
    x = noise(t, 80, 332) * 0.19 * np.exp(-(((t - 1.44) / 0.564) ** 2))
    x += (
        np.sin(tau * (51 * hit + 1.21 * (1 - np.exp(-21 * hit))))
        * 0.59
        * np.exp(-hit * 1.45)
    )
    x += 0.053 * noise(t, 420, 3600) * np.exp(-(((t - 1.65) / 1.02) ** 2))
    x += (
        0.133
        * np.sin(tau * (120 * t + 39 * t * t))
        * np.exp(-(((t - 1.17) / 0.531) ** 2))
    )
    for k in range(22):
        layer(
            x,
            1.21 + rng.uniform(0, 3.1),
            ring(rng.choice([587, 880, 1175, 1760, 2637]), time(0.8)) * 0.087,
        )
    save("conjure", x * envelope(t, 0.1, 0.7))
    t = time(1.2)
    x = noise(t, 212, 710) * np.exp(-t * 26) * 0.286
    layer(x, 0.218, ring(813, time(0.8)) * 0.22)
    save("touch", x)
    t = time(3.62)
    x = noise(t, 700, 5600) * 0.043
    for i in range(119):
        v = time(rng.uniform(0.015, 0.137))
        layer(
            x,
            rng.uniform(0.0, 3.39),
            noise(v, 345, 3256) * envelope(v, 0.002, 0.061) * rng.uniform(0.013, 0.089),
        )
    save("paper", x * envelope(t, 0.32, 0.63))
    t = time(4.8)
    x = (0.4 + 0.6 * np.sin(t * 31)) ** 4 * noise(t, 113, 714) * 0.085
    layer(x, 0.614, ring(1479, time(2.2)) * 0.196)
    layer(x, 0.811, ring(2217, time(2.2)) * 0.137)
    save("wings", x * envelope(t, 0.67, 1.78))
    return clips
