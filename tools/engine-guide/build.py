"""Build the portable comparison from the Gamewright ledger and feature notes."""
from pathlib import Path
from collections import Counter
import argparse
import base64
import csv
import json
import re
import shutil
from references import godot, unity, proof

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
REPO = 'https://github.com/DHAILABS/gamewright/blob/main/'
# Keep the original audit categories while avoiding an exclusivity claim.
STATES = {'Working':'Working', 'Narrower':'Limited', 'Missing':'Missing',
          'Not in Godot':'Extra', 'Out of scope':'Excluded'}
AREA_NAMES = {'Platforms and shipping':'Platforms', 'Editor and tools':'Tools',
              'Scripting and project structure':'Scripting & scenes','2D':'2D graphics & physics',
              '3D rendering':'3D rendering'}
NAMES = {'r-particles':'Particles & VFX', 'r-backends':'Rendering backends',
         'p-soft':'Cloth, ragdolls & vehicles', 'ed-replay':'Input replay',
         'ed-shots':'Screenshot tests', 'au-input':'Microphone, MIDI & speech',
         'ui-focus':'Focus navigation', 'ed-addons':'Add-ons & marketplace',
         'scn-step':'Fixed time step','plat-mobile':'Android & iOS'}
ALIASES = {
    'r-gi':'GI global illumination lightmap baking indirect','r-particles':'particle systems vfx visual effects spells magic spellcasting',
    'r-materials':'textures physically based rendering ORM', 'r-aa':'antialiasing upscaling',
    'ed-shots':'screenshot snapshots visual regression QA', 'r-culling':'LOD level of detail occlusion',
    'ed-editor':'design mode level editor', 'plat-mobile':'phone mobile APK', 'plat-xr':'AR VR ARKit virtual reality head-mounted',
    'plat-web':'browser wasm html5', 'net-multi':'netcode multiplayer online lag', 'p-soft':'soft body soft bodies car tyres suspension fabric',
    'ui-i18n':'localisation localization i18n translate language', 'an-ik':'IK foot planting',
    'scn-scenes':'world scenes rebasing prefabs', 'scn-saves':'save load savegame snapshot',
    'in-gamepad':'joystick controller input pads', 'au-spatial':'3D audio positional sound',
    'scn-merge':'git version control', 'a-pipeline':'asset cooker hot reload', 'a-models':'mesh import',
}
G_LINKS = {'r-particles':'fx','an-ik':'ik','r-lights':'lights','r-shadows':'lights','scn-scenes':'scenes',
           'r-decals':'decal','r-gi':'gi','r-aa':'aa','r-culling':'culling lod',
           'r-post':'env','r-fog':'env','r-reflections':'env'}
U_LINKS = {'an-graphs':'graph', 'plat-headless':'cli multiplayer'}
NOTES = {
 'ed-replay':'Record inputs, compare observations at each tick and inspect the first field that diverges. The same executable and assets matter for repeatability.',
 'ed-shots':'The engine checks retain comparison images across revisions. A matching image is evidence for a specific camera, adapter and build.',
 'scn-merge':'The CLI follows node and sibling identities across edits. Independent changes merge automatically. Incompatible edits are reported for resolution.',
 'au-offline':'The Last Ward exported 1,344,000 stereo sample frames at 48 kHz. Animation and audio share the 120 Hz combat clock.',
 'r-terrain':'Land is drawn from a metre-grid file, near and far, with ground cover grown from rules. The runtime also supports streamed pages, erosion, roads and changing vegetation.',
 'plat-xr':'The audit found no XR headset runtime. Desktop stereo output or gamepad support alone would not establish headset tracking.',
 'ed-addons':'There is no integrated add-on discovery or store. Developers can still link Rust crates and import external assets.',
 'ed-editor':'Design Mode works on places, items and enemies, and hands your remarks to the assistant. There is no general scene tree or inspector like the ones in Godot and Unity.',
 'r-particles':'In The Last Ward, 32 casters launched 94 attacks. The 512-particle configuration dropped 33,373 decorative emissions and preserved all reserved cues. GPU fields have their own budget.',
 'plat-web':'Chrome matched all 18 desktop checkpoints in The Tide Vault. Firefox completed the route. This applies to games on the portable host. Desktop renderer features need individual ports.',
}
def data():
    with (ROOT/'docs/godot-parity.csv').open() as f:
        ledger = {row['id']: row for row in csv.DictReader(f)}
    with (HERE/'features.psv').open() as f:
        comparison = list(csv.DictReader(f, delimiter='|'))
    assert len(ledger)==len(comparison) and set(ledger)=={r['id'] for r in comparison}
    result = []
    for row in comparison:
        key = row['id']
        detail = ledger[key]
        evidence = proof.get(key, detail['check'])
        assert (ROOT/evidence.split('#')[0]).is_file(), evidence
        refs = [REPO+evidence, *[godot[x] for x in G_LINKS.get(key,row['godot_ref']).split()],
                *[unity[x] for x in U_LINKS.get(key,row['unity_ref']).split()]]
        result.append(dict(id=key, name=NAMES.get(key, detail['feature']), area=AREA_NAMES.get(detail['area'],detail['area']),
                           state=STATES[detail['status']], gw=row['summary'], gd=row['godot'], un=row['unity'],
                           note=NOTES.get(key,detail['gamewright'].replace('; ','. ')), refs=refs,
                           tags=detail['feature']+' '+ALIASES.get(key,'')))
    assert Counter(x['state'] for x in result)==Counter(Working=51,Limited=18,Extra=5,Missing=2)
    return result

def asset(file, mime):
    return 'data:'+mime+';base64,'+base64.b64encode(file.read_bytes()).decode()

def generate(destination):
    rows = data()
    presets = re.findall(r'\(\s*"([\w-]+)",\s*"(.*?)",\s*"([^"]+)"', (ROOT/'tools/world-viewer/src/vfx/presets.rs').read_text())
    assert len(presets)==len({p[0] for p in presets})==108
    template=(HERE/'page.html').read_text()
    values={'STYLE':(HERE/'style.css').read_text(), 'SCRIPT':(HERE/'app.js').read_text(),
            'FONT':asset(HERE/'Inter.woff2','font/woff2'), 'OFL':(HERE/'Inter-license.txt').read_text(),
            'MARK':asset(HERE/'mark.svg','image/svg+xml'), 'GODOT':asset(HERE/'godot.svg','image/svg+xml'),
            'UNITY':asset(HERE/'unity.svg','image/svg+xml'), 'COVER':asset(HERE/'ward.webp','image/webp'),
            'TOWER':asset(ROOT/'docs/media/second-moon.jpg','image/jpeg'),
            'SIEGE':asset(HERE/'siege.webp','image/webp'), 'VAULT':asset(HERE/'vault.webp','image/webp'),
            'REPO':REPO,'FEATURES':json.dumps(rows,ensure_ascii=False).replace('</','<\\/'),
            'PRESETS':json.dumps(presets,ensure_ascii=False).replace('</','<\\/')}
    for name,value in values.items():
        template = template.replace('@@'+name+'@@',value)
    assert not re.search(r'@@\w+@@',template)
    page = ROOT/'docs/gamewright-comparison.html'
    page.write_text(template)
    print(len(rows),'features,',len(presets),'presets,',page.stat().st_size,'bytes')
    if destination:
        destination.mkdir(exist_ok=True,parents=True)
        shutil.copyfile(page,destination/'index.html')
        for video in ['second-moon-small','last-ward','tide-vault','shattered-kingdom']:
            shutil.copyfile(ROOT/'docs/media'/(video+'.mp4'),destination/(video+'.mp4'))

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--site',type=Path)
    generate(parser.parse_args().site)
