"""Create the Tide Vault's astrolabe and interchange fixtures inside Blender."""
import math
from pathlib import Path
import sys

import bpy
from mathutils import Euler

out = Path(sys.argv[sys.argv.index("--") + 1])
out.mkdir(exist_ok=True, parents=True)
if any(out.glob("Tide wheel.*")):
    raise FileExistsError("choose a new export directory")
bpy.ops.wm.read_factory_settings(use_empty=True)


def finish(name, material):
    ob = bpy.context.object
    ob.name = name
    ob.data.materials.append(material)
    return ob


def enamel(name, rgb, metallic, rough, strength=0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    m.diffuse_color = (*rgb, 1)
    p = m.node_tree.nodes.get("Principled BSDF").inputs
    p["Base Color"].default_value = m.diffuse_color
    p["Metallic"].default_value = metallic
    p["Roughness"].default_value = rough
    if strength:
        p["Emission Color"].default_value = m.diffuse_color
        p["Emission Strength"].default_value = strength
    return m


brass = enamel("Engraved brass", (.83, .414, .091), .73, .34)
gold = enamel("Burnished edge", (1, .69, .25), .52, .23, .22)
ink = enamel("Blue enamel", (.012, .076, .107), .22, .25)
sea = enamel("Sea glass", (.023, .79, .88), .16, .14, 3.3)
white = enamel("Pearl", (.61, .97, 1), .25, .19, 2.0)
pi = math.pi
for r, thick, material, tilt in [
    (.64, .025, brass, 0), (.587, .038, ink, 0), (.543, .012, gold, 0),
    (.352, .016, brass, .51), (.352, .016, brass, -.51), (.275, .009, sea, 0),
]:
    bpy.ops.mesh.primitive_torus_add(major_radius=r, minor_radius=thick,
                                    major_segments=56, minor_segments=8,
                                    rotation=(pi / 2, 0, tilt))
    finish("Orbit", material)

for i in range(48):
    a = i * pi / 24
    rotation = Euler((0, a, 0))
    x, z = math.sin(a), math.cos(a)
    bpy.ops.mesh.primitive_cube_add(size=1, location=(x * .592, -.036, z * .592))
    tick = finish("Arc minute", gold)
    tick.scale = (.014, .012, .073 if i % 3 == 0 else .033)
    tick.rotation_euler = rotation
    if i % 6 == 0:
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=1, radius=1, location=(x * .484, -.025, z * .484))
        tip = finish("Tide mark", white if i % 12 == 0 else brass)
        tip.scale = (.061, .046, .161 if i % 12 == 0 else .105)
        tip.rotation_euler = rotation
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=.036, location=(x * .66, 0, z * .66))
        finish("Stud", sea)
for r, y, material in [(.22, 0, sea), (.076, -.17, white)]:
    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=1, radius=r, location=(0, y, 0))
    gem = finish("Heart", material)
    gem.scale = (.73, .79, 1.36)
bpy.ops.object.select_all(action="SELECT")
bpy.ops.object.join()
bpy.context.object.name = "Tidewheel"
bpy.ops.object.origin_set(type="ORIGIN_CURSOR")
bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
bpy.ops.wm.save_as_mainfile(filepath=str(out / "Tide wheel.blend"))
bpy.ops.export_scene.fbx(filepath=str(out / "Tide wheel.fbx"), bake_anim=False)
bpy.ops.wm.collada_export(filepath=str(out / "Tide wheel.dae"), triangulate=True)
bpy.ops.wm.obj_export(filepath=str(out / "Tide wheel.obj"), export_triangulated_mesh=True,
                      export_pbr_extensions=True)
