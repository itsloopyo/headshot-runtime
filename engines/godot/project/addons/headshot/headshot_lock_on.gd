# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

## The lock-on screen a [HeadshotTracker] shows while it waits for its first centre: a mark to look at, and
## brackets that close in on it while the player keeps still. The tracker makes it and steps it, with the
## words and colours set on the tracker; a game turns it off with [member HeadshotTracker.lock_on_screen]
## to draw its own.
class_name HeadshotLockOn
extends CanvasLayer

const Words := preload("res://addons/headshot/headshot_lock_on_words.gd")

## A lock waited for this long is shown. (A centre kept for the camera is taken up within it.)
const SHOW_AFTER_S := 0.4
## How long the locked words show.
const LOCKED_S := 0.7
## A head seen this long with no lock is shown the hint.
const STUCK_S := 6.0
## A head lost for less than this is not told of, so that a flicker does not change the words.
const LOST_S := 0.5
var accent := Color(0.94, 0.65, 0.23)
var ink := Color(0.95, 0.94, 0.92)
var backdrop := Color(0, 0, 0, 0.5)
var title := ""
var more := ""
var near := 0.0
var locked := false

var _waited := 0.0
var _seen := 0.0
var _lost := INF
var _locked_for := 0.0
var _board := Control.new()


func _init() -> void:
	layer = 100
	visible = false
	_board.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_board.set_anchors_preset(Control.PRESET_FULL_RECT)
	_board.draw.connect(_draw_board)
	add_child(_board)


## One frame of [param delta] seconds: [param waiting] for a lock or not, [param lock_on] from 0 to 1.
## [param words] are those for no head, under it, a head keeping still, locked on, and the hint, as shown.
func step(delta: float, waiting: bool, lock_on: float, tracking: bool, words: Array) -> void:
	if waiting:
		locked = false
		_waited += delta
		if not visible and _waited < SHOW_AFTER_S:
			return
		visible = true
		near = lock_on
		_lost = 0.0 if tracking else _lost + delta
		if tracking:
			_seen += delta
		if _lost >= LOST_S:
			title = words[0]
			more = words[1]
		else:
			title = words[2]
			more = words[4] if _seen > STUCK_S else ""
	elif visible and lock_on == 1.0 and _locked_for < LOCKED_S:
		locked = true
		_locked_for += delta
		title = words[3]
		more = ""
	else:
		clear()
		return
	_board.queue_redraw()


func clear() -> void:
	visible = false
	locked = false
	near = 0.0
	_waited = 0.0
	_seen = 0.0
	_lost = INF
	_locked_for = 0.0


func _draw_board() -> void:
	var size := _board.size
	var middle := size / 2.0
	# (Laid out for a picture 720 high, and never too small to read.)
	var u := maxf(minf(size.x, size.y) / 720.0, 0.5)
	if not locked:
		_board.draw_rect(Rect2(Vector2.ZERO, size), backdrop)
	var reach := 66.0 * u * (0.5 if locked else 1.4 - 0.8 * near)
	var lines := accent if locked else ink
	for x in [-1.0, 1.0]:
		for y in [-1.0, 1.0]:
			var corner := middle + Vector2(x, y) * reach
			var arms := PackedVector2Array([corner - Vector2(x * reach * 0.4, 0), corner, corner - Vector2(0, y * reach * 0.4)])
			_board.draw_polyline(arms, Color(0, 0, 0, 0.6), 8.0 * u, true)
			_board.draw_polyline(arms, lines, 5.0 * u, true)
	_board.draw_circle(middle, 6.0 * u, accent)
	var font := _board.get_theme_default_font()
	_say(font, title, middle.y + 138.0 * u, roundi(32.0 * u))
	_say(font, more, middle.y + 168.0 * u, roundi(19.0 * u))


func _say(font: Font, text: String, y: float, font_size: int) -> void:
	if text.is_empty():
		return
	var at := Vector2(0, y)
	_board.draw_string_outline(font, at, text, HORIZONTAL_ALIGNMENT_CENTER, _board.size.x, font_size, maxi(font_size / 5, 2), Color(0, 0, 0, 0.7))
	_board.draw_string(font, at, text, HORIZONTAL_ALIGNMENT_CENTER, _board.size.x, font_size, ink)
