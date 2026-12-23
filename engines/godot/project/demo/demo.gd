# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

# The addon's demo: the camera's pivot turns and leans with the head. T turns head tracking on and
# off; the recenter action is R or the pad's Back button. A game binds these in its own input map.
extends Node3D

@onready var tracker: HeadshotTracker = $HeadshotTracker
@onready var label: Label = $Status
var note := ""


func _ready() -> void:
	if not InputMap.has_action(&"headshot_recenter"):
		InputMap.add_action(&"headshot_recenter")
		var key := InputEventKey.new()
		key.physical_keycode = KEY_R
		InputMap.action_add_event(&"headshot_recenter", key)
		var pad := InputEventJoypadButton.new()
		pad.button_index = JOY_BUTTON_BACK
		InputMap.action_add_event(&"headshot_recenter", pad)
	tracker.status_changed.connect(_show)
	tracker.recenter_external.connect(_show_note)
	tracker.source_changed.connect(func(_source, _message): _show_note(""))
	_show(tracker.status, tracker.status_message)


func _show(status: HeadshotTracker.Status, message: String) -> void:
	var name: String = HeadshotTracker.Status.keys()[status].capitalize()
	label.text = "Head tracking: %s%s. T turns it on and off; R or the pad's Back button recenters." % [name, (": " + message) if message else ""]
	if note:
		label.text += "\n" + note


func _show_note(message: String) -> void:
	note = message
	_show(tracker.status, tracker.status_message)


func _unhandled_key_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo and event.physical_keycode == KEY_T:
		if tracker.tracking_on:
			tracker.turn_off()
		else:
			tracker.turn_on()
