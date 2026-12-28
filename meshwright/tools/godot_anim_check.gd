extends SceneTree
# Plays one glTF animation and prints the named node's world bounds at t=0 and t=1 (metres).
# Usage: godot --headless --script tools/godot_anim_check.gd -- file.glb anim_name node_name
func _find(n: Node, pred: Callable) -> Node:
	if pred.call(n): return n
	for c in n.get_children():
		var r := _find(c, pred)
		if r: return r
	return null
func _gx(n: Node) -> Transform3D:
	var t := Transform3D()
	while n is Node3D:
		t = (n as Node3D).transform * t
		n = n.get_parent()
	return t
func _aabb(n: Node, acc: Array) -> void:
	if n is ImporterMeshInstance3D:
		acc.append(_gx(n) * n.mesh.get_mesh().get_aabb())
	elif n is MeshInstance3D:
		acc.append(_gx(n) * n.get_aabb())
	for c in n.get_children():
		_aabb(c, acc)
func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	var doc := GLTFDocument.new()
	var st := GLTFState.new()
	doc.append_from_file(args[0], st)
	var root: Node3D = doc.generate_scene(st)
	var ap: AnimationPlayer = _find(root, func(n): return n is AnimationPlayer)
	var target: Node = _find(root, func(n): return n.name == args[2])
	var out := {"anims": ap.get_animation_list() if ap else []}
	for t in [0.0, 1.0]:
		if ap:
			ap.play(args[1]); ap.seek(t, true); ap.advance(0.0)
		var acc := []
		_aabb(target, acc)
		var a: AABB = acc[0]
		for b in acc: a = a.merge(b)
		out[str(t)] = [snappedf(a.position.x, 0.001), snappedf(a.position.y, 0.001), snappedf(a.position.z, 0.001), snappedf(a.end.x, 0.001), snappedf(a.end.y, 0.001), snappedf(a.end.z, 0.001)]
	print(JSON.stringify(out))
	quit()
