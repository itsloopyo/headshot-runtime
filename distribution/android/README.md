# Headshot Android library

Head tracking for an Android app, from camera frames the app hands it: `HeadshotTracker`, a
Kotlin class over a JNI library, `libheadshot_jni.so`.

## What is here

| Path | What it is |
|---|---|
| `jniLibs/arm64-v8a`, `jniLibs/armeabi-v7a` | `libheadshot_jni.so` for each ABI. |
| `kotlin/com/itsloopyo/headshot` | The Kotlin sources: `HeadshotTracker`, `HeadshotCentre`, `HeadshotSmoother`, `HeadshotCamera` and `HeadshotNative`. Each member is described where it is declared. |
| `models/` | `headshot/`: the three models `HeadshotTracker.MODELS` names, with their licence. |
| `LICENSE`, `THIRD-PARTY-NOTICES.md`, `licenses/` | The licences that ship with the app. |

## Use it

1. Add `jniLibs` to the app's `jniLibs` and the Kotlin sources to its sources.
2. Depend on `com.microsoft.onnxruntime:onnxruntime-android`, 1.22 or later. ONNX Runtime is
   not in this zip.
3. Put `models/headshot` in the app's assets, licence included. The library reads the models
   from files, so copy them out to a folder first, keeping the `headshot` folder: the folder you
   open the tracker with holds `headshot/`, as `HeadshotTracker.MODELS` names them.
4. Open the camera in the app's own code, and hand the tracker each frame:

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

A phone stood before the player can take its centre from `HeadshotCentre`, which levels it by
the phone's rotation sensor and takes the phone's own moves out of the pose:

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
// centre.pending() is the recenter waiting on a still head: show a prompt while it is set.

centre.request(HeadshotCentre.Reason.MANUAL) // timed from the next frame
```

Without `HeadshotCentre`, the centre is the app's own.

## Licence

The code is MIT, with parts ported from opentrack (ISC) and from GeoCalib (Apache-2.0):
`LICENSE` and `THIRD-PARTY-NOTICES.md` say which. The models in `models/headshot` are under
another licence, the Headshot Model Licence (`models/headshot/LICENSE`). In short, they are
free, with a credit, in games, in free mods for games, in tools and plugins for game developers,
and in anything non-commercial. The credit is the words "Head tracking by Headshot" and the
address https://github.com/itsloopyo/headshot-runtime, in the app's credits, about screen or
notices. The licence itself is the terms, not this summary. `licenses` holds the licences of the
Rust crates compiled into the library. Ship them all with the app.
