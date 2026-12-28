extends SceneTree
# Headless Godot verifier for skinned/animated glTF assets.
# Usage:
#   godot --headless --script tools/godot_skel_check.gd -- <model.glb> [anim_name bone_name t0,t1,...]


func _find_all(node: Node, pred: Callable, acc: Array) -> void:
	if pred.call(node):
		acc.append(node)
	for c in node.get_children():
		_find_all(c, pred, acc)


func _global_xform(node: Node, stop_at: Node) -> Transform3D:
	var t := Transform3D.IDENTITY
	var cur: Node = node
	while cur != null and cur != stop_at:
		if cur is Node3D:
			t = (cur as Node3D).transform * t
		cur = cur.get_parent()
	if cur == stop_at and cur is Node3D:
		t = (cur as Node3D).transform * t
	return t


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_skel_check.gd -- <model.glb> [anim bone t0,t1,...]")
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

	get_root().add_child(scene_root)

	var skeletons: Array = []
	_find_all(scene_root, func(n): return n is Skeleton3D, skeletons)

	var anim_players: Array = []
	_find_all(scene_root, func(n): return n is AnimationPlayer, anim_players)

	var skel_info: Array = []
	for s in skeletons:
		var sk := s as Skeleton3D
		var bnames: Array[String] = []
		for bi in range(sk.get_bone_count()):
			bnames.append(sk.get_bone_name(bi))
		skel_info.append({
			"name": String(sk.name),
			"bones": bnames,
		})

	var animations: Dictionary = {}
	var ap: AnimationPlayer = anim_players[0] if anim_players.size() > 0 else null
	if ap != null:
		for anim_name in ap.get_animation_list():
			var s := String(anim_name)
			if s == "RESET":
				continue
			var anim := ap.get_animation(anim_name)
			animations[s] = snappedf(anim.length, 0.0001)

	# Count total triangles across all meshes.
	var mesh_nodes: Array = []
	_find_all(scene_root, func(n): return (n is MeshInstance3D) or (n is ImporterMeshInstance3D), mesh_nodes)
	var total_triangles: int = 0
	for mn in mesh_nodes:
		if mn is MeshInstance3D:
			var m: Mesh = (mn as MeshInstance3D).mesh
			if m != null:
				for si in range(m.get_surface_count()):
					var arrays := m.surface_get_arrays(si)
					var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
					var indices = arrays[Mesh.ARRAY_INDEX]
					if indices != null and indices.size() > 0:
						total_triangles += int(indices.size() / 3)
					else:
						total_triangles += int(verts.size() / 3)
		elif mn is ImporterMeshInstance3D:
			var im: ImporterMesh = (mn as ImporterMeshInstance3D).mesh
			if im != null:
				for si in range(im.get_surface_count()):
					var arrays := im.get_surface_arrays(si)
					var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
					var indices = arrays[Mesh.ARRAY_INDEX]
					if indices != null and indices.size() > 0:
						total_triangles += int(indices.size() / 3)
					else:
						total_triangles += int(verts.size() / 3)

	var bone_samples: Dictionary = {}
	if args.size() >= 4 and ap != null:
		var anim_name := args[1]
		var bone_name := args[2]
		var times_str := args[3].split(",")
		var target_skel: Skeleton3D = null
		var target_bone_idx: int = -1
		for s in skeletons:
			var sk := s as Skeleton3D
			var idx := sk.find_bone(bone_name)
			if idx >= 0:
				target_skel = sk
				target_bone_idx = idx
				break
		if target_skel == null:
			printerr("Bone '%s' not found in any Skeleton3D" % bone_name)
			quit(1)
			return

		var skel_gx := _global_xform(target_skel, scene_root)
		ap.play(anim_name)
		for ts in times_str:
			var t := float(ts)
			ap.seek(t, true)
			ap.advance(0.0)
			# Compute live global bone transform from Godot's animated local bone poses
			# (in headless _initialize before the first frame tick, Skeleton3D defers global cache flush).
			var gpose := Transform3D.IDENTITY
			var cur := target_bone_idx
			while cur >= 0:
				gpose = target_skel.get_bone_pose(cur) * gpose
				cur = target_skel.get_bone_parent(cur)
			var wp := skel_gx * gpose.origin
			bone_samples[ts] = [
				snappedf(wp.x, 0.0001),
				snappedf(wp.y, 0.0001),
				snappedf(wp.z, 0.0001),
			]

	var result := {
		"skeletons": skel_info,
		"animations": animations,
		"triangles": total_triangles,
		"bone_samples": bone_samples,
	}
	print(JSON.stringify(result))
	scene_root.queue_free()
	quit(0)
