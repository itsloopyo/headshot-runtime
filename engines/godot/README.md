# Headshot for Godot

Webcam head tracking inside a Godot 4.3+ game. Copy `addons/headshot` into your project, add a
`HeadshotTracker` node, set its `target` to a `Node3D` between your camera rig and the `Camera3D`,
and call `turn_on()` when the player turns head tracking on: the pivot turns and leans with the
player's head. No other program runs: the tracker is a library loaded into the game.

The build script builds for Windows x86_64, macOS arm64 and Linux x86_64. On Linux the
camera opens through Video4Linux2.

## Build the addon

```sh
pixi run -e native godot-addon
```

This fills `project/addons/headshot` with the GDExtension (over godot-cpp at the commit
`tools/godot_addon.py` pins), `headshot_engine`, ONNX Runtime, the models and the licences. It
needs CMake and a C++ compiler for this machine, and no Godot. Each folder of models has its own
licence, which must go with it: `models/headshot` holds the Headshot models, under the Headshot
Model Licence, and `models/geocalib` GeoCalib's camera tilt net, which is not a Headshot model: it
is under CC BY 4.0 (copyright 2024 ETH Zurich).

## Use it

| `HeadshotTracker` | |
|---|---|
| `target` | The `Node3D` the head turns and moves. The node sets its transform every frame, from the one it had when the tracker first moved it, so give it a pivot nothing else moves (the demo's `Rig/Pivot`), not a camera the game turns itself. |
| `tracking_on` | Open the camera when the node enters the tree. Off by default: the nets load, and the camera opens on `turn_on()`. |
| `camera_id` | The camera to open, by its id from `list_cameras()`; empty for the system's choice. On Windows that is the first real camera that gives a picture, or a virtual one (NDI's, say) only when there is no real camera. Takes effect at the next `turn_on()`. |
| `opentrack_port` | The UDP port to listen on for OpenTrack while tracking is on. 4242 by default; 0 for none. |
| `opentrack_local_only` | Listen for OpenTrack on 127.0.0.1 only, so a sender on another machine is not heard. Off by default. |
| `set_response_preset(preset)` | The curves of all six axes at once: `"even"` (one to one, the default), `"cockpit"` (28 degrees of yaw looks 100, 22 of pitch 60) or `"look-behind"` (30 of yaw looks 180, with cockpit's pitch). It and `set_response` last until the node leaves the tree, and do nothing outside it. |
| `set_response(axis, sensitivity, linked, pos, neg)` | One axis's sensitivity, 0.1 to 5, and its curve: up to 5 points each way, each the head's degrees or centimetres and what that becomes. A side with no points is one to one. `axis` is a `HeadshotSession.HEADSHOT_AXIS_` constant, and `linked` uses `pos` both ways. |
| `opentrack_response` | Shape an OpenTrack sender's poses with those too. Off by default, since OpenTrack has curves of its own and the two would stack. |
| `list_cameras()` | Asks for the cameras, for a setting the player picks one from: `cameras_listed` gives them. |
| `fov_deg` | The camera's diagonal field of view. 0, the default, finds it from the camera. |
| `camera_tilt` | Measure the camera's tilt from its first frames and again at each recenter and level the centre by it, so leaning toward the screen moves the view forward even if the head was tipped up or down when it was centred. (Turning the head turns the view about the vertical with this on or off.) On by default; off before the node enters the tree turns it off. |
| `keep_centre` | Save the centre in `user://headshot/centres.cfg`, per camera and field of view, and restore it when that camera opens. On by default. |
| `lock_on_screen` | Show the lock-on screen over the game while the tracker locks on (below). On by default. |
| `lock_on_hint` | Shown to a player who has not locked on after 6 seconds: name the button that recenters, which locks on at once ("Or press R to lock on now."). Empty by default. |
| `lock_on_looking`, `lock_on_looking_more`, `lock_on_still`, `lock_on_locked` | The lock-on screen's other words: while no head is seen, under that, while the head keeps still, and once locked on. Empty by default, which shows the addon's own words in the language of `TranslationServer.get_locale()`: English, German, Spanish, French, Italian, Japanese, Korean, Dutch, Polish, Brazilian Portuguese, Russian, Turkish, Ukrainian and Chinese (simplified and traditional), and English for any other. Words set here go through `tr()`, like the hint. |
| `lock_on_accent`, `lock_on_ink`, `lock_on_backdrop` | The lock-on screen's colours: the mark (and the brackets once locked on), the words and brackets, and what covers the game until it locks on. Keep the backdrop translucent. |
| `lock_on` | How near the tracker is to its first centre: 0 with no head or one moving, rising while the head keeps still, exactly 1 once there is a centre. |
| `locking_on` | The webcam is open and there is no centre yet. A good time to pause the game. |
| `recenter_action` | An InputMap action that recenters when pressed. The demo makes `headshot_recenter`, on R and the pad's Back button. |
| `reticle` | A `Control` (the crosshair) to keep where the aim falls in the picture, since the head turns the view and not the aim. It is moved only while the head moves the view, and hidden while the aim point is behind the view. Once the head no longer moves the view, or the node closes, it goes back to where it was (and is shown). The aim's ray passes through the physics bodies the camera sits under (the player's). |
| `reticle_range` | How far the aim is followed for something it hits, in metres (1000). |
| `reticle_mask` | The physics layers the aim's ray hits (all). |
| `turn_on()`, `turn_off()` | Open and close the camera. |
| `recenter()` | Sets the centre to where the head is now. While an OpenTrack sender is followed it does nothing and gives `recenter_external`. |
| `set_centre(kept)` | Gives back a centre from `centre_taken` (a centre taken, or levelled by the camera's tilt), for a game that keeps its own. |
| `set_smoothing(filter, amount)` | `"off"`, `"accela"`, `"one-euro"`, `"steady"` or `"headlock"`, amount 0 to 1. |
| `status`, `status_message` | `UNAVAILABLE`, `LOADING`, `OFF`, `STARTING`, `NO_FACE`, `TRACKING`, `CAMERA_LOST` or `FAILED`, and why. |
| `pose` | This frame's pose, or empty while no head is followed and until the tracker has locked on. |
| `source` | `WEBCAM`, `OPENTRACK` or `OPENTRACK_REMOTE`: where the poses come from now. |
| Signals | `status_changed(status, message)`, `centre_taken(kept)`, `centre_missed`, `recenter_external(message)`, `cameras_listed(cameras, why)` (each a Dictionary with `id` and `label`), `source_changed(source, message)`. |

The first time a camera is used the tracker locks on: the player looks at the middle of the screen
and keeps still for a second and a half, and that is the centre. The view stays where it stood
until then, and the lock-on screen shows a mark to look at and brackets that close in on it. It
takes no input and runs while the game is paused. With a centre kept for the camera it does not
show. If no head is seen for 10 seconds it goes away until one is, so a covered camera does not block
the game. It draws over the game's menus too: turn `lock_on_screen` off while one is open if you would
rather it waited. To draw your own, turn `lock_on_screen` off and read `locking_on`, `lock_on`
and `status`.

`pose` has `x`, `y`, `z` in centimetres and `yaw`, `pitch`, `roll` in degrees, relative to the
centre (an OpenTrack sender's own centre while one is followed), on OpenTrack's axes.
`HeadshotTracker.offset_of(pose)` is the transform the node applies: yaw and sway reversed, as the
npm package's README maps them for three.js, whose axes are Godot's. While no head is followed the
pivot eases back to where it stood. The node runs while the game is paused, as the other engines'
trackers do: its `process_mode` is Always unless the scene sets another, and child nodes that
inherit theirs run while paused too.

Every failure is a status or a log line, and the game runs on: a platform the
addon has no library for, no camera, a camera denied or in use. On Windows, every library in the
addon, ONNX Runtime included, is built with the C runtime linked in, and none of them loads the
Visual C++ runtime's DLLs (`MSVCP140.dll`, `VCRUNTIME140.dll`).
While an XR headset drives the view (checked every frame) the node is `UNAVAILABLE` and does nothing.
`HeadshotSession` (the class the node drives) is the C API one to one, for a game that wants its
own handling.

The node copies the models to `user://headshot/` the first time, because ONNX Runtime reads them
from disk.

The centre is levelled by the camera's tilt, measured from the camera's first frames and again at each recenter: turn
`camera_tilt` off to skip that, and with it measuring the field of view.

## OpenTrack

While tracking is on, the node also listens on UDP `opentrack_port` (4242) for OpenTrack's packets,
so it works with any OpenTrack compatible tracker. From a sender's first packet the node follows it
and closes the webcam; one second after the last packet it opens the webcam again. The sender's
poses are used as it sends them (or shaped, with `opentrack_response`), and it is recentred in the sender: `recenter()` does nothing
meanwhile and gives `recenter_external(message)`, with a message to show the player.
`set_smoothing`'s filters are not used on the sender's poses: a sender on this machine is only
eased between frames, and one on another machine gets cameraunlock-core's remote smoothing (0.15).
If another program holds the port, the node tries again every half second, and logs the reason
once.

## Exporting

- Add `addons/headshot/models/headshot/*` and `addons/headshot/models/geocalib/*` to the export preset's
  filter for non-resource files, so the models are in the exported game.
- macOS: set the export preset's `privacy/camera_usage_description`. Without one the library refuses to
  open the camera, because macOS ends an app that asks for the camera without saying why.

## Test

```sh
HEADSHOT_REPLAY_HCR=<the golden's clip> pixi run -e native godot-test
```

It pushes a recording's frames in through `HeadshotSession` and holds the poses to the native
tracker's golden (`crates/headshot-native/tests/data/shake-golden.json`) with the camera's tilt
off, then checks the demo scene and the node load, and that the node hands on a centre levelled
by the tilt it measures from the frames.
