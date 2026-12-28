"""Package a static, offline-capable WebGPU game and film. Run film.sh first."""
import base64
import json
import shutil
import subprocess as sp
import sys
import zipfile
from pathlib import Path

game = Path(__file__).resolve().parent
root = game.parents[1]
viewer = root / 'tools/world-viewer'
cap = root / 'captures/solstice'
hd = cap / 'portal'
out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)


def cargo(where, *opts):
    sp.run(['cargo','build','--locked',*opts],cwd=where,check=True)


cargo(game,'--target','wasm32-unknown-unknown','--release','--lib')
cargo(viewer,'--example','solstice','--bin','shader')
bin_dir = viewer / 'target/debug'
html = (game/'index.html').read_text().replace('@@GAME@@',(game/'game.js').read_text())
wasm = game/'target/wasm32-unknown-unknown/release/solstice.wasm'
html = html.replace('@@WASM@@',base64.b64encode(wasm.read_bytes()).decode())
for quality in ['full','economy']:
    folder = cap / quality
    sp.run([bin_dir/'examples/solstice','--quality',quality,'--dest',folder],check=True)
    html = html.replace(f'@@{quality.upper()}@@',json.dumps((folder/'world.wgsl').read_text()))
(out / 'index.html').write_text(html)
for name in ['solstice.mp4','solstice-small.mp4']:
    shutil.copy2(hd/name,out/name)
shutil.copy2(game/'graphs.json',out)
for name,tick in [('crossing',1038),('thorns',240),('ward',384),('lake',732),('freeze',864),('light',2124)]:
    size = 1600 if name in ('crossing','thorns') else 960
    sp.run(['ffmpeg','-v','error','-y','-i',hd/f'frame-{tick:04}.png','-vf',f'scale={size}:-2','-q:v','2',out/f'{name}.jpg'],check=True)
args = []
for i,name in enumerate(['water','wine','milk']):
    mat=root/f'examples/solstice/{name}.mtlx'
    shutil.copy2(mat,out)
    img=cap/f'{name}.png'
    sp.run([bin_dir/'shader','preview',mat,'--shape','goblet','--width','512','--height','512','--save',img],check=True)
    args.extend(['-i',img])
sp.run(['ffmpeg','-v','error','-y',*args,'-filter_complex','hstack=inputs=3','-frames:v','1',out/'goblets.png'],check=True)


baked = cap / 'baked'
sp.run([bin_dir/'shader','bake',root/'examples/materialx/caldera.mtlx','--dest',baked,
        '--size','1024','--time','0.5','--set','gw_spell=1.05'],check=True)
shutil.copy2(root/'examples/solstice/inlay.json',baked)
args = []
for step in (0, 4, 8):
    img = cap/f'inlay-{step}.png'
    sp.run([bin_dir/'shader','preview',baked/'inlay.json','--angle','12','--set',f'gw_energy=0.{step}',
            '--width','800','--height','800','--save',img],check=True)
    args.extend(['-i',img])
sp.run(['ffmpeg','-v','error','-y',*args,'-filter_complex','hstack=inputs=3,scale=1440:480',
        '-q:v','2','-frames:v','1',out/'inlay.jpg'],check=True)
with zipfile.ZipFile(out/'solstice-materials.zip','w',compression=zipfile.ZIP_DEFLATED) as kit:
    for name in ['base-color.png','normal.png','orm.png','emission.png','inlay.json']:
        kit.write(baked/name,name)
    for name in ['milk.mtlx','water.mtlx','wine.mtlx','graphs.json']:
        kit.write(out/name,name)
    kit.write(game/'world.wgsl','host.wgsl')
    for quality in ['full','economy']:
        kit.write(cap/quality/'world.wgsl',quality+'.wgsl')
    kit.write(root/'examples/materialx/caldera.mtlx','caldera.mtlx')
    kit.writestr('README.txt',"""Solstice | Gamewright material kit

Run these commands in the extracted folder with Gamewright's shader binary on PATH.

shader preview inlay.json --angle 12 --set gw_energy=0.7 --set gw_depth=0.006 --save stone.png
shader preview wine.mtlx --shape goblet --save wine.png
shader bake caldera.mtlx --dest test --time 0.5 --set gw_spell=1.05

The four 1024-pixel maps are the output of the last command. The inlay graph
reads emission twice, once as sRGB light and once as linear height data.
The three glass materials use a fixed fill level.
graphs.json contains nine named programs called from host.wgsl. See the
assemble function in tools/world-viewer/examples/solstice.rs to link them.
full.wgsl and economy.wgsl are the complete linked pass shaders.
""")
