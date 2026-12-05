# Headshot for Unreal

Webcam head tracking inside an Unreal Engine game. Put the built plugin in your project's `Plugins`
folder, and call `TurnOn` on the Headshot subsystem when the player turns head tracking on: the
player's view turns and leans with their head. No other program runs: the tracker is a library
loaded into the game.

The build script knows Windows x86_64, macOS arm64 and Linux x86_64. On Linux the tracker does
not open a camera.

## Build the plugin

```sh
pixi run -e native unreal-plugin
```

This stages `headshot_engine`, ONNX Runtime, the C header, the models and the licences into
`Headshot/`, then Unreal's BuildPlugin compiles it into `target/unreal/Headshot`, which is the
plugin to copy into a project. It needs Unreal Engine 5.8 (`UE_ROOT`, or where Epic's launcher
installs it). Each folder of models has its own licence, which must go with it: `Models/headshot`
holds the Headshot models, under the Headshot Model Licence, and `Models/geocalib` GeoCalib's
camera tilt net, which is not a Headshot model: it is under CC BY 4.0 (copyright 2024 ETH Zurich).

## Use it

`UHeadshotSubsystem` is a game instance subsystem, so there is one per game, from C++
(`GetGameInstance()->GetSubsystem<UHeadshotSubsystem>()`) or Blueprints (Get Headshot Subsystem).
The nets load when the game starts; no camera opens until `TurnOn`. The centre is levelled by the camera's tilt,
measured from the camera's first frames: `bCameraTilt` in the game's config turns that off.

| `UHeadshotSubsystem` | |
|---|---|
| `TurnOn()`, `TurnOff()` | Open and close the camera. |
| `Recenter()` | Makes where the head is now the centre. Bind it to an action in the game's input (Enhanced Input or the old input). |
| `SetSmoothing(Filter, Amount)` | `"off"`, `"accela"`, `"one-euro"`, `"steady"` or `"hold"`, amount 0 to 1. |
| `SetFovDeg(FovDeg)` | The camera's diagonal field of view, 56 until set. A change takes a new centre. |
| `CameraId` | The camera to open, by its `Id`; empty for the system's choice: on Windows the first that gives a picture, a real camera, or a virtual one (NDI's, say) only when there is no real camera. Taken at the next `TurnOn()`. |
| `ListCameras()`, `OnCamerasListed` | Asks for the cameras, each an `Id` and a `Label`, for a picker that sets `CameraId`; the delegate gives them, or why not. |
| `SetOpenTrackPort(Port)`, `GetOpenTrackPort()` | The UDP port OpenTrack poses are listened for on while tracking is on; 4242 until set, 0 for none. |
| `SetOpenTrackLocalOnly(bLocalOnly)`, `GetOpenTrackLocalOnly()` | Listen for OpenTrack on 127.0.0.1 alone, so a sender on another machine is not heard. False by default. |
| `GetSource()`, `OnSourceChanged` | Webcam, OpenTrack (a sender on this machine) or OpenTrackRemote (one on another machine), and why it changed. |
| `bCameraTilt` | Measure the camera's tilt from its first frames and level the centre by it, so that a lean toward the screen moves the view forward however the head was pitched (a turn of the head is read in its own frame and turns the view about the vertical either way). On by default. Read from the game's config when the game starts: `bCameraTilt=False` under `[/Script/Headshot.HeadshotSubsystem]` in `Config/DefaultGame.ini` turns it off. |
| `bKeepCentre` | Keep each camera's centre in `GameUserSettings.ini`, per camera and field of view, and give it back when that camera opens. On by default. |
| `bApplyToView` | Turn and move the first local player's view. On by default; off, the game reads `GetPose` and applies it itself. |
| `SetCentre(Kept)` | Gives back a centre from `OnCentreTaken` (a centre taken, or levelled by the camera's tilt), for a game that keeps its own. |
| `GetStatus()`, `GetStatusMessage()`, `OnStatusChanged` | Unavailable, Loading, Off, Starting, NoFace, Tracking, CameraLost or Failed, and why. |
| `GetPose(Pose)`, `GetViewOffset()` | This frame's pose on OpenTrack's axes, and the offset the view is moved by. |
| `OnCentreTaken`, `OnCentreMissed` | A centre was taken, or levelled by the camera's tilt; a recenter found no head. |
| `GetAimScreenPosition(ScreenPosition)` | Where the aim falls on the viewport, in pixels, for the crosshair (below): the middle while the head does not move the view; false while it is behind the view or there is no local player. |
| `ReticleRange`, `ReticleChannel` | How far the aim is followed for a hit, in centimetres, 100000 (1 km) until set; the trace channel it hits on, Visibility until set. |

The view is moved by a camera modifier on the first local player's camera manager, after the
camera manager has placed the camera, so spring arms and other camera code do not undo it and it
never adds up. It is put on at priority 255, the last, so it runs after the camera shakes and the
game's own modifiers, unless one of those went on at 255 before it. It is put on again when the
player's camera manager changes. It turns and moves the view in the view's own space: `FHeadshotPose::ToView` is the
mapping (yaw, pitch and heave as they are; roll, sway and surge the other way). While no head is
followed the view eases back to where it stood.

The head turns the view and not the aim, so a crosshair fixed to the middle of the screen marks
where the head looks. The aim is the view as the camera manager placed it, before the modifier
moved it. Once `GetAimScreenPosition` has been called, the subsystem's tick traces a line along
the aim on `ReticleChannel` while the head moves the view, passing the player's own pawn, and the
call projects the first hit within `ReticleRange` (or the line's end) through the view the player
sees, with the player controller's `ProjectWorldLocationToScreen`. A crosshair widget calls it each tick and puts
itself there; a UMG position is the pixel position divided by the viewport's scale (Get Viewport
Scale). While the head does not move the view (tracking off or no face, settled), the aim falls
in the middle and no line is traced. With no modifier on the player's camera (the tracker not
loaded) the aim is the camera's own view, which also falls in the middle.

While tracking is on, the subsystem follows an OpenTrack sender on the OpenTrack port from its
first packet in place of the webcam, with the status message "OpenTrack" or "OpenTrack from
another machine", and opens the webcam again one second after the last packet. `Recenter()` takes
the sender's next pose as the centre, with no `OnCentreTaken` or `OnCentreMissed`, as that centre is
not one to keep.

Every failure is a status or a log line (`LogHeadshot`), and the game runs on: a platform the
plugin has no library for, no camera, a camera denied or in use, a second game instance in the same
process (play-in-editor with several players, where the first one made has the tracker). A dedicated
server makes no subsystem. While an XR headset drives the view (checked every
frame) the subsystem is `Unavailable` and does nothing.

`FHeadshotSession` has a call for each of the C API's, for a game that wants its own handling. Its
pose leaves out the C API's quaternion, and its poll the latency figures.

Unreal's NNE plugin ships its own ONNX Runtime. This plugin loads its own by full path, and the
golden test runs with NNE's loaded in the same process.

## Test

```sh
HEADSHOT_REPLAY_HCR=<the shake1-dedup clip> pixi run -e native unreal-test
```

The golden and subsystem tests open a session, so they run only when `HEADSHOT_GOLDEN` is set,
as the task sets it; in a game's own test runs they note that and pass. The task runs the
plugin's automation tests in `project/` from the command line: the axes, a recording's
frames pushed in through `FHeadshotSession` held to the native tracker's golden
(`crates/headshot-native/tests/data/shake-golden.json`) with the camera's tilt off, the subsystem
loading, leaving the view where it stood and levelling the centre by the tilt it measures from
frames pushed in, and the parts `GetAimScreenPosition` is made of (the modifier keeping the aim,
the trace passing the pawn to a wall, the point seen through the head-moved view, and the
subsystem finding the aim of a local player and tracing it only while the head moves the view).
The projection itself is not run there: it needs a game viewport, which the test run has none of.
