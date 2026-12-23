# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

# The addon in Godot, without a camera: the pose on Godot's axes; a recording's frames pushed in
# through HeadshotSession give the lines the tracker program gave for it
# (crates/headshot-native/tests/data/shake-golden.json), as crates/headshot-engine/tests/session.rs
# holds the C functions to; then the demo scene loads, and a HeadshotTracker node copies out its
# models, loads them and leaves its target where it stood with tracking off, and its reticle marks
# where the aim falls with the head turned. Exits 1 on any difference.
#
#     HEADSHOT_REPLAY_HCR=<the golden's clip, a .hcr that tools/record_hcr.py recorded>
#     godot --headless --path engines/godot/project --script res://tests/push_frames.gd
extends SceneTree

const GAP_MS := 230
const FRAMES := 89

var failures := 0
var finished := []


func check(ok: bool, what: String) -> void:
	if not ok:
		failures += 1
		printerr("FAIL: ", what)


func ok(code: int, session: HeadshotSession) -> void:
	check(code == 0, "a call returned %d: %s" % [code, session.last_error()])


func wait_for(session: HeadshotSession, type: int, within_ms: int) -> Array:
	var until := Time.get_ticks_msec() + within_ms
	var seen := []
	while Time.get_ticks_msec() < until:
		var e := session.next_event()
		if e.is_empty():
			OS.delay_msec(5)
		elif e.type == type:
			return seen
		else:
			check(e.type != HeadshotSession.HEADSHOT_EVENT_FAILED, "the session failed: %s" % e.message)
			seen.append(e)
	check(false, "no event %d within %d ms; saw %s" % [type, within_ms, seen])
	return seen


func r3(v: float) -> float:
	return roundf(v * 1000.0) / 1000.0


func near(want: Vector3, got: Vector3, what: String) -> void:
	check(want.distance_to(got) < 1e-4, "%s: want %s, got %s" % [what, want, got])


func pose(fields: Dictionary) -> Dictionary:
	var p := { "x": 0.0, "y": 0.0, "z": 0.0, "yaw": 0.0, "pitch": 0.0, "roll": 0.0 }
	p.merge(fields, true)
	return p


func axes() -> void:
	# Yaw 30: the view (-z) turns toward +x. Pitch 20: toward +y. Roll 10: up leans toward -x.
	# Sway 5 cm: -x. Heave 3 cm: +y. Surge 4 cm: +z, back from the screen on both.
	var forward := Vector3(0, 0, -1)
	near(Vector3(0.5, 0, -0.8660254), HeadshotTracker.offset_of(pose({ "yaw": 30.0 })).basis * forward, "yaw 30")
	near(Vector3(0, 0.3420201, -0.9396926), HeadshotTracker.offset_of(pose({ "pitch": 20.0 })).basis * forward, "pitch 20")
	near(Vector3(-0.1736482, 0.9848077, 0), HeadshotTracker.offset_of(pose({ "roll": 10.0 })).basis * Vector3.UP, "roll 10")
	near(Vector3(-0.05, 0.03, 0.04), HeadshotTracker.offset_of(pose({ "x": 5.0, "y": 3.0, "z": 4.0 })).origin, "x 5, y 3, z 4")
	finished.append("axes")


func _initialize() -> void:
	axes()
	check(HeadshotSession.available(), "the engine library: %s" % HeadshotSession.unavailable_reason())
	if failures == 0:
		golden()
	# (The node goes in once the tree is running, at the first frame.)


func _process(_delta: float) -> bool:
	if failures == 0:
		var demo: Node = load("res://demo/demo.tscn").instantiate()
		check(demo.get_node("HeadshotTracker") is HeadshotTracker, "the demo scene has its tracker")
		demo.free()
		lock_on()
		tracker_node()
	if failures == 0:
		reticle()
	# (A script error ends a function where it stands and the run goes on, so each part says it got to its end.)
	check(finished == ["axes", "golden", "lock_on", "tracker", "reticle"], "every part ran to its end: %s" % [finished])
	print("%s: %d failed" % ["push_frames", failures])
	quit(1 if failures > 0 else 0)
	return true


func lock_on() -> void:
	for case in [["de_AT", "Dein Gesicht wird gesucht"], ["pt_BR", "Procurando seu rosto"], ["zh_TW", "正在尋找你的臉"], ["zh_Hant_HK", "正在尋找你的臉"], ["zh_CN", "正在寻找你的脸"], ["xx", "Looking for your face"]]:
		check(HeadshotLockOn.Words.for_language(case[0])[0] == case[1], "the words for %s" % case[0])
	var tracker := HeadshotTracker.new()
	var locale := TranslationServer.get_locale()
	TranslationServer.set_locale("de_DE")
	check(tracker._lock_on_words()[0] == "Dein Gesicht wird gesucht", "the game's language: %s" % [tracker._lock_on_words()])
	tracker.lock_on_looking = "Wo bist du?"
	tracker.lock_on_hint = "Oder R."
	var given := tracker._lock_on_words()
	check(given[0] == "Wo bist du?" and given[1] == "Achte darauf, dass die Kamera dich sehen kann." and given[4] == "Oder R.", "words given win: %s" % [given])
	TranslationServer.set_locale("en")
	tracker.lock_on_looking = ""
	tracker.lock_on_hint = ""
	var words := tracker._lock_on_words()
	check(words == ["Looking for your face", "Make sure the camera can see you.", "Hold still and look at the dot", "Tracking", ""], "English: %s" % [words])
	TranslationServer.set_locale(locale)
	tracker.free()
	var hinted := words.duplicate()
	hinted[4] = "Or press R."
	var screen := HeadshotLockOn.new()
	root.add_child(screen)
	screen.step(0.3, true, 0.0, false, words)
	check(not screen.visible, "a lock waited for a moment is not shown")
	screen.step(0.3, true, 0.0, false, words)
	check(screen.visible and screen.title == "Looking for your face", "then it is: %s" % screen.title)
	screen.step(0.1, true, 0.4, true, hinted)
	check(screen.title == "Hold still and look at the dot" and screen.more == "" and is_equal_approx(screen.near, 0.4), "a head seen: %s" % screen.title)
	screen.step(0.4, true, 0.4, false, hinted)
	check(screen.title == "Hold still and look at the dot", "a flicker of the head changes no words")
	screen.step(0.2, true, 0.0, false, hinted)
	check(screen.title == "Looking for your face", "a head gone does")
	screen.step(6.0, true, 0.2, true, hinted)
	check(screen.more == "Or press R.", "six seconds seen with no lock, and the hint: %s" % screen.more)
	screen.step(0.1, false, 1.0, true, words)
	check(screen.visible and screen.locked and screen.title == "Tracking", "locked on")
	screen.step(0.7, false, 1.0, true, words)
	screen.step(0.1, false, 1.0, true, words)
	check(not screen.visible and not screen.locked, "and gone")
	screen.step(0.1, false, 1.0, true, words)
	check(not screen.visible, "a tracker with a centre shows nothing")
	screen.free()
	finished.append("lock_on")


func golden() -> void:
	var session := HeadshotSession.new()
	# (The tracker program's golden was made with the camera's tilt unmeasured.)
	ok(session.open({ "models_dir": ProjectSettings.globalize_path("res://addons/headshot/models"), "camera_tilt": HeadshotSession.HEADSHOT_CAMERA_TILT_OFF }), session)
	# A response set and taken back: the poses below are one to one with the head, as the golden's.
	ok(session.set_response(HeadshotSession.HEADSHOT_AXIS_YAW, 2.0, false, PackedVector2Array([Vector2(30, 90)]), PackedVector2Array([Vector2(20, 40)])), session)
	ok(session.set_response(HeadshotSession.HEADSHOT_AXIS_YAW, 1.0, true, PackedVector2Array()), session)
	ok(session.set_response_preset("cockpit"), session)
	ok(session.set_response_preset("even"), session)
	ok(session.set_opentrack_response(true), session)
	check(session.set_response_preset("nope") == HeadshotSession.HEADSHOT_ERR_ARGUMENT, "a preset there is not was taken")
	check(session.set_response(HeadshotSession.HEADSHOT_AXIS_YAW, 9.0, true, PackedVector2Array()) == HeadshotSession.HEADSHOT_ERR_ARGUMENT, "a sensitivity of 9 was taken")
	wait_for(session, HeadshotSession.HEADSHOT_EVENT_READY, 60000)
	check(session.poll().state == HeadshotSession.HEADSHOT_STATE_READY, "ready")
	ok(session.set_smoothing("off", 0.0, 0.0, 0.0, ""), session)

	var clip := FileAccess.open(OS.get_environment("HEADSHOT_REPLAY_HCR"), FileAccess.READ)
	check(clip != null, "HEADSHOT_REPLAY_HCR names a .hcr clip")
	if clip == null:
		return
	clip.big_endian = true
	check(clip.get_32() == 0x48435231, "a .hcr clip")
	clip.get_32()
	var w := clip.get_32()
	var h := clip.get_32()
	var began := Time.get_ticks_msec()
	var t0 := HeadshotSession.now_ns()
	var frames := []
	var kept_first := ""
	var refused := 0
	var centred := false
	for i in FRAMES:
		clip.get_64()
		clip.get_64()
		var luma := clip.get_buffer(w * h)
		var wait := began + GAP_MS * i - Time.get_ticks_msec()
		if wait > 0:
			OS.delay_msec(wait)
		var read_before: int = session.poll().frames_read
		ok(session.push_frame(luma, w, w, h, t0 + GAP_MS * 1000000 * i), session)
		var until := Time.get_ticks_msec() + 10000
		var p := session.poll()
		while p.frames_read == read_before and Time.get_ticks_msec() < until:
			OS.delay_msec(2)
			p = session.poll()
		var centre = null
		var kept := false
		var e := session.next_event()
		while not e.is_empty():
			match e.type:
				HeadshotSession.HEADSHOT_EVENT_CENTRE_TAKEN:
					centre = "taken"
					kept = true
					if kept_first.is_empty():
						kept_first = session.kept()
						check(not kept_first.is_empty(), "a kept centre: %s" % session.last_error())
				HeadshotSession.HEADSHOT_EVENT_CENTRE_MISSED:
					centre = "missed"
				HeadshotSession.HEADSHOT_EVENT_CENTRE_REFUSED:
					refused += 1
				_:
					check(false, "an event the test does not expect: %d %s" % [e.type, e.message])
			e = session.next_event()
		if p.frames_read == read_before:
			continue
		centred = centred or centre == "taken"
		check((p.lock_on == 1.0) == centred, "frame %d: lock_on %s" % [frames.size(), p.lock_on])
		frames.append({ "tracking": p.tracking, "centre": centre, "kept": kept, "pose": p.pose })
		match frames.size():
			10, 45:
				ok(session.recenter(), session)
			35:
				ok(session.set_fov(62.0), session)
				centred = false
			55:
				ok(session.set_centre(kept_first), session)
	OS.delay_msec(300)
	var e := session.next_event()
	while not e.is_empty():
		refused += int(e.type == HeadshotSession.HEADSHOT_EVENT_CENTRE_REFUSED)
		e = session.next_event()
	session.close()
	check(refused == 1, "one kept centre refused at the wrong field of view, not %d" % refused)

	var path := ProjectSettings.globalize_path("res://").path_join("../../../crates/headshot-native/tests/data/shake-golden.json")
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
	check(parsed is Dictionary, "the golden at %s" % path)
	if not parsed is Dictionary:
		return
	var want: Array = parsed.frames
	check(frames.size() == want.size(), "%d frames read, and the tracker program read %d" % [frames.size(), want.size()])
	for i in mini(frames.size(), want.size()):
		var g: Dictionary = frames[i]
		var expected: Dictionary = want[i]
		var same: bool = g.tracking == expected.tracking and g.centre == expected.centre and g.kept == expected.kept and (g.pose == null) == (expected.pose == null)
		if same and g.pose != null:
			for k in ["x", "y", "z", "yaw", "pitch", "roll"]:
				same = same and absf(r3(g.pose[k]) - expected.pose[k]) <= 0.002
			same = same and g.pose.recentered == expected.pose.recentered
		check(same, "frame %d: the tracker program wrote %s, the session gave %s" % [i, expected, g])
	print("%d frames as the tracker program read them" % frames.size())
	finished.append("golden")


func tracker_node() -> void:
	# (As on a player's first launch: the node copies the models out itself.)
	var copied := "user://headshot/models-%s" % HeadshotSession.version()
	for name in HeadshotTracker.MODELS + HeadshotTracker.TILT_MODELS:
		for file in [copied.path_join(name), copied.path_join(name) + ".part"]:
			if FileAccess.file_exists(file):
				check(DirAccess.remove_absolute(file) == OK, "%s removed" % file)
	# (And as after an upgrade: an older version's models, which the node removes.)
	var older := "user://headshot/models-0.0.0-test"
	DirAccess.make_dir_recursive_absolute(older.path_join("geocalib"))
	DirAccess.make_dir_recursive_absolute(older.path_join("headshot"))
	FileAccess.open(older.path_join("headshot/pose-c3-int8conv.onnx"), FileAccess.WRITE).store_string("old")
	FileAccess.open(older.path_join("geocalib/LICENSE"), FileAccess.WRITE).store_string("old")
	var tracker := HeadshotTracker.new()
	var head := Node3D.new()
	head.position = Vector3(1, 2, 3)
	root.add_child(head)
	tracker.target = head
	var seen := []
	tracker.status_changed.connect(func(s: HeadshotTracker.Status, _m: String) -> void: seen.append(s))
	root.add_child(tracker)
	check(tracker.session() != null, "the tracker's session opened: %s" % tracker.status_message)
	if tracker.session() == null:
		return
	var until := Time.get_ticks_msec() + 60000
	while tracker.status != HeadshotTracker.Status.OFF and Time.get_ticks_msec() < until:
		tracker._process(0.016)
		OS.delay_msec(20)
	check(seen == [HeadshotTracker.Status.LOADING, HeadshotTracker.Status.OFF], "loading, then off: %s" % [seen])
	check(not DirAccess.dir_exists_absolute(older), "an older version's models removed")
	for name in ["headshot/LICENSE", "geocalib/geocalib-pinhole-int8w.onnx", "geocalib/LICENSE"]:
		var from := FileAccess.open("res://addons/headshot/models/" + name, FileAccess.READ)
		var there := FileAccess.open(copied.path_join(name), FileAccess.READ)
		check(from != null and there != null and there.get_length() == from.get_length(), "%s copied out whole" % name)
	check(head.position == Vector3(1, 2, 3) and head.basis == Basis.IDENTITY, "nothing moves with tracking off")
	level_centre(tracker)
	tracker.free()
	head.free()
	finished.append("tracker")


# By default the session measures the camera's tilt from the frames pushed in, and the node hands on the
# levelled centre as it does a centre taken.
func level_centre(tracker: HeadshotTracker) -> void:
	var centres := []
	tracker.centre_taken.connect(func(kept: String) -> void: centres.append(kept))
	var clip := FileAccess.open(OS.get_environment("HEADSHOT_REPLAY_HCR"), FileAccess.READ)
	check(clip != null, "HEADSHOT_REPLAY_HCR names a .hcr clip")
	if clip == null:
		return
	clip.big_endian = true
	clip.get_32()
	var count := clip.get_32()
	var w := clip.get_32()
	var h := clip.get_32()
	var frames := clip.get_position()
	# The clip again from its start once it ends: the tilt is measured behind every other
	# thread, which on a busy machine has taken over a minute.
	for i in 1500:
		if i % count == 0:
			clip.seek(frames)
		clip.get_64()
		clip.get_64()
		ok(tracker.session().push_frame(clip.get_buffer(w * h), w, w, h, HeadshotSession.now_ns()), tracker.session())
		OS.delay_msec(100)
		tracker._process(0.1)
		if i == 10:
			tracker.recenter()
		if not centres.is_empty() and centres.back().begins_with("{\"version\":4,"):
			break
	check(centres.size() >= 2 and centres[0].begins_with("{\"version\":3,") and centres.back().begins_with("{\"version\":4,"),
		"a centre taken, then levelled: %s" % [centres])


func reticle() -> void:
	# The player's body holds the look node, turned and raised, which holds the pivot (at a rest of its
	# own) and the camera, set back under it; the aim looks down the look node's -z, to a wall 4.9 m
	# off. The crosshair, scaled about its own middle, is on a scaled HUD layer.
	var body := CharacterBody3D.new()
	var capsule := CollisionShape3D.new()
	capsule.shape = CapsuleShape3D.new()
	body.add_child(capsule)
	# (A part of the player in front of the camera, as with a camera behind the player.)
	var in_front := CollisionShape3D.new()
	var block := BoxShape3D.new()
	block.size = Vector3(4, 4, 0.2)
	in_front.shape = block
	in_front.position = Vector3(0, 1.6, -1.5)
	body.add_child(in_front)
	var look := Node3D.new()
	look.position = Vector3(0, 1.6, 0)
	body.add_child(look)
	var pivot := Node3D.new()
	pivot.position = Vector3(0.1, 0, 0)
	pivot.rotation = Vector3(0, deg_to_rad(5.0), 0)
	look.add_child(pivot)
	var camera := Camera3D.new()
	camera.position = Vector3(0, 0, 0.3)
	pivot.add_child(camera)
	var wall := StaticBody3D.new()
	var shape := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = Vector3(40, 40, 0.2)
	shape.shape = box
	wall.add_child(shape)
	var layer := CanvasLayer.new()
	layer.scale = Vector2(0.5, 0.5)
	layer.offset = Vector2(3, 2)
	var mark := Control.new()
	mark.size = Vector2(20, 20)
	mark.pivot_offset = Vector2(10, 10)
	mark.scale = Vector2(2, 2)
	mark.position = Vector2(7, 9)
	layer.add_child(mark)
	root.add_child(body)
	camera.make_current()
	# (The clean camera, as the aim: straight down -z from the look node and the pivot's rest. The wall
	# is put in place before it goes in: the physics server has a body where it was added until a step.)
	var clean := look.global_transform * pivot.transform * camera.transform
	wall.position = clean.origin - clean.basis.z * 5.0
	wall.basis = clean.basis
	root.add_child(wall)
	root.add_child(layer)
	var tracker := HeadshotTracker.new()
	tracker.target = pivot
	tracker.reticle = mark
	root.add_child(tracker)
	var on_screen := func() -> Vector2: return mark.get_global_transform_with_canvas() * (mark.size * 0.5)

	tracker._apply()
	check(mark.position == Vector2(7, 9) and mark.visible, "with the head not moving the view the crosshair is left alone: %s" % mark.position)
	tracker._physics_process(0.016)
	check(tracker._aim_distance == 0.0, "and no ray is cast for it")

	tracker._shown = HeadshotTracker.offset_of(pose({ "yaw": 20.0, "x": 5.0, "pitch": -8.0 }))
	tracker._apply()
	tracker._physics_process(0.016)
	check(is_equal_approx(tracker._aim_distance, 4.9), "the aim's ray passes the player's body and stops at the wall: %s" % tracker._aim_distance)
	tracker._apply()
	var want := camera.unproject_position(clean.origin - clean.basis.z * 4.9)
	check(on_screen.call().distance_to(want) < 0.5, "turned and leant, the crosshair's middle is on the aim's point: %s, want %s" % [on_screen.call(), want])
	var middle := root.get_visible_rect().size * 0.5
	check(want.distance_to(middle) > 0.1 * middle.x, "and that is away from the middle: %s of %s" % [want, middle])

	tracker._shown = HeadshotTracker.offset_of(pose({ "yaw": 120.0 }))
	tracker._apply()
	check(not mark.visible, "hidden with the aim behind the view")
	tracker._shown = Transform3D.IDENTITY
	tracker._apply()
	check(mark.visible and mark.position == Vector2(7, 9), "given back where it stood, and shown, once the head no longer moves the view: %s" % mark.position)

	tracker._shown = HeadshotTracker.offset_of(pose({ "yaw": 120.0 }))
	tracker._apply()
	tracker._close()
	check(mark.visible and mark.position == Vector2(7, 9), "given back and shown when the tracker closes: %s" % mark.position)
	tracker.free()
	for node in [body, wall, layer]:
		node.free()
	finished.append("reticle")
