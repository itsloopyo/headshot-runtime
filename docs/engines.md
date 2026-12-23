# In a game engine

Each engine has its own README with the full list of what it offers:
[Godot](../engines/godot/README.md), [Unity](../engines/unity/README.md),
[Unreal](../engines/unreal/README.md). All three load `headshot_engine` (see [From C](c.md))
into the game's own process, and behave the same way:

- The nets load when the game starts. No camera opens until the game turns tracking on, so ask
  the player first.
- The head turns and moves a pivot between the camera rig and the camera (Godot, Unity), or the
  first local player's view through a camera modifier (Unreal), set each frame from where it
  stood. With no head in view it eases back.
- The first time a camera is used the tracker locks on: the player looks at the middle of the screen
  and keeps still for a second and a half, with a ready-made screen that asks them to. The view
  stays put until then. A game can turn the screen off and draw its own.
- Recenter is a call for the game to bind to its own input. Each camera's centre is kept per
  field of view and given back the next time that camera opens.
- Every failure is a status or a log line, never a crash: a platform the plugin has no library
  for, no camera, a camera denied or in use. While an XR headset drives the view, the tracker
  does nothing.
- The camera is the game's to offer the player: each lists the cameras, and opens the one picked
  by id. With none picked, on Windows it takes the first camera that gives a picture within 3 s,
  a virtual one such as NDI's only when there is no real camera; elsewhere the system's default.
- It works with any OpenTrack compatible tracker: while tracking is on it listens on UDP port 4242,
  and from a sender's first packet follows it in place of the webcam, which it closes. One second
  after the last packet the webcam opens again. A sender on this machine is only eased between
  frames; one on another machine gets cameraunlock-core's remote smoothing. Its poses are used as
  it sends them: a recenter does nothing meanwhile and tells the game, with a message to show,
  that the sender is recentered in the sender.

Each release's engine packages are on this repository's releases, and the plugin's skill installs them into a project, or upgrades them, and wires them up
([Add it to a game with Claude Code](../README.md)).

To build a package yourself:

| Engine | Build it | Then |
|---|---|---|
| Godot 4.3+ | `pixi run -e native godot-addon` | Copy `engines/godot/project/addons/headshot` into your project's `addons`. |
| Unity 2021.3+ | `pixi run -e native unity-package` | Package Manager, "Add package from disk", `engines/unity/com.itsloopyo.headshot/package.json`. |
| Unreal 5.8 | `pixi run -e native unreal-plugin` | Copy `target/unreal/Headshot` into your project's `Plugins`. |

Each build is for the machine it runs on. Godot also needs CMake and a C++ compiler; Unreal needs
Unreal Engine 5.8 installed. Build on each platform you ship for.

