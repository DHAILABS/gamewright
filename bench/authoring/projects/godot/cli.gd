extends SceneTree
## Headless entry point behind ./check and ./shot:
##   godot --headless --path . --script res://cli.gd -- check SCRIPT.json OUT.json [LEVEL.json]
##   godot --headless --path . --script res://cli.gd -- shot  SCRIPT.json OUT.png  [LEVEL.json]
## Without LEVEL.json the level is level.json in the project root.

const Level = preload("res://level.gd")
const Replay = preload("res://replay.gd")
const Painter = preload("res://painter.gd")


func _init() -> void:
	quit(_main(OS.get_cmdline_user_args()))


func _main(args: PackedStringArray) -> int:
	if args.size() not in [3, 4] or args[0] not in ["check", "shot"]:
		printerr("usage: cli.gd -- check SCRIPT.json OUT.json [LEVEL.json] | shot SCRIPT.json OUT.png [LEVEL.json]")
		return 2
	var level := Level.new()
	if not level.load_file(args[3] if args.size() == 4 else Level.DEFAULT_PATH):
		printerr("lantern run: ", level.error)
		return 1
	var replay := Replay.new(level)
	if not replay.run_file(args[1]):
		printerr("lantern run: ", replay.error)
		return 1
	var err := _write_observations(replay, args[2]) if args[0] == "check" else _write_shot(replay, args[2])
	if err != OK:
		printerr("lantern run: cannot write %s: %s" % [args[2], error_string(err)])
		return 1
	return 0


func _write_observations(replay: Replay, path: String) -> Error:
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file == null:
		return FileAccess.get_open_error()
	# Keep key order as written, and print floats in full.
	file.store_string(JSON.stringify({"observations": replay.observations}, " ", false, true) + "\n")
	file.close()
	return file.get_error()


## The picture after the last observed tick, or the starting state if none is observed.
func _write_shot(replay: Replay, path: String) -> Error:
	var image := Painter.new_image(replay.sim.level)
	Painter.paint(replay.sim, image)
	return image.save_png(path)
