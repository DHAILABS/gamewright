extends SceneTree
## Slice 32b: how Godot reads a glb's normal maps. Loads the glb with GLTFDocument and, for every
## surface whose material has a normal map, reports the imported normal settings and compares the
## file's tangent handedness with the tangents Godot itself generates (MikkTSpace, as it does for
## meshes without tangents). Agreement means the file follows the convention Godot (and the glTF
## specification: green is +Y, "up" in the image) expects. Prints one JSON line.
##
##     godot --headless --script tools/godot_normals_check.gd -- <model.glb>


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_normals_check.gd -- <model.glb>")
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

	var surfaces := 0
	var with_tangents := 0
	var agree := 0
	var disagree := 0
	var scales := {}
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
				var mat := mesh.surface_get_material(s)
				if not (mat is BaseMaterial3D):
					continue
				var bm := mat as BaseMaterial3D
				if not bm.normal_enabled or bm.normal_texture == null:
					continue
				surfaces += 1
				scales[str(snappedf(bm.normal_scale, 0.001))] = true
				var arrays := mesh.surface_get_arrays(s)
				var tans = arrays[Mesh.ARRAY_TANGENT]
				if tans == null or tans.size() == 0:
					continue
				with_tangents += 1
				# Godot's own tangents for the same vertices, normals and UVs.
				var st := SurfaceTool.new()
				var plain := arrays.duplicate()
				plain[Mesh.ARRAY_TANGENT] = null
				var tmp := ArrayMesh.new()
				tmp.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, plain)
				st.create_from(tmp, 0)
				st.generate_tangents()
				var gen: Array = st.commit_to_arrays()
				var gt = gen[Mesh.ARRAY_TANGENT]
				var n := mini(tans.size(), gt.size()) / 4
				for i in range(n):
					var w_file: float = tans[i * 4 + 3]
					var w_gen: float = gt[i * 4 + 3]
					if (w_file < 0.0) == (w_gen < 0.0):
						agree += 1
					else:
						disagree += 1
		for child in cur.get_children():
			stack.push_back(child)

	var out := {
		"surfaces_with_normal_map": surfaces,
		"surfaces_with_tangents": with_tangents,
		"normal_scales": scales.keys(),
		"tangent_sign_agrees_with_godot": agree,
		"tangent_sign_disagrees_with_godot": disagree,
	}
	print(JSON.stringify(out))
	root.free()
	quit(0)
