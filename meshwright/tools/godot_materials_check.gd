extends SceneTree
## Slice 32: load a glb with GLTFDocument and report, per material, which shading features Godot
## kept from the glTF material extensions (sheen, specular, ior, anisotropy, iridescence, diffuse
## transmission, dispersion, clearcoat, transmission). Prints one JSON line.
##
##     godot --headless --script tools/godot_materials_check.gd -- <model.glb>


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_materials_check.gd -- <model.glb>")
		quit(2)
		return
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := doc.append_from_file(args[0], state)
	if err != OK:
		printerr("Failed to load GLB '%s': error %d" % [args[0], err])
		quit(1)
		return
	var root := doc.generate_scene(state)
	if root == null:
		printerr("generate_scene returned null")
		quit(1)
		return

	var used: Array = []
	var json: Dictionary = state.json
	if json.has("extensionsUsed"):
		used = json["extensionsUsed"]
	var required: Array = []
	if json.has("extensionsRequired"):
		required = json["extensionsRequired"]

	var materials := {}
	var triangles := 0
	var stack: Array = [root]
	while stack.size() > 0:
		var cur: Node = stack.pop_back()
		var mesh: Mesh = null
		if cur is MeshInstance3D:
			mesh = (cur as MeshInstance3D).mesh
		elif cur is ImporterMeshInstance3D:
			var im := (cur as ImporterMeshInstance3D).mesh
			if im != null:
				mesh = im.get_mesh()
		if mesh != null:
			for s in range(mesh.get_surface_count()):
				var arr := mesh.surface_get_arrays(s)
				var idx = arr[Mesh.ARRAY_INDEX]
				if idx != null:
					triangles += idx.size() / 3
				else:
					triangles += arr[Mesh.ARRAY_VERTEX].size() / 3
				var mat: Material = mesh.surface_get_material(s)
				if mat is BaseMaterial3D:
					var bm := mat as BaseMaterial3D
					materials[bm.resource_name] = {
						"metallic": bm.metallic,
						"roughness": bm.roughness,
						"clearcoat": bm.clearcoat if bm.clearcoat_enabled else 0.0,
						"anisotropy": bm.anisotropy if bm.anisotropy_enabled else 0.0,
						"rim": bm.rim if bm.rim_enabled else 0.0,
						"subsurface": bm.subsurf_scatter_strength if bm.subsurf_scatter_enabled else 0.0,
						"backlight": bm.backlight_enabled,
						"refraction": bm.refraction_enabled,
						"transparency": bm.transparency,
						"specular": bm.metallic_specular,
						"emission": bm.emission_enabled,
					}
		for i in range(cur.get_child_count()):
			stack.append(cur.get_child(i))

	print(JSON.stringify({
		"extensions_used": used,
		"extensions_required": required,
		"materials": materials,
		"triangles": triangles,
	}))
	root.free()
	quit(0)
