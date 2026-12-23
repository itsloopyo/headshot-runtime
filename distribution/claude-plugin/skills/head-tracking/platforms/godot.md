# Godot

The Godot side of each step in SKILL.md. In release.json the package is `godot`: the addon,
which is a GDExtension (the class `HeadshotSession`) and `HeadshotTracker`, a node written in
GDScript over it. Once installed, `addons/headshot/README.md` lists everything the node offers.

## Tell the user first

- On a system the addon has no library for, the game runs and the node's status is
  `UNAVAILABLE`. It has none for iPhone, iPad, Android or the web: an export for those has no
  head tracking.

## Look

- The project is the folder with `project.godot`.
- The Godot version is in `project.godot`, under `[application]`, in
  `config/features=PackedStringArray("4.x", ...)`. The addon needs Godot 4.3 or later. On an
  older version, or a Godot 3 project (`config_version` below 5), tell the user and stop.
- The installed version is in `addons/headshot/version.txt`. `headshot_tracker.gd` and
  `headshot.gdextension` in `addons/headshot` are what show the folder is Headshot's. No such
  folder means no Headshot.
- Search the project for `HeadshotTracker`, `headshot_tracker.gd` and `HeadshotPivot`: wiring
  that is already there is kept.
- The view is the `Camera3D` the player sees through. Note whether the game's code turns or
  moves that camera itself (mouse look written to its rotation).
- If a camera addon or script sets the camera's global transform every frame, a pivot above the
  camera is overwritten. Tell the user that this set-up needs the head applied after that
  addon, which the skill does not do yet, and stop.
- A crosshair is a `Control` in the middle of the screen. One drawn another way (a sprite, a
  shader, `_draw`) is not placed by the node: tell the user it will mark where the head looks.
- Whether the game's scripts are C# (a `.csproj` beside `project.godot`). The node is a GDScript
  class: ask whether to write the wiring in a GDScript of its own (recommended) or in C#.

## Put the addon in place

The download holds `addons/headshot`. It becomes the project's `addons/headshot`, replaced
whole, with the Godot editor closed. The addon is a GDExtension, not an editor plugin: there is
nothing to enable under Project Settings, Plugins.

Godot can leave a copy of the addon's library beside it with `~` before its name. If the project
is under git, add `addons/headshot/bin/*/~*` to the `.gitignore` in the project's folder so that
such a copy is never committed.

The licences are in `addons/headshot/licenses`, and each folder of models in
`addons/headshot/models` (`headshot`, `geocalib`) also has its own licence in it.

## Wire it up

**Already set up.** If `HeadshotTracker` and `HeadshotPivot` are there, keep them: check that
the node's `target` is the pivot and the camera sits directly under it, and go on only for what
is missing. One session runs at a time in a process, so never have two `HeadshotTracker` nodes
in the tree at once.

**The view.** Add one `HeadshotTracker` node to the scene that holds the player's camera, and
set its `target` to a pivot for the head. In a scene file the node is a `Node` with the addon's
script:

```
[ext_resource type="Script" path="res://addons/headshot/headshot_tracker.gd" id="..."]

[node name="HeadshotTracker" type="Node" parent="." node_paths=PackedStringArray("target")]
script = ExtResource("...")
target = NodePath("...")
```

- Add a `Node3D` named `HeadshotPivot` in the camera's place: a child of the camera's old
  parent, with the camera's old transform. Move the camera under it, with an identity
  transform. The head turns and moves the pivot, so the pivot has to sit below every node the
  game turns or moves, with the camera directly under it.
- If the game's code turns or moves the `Camera3D` itself, that code has to move to a node above
  the pivot. Add a `Node3D` named `CameraLook` above `HeadshotPivot`, give it the camera's old
  transform, give the pivot an identity transform, and change the code so that it turns
  `CameraLook` instead of the camera.
- Update every reference to the camera's old path: `$` and `%` paths, `get_node` calls,
  exported `NodePath`s, `AnimationPlayer` tracks and `RemoteTransform3D`s.

**The setting.** Leave the node's `tracking_on` off. The game's head tracking setting calls
`turn_on()` and `turn_off()`, and applies the saved choice when the scene loads.

**The camera.** `list_cameras()` asks for the cameras, and `cameras_listed(cameras, why)` gives
them, each a Dictionary with `id` and `label`, once the node has loaded. Fill the Camera choice
from it, and set the node's `camera_id` to the chosen id (`""` for Automatic) before
`turn_on()`.

**Recenter.** Add an InputMap action named `headshot_recenter`, on a key and on a pad button if
the game uses a pad, and set the node's `recenter_action` to `&"headshot_recenter"`. The node
then recenters when it is pressed. Write the action into `project.godot`'s `[input]` section in
the form of the entries already there. If there is none to take the form from, add it in code
when the game starts, with `InputMap.add_action` and `InputMap.action_add_event`.

**Locking on.** The node shows its own lock-on screen (`lock_on_screen`, on by default) and leaves
the view alone until it has locked on. Set `lock_on_hint` to name the recenter action's key ("Or
press R to lock on now."), translated if the game is. The other words are the addon's own, in the
game's locale; `lock_on_looking`, `lock_on_looking_more`, `lock_on_still` and `lock_on_locked`
replace them. The colours are `lock_on_accent`,
`lock_on_ink` and `lock_on_backdrop`. `locking_on` is true meanwhile: pause on it
if the game has to wait.

**The status.** The node's `status` and `status_message` hold the state and why, and
`status_changed(status, message)` says when they change: read the two once after connecting.
`Status.NO_FACE`, the camera open and no head in sight, comes with no message: show "No face" for
it. While an OpenTrack sender is followed the message is "OpenTrack" (or "OpenTrack from another
machine"), and `source_changed(source, message)` says when that starts and stops. Meanwhile
`recenter()` does nothing and `recenter_external(message)` gives a message to show the player, who
recenters in the sender instead.

**The crosshair.** If the game draws a crosshair as a `Control` in the middle of the screen, set
the node's `reticle` to it: the node then puts it each frame where the aim falls in the picture
while the head moves the view, hides it while that is behind the view, and puts it back where it
stood when the head no longer moves the view. Set `reticle_mask` to the physics layers the
game's shots hit if they are not all of them.

**OpenTrack and XR.** The node's `opentrack_port` is the UDP port, 4242 by default, and 0
listens on none. `opentrack_local_only` listens on 127.0.0.1 alone; off by default, so a phone on
the network can send. While an XR headset drives the view the node does nothing by itself: leave XR
alone.

**Exporting.** The models are not Godot resources, so an export leaves them out unless the
preset includes them. In every preset in `export_presets.cfg`, add
`addons/headshot/models/headshot/*` and `addons/headshot/models/geocalib/*` to `include_filter`
(comma separated, keeping what is there). If the project has no export presets yet, tell the
user to add the two filters when they make one. The licences in `addons/headshot/licenses` are
not in an export: they go with the game's own notices. A macOS preset needs
`privacy/camera_usage_description`, a sentence saying the camera is used for head tracking:
without one the library refuses to open the camera.

## Upgrades

The lines that apply name the Godot addon, its node `HeadshotTracker` or `HeadshotSession`, or
the C library `headshot_engine` it is built on.

The script keeps its path and its uid (`headshot_tracker.gd.uid`), so scenes that use
`HeadshotTracker` keep their reference. The node removes the models older versions left
in `user://headshot/` itself. Check that each export preset's `include_filter` has the two
filters from "Exporting", and add any that is missing.

## Report

Do not open the project with Godot from the command line: Godot 4.7.2 headless crashes on
leaving an import whose scan found a GDExtension, so the first open is the user's, in the
editor. Tell them to open the project, then run the scene with the camera in it (F6) or the
whole game (F5), since the setting and the recenter key work only in a running game. What ships
with the game: `addons/headshot`, with the export filters above.
