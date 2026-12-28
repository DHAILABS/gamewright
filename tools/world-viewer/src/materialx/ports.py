"""Refresh the supported signatures from MaterialX 1.39.6 (build-time only)."""
import json
from pathlib import Path
import MaterialX as mx

assert mx.getVersionString() == '1.39.6'
doc = mx.createDocument()
mx.loadLibraries(mx.getDefaultDataLibraryFolders(), mx.getDefaultDataSearchPath(), doc)
ops = """
constant position normal texcoord time
deon_hair_absorption_from_melanin chiang_hair_absorption_from_color chiang_hair_bsdf surface
add subtract multiply divide modulo fract invert absval floor ceil round power safepower
sin cos tan asin acos atan2 sqrt ln exp sign clamp min max mincomponent maxcomponent
normalize magnitude distance dotproduct crossproduct rotate2d reflect refract
remap smoothstep luminance rgbtohsv hsvtorgb contrast saturate
plus minus difference screen overlay mix ifgreater ifgreatereq ifequal
combine2 combine3 combine4 extract dot
ramplr ramptb ramp4 splitlr splittb noise2d noise3d fractal2d fractal3d
cellnoise2d cellnoise3d worleynoise2d worleynoise3d checkerboard
bump normalmap image gltf_pbr open_pbr_surface surfacematerial standard_surface UsdPreviewSurface disney_principled
place2d hextiledimage tiledimage triplanarprojection gltf_image gltf_normalmap convert
""".split()
ports = {
    'surface': 'bsdf opacity',
    'surfacematerial': 'surfaceshader',
    'bump': 'height scale normal',
    'normalmap': 'in scale normal',
    'image': 'file texcoord uaddressmode vaddressmode filtertype default',
    'tiledimage':'file texcoord uvtiling uvoffset default filtertype',
    'triplanarprojection':'filex filey filez position normal blend filtertype default',
    'gltf_image':'file factor texcoord scale offset rotate uaddressmode vaddressmode filtertype default',
    'gltf_normalmap':'file texcoord scale offset rotate uaddressmode vaddressmode filtertype default',
}
numbers = {'float','color3','color4','vector2','vector3','vector4'}
types = numbers | {'integer','boolean','string','filename','BSDF','surfaceshader','material'}
registry = {}
for node in doc.getNodeDefs():
    op, ty = node.getNodeString(), node.getType()
    if op not in ops or ty not in types or (ty not in numbers and ty not in ('surfaceshader','material','BSDF')):
        continue
    if op.endswith(('noise2d','noise3d','fractal2d','fractal3d')) and ty!='float':
        continue
    if ty=="BSDF" and op!="chiang_hair_bsdf":
        continue
    if ty=="surfaceshader" and op not in ("surface","gltf_pbr","open_pbr_surface","standard_surface","UsdPreviewSurface","disney_principled"):
        continue
    if op=='standard_surface' and node.getName().endswith('_100'):
        continue
    if op=='convert' and (node.getActiveInputs()[0].getType() not in numbers or ty=='surfaceshader'):
        continue
    if op in ('image','tiledimage','triplanarprojection','gltf_image') and ty not in ('color3','vector3','color4','float','vector2','vector4'):
        continue
    if op == 'texcoord' and ty != 'vector2':
        continue
    args = {i.getName():[i.getType(),i.getValueString(), i.getIsUniform()]
            for i in node.getActiveInputs() if op not in ports or i.getName() in ports[op].split()}
    if any(a[0] not in types for a in args.values()):
        continue
    if op=='combine4' and len(args)!=4:
        continue
    registry.setdefault(op,{}).setdefault(ty,[]).append(args)
for name,ty,params in [
    ('gw_normalblend','vector3',{'base':['vector3','0,0,1'],'detail':['vector3','0,0,1'],'weight':['float','1']}),
    ('gw_parallax','vector2',{'file':['filename',''],'texcoord':['vector2',''],'scale':['float','0.04']}),
    ('gw_view','vector3',{}),
]:
    registry[name]={ty:[{k:[*v,False] for k,v in params.items()}]}
    ops.append(name)
assert set(registry)==set(ops),set(ops)-set(registry)
# Each line contains one node family so changes stay reviewable.
lines = [json.dumps(k)+':'+json.dumps(v,separators=(',',':')) for k,v in sorted(registry.items())]
Path(__file__).with_name('ports.json').write_text('{\n'+',\n'.join(lines)+'\n}\n')
print(len(registry),'node families')
