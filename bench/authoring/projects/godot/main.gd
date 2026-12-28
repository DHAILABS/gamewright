extends Node2D
## The ./play window. Steps the simulation once per physics tick (60 per second)
## and shows the picture Painter makes, which is the same one ./shot saves.
## The level is the file named after "--" on the command line, or level.json.

const Level = preload("res://level.gd")
const Sim = preload("res://sim.gd")
const Painter = preload("res://painter.gd")

## Physical keys, so WASD sits in the same place on every keyboard layout.
const BINDINGS := {
	Sim.KEY_LEFT: [KEY_LEFT, KEY_A],
	Sim.KEY_RIGHT: [KEY_RIGHT, KEY_D],
	Sim.KEY_UP: [KEY_UP, KEY_W],
	Sim.KEY_DOWN: [KEY_DOWN, KEY_S],
	Sim.KEY_DASH: [KEY_SPACE],
}

var sim: Sim
var image: Image
var texture: ImageTexture


func _ready() -> void:
	var args := OS.get_cmdline_user_args()
	var level := Level.new()
	if not level.load_file(args[0] if args.size() > 0 else Level.DEFAULT_PATH):
		printerr("lantern run: ", level.error)
		set_process(false)
		set_physics_process(false)
		get_tree().quit(1)
		return
	sim = Sim.new(level)
	image = Painter.new_image(level)
	get_window().content_scale_size = image.get_size()  # Fit the window to the arena.
	Painter.paint(sim, image)
	texture = ImageTexture.create_from_image(image)


func _physics_process(_delta: float) -> void:
	sim.step(_held_keys())


func _process(_delta: float) -> void:
	Painter.paint(sim, image)
	texture.update(image)
	queue_redraw()


func _draw() -> void:
	if texture != null:
		draw_texture(texture, Vector2.ZERO)


func _unhandled_key_input(event: InputEvent) -> void:
	var key := event as InputEventKey
	if key == null or not key.pressed or key.echo:
		return
	if key.keycode == KEY_ESCAPE:
		get_tree().quit()
	elif key.keycode == KEY_R and sim != null:
		sim.reset()


func _held_keys() -> int:
	var mask := 0
	for bit: int in BINDINGS:
		for key: Key in BINDINGS[bit]:
			if Input.is_physical_key_pressed(key):
				mask |= bit
	return mask
