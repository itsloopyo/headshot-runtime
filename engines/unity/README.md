# Headshot for Unity

Webcam head tracking inside a Unity game. Add the package, put a `HeadshotTracker` on your camera
rig, point its `pivot` at a transform between the rig and the camera, and call `TurnOn()` when the
player turns head tracking on. The head then turns and leans the camera. No other program runs:
the tracker is a library loaded into the game.

## Build the package

```sh
pixi run -e native unity-package
```

This fills `com.itsloopyo.headshot` with the engine library and ONNX Runtime under
`Plugins/<system>`, the models under `Runtime/Resources/Headshot`, and the licences under
`Licenses~`, for the machine it runs on. It needs no Unity. Then add the package to a project by
its folder (Package Manager, "Add package from disk"). Each folder of models under
`Runtime/Resources/Headshot` has its own licence, the `LICENSE.txt` in it, which must go with it:
`headshot` holds the Headshot models, under the Headshot Model Licence, and `geocalib` GeoCalib's
camera tilt net, which is not a Headshot model: it is under CC BY 4.0 (copyright 2024 ETH Zurich).

## Use it

| `HeadshotTracker` | |
|---|---|
| `pivot` | The transform the head turns and moves. It is set afresh each frame from where it first stood, never added to, so use one the game does not move itself. |
| `trackingOn` | Open the camera when enabled. Off by default: the nets load ahead, and no camera opens until `TurnOn()`. |
| `cameraId` | The camera to open, by its `Id`; empty for the system's choice. On Windows that is the first real camera that gives a picture, or a virtual one (NDI's, say) only when there is no real camera. Takes effect at the next `TurnOn()`. |
| `ListCameras()`, `CamerasListed` | Asks for the cameras, each an `Id` and a `Name`, for a picker that sets `cameraId`; the event gives them, or why not. |
| `FovDeg` | The camera's diagonal field of view. 0, the default, finds it from the camera. Changing it means a new centre, unless the camera is already read at that field of view. |
| `OpenTrackPort` | The UDP port to listen on for OpenTrack while tracking is on. 4242 by default; 0 for none. |
| `OpenTrackLocalOnly` | Listen for OpenTrack on 127.0.0.1 only, so a sender on another machine is not heard. False by default. |
| `SetResponsePreset(preset)` | The curves of all six axes at once: `"even"` (one to one, the default), `"cockpit"` (28 degrees of yaw looks 100, 22 of pitch 60) or `"look-behind"` (30 of yaw looks 180, with cockpit's pitch). Call it once the tracker is enabled, and again after it is disabled and enabled. |
| `SetResponse(axis, sensitivity, pos, neg)` | One axis's sensitivity, 0.1 to 5, and its curve: up to 5 points each way, each the head's degrees or centimetres and what that becomes. A side with no points is one to one. With `neg` left out, `pos` is used both ways. |
| `OpenTrackResponse` | Shape an OpenTrack sender's poses with those too. Off by default, since OpenTrack has curves of its own and the two would stack. |
| `Source`, `SourceChanged` | Webcam, OpenTrack (a sender on this machine) or OpenTrackRemote (one on another machine), and why it changed. |
| `cameraTilt` | Measure the camera's tilt from its first frames and again at each recenter and level the centre by it, so leaning toward the screen moves the view forward even if the head was tipped up or down when it was centred. (Turning the head turns the view about the vertical with this on or off.) On by default; off before the tracker is enabled turns it off. |
| `keepCentre` | Save the centre in `PlayerPrefs`, per camera and field of view, and restore it when that camera opens. |
| `lockOnScreen` | Show the lock-on screen over the game while the tracker locks on (below). On by default. |
| `lockOnText` | The lock-on screen's words. Each left empty shows the package's own, in the player's language: English, German, Spanish, French, Italian, Japanese, Korean, Dutch, Polish, Brazilian Portuguese, Russian, Turkish, Ukrainian and Chinese (simplified and traditional), and English for any other. `hint` is empty by default, and is shown to a player who has not locked on after 6 seconds: name the button that recenters, which locks on at once ("Or press R to lock on now."). |
| `lockOnLanguage` | The language of the package's own words, as a tag such as `de` or `pt-BR`, for a game with a language setting of its own. Empty by default: the system's (`Application.systemLanguage`). |
| `lockOnColours` | The lock-on screen's colours: `accent` for the mark (and the brackets once locked on), `ink` for the words and brackets, and `backdrop` for what covers the game until it locks on. Keep the backdrop translucent. |
| `LockOn` | How near the tracker is to its first centre: 0 with no head or one moving, rising while the head keeps still, exactly 1 once there is a centre. |
| `LockingOn` | The webcam is open and there is no centre yet. A good time to pause the game. |
| `TurnOn()`, `TurnOff()`, `Recenter()`, `SetSmoothing(filter, amount)` | Bind `Recenter()` to an action in the game's input. |
| `CentreTaken`, `SetCentre(kept)` | For a game that saves the centre itself. The event gives each centre as it is taken or levelled by the camera's tilt, and `SetCentre` gives a saved one back. |
| `Status`, `StatusMessage`, `StatusChanged` | Unavailable, Loading, Off, Starting, NoFace, Tracking, CameraLost or Failed, with why. |
| `Pose`, `HasPose` | This frame's pose on OpenTrack's axes, for a game that applies it itself. `HasPose` is false while no head is followed and until the tracker has locked on. |
| `reticle`, `reticleRange`, `reticleLayers` | The crosshair, put where the aim falls while the head moves the view (below); how far the aim is followed for a hit, 1000 m by default; the layers it hits, all but Ignore Raycast by default. |
| `TryGetAimScreenPoint(out point)` | Where the aim falls in the picture this frame, in the camera's pixels from the bottom left, for a crosshair the game draws itself (from `OnGUI`, say, at `Screen.height - point.y` with `GUI.matrix` left as it is); the middle of the picture while the head does not move the view; false while the aim's point is behind the view. |

The first time a camera is used the tracker locks on: the player looks at the middle of the screen
and keeps still for a second and a half, and that is the centre. The view stays where it stood
until then, and the lock-on screen shows a mark to look at and brackets that close in on it. It
takes no input and runs while the game is paused. With a centre kept for the camera it does not
show. If no head is seen for 10 seconds it goes away until one is, so a covered camera does not block
the game. It draws over the game's menus too: turn `lockOnScreen` off while one is open if you would
rather it waited. To draw your own, turn `lockOnScreen` off and read `LockingOn`, `LockOn` and
`Status`. The screen is drawn with IMGUI, so the package depends on Unity's built-in IMGUI module.

`HeadshotTracker.ToUnity` turns a pose into a position and rotation on Unity's axes. A failure of
any kind becomes a `Status` or a log line; the game runs on. With an XR headset driving the view
(checked every frame) the tracker stays `Unavailable`. While no head is followed the pivot eases
back to where it stood. While tracking is on, the tracker follows an OpenTrack sender on
`OpenTrackPort` from its first packet in place of the webcam, with `StatusMessage` "OpenTrack" or
"OpenTrack from another machine", and opens the webcam again one second after the last packet. The
sender's poses are used as it sends them (or shaped, with `OpenTrackResponse`), and it is recentred in the sender: `Recenter()` does
nothing meanwhile and raises `RecenterExternal(message)`, with a message to show the player. On
Windows, both libraries, ONNX Runtime included, are built with the C runtime linked in, and neither
loads the Visual C++ runtime's DLLs (`MSVCP140.dll`, `VCRUNTIME140.dll`). `HeadshotSession` has a
call for each of the C API's, for a game that wants its own handling; its pose leaves out the C
API's quaternion.

The head turns the view and not the aim, so a crosshair fixed to the middle of the screen marks
where the head looks. Give the crosshair's `RectTransform` to `reticle` (it has to be on a Screen
Space canvas; one on a World Space canvas is left alone, with a warning). While the head moves the
view, its pivot is put each frame where the aim falls in the picture: the camera under `pivot`, as
it would stand with the pivot at rest, sends a ray forward, and the first collider it hits on
`reticleLayers` within `reticleRange`, or the ray's end, is projected through the camera the
player sees. The ray skips triggers and the player's own colliders, which are those on the
nearest object at or above the camera with a Rigidbody or a CharacterController and everything
under it; anything else the aim should pass through has to be left out of `reticleLayers`. The
crosshair is hidden while the point is behind the view. Once the view is back where it stood
(tracking off or no face, settled, or the tracker closed), the crosshair goes back to where it
was, and is shown again only if the tracker hid it. Until the head moves the view, the tracker
leaves it alone and casts no ray. A crosshair that is not a UI element (drawn from `OnGUI`, say)
is drawn where `TryGetAimScreenPoint` puts the same point, and not drawn while it returns false.
The package depends on Unity's built-in Physics and UI modules for this.

The tracker copies the models to `Application.persistentDataPath/headshot/` the first time,
because ONNX Runtime reads them from disk.

The centre is levelled by the camera's tilt, measured from the camera's first frames and again at each recenter: turn
`cameraTilt` off to skip that, and with it measuring the field of view.

The `Demo` sample builds a scene in code: T turns tracking on and off, R recenters.

## Test

The package is for every Unity LTS line from 2021.3 on: 2021.3, 2022.3, 6000.0 and 6000.3. `unity-test` runs its
editor tests, with the Demo sample compiled beside them, in the newest installed editor of each of those lines and of
every other line installed from 2021.3 on, and fails if any editor reports a failed test, a test that did not run, a
compiler error or warning in the package or the sample, or an error exit. `publish-engines` runs it before it
publishes the packages:

```sh
HEADSHOT_REPLAY_HCR=<the golden's clip> pixi run -e native unity-test
```

It needs an activated Unity licence and the four editors, either where Unity Hub installs them or under a folder named
in `UNITY_EDITORS` (Unity's command line tool's `unity install <version> -d <folder>` puts one there).
Each editor gets its own project in `target/unity-test/<version>`, which can also be opened in that editor to work on
the package. A new LTS line goes in `LTS` in `tools/unity_test.py`; a line Unity no longer supports comes out of it
and out of `package.json`'s `"unity"` together.
