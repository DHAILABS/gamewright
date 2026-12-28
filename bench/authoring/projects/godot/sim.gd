extends RefCounted
## The rules of Lantern Run, and nothing else: no nodes, no drawing, no clock.
##
## One call to step() is one tick. Positions are plain floats and not Vector2,
## because GDScript floats are 64-bit and Vector2 components are 32-bit.
## What stands where comes from a Level (level.gd); the numbers below are rules.

const Level = preload("res://level.gd")

const TICKS_PER_SECOND := 60

const PLAYER_SIZE := 10.0
const PLAYER_STEP := 1.5
const DIAGONAL_FACTOR := 0.7071
const DASH_STEP := 4.5
const DASH_TICKS := 10
const DASH_COOLDOWN := 45

const WARDEN_SIZE := 10.0
const LANTERN_REACH := 5.0  ## How close the player's centre must be to light a lantern.
const DOUSE_REACH := 5.0  ## How close a warden's centre must be to put one out.

const PLAYING := "playing"
const WON := "won"
const LOST := "lost"

## Held keys are passed to step() as a bit mask.
const KEY_LEFT := 1
const KEY_RIGHT := 2
const KEY_UP := 4
const KEY_DOWN := 8
const KEY_DASH := 16
const KEY_BITS := {
	"left": KEY_LEFT, "right": KEY_RIGHT, "up": KEY_UP, "down": KEY_DOWN, "dash": KEY_DASH,
}

var level: Level

var player_x: float
var player_y: float
var lives: int
var dash_ticks: int  ## Fast ticks left in the current dash.
var dash_cooldown: int  ## Ticks until the next dash may start.
var dash_was_held: bool  ## Whether the dash key was down on the previous tick.
## Wardens in level order. A target of 1 means heading for b, 0 for a.
var warden_x: PackedFloat64Array
var warden_y: PackedFloat64Array
var warden_target: PackedInt32Array
var lit: Array[bool]  ## Lanterns in level order.
var state: String
var time: int  ## Ticks simulated while the state was playing.


func _init(p_level: Level) -> void:
	level = p_level
	reset()


func reset() -> void:
	player_x = level.start_x
	player_y = level.start_y
	lives = level.lives
	dash_ticks = 0
	dash_cooldown = 0
	dash_was_held = false
	var count := level.wardens.size()
	warden_x.resize(count)
	warden_y.resize(count)
	warden_target.resize(count)
	for i in count:
		warden_x[i] = level.wardens[i].ax
		warden_y[i] = level.wardens[i].ay
		warden_target[i] = 1
	lit.resize(level.lanterns.size())
	lit.fill(false)
	state = PLAYING
	time = 0


func lit_count() -> int:
	return lit.count(true)


## The gate is open only while every lantern is lit; a doused lantern closes it again.
func gate_open() -> bool:
	return not lit.has(false)


func dash_ready() -> bool:
	return dash_cooldown == 0


func time_seconds() -> float:
	return float(time) / TICKS_PER_SECOND


## Advances one tick with the given keys held. Does nothing once won or lost.
func step(keys: int) -> void:
	if state != PLAYING:
		return
	time += 1
	_move_player(keys, _dash_step(keys & KEY_DASH != 0))
	_move_wardens()
	_light_lanterns()
	_douse_lanterns()
	if _caught():
		lives -= 1
		player_x = level.start_x
		player_y = level.start_y
		dash_ticks = 0  # The cooldown keeps running.
		if lives <= 0:
			state = LOST
			return
	if gate_open() and _square_overlaps_rect(player_x, player_y, PLAYER_SIZE, level.gate):
		state = WON


## The state as ./check reports it.
func observation(tick: int) -> Dictionary:
	var wardens := []
	for i in warden_x.size():
		wardens.append([warden_x[i], warden_y[i]])
	return {
		"tick": tick,
		"player": [player_x, player_y],
		"wardens": wardens,
		"lanterns": lit.duplicate(),
		"lit": lit_count(),
		"lives": lives,
		"state": state,
		"time": time,
		"dash_ready": dash_ready(),
	}


## Runs the cooldown, starts a dash on a fresh key press, and returns this tick's step.
func _dash_step(held: bool) -> float:
	if dash_cooldown > 0:
		dash_cooldown -= 1
	if held and not dash_was_held and dash_cooldown == 0:
		dash_ticks = DASH_TICKS
		dash_cooldown = DASH_COOLDOWN
	dash_was_held = held
	if dash_ticks > 0:
		dash_ticks -= 1
		return DASH_STEP
	return PLAYER_STEP


func _move_player(keys: int, step_len: float) -> void:
	var dx := int(keys & KEY_RIGHT != 0) - int(keys & KEY_LEFT != 0)
	var dy := int(keys & KEY_DOWN != 0) - int(keys & KEY_UP != 0)
	if dx != 0 and dy != 0:
		step_len *= DIAGONAL_FACTOR
	# Each axis moves the whole step or not at all; there is no sliding up to a wall.
	if dx != 0:
		var nx := player_x + dx * step_len
		if _player_fits(nx, player_y):
			player_x = nx
	if dy != 0:
		var ny := player_y + dy * step_len
		if _player_fits(player_x, ny):
			player_y = ny


func _player_fits(x: float, y: float) -> bool:
	var half := PLAYER_SIZE / 2.0
	if x - half < 0.0 or x + half > level.arena_w or y - half < 0.0 or y + half > level.arena_h:
		return false
	for wall in level.walls:
		if _square_overlaps_rect(x, y, PLAYER_SIZE, wall):
			return false
	if not gate_open() and _square_overlaps_rect(x, y, PLAYER_SIZE, level.gate):
		return false
	return true


## Each warden moves its speed along each axis toward its target and stops on it.
## Once it stands on the target, the other end of the patrol becomes the target.
func _move_wardens() -> void:
	for i in warden_x.size():
		var patrol := level.wardens[i]
		var tx := patrol.bx if warden_target[i] == 1 else patrol.ax
		var ty := patrol.by if warden_target[i] == 1 else patrol.ay
		warden_x[i] = move_toward(warden_x[i], tx, patrol.speed)
		warden_y[i] = move_toward(warden_y[i], ty, patrol.speed)
		if warden_x[i] == tx and warden_y[i] == ty:
			warden_target[i] = 1 - warden_target[i]


func _light_lanterns() -> void:
	for i in lit.size():
		if not lit[i] and _within(player_x, player_y, level.lanterns[i], LANTERN_REACH):
			lit[i] = true


func _douse_lanterns() -> void:
	for i in lit.size():
		if not lit[i]:
			continue
		for w in warden_x.size():
			if _within(warden_x[w], warden_y[w], level.lanterns[i], DOUSE_REACH):
				lit[i] = false
				break


## One life at most is lost per tick, however many wardens overlap the player.
func _caught() -> bool:
	for i in warden_x.size():
		if _rects_overlap(player_x, player_y, PLAYER_SIZE, PLAYER_SIZE,
				warden_x[i], warden_y[i], WARDEN_SIZE, WARDEN_SIZE):
			return true
	return false


static func _within(x: float, y: float, point: PackedFloat64Array, reach: float) -> bool:
	return absf(x - point[0]) <= reach and absf(y - point[1]) <= reach


## Overlap means strictly closer than half the summed sizes on both axes, so
## rectangles that only touch do not overlap. Rectangles are given by centre here.
static func _rects_overlap(
		acx: float, acy: float, aw: float, ah: float,
		bcx: float, bcy: float, bw: float, bh: float) -> bool:
	return absf(acx - bcx) < (aw + bw) / 2.0 and absf(acy - bcy) < (ah + bh) / 2.0


static func _square_overlaps_rect(cx: float, cy: float, size: float, rect: PackedFloat64Array) -> bool:
	var w := rect[2]
	var h := rect[3]
	return _rects_overlap(cx, cy, size, size, rect[0] + w / 2.0, rect[1] + h / 2.0, w, h)
