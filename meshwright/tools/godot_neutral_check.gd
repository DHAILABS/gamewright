extends SceneTree


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_neutral_check.gd -- <path/to/neutral.glb>")
		quit(2)
		return

	var glb_path := args[0]
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := doc.append_from_file(glb_path, state)
	if err != OK:
		printerr("Failed to load GLB '%s': error %d" % [glb_path, err])
		quit(1)
		return

	var scene_root := doc.generate_scene(state)
	if scene_root == null:
		printerr("GLTFDocument.generate_scene returned null for '%s'" % glb_path)
		quit(1)
		return

	# Mount under a plain DirectionalLight3D in a clean root Node3D so the scene is exercised
	# under standard Godot lighting.
	var host := Node3D.new()
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-45.0, 35.0, 0.0)
	sun.light_energy = 1.0
	host.add_child(sun)
	host.add_child(scene_root)
	get_root().add_child(host)

	var gltf_json := state.get_json()
	var asset_extras: Dictionary = {}
	if gltf_json is Dictionary and gltf_json.has("asset") and gltf_json["asset"] is Dictionary:
		var asset_dict: Dictionary = gltf_json["asset"]
		if asset_dict.has("extras") and asset_dict["extras"] is Dictionary:
			asset_extras = asset_dict["extras"]

	var root_node_extras: Dictionary = {}
	if scene_root.has_meta("extras") and scene_root.get_meta("extras") is Dictionary:
		root_node_extras = scene_root.get_meta("extras")
	elif scene_root.get_child_count() > 0:
		for i in range(scene_root.get_child_count()):
			var ch := scene_root.get_child(i)
			if ch.has_meta("extras") and ch.get_meta("extras") is Dictionary:
				root_node_extras = ch.get_meta("extras")
				break

	var json_materials: Dictionary = {}
	if gltf_json is Dictionary and gltf_json.has("materials") and gltf_json["materials"] is Array:
		for raw_m in gltf_json["materials"]:
			if raw_m is Dictionary:
				var mname := String(raw_m.get("name", ""))
				json_materials[mname] = raw_m

	var images_count: int = 0
	var textures_count: int = 0
	if gltf_json is Dictionary:
		if gltf_json.has("images") and gltf_json["images"] is Array:
			images_count = (gltf_json["images"] as Array).size()
		if gltf_json.has("textures") and gltf_json["textures"] is Array:
			textures_count = (gltf_json["textures"] as Array).size()

	var materials_out: Dictionary = {}
	var mask_stats := {
		"meshes_with_color": 0,
		"total_vertices": 0,
		"min_rgba": [1.0, 1.0, 1.0, 1.0],
		"max_rgba": [0.0, 0.0, 0.0, 0.0],
	}
	var unlit_count: int = 0
	var textured_count: int = 0

	var stack: Array = [scene_root]
	while stack.size() > 0:
		var node: Node = stack.pop_back()
		var surface_count := 0
		var is_importer := false
		var mesh_ref = null
		if node is MeshInstance3D:
			mesh_ref = (node as MeshInstance3D).mesh
			if mesh_ref != null:
				surface_count = mesh_ref.get_surface_count()
		elif node is ImporterMeshInstance3D:
			is_importer = true
			mesh_ref = (node as ImporterMeshInstance3D).mesh
			if mesh_ref != null:
				surface_count = mesh_ref.get_surface_count()

		if mesh_ref != null and surface_count > 0:
			var mesh_had_col := false
			for s in range(surface_count):
				var arrays: Array = mesh_ref.get_surface_arrays(s) if is_importer else mesh_ref.surface_get_arrays(s)
				var cols = arrays[Mesh.ARRAY_COLOR]
				if cols != null and cols.size() > 0:
					mesh_had_col = true
					mask_stats["total_vertices"] += cols.size()
					for ci in range(cols.size()):
						var c: Color = cols[ci]
						var vals := [c.r, c.g, c.b, c.a]
						for k in range(4):
							if vals[k] < mask_stats["min_rgba"][k]:
								mask_stats["min_rgba"][k] = vals[k]
							if vals[k] > mask_stats["max_rgba"][k]:
								mask_stats["max_rgba"][k] = vals[k]
				var mat: Material = mesh_ref.get_surface_material(s) if is_importer else mesh_ref.surface_get_material(s)
				if mat is BaseMaterial3D:
					var bm := mat as BaseMaterial3D
					if bm.shading_mode == 0:
						unlit_count += 1
					if bm.albedo_texture != null:
						textured_count += 1
					var mname := String(bm.resource_name)
					if not materials_out.has(mname):
						var col_srgb := bm.albedo_color
						var r8 := int(round(clampf(col_srgb.r, 0.0, 1.0) * 255.0))
						var g8 := int(round(clampf(col_srgb.g, 0.0, 1.0) * 255.0))
						var b8 := int(round(clampf(col_srgb.b, 0.0, 1.0) * 255.0))
						var raw_extras: Dictionary = {}
						if json_materials.has(mname) and json_materials[mname].has("extras"):
							raw_extras = json_materials[mname]["extras"]
						materials_out[mname] = {
							"albedo_srgb_u8": [r8, g8, b8],
							"albedo_hex": "#%02x%02x%02x" % [r8, g8, b8],
							"roughness": bm.roughness,
							"metallic": bm.metallic,
							"has_texture": bm.albedo_texture != null,
							"shading_mode": bm.shading_mode,
							"extras": raw_extras,
						}
			if mesh_had_col:
				mask_stats["meshes_with_color"] += 1
		for i in range(node.get_child_count() - 1, -1, -1):
			stack.append(node.get_child(i))

	var result := {
		"ok": true,
		"images_count": images_count,
		"textures_count": textures_count,
		"unlit_count": unlit_count,
		"textured_count": textured_count,
		"asset_extras": asset_extras,
		"root_node_extras": root_node_extras,
		"materials": materials_out,
		"mask_stats": mask_stats,
	}
	print(JSON.stringify(result))
	host.queue_free()
	quit(0)
