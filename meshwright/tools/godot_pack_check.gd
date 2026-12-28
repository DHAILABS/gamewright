extends SceneTree
# Slice 28: compare a glb with its `--pack web` copy as Godot imports them.
# Usage:
#   godot --headless --script tools/godot_pack_check.gd -- <plain.glb> <packed.glb>
# Prints JSON: triangles of each, and the largest difference over every triangle corner (walked
# through each surface's index array) in position (m), normal (degrees), UV and bone weight.


func _find_all(node: Node, pred: Callable, acc: Array) -> void:
	if pred.call(node):
		acc.append(node)
	for c in node.get_children():
		_find_all(c, pred, acc)


func _load(path: String) -> Node:
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := doc.append_from_file(path, state)
	if err != OK:
		return null
	return doc.generate_scene(state)


func _surfaces(root: Node) -> Array:
	var out: Array = []
	var nodes: Array = []
	_find_all(root, func(n): return (n is MeshInstance3D) or (n is ImporterMeshInstance3D), nodes)
	for mn in nodes:
		if mn is MeshInstance3D:
			var m: Mesh = (mn as MeshInstance3D).mesh
			if m != null:
				for si in range(m.get_surface_count()):
					out.append(m.surface_get_arrays(si))
		elif mn is ImporterMeshInstance3D:
			var im: ImporterMesh = (mn as ImporterMeshInstance3D).mesh
			if im != null:
				for si in range(im.get_surface_count()):
					out.append(im.get_surface_arrays(si))
	return out


func _corner_index(arrays: Array, k: int) -> int:
	var idx = arrays[Mesh.ARRAY_INDEX]
	if idx != null and idx.size() > 0:
		return idx[k]
	return k


func _corner_count(arrays: Array) -> int:
	var idx = arrays[Mesh.ARRAY_INDEX]
	if idx != null and idx.size() > 0:
		return idx.size()
	return (arrays[Mesh.ARRAY_VERTEX] as PackedVector3Array).size()


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 2:
		printerr("Usage: godot --headless --script tools/godot_pack_check.gd -- <plain.glb> <packed.glb>")
		quit(2)
		return
	var a := _load(args[0])
	var b := _load(args[1])
	if a == null or b == null:
		printerr("could not load one of the files")
		quit(1)
		return
	get_root().add_child(a)
	get_root().add_child(b)
	var sa := _surfaces(a)
	var sb := _surfaces(b)
	var tris_a := 0
	var tris_b := 0
	var verts_a := 0
	var verts_b := 0
	var max_pos := 0.0
	var max_nrm := 0.0
	var max_uv := 0.0
	var max_w := 0.0
	var compared := 0
	for i in range(min(sa.size(), sb.size())):
		var aa: Array = sa[i]
		var bb: Array = sb[i]
		var ca := _corner_count(aa)
		var cb := _corner_count(bb)
		tris_a += int(ca / 3)
		tris_b += int(cb / 3)
		verts_a += (aa[Mesh.ARRAY_VERTEX] as PackedVector3Array).size()
		verts_b += (bb[Mesh.ARRAY_VERTEX] as PackedVector3Array).size()
		if ca != cb:
			continue
		var pa: PackedVector3Array = aa[Mesh.ARRAY_VERTEX]
		var pb: PackedVector3Array = bb[Mesh.ARRAY_VERTEX]
		var na = aa[Mesh.ARRAY_NORMAL]
		var nb = bb[Mesh.ARRAY_NORMAL]
		var ua = aa[Mesh.ARRAY_TEX_UV]
		var ub = bb[Mesh.ARRAY_TEX_UV]
		var wa = aa[Mesh.ARRAY_WEIGHTS]
		var wb = bb[Mesh.ARRAY_WEIGHTS]
		for k in range(ca):
			var ia := _corner_index(aa, k)
			var ib := _corner_index(bb, k)
			max_pos = max(max_pos, pa[ia].distance_to(pb[ib]))
			if na != null and nb != null and na.size() > 0 and nb.size() > 0:
				var d: float = clamp(na[ia].normalized().dot(nb[ib].normalized()), -1.0, 1.0)
				max_nrm = max(max_nrm, rad_to_deg(acos(d)))
			if ua != null and ub != null and ua.size() > 0 and ub.size() > 0:
				max_uv = max(max_uv, ua[ia].distance_to(ub[ib]))
			if wa != null and wb != null and wa.size() > 0 and wb.size() > 0:
				var per := int(wa.size() / pa.size())
				for j in range(per):
					max_w = max(max_w, abs(wa[ia * per + j] - wb[ib * per + j]))
			compared += 1
	var result := {
		"surfaces": [sa.size(), sb.size()],
		"triangles": [tris_a, tris_b],
		"vertices": [verts_a, verts_b],
		"corners_compared": compared,
		"max_position_m": max_pos,
		"max_normal_deg": snappedf(max_nrm, 0.001),
		"max_uv": max_uv,
		"max_weight": snappedf(max_w, 0.0001),
	}
	print(JSON.stringify(result))
	a.queue_free()
	b.queue_free()
	quit(0)
