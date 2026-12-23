# Unreal

The Unreal side of each step in SKILL.md. In release.json the package is `unreal`: the built
plugin, with `UHeadshotSubsystem`, a game instance subsystem. Once installed,
`Plugins/Headshot/README.md` lists its members.

## Tell the user first

- The plugin needs Unreal Engine 5.8. It is built against the 5.8 that Epic's launcher
  installs.
- The plugin has libraries for the systems release.json lists under `platforms`, and its module
  loads on Win64, Mac and Linux only.

## Look

- The project is the folder with a `.uproject` file.
- The engine version is `EngineAssociation` in the `.uproject`. If it is not `5.8`, tell the
  user and stop. If it is a GUID (a source-built engine), ask the user which version that engine
  is.
- The platforms the game builds for: the `.uproject`'s `TargetPlatforms` if it lists them,
  otherwise ask in step 3. On any but those release.json lists for this package, the plugin has
  no library: say so, and ask before going on.
- The installed version is `VersionName` in `Plugins/Headshot/Headshot.uplugin`, which is what
  shows the folder is Headshot's. No `Plugins/Headshot` folder means no Headshot.
- Whether the project has C++ code (a `Source` folder with a `.Build.cs`) or is Blueprint only.
  It decides how the wiring is done.
- Search the project's `Source` and `Config` for `UHeadshotSubsystem`, `Headshot` in the
  `.Build.cs` and a recenter input, and the `.uasset` files under `Content` for the bytes
  `HeadshotSubsystem` (a Blueprint that names it): wiring that is already there is kept.
- The aim. The plugin moves the view inside the camera manager, so every view read back from it
  carries the head's moves: `PlayerCameraManager`'s `GetCameraLocation`, `GetCameraRotation` and
  `GetCameraViewPoint`, the controller's `GetPlayerViewPoint`, and the pawn's
  `GetBaseAimRotation`, which reads that. Find the game code that aims, shoots or picks with
  any of them. The controller's `GetControlRotation()` is not moved by the head.
- The input is Enhanced Input, or the old input's action mappings in `Config/DefaultInput.ini`.
- Whether the game keeps its settings in a `UGameUserSettings` subclass.

## Put the plugin in place

The download holds `Headshot`. It becomes the project's `Plugins/Headshot`, replaced whole, with
the Unreal editor closed. Add `{ "Name": "Headshot", "Enabled": true }` to the `.uproject`'s
`Plugins` list if it is not there, keeping the file's other entries and its formatting.

The licences are in `Plugins/Headshot/Licenses`, and each folder of models in
`Plugins/Headshot/Models` (`headshot`, `geocalib`) also has its own licence in it.

## Wire it up

**The view.** The plugin moves the view itself: the subsystem puts a camera modifier on the
first local player's camera, after the game's own camera code, so there is no pivot to add and
the game's camera setup stays as it is. The subsystem is one per game instance by itself: never
add a second way of turning tracking on.

**The aim.** If Look found aim code that reads the view back, the head turns the game's aim as
well as the view. Say so in step 3, and propose aiming with `GetControlRotation()` in its place;
change it only if the user agrees. Where the aim still follows the head, leave the crosshair in
the middle: there it already marks the aim.

**In a C++ project**, write the wiring in C++:

- Add `"Headshot"` to the game module's `PublicDependencyModuleNames` or
  `PrivateDependencyModuleNames` in its `.Build.cs`.
- Include `HeadshotSubsystem.h`. The setting calls `TurnOn()` and `TurnOff()` on
  `GetGameInstance()->GetSubsystem<UHeadshotSubsystem>()`, which is null on a dedicated server
  (it makes none), so check it. Apply the saved choice when the game starts. If the game keeps
  its settings in a `UGameUserSettings` subclass, save it there.
- Recenter: bind `Recenter()` in the game's input. With Enhanced Input, add an input action and
  a mapping beside the game's others; with the old input, an action mapping in
  `Config/DefaultInput.ini` and a binding in the player controller.
- The camera: `ListCameras()` asks for the cameras, and `OnCamerasListed` gives them, each an
  `FHeadshotCamera` with `Id` and `Label`. Set the subsystem's `CameraId` to the chosen `Id`
  (empty for Automatic) before `TurnOn()`.
- Locking on: the subsystem shows its own lock-on screen (`bLockOnScreen`, on by default) and
  leaves the view alone until it has locked on. Set `LockOnHint` to name the recenter key ("Or
  press R to lock on now."). The other words are the plugin's own, in the player's language (`LockOnLanguage` sets it); `LockOnText`
  replaces them. The colours are
  `LockOnAccent`, `LockOnInk` and `LockOnBackdrop`. `IsLockingOn()` is true meanwhile: pause on it if the game has to
  wait.
- The status: `GetStatus()` and `GetStatusMessage()` hold the state and why, and
  `OnStatusChanged` says when they change: read the two once after binding.
  `EHeadshotStatus::NoFace`, the camera open and no head in sight, comes with no message: show
  "No face" for it.
- Widgets, input actions and other `.uasset` files are binary in a C++ project too: what has to
  change in them goes to the user as steps, as below.

**In a Blueprint-only project**, the menus, input actions and Blueprints are binary `.uasset`
files that you cannot edit. Do the parts that are text (the plugin, the `.uproject` and the
`Config` files). Say so in step 3's message, and in the report give the user these steps to do
in the editor, each in full:

1. In the Blueprint that builds the options menu (or, with no menu, the player controller), get
   the Headshot subsystem (search the node list for "Headshot Subsystem"), and call Turn On or
   Turn Off on it from the head tracking setting. Save the choice with the game's other
   settings, and call Turn On at start if it was on.
2. Bind a recenter input action to Recenter on the same subsystem, and set its Lock On Hint to
   name the key ("Or press R to lock on now.").
3. Bind the subsystem's On Status Changed event to show the message beside the setting, and
   show "No face" for the No Face status, which has no message.
4. For the Camera choice, call List Cameras on the subsystem when the menu opens, and fill a
   combo box from its On Cameras Listed event: "Automatic" first, then each camera's Label. On a
   choice, set the subsystem's Camera Id to that camera's Id (empty for Automatic), save it with
   the game's other settings, and set it again at start before Turn On.

**The crosshair.** If the game draws a crosshair fixed to the middle of the screen and its aim
does not follow the head (above), have it put itself each tick where
`GetAimScreenPosition(ScreenPosition)` says, and hide it while that
returns false. The position is in viewport pixels: a UMG position is that divided by the
viewport's scale (`UWidgetLayoutLibrary::GetViewportScale`), and a crosshair drawn on the HUD's
canvas in `DrawHUD` takes it as it is. Set the subsystem's `ReticleChannel` to the trace channel
the game's shots use if it is not Visibility.

- In a C++ project, write it in the crosshair widget's `NativeTick` or the HUD's `DrawHUD`.
- In a Blueprint-only project, give the user these steps for the widget Blueprint that draws the
  crosshair: select the crosshair image, and in its slot's Details set the Anchors to the top
  left (Minimum and Maximum 0, 0) and the Alignment to 0.5, 0.5. In the Event Graph, on Event
  Tick, get the Headshot subsystem and call Get Aim Screen Position. Branch on its Return Value.
  On True, divide Screen Position by Get Viewport Scale, call Slot as Canvas Slot on the
  crosshair image and Set Position on it with the result, then Set Visibility on the image to
  the visibility it has in the Designer. On False, Set Visibility on the image to Hidden. This
  needs the crosshair to sit directly in a Canvas Panel that fills the screen.

**The credit.** Unreal games often keep credits in a widget (binary) or a data table. If the
credits are not in a text file, give the user the exact words to add, and where.

**OpenTrack and XR.** `SetOpenTrackPort(Port)` sets the UDP port, 4242 until set, and 0 listens on
none. `SetOpenTrackLocalOnly(true)` listens on 127.0.0.1 alone; false by default, so a phone on the
network can send. While a sender is followed `Recenter()` does nothing and
`OnRecenterExternal(Message)` gives a message to show the player, who recenters in the sender
instead. While an XR headset drives the view the subsystem does nothing by itself: leave XR alone.

**Packaging.** The plugin's build rules list its models, licences and libraries as files to
stage with the game, so the project's packaging settings need nothing added for them.

## Upgrades

The lines that apply name the Unreal plugin, `UHeadshotSubsystem` or `FHeadshotSession`, or the
C library `headshot_engine` it is built on. In a C++ project, tell
the user to rebuild the game module before opening the editor, since the plugin's headers may
have changed.

## Report

There is no check to run without the editor. Tell the user to open the project, and if Unreal
asks to rebuild modules, to say yes; then to play in the editor (Alt+P) to try it. In a
Blueprint-only project the report's main part is the steps above, since nothing works until
they are done. What ships with the game: the plugin, staged with it as above.
