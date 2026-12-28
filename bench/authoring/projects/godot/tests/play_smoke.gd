extends SceneTree
## Loads the ./play scene with no window, presses keys and checks that the game reacts.
##   godot --headless --path . --script res://tests/play_smoke.gd [-- LEVEL.json]
## Exits 0 when Escape quits the game as it should, 1 on any failure.

var _failed := false


func _initialize() -> void:
	var main: Node = load("res://main.tscn").instantiate()
	root.add_child(main)
	_run(main)


func _run(main: Node) -> void:
	await _ticks(3)
	var sim = main.sim
	var start_x: float = sim.level.start_x
	var start_y: float = sim.level.start_y
	print("level: %d lives, %d wardens, %d lanterns" % [sim.lives, sim.warden_x.size(), sim.lit.size()])
	_expect(sim.time > 0 and sim.player_x == start_x, "the game ticks while no key is held")

	_key(KEY_D, true)
	await _ticks(10)
	_key(KEY_D, false)
	_expect(sim.player_x > start_x + 10.0 and sim.player_y == start_y, "D moves right")
	var x: float = sim.player_x
	_key(KEY_SPACE, true)
	_key(KEY_S, true)
	await _ticks(4)
	_key(KEY_SPACE, false)
	_key(KEY_S, false)
	_expect(sim.player_y > start_y + 10.0 and not sim.dash_ready(), "Space dashes")
	var y: float = sim.player_y
	_key(KEY_LEFT, true)
	_key(KEY_UP, true)
	await _ticks(10)
	_key(KEY_LEFT, false)
	_key(KEY_UP, false)
	_expect(sim.player_x < x and sim.player_y < y, "left and up arrows move diagonally")

	var before: int = sim.time
	_key(KEY_R, true)
	_key(KEY_R, false)
	await _ticks(2)
	_expect(sim.time < before and sim.player_x == start_x and sim.player_y == start_y, "R restarts")

	var size := Vector2i(roundi(sim.level.arena_w * 2), roundi(sim.level.arena_h * 2))
	var image: Image = main.texture.get_image()
	_expect(image.get_size() == size, "the window texture is %d x %d" % [size.x, size.y])
	_expect(root.content_scale_size == size, "the window is scaled to the arena")

	if _failed:
		quit(1)
		return
	_key(KEY_ESCAPE, true)
	await _ticks(5)
	printerr("FAIL: Escape did not quit")
	quit(1)


func _ticks(count: int) -> void:
	for i in count:
		await physics_frame


func _key(code: Key, pressed: bool) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.physical_keycode = code
	event.pressed = pressed
	Input.parse_input_event(event)


func _expect(ok: bool, what: String) -> void:
	print("%s: %s" % ["ok" if ok else "FAIL", what])
	_failed = _failed or not ok
