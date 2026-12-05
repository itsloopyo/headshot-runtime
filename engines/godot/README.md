# Headshot for Godot

Webcam head tracking inside a Godot 4.3+ game. Copy `addons/headshot` into your project, add a
`HeadshotTracker` node, set its `target` to a `Node3D` between your camera rig and the `Camera3D`,
and call `turn_on()` when the player turns head tracking on: the pivot turns and leans with the
player's head. No other program runs: the tracker is a library loaded into the game.

The build script builds for Windows x86_64, macOS arm64 and Linux x86_64. On Linux the tracker
does not open a camera (frames can still be pushed in).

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
| `camera_id` | The camera to open, by its id from `list_cameras()`; empty for the system's choice: on Windows the first that gives a picture, a real camera, or a virtual one (NDI's, say) only when there is no real camera. Taken at the next `turn_on()`. |
| `opentrack_port` | The UDP port OpenTrack poses are listened for on while tracking is on, 4242 by default; 0 for none. |
| `opentrack_local_only` | Listen for OpenTrack on 127.0.0.1 alone, so a sender on another machine is not heard. Off by default. |
| `list_cameras()` | Asks for the cameras, for a setting the player picks one from: `cameras_listed` gives them. |
| `fov_deg` | The camera's diagonal field of view. 56 by default. |
| `camera_tilt` | Measure the camera's tilt from its first frames and level the centre by it, so that a lean toward the screen moves the view forward however the head was pitched (a turn of the head is read in its own frame and turns the view about the vertical either way). On by default; off before the node enters the tree turns it off. |
| `keep_centre` | Keep each camera's centre in `user://headshot/centres.cfg`, per camera and field of view, and give it back when that camera opens. On by default. |
| `recenter_action` | An InputMap action that recenters when pressed. The demo makes `headshot_recenter`, on R and the pad's Back button. |
| `reticle` | A `Control` (the crosshair) to keep where the aim falls in the picture, since the head turns the view and not the aim. Placed only while the head moves the view, and hidden while the aim's point is behind it; put back where it stood (and shown) once the head no longer does or the node closes. The aim's ray passes the physics bodies the camera hangs under (the player's). |
| `reticle_range` | How far the aim is followed for something it hits, in metres (1000). |
| `reticle_mask` | The physics layers the aim's ray hits (all). |
| `turn_on()`, `turn_off()` | Open and close the camera. |
| `recenter()` | Makes where the head is now the centre. |
| `set_centre(kept)` | Gives back a centre from `centre_taken` (a centre taken, or levelled by the camera's tilt), for a game that keeps its own. |
| `set_smoothing(filter, amount)` | `"off"`, `"accela"`, `"one-euro"`, `"steady"` or `"hold"`, amount 0 to 1. |
| `status`, `status_message` | `UNAVAILABLE`, `LOADING`, `OFF`, `STARTING`, `NO_FACE`, `TRACKING`, `CAMERA_LOST` or `FAILED`, and why. |
| `pose` | This frame's pose, or empty while no head is followed. |
| `source` | `WEBCAM`, `OPENTRACK` or `OPENTRACK_REMOTE`: where the poses come from now. |
| Signals | `status_changed(status, message)`, `centre_taken(kept)`, `centre_missed`, `cameras_listed(cameras, why)` (each a Dictionary with `id` and `label`), `source_changed(source, message)`. |

`pose` has `x`, `y`, `z` in centimetres and `yaw`, `pitch`, `roll` in degrees, relative to the
centre, on OpenTrack's axes. `HeadshotTracker.offset_of(pose)` is the transform the node applies:
yaw and sway reversed, as the npm package's README maps them for three.js, whose axes are Godot's.
While no head is followed the pivot eases back to where it stood. The node runs while the game is
paused, as the other engines' trackers do: its `process_mode` is Always unless the scene sets
another, and nodes put under it that inherit theirs run while paused too.

Every failure is a status or a log line, and the game runs on: a platform the
addon has no library for, no camera, a camera denied or in use. On Windows, every library in the
addon, ONNX Runtime included, is built with the C runtime linked in, and none of them loads the
Visual C++ runtime's DLLs (`MSVCP140.dll`, `VCRUNTIME140.dll`).
While an XR headset drives the view (checked every frame) the node is `UNAVAILABLE` and does nothing.
`HeadshotSession` (the class the node drives) is the C API one to one, for a game that wants its
own handling.

The node copies the models to `user://headshot/` the first time, because ONNX Runtime reads them
from disk.

The centre is levelled by the camera's tilt, measured from the camera's first frames: set
`camera_tilt` off to leave it as taken.

## OpenTrack

While tracking is on, the node also listens on UDP `opentrack_port` (4242) for OpenTrack's packets,
so it works with any OpenTrack compatible tracker. From a sender's first packet the node follows it
and closes the webcam; one second after the last packet it opens the webcam again. The sender's
first pose is the centre, and `recenter()` takes its next, with no `centre_taken` or
`centre_missed`, as the sender's centre is not one to keep. Its poses get none of `set_smoothing`'s
filters: a sender on this machine is only eased between frames, and one on another machine gets
cameraunlock-core's remote smoothing (0.15). If another program holds the port, the node tries it
again every half second and logs why it failed once.

## Exporting

- Add `addons/headshot/models/headshot/*` and `addons/headshot/models/geocalib/*` to the export preset's
  filter for non-resource files, so the models are in the exported game.
- macOS: set the export preset's `privacy/camera_usage_description`. Without one the library refuses to
  open the camera, because macOS ends an app that asks for the camera without saying why.

## Test

```sh
HEADSHOT_REPLAY_HCR=<the shake1-dedup clip> pixi run -e native godot-test
```

It pushes a recording's frames in through `HeadshotSession` and holds the poses to the native
tracker's golden (`crates/headshot-native/tests/data/shake-golden.json`) with the camera's tilt
off, then checks the demo scene and the node load, and that the node hands on a centre levelled
by the tilt it measures from the frames.
