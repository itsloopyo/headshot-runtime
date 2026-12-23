# Headshot Android library

Head tracking for an Android app, by the front camera: `HeadshotSession`, which opens the camera
itself, and under it `HeadshotTracker`, which reads camera frames the app hands it. Both are Kotlin
over a JNI library, `libheadshot_jni.so`.

## What is here

| Path | What it is |
|---|---|
| `jniLibs/arm64-v8a`, `jniLibs/armeabi-v7a` | `libheadshot_jni.so` for each ABI. |
| `kotlin/com/itsloopyo/headshot` | The Kotlin sources: `HeadshotSession`, and the parts it is made of, `HeadshotTracker`, `HeadshotCentre`, `HeadshotFill`, `HeadshotPicture`, `HeadshotExposure`, `HeadshotStanding`, `HeadshotCamera`, `HeadshotSmoother` and `HeadshotNative`, and `HeadshotResponse`, the response curves. Each member is described where it is declared. |
| `models/` | `headshot/`: the three models `HeadshotTracker.MODELS` names, with their licence. |
| `version.txt` | The version this is. |
| `LICENSE`, `THIRD-PARTY-NOTICES.md`, `licenses/` | The licences that ship with the app. |

## Use it

`HeadshotSession` does the whole of it: it opens the front camera, reads the rotation sensor,
centres, smooths, and gives a pose for each drawn frame. It needs Android 9 (API 28) and an ARM
device.

1. Add `jniLibs` to the app's `jniLibs` and the Kotlin sources to its sources.
2. Depend on `com.microsoft.onnxruntime:onnxruntime-android`, 1.22 to 1.28 (from 1.29 it carries Microsoft's telemetry). ONNX Runtime is
   not in this zip.
3. Put `models/headshot` in the app's assets as `headshot`, licence included.

Declare the `CAMERA` permission, and ask the player for it before `start()`.

```kotlin
val head = HeadshotSession(this) // in the activity; handheld = false for a device on a stand

override fun onResume() { super.onResume(); head.resume() }
override fun onPause() { head.pause(); super.onPause() }
override fun onDestroy() { head.close(); super.onDestroy() }

head.start() // the player turned head tracking on, and the app has the camera permission
head.stop() // they turned it off
head.recenter()

// Once a drawn frame, on any thread, with one array kept between frames:
val pose = DoubleArray(10) // x, y, z (cm), yaw, pitch, roll (degrees), qw, qx, qy, qz
if (head.poseAt(pose)) { /* offset the view by it */ } else { /* ease the view back */ }
// While head.prompt is not NONE, show "Hold still and look at the dot", with head.lockOn as its progress.
// head.state, head.message and head.tracking are the status.
```

By default the session suits a device held in the hands: it reads the face twice a picture, at up
to 30 pictures a second, and keeps the camera's shutter at 12 ms or under, so a dim room makes the
picture noisier and not blurred. A camera whose pictures stay black at that shutter is left to expose
by itself. `handheld = false` is for a device on a stand. An app that shows
or streams the camera, or sends the poses on, can use:

| Member | What it does |
|---|---|
| `setPreview(surface)`, `previewFormat()` | Shows the camera on a surface, and what to give that surface. |
| `frames` | Called with each camera picture, its turn and the pose read in it. |
| `tracks` | False runs the camera without the tracker, for an app with another tracker to choose. |
| `smoothing` | The smoothing, which may be changed while it runs. |
| `mostFps`, `threadPriority`, `poseReads` | Constructor arguments: the fastest the camera is run, the tracking thread's priority, and `HeadshotTracker.setPoseReads`'s reads. |

The centre is taken afresh each time the camera opens. Set the view's offset from the pose so:

| The game's axes | Rotation | Position |
|---|---|---|
| Right-handed, Y up, looking down -Z | Euler angles in YXZ order: X `pitch`, Y `-yaw`, Z `roll` | (`-x`, `y`, `z`) / 100, in metres |
| Left-handed, Y up, looking down +Z | Euler angles in YXZ order, as Unity's: X `-pitch`, Y `yaw`, Z `roll` | (`-x`, `y`, `-z`) / 100, in metres |
| Left-handed, Z up, looking down +X | Unreal's `FRotator(pitch, yaw, -roll)` | (`-z`, `-x`, `y`), in centimetres |

### Response curves

`poseAt` gives poses one to one with the head. `HeadshotResponse` turns the view further than the head
goes: apply it to each axis yourself, before the table above.

```kotlin
val yaw = HeadshotResponse.Preset.COCKPIT.curve(HeadshotResponse.Axis.YAW) // keep it between frames
val shapedYaw = (yaw.respond(pose[3]) * sensitivity).coerceIn(-180.0, 180.0)
```

The presets are `EVEN` (one to one), `COCKPIT` (28 degrees of yaw looks 100, 22 of pitch 60) and
`LOOK_BEHIND` (30 of yaw looks 180, and `COCKPIT`'s pitch). Hold pitch to 90 degrees. The quaternion
in the array is the head's own rotation: with curves, use the shaped angles. `HeadshotResponse.kt`
also has the rules for an editor that lets the player change a curve.

## With your own camera code

The same three steps, then open the camera yourself and hand `HeadshotTracker` each frame. It reads
the models from files: `HeadshotSession.models(context)` copies them out of the assets and gives the
folder. `HeadshotPicture.Upright` turns a frame's luma upright.

```kotlin
val tracker = HeadshotTracker.open(modelsDir, fovDeg = 70.0) // a folder holding HeadshotTracker.MODELS

// On the camera's thread, for each frame: its luma plane, upright and not mirrored.
when (val read = tracker.frame(luma, width, height, captureNs)) {
    is HeadshotTracker.Read.Tracked -> {
        // read.pose is not centred: take it relative to your own centre first.
        val pose = tracker.smooth(read.pose) // null after a restart() made meanwhile
    }
    else -> {}
}

tracker.close()
```

`captureNs` is on `CLOCK_BOOTTIME` (`SystemClock.elapsedRealtimeNanos`), and
`HeadshotTracker.DEFAULT_FOV_DEG` is the field of view to open with until the camera's own is
known. A pose is x, y and z in centimetres and yaw, pitch and roll in degrees, on OpenTrack's
axes.

If the phone is standing in front of the player, `HeadshotCentre` can do the centring. It levels
the centre by the phone's rotation sensor and takes the phone's own movement out of the pose:

```kotlin
val centre = HeadshotCentre()
centre.sessionReset() // tracking started: the first frame is the centre, a recenter follows

// For each tracked pose, on one thread:
centre.setSensor(qw, qx, qy, qz, displayRotationDeg, headingTrusted = true) // SensorManager.getQuaternionFromVector
// The display rotation this frame was captured at: for a front camera under CameraX, its
// imageInfo.rotationDegrees less the camera's sensorRotationDegrees.
val step = centre.step(read.pose, frameDisplayRotationDeg)
if (step.taken != HeadshotCentre.Taken.No) tracker.restartSmoothing()
val pose = tracker.smooth(step.pose)
// centre.pending() is the recenter waiting on a still head: while it is set, show "Hold still and look at the dot",
// with centre.lockOn() (0 to 1) as its progress.

centre.request(HeadshotCentre.Reason.MANUAL) // timed from the next frame
```

Without `HeadshotCentre`, the app does its own centring.

## Licence

The code is under the Headshot Runtime Licence, free for anything but clones, ports and remakes of
other people's games made without their permission, with parts ported from opentrack (ISC) and
from GeoCalib (Apache-2.0): `LICENSE` and `THIRD-PARTY-NOTICES.md` say which. The models in
`models/headshot` are under another licence, the Headshot Model Licence
(`models/headshot/LICENSE`). In short, they are free, with a credit, in games, in free mods for
games, in tools and plugins for game developers, and in anything non-commercial, but not in
clones, ports or remakes of other people's games made without their permission. The credit is the
words "Head tracking by Headshot" and the address https://github.com/itsloopyo/headshot-runtime,
in the app's credits, about screen or notices. This is only a summary: the licence itself is what
counts. `licenses` holds the licences of the Rust crates compiled into the library. Ship them all
with the app.
