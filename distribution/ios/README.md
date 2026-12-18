# Headshot for native iPhone and iPad apps

Head tracking by the front camera, inside an app: `HeadshotEngine.framework` is the engine library
the C library package has, with the same C API, reading on Core ML. It needs iOS 17 or later.

| Path | What it is |
|---|---|
| `HeadshotEngine.framework` | The library, its header `headshot_engine.h` and a module map. From Swift, `import HeadshotEngine`. |
| `nets/` | The Core ML nets, compiled, in `headshot` with their licence. |
| `licenses/` | The licences that ship with the app. |
| `version.txt` | The version this is. |

The header's opening comment gives the rules, and
[the C library's README](https://github.com/itsloopyo/headshot-runtime/blob/main/distribution/c-library/README.md)
says how a game uses the API: the session, the pose and its axes, the centre, and what to show the
player. What differs here:

- Embed and sign `HeadshotEngine.framework` in the app. It is for devices, not the simulator.
- Copy `nets` into the app's bundle as a folder (a folder reference in Xcode, which keeps its
  folders), and give its path as `models_dir`. The nets in it are compiled already.
- Leave `coreml_dir` and `onnxruntime_path` NULL. There is no ONNX Runtime on iOS:
  an `onnxruntime_path` or `HEADSHOT_BACKEND_ONNX_RUNTIME` is refused, and a net Core ML cannot
  load ends the session with `HEADSHOT_EVENT_FAILED`. One whose read fails goes over to Core ML's
  CPU, and ends the session if that fails too.
- Set `fov_deg` to the front camera's diagonal field of view in the format opened, whose size
  `HEADSHOT_EVENT_STARTED` gives (`AVCaptureDeviceFormat.videoFieldOfView` is the horizontal one).
- The app's Info.plist needs `NSCameraUsageDescription`. Without it `headshot_session_start`
  returns `HEADSHOT_ERR_CAMERA_TEXT`.
- Ship what is in `licenses`.

A start with no camera id opens the front camera. Its frames are turned level with
the ground as the device is turned, whatever way up the app draws: with the screen's rotation
locked and the player lying down, the head is on its side in them. Center Stage is turned off for
the app. When iOS takes the camera, as it does when the app goes to the background, the session
says `HEADSHOT_EVENT_ENDED`: start it again once that event has come and the app is active.
Before the event a start is refused, as the camera still counts as open.

The camera's tilt (`camera_tilt`) is the front camera's, read from the device's gravity through
Core Motion, with the device upright or on its side: there is no tilt net on iOS. The centre is
levelled once the device has been held still for a second after the camera starts, again each
time the frames turn with the device and at each recenter, and again when the device is held still tipped more than
10 degrees from where it was levelled. A device lying flat from the start is levelled once it has
been held upright or on its side. `HEADSHOT_EVENT_ERROR` says why it is not levelled: frames pushed
in with `headshot_session_push_frame` and cameras other than the front one never are; Core Motion
gave no reading within 2 s of the camera starting; or no reading has been still enough to level
by for 5 s, said once for each start and each turn of the frames.
