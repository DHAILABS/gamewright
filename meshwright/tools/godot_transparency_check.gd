extends SceneTree

## Headless Godot 4 check for slice 11b: loads a GLB with `MeshwrightTransparencyExtension`
## registered and prints, as one JSON line, every geometry node's name, class, sorting offset,
## and its surfaces' transparency modes.

const TransExtScript = preload("res://tools/godot/meshwright_transparency.gd")


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_transparency_check.gd -- <model.glb>")
		quit(2)
		return
	var ext: GLTFDocumentExtension = TransExtScript.new()
	GLTFDocument.register_gltf_document_extension(ext, true)
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := doc.append_from_file(args[0], state)
	if err != OK:
		printerr("Failed to load GLB '%s': error %d" % [args[0], err])
		GLTFDocument.unregister_gltf_document_extension(ext)
		quit(1)
		return
	var root := doc.generate_scene(state)
	# As the editor's scene importer does: importer meshes become MeshInstance3D nodes, keeping
	# their metadata. Then apply the sorting offsets to the final nodes.
	var to_convert: Array = []
	var walk: Array = [root]
	while walk.size() > 0:
		var n: Node = walk.pop_back()
		if n is ImporterMeshInstance3D:
			to_convert.append(n)
		for i in range(n.get_child_count()):
			walk.append(n.get_child(i))
	for n in to_convert:
		var imi := n as ImporterMeshInstance3D
		var mi := MeshInstance3D.new()
		var keep_name := imi.name
		mi.transform = imi.transform
		if imi.mesh != null:
			mi.mesh = imi.mesh.get_mesh()
		for key in imi.get_meta_list():
			mi.set_meta(key, imi.get_meta(key))
		var parent := imi.get_parent()
		var idx := imi.get_index()
		parent.add_child(mi)
		parent.move_child(mi, idx)
		for c in imi.get_children():
			imi.remove_child(c)
			mi.add_child(c)
		parent.remove_child(imi)
		imi.free()
		mi.name = keep_name
	TransExtScript.apply_sorting_offsets(root)
	var nodes_out: Array = []
	var stack: Array = [root]
	while stack.size() > 0:
		var node: Node = stack.pop_back()
		if node is GeometryInstance3D or node is ImporterMeshInstance3D:
			var entry := {
				"name": String(node.name),
				"class": node.get_class(),
				"sorting_offset": (node as GeometryInstance3D).sorting_offset if node is GeometryInstance3D else null,
				"meta": node.get_meta("meshwright_sorting_offset") if node.has_meta("meshwright_sorting_offset") else null,
				"transparency": [],
			}
			if node is MeshInstance3D and (node as MeshInstance3D).mesh != null:
				var mesh: Mesh = (node as MeshInstance3D).mesh
				for s in range(mesh.get_surface_count()):
					var mat := mesh.surface_get_material(s)
					if mat is BaseMaterial3D:
						entry["transparency"].append(int((mat as BaseMaterial3D).transparency))
			nodes_out.append(entry)
		for i in range(node.get_child_count()):
			stack.append(node.get_child(i))
	print(JSON.stringify({"ok": true, "nodes": nodes_out}))
	root.free()
	GLTFDocument.unregister_gltf_document_extension(ext)
	quit(0)
