extends SceneTree

# Slice 74 (F4): headless Godot 4 verification of additive face clips (`walk + smile + blink`,
# plus `talk` and `look_around`).
#
# Usage:
#   godot --headless --script tools/godot_face_clips_check.gd -- <model.glb> <out.json>

func _find_by_class(root: Node, cls: String) -> Node:
	var stack: Array = [root]
	while stack.size() > 0:
		var n: Node = stack.pop_back()
		if n.is_class(cls):
			return n
		for i in range(n.get_child_count() - 1, -1, -1):
			stack.append(n.get_child(i))
	return null


func _convert_importer_meshes(root: Node) -> void:
	var to_convert: Array = []
	var stack: Array = [root]
	while stack.size() > 0:
		var n: Node = stack.pop_back()
		if n is ImporterMeshInstance3D:
			to_convert.append(n)
		for i in range(n.get_child_count() - 1, -1, -1):
			stack.append(n.get_child(i))
	for imp_node in to_convert:
		var imp := imp_node as ImporterMeshInstance3D
		var parent := imp.get_parent()
		if parent == null or imp.mesh == null:
			continue
		var mi := MeshInstance3D.new()
		var orig_name := String(imp.name)
		mi.transform = imp.transform
		mi.mesh = imp.mesh.get_mesh()
		mi.skin = imp.skin
		mi.skeleton = imp.skeleton_path
		parent.remove_child(imp)
		imp.free()
		mi.name = orig_name
		parent.add_child(mi)


func _find_body_mesh(root: Node) -> Node:
	var stack: Array = [root]
	var fallback: Node = null
	while stack.size() > 0:
		var n: Node = stack.pop_back()
		if n is MeshInstance3D:
			var mi := n as MeshInstance3D
			if mi.find_blend_shape_by_name("happy") >= 0:
				return mi
			if fallback == null:
				fallback = mi
		for i in range(n.get_child_count() - 1, -1, -1):
			stack.append(n.get_child(i))
	return fallback


func _find_blink_peak_time(anim: Animation) -> float:
	var best_t := 0.5
	var best_v := -1.0
	for ti in range(anim.get_track_count()):
		var p := String(anim.track_get_path(ti))
		if p.ends_with(":blink") or p.ends_with("/blink"):
			for ki in range(anim.track_get_key_count(ti)):
				var v := float(anim.track_get_key_value(ti, ki))
				if v > best_v:
					best_v = v
					best_t = anim.track_get_key_time(ti, ki)
	return best_t


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 2:
		printerr("Usage: godot --headless --script tools/godot_face_clips_check.gd -- <model.glb> <out.json>")
		quit(2)
		return

	var glb_path := args[0]
	var out_path := args[1]

	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := doc.append_from_file(glb_path, state)
	if err != OK:
		printerr("Failed to load GLB '%s': %d" % [glb_path, err])
		quit(1)
		return

	var scene_root := doc.generate_scene(state)
	if scene_root == null:
		printerr("generate_scene returned null")
		quit(1)
		return
	_convert_importer_meshes(scene_root)
	get_root().add_child(scene_root)

	var ap := _find_by_class(scene_root, "AnimationPlayer") as AnimationPlayer
	var sk := _find_by_class(scene_root, "Skeleton3D") as Skeleton3D
	var body := _find_body_mesh(scene_root) as MeshInstance3D
	if ap == null or sk == null or body == null:
		printerr("Missing node: ap=%s sk=%s body=%s" % [ap != null, sk != null, body != null])
		quit(1)
		return

	var anim_list: Array = []
	for an in ap.get_animation_list():
		anim_list.append(String(an))

	# Audit per-clip track disjointness (walk has 0 blend_shapes and 0 face bones; smile/blink have 0 bones)
	var track_audit := {}
	for an in anim_list:
		var a := ap.get_animation(an)
		var bone_tracks: Array = []
		var bs_tracks: Array = []
		for ti in range(a.get_track_count()):
			var tp := String(a.track_get_path(ti))
			var ty := a.track_get_type(ti)
			if ty == Animation.TYPE_BLEND_SHAPE or tp.contains("blend_shapes/"):
				bs_tracks.append(tp)
			elif ty == Animation.TYPE_ROTATION_3D or ty == Animation.TYPE_POSITION_3D:
				bone_tracks.append(tp.get_slice(":", 1))
		track_audit[an] = {"bones": bone_tracks, "blend_shapes": bs_tracks, "length": a.length}

	# Build a Godot 4 AnimationTree with AnimationNodeBlendTree + AnimationNodeAdd2 playing
	# `walk + smile + blink` simultaneously!
	var blink_anim := ap.get_animation("blink")
	var blink_peak_t := _find_blink_peak_time(blink_anim)
	var smile_anim := ap.get_animation("smile")
	var smile_peak_t := smile_anim.length * 0.5
	var walk_anim := ap.get_animation("walk")
	var walk_stride_t := 0.0

	var tree := AnimationTree.new()
	var bt := AnimationNodeBlendTree.new()
	var n_walk := AnimationNodeAnimation.new()
	n_walk.animation = "walk"
	var n_smile := AnimationNodeAnimation.new()
	n_smile.animation = "smile"
	var n_blink := AnimationNodeAnimation.new()
	n_blink.animation = "blink"
	var s_walk := AnimationNodeTimeSeek.new()
	var s_smile := AnimationNodeTimeSeek.new()
	var s_blink := AnimationNodeTimeSeek.new()
	var add_smile := AnimationNodeAdd2.new()
	var add_blink := AnimationNodeAdd2.new()

	bt.add_node("walk", n_walk)
	bt.add_node("smile", n_smile)
	bt.add_node("blink", n_blink)
	bt.add_node("seek_walk", s_walk)
	bt.add_node("seek_smile", s_smile)
	bt.add_node("seek_blink", s_blink)
	bt.add_node("add_smile", add_smile)
	bt.add_node("add_blink", add_blink)

	bt.connect_node("seek_walk", 0, "walk")
	bt.connect_node("seek_smile", 0, "smile")
	bt.connect_node("seek_blink", 0, "blink")
	bt.connect_node("add_smile", 0, "seek_walk")
	bt.connect_node("add_smile", 1, "seek_smile")
	bt.connect_node("add_blink", 0, "add_smile")
	bt.connect_node("add_blink", 1, "seek_blink")
	bt.connect_node("output", 0, "add_blink")

	tree.tree_root = bt
	tree.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
	scene_root.add_child(tree)
	tree.root_node = tree.get_path_to(ap.get_node(ap.root_node))
	for lib_name in ap.get_animation_library_list():
		tree.add_animation_library(lib_name, ap.get_animation_library(lib_name))
	tree.active = true
	tree.advance(0.0)
	tree.set("parameters/add_smile/add_amount", 1.0)
	tree.set("parameters/add_blink/add_amount", 1.0)
	tree.set("parameters/seek_walk/seek_request", walk_stride_t)
	tree.set("parameters/seek_smile/seek_request", smile_peak_t)
	tree.set("parameters/seek_blink/seek_request", blink_peak_t)
	tree.advance(0.001)

	# Measure simultaneously active leg stride, `happy` blend shape, and `blink` blend shape!
	var l_leg_bi := sk.find_bone("LeftUpperLeg")
	var r_leg_bi := sk.find_bone("RightUpperLeg")
	var l_leg_deg := rad_to_deg(sk.get_bone_pose_rotation(l_leg_bi).get_angle()) if l_leg_bi >= 0 else 0.0
	var r_leg_deg := rad_to_deg(sk.get_bone_pose_rotation(r_leg_bi).get_angle()) if r_leg_bi >= 0 else 0.0

	var happy_idx := body.find_blend_shape_by_name("happy")
	var blink_idx := body.find_blend_shape_by_name("blink")
	var happy_w := body.get_blend_shape_value(happy_idx) if happy_idx >= 0 else -1.0
	var blink_w := body.get_blend_shape_value(blink_idx) if blink_idx >= 0 else -1.0

	# Also verify `talk` drives Jaw + aa..oh and `look_around` drives LeftEye/RightEye + lid follow
	tree.active = false
	var talk_max_jaw_deg := 0.0
	var talk_vowel_peaks := {}
	if ap.has_animation("talk"):
		var ta := ap.get_animation("talk")
		var jaw_bi := sk.find_bone("Jaw")
		for k in range(32):
			var tt := ta.length * float(k) / 32.0
			ap.play("talk")
			ap.seek(tt, true)
			ap.advance(0.0)
			if jaw_bi >= 0:
				talk_max_jaw_deg = maxf(talk_max_jaw_deg, rad_to_deg(sk.get_bone_pose_rotation(jaw_bi).get_angle()))
			for vn in ["aa", "ih", "ou", "ee", "oh"]:
				var vi := body.find_blend_shape_by_name(vn)
				if vi >= 0:
					talk_vowel_peaks[vn] = maxf(float(talk_vowel_peaks.get(vn, 0.0)), body.get_blend_shape_value(vi))

	var look_max_eye_deg := 0.0
	var look_max_lid_follow := 0.0
	if ap.has_animation("look_around"):
		var la := ap.get_animation("look_around")
		var le_bi := sk.find_bone("LeftEye")
		var bl_idx := body.find_blend_shape_by_name("blinkLeft")
		for k in range(40):
			var tt := la.length * float(k) / 40.0
			ap.play("look_around")
			ap.seek(tt, true)
			ap.advance(0.0)
			if le_bi >= 0:
				look_max_eye_deg = maxf(look_max_eye_deg, rad_to_deg(sk.get_bone_pose_rotation(le_bi).get_angle()))
			if bl_idx >= 0:
				look_max_lid_follow = maxf(look_max_lid_follow, body.get_blend_shape_value(bl_idx))

	var result := {
		"ok": true,
		"animations": anim_list,
		"track_audit": track_audit,
		"additive_walk_smile_blink": {
			"walk_stride_t": walk_stride_t,
			"smile_peak_t": smile_peak_t,
			"blink_peak_t": blink_peak_t,
			"left_leg_deg": l_leg_deg,
			"right_leg_deg": r_leg_deg,
			"happy_weight": happy_w,
			"blink_weight": blink_w,
		},
		"talk": {
			"max_jaw_deg": talk_max_jaw_deg,
			"vowel_peaks": talk_vowel_peaks,
		},
		"look_around": {
			"max_eye_deg": look_max_eye_deg,
			"max_lid_follow": look_max_lid_follow,
		},
	}

	var f := FileAccess.open(out_path, FileAccess.WRITE)
	f.store_string(JSON.stringify(result))
	f.close()
	print(JSON.stringify({"ok": true, "happy": happy_w, "blink": blink_w, "leg_deg": maxf(l_leg_deg, r_leg_deg)}))
	quit(0)
