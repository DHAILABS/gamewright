extends SceneTree

## Films a set of glTF models along a camera path in Godot 4, using Movie Maker mode.
##
## Run with this folder as the Godot project:
##   godot --path tools/godot_film --resolution 1920x1080 --write-movie /abs/out/frame.png --fixed-fps 30 \
##       --script res://film.gd -- /abs/path/to/film.json
## or use tools/godot_film/film.sh, which also joins the frames into an mp4 with ffmpeg.
##
## The manifest (paths relative to its own folder) is described in tools/godot_film/README.md.


var _fps := 30
var _duration := 10.0
var _frame := -1
var _cam: Camera3D
var _cam_keys: Array = []
var _anims: Array = []      # {player, clip, start, speed, length, loop}
var _fx := {}               # node instance id -> {node, xform0, rot, move, scale}
var _models := {}           # name -> holder Node3D
var _lights: Array = []     # {light, keys}
var _env: Environment
var _sky_mat: ProceduralSkyMaterial
var _sun: DirectionalLight3D
var _env_keys: Array = []   # sorted [{t, ...values}]
var _ground: MeshInstance3D
var _ground_vis: Array = []
var _base_dir := ""
var _world: Node3D
var _ok := true


func _v3(a, d := Vector3.ZERO) -> Vector3:
	if a == null:
		return d
	if typeof(a) == TYPE_ARRAY and a.size() == 3:
		return Vector3(float(a[0]), float(a[1]), float(a[2]))
	return d


func _col(a, d: Color) -> Color:
	if a == null:
		return d
	if typeof(a) == TYPE_STRING:
		return Color.html(a)
	if typeof(a) == TYPE_ARRAY:
		return Color(float(a[0]), float(a[1]), float(a[2]))
	return d


func _fail(msg: String) -> void:
	printerr("film: " + msg)
	_ok = false
	quit(1)


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 1:
		_fail("usage: godot --path tools/godot_film --write-movie /abs/frame.png --fixed-fps 30 --script res://film.gd -- film.json")
		return
	var path: String = args[0]
	_base_dir = path.get_base_dir()
	var f := FileAccess.open(path, FileAccess.READ)
	if f == null:
		_fail("cannot read " + path)
		return
	var man = JSON.parse_string(f.get_as_text())
	if typeof(man) != TYPE_DICTIONARY:
		_fail("the manifest is not a JSON object")
		return
	_fps = int(man.get("fps", 30))
	_duration = float(man.get("duration", 10.0))
	# meshwright's toon extension lives beside this project, in tools/godot/.
	var toon_path := ProjectSettings.globalize_path("res://").path_join("../godot/meshwright_toon.gd").simplify_path()
	var toon_script = load(toon_path)
	if toon_script != null:
		GLTFDocument.register_gltf_document_extension(toon_script.new(), true)
	else:
		printerr("film: toon extension not found at %s; toon materials load as plain PBR" % toon_path)

	_world = Node3D.new()
	_world.name = "World"
	root.add_child(_world)
	var e: Dictionary = man.get("environment", {})
	_build_environment(e)
	if e.has("ground_plane"):
		_build_ground(e["ground_plane"])
	_env_keys = man.get("environment_keys", [])
	_env_keys.sort_custom(func(a, b): return float(a["t"]) < float(b["t"]))
	for m in man.get("models", []):
		_load_model(m)
		if not _ok:
			return
	for o in man.get("material_overrides", []):
		_override_material(o)
		if not _ok:
			return
	for l in man.get("lights", []):
		_add_light(l)
	_cam = Camera3D.new()
	_world.add_child(_cam)
	var c: Dictionary = man.get("camera", {})
	_cam.fov = float(c.get("fov", 50.0))
	_cam.near = float(c.get("near", 0.05))
	_cam.far = float(c.get("far", 3000.0))
	_cam.current = true
	_cam_keys = c.get("keys", [])
	if _cam_keys.is_empty():
		_fail("camera.keys is empty")
		return
	_cam_keys.sort_custom(func(a, b): return float(a["t"]) < float(b["t"]))
	for a in man.get("animations", []):
		_setup_anim(a)
	for r in man.get("rotations", []):
		_setup_rot(r)
	for mv in man.get("moves", []):
		_setup_move(mv)
	if _ok:
		_apply(0.0)


func _process(_delta: float) -> bool:
	if not _ok:
		return true
	_frame += 1
	var t := _frame / float(_fps)
	if t > _duration + 0.5 / _fps:
		return true
	_apply(t)
	return false


# --- scene ------------------------------------------------------------------

func _build_environment(e: Dictionary) -> void:
	_env = Environment.new()
	_sky_mat = ProceduralSkyMaterial.new()
	_sky_mat.sky_top_color = _col(e.get("sky_top"), Color(0.32, 0.52, 0.82))
	_sky_mat.sky_horizon_color = _col(e.get("sky_horizon"), Color(0.75, 0.82, 0.9))
	_sky_mat.ground_horizon_color = _sky_mat.sky_horizon_color
	_sky_mat.ground_bottom_color = _col(e.get("ground"), Color(0.25, 0.27, 0.25))
	var sky := Sky.new()
	sky.sky_material = _sky_mat
	_env.background_mode = Environment.BG_SKY
	_env.sky = sky
	_env.ambient_light_source = Environment.AMBIENT_SOURCE_SKY
	_env.ambient_light_energy = float(e.get("ambient", 1.0))
	_env.reflected_light_source = Environment.REFLECTION_SOURCE_SKY
	_env.tonemap_mode = Environment.TONE_MAPPER_AGX if e.get("tonemap", "agx") == "agx" else Environment.TONE_MAPPER_FILMIC
	_env.tonemap_exposure = float(e.get("exposure", 1.0))
	_env.ssao_enabled = bool(e.get("ssao", true))
	_env.ssil_enabled = bool(e.get("ssil", false))
	_env.sdfgi_enabled = bool(e.get("sdfgi", false))
	_env.glow_enabled = bool(e.get("glow", true))
	_env.glow_intensity = float(e.get("glow_intensity", 0.4))
	var fog: Dictionary = e.get("fog", {})
	_env.fog_enabled = not fog.is_empty()
	_env.fog_light_color = _col(fog.get("color"), _sky_mat.sky_horizon_color)
	_env.fog_density = float(fog.get("density", 0.0))
	_env.fog_aerial_perspective = float(fog.get("aerial", 0.5))
	# Height fog: thicker below fog.height (metres), by height_density; hides a ground plane's far edge
	# from a high camera while a summit stays clear.
	_env.fog_height = float(fog.get("height", 0.0))
	_env.fog_height_density = float(fog.get("height_density", 0.0))
	_env.fog_sky_affect = float(fog.get("sky_affect", 1.0))
	var we := WorldEnvironment.new()
	we.environment = _env
	_world.add_child(we)

	_sun = DirectionalLight3D.new()
	var sd := _v3(e.get("sun_dir"), Vector3(-0.48, -0.72, -0.5)).normalized()
	var up := Vector3.UP if absf(sd.dot(Vector3.UP)) < 0.99 else Vector3.FORWARD
	_sun.transform = Transform3D(Basis.looking_at(sd, up), Vector3.ZERO)
	_sun.light_color = _col(e.get("sun_color"), Color(1.0, 0.95, 0.86))
	_sun.light_energy = float(e.get("sun_energy", 1.2))
	_sun.shadow_enabled = bool(e.get("shadows", true))
	_sun.directional_shadow_max_distance = float(e.get("shadow_distance", 120.0))
	_sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS
	_world.add_child(_sun)


func _build_ground(g: Dictionary) -> void:
	var mi := MeshInstance3D.new()
	mi.name = "ground_plane"
	var pm := PlaneMesh.new()
	var size := float(g.get("size", 2000.0))
	pm.size = Vector2(size, size)
	mi.mesh = pm
	var mat := StandardMaterial3D.new()
	mat.albedo_color = _col(g.get("color"), Color(0.43, 0.56, 0.32))
	mat.roughness = float(g.get("roughness", 0.95))
	mi.material_override = mat
	mi.position = _v3(g.get("center"), Vector3.ZERO) + Vector3(0, float(g.get("y", -0.01)), 0)
	_world.add_child(mi)
	_ground = mi
	_ground_vis = g.get("visible_keys", [])
	_ground_vis.sort_custom(func(a, b): return float(a[0]) < float(b[0]))


func _add_light(l: Dictionary) -> void:
	var kind: String = l.get("type", "omni")
	var light: Light3D
	if kind == "spot":
		var sp := SpotLight3D.new()
		sp.spot_range = float(l.get("range", 10.0))
		sp.spot_angle = float(l.get("angle", 45.0))
		light = sp
	else:
		var om := OmniLight3D.new()
		om.omni_range = float(l.get("range", 10.0))
		light = om
	light.light_color = _col(l.get("color"), Color(1.0, 0.85, 0.65))
	light.light_energy = float(l.get("energy", 1.0))
	light.shadow_enabled = bool(l.get("shadows", false))
	_world.add_child(light)
	var pos := _v3(l.get("position"))
	if l.has("look_at") and kind == "spot":
		var fwd := _v3(l["look_at"]) - pos
		var up := Vector3.UP if absf(fwd.normalized().dot(Vector3.UP)) < 0.99 else Vector3.FORWARD
		light.transform = Transform3D(Basis.looking_at(fwd, up), pos)
	else:
		light.position = pos
	var keys: Array = l.get("energy_keys", [])
	keys.sort_custom(func(a, b): return float(a[0]) < float(b[0]))
	_lights.append({"light": light, "keys": keys})


func _fix_importer_meshes(root_node: Node) -> void:
	var stack: Array = [root_node]
	while stack.size() > 0:
		var n: Node = stack.pop_back()
		for i in range(n.get_child_count() - 1, -1, -1):
			stack.append(n.get_child(i))
		if n is ImporterMeshInstance3D:
			var imi := n as ImporterMeshInstance3D
			var mi := MeshInstance3D.new()
			mi.name = imi.name
			mi.transform = imi.transform
			mi.skeleton = imi.skeleton_path
			mi.skin = imi.skin
			if imi.mesh != null:
				mi.mesh = imi.mesh.get_mesh()
			var parent := imi.get_parent()
			if parent != null:
				parent.add_child(mi)
				mi.owner = imi.owner
				parent.remove_child(imi)
				imi.free()


func _load_model(m: Dictionary) -> void:
	var p: String = m.get("glb", "")
	if not p.is_absolute_path():
		p = _base_dir.path_join(p)
	var doc := GLTFDocument.new()
	var st := GLTFState.new()
	st.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := doc.append_from_file(p, st)
	if err != OK:
		_fail("cannot load %s (error %d)" % [p, err])
		return
	var scene := doc.generate_scene(st)
	if scene == null:
		_fail("no scene in " + p)
		return
	_fix_importer_meshes(scene)
	var holder := Node3D.new()
	holder.name = String(m.get("name", p.get_file().get_basename()))
	_world.add_child(holder)
	holder.add_child(scene)
	holder.position = _v3(m.get("position"))
	holder.rotation_degrees = _v3(m.get("rotation_deg"))
	var s = m.get("scale", 1.0)
	holder.scale = _v3(s, Vector3.ONE) if typeof(s) == TYPE_ARRAY else Vector3.ONE * float(s)
	_models[holder.name] = holder


## Changes a named glTF material of one model (all models with "model": "*"): roughness, metallic, colour,
## emission. For a flat-style glb, whose materials are all rough, water can be made glossy here.
func _override_material(o: Dictionary) -> void:
	var want: String = o.get("material", "")
	var targets: Array = []
	if o.get("model", "*") == "*":
		targets = _models.values()
	elif _models.has(o["model"]):
		targets = [_models[o["model"]]]
	else:
		_fail("material override names an unknown model: %s" % o.get("model", ""))
		return
	var done := {}
	var hits := 0
	for holder in targets:
		var stack: Array = [holder]
		while stack.size() > 0:
			var n: Node = stack.pop_back()
			for ch in n.get_children():
				stack.append(ch)
			if not (n is MeshInstance3D) or n.mesh == null:
				continue
			var mi := n as MeshInstance3D
			for i in range(mi.mesh.get_surface_count()):
				var mat := mi.mesh.surface_get_material(i)
				if mat == null or mat.resource_name != want or not (mat is BaseMaterial3D):
					continue
				if not done.has(mat):
					var dup := mat.duplicate() as BaseMaterial3D
					if o.has("roughness"):
						dup.roughness = float(o["roughness"])
						dup.roughness_texture = null
					if o.has("metallic"):
						dup.metallic = float(o["metallic"])
					if o.has("specular"):
						dup.metallic_specular = float(o["specular"])
					if o.has("color"):
						dup.albedo_color = _col(o["color"], dup.albedo_color)
					if o.has("emission"):
						dup.emission_enabled = true
						dup.emission = _col(o["emission"], Color.BLACK)
						dup.emission_energy_multiplier = float(o.get("emission_energy", 1.0))
					done[mat] = dup
				mi.set_surface_override_material(i, done[mat])
				hits += 1
	if hits == 0:
		printerr("film: material override found no material named %s" % want)


func _find_player(n: Node) -> AnimationPlayer:
	if n is AnimationPlayer:
		return n
	for ch in n.get_children():
		var r := _find_player(ch)
		if r != null:
			return r
	return null


func _setup_anim(a: Dictionary) -> void:
	var holder: Node3D = _models.get(a.get("model", ""))
	if holder == null:
		_fail("animation names an unknown model: %s" % a.get("model", ""))
		return
	var player := _find_player(holder)
	if player == null:
		_fail("model %s has no animations" % holder.name)
		return
	var clip: String = a.get("clip", "")
	if not player.has_animation(clip):
		_fail("model %s has no clip %s (it has %s)" % [holder.name, clip, player.get_animation_list()])
		return
	player.active = true
	player.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
	player.play(clip)
	player.pause()
	_anims.append({"player": player, "clip": clip, "start": float(a.get("start", 0.0)),
		"speed": float(a.get("speed", 1.0)), "length": player.get_animation(clip).length,
		"loop": bool(a.get("loop", false))})


func _find_node(n: Node, name: String) -> Node3D:
	if n is Node3D and String(n.name) == name:
		return n
	for ch in n.get_children():
		var r := _find_node(ch, name)
		if r != null:
			return r
	return null


## The node a rotation or move acts on: a named node inside a model, or the model itself without "node".
func _target(r: Dictionary, what: String) -> Node3D:
	var holder: Node3D = _models.get(r.get("model", ""))
	if holder == null:
		_fail("%s names an unknown model: %s" % [what, r.get("model", "")])
		return null
	if not r.has("node"):
		return holder
	var node := _find_node(holder, r["node"])
	if node == null:
		_fail("model %s has no node %s" % [holder.name, r["node"]])
	return node


func _fx_for(node: Node3D) -> Dictionary:
	var id := node.get_instance_id()
	if not _fx.has(id):
		_fx[id] = {"node": node, "xform0": node.transform, "rot": null, "move": null, "scale": null, "visible": null}
	return _fx[id]


func _setup_rot(r: Dictionary) -> void:
	var node := _target(r, "rotation")
	if node == null:
		return
	var keys: Array = r.get("keys", [])
	keys.sort_custom(func(a, b): return float(a[0]) < float(b[0]))
	var fx := _fx_for(node)
	# meshwright writes a part's vertices in asset space with the node at the origin, so a turn needs a pivot
	# (a point in the node's parent frame, which is the asset's own frame for meshwright's parts).
	fx["rot"] = {"axis": _v3(r.get("axis"), Vector3.RIGHT).normalized(),
		"pivot": _v3(r.get("pivot"), node.transform.origin), "keys": keys}


func _setup_move(m: Dictionary) -> void:
	var node := _target(m, "move")
	if node == null:
		return
	var fx := _fx_for(node)
	var keys: Array = m.get("keys", [])
	keys.sort_custom(func(a, b): return float(a[0]) < float(b[0]))
	if not keys.is_empty():
		fx["move"] = keys
	var sk: Array = m.get("scale_keys", [])
	sk.sort_custom(func(a, b): return float(a[0]) < float(b[0]))
	if not sk.is_empty():
		fx["scale"] = {"keys": sk, "pivot": _v3(m.get("pivot"), node.transform.origin)}
	var vk: Array = m.get("visible_keys", [])
	vk.sort_custom(func(a, b): return float(a[0]) < float(b[0]))
	if not vk.is_empty():
		fx["visible"] = vk


# --- time -------------------------------------------------------------------

func _cr(p0: Vector3, p1: Vector3, p2: Vector3, p3: Vector3, u: float) -> Vector3:
	var u2 := u * u
	var u3 := u2 * u
	return 0.5 * ((2.0 * p1) + (-p0 + p2) * u + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u3)


## Keys [[t, value], ...] with smooth steps between them; value a number.
func _step_num(keys: Array, t: float) -> float:
	if t <= float(keys[0][0]):
		return float(keys[0][1])
	var n := keys.size()
	if t >= float(keys[n - 1][0]):
		return float(keys[n - 1][1])
	for j in range(n - 1):
		var t0 := float(keys[j][0])
		var t1 := float(keys[j + 1][0])
		if t >= t0 and t <= t1:
			var u := (t - t0) / maxf(t1 - t0, 1e-6)
			u = u * u * (3.0 - 2.0 * u)
			return lerpf(float(keys[j][1]), float(keys[j + 1][1]), u)
	return float(keys[n - 1][1])


## Keys [[t, [x, y, z]], ...] along a Catmull-Rom curve through the points.
func _curve_v3(keys: Array, t: float) -> Vector3:
	var n := keys.size()
	if n == 1 or t <= float(keys[0][0]):
		return _v3(keys[0][1])
	if t >= float(keys[n - 1][0]):
		return _v3(keys[n - 1][1])
	var i := 0
	while i < n - 2 and t > float(keys[i + 1][0]):
		i += 1
	var u := (t - float(keys[i][0])) / maxf(float(keys[i + 1][0]) - float(keys[i][0]), 1e-6)
	return _cr(_v3(keys[max(i - 1, 0)][1]), _v3(keys[i][1]), _v3(keys[i + 1][1]), _v3(keys[min(i + 2, n - 1)][1]), u)


func _cam_at(t: float) -> Array:
	var n := _cam_keys.size()
	if n == 1 or t <= float(_cam_keys[0]["t"]):
		var k0: Dictionary = _cam_keys[0]
		return [_v3(k0["position"]), _v3(k0["look_at"]), float(k0.get("fov", _cam.fov))]
	if t >= float(_cam_keys[n - 1]["t"]):
		var kn: Dictionary = _cam_keys[n - 1]
		return [_v3(kn["position"]), _v3(kn["look_at"]), float(kn.get("fov", _cam.fov))]
	var i := 0
	while i < n - 2 and t > float(_cam_keys[i + 1]["t"]):
		i += 1
	var k1: Dictionary = _cam_keys[i]
	var k2: Dictionary = _cam_keys[i + 1]
	var k0: Dictionary = _cam_keys[max(i - 1, 0)]
	var k3: Dictionary = _cam_keys[min(i + 2, n - 1)]
	var u := (t - float(k1["t"])) / maxf(float(k2["t"]) - float(k1["t"]), 1e-6)
	if String(k1.get("ease", "")) == "inout":
		u = u * u * (3.0 - 2.0 * u)
	var pos := _cr(_v3(k0["position"]), _v3(k1["position"]), _v3(k2["position"]), _v3(k3["position"]), u)
	var look := _cr(_v3(k0["look_at"]), _v3(k1["look_at"]), _v3(k2["look_at"]), _v3(k3["look_at"]), u)
	var fov := lerpf(float(k1.get("fov", _cam.fov)), float(k2.get("fov", _cam.fov)), u)
	return [pos, look, fov]


## Environment values at time t: each key sets some values; between two keys that both set a value it blends
## linearly; before the first key that sets it, the base environment holds.
func _apply_env(t: float) -> void:
	if _env_keys.is_empty():
		return
	var nums := {"ambient": "ambient_light_energy", "exposure": "tonemap_exposure", "glow_intensity": "glow_intensity",
		"fog_density": "fog_density", "fog_aerial": "fog_aerial_perspective", "fog_height": "fog_height",
		"fog_height_density": "fog_height_density"}
	for key in nums:
		var v = _env_value(key, t)
		if v != null:
			_env.set(nums[key], float(v))
	var se = _env_value("sun_energy", t)
	if se != null:
		_sun.light_energy = float(se)
	for key in ["sky_top", "sky_horizon", "sky_ground", "fog_color", "sun_color"]:
		var c = _env_color(key, t)
		if c == null:
			continue
		match key:
			"sky_top":
				_sky_mat.sky_top_color = c
			"sky_horizon":
				_sky_mat.sky_horizon_color = c
				_sky_mat.ground_horizon_color = c
			"sky_ground":
				_sky_mat.ground_bottom_color = c
			"fog_color":
				_env.fog_light_color = c
			"sun_color":
				_sun.light_color = c
	var fd = _env_value("fog_density", t)
	if fd != null:
		_env.fog_enabled = float(fd) > 0.0 or _env.fog_height_density > 0.0


func _env_bracket(key: String, t: float) -> Array:
	var before = null
	var after = null
	for k in _env_keys:
		if not k.has(key):
			continue
		if float(k["t"]) <= t:
			before = k
		elif after == null:
			after = k
	return [before, after]


func _env_value(key: String, t: float):
	var b := _env_bracket(key, t)
	if b[0] == null:
		return null
	if b[1] == null:
		return float(b[0][key])
	var u := (t - float(b[0]["t"])) / maxf(float(b[1]["t"]) - float(b[0]["t"]), 1e-6)
	return lerpf(float(b[0][key]), float(b[1][key]), u)


func _env_color(key: String, t: float):
	var b := _env_bracket(key, t)
	if b[0] == null:
		return null
	var c0 := _col(b[0][key], Color.WHITE)
	if b[1] == null:
		return c0
	var u := (t - float(b[0]["t"])) / maxf(float(b[1]["t"]) - float(b[0]["t"]), 1e-6)
	return c0.lerp(_col(b[1][key], Color.WHITE), u)


func _apply(t: float) -> void:
	var c := _cam_at(t)
	var pos: Vector3 = c[0]
	var look: Vector3 = c[1]
	_cam.fov = c[2]
	var fwd := (look - pos)
	if fwd.length() > 1e-5:
		var up := Vector3.UP if absf(fwd.normalized().dot(Vector3.UP)) < 0.995 else Vector3.FORWARD
		_cam.transform = Transform3D(Basis.looking_at(fwd, up), pos)
	else:
		_cam.position = pos
	for a in _anims:
		var local: float = (t - a["start"]) * a["speed"]
		if a["loop"] and a["length"] > 0.0:
			local = fposmod(local, a["length"])
		local = clampf(local, 0.0, a["length"])
		var pl: AnimationPlayer = a["player"]
		pl.seek(local, true)
	# Rotations, moves and scales after clips, so they win where both touch a node.
	for id in _fx:
		var fx: Dictionary = _fx[id]
		var xf: Transform3D = fx["xform0"]
		if fx["scale"] != null:
			var s := _step_num(fx["scale"]["keys"], t)
			var sp: Vector3 = fx["scale"]["pivot"]
			xf = Transform3D(Basis().scaled(Vector3.ONE * s), sp - sp * s) * xf
		if fx["rot"] != null and not fx["rot"]["keys"].is_empty():
			var rb := Basis(fx["rot"]["axis"], deg_to_rad(_step_num(fx["rot"]["keys"], t)))
			var pv: Vector3 = fx["rot"]["pivot"]
			xf = Transform3D(rb, pv - rb * pv) * xf
		if fx["move"] != null:
			xf.origin += _curve_v3(fx["move"], t)
		var node: Node3D = fx["node"]
		node.transform = xf
		if fx["visible"] != null:
			var vis := bool(fx["visible"][0][1])
			for k in fx["visible"]:
				if t >= float(k[0]):
					vis = bool(k[1])
			node.visible = vis
	if _ground != null and not _ground_vis.is_empty():
		var gv := bool(_ground_vis[0][1])
		for k in _ground_vis:
			if t >= float(k[0]):
				gv = bool(k[1])
		_ground.visible = gv
	for l in _lights:
		if not l["keys"].is_empty():
			var light: Light3D = l["light"]
			light.light_energy = _step_num(l["keys"], t)
	_apply_env(t)
