"""Render an original score and foley against the simulation's event times. Requires NumPy."""
import json
import math
import sys
import wave
from pathlib import Path
import numpy as np

folder = Path(sys.argv[1])
log = json.loads((folder / "route.json").read_text())
rate = 44100
mix = np.zeros((int(log["seconds"] * rate), 2))
rng = np.random.default_rng(618)


def times(duration):
    return np.arange(int(duration * rate)) / rate


def place(start, signal, pan=0, space=0.15):
    for echo, delay in enumerate((0, 0.174, 0.246, 0.38, 0.53, 0.81)):
        i = int(rate * (start + delay))
        if i >= len(mix):
            return
        a = mix[i:i + len(signal)]
        pos = pan if echo == 0 else (-1)**echo * 0.62
        gain = 1 if echo == 0 else space * 0.68**(echo - 1)
        a += signal[:len(a), None] * np.sqrt([(1 - pos) * 0.5, (1 + pos) * 0.5]) * gain


def note(at, midi, seconds=3.2, volume=.1, pan=0, pad=False):
    f = 440 * 2**((midi-69)/12)
    t = times(seconds)
    y = 0
    for n, (k, strength) in enumerate([(1, 1), (2.002, .26), (3.011, .12), (4.19, .05)]):
        phase = 2*np.pi*f*k*t + .08*np.sin(24*t)
        if pad:
            y += strength * (np.sin(phase)+np.sin(phase*1.003))*.5
        else:
            y += strength*np.sin(phase)*np.exp(-(4.6+n*4)*t/seconds)
    env = np.minimum(1, t/(.91 if pad else .006)) * np.minimum(1, (seconds-t)/(1.73 if pad else .2))
    place(at, y*volume*env, pan, .31)


def noise(at, duration, hz, volume, attack, pan=0, decay=3):
    t = times(duration)
    n = rng.normal(size=math.ceil(duration*hz)+2)
    y = np.interp(t*hz, np.arange(len(n)), n)
    env = np.minimum(1, t/attack) * np.exp(-decay*np.maximum(0, t-attack)/duration)
    place(at, y*volume*env*np.minimum(1, (duration-t)*14), pan)


for i in range(11):
    noise(i*4, 8, 510, .028, 3.7, .7*(-1)**i)
    noise(i*4+.3, 7, 3100, .006, 3.7, -.65*(-1)**i)
for j, chord in enumerate([(38, 45, 53, 64), (34, 41, 53, 62), (41, 48, 57, 67),
                           (36, 43, 55, 64), (38, 45, 53, 60), (34, 41, 53, 60),
                           (36, 43, 52, 62), (41, 48, 57, 64), (38, 45, 57, 65), (34, 41, 53, 62), (41, 48, 57, 65)]):
    start = j*4.2
    for k, m in enumerate(chord):
        note(start+.09*k, m, 5.8, .108-.014*k, (-1)**k*.32, True)
    for k in range(6):
        note(start+.7*k, chord[[0,1,2,3,2,1][k]]+12, 2.6, .051, .47*math.sin(k))
for i, m in enumerate([74, 77, 81, 79, 77, 74, 72, 69, 72, 76, 79, 81, 84, 81, 77, 76, 74, 69]):
    note(.54+i*2.06, m, 4, .105, .24*math.sin(i))

for a, b in [(1.9, 3.86), (8.42,11.08), (16.05,21.23), (26.7,28.86), (34.85,40.52)]:
    for i, at in enumerate(np.arange(a+.18, b, .232)):
        noise(at,.17,520,.084,.021,.17*(-1)**i)
        noise(at+.01,.15,8400,.022,.012)
        if a==16.05:
            note(at, [86,81,88,84][i%4],.32,.026)

for i, impact in enumerate(log["events"]):
    ice = i in (1, 3)
    noise(impact-.65, 1.2, 2900, .082, .62)
    t=times(1.4)
    place(impact-.59, .11*np.sin(2*np.pi*(110*t+235*t*t))*np.minimum(t*9, 1)*np.exp(-3*t), -.18)
    t=times(2.9)
    place(impact, .35*np.sin(2*np.pi*(43*t-2.4*np.exp(-19*t)))*np.minimum(t*110, 1)*np.exp(-2.8*t))
    noise(impact, 2.65, 440 if ice else 220,.18,.04)
    noise(impact, 1.73, 9200, .064,.03)
    for j in range(80):
        start = impact+rng.uniform(.03, 2.52)
        pan = rng.uniform(-.95, .95)
        if ice:
            note(start, rng.choice([77,81,84,88,89,93,96]), rng.uniform(.3,1.4),.026,pan)
        else:
            noise(start,rng.uniform(.042,.18),rng.integers(1900,13600),rng.uniform(.034,.108),.002,pan,7)
for i,m in enumerate([53,60,65,69,72,77,81,84,89]):
    note(log['finish']+.19*i, m, 5.65,.108,-.71+.15*i)

t = times(log['seconds'])
for i,m in enumerate([77,81,84,89,88,84,81,77,72,69]):
    note(37.14+.72*i,m,3.4,.084,.62*math.cos(i))
for i in range(36):
    noise(log['events'][2]+.55+rng.uniform(.0,1.82),.34,1750,.06,.026,rng.uniform(-.9,.9))
noise(log['events'][2]+.4,3.8,7100,.046,1.)
mix *= (np.minimum(1, t*3)*np.minimum(1, (t[-1]-t)/1.7))[:,None]
mix = .91*np.tanh(1.35*mix/np.max(np.abs(mix)))
with wave.open(str(folder / "score.wav"), "wb") as out:
    out.setparams((2,2,rate,0,"NONE","NONE"))
    out.writeframes((mix*32767).astype("<i2").tobytes())
