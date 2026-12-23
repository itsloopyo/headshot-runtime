# In an Android app

`pixi run android-lib` builds `libheadshot_jni.so` for `arm64-v8a` and `armeabi-v7a` into
`android/build/jniLibs`. Add that to your `jniLibs`, `android/kotlin` to your sources and
`models/headshot` (the three models and their licence) to your assets, and depend on `com.microsoft.onnxruntime:onnxruntime-android` 1.22
or later.

`HeadshotSession` is the whole of it for a game to poll: the front camera, the rotation sensor, the
centre, the smoothing and the poses between camera frames. [The package's README](../distribution/android/README.md)
shows it, and how an app gets the preview, the pictures and the poses out of it, as Headcam does. An
app with camera code of its own uses the parts instead:

```kotlin
val tracker = HeadshotTracker.open(modelsDir, fovDeg = 70.0) // a folder holding HeadshotTracker.MODELS
// The defaults are the runtime's; change only what the app wants, e.g. the engine and knob.
tracker.setSmoothing(HeadshotTracker.Smoothing(engine = HeadshotTracker.Engine.STEADY))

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

A phone stood before the player can take its centre from `HeadshotCentre`, which levels it by the
phone's rotation sensor and takes the phone's own moves out of the pose:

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

A turn about gravity reads as yaw however the phone or the head was tipped at the centre, and
tipping the phone (back, forward or in the screen's plane) past 5 degrees for 1.5 s, or swinging
it past 15 degrees, asks for a recenter once it settles; turning it does not.
`HeadshotSmoother` runs Accela or One-Euro on another tracker's poses (`DEFAULT_ENGINE` at
`DEFAULT_KNOB` until set; `paramsFor(knob)` gives the runtime's parameters for a knob), and
`HeadshotCamera.chooseFormat` picks the camera format by the same rule as the other hosts.

The poses have no gain and no response curve applied. `HeadshotResponse.Curve` is the runtime's
[response curve](rust.md#response-curves) for one axis, with the rules an editor changes it by:
send `curve.respond(value) * gain`, with the app's own gain. The default curve gives its input
back unchanged. `HeadshotResponse.sideFault` checks a side read from storage.
`HeadshotResponse.Preset` is the runtime's presets for all six axes at once
(`Preset.values()` in display order, each with an `id`, `curve(axis)` and `curves()`), and
`Preset.matching(curves)` says which one six curves are, if any.

Without `HeadshotCentre`, the centre is the app's own. The models are read from files, so copy
them out of your assets first (`HeadshotSession.models` does, and gives the folder to open the tracker
with). `captureNs` is on `CLOCK_BOOTTIME` (`SystemClock.elapsedRealtimeNanos`). `restart()` is
for frames that turn another way at the same size, and `setPoseReads` takes `"four"` (the
default), `"spread"` (six reads a frame), `"all"` (19), `"two"` or `"one"`.
`HeadshotTracker.DEFAULT_FOV_DEG` is the field of view to open with until the camera's own is
known. Ship the crate licences from `android/build/licenses` with the library.

`"one"` reads the narrow crop alone, for a phone that cannot read four inside the camera's frame
time. With no windows to compare it loses the check that turns away a crop whose windows
disagree, which keeps a non-face from being taken for a head; a new lock publishes after about
0.9 s instead of about 0.27 s; and a lock that drifts onto something moving is dropped only by
the verifier's 2 s timeout.

