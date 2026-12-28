extends SceneTree
# Slice 33: standard rigs in Godot.
#
#   godot --headless --script tools/godot_rig_check.gd -- <source.glb> [<target.glb> [<clip>]]
#
# 1. Every glb given: its Skeleton3D must carry every bone of Godot's SkeletonProfileHumanoid
#    that Godot marks as required (the jaw, eyes and fingers, which it does not require, are
#    listed under "optional_missing").
# 2. With a target: the source's clip (default "walk") is retargeted onto the target as Godot's
#    profile retargeting does for two skeletons with the same bone names and identity rest
#    rotations: each bone's rotation is copied, the hips' (and root's) position is scaled by the
#    ratio of the two hips' rest heights. The target's feet are then measured over the clip: how far
#    a foot goes under its rest height, how much a planted foot rises and falls, and how steady a
#    planted foot's backward speed is (an in-place walk's treadmill).
# Prints one JSON line; exits 1 if a check fails.

func _load(path: String) -> Node:
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	if doc.append_from_file(path, state) != OK:
		return null
	return doc.generate_scene(state)


func _find(root: Node, cls: String) -> Node:
	var stack: Array = [root]
	while stack.size() > 0:
		var n: Node = stack.pop_back()
		if n.is_class(cls):
			return n
		for i in range(n.get_child_count()):
			stack.append(n.get_child(i))
	return null


func _profile(sk: Skeleton3D) -> Dictionary:
	# Godot marks some profile bones as not required (jaw, eyes, fingers): those are listed apart.
	var prof := SkeletonProfileHumanoid.new()
	var missing: Array[String] = []
	var optional_missing: Array[String] = []
	for i in range(prof.bone_size):
		var bn := String(prof.get_bone_name(i))
		if sk.find_bone(bn) != -1:
			continue
		if prof.is_required(i):
			missing.append(bn)
		else:
			optional_missing.append(bn)
	return {"profile_bones": prof.bone_size, "missing": missing, "optional_missing": optional_missing}


func _global(sk: Skeleton3D, bone: int) -> Transform3D:
	var t := Transform3D(Basis(sk.get_bone_pose_rotation(bone)), sk.get_bone_pose_position(bone))
	var p := sk.get_bone_parent(bone)
	while p != -1:
		t = Transform3D(Basis(sk.get_bone_pose_rotation(p)), sk.get_bone_pose_position(p)) * t
		p = sk.get_bone_parent(p)
	return t


func _retarget(src_root: Node, dst_root: Node, clip: String) -> Dictionary:
	var ssk := _find(src_root, "Skeleton3D") as Skeleton3D
	var dsk := _find(dst_root, "Skeleton3D") as Skeleton3D
	var ap := _find(src_root, "AnimationPlayer") as AnimationPlayer
	if ssk == null or dsk == null or ap == null or not ap.has_animation(clip):
		return {"error": "missing skeleton, player or clip %s" % clip}
	var anim := ap.get_animation(clip)
	var sh := ssk.get_bone_rest(ssk.find_bone("Hips")).origin
	var dh := dsk.get_bone_rest(dsk.find_bone("Hips")).origin
	var scale := dh.y / sh.y
	for b in range(dsk.get_bone_count()):
		dsk.set_bone_pose_rotation(b, dsk.get_bone_rest(b).basis.get_rotation_quaternion())
		dsk.set_bone_pose_position(b, dsk.get_bone_rest(b).origin)
	var feet := ["LeftToes", "RightToes"]
	var rest_y := {}
	for f in feet:
		rest_y[f] = _global(dsk, dsk.find_bone(f)).origin.y
	var samples := 96
	var ys := {"LeftToes": [], "RightToes": []}
	var zs := {"LeftToes": [], "RightToes": []}
	for k in range(samples):
		var t := anim.length * float(k) / float(samples)
		for tr in range(anim.get_track_count()):
			var path := String(anim.track_get_path(tr))
			var bn := path.get_slice(":", 1)
			var b := dsk.find_bone(bn)
			if b == -1:
				continue
			var ty := anim.track_get_type(tr)
			if ty == Animation.TYPE_ROTATION_3D:
				dsk.set_bone_pose_rotation(b, anim.rotation_track_interpolate(tr, t))
			elif ty == Animation.TYPE_POSITION_3D and (bn == "Hips" or bn == "Root"):
				dsk.set_bone_pose_position(b, anim.position_track_interpolate(tr, t) * scale)
		for f in feet:
			var o := _global(dsk, dsk.find_bone(f)).origin
			ys[f].append(o.y)
			zs[f].append(o.z)
	var out := {"clip": clip, "motion_scale": scale, "feet": {}}
	var ok := true
	for f in feet:
		var lo: float = ys[f].min()
		var sink: float = rest_y[f] - lo
		# Planted: samples within 5 mm of the foot's lowest height.
		var planted: Array = []
		for k in range(samples):
			if ys[f][k] - lo < 0.005:
				planted.append(k)
		var spread := 0.0
		var speeds: Array = []
		for k in planted:
			spread = maxf(spread, ys[f][k] - lo)
			var k2: int = (int(k) + 1) % samples
			if planted.has(k2):
				speeds.append((zs[f][k2] - zs[f][k]) * samples / anim.length)
		var mean := 0.0
		for s in speeds:
			mean += s
		mean /= maxf(1.0, speeds.size())
		var dev := 0.0
		for s in speeds:
			dev = maxf(dev, absf(s - mean))
		var share := float(planted.size()) / samples
		out["feet"][f] = {"rest_y": rest_y[f], "lowest_y": lo, "sink_m": sink, "planted_share": share,
			"planted_speed_m_s": mean, "planted_speed_worst_dev": dev}
		if sink > 0.015 or share < 0.3 or (absf(mean) > 0.01 and dev > 0.35 * absf(mean)):
			ok = false
	out["ok"] = ok
	return out


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		printerr("Usage: godot --headless --script tools/godot_rig_check.gd -- <source.glb> [<target.glb> [<clip>]]")
		quit(2)
		return
	var result := {"profiles": {}}
	var ok := true
	var roots: Array = []
	for i in range(mini(2, args.size())):
		var root := _load(args[i])
		if root == null:
			printerr("cannot load %s" % args[i])
			quit(1)
			return
		roots.append(root)
		var sk := _find(root, "Skeleton3D") as Skeleton3D
		var p := _profile(sk)
		result["profiles"][args[i].get_file()] = p
		if p["missing"].size() > 0:
			ok = false
	if roots.size() == 2:
		var clip: String = args[2] if args.size() > 2 else "walk"
		var r := _retarget(roots[0], roots[1], clip)
		result["retarget"] = r
		if not r.get("ok", false):
			ok = false
	result["ok"] = ok
	print(JSON.stringify(result))
	for r in roots:
		r.free()
	quit(0 if ok else 1)
