# iPhone and iPad apps

A native app gets the engine library, the `ios` package. A Capacitor app gets a plugin that comes in
the `web` package.

## A native app, with no Capacitor

An app in Swift or Objective-C, or a game in C, C++ or Rust. In release.json the package is `ios`:
`HeadshotEngine.framework`, the C library's API for iOS, with its Core ML nets. Do this section with
`c-library.md`'s "Wire it up", which holds here but for what is below. The package's `README.md` is
the reference: read it and `headshot_engine.h` before you wire anything.

### Tell the user first

- It needs iOS 17 or later, and has no library for the simulator: simulator builds have to leave head
  tracking out.
- The Camera choice does not apply: the front camera is used. Turn OpenTrack off unless the user
  wants it, as listening for other devices makes iOS ask the player about the local network.
- Part of this is theirs to do in Xcode (below), unless the project is made by XcodeGen or the like.

### Look

- The deployment target. Under 17.0, ask whether to raise it. If not, stop.
- How the Xcode project is made: by hand, or from `project.yml` (XcodeGen) or Tuist, which you can
  edit.
- Search for `HeadshotEngine.framework`: the folder that holds it is the installed package, and its
  `version.txt` the installed version. The framework is what shows the folder is Headshot's.
- Whether the app is drawn on its side, upright or both.

### Put the package in place

The download holds `headshot`. It becomes `<third-party folder>/headshot`, replaced whole. Then, by
the project's generator, or by the user in Xcode with these steps given in the report in full:

1. Add `HeadshotEngine.framework` to the app target, set to "Embed & Sign".
2. Add `headshot/nets` as a folder reference, so that the bundle has a `nets` folder.
3. For simulator builds, set `EXCLUDED_SOURCE_FILE_NAMES[sdk=iphonesimulator*]` to
   `HeadshotEngine.framework nets`, and compile the code that calls it only for devices
   (`#if !targetEnvironment(simulator)`, or `TARGET_OS_SIMULATOR` in C). A generator that also
   links the framework has to link it for devices only.

Add `NSCameraUsageDescription` to Info.plist, a sentence saying the camera is used for head tracking.

### Wire it up

As `c-library.md`, with:

- `models_dir` the bundle's `nets` folder, and `coreml_dir` and `onnxruntime_path` left NULL.
- `headshot_session_set_opentrack_port(session, 0)`, unless the user wants OpenTrack.
- `camera_tilt` set to `HEADSHOT_CAMERA_TILT_OFF` if the app is drawn upright: the tilt is measured
  only with the device on its side.
- A fresh centre at each start, not a kept one, and a recenter when the device is turned: the camera
  moves with the device.
- When iOS takes the camera, as it does in the background, `HEADSHOT_EVENT_ENDED` comes. Start again
  once that event has come and the app is active, if the player still has tracking on.

### Upgrades

Replace the folder whole. The lines that apply name the C library, `headshot_engine`, Core ML or iOS.

### Report

Give the Xcode steps that are the user's. Then: run the app on a device, turn head tracking on and
allow the camera. What ships with the app: the framework, `nets`, and the licences in
`headshot/licenses`.

## A Capacitor app

Here the head comes from ARKit's face tracking on the front camera, in place of the Headshot nets;
Headshot centres and smooths it. `HeadshotARKitPlugin` runs the ARKit session and speaks to the app's
page, which uses the same API as in a browser.

release.json's `web` entry lists `ios` under `platforms` when the package has the plugin's
library. If it does not, stop and say so: there is nothing to install, and the page's own tracker
does not run in an iOS web view.

Do `web.md` first, for the app's page. This section adds the iOS side.

### Tell the user first

- It needs a device that supports ARKit face tracking, which not every iPhone and iPad does: on
  one that does not, the plugin reports that it is not available.
- With AirPods or Beats that track the head connected, the plugin reads the head's turn from
  them, if the app asks for motion access (below).
- The Camera choice, OpenTrack and XR do not apply: the plugin has one camera, the front one.
- Part of this is theirs to do in Xcode (below). From your changes until they have done it, the
  iOS app does not build or does not start.

### Look

- Capacitor: `capacitor.config.json` or `capacitor.config.ts`, `@capacitor/ios` in
  `package.json` and its major version, and the iOS project in `ios/App`. If the project has
  Capacitor but no `ios` folder, tell the user to add the iOS platform (`npx cap add ios`)
  first, and stop.
- Whether `ios/App/App/Headshot` exists. `HeadshotARKitPlugin.swift` in it is what shows the
  folder is Headshot's.
- Whether the app has a `CAPBridgeViewController` subclass, and the view controller's line in
  `ios/App/App/Base.lproj/Main.storyboard`.
- The installed version is the page's (`web.md`).

### Put the plugin in place

From the same unpacked tarball as the page's folder, `package/dist/ios` holds
`HeadshotARKitPlugin.swift`, `HeadshotFFI.xcframework` (static libraries for iOS devices and for
the simulator on Apple silicon) and `licenses`. Copy all three into `ios/App/App/Headshot/`,
replacing that folder whole, at every upgrade too.

Files that are new to the Xcode project are added to it by the user: `project.pbxproj` is easy
to break by hand. Say in step 3 that this part is theirs, and give these steps in the report,
in full:

1. Open the iOS project in Xcode (`npx cap open ios`).
2. Add `HeadshotARKitPlugin.swift` and `HeadshotFFI.xcframework` from `ios/App/App/Headshot` to
   the project, as references to where they are and with the App target ticked. Add any Swift
   file you wrote the same way.
3. In the App target's General tab, under "Frameworks, Libraries, and Embedded Content", set
   `HeadshotFFI.xcframework` to "Do Not Embed".

### Wire it up

**The page.** Pass `native: headshot.arkitHost()` to `startHeadTracker` or `prepareHeadTracker`.
It is `undefined` outside an iOS Capacitor app that has registered the plugin, so the same page
tracks in the browser everywhere else. ARKit reads at its own field of view and takes no notice
of `fovDeg` or `poseReads`. Leave the Camera choice out on iOS.

**Register the plugin.** The plugin is part of the app, and the app registers it. If the app has
a `CAPBridgeViewController` subclass, add
`bridge?.registerPluginInstance(HeadshotARKitPlugin())` to its `capacitorDidLoad()`. Otherwise
add a Swift file to `ios/App/App` with:

```swift
import Capacitor

class AppViewController: CAPBridgeViewController {
    override open func capacitorDidLoad() {
        bridge?.registerPluginInstance(HeadshotARKitPlugin())
    }
}
```

and in `Main.storyboard` change the view controller's class to it:
`customClass="AppViewController" customModule="App" customModuleProvider="target"`, keeping its
other attributes. `App` is the app target's module in Capacitor's own template: if the target
has another name, use that.

**Info.plist** (`ios/App/App/Info.plist`). Add `NSCameraUsageDescription`, a sentence saying the
camera is used for head tracking. For the headphones' turn, ask the user in step 3 whether they
want it: if so add `NSMotionUsageDescription`, saying the headphones' motion is used for head
tracking. Without it the plugin does not read them.

**The licences.** The plugin's crate licences are in `ios/App/App/Headshot/licenses/rust`: they
go with the app's third-party notices, with the package's other licences.

### Upgrades

Do `web.md`'s upgrade, then copy the three into `ios/App/App/Headshot/` again. The lines that
apply also name the iOS plugin, `arkitHost`, ARKit or `headshot-ffi`.

### Report

Give the Xcode steps that are the user's. Then: build the page, run `npx cap sync ios`, open the
project in Xcode, run the app on an iPhone or iPad that supports ARKit face tracking, turn head
tracking on and allow the camera. What ships with the app: the page's `headshot` folder and
`ios/App/App/Headshot`.
