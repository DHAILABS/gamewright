extends SceneTree

## Offscreen/quick-quit Godot 4 renderer for picture-matching toon GLBs against meshwright.
## Usage:
##   godot --rendering-method gl_compatibility --script tools/godot_toon_render.gd -- \
##       <model.glb> <out.png> <min_x,min_y,min_z> <max_x,max_y,max_z>

const ToonExtScript = preload("res://tools/godot/meshwright_toon.gd")
const StudioEnvRes = preload("res://tools/godot/meshwright_studio.tres")

var _ext: GLTFDocumentExtension = null
var _out_path: String = ""
var _frames_left: int = 4
var _vp: SubViewport = null
var _done: bool = false


func _parse_vec3(csv: String) -> Vector3:
	var parts := csv.split(",")
	return Vector3(float(parts[0]), float(parts[1]), float(parts[2]))


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 4:
		printerr("Usage: godot ... --script tools/godot_toon_render.gd -- <glb> <out.png> <min_csv> <max_csv>")
		quit(2)
		return

	var glb_path := args[0]
	_out_path = args[1]
	var bmin := _parse_vec3(args[2])
	var bmax := _parse_vec3(args[3])

	_ext = ToonExtScript.new()
	GLTFDocument.register_gltf_document_extension(_ext, true)

	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := doc.append_from_file(glb_path, state)
	if err != OK:
		printerr("Failed to load GLB '%s': error %d" % [glb_path, err])
		_cleanup_and_quit(1)
		return

	var model_root := doc.generate_scene(state)
	if model_root == null:
		printerr("GLTFDocument.generate_scene returned null")
		_cleanup_and_quit(1)
		return

	# Convert any ImporterMeshInstance3D nodes into MeshInstance3D so Godot renders them cleanly
	var stack: Array = [model_root]
	while stack.size() > 0:
		var n: Node = stack.pop_back()
		for i in range(n.get_child_count() - 1, -1, -1):
			stack.append(n.get_child(i))
		if n is ImporterMeshInstance3D:
			var imi := n as ImporterMeshInstance3D
			var mi := MeshInstance3D.new()
			mi.name = imi.name
			mi.transform = imi.transform
			if imi.mesh != null:
				mi.mesh = imi.mesh.get_mesh()
			var parent := imi.get_parent()
			if parent != null:
				parent.add_child(mi)
				imi.queue_free()

	# Match meshwright's SceneFrame::from_scene(fov=30 deg, margin=1.12) and front-left 35/30 camera:
	# target = AABB center, radius = max vertex distance from target (surface vertices, excluding outline).
	var target := (bmin + bmax) * 0.5
	var radius_sq := 0.0
	var vstack: Array = [model_root]
	while vstack.size() > 0:
		var node: Node = vstack.pop_back()
		for i in range(node.get_child_count()):
			vstack.append(node.get_child(i))
		if node is MeshInstance3D:
			var mi := node as MeshInstance3D
			var m := mi.mesh
			if m == null:
				continue
			for s in range(m.get_surface_count()):
				var smat := m.surface_get_material(s)
				if smat != null and smat.resource_name == "toon_outline":
					continue
				var arrays := m.surface_get_arrays(s)
				if arrays.size() > Mesh.ARRAY_VERTEX and arrays[Mesh.ARRAY_VERTEX] is PackedVector3Array:
					var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
					for v in verts:
						var d2 := (v - target).length_squared()
						if d2 > radius_sq:
							radius_sq = d2
	var radius := sqrt(radius_sq) if radius_sq > 0.0 else (bmax - bmin).length() * 0.5
	radius = maxf(radius, 0.05)
	var fov_deg := 30.0
	var half_fov := deg_to_rad(fov_deg * 0.5)
	var dist := (radius / sin(half_fov)) * 1.12
	var az := deg_to_rad(35.0)
	var el := deg_to_rad(30.0)
	var offset_dir := Vector3(cos(el) * sin(az), sin(el), cos(el) * cos(az))
	var eye := target + offset_dir * dist

	var vp := SubViewport.new()
	vp.size = Vector2i(768, 768)
	vp.own_world_3d = true
	vp.transparent_bg = false
	vp.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	vp.msaa_3d = Viewport.MSAA_4X
	get_root().add_child(vp)
	_vp = vp

	# Use Slice 8's studio Environment resource with solid neutral studio background and
	# balanced ambient/key levels for Godot's DIFFUSE_TOON (which does not divide by PI).
	var env := StudioEnvRes.duplicate(true) as Environment
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0.79, 0.80, 0.81, 1.0)
	env.ambient_light_sky_contribution = 0.0
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color(0.32, 0.38, 0.50, 1.0)
	env.ambient_light_energy = 0.40
	env.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED
	env.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	env.tonemap_exposure = 1.0
	env.glow_enabled = true
	env.glow_hdr_threshold = 1.15
	env.glow_intensity = 0.55
	var world_env := WorldEnvironment.new()
	world_env.environment = env
	vp.add_child(world_env)

	# Key directional light matching KEY_LIGHT_DIR [0.480, 0.720, 0.501].
	# Godot's DIFFUSE_TOON does not divide diffuse by PI, so 0.26 * PI ~= 0.82 direct lift.
	var key := DirectionalLight3D.new()
	key.light_color = Color(1.0, 0.98, 0.95, 1.0)
	key.light_energy = 0.33
	key.shadow_enabled = true
	var light_dir := Vector3(0.480, 0.720, 0.501).normalized()
	key.look_at_from_position(light_dir * 4.0, Vector3.ZERO, Vector3.UP)
	vp.add_child(key)

	var cam := Camera3D.new()
	cam.fov = fov_deg
	cam.near = maxf(dist * 0.01, 0.01)
	cam.far = dist * 10.0
	cam.current = true
	vp.add_child(cam)
	cam.look_at_from_position(eye, target, Vector3.UP)

	vp.add_child(model_root)


func _process(_delta: float) -> bool:
	if _done:
		return true
	_frames_left -= 1
	if _frames_left > 0:
		return false
	_done = true
	if _vp == null or _vp.get_texture() == null:
		printerr("SubViewport texture unavailable")
		_cleanup_and_quit(1)
		return true
	var img := _vp.get_texture().get_image()
	if img == null or img.is_empty():
		printerr("Captured image is empty")
		_cleanup_and_quit(1)
		return true
	var err := img.save_png(_out_path)
	if err != OK:
		printerr("Failed to save PNG to '%s': error %d" % [_out_path, err])
		_cleanup_and_quit(1)
		return true
	print(JSON.stringify({"ok": true, "path": _out_path, "width": img.get_width(), "height": img.get_height()}))
	_cleanup_and_quit(0)
	return true


func _cleanup_and_quit(code: int) -> void:
	if _ext != null:
		GLTFDocument.unregister_gltf_document_extension(_ext)
		_ext = null
	quit(code)
