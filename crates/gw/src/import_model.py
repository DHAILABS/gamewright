"""Runs inside Blender with the source and staging output after --."""
import sys
from pathlib import Path

import bpy


def require(result):
    if "FINISHED" not in result:
        raise RuntimeError(f"Blender operation did not finish ({result})")


source, output = sys.argv[sys.argv.index("--") + 1:]
kind = Path(source).suffix.lower()
if kind == ".blend":
    require(bpy.ops.wm.open_mainfile(filepath=source, load_ui=False, use_scripts=False))
else:
    require(bpy.ops.wm.read_factory_settings(use_empty=True))
    if kind == ".obj":
        require(bpy.ops.wm.obj_import(filepath=source))
    elif kind == ".fbx":
        require(bpy.ops.import_scene.fbx(filepath=source, use_image_search=False))
    elif kind == ".dae":
        if "collada_import" not in dir(bpy.ops.wm):
            raise RuntimeError("For Collada select a Blender build with Collada support, such as 4.2 LTS")
        require(bpy.ops.wm.collada_import(filepath=source))
    else:
        raise ValueError(kind)

for image in bpy.data.images:
    if image.users and image.source == "FILE" and not image.packed_file:
        path = Path(bpy.path.abspath(image.filepath, library=image.library))
        if not path.is_file():
            raise FileNotFoundError(f"missing image {path}")

require(bpy.ops.export_scene.gltf(
    filepath=output, export_format="GLB", export_yup=True, export_extras=True,
    export_texcoords=True, export_normals=True, export_materials="EXPORT",
    export_skins=True, export_morph=True, export_animations=True,
    export_cameras=False, export_lights=False, check_existing=False,
))
