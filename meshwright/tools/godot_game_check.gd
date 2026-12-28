extends SceneTree


func _count_scene_triangles(root: Node) -> int:
	var total := 0
	var stack: Array = [root]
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
			var sc: int = mesh_ref.get_surface_count()
			for s in range(sc):
				var arrays: Array = mesh_ref.get_surface_arrays(s) if is_importer else mesh_ref.surface_get_arrays(s)
				var indices = arrays[Mesh.ARRAY_INDEX]
				if indices != null and indices.size() > 0:
					total += int(indices.size() / 3)
				else:
					var verts = arrays[Mesh.ARRAY_VERTEX]
					if verts != null:
						total += int(verts.size() / 3)
		for i in range(node.get_child_count() - 1, -1, -1):
			stack.append(node.get_child(i))
	return total


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_game_check.gd -- <path/to/asset.glb>")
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

	var host := Node3D.new()
	host.add_child(scene_root)
	get_root().add_child(host)

	var static_bodies: int = 0
	var collision_shapes: Array = []
	var blend_shapes: Array = []
	var blend_shape_tracks: Array = []
	var mesh_nodes: int = 0
	var unique_mesh_ids: Dictionary = {}
	var meshes_with_uv2: int = 0
	var total_uv2_verts: int = 0
	var min_u: float = 1e9
	var min_v: float = 1e9
	var max_u: float = -1e9
	var max_v: float = -1e9
	var visible_triangles: int = 0

	var stack: Array = [scene_root]
	while stack.size() > 0:
		var node: Node = stack.pop_back()
		if node is StaticBody3D:
			static_bodies += 1
		if node is CollisionShape3D:
			var cs := node as CollisionShape3D
			var sh := cs.shape
			var entry := {
				"name": String(cs.name),
				"parent": String(cs.get_parent().name) if cs.get_parent() != null else "",
				"shape_class": sh.get_class() if sh != null else "null",
			}
			if sh is BoxShape3D:
				var sz := (sh as BoxShape3D).size
				entry["size"] = [sz.x, sz.y, sz.z]
			elif sh is CapsuleShape3D:
				var cap := sh as CapsuleShape3D
				entry["radius"] = cap.radius
				entry["height"] = cap.height
			elif sh is ConvexPolygonShape3D:
				var pts := (sh as ConvexPolygonShape3D).points
				entry["points"] = pts.size()
			elif sh is ConcavePolygonShape3D:
				var faces := (sh as ConcavePolygonShape3D).get_faces()
				entry["triangles"] = int(faces.size() / 3)
			collision_shapes.append(entry)

		if node is AnimationPlayer:
			var ap := node as AnimationPlayer
			for anim_name in ap.get_animation_list():
				var anim := ap.get_animation(anim_name)
				if anim == null:
					continue
				for ti in range(anim.get_track_count()):
					if anim.track_get_type(ti) == Animation.TYPE_BLEND_SHAPE:
						blend_shape_tracks.append({
							"animation": String(anim_name),
							"track_path": String(anim.track_get_path(ti)),
							"key_count": anim.track_get_key_count(ti),
						})

		var mesh_ref = null
		var is_importer := false
		if node is MeshInstance3D:
			mesh_ref = (node as MeshInstance3D).mesh
		elif node is ImporterMeshInstance3D:
			is_importer = true
			mesh_ref = (node as ImporterMeshInstance3D).mesh

		if mesh_ref != null:
			mesh_nodes += 1
			var mid: int = mesh_ref.get_instance_id()
			unique_mesh_ids[mid] = int(unique_mesh_ids.get(mid, 0)) + 1

			var bs_count: int = mesh_ref.get_blend_shape_count()
			if bs_count > 0:
				var bs_names: Array = []
				for bi in range(bs_count):
					bs_names.append(String(mesh_ref.get_blend_shape_name(bi)))
				blend_shapes.append({
					"node": String(node.name),
					"count": bs_count,
					"names": bs_names,
				})

			var had_uv2 := false
			var sc: int = mesh_ref.get_surface_count()
			for s in range(sc):
				var arrays: Array = mesh_ref.get_surface_arrays(s) if is_importer else mesh_ref.surface_get_arrays(s)
				var indices = arrays[Mesh.ARRAY_INDEX]
				if indices != null and indices.size() > 0:
					visible_triangles += int(indices.size() / 3)
				else:
					var verts = arrays[Mesh.ARRAY_VERTEX]
					if verts != null:
						visible_triangles += int(verts.size() / 3)
				var uv2 = arrays[Mesh.ARRAY_TEX_UV2]
				if uv2 != null and uv2.size() > 0:
					had_uv2 = true
					total_uv2_verts += uv2.size()
					for ui in range(uv2.size()):
						var uv: Vector2 = uv2[ui]
						if uv.x < min_u:
							min_u = uv.x
						if uv.y < min_v:
							min_v = uv.y
						if uv.x > max_u:
							max_u = uv.x
						if uv.y > max_v:
							max_v = uv.y
			if had_uv2:
				meshes_with_uv2 += 1

		for i in range(node.get_child_count() - 1, -1, -1):
			stack.append(node.get_child(i))

	# Check sibling LOD files referenced by asset.extras.meshwright.lod
	var lods_out: Array = []
	var gltf_json := state.get_json()
	var base_dir := glb_path.get_base_dir()
	if gltf_json is Dictionary and gltf_json.has("asset") and gltf_json["asset"] is Dictionary:
		var ad: Dictionary = gltf_json["asset"]
		if ad.has("extras") and ad["extras"] is Dictionary:
			var ex: Dictionary = ad["extras"]
			if ex.has("meshwright") and ex["meshwright"] is Dictionary:
				var mw: Dictionary = ex["meshwright"]
				if mw.has("lod") and mw["lod"] is Array:
					for item in mw["lod"]:
						if not (item is Dictionary):
							continue
						var fname := String(item.get("file", ""))
						var fpath := base_dir.path_join(fname)
						var loaded_ok := false
						var lod_tris := 0
						if FileAccess.file_exists(fpath):
							var ldoc := GLTFDocument.new()
							var lstate := GLTFState.new()
							lstate.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
							if ldoc.append_from_file(fpath, lstate) == OK:
								var lroot := ldoc.generate_scene(lstate)
								if lroot != null:
									loaded_ok = true
									lod_tris = _count_scene_triangles(lroot)
									lroot.free()
						lods_out.append({
							"level": int(item.get("level", -1)),
							"file": fname,
							"switch_distance_m": float(item.get("switch_distance_m", 0.0)),
							"loaded_ok": loaded_ok,
							"visible_triangles": lod_tris,
						})

	var shared_meshes: int = 0
	for cnt in unique_mesh_ids.values():
		if int(cnt) > 1:
			shared_meshes += 1

	var result := {
		"ok": true,
		"visible_triangles": visible_triangles,
		"static_bodies": static_bodies,
		"collision_shapes": collision_shapes,
		"blend_shapes": blend_shapes,
		"blend_shape_tracks": blend_shape_tracks,
		"uv2": {
			"meshes_total": mesh_nodes,
			"meshes_with_uv2": meshes_with_uv2,
			"total_uv2_vertices": total_uv2_verts,
			"min_uv2": [min_u, min_v] if total_uv2_verts > 0 else [],
			"max_uv2": [max_u, max_v] if total_uv2_verts > 0 else [],
		},
		"instancing": {
			"mesh_nodes": mesh_nodes,
			"unique_mesh_ids": unique_mesh_ids.size(),
			"meshes_saved": mesh_nodes - unique_mesh_ids.size(),
			"shared_meshes": shared_meshes,
		},
		"lods": lods_out,
	}
	print(JSON.stringify(result))
	host.queue_free()
	quit(0)
