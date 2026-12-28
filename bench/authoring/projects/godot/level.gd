extends RefCounted
## A level: the arena, where things start, and what stands in it. Loaded from JSON:
##
##   {"arena": [320, 180], "start": [20, 90], "lives": 3,
##    "walls": [[100, 0, 10, 110]], "lanterns": [[60, 30]],
##    "wardens": [{"a": [250, 20], "b": [250, 120], "speed": 1.0}],
##    "gate": [300, 10, 14, 30]}
##
## Rectangles are [x, y, w, h] with x, y the top-left corner; y grows downward.
## Any number of walls, lanterns and wardens is fine, none included.

const DEFAULT_PATH := "res://level.json"

## One warden's patrol: it starts on a, heads for b, and turns round at each end.
class Patrol:
	var ax: float
	var ay: float
	var bx: float
	var by: float
	var speed: float  ## Units per tick along each axis.

var arena_w: float
var arena_h: float
var start_x: float
var start_y: float
var lives: int
var walls: Array[PackedFloat64Array] = []
var lanterns: Array[PackedFloat64Array] = []
var wardens: Array[Patrol] = []
var gate: PackedFloat64Array

var error := ""


## Loads the level at the given path. Returns false and sets error on failure.
func load_file(path: String) -> bool:
	var text := FileAccess.get_file_as_string(path)
	if text.is_empty() and FileAccess.get_open_error() != OK:
		error = "cannot read %s: %s" % [path, error_string(FileAccess.get_open_error())]
		return false
	var json := JSON.new()
	if json.parse(text) != OK:
		error = "%s line %d: %s" % [path, json.get_error_line(), json.get_error_message()]
		return false
	if not json.data is Dictionary or not load_data(json.data):
		error = "%s: %s" % [path, error if error else "the level must be a JSON object"]
		return false
	return true


func load_data(data: Dictionary) -> bool:
	var arena := _numbers(data.get("arena"), 2, "arena")
	var start := _numbers(data.get("start"), 2, "start")
	gate = _numbers(data.get("gate"), 4, "gate")
	walls = _number_lists(data.get("walls", []), 4, "walls")
	lanterns = _number_lists(data.get("lanterns", []), 2, "lanterns")
	wardens = []
	var warden_list = data.get("wardens", [])
	if not warden_list is Array:
		_fail("wardens")
		warden_list = []
	for entry in warden_list:
		var a := _numbers(entry.get("a") if entry is Dictionary else null, 2, "a warden's a")
		var b := _numbers(entry.get("b") if entry is Dictionary else null, 2, "a warden's b")
		var speed = entry.get("speed", 1.0) if entry is Dictionary else null
		if not _is_number(speed):
			_fail("a warden's speed")
		if error:
			return false
		var patrol := Patrol.new()
		patrol.ax = a[0]
		patrol.ay = a[1]
		patrol.bx = b[0]
		patrol.by = b[1]
		patrol.speed = speed
		wardens.append(patrol)
	var life_count = data.get("lives", 3)
	if not _is_number(life_count):
		_fail("lives")
	if error:
		return false
	if arena[0] <= 0.0 or arena[1] <= 0.0:
		error = "the arena must have a size"
		return false
	arena_w = arena[0]
	arena_h = arena[1]
	start_x = start[0]
	start_y = start[1]
	lives = int(life_count)
	return true


static func _is_number(value) -> bool:
	return value is float or value is int


## Returns value as a list of exactly count numbers, or records what is wrong.
func _numbers(value, count: int, what: String) -> PackedFloat64Array:
	var out := PackedFloat64Array()
	if value is Array and value.size() == count and value.all(_is_number):
		for number in value:
			out.append(number)
	else:
		_fail(what)
		out.resize(count)
	return out


func _number_lists(value, count: int, what: String) -> Array[PackedFloat64Array]:
	var out: Array[PackedFloat64Array] = []
	if not value is Array:
		_fail(what)
		return out
	for item in value:
		out.append(_numbers(item, count, "an entry in " + what))
	return out


func _fail(what: String) -> void:
	if error.is_empty():
		error = "bad or missing value for %s" % what
