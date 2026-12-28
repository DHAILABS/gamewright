class_name MeshwrightTransparencyExtension
extends GLTFDocumentExtension

## Maps meshwright's `extras.meshwright.sorting_offset` (written on the glTF nodes of transparent
## parts that sit inside other transparent parts: a liquid in a vessel, a flame in a chimney)
## onto `GeometryInstance3D.sorting_offset`, so Godot draws them before the glass around them
## from every view. Godot sorts transparent objects whole by distance; without this hint a
## liquid and the vessel around it, whose centres nearly coincide, can swap order as the camera
## moves. Register once before loading (see tools/godot/README.md).

const META_KEY := "meshwright_sorting_offset"


func _sorting_offset(gltf_node_json: Dictionary) -> Variant:
	var extras = gltf_node_json.get("extras")
	if typeof(extras) != TYPE_DICTIONARY:
		return null
	var mw = extras.get("meshwright")
	if typeof(mw) != TYPE_DICTIONARY or not mw.has("sorting_offset"):
		return null
	return float(mw["sorting_offset"])


func _import_node(_state: GLTFState, _gltf_node: GLTFNode, json: Dictionary, node: Node) -> Error:
	var off = _sorting_offset(json)
	if off == null:
		return OK
	node.set_meta(META_KEY, off)
	if node is GeometryInstance3D:
		(node as GeometryInstance3D).sorting_offset = off
	return OK


func _import_post_parse(state: GLTFState) -> Error:
	apply_strand_materials(state)
	return OK


func _import_post(_state: GLTFState, root: Node) -> Error:
	apply_sorting_offsets(root)
	return OK


## Slice 24: fur, hair and feather cards made with `alpha="blend"` carry
## `extras.meshwright_strands = "blend"` on their material. Godot imports glTF BLEND as plain
## alpha, which sorts whole meshes and lets far strands draw over near ones; a depth pre-pass
## keeps the nearest strands in front. Alpha-tested ("mask") cards need nothing: Godot imports
## MASK as alpha scissor and doubleSided as no culling.
static func apply_strand_materials(state: GLTFState) -> void:
	var mats_json = state.json.get("materials", [])
	var mats := state.get_materials()
	for i in range(min(mats_json.size(), mats.size())):
		var extras = mats_json[i].get("extras")
		if typeof(extras) != TYPE_DICTIONARY or extras.get("meshwright_strands") != "blend":
			continue
		var m = mats[i]
		if m is BaseMaterial3D:
			(m as BaseMaterial3D).transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS
			(m as BaseMaterial3D).cull_mode = BaseMaterial3D.CULL_DISABLED


## Set `sorting_offset` on every GeometryInstance3D under `root` that carries the meta (or
## Godot's own imported `extras` meta). Runtime `GLTFDocument.generate_scene` returns
## ImporterMeshInstance3D nodes; call this again after turning them into MeshInstance3D nodes
## (the editor's scene importer keeps node metadata when it does so).
static func apply_sorting_offsets(root: Node) -> void:
	var stack: Array = [root]
	while stack.size() > 0:
		var node: Node = stack.pop_back()
		if node is GeometryInstance3D:
			var off = null
			if node.has_meta(META_KEY):
				off = node.get_meta(META_KEY)
			elif node.has_meta("extras"):
				var extras = node.get_meta("extras")
				if typeof(extras) == TYPE_DICTIONARY and typeof(extras.get("meshwright")) == TYPE_DICTIONARY:
					off = extras["meshwright"].get("sorting_offset")
			if off != null:
				(node as GeometryInstance3D).sorting_offset = float(off)
		for i in range(node.get_child_count()):
			stack.append(node.get_child(i))
