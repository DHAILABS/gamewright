extends RefCounted
## Paints the game into an Image on the CPU, at SCALE pixels per arena unit
## (640 x 360 for the usual 320 x 180 arena).
##
## Both ./shot and the ./play window show this image, so they cannot disagree,
## and it needs no GPU or display server. All coordinates passed to the helpers
## are in arena units; SCALE turns them into pixels.

const Sim = preload("res://sim.gd")

const SCALE := 2

const BACKGROUND := Color8(0x14, 0x16, 0x1C)
const WALL := Color8(0x5B, 0x6C, 0x7D)
const GATE_CLOSED := Color8(0x7A, 0x4E, 0x2D)
const GATE_OPEN := Color8(0x6B, 0xCB, 0x77)
const LANTERN_LIT := Color8(0xFF, 0xE9, 0xA8)
const LANTERN_DARK := Color8(0x3A, 0x3F, 0x4B)
const WARDEN := Color8(0xD1, 0x49, 0x5B)
const PLAYER := Color8(0xF2, 0xC1, 0x4E)
const HUD_TEXT := Color8(0xE6, 0xE9, 0xEF)

const LANTERN_SIZE := 4.0

## The HUD may only touch the bottom-left 120 x 8 units of the picture. Sizes in pixels.
const HUD_SIZE := Vector2i(120 * SCALE, 8 * SCALE)
const HUD_MARGIN := Vector2i(4, 3)
const FONT_PIXEL := 2  ## Picture pixels per font pixel.
const FONT_HEIGHT := 5

## A tiny pixel font: five rows per glyph, top to bottom. Glyphs may differ in width.
const FONT := {
	"A": ["010", "101", "111", "101", "101"], "B": ["110", "101", "110", "101", "110"],
	"C": ["011", "100", "100", "100", "011"], "D": ["110", "101", "101", "101", "110"],
	"E": ["111", "100", "110", "100", "111"], "F": ["111", "100", "110", "100", "100"],
	"G": ["011", "100", "101", "101", "011"], "H": ["101", "101", "111", "101", "101"],
	"I": ["111", "010", "010", "010", "111"], "J": ["001", "001", "001", "101", "010"],
	"K": ["101", "101", "110", "101", "101"], "L": ["100", "100", "100", "100", "111"],
	"M": ["101", "111", "111", "101", "101"], "N": ["110", "101", "101", "101", "101"],
	"O": ["010", "101", "101", "101", "010"], "P": ["110", "101", "110", "100", "100"],
	"Q": ["010", "101", "101", "111", "011"], "R": ["110", "101", "110", "101", "101"],
	"S": ["011", "100", "010", "001", "110"], "T": ["111", "010", "010", "010", "010"],
	"U": ["101", "101", "101", "101", "111"], "V": ["101", "101", "101", "101", "010"],
	"W": ["101", "101", "111", "111", "101"], "X": ["101", "101", "010", "101", "101"],
	"Y": ["101", "101", "010", "010", "010"], "Z": ["111", "001", "010", "100", "111"],
	"0": ["111", "101", "101", "101", "111"], "1": ["010", "110", "010", "010", "111"],
	"2": ["110", "001", "010", "100", "111"], "3": ["110", "001", "010", "001", "110"],
	"4": ["101", "101", "111", "001", "001"], "5": ["111", "100", "110", "001", "110"],
	"6": ["011", "100", "111", "101", "111"], "7": ["111", "001", "010", "010", "010"],
	"8": ["111", "101", "111", "101", "111"], "9": ["111", "101", "111", "001", "110"],
	"/": ["001", "001", "010", "100", "100"], "-": ["000", "000", "111", "000", "000"],
	":": ["0", "1", "0", "1", "0"], ".": ["0", "0", "0", "0", "1"],
	" ": ["00", "00", "00", "00", "00"],
}


static func new_image(level: Sim.Level) -> Image:
	var width := maxi(roundi(level.arena_w * SCALE), 1)
	var height := maxi(roundi(level.arena_h * SCALE), 1)
	return Image.create_empty(width, height, false, Image.FORMAT_RGB8)


## The part of the picture the HUD may draw in.
static func hud_area(image: Image) -> Rect2i:
	return Rect2i(0, image.get_height() - HUD_SIZE.y, HUD_SIZE.x, HUD_SIZE.y)


## Draws the whole frame for the given simulation state. The order matters.
static func paint(sim: Sim, image: Image) -> void:
	image.fill(BACKGROUND)
	var level := sim.level
	for wall in level.walls:
		_rect(image, wall[0], wall[1], wall[2], wall[3], WALL)
	var gate := level.gate
	_rect(image, gate[0], gate[1], gate[2], gate[3], GATE_OPEN if sim.gate_open() else GATE_CLOSED)
	for i in level.lanterns.size():
		var lantern := level.lanterns[i]
		_square(image, lantern[0], lantern[1], LANTERN_SIZE, LANTERN_LIT if sim.lit[i] else LANTERN_DARK)
	for i in sim.warden_x.size():
		_square(image, sim.warden_x[i], sim.warden_y[i], Sim.WARDEN_SIZE, WARDEN)
	_square(image, sim.player_x, sim.player_y, Sim.PLAYER_SIZE, PLAYER)
	var area := hud_area(image)
	_text(image, hud_text(sim), area.position + HUD_MARGIN, HUD_TEXT, area)


## The HUD line: lanterns lit, lives, time in seconds, and the outcome once there is one.
static func hud_text(sim: Sim) -> String:
	var outcome := "" if sim.state == Sim.PLAYING else " " + sim.state.to_upper()
	var fields := [sim.lit_count(), sim.lit.size(), sim.lives, sim.time_seconds(), outcome]
	var text := "LIT %d/%d LIVES %d TIME %.1f%s" % fields
	if HUD_MARGIN.x + text_width(text) > HUD_SIZE.x:  # Only after about 1000 seconds.
		text = "LIT %d/%d LIVES %d T %.1f%s" % fields
	return text


## Width in picture pixels of a line drawn by _text.
static func text_width(text: String) -> int:
	var columns := 0
	for ch in text:
		columns += FONT.get(ch, FONT[" "])[0].length() + 1
	return maxi(columns - 1, 0) * FONT_PIXEL


static func _rect(image: Image, x: float, y: float, w: float, h: float, color: Color) -> void:
	image.fill_rect(Rect2i(roundi(x * SCALE), roundi(y * SCALE), roundi(w * SCALE), roundi(h * SCALE)), color)


static func _square(image: Image, cx: float, cy: float, size: float, color: Color) -> void:
	_rect(image, cx - size / 2.0, cy - size / 2.0, size, size, color)


## Draws text with its top-left at origin (pixels). Nothing is drawn outside clip.
static func _text(image: Image, text: String, origin: Vector2i, color: Color, clip: Rect2i) -> void:
	var x := origin.x
	for ch in text:
		var glyph: Array = FONT.get(ch, FONT[" "])
		for row in FONT_HEIGHT:
			var bits: String = glyph[row]
			for col in bits.length():
				if bits[col] != "1":
					continue
				var dot := Rect2i(x + col * FONT_PIXEL, origin.y + row * FONT_PIXEL, FONT_PIXEL, FONT_PIXEL)
				dot = dot.intersection(clip)
				if dot.has_area():
					image.fill_rect(dot, color)
		x += (glyph[0].length() + 1) * FONT_PIXEL
