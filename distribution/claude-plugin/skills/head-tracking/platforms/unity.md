# Unity

The Unity side of each step in SKILL.md. In release.json the package is `unity`:
`com.itsloopyo.headshot`, an embedded package with a `HeadshotTracker` component. Once
installed, `Packages/com.itsloopyo.headshot/README.md` lists everything the component offers.

## Tell the user first

- The package has nothing for iPhone, iPad or Android: its library is marked for the editor and
  desktop builds only, so a build for those has no head tracking.
- If a camera system (Cinemachine or the like) places the camera, the crosshair is not moved
  (see "The view").

## Look

- The project is the folder with `ProjectSettings/ProjectVersion.txt` and
  `Packages/manifest.json`.
- The Unity version is `m_EditorVersion` in `ProjectSettings/ProjectVersion.txt`. The package
  needs 2021.3 or later; on an older one, tell the user and stop.
- The installed version is `version` in `Packages/com.itsloopyo.headshot/package.json`, whose
  `name` is what shows the folder is Headshot's. If `Packages/manifest.json` lists
  `com.itsloopyo.headshot` with a `file:` path instead, the package lives at that path: inside
  the project, install there and keep the manifest line as it is; outside it (a folder other
  projects may share), ask the user before touching it. No package in either place means no
  Headshot.
- Find wiring that is already there: scripts that name `HeadshotTracker`, objects named
  `HeadshotPivot`, and scenes and prefabs that hold the component, which name its script by
  GUID: the `guid` in the package's `Runtime/HeadshotTracker.cs.meta`. It is kept.
- The view is the camera the player sees through. Note whether the game's code turns or moves
  the camera's own transform, and whether Cinemachine or another camera system sets its world
  transform each frame.
- The input is the Input System package (`com.unity.inputsystem` in `Packages/manifest.json`)
  or the old Input Manager.
- A crosshair is a UI element on a Screen Space canvas, or something drawn from `OnGUI` or the
  game's own HUD code.
- Whether scenes and prefabs are text: `m_SerializationMode: 2` in
  `ProjectSettings/EditorSettings.asset`.

## Put the package in place

The download holds `com.itsloopyo.headshot`. It becomes `Packages/com.itsloopyo.headshot`, an
embedded package, which Unity loads without a line in `manifest.json`. Replace it whole, with
the Unity editor closed. Its `.meta` files keep the same GUIDs in every version, so scenes and
prefabs that use its components keep their references.

The licences are in `Packages/com.itsloopyo.headshot/Licenses~`, and each folder of models in
`Runtime/Resources/Headshot` (`headshot`, `geocalib`) also has its own licence in it.

## Wire it up

**Code.** The package's types are in the namespace `Itsloopyo.Headshot`. If the scripts that
will use the tracker are in an assembly with an `.asmdef`, add `Itsloopyo.Headshot` to its
references. Scripts without one need nothing.

**Already set up.** If `HeadshotTracker` and `HeadshotPivot` are there, keep them: check that
`pivot` is set and the camera sits directly under it, and go on only for what is missing. One
session runs at a time in a process, so never have two `HeadshotTracker` components in the
loaded scenes at once.

**The view.** Add one `HeadshotTracker` component to the camera rig of each scene the player
plays in, and set its `pivot`:

- Add an empty GameObject named `HeadshotPivot` in the camera's place: a child of the camera's
  old parent, with the camera's old local position and rotation. Move the camera under it, at
  zero local position and rotation. The head turns and moves the pivot, so the pivot has to sit
  below every transform the game turns or moves, with the camera directly under it.
- If the game's code turns or moves the camera's own transform, that code has to move to an
  object above the pivot. Add an empty `CameraLook` above `HeadshotPivot`, give it the camera's
  old local position and rotation, set the pivot's to zero, and change the code so that it turns
  `CameraLook` instead.
- Update every reference to the camera that the change breaks: `transform.Find` paths,
  `GetComponentInChildren` assumptions, animation clips that animate the camera by path.
- Scenes and prefabs are YAML. With text serialization, setting a field on an object that is
  there is a safe edit by hand. Anything more (adding objects, moving the camera under a pivot)
  is done by an editor script under an `Editor` folder, with a menu item that makes the change:
  write it, say in step 3 that the user runs it, and say which menu item it is in the report.
- If Cinemachine or another camera system sets the camera's world transform each frame, a pivot
  above the camera is overwritten. Then leave `pivot` empty, and add a script that runs after
  that system (in `LateUpdate`, with a later `[DefaultExecutionOrder]` than it) and, while
  `HasPose` is true, applies `HeadshotTracker.ToUnity(tracker.Pose, out position, out rotation)`
  on top of the camera's transform, in the camera's own space. With no `pivot` the component
  moves no crosshair, and `TryGetAimScreenPoint` gives the middle of the screen.

**The setting.** Leave `trackingOn` off. The game's head tracking setting calls `TurnOn()` and
`TurnOff()`, and applies the saved choice when the scene loads.

**The camera.** `ListCameras()` asks for the cameras, and the `CamerasListed` event gives them,
each a `HeadshotCamera` with `Id` and `Name`. Fill the Camera choice from it, and set the
component's `cameraId` to the chosen `Id` (`""` for Automatic) before `TurnOn()`.

**Recenter.** Bind an action in the game's input to `Recenter()`. With the Input System package,
add it to the game's input actions asset next to its other actions; with the old Input Manager,
read the key in the game's own input code.

**Locking on.** The component shows its own lock-on screen (`lockOnScreen`, on by default) and
leaves the view alone until it has locked on. Set `lockOnText.hint` to name the recenter key ("Or
press R to lock on now."). The other words are the package's own, in the system's language, or in `lockOnLanguage` for a
game with its own language setting; `lockOnText` replaces them. Its colours are in `lockOnColours`.
`LockingOn` is true meanwhile: pause on it if the game has to wait.

**The status.** `Status` and `StatusMessage` hold the state and why, and `StatusChanged` says when
they change: read the two once after subscribing. `HeadshotTrackerStatus.NoFace`, the camera open
and no head in sight, comes with no message: show "No face" for it. While an OpenTrack sender is
followed the message is "OpenTrack" (or "OpenTrack from another machine"), and `SourceChanged` says
when that starts and stops. Meanwhile `Recenter()` does nothing and `RecenterExternal(message)`
gives a message to show the player, who recenters in the sender instead.

**The crosshair.**

- A UI element on a Screen Space canvas: set the component's `reticle` to its `RectTransform`.
  While the head moves the view, the component puts the element's pivot each frame where the aim
  falls in the picture, hides it while that is behind the view, and puts it back where it was
  once the view is back where it stood. Check that the element's pivot is the marker's centre
  (0.5, 0.5).
- The aim's ray skips triggers and the colliders under the nearest Rigidbody or
  CharacterController at or above the camera. If the game's shots pass through anything else,
  leave those layers out of `reticleLayers`, which is every layer but Ignore Raycast by default.
- Drawn some other way (from `OnGUI`, a sprite, a shader, the game's own HUD code): change the
  code that draws it to draw it at `TryGetAimScreenPoint(out Vector2 point)` each frame, and not
  to draw it while that returns false. The point is in the camera's pixels from the bottom left.
  `OnGUI` measures from the top, so there it is at `Screen.height - point.y`, and if the game
  scales its `OnGUI` through `GUI.matrix`, undo that scale on the point first. Call it from
  `OnGUI`, or from a `LateUpdate` that runs after the tracker's: give that script a later
  `[DefaultExecutionOrder]`.
- Leave alone a marker on a World Space canvas.

**OpenTrack and XR.** The component's `OpenTrackPort` (the serialized field `opentrackPort`) is
the UDP port, 4242 by default, and 0 listens on none. `OpenTrackLocalOnly` listens on 127.0.0.1
alone; false by default, so a phone on the network can send. While an XR headset drives the view the
tracker does nothing by itself: leave XR alone.

**macOS builds.** If the project builds for macOS, the user sets the camera usage description in
the macOS Player Settings, a sentence saying that the camera is used for head tracking: give it
as a step by hand.

## Upgrades

The lines that apply name the Unity package, its component `HeadshotTracker` or
`HeadshotSession`, or the C library `headshot_engine` it is built on. The package removes the
models older versions left in `Application.persistentDataPath/headshot/` itself.

## Report

There is no check to run without the editor. Unity reimports the package when the editor opens.
Tell the user to open the project, wait for the import, check the Console for errors, and then
enter Play mode to try it. If you wrote an editor script for the scene change, say which menu
item runs it, and that it has to be run before Play mode. What ships with the game: the
package's libraries and models go into a player build as Unity includes a package's.
`Licenses~` is not in a build (Unity leaves out folders whose names end in `~`): those licences
go with the game's own notices.
