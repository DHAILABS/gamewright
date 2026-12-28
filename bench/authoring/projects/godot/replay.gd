extends RefCounted
## Runs an input script against the simulation and collects observations.
##
## A script is {"inputs": [{"from": 1, "to": 12, "keys": ["right"]}], "observe": [0, 12]}.
## Ticks count from 1; an entry holds its keys during ticks from..to inclusive, and
## overlapping entries add up. Observing tick N means the state after N ticks.

const Sim = preload("res://sim.gd")

var sim: Sim
var tick := 0  ## Ticks run so far, counted even after the game has ended.
var observations: Array[Dictionary] = []
var error := ""

## Where the held keys change: tick -> Array of Vector2i(key bit, +1 or -1).
## A key is held while its count is above zero, so overlapping entries add up.
var _changes := {}
var _held := {}  ## Key bit -> how many entries hold it right now.
var _mask := 0


func _init(level: Sim.Level) -> void:
	sim = Sim.new(level)
	for bit: int in Sim.KEY_BITS.values():
		_held[bit] = 0


## Reads and runs the script at the given path. Returns false and sets error on failure.
func run_file(path: String) -> bool:
	var text := FileAccess.get_file_as_string(path)
	if text.is_empty() and FileAccess.get_open_error() != OK:
		error = "cannot read %s: %s" % [path, error_string(FileAccess.get_open_error())]
		return false
	var json := JSON.new()
	if json.parse(text) != OK:
		error = "%s line %d: %s" % [path, json.get_error_line(), json.get_error_message()]
		return false
	if not json.data is Dictionary:
		error = "%s: the script must be a JSON object" % path
		return false
	return run(json.data)


func run(script: Dictionary) -> bool:
	var inputs = script.get("inputs", [])
	var observe = script.get("observe", [])
	if not inputs is Array or not observe is Array:
		error = "\"inputs\" and \"observe\" must be arrays"
		return false
	for entry in inputs:
		if not entry is Dictionary or not entry.get("keys", []) is Array:
			error = "bad input entry: %s" % JSON.stringify(entry)
			return false
		var from := maxi(int(entry.get("from", 1)), 1)
		var to := int(entry.get("to", 0))
		for key in entry.get("keys", []):
			var bit: int = Sim.KEY_BITS.get(key, 0)  # Unknown keys are ignored.
			if bit != 0 and from <= to:
				_changes.get_or_add(from, []).append(Vector2i(bit, 1))
				_changes.get_or_add(to + 1, []).append(Vector2i(bit, -1))
	for wanted in observe:
		advance_to(int(wanted))
		observations.append(sim.observation(int(wanted)))
	return true


func advance_to(target: int) -> void:
	while tick < target and sim.state == Sim.PLAYING:
		tick += 1
		sim.step(_keys_for(tick))
	tick = maxi(tick, target)  # Nothing moves after the end, so skip the rest.


## The keys held during tick t. Must be asked for every tick in turn, while playing.
func _keys_for(t: int) -> int:
	if _changes.has(t):
		for change: Vector2i in _changes[t]:
			_held[change.x] += change.y
		_mask = 0
		for bit: int in _held:
			if _held[bit] > 0:
				_mask |= bit
	return _mask
