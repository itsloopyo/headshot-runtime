# A game on its own engine

The side of each step in SKILL.md for a game that is not made with Godot, Unity or Unreal and
does not run in a browser: C, C++, C#, Rust, or any language that can call a C library. In
release.json the package is `c`: `headshot_engine`, one shared library with a C API, the same
library the engine plugins are built on. It opens the camera itself and never calls back: the
game polls it once a frame.

The package's `README.md` is the reference, `include/headshot_engine.h` is the API, and its
opening comment gives the rules. Read both before you wire anything. `example.c` is the smallest
whole use.

## Tell the user first

- The package has libraries for the systems release.json lists under `platforms` only. A build
  of the game for any other system has to leave head tracking out: there is no library to load.
- The library does not move the crosshair and does not know about XR headsets: the game has to
  handle both.

## Look

- The language and the build system: CMake, a Visual Studio solution, a Makefile, MSBuild for
  C#, Cargo, or another. How third-party libraries already come into the project (a `vendor`,
  `third_party` or `external` folder, submodules, a package manager), and where the build puts
  the game's program.
- Search the project for `headshot_engine.h`: the folder two above it is the installed package,
  wherever it is, and its `version.txt` holds the installed version. That header at
  `include/headshot_engine.h` is what shows a folder is Headshot's.
- The game's main loop, and the place each frame where its camera's view is final.
- The view's axes: its handedness, its up axis, and the way the camera looks. If the program
  draws no 3D view, ask the user what the head should move.
- How the game finds files beside its program at run time.

## Put the package in place

The download holds `headshot`. It becomes `<third-party folder>/headshot`, replaced whole. The
game must not be running.

Then, in the project's own build system:

- **C and C++.** Add `headshot/include` to the include paths, and link
  `headshot/bin/windows-x86_64/headshot_engine.dll.lib`.
  These steps name the Windows files. On Linux and macOS the README says what to link, the run path
  the program needs, and what a Mac app bundle needs.
- **C#.** Add `headshot/csharp/Native.cs` to the project that calls it (its class is `internal`).
  It is `DllImport` declarations for the API's functions and structs, in the namespace
  `Itsloopyo.Headshot`, with nothing from Unity in it. The only one of the header's constants it
  has is `AbiVersion`: declare the others the game uses, with the header's numbers.
- **Another language.** Load `headshot_engine` by name through its own way of calling C, and
  declare what the header declares. The structs' layouts are the header's.
- **Beside the program.** Add a build step that copies `headshot_engine.dll` and
  `onnxruntime.dll` from `headshot/bin/windows-x86_64` to where the build puts the game's
  program, and the `headshot/models` folder, licence files included, to a `models`
  folder the game ships (without its `.mlpackage` folders, which only macOS reads). The library loads ONNX Runtime from beside itself.
- **Other systems.** If the game also builds for a system the package has no library for,
  compile the module below, the setting and the recenter binding only into the builds that
  have one, by the project's own way of telling its targets apart.

The licences are in `headshot/licenses`, and each folder of models (`headshot`, `geocalib`) also
has its own licence in it.
They are plain files: the user ships them with the game.

## Wire it up

Write one small module that owns the session, in the game's language and style. The package's
README says how each part is done; in short:

- **The session.** Make one when the game starts: `headshot_session_new`, with
  `config.models_dir` the full path of the shipped `models` folder, in UTF-8. The nets load on
  the session's own thread and no camera opens. Check `headshot_engine_abi_version()` against
  the header's first. Free it when the game ends, and never unload the library. One session at
  a time in a process.
- **Each frame.** Take every event (`headshot_session_next_event`), then the pose
  (`headshot_session_pose_at` with `headshot_engine_now_ns()`). Nothing waits and nothing calls
  back.
- **The view.** Put the pose on the view after the game's own camera code, as an offset in the
  view's own space, set afresh each frame and never added to the last frame's. The README's
  table gives the mapping for the three sets of axes the engine plugins use: take the row that
  matches the game's, and tell the user which you took. If none matches, work it out from
  SKILL.md's three checks in step 7, and say that you did. While there is no pose, ease the
  view back to where it stood. The game's aim stays on the view as it was before the head moved
  it.
- **The setting.** `headshot_session_start` when the player turns tracking on, with the chosen
  camera's id or `NULL` for Automatic; `headshot_session_stop` when they turn it off.
- **The camera.** `headshot_session_list_cameras`; then, at `HEADSHOT_EVENT_CAMERAS`,
  `headshot_session_camera_count` and `headshot_session_camera_at` give each camera's id and
  name.
- **Recenter.** `headshot_session_recenter`, bound in the game's input. While an OpenTrack sender
  is followed it does nothing and gives `HEADSHOT_EVENT_RECENTER_EXTERNAL`, with a message to show
  the player.
- **The centre.** Unless the user chose not to keep it, keep it per camera and field of view, and give it back when that camera
  opens, as the README's "The centre" says.
- **Locking on.** While the state is started and the poll's `lock_on` is under 1, leave the view
  alone and draw a mark in the middle of the screen with "Hold still and look at the dot" ("Looking
  for your face" while `tracking` is 0), `lock_on` as its progress, and the recenter key (the runtime's own translations of these words are in
  `packages/headshot/src/lock-on-words.json`). Wait half a second
  before showing it, so that a kept centre does not flash it up.
- **The status.** From `headshot_session_poll`'s state (loading, ready, starting, started,
  failed), its `tracking` (0 while started means no face), and the messages of the events the
  README's "A status" names. A `HEADSHOT_EVENT_START_FAILED` that comes after the player turned
  tracking off is not shown.
- **OpenTrack.** `headshot_session_set_opentrack_port` changes the port, and 0 listens on none.
  `headshot_session_set_opentrack_local_only(session, 1)` listens on 127.0.0.1 alone; by default
  every network interface is listened on, so a phone on the network can send.

If the game has an XR mode, do not start tracking in it.

## Upgrades

The lines that apply name the C library, `headshot_engine`, or its header. Compare the new
header's `HEADSHOT_ENGINE_ABI_VERSION` with the one the game was built against: the game is
rebuilt against the new header either way. In C#, `Native.cs` is replaced with the package.

## Report

Build the game with its own build command if you can run it, and fix what you broke. Tell the
user to run the game, turn head tracking on and try it. What ships with the game:
`headshot_engine.dll` and `onnxruntime.dll` beside the program, the `models` folder, and the
licences in `headshot/licenses`.
