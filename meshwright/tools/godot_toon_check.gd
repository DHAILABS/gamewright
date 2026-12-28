extends SceneTree

## Headless Godot 4 verifier for `style="toon"` GLBs with `MeshwrightToonExtension` registered.

const ToonExtScript = preload("res://tools/godot/meshwright_toon.gd")


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_toon_check.gd -- <path/to/model.glb>")
		quit(2)
		return

	var glb_path := args[0]
	var ext: GLTFDocumentExtension = ToonExtScript.new()
	GLTFDocument.register_gltf_document_extension(ext, true)

	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := doc.append_from_file(glb_path, state)
	if err != OK:
		printerr("Failed to load GLB '%s': error %d" % [glb_path, err])
		GLTFDocument.unregister_gltf_document_extension(ext)
		quit(1)
		return

	var scene_root := doc.generate_scene(state)
	if scene_root == null:
		printerr("GLTFDocument.generate_scene returned null for '%s'" % glb_path)
		GLTFDocument.unregister_gltf_document_extension(ext)
		quit(1)
		return

	var mats_out: Array = []
	var seen: Dictionary = {}
	var total_triangles := 0

	var stack: Array = [scene_root]
	while stack.size() > 0:
		var node: Node = stack.pop_back()
		if node is MeshInstance3D:
			var mesh: Mesh = (node as MeshInstance3D).mesh
			if mesh != null:
				for s in range(mesh.get_surface_count()):
					var arrays := mesh.surface_get_arrays(s)
					var indices = arrays[Mesh.ARRAY_INDEX]
					var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
					if indices != null and indices.size() > 0:
						total_triangles += int(indices.size() / 3)
					else:
						total_triangles += int(verts.size() / 3)
					var mat: Material = mesh.surface_get_material(s)
					_record_material(mat, seen, mats_out)
		elif node is ImporterMeshInstance3D:
			var imesh: ImporterMesh = (node as ImporterMeshInstance3D).mesh
			if imesh != null:
				for s in range(imesh.get_surface_count()):
					var arrays := imesh.get_surface_arrays(s)
					var indices = arrays[Mesh.ARRAY_INDEX]
					var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
					if indices != null and indices.size() > 0:
						total_triangles += int(indices.size() / 3)
					else:
						total_triangles += int(verts.size() / 3)
					var mat: Material = imesh.get_surface_material(s)
					_record_material(mat, seen, mats_out)
		for i in range(node.get_child_count() - 1, -1, -1):
			stack.append(node.get_child(i))

	var result := {
		"ok": true,
		"triangles": total_triangles,
		"materials": mats_out,
	}
	print(JSON.stringify(result))
	scene_root.free()
	GLTFDocument.unregister_gltf_document_extension(ext)
	quit(0)


func _record_material(mat: Material, seen: Dictionary, mats_out: Array) -> void:
	if not (mat is BaseMaterial3D):
		return
	var bm := mat as BaseMaterial3D
	var key := bm.get_instance_id()
	if seen.has(key):
		return
	seen[key] = true
	var meta = bm.get_meta("meshwright_toon", null)
	mats_out.append({
		"name": String(bm.resource_name),
		"diffuse_mode": bm.diffuse_mode,
		"is_diffuse_toon": bm.diffuse_mode == BaseMaterial3D.DIFFUSE_TOON,
		"specular_mode": bm.specular_mode,
		"is_specular_toon": bm.specular_mode == BaseMaterial3D.SPECULAR_TOON,
		"shading_mode": bm.shading_mode,
		"is_unshaded": bm.shading_mode == BaseMaterial3D.SHADING_MODE_UNSHADED,
		"cull_mode": bm.cull_mode,
		"is_cull_back": bm.cull_mode == BaseMaterial3D.CULL_BACK,
		"rim_enabled": bm.rim_enabled,
		"rim": bm.rim,
		"backlight_enabled": bm.backlight_enabled,
		"emission_enabled": bm.emission_enabled,
		"emission": [bm.emission.r, bm.emission.g, bm.emission.b],
		"emission_energy": bm.emission_energy_multiplier,
		"toon_meta": meta,
	})
