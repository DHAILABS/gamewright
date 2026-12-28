extends SceneTree

# Slice 68: Godot headless blend-shape verification for sparse and dense glTF morph targets.
# Usage:
#   godot --headless --script tools/godot_morph_check.gd -- <model.glb> <out.json>
#
# Imports <model.glb> via GLTFDocument, extracts every MeshInstance3D / ImporterMeshInstance3D's
# blend shape names, base vertex positions, and full-weight (1.0) blend shape vertex positions,
# and writes JSON to <out.json>.

func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 2:
		printerr("Usage: godot --headless --script tools/godot_morph_check.gd -- <model.glb> <out.json>")
		quit(2)
		return

	var glb_path := args[0]
	var out_path := args[1]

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

	var out_meshes := {}
	var stack: Array = [scene_root]
	while stack.size() > 0:
		var node: Node = stack.pop_back()
		var mesh_ref = null
		var is_importer := false
		if node is MeshInstance3D:
			mesh_ref = (node as MeshInstance3D).mesh
		elif node is ImporterMeshInstance3D:
			is_importer = true
			mesh_ref = (node as ImporterMeshInstance3D).mesh
		if mesh_ref != null:
			var bs_count: int = mesh_ref.get_blend_shape_count()
			var bs_names: Array = []
			for bi in range(bs_count):
				bs_names.append(String(mesh_ref.get_blend_shape_name(bi)))
			var surfaces: Array = []
			for s in range(mesh_ref.get_surface_count()):
				var arrays: Array = mesh_ref.get_surface_arrays(s) if is_importer else mesh_ref.surface_get_arrays(s)
				var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
				var v_list: Array = []
				for v in verts:
					v_list.append([v.x, v.y, v.z])
				var bs_list: Array = []
				if is_importer:
					for bi in range(bs_count):
						var barr: Array = mesh_ref.get_surface_blend_shape_arrays(s, bi)
						var bverts: PackedVector3Array = barr[Mesh.ARRAY_VERTEX]
						var bv: Array = []
						for v in bverts:
							bv.append([v.x, v.y, v.z])
						bs_list.append(bv)
				else:
					var bs_arrays: Array = mesh_ref.surface_get_blend_shape_arrays(s)
					for bi in range(bs_arrays.size()):
						var bverts: PackedVector3Array = bs_arrays[bi][Mesh.ARRAY_VERTEX]
						var bv: Array = []
						for v in bverts:
							bv.append([v.x, v.y, v.z])
						bs_list.append(bv)
				surfaces.append({
					"vertex_count": verts.size(),
					"base_verts": v_list,
					"blend_shapes": bs_list,
				})
			var bs_mode: int = mesh_ref.get_blend_shape_mode() if is_importer else (mesh_ref.blend_shape_mode if mesh_ref is ArrayMesh else -1)
			out_meshes[String(node.name)] = {
				"is_importer": is_importer,
				"blend_shape_names": bs_names,
				"blend_shape_mode": bs_mode,
				"surfaces": surfaces,
			}
		for i in range(node.get_child_count() - 1, -1, -1):
			stack.append(node.get_child(i))

	scene_root.free()
	var f := FileAccess.open(out_path, FileAccess.WRITE)
	if f == null:
		printerr("Failed to open output file '%s'" % out_path)
		quit(1)
		return
	f.store_string(JSON.stringify(out_meshes))
	f.close()
	print(JSON.stringify({"ok": true, "meshes": out_meshes.size()}))
	quit(0)
