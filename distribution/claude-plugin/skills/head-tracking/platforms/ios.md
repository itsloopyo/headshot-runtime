# iPhone and iPad apps

On iPhone and iPad the head comes from ARKit's face tracking on the front camera, in place of
the Headshot nets; Headshot centres and smooths it. What this skill wires is a Capacitor plugin,
`HeadshotARKitPlugin`, which comes in the `web` package: it runs the ARKit session and speaks to
the app's page, which uses the same API as in a browser.

release.json's `web` entry lists `ios` under `platforms` when the package has the plugin's
library. If it does not, stop for any iPhone or iPad app and say so: there is nothing to
install, and the page's own tracker does not run in an iOS web view.

## A native app, with no Capacitor

Stop, and install nothing. Tell the user that this skill wires Capacitor apps only. What ships
for a native app is `HeadshotFFI.xcframework`, in the `web` package under `package/dist/ios`: a
static library with a C header, which the package's README describes under "On iPhone and
iPad".

## A Capacitor app

Do `web.md` first, for the app's page. This guide adds the iOS side.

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
