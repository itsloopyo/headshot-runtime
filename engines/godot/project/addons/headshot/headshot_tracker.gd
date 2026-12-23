# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

## Head tracking from the player's webcam. Point [member target] at a pivot between the camera rig
## and the [Camera3D], one the game does not move itself, and call [method turn_on] when the player
## turns head tracking on: the head turns and moves the pivot from where it stood, set each frame,
## never added to. The pose is also in [member pose] for a game that applies it itself.
##
## The first time, the tracker locks on: the player looks at the screen and keeps still for a second and a
## half. The view stays where it stood until then, with a screen that says so ([member lock_on_screen]).
## While [member locking_on] is true is a good time for a game to pause.
##
## While tracking is on the node also listens for OpenTrack on UDP [member opentrack_port]: from a
## sender's first packet it follows the sender and lets the webcam go, and one second after the
## last packet it opens the webcam again. The sender's poses are used as it sends them, unless
## [member opentrack_response] is on: it is recentred in the sender, and [method recenter] gives [signal recenter_external] meanwhile.
##
## Every failure is a [member status] with a message, never an error that stops the game: a
## platform the addon has no library for, no camera, a camera that is denied or in use.
class_name HeadshotTracker
extends Node

enum Status {
	## The addon's libraries do not load here, or an XR headset drives the view; the message says which.
	UNAVAILABLE,
	## The nets are loading.
	LOADING,
	## Loaded, the camera closed.
	OFF,
	## The camera is being opened (the player may be looking at the system's question).
	STARTING,
	## The camera is open and no head is followed.
	NO_FACE,
	TRACKING,
	## The camera did not open or stopped; the message says why.
	CAMERA_LOST,
	## The tracker failed and stopped; the message says why.
	FAILED,
}

enum Source {
	## The webcam.
	WEBCAM,
	## An OpenTrack sender on this machine.
	OPENTRACK,
	## An OpenTrack sender on another machine, eased a little more.
	OPENTRACK_REMOTE,
}

## The status changed; the message says why where there is a why.
signal status_changed(status: Status, message: String)
## A centre was taken (by [method recenter], or by the tracker once the head settles), or levelled
## by the camera's measured tilt. With [member keep_centre] the node keeps it itself; a game that
## keeps its own gives it back with [method set_centre].
signal centre_taken(kept: String)
## A recenter found no head within a quarter of a second.
signal centre_missed
## A recenter was asked while an OpenTrack sender is followed, and nothing was done: the sender is
## recentred in the sender. The message is words to show the player.
signal recenter_external(message: String)
## The cameras [method list_cameras] asked for: each a Dictionary with "id" and "label", real
## cameras ahead of virtual ones; empty with why when they could not be listed.
signal cameras_listed(cameras: Array, why: String)
## The poses come from elsewhere now: [member source] is the new one, and the message says why.
signal source_changed(source: Source, message: String)

## Turned and moved by the head, from its transform when the tracker first moved it.
@export var target: Node3D
## Open the camera when the node enters the tree. Off: the nets load ahead, and the camera opens on [method turn_on].
@export var tracking_on := false
## The camera to open, by its id (from [method list_cameras]); empty to take (on Windows) the first that gives a
## picture, a real camera, or a virtual one (NDI's, say) only when there is no real camera, elsewhere the system's default. A change takes effect at
## the next [method turn_on].
@export var camera_id := ""
## The UDP port OpenTrack poses are listened for on while tracking is on; 0 for none.
@export_range(0, 65535) var opentrack_port := 4242:
	set(value):
		if _session:
			var code: int = _session.set_opentrack_port(value)
			if code < 0:
				push_warning("Headshot: %s" % _session.last_error())
				return
		opentrack_port = value
## Listen for OpenTrack on this machine alone (127.0.0.1), so a sender on another machine is not heard. Off by
## default: a phone on the network can send.
@export var opentrack_local_only := false:
	set(value):
		if _session:
			var code: int = _session.set_opentrack_local_only(value)
			if code < 0:
				push_warning("Headshot: %s" % _session.last_error())
				return
		opentrack_local_only = value
## Shape an OpenTrack sender's poses by the response too ([method set_response]). Off by default: OpenTrack has
## curves of its own, and with both the one is on top of the other.
@export var opentrack_response := false:
	set(value):
		if _session:
			var code: int = _session.set_opentrack_response(value)
			if code < 0:
				push_warning("Headshot: %s" % _session.last_error())
				return
		opentrack_response = value
## The camera's diagonal field of view in degrees, or 0 to find it: the one the camera's maker lists, for a camera
## the tracker knows, or else one measured with the camera's tilt a few seconds after it opens. A new
## centre is taken unless the camera is already read at that field of view.
@export_range(0.0, 179.0) var fov_deg := 0.0:
	set(value):
		if not (value >= 0.0 and value < 180.0):
			push_warning("Headshot: a field of view of %s degrees was refused: it must be 0 or over, and under 180" % value)
			return
		if _session:
			var code: int = _session.set_fov(value)
			if code < 0:
				push_warning("Headshot: %s" % _session.last_error())
				return
		fov_deg = value
## Measure the camera's tilt from its first frames and again at each recenter and level the centre by it, so that a lean toward
## the screen moves the view forward however the head was pitched (a turn of the head is read in its
## own frame and turns the view about the vertical either way). Taken when the node enters the tree.
@export var camera_tilt := true
## Keep each camera's centre in user://headshot/centres.cfg, per camera and field of view, and give it
## back when that camera opens.
@export var keep_centre := true
## Show the addon's lock-on screen over the game while the tracker locks on. Off: draw your own from
## [member locking_on], [member lock_on] and [member status].
@export var lock_on_screen := true
## Shown on the lock-on screen to a player who has not locked on after 6 seconds: the place to name the
## button that calls [method recenter] ("Or press R to lock on now.").
@export var lock_on_hint := ""
## The lock-on screen's words while no head is seen. Empty: "Looking for your face", in the language
## of [method TranslationServer.get_locale] (the addon has en, de, es, fr, it, ja, ko, nl, pl, pt, ru, tr,
## uk, zh-Hans and zh-Hant, and uses English for any other). Words set here, and the hint, go through
## [method Object.tr], so a project's own translations of them are used.
@export var lock_on_looking := ""
## Under [member lock_on_looking]. Empty: "Make sure the camera can see you.", in the player's language.
@export var lock_on_looking_more := ""
## The lock-on screen's words while a head is seen and the tracker waits for it to keep still. Empty:
## "Hold still and look at the dot", in the player's language.
@export var lock_on_still := ""
## The lock-on screen's words once locked on, for a moment before it goes. Empty: "Tracking", in the
## player's language.
@export var lock_on_locked := ""
## The lock-on screen's mark, and its brackets once locked on.
@export var lock_on_accent := Color(0.94, 0.65, 0.23)
## The lock-on screen's words and brackets.
@export var lock_on_ink := Color(0.95, 0.94, 0.92)
## What the lock-on screen covers the game with until it locks on; keep it translucent for the game to
## show through.
@export var lock_on_backdrop := Color(0, 0, 0, 0.5)
## An InputMap action that recenters when pressed; empty for none.
@export var recenter_action: StringName = &""
## The crosshair, or any [Control] that marks where the player aims. The head turns the view and not
## the aim, so a crosshair fixed to the middle of the screen marks where the head looks. Set, it is
## centred, while the head moves the view, on where the aim falls in the picture: the first thing a
## ray from the camera, as it would stand without the head, hits within [member reticle_range] (else
## the end of that ray), passing the physics bodies the camera sits in (the player's). It is hidden
## while that point is behind the view. Once the head no longer moves the view (tracking turned off
## and settled, the node closed) it is put back where it was, and shown again if it was hidden here.
@export var reticle: Control:
	set(value):
		if value != reticle:
			_give_back_reticle()
		reticle = value
## How far the aim is followed for something it hits, in metres.
@export var reticle_range := 1000.0
## The physics layers the aim's ray hits.
@export_flags_3d_physics var reticle_mask := 0xFFFFFFFF

var status := Status.OFF
var status_message := ""
## How near the tracker is to its first centre: 0 with no head or one moving, up towards 1 while the head
## keeps still, and exactly 1 once there is a centre, taken or kept. 1 too while an OpenTrack sender is followed.
var lock_on := 0.0
## The webcam is being read and there is no centre yet: the view waits for the player to look at the screen and keep still.
## False again once no head has been seen for 10 seconds, so a covered camera does not keep the game waiting, until one is.
var locking_on := false
var _lock_screen: HeadshotLockOn
## The frames read when the camera opened: none is waited on before its first.
var _frames_at_start := 0
var _no_head_s := 0.0
## Where the poses come from now.
var source := Source.WEBCAM
## How far along the aim [member reticle] is put: to what the ray hit at the last physics step.
var _aim_distance := 0.0
## The reticle is being placed here, and where it stood (its position) before.
var _reticle_taken := false
var _reticle_rest := Vector2.ZERO
## The reticle was hidden here, for the aim being behind the view.
var _reticle_hidden := false
## The pose drawn this frame, or empty while no head is followed and until the tracker has locked on: x, y, z in centimetres and yaw,
## pitch, roll in degrees, relative to the centre (an OpenTrack sender's own centre while one is
## followed), on OpenTrack's axes.
var pose: Dictionary = {}

# Each folder of models goes with its own licence: the Headshot Model Licence in headshot, CC BY 4.0 in geocalib.
const MODELS := ["headshot/pose-c5-int8conv.onnx", "headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "headshot/LICENSE"]
# What camera_tilt needs: GeoCalib's tilt net.
const TILT_MODELS := ["geocalib/geocalib-pinhole-int8w.onnx", "geocalib/LICENSE"]
const CENTRES := "user://headshot/centres.cfg"
# The C API's numbers (headshot_engine.h). Written here rather than read from HeadshotSession so that
# this script still loads where the extension does not.
const STATE_LOADING := 0
const STATE_READY := 1
const STATE_STARTING := 2
const STATE_STARTED := 3
const EVENT_STARTED := 2
const EVENT_START_FAILED := 3
const EVENT_ENDED := 4
const EVENT_CAMERAS := 6
const EVENT_CENTRE_TAKEN := 7
const EVENT_CENTRE_MISSED := 8
const EVENT_ERROR := 11
const EVENT_FAILED := 12
const EVENT_EVENTS_DROPPED := 13
const EVENT_SOURCE := 14
const EVENT_CENTRE_LEVELLED := 15
const EVENT_RECENTER_EXTERNAL := 16
const CAMERA_TILT_ON := 1
const CAMERA_TILT_OFF := 2
const ERR_STATE := -4
# How quickly the view goes back to where it stood once no head is followed, per second.
const SETTLE_PER_S := 3.0
# A lock is not waited for once no head has been seen for this long, until one is: the camera may be covered.
const NO_HEAD_S := 10.0

var _session: Object
var _rested: Node3D
var _rest: Transform3D
var _shown := Transform3D.IDENTITY
var _settled_at_us := 0
var _open_camera := ""


func _enter_tree() -> void:
	if _xr_active():
		_unavailable("an XR headset drives the view")
		return
	if not ClassDB.class_exists(&"HeadshotSession"):
		_unavailable("the addon has no library for %s %s, or it did not load" % [OS.get_name(), Engine.get_architecture_name()])
		return
	var session: Object = ClassDB.instantiate(&"HeadshotSession")
	if not session.available():
		_unavailable(session.unavailable_reason())
		return
	var models := _models_dir(session.version())
	if models.is_empty():
		return
	if session.open({ "models_dir": models, "fov_deg": fov_deg, "camera_tilt": CAMERA_TILT_ON if camera_tilt else CAMERA_TILT_OFF }) < 0:
		_unavailable(session.last_error())
		return
	_session = session
	if opentrack_port != 4242:
		_ask(_session.set_opentrack_port(opentrack_port), false)
	if opentrack_local_only:
		_ask(_session.set_opentrack_local_only(true), false)
	if opentrack_response:
		_ask(_session.set_opentrack_response(true), false)
	_set_status(Status.LOADING, "")
	if tracking_on:
		_ask(_session.start(camera_id), true)


func _exit_tree() -> void:
	_close()
	if status != Status.UNAVAILABLE and status != Status.FAILED:
		_set_status(Status.OFF, "")


func _xr_active() -> bool:
	var xr := XRServer.primary_interface
	return xr != null and xr.is_initialized()


## Opens the camera and follows the head.
func turn_on() -> void:
	tracking_on = true
	if not _session:
		return
	if status == Status.CAMERA_LOST:
		_set_status(Status.STARTING, "")
	_ask(_session.start(camera_id), true)


## Closes the camera; the nets stay loaded.
func turn_off() -> void:
	tracking_on = false
	if source != Source.WEBCAM:
		source = Source.WEBCAM
		source_changed.emit(source, "tracking turned off")
	if not _session:
		return
	if status == Status.CAMERA_LOST:
		_set_status(Status.OFF, "")
	_ask(_session.stop(), true)


## Asks for the cameras there are; [signal cameras_listed] gives them, for a setting the player picks
## [member camera_id] from.
func list_cameras() -> void:
	if _session:
		_ask(_session.list_cameras(), false)
	else:
		cameras_listed.emit([], status_message if status_message else "the tracker is not loaded")


## Makes where the head is now the centre. See also [member recenter_action]. While an OpenTrack
## sender is followed it does nothing and gives [signal recenter_external].
func recenter() -> void:
	if _session:
		_ask(_session.recenter(), false)


## A centre from [signal centre_taken] in an earlier session. One taken at another field of view or by an
## older version is refused, which is normal: the next centre taken replaces it.
func set_centre(kept: String) -> void:
	if _session:
		_ask(_session.set_centre(kept), false)


## The smoothing: [param filter] "off", "accela", "one-euro", "steady" or "headlock", [param amount] from 0 to 1.
func set_smoothing(filter: String, amount: float) -> void:
	if _session:
		_ask(_session.set_smoothing(filter, amount), false)


## How far one axis goes in the game for how far the head went: [param axis] is a HeadshotSession.HEADSHOT_AXIS_
## constant, and [param sensitivity], 0.1 to 5, scales what the curve gives. The curve goes through up to 5 points each
## way, x how far the head is from the centre and y what that becomes at a sensitivity of 1, in degrees or
## centimetres. [param linked] uses [param pos] both ways; a side with no points is one to one. For the webcam's
## poses, and an OpenTrack sender's too with [member opentrack_response]. It lasts until the node leaves the tree and
## does nothing outside it, so set it again in the node's _ready.
func set_response(axis: int, sensitivity: float, linked := true, pos := PackedVector2Array(), neg := PackedVector2Array()) -> void:
	if _session:
		_ask(_session.set_response(axis, sensitivity, linked, pos, neg), false)


## The curves of all six axes at once: "even" (one to one), "cockpit" or "look-behind". The sensitivities stay.
## It lasts until the node leaves the tree, as [method set_response] does.
func set_response_preset(preset: String) -> void:
	if _session:
		_ask(_session.set_response_preset(preset), false)


## The tracker's HeadshotSession, for what this node does not cover; null while unavailable or failed.
func session() -> Object:
	return _session


## A pose as a transform on Godot's axes, which are three.js's: OpenTrack's yaw and sway turn and move the
## other way, as the npm package's README maps them.
static func offset_of(p: Dictionary) -> Transform3D:
	var turn := Basis.from_euler(Vector3(deg_to_rad(p.pitch), deg_to_rad(-p.yaw), deg_to_rad(p.roll)), EULER_ORDER_YXZ)
	return Transform3D(turn, Vector3(-p.x, p.y, p.z) / 100.0)


func _unhandled_input(event: InputEvent) -> void:
	if recenter_action == &"" or not _session:
		return
	if not InputMap.has_action(recenter_action):
		push_warning("Headshot: no InputMap action %s to recenter with" % recenter_action)
		recenter_action = &""
		return
	if event.is_action_pressed(recenter_action):
		recenter()


# (The head moves the view while the game is paused or slowed, as in the other engines.)
func _init() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS


func _process(_delta: float) -> void:
	if not _session:
		return
	# (A game may start its XR interface after this node entered the tree.)
	if _xr_active():
		_close()
		_unavailable("an XR headset drives the view")
		return
	_take_events()
	if not _session:
		return
	var p: Dictionary = _session.poll()
	# (Empty when the session was closed through session(), or the poll failed: once, not every frame.)
	if p.is_empty():
		var why: String = _session.last_error()
		_close()
		_unavailable(why)
		return
	var lost := status == Status.CAMERA_LOST
	match p.state:
		STATE_LOADING:
			if not lost:
				_set_status(Status.LOADING, "")
		STATE_READY:
			if not lost:
				_set_status(Status.OFF, "")
		STATE_STARTING:
			_set_status(Status.STARTING, "")
		STATE_STARTED:
			var from := "" if source == Source.WEBCAM else ("OpenTrack from another machine" if source == Source.OPENTRACK_REMOTE else "OpenTrack")
			_set_status(Status.TRACKING if p.tracking else Status.NO_FACE, from)
	# (On real time: the process delta follows Engine.time_scale, and at 0 the view would never settle.)
	var now_us := Time.get_ticks_usec()
	var real_s := (now_us - _settled_at_us) / 1e6 if _settled_at_us else 0.0
	_settled_at_us = now_us
	lock_on = p.lock_on
	locking_on = p.state == STATE_STARTED and source == Source.WEBCAM and lock_on < 1.0 and p.frames_read > _frames_at_start
	_no_head_s = _no_head_s + real_s if locking_on and not p.tracking else 0.0
	locking_on = locking_on and _no_head_s < NO_HEAD_S
	# (Before there is a centre a pose is the camera's view of the head, which would throw the view aside.)
	pose = _session.pose_at(_session.now_ns()) if lock_on == 1.0 else {}
	_show_lock(real_s, p.state == STATE_STARTED, p.tracking)
	if pose.is_empty():
		_shown = _shown.interpolate_with(Transform3D.IDENTITY, 1.0 - exp(-SETTLE_PER_S * real_s))
	else:
		_shown = offset_of(pose)
	_apply()


func _show_lock(real_s: float, started: bool, tracking: bool) -> void:
	if not lock_on_screen or not started:
		if _lock_screen:
			_lock_screen.clear()
		return
	if not _lock_screen:
		if not locking_on:
			return
		_lock_screen = HeadshotLockOn.new()
		add_child(_lock_screen, false, Node.INTERNAL_MODE_BACK)
	_lock_screen.accent = lock_on_accent
	_lock_screen.ink = lock_on_ink
	_lock_screen.backdrop = lock_on_backdrop
	_lock_screen.step(real_s, locking_on, lock_on, tracking, _lock_on_words())


## The lock-on screen's words as shown: no head, under it, a head keeping still, locked on, and the hint.
func _lock_on_words() -> Array:
	var own := HeadshotLockOn.Words.for_language(TranslationServer.get_locale())
	var words := []
	for i in 4:
		var given: String = [lock_on_looking, lock_on_looking_more, lock_on_still, lock_on_locked][i]
		words.append(tr(given) if given else own[i])
	words.append(tr(lock_on_hint) if lock_on_hint else "")
	return words


func _apply() -> void:
	if target != _rested:
		if _rested:
			_rested.transform = _rest
		_rested = target
		if target:
			_rest = target.transform
	if target:
		target.transform = _rest * _shown
		_place_reticle()


## The camera drawing the view as it would stand without the head's turn and move: the same
## transforms from the target's parent down, with the target at its rest.
func _aim() -> Variant:
	var camera := get_viewport().get_camera_3d() if is_inside_tree() else null
	var parent := target.get_parent_node_3d() if target else null
	if not camera or not parent or not (camera == target or target.is_ancestor_of(camera)):
		return null
	var under_target := target.global_transform.affine_inverse() * camera.global_transform
	return parent.global_transform * _rest * under_target


# (The space is read in the physics step, where it is safe to with physics on a thread of its own.)
func _physics_process(_delta: float) -> void:
	if not _reticle_taken:
		return
	var aim = _aim()
	if aim == null:
		return
	var from: Vector3 = aim.origin
	var to: Vector3 = from - aim.basis.z.normalized() * reticle_range
	var query := PhysicsRayQueryParameters3D.create(from, to, reticle_mask, _bodies_around_camera())
	var hit := target.get_world_3d().direct_space_state.intersect_ray(query)
	_aim_distance = from.distance_to(hit.position) if hit else reticle_range


## The physics bodies the camera hangs under (the player's): a ray from the camera passes them.
func _bodies_around_camera() -> Array[RID]:
	var bodies: Array[RID] = []
	var node: Node = target
	while node:
		if node is CollisionObject3D:
			bodies.append(node.get_rid())
		node = node.get_parent()
	return bodies


func _place_reticle() -> void:
	if not reticle:
		return
	var moved := not _shown.is_equal_approx(Transform3D.IDENTITY)
	if not moved:
		_give_back_reticle()
		return
	var aim = _aim()
	if aim == null:
		return
	if not _reticle_taken:
		_reticle_taken = true
		_reticle_rest = reticle.position
		_aim_distance = 0.0
	var camera := get_viewport().get_camera_3d()
	var distance := _aim_distance if _aim_distance > 0.0 else reticle_range
	var point: Vector3 = aim.origin - aim.basis.z.normalized() * distance
	var behind := camera.is_position_behind(point)
	if behind and not _reticle_hidden and reticle.visible:
		reticle.visible = false
		_reticle_hidden = true
	elif not behind and _reticle_hidden:
		reticle.visible = true
		_reticle_hidden = false
	if behind:
		return
	# (In the reticle's canvas, through its layer's transform, its pivot, scale and turn: the picture's
	# point is in the viewport's.)
	var want := reticle.get_canvas_transform().affine_inverse() * camera.unproject_position(point)
	var centre := reticle.get_global_transform() * (reticle.size * 0.5)
	reticle.global_position += want - centre


## Puts the reticle back where it stood before it was placed here, and shows it if it was hidden here.
func _give_back_reticle() -> void:
	if not _reticle_taken or not is_instance_valid(reticle):
		_reticle_taken = false
		_reticle_hidden = false
		return
	reticle.position = _reticle_rest
	if _reticle_hidden:
		reticle.visible = true
	_reticle_taken = false
	_reticle_hidden = false


func _take_events() -> void:
	var event: Dictionary = _session.next_event()
	# (A handler of a signal below may take this node out of the tree, which closes the session.)
	while _session and not event.is_empty():
		match event.type:
			EVENT_STARTED:
				# (Empty when the camera is closed again already, by a stop asked as it opened.)
				_open_camera = _session.camera().get("id", "")
				_frames_at_start = _session.poll().get("frames_read", 0)
				if keep_centre and not _open_camera.is_empty():
					var kept := _kept_centres().get_value("centres", _centre_key(), "") as String
					if not kept.is_empty():
						_ask(_session.set_centre(kept), false)
			EVENT_START_FAILED, EVENT_ENDED:
				# (With tracking turned off since, this is the camera closing as asked: a stop that caught
				# a start before it opened gives "closed before it was opened".)
				if tracking_on:
					push_warning("Headshot: %s" % event.message)
					_set_status(Status.CAMERA_LOST, event.message)
			EVENT_CENTRE_TAKEN, EVENT_CENTRE_LEVELLED:
				var kept: String = _session.kept()
				if kept.is_empty():
					push_warning("Headshot: the new centre could not be read: %s" % _session.last_error())
					event = _session.next_event()
					continue
				if keep_centre and not _open_camera.is_empty():
					var centres := _kept_centres()
					centres.set_value("centres", _centre_key(), kept)
					var saved := centres.save(CENTRES)
					if saved != OK:
						push_warning("Headshot: the centre could not be saved in %s (%s)" % [CENTRES, error_string(saved)])
				centre_taken.emit(kept)
			EVENT_CENTRE_MISSED:
				centre_missed.emit()
			EVENT_RECENTER_EXTERNAL:
				recenter_external.emit(event.message)
			EVENT_CAMERAS:
				var listed: Array = _session.cameras()
				# (A list that could not be read comes back empty, with why in last_error.)
				var why: String = event.message if not event.message.is_empty() else _session.last_error()
				cameras_listed.emit(listed, why)
			EVENT_SOURCE:
				# (One queued before a turn_off says nothing now.)
				if not tracking_on:
					event = _session.next_event()
					continue
				source = event.count as Source
				# (The webcam opens again some time after it is the source again.)
				_frames_at_start = _session.poll().get("frames_read", 0)
				print("Headshot: %s" % event.message)
				source_changed.emit(source, event.message)
			EVENT_ERROR:
				push_warning("Headshot: %s" % event.message)
			EVENT_EVENTS_DROPPED:
				push_warning("Headshot: %d events were dropped before they were read" % event.count)
			EVENT_FAILED:
				push_error("Headshot head tracking stopped: %s" % event.message)
				_close()
				_set_status(Status.FAILED, event.message)
				return
		if _session:
			event = _session.next_event()


func _close() -> void:
	if _session:
		_session.close()
	_session = null
	source = Source.WEBCAM
	pose = {}
	lock_on = 0.0
	locking_on = false
	_frames_at_start = 0
	_no_head_s = 0.0
	if _lock_screen:
		_lock_screen.clear()
	_shown = Transform3D.IDENTITY
	_give_back_reticle()
	if _rested:
		_rested.transform = _rest
	_rested = null


# A call's code: one the state does not take (a stop with the camera closed) is nothing; a start or
# stop that fails loses the camera; anything else says why in the log.
func _ask(code: int, camera: bool) -> void:
	if code >= 0 or code == ERR_STATE:
		return
	push_warning("Headshot: %s" % _session.last_error())
	if camera:
		_set_status(Status.CAMERA_LOST, _session.last_error())


func _unavailable(why: String) -> void:
	push_warning("Headshot head tracking is off: %s" % why)
	_set_status(Status.UNAVAILABLE, why)


func _set_status(s: Status, message: String) -> void:
	if s == status and message == status_message:
		return
	status = s
	status_message = message
	status_changed.emit(s, message)


# (A centre is kept per camera and field of view: the library refuses one taken at another field of
# view, and one from another camera would be wrong even if taken.)
func _centre_key() -> String:
	return "%s@%s" % [_open_camera.uri_encode(), fov_deg]


func _kept_centres() -> ConfigFile:
	var centres := ConfigFile.new()
	if FileAccess.file_exists(CENTRES):
		var loaded := centres.load(CENTRES)
		if loaded != OK:
			push_warning("Headshot: %s could not be read (%s)" % [CENTRES, error_string(loaded)])
	return centres


## The models on disk, where ONNX Runtime can read them: copied out of the game's files the first
## time, into a folder per version of the addon (a model's name never changes what is in it), and
## again when one there is not the size it should be. Other versions' folders, left by an earlier
## version of the game, are removed.
func _models_dir(version: String) -> String:
	var dir := "user://headshot/models-%s" % version
	DirAccess.make_dir_recursive_absolute(dir)
	for name in MODELS + (TILT_MODELS if camera_tilt else []):
		var from: String = "res://addons/headshot/models/" + name
		var source := FileAccess.open(from, FileAccess.READ)
		if source == null:
			_unavailable("%s could not be read (%s)" % [from, error_string(FileAccess.get_open_error())])
			return ""
		var to: String = dir.path_join(name)
		DirAccess.make_dir_recursive_absolute(to.get_base_dir())
		var there := FileAccess.open(to, FileAccess.READ)
		if there and there.get_length() == source.get_length():
			continue
		var part := FileAccess.open(to + ".part", FileAccess.WRITE)
		if part == null:
			_unavailable("%s.part could not be written (%s)" % [to, error_string(FileAccess.get_open_error())])
			return ""
		part.store_buffer(source.get_buffer(source.get_length()))
		var written := part.get_error()
		part.close()
		# (Every handle on the file is closed before the rename, which Windows refuses while one is open.)
		var back := FileAccess.open(to + ".part", FileAccess.READ)
		var whole := back != null and back.get_length() == source.get_length()
		back = null
		if written != OK or not whole:
			_unavailable("%s.part was not fully written (%s)" % [to, error_string(written)])
			return ""
		there = null
		var renamed := DirAccess.rename_absolute(to + ".part", to)
		if renamed != OK:
			_unavailable("%s could not be put in place (%s)" % [to, error_string(renamed)])
			return ""
	for old in DirAccess.get_directories_at("user://headshot"):
		if old.begins_with("models-") and "user://headshot".path_join(old) != dir:
			_remove_folder("user://headshot".path_join(old))
	return ProjectSettings.globalize_path(dir)


func _remove_folder(folder: String) -> void:
	for sub in DirAccess.get_directories_at(folder):
		_remove_folder(folder.path_join(sub))
	for file in DirAccess.get_files_at(folder):
		var removed := DirAccess.remove_absolute(folder.path_join(file))
		if removed != OK:
			push_warning("Headshot: %s could not be removed (%s)" % [folder.path_join(file), error_string(removed)])
			return
	var gone := DirAccess.remove_absolute(folder)
	if gone != OK:
		push_warning("Headshot: %s could not be removed (%s)" % [folder, error_string(gone)])
