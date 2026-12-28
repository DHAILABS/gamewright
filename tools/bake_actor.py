"""Extract one reusable Meshwright rig with all its LODs from a cooked Cinema atlas."""
from pathlib import Path
import json
import sys
import struct
import zlib
import numpy as np

root, name, target = sys.argv[1:]
root = Path(root)
rig = json.loads((root/'rigs.json').read_text())[name]
lods = json.loads((root/'production.json').read_text())['atlas']['meshes'][name]['levels']
verts = np.fromfile(root/'vertices.bin', 'u1').reshape(-1, 68)
indices = np.fromfile(root/'indices.bin', '<u4')
ranges = [indices[r['start']:r['end']] for r in lods]
used, packed = np.unique(np.concatenate(ranges), return_inverse=True)
meta = json.dumps(dict(rig=rig, levels=list(map(len, ranges)), vertices=len(used))).encode()
raw = b'GWAC1'+struct.pack('<I',len(meta))+meta+verts[used].tobytes()+packed.astype('<u4').tobytes()
Path(target).write_bytes(zlib.compress(raw+(root/(name+'.face')).read_bytes(),9))
