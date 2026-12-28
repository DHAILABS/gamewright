extends SceneTree

## Headless Godot 4 check for slice 24 (fur, hair and feather cards): loads a GLB with
## `MeshwrightTransparencyExtension` registered and prints, as one JSON line, every material's
## name, transparency mode, cull mode and alpha scissor threshold as Godot imported them, and
## whether the scene has a skeleton and skinned meshes.
##
##   godot --headless --script tools/godot_cards_check.gd -- <model.glb>

const TransExtScript = preload("res://tools/godot/meshwright_transparency.gd")


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_cards_check.gd -- <model.glb>")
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
	var materials: Array = []
	for m in state.get_materials():
		var entry := {"name": String(m.resource_name), "class": m.get_class()}
		if m is BaseMaterial3D:
			var bm := m as BaseMaterial3D
			entry["transparency"] = int(bm.transparency)
			entry["cull_mode"] = int(bm.cull_mode)
			entry["alpha_scissor_threshold"] = bm.alpha_scissor_threshold
			entry["has_albedo_texture"] = bm.albedo_texture != null
		materials.append(entry)
	var skeletons := 0
	var skinned := 0
	var meshes := 0
	var stack: Array = [root]
	while stack.size() > 0:
		var node: Node = stack.pop_back()
		if node is Skeleton3D:
			skeletons += 1
		if node is ImporterMeshInstance3D:
			meshes += 1
			if (node as ImporterMeshInstance3D).skin != null:
				skinned += 1
		elif node is MeshInstance3D:
			meshes += 1
			if (node as MeshInstance3D).skin != null:
				skinned += 1
		for i in range(node.get_child_count()):
			stack.append(node.get_child(i))
	print(JSON.stringify({
		"ok": true,
		"materials": materials,
		"skeletons": skeletons,
		"meshes": meshes,
		"skinned_meshes": skinned,
	}))
	root.free()
	GLTFDocument.unregister_gltf_document_extension(ext)
	quit(0)
