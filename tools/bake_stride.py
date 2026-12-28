"""Bake wrapped DeepMimic humanoid clips into Gamewright's 60 Hz stride library.

Run with numpy and scipy. The source directory contains humanoid3d.txt,
humanoid3d_{walk,run}.txt and LICENSE from
https://github.com/xbpeng/DeepMimic/tree/1f915c52fcd4b95b5f5f15b759ae91bd81e9a801
No download or Python dependency at runtime.
"""
from pathlib import Path
import sys
import json
import numpy as np
from scipy.spatial.transform import Rotation, Slerp

src, out = map(Path, sys.argv[1:])
skeleton = json.loads((src/'humanoid3d.txt').read_text())['Skeleton']['Joints']


posture = [[dict(hip=[0,0,0], chest=[0,0,0], lift=0)]]


def cycle(name):
    raw = json.loads((src/f'humanoid3d_{name}.txt').read_text())
    assert raw['Loop'] == 'wrap'
    frames = np.array(raw['Frames'])
    clock = np.r_[0, frames[:-1, 0].cumsum()]
    count = round(clock[-1] * 60)
    t = np.arange(count) * clock[-1] / count
    speed = (frames[-1, 1] - frames[0, 1]) * 60 / count
    positions, rotations = {}, {}
    offset = 4
    for j in skeleton:
        parent, tag = j['Parent'], j['Name']
        if parent < 0:
            pos = np.zeros((count, 3))
            pos[:, 1] = np.interp(t, clock, frames[:, 2])
        else:
            pos = positions[parent] + rotations[parent].apply([j['Attach'+k] for k in 'XYZ'])
        if j['Type'] == 'revolute':
            q = Rotation.from_euler('z', np.interp(t, clock, frames[:, offset])[:, None])
            offset += 1
        elif j['Type'] == 'fixed':
            q = Rotation.identity()
        else:
            q = Slerp(clock, Rotation.from_quat(np.roll(frames[:, offset:offset+4], -1, axis=1)))(t)
            offset += 4
        positions[j['ID']] = pos
        rotations[j['ID']] = rotations[parent]*q if parent >= 0 else q
    assert offset == frames.shape[1]
    # Facing +X with right +Z becomes facing +Z with right -X.
    def pair(a, b):
        data = np.stack([positions[a], positions[b]], axis=1)
        return data[:, :, [2, 1, 0]] * [-1., 1., 1.]
    feet = pair(11, 5)
    hands = pair(14, 8)
    feet[:, :, 1] -= feet[:, :, 1].min()
    vel = (np.roll(feet, -1, 0) - np.roll(feet, 1, 0)) * 30
    vel[:, :, 2] += speed
    planted = (feet[:, :, 1] < .072) & (np.abs(vel[:, :, 2]) < speed * .55)
    # Fill one-frame holes. Remove isolated detections across the loop seam.
    sides = [np.roll(planted, i, axis=0) for i in (-1, 1)]
    planted = (planted & (sides[0] | sides[1])) | (sides[0] & sides[1])
    print(name, round(speed, 3), count, planted.sum(axis=0), feet.min(axis=(0,1)), feet.max(axis=(0,1)))
    assert (planted.sum(axis=0) > 4).all()
    # Scaled rotation axes in character space. The chest is absolute, so
    # the player can distribute the relative twist over its spine.
    def angles(i):
        return (rotations[i].as_rotvec()[:, [2, 1, 0]] * [-1, 1, 1]).round(5)
    heights = positions[0][:,1]
    posture.append([dict(hip=hip.tolist(), chest=chest.tolist(), lift=float(lift))
                    for hip, chest, lift in zip(angles(0),angles(1),(heights-heights.mean()).round(5))])
    return [dict(feet=f.round(5).tolist(), hands=h.round(5).tolist(), contacts=c.tolist(),
                 velocity=[0, round(speed, 5)]) for f, h, c in zip(feet, hands, planted)]


idle = dict(feet=[[.11, 0, .012], [-.11, 0, -.012]], hands=[[.29, .86, .08], [-.29, .86, .08]],
            contacts=[True, True], velocity=[0, 0])
clips = [[idle], cycle('walk'), cycle('run')]
(out/'stride.json').write_text(json.dumps(dict(clips=clips,posture=posture), separators=(',', ':'))+'\n')
(out/'motion-license.txt').write_text('Walk and run cycles adapted from DeepMimic, Xue Bin Peng\n'
                                      'https://github.com/xbpeng/DeepMimic\n\n'+(src/'LICENSE').read_text())
