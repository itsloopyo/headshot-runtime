# Headshot for Unreal

Webcam head tracking inside an Unreal Engine game. Put the built plugin in your project's `Plugins`
folder, and call `TurnOn` on the Headshot subsystem when the player turns head tracking on: the
player's view turns and leans with their head. No other program runs: the tracker is a library
loaded into the game.

The build script knows Windows x86_64, macOS arm64 and Linux x86_64. On Linux the
camera opens through Video4Linux2.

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
measured from the camera's first frames and again at each recenter: `bCameraTilt` in the game's config turns that off, and with it measuring the field of view.

| `UHeadshotSubsystem` | |
|---|---|
| `TurnOn()`, `TurnOff()` | Open and close the camera. |
| `Recenter()` | Sets the centre to where the head is now. Bind it to an action in the game's input (Enhanced Input or the old input). |
| `SetSmoothing(Filter, Amount)` | `"off"`, `"accela"`, `"one-euro"`, `"steady"` or `"headlock"`, amount 0 to 1. |
| `SetFovDeg(FovDeg)` | The camera's diagonal field of view, or 0, as it is until set, to find it from the camera. Changing it means a new centre, unless the camera is already read at that field of view. |
| `CameraId` | The camera to open, by its `Id`; empty for the system's choice. On Windows that is the first real camera that gives a picture, or a virtual one (NDI's, say) only when there is no real camera. Takes effect at the next `TurnOn()`. |
| `ListCameras()`, `OnCamerasListed` | Asks for the cameras, each an `Id` and a `Label`, for a picker that sets `CameraId`; the delegate gives them, or why not. |
| `SetOpenTrackPort(Port)`, `GetOpenTrackPort()` | The UDP port to listen on for OpenTrack while tracking is on. 4242 until set; 0 for none. |
| `SetOpenTrackLocalOnly(bLocalOnly)`, `GetOpenTrackLocalOnly()` | Listen for OpenTrack on 127.0.0.1 only, so a sender on another machine is not heard. False by default. |
| `SetResponsePreset(Preset)` | The curves of all six axes at once: `"even"` (one to one, the default), `"cockpit"` (28 degrees of yaw looks 100, 22 of pitch 60) or `"look-behind"` (30 of yaw looks 180, with cockpit's pitch). |
| `SetResponse(Axis, Sensitivity, bLinked, Pos, Neg)` | One axis's sensitivity, 0.1 to 5, and its curve: up to 5 points each way, each the head's degrees or centimetres and what that becomes. A side with no points is one to one. `bLinked` uses `Pos` both ways. |
| `SetOpenTrackResponse(bOn)`, `GetOpenTrackResponse()` | Shape an OpenTrack sender's poses with those too. Off by default, since OpenTrack has curves of its own and the two would stack. |
| `GetSource()`, `OnSourceChanged` | Webcam, OpenTrack (a sender on this machine) or OpenTrackRemote (one on another machine), and why it changed. |
| `bCameraTilt` | Measure the camera's tilt from its first frames and again at each recenter and level the centre by it, so leaning toward the screen moves the view forward even if the head was tipped up or down when it was centred. (Turning the head turns the view about the vertical with this on or off.) On by default. Read from the game's config when the game starts: `bCameraTilt=False` under `[/Script/Headshot.HeadshotSubsystem]` in `Config/DefaultGame.ini` turns it off. |
| `bKeepCentre` | Save the centre in `GameUserSettings.ini`, per camera and field of view, and restore it when that camera opens. On by default. |
| `bLockOnScreen` | Show the lock-on screen over the game while the tracker locks on (below). On by default. |
| `LockOnHint` | Shown to a player who has not locked on after 6 seconds: name the button that recenters, which locks on at once ("Or press R to lock on now."). Empty by default. |
| `LockOnText` | The lock-on screen's other words: `Looking`, `LookingMore`, `Still` and `Locked`. Each left empty, as they are by default, shows the plugin's own words in the player's language (`LockOnLanguage`): English, German, Spanish, French, Italian, Japanese, Korean, Dutch, Polish, Brazilian Portuguese, Russian, Turkish, Ukrainian and Chinese (simplified and traditional), and English for any other. |
| `LockOnLanguage` | The language of the plugin's own words, as a tag such as `de` or `pt-BR`. Empty by default: the current culture's in a game localized into more than one culture, otherwise the system's. Read from the config section above, and may be set later; it is read when the lock-on screen comes up. |
| `LockOnAccent`, `LockOnInk`, `LockOnBackdrop` | The lock-on screen's colours, linear: the mark (and the brackets once locked on), the words and brackets, and what covers the game until it locks on. Keep the backdrop translucent. Read from the config section above, and may be set later. |
| `GetLockOn()` | How near the tracker is to its first centre: 0 with no head or one moving, rising while the head keeps still, exactly 1 once there is a centre. |
| `IsLockingOn()` | The webcam is open and there is no centre yet. A good time to pause the game. |
| `bApplyToView` | Turn and move the first local player's view. On by default; off, the game reads `GetPose` and applies it itself. |
| `SetCentre(Kept)` | Gives back a centre from `OnCentreTaken` (a centre taken, or levelled by the camera's tilt), for a game that keeps its own. |
| `GetStatus()`, `GetStatusMessage()`, `OnStatusChanged` | Unavailable, Loading, Off, Starting, NoFace, Tracking, CameraLost or Failed, and why. |
| `GetPose(Pose)`, `GetViewOffset()` | This frame's pose on OpenTrack's axes (false while no head is followed and until the tracker has locked on), and the offset the view is moved by. |
| `OnCentreTaken`, `OnCentreMissed` | A centre was taken, or levelled by the camera's tilt; a recenter found no head. |
| `OnRecenterExternal(Message)` | `Recenter()` was called while an OpenTrack sender is followed, so nothing was done. Show the message to the player. |
| `GetAimScreenPosition(ScreenPosition)` | Where the aim falls on the viewport, in pixels, for the crosshair (below): the middle while the head does not move the view; false while it is behind the view or there is no local player. |
| `ReticleRange`, `ReticleChannel` | How far the aim is followed for a hit, in centimetres, 100000 (1 km) until set; the trace channel it hits on, Visibility until set. |

The first time a camera is used the tracker locks on: the player looks at the middle of the screen
and keeps still for a second and a half, and that is the centre. The view stays where it stood
until then, and the lock-on screen shows a mark to look at and brackets that close in on it. It
takes no input and runs while the game is paused. With a centre kept for the camera it does not
show. If no head is seen for 10 seconds it goes away until one is, so a covered camera does not block
the game. It draws over the game's menus too: turn `bLockOnScreen` off while one is open if you would
rather it waited. To draw your own, set
`bLockOnScreen` to false (or `bLockOnScreen=False` in the config section above) and read
`IsLockingOn`, `GetLockOn` and `GetStatus`.

The view is moved by a camera modifier on the first local player's camera manager, after the camera
manager has placed the camera, so spring arms and other camera code do not undo it, and it never
builds up from frame to frame. It is put on at priority 255, the last, so it runs after the camera
shakes and the game's own modifiers, unless one of those went on at 255 before it. It is put on
again when the player's camera manager changes. It turns and moves the view in the view's own
space: `FHeadshotPose::ToView` is the mapping (yaw, pitch and heave as they are; roll, sway and
surge the other way). While no head is followed the view eases back to where it stood.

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
another machine", and opens the webcam again one second after the last packet. The sender's poses
are used as it sends them (or shaped, with `SetOpenTrackResponse`), and it is recentred in the sender: `Recenter()` does nothing meanwhile
and broadcasts `OnRecenterExternal`.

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
HEADSHOT_REPLAY_HCR=<the golden's clip> pixi run -e native unreal-test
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
