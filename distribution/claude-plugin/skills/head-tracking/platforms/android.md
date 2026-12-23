# Android apps

## An app whose game is a web page (Capacitor, or another web view)

Go on with `web.md` (and `ios.md` if the app has iOS too): the page it wires is the same page the
Android app shows, and the page's own tracker runs in Android's web view. Change nothing under the
app's `android` folder, and leave out the rest of this guide.

## A native app

The side of each step in SKILL.md for an app in Kotlin or Java, or a game in C, C++ or Rust inside
an Activity. In release.json the package is `android`: Kotlin sources, a JNI library and the
models. `HeadshotSession` opens the front camera, reads the rotation sensor, centres and smooths,
and the game polls it once a drawn frame. The package's `README.md` is the reference: read it, and
the comments in `HeadshotSession.kt`, before you wire anything.

### Tell the user first

- It needs Android 9 (API 28) or later, and has libraries for ARM devices only (`arm64-v8a` and
  `armeabi-v7a`). On an x86 emulator it reports that its libraries did not load.
- It adds ONNX Runtime to the app, from Maven, and Kotlin's Gradle plugin if the app has no Kotlin.
- The app gets the camera permission, and asks the player for it when they turn head tracking on.
- The Camera choice, OpenTrack and XR do not apply: there is one camera, the front one. The centre
  is taken afresh each time the camera opens.

### Look

- The app module's `build.gradle` or `build.gradle.kts`: `minSdk`, ABI filters or splits, whether
  Kotlin is applied, and whether `onnxruntime-android` is there already, at which version. If
  `minSdk` is under 28, ask whether to raise it. If not, stop: the library is built for 28.
- Whether `<app module>/headshot` exists. `kotlin/com/itsloopyo/headshot/HeadshotTracker.kt` in it
  is what shows the folder is Headshot's, and its `version.txt` holds the installed version.
- The Activity the game runs in, how it asks for permissions, and the thread that draws.
- For a native game: how its code already calls Java (JNI, `android-activity`, GameActivity).
- Whether the device is held or stands on something while the game is played. Ask if it is not
  plain: it is `HeadshotSession`'s `handheld`.

### Put the package in place

The zip's contents become `<app module>/headshot`, replaced whole. Then, in the app module's Gradle
file (Groovy shown; write it in Kotlin if the project does):

```groovy
android {
    sourceSets {
        main.java.srcDirs += 'headshot/kotlin'
        main.jniLibs.srcDirs += 'headshot/jniLibs'
        main.assets.srcDirs += 'headshot/models'
    }
}
dependencies {
    implementation 'com.microsoft.onnxruntime:onnxruntime-android:1.26.0'
}
```

Keep an `onnxruntime-android` the app already has if it is 1.22 or later. Do not add or move to 1.29 or
later: Microsoft's builds from there carry telemetry. If the app has no Kotlin,
apply `org.jetbrains.kotlin.android` at a version its Android Gradle plugin takes. From version 9
that plugin compiles Kotlin itself, so add nothing, and add `headshot/kotlin` to
`main.kotlin.srcDirs` instead. Set Kotlin's JVM target to Java's if the build says they differ.

In the manifest, keeping devices with no camera able to install the app:

```xml
<uses-permission android:name="android.permission.CAMERA" />
<uses-feature android:name="android.hardware.camera" android:required="false" />
<uses-feature android:name="android.hardware.camera.autofocus" android:required="false" />
<uses-feature android:name="android.hardware.camera.front" android:required="false" />
```

If the app is shrunk with R8, its rules need
`-keep class com.itsloopyo.headshot.** { *; }`.

### Wire it up

- **The session.** One `HeadshotSession` for the Activity: `resume()` in `onResume`, `pause()` in
  `onPause`, `close()` in `onDestroy`.
- **The setting.** When the player turns it on, ask for the camera permission by the app's own way
  and call `start()` once it is granted. If it is refused, turn the setting off and say why. When
  the saved setting is on at launch and the permission is gone, `permissionMissing` says so. Call
  `stop()` when they turn it off.
- **Each frame.** `poseAt(out)`, with a `DoubleArray(10)` kept between frames, on the drawing
  thread. Put it on the view after the game's own camera code, set afresh each frame. The README's
  table gives the mapping for three sets of axes: take the row that matches the game's and tell the
  user which you took. If none matches, work it out from SKILL.md's three checks in step 7, and say
  that you did. The game's aim stays on the view as it was before the head moved it. While it gives false,
  ease the view back.
- **Response curves.** Every pose is one to one with the head. If the game should turn further than
  the head does, shape the pose with `HeadshotResponse` after `poseAt` and before it goes on the view:
  the session does not do it. `HeadshotResponse.Preset` has the curves of all six axes (`EVEN`,
  `COCKPIT`, `LOOK_BEHIND`). Get each axis's curve once with `preset.curve(axis)` and keep it, then
  each frame give an axis `curve.respond(value) * sensitivity`. The array has x, y, z, yaw, pitch and
  roll, and `Axis` starts with yaw, so match them by name. Hold the shaped yaw and roll to 180
  degrees and pitch to 90. The array's quaternion is still the head's own rotation: with curves, build the
  view's from the shaped angles. To keep a player's choice, save the preset's `id`, and read it
  back with `Preset.fromId`.
- **Locking on.** While `prompt` is not `NONE`, draw a mark in the middle of the screen with "Hold
  still and look at the dot" ("Looking for your face" while `tracking` is false), and `lockOn` as its progress. The runtime's own translations of these words are in
  `packages/headshot/src/lock-on-words.json`.
- **Recenter.** `recenter()`, on a button in the game's own menu or HUD.
- **The status.** `message` when `state` is `FAILED`; otherwise `state`, and "No face" while it is
  `STARTED` and `tracking` is false.
- **A native game.** Keep the session in the Activity, in Kotlin or Java, and give the Activity
  small methods that the game's code calls through JNI: start, stop, recenter, the status, and one
  that fills a `double[10]` and returns whether there is a pose. Look the methods up once, keep one
  global reference to the array, and attach the drawing thread once rather than each frame.
  Permission answers come on the main thread.

### Upgrades

Replace `<app module>/headshot` whole. The lines that apply name the Android library,
`HeadshotSession`, `HeadshotTracker`, `HeadshotCentre` or `headshot-jni`.

### Report

Run the app's own Gradle build if you can. Tell the user to run it on a phone or tablet, turn head
tracking on and allow the camera. What
ships with the app: the library, the models with their licence, and ONNX Runtime. The licences are
in `<app module>/headshot`: `LICENSE`, `THIRD-PARTY-NOTICES.md` and `licenses`. ONNX Runtime has its
own (MIT), which is not in the package.
