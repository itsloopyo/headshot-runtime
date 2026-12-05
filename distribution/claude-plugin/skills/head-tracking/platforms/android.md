# Android apps

This skill does not wire Headshot into an Android app's native side, and changes nothing under
an app's `android` folder. Say why, and what there is, in these words or close to them.

## A native app (Kotlin or Java)

Install nothing, and stop once you have said this.

- Headshot has an Android library: `HeadshotTracker`, a Kotlin class over a JNI library, with
  `HeadshotCentre` for a phone stood before the player. This release carries it as
  release.json's `android` package, a zip with a README in it that shows the calls.
- It reads the head in camera frames the app hands it: the app opens the camera itself and
  passes each frame's luma in, upright and not mirrored, and feeds the phone's rotation sensor
  to the centre. That camera and sensor code is the app's own, and nothing in the zip writes
  it.

A developer who wants to wire it by hand has the package's address in release.json.

## An app whose game is a web page (Capacitor, or another web view)

Go on with `web.md` (and `ios.md` if the app has iOS too): the page it wires is the same page the
Android app shows. There the page's own tracker runs in Android's web view.
