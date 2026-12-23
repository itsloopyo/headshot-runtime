# Headshot C library

Webcam head tracking inside a game on its own engine. `headshot_engine` is one shared library
with a C API: it opens the camera, reads the player's head and gives a pose to put on the game's
view. Anything that can call C can use it. The Godot, Unity and Unreal packages are built on it.

A release's package has libraries for Windows x86_64, Linux x86_64 and macOS on Apple silicon: the
folders in `bin` say which are here. One built from the repository with `pixi run -e native c-library`
has those of the system it was built on.

## What is here

| Path | What it is |
|---|---|
| `include/headshot_engine.h` | The API. Its opening comment gives the rules. |
| `bin/windows-x86_64/` | `headshot_engine.dll`, ONNX Runtime's `onnxruntime.dll`, which it loads from beside itself, and `headshot_engine.dll.lib`, the import library a C or C++ program links. |
| `bin/linux-x86_64/` | `libheadshot_engine.so`, which a C or C++ program links as it is, and `libonnxruntime.so`, which it loads from beside itself. |
| `bin/macos-arm64/` | The same two as `libheadshot_engine.dylib` and `libonnxruntime.dylib`. |
| `csharp/Native.cs` | The API's functions and structs from C# (`DllImport`), in the namespace `Itsloopyo.Headshot`, with nothing from Unity in it. The only one of the header's constants it has is `AbiVersion`. |
| `models/` | The Headshot models in `headshot` and GeoCalib's camera tilt net in `geocalib`, each folder with its own licence. `headshot` holds the Core ML nets (`.mlpackage`) too, which only macOS reads: leave them out of a Windows or Linux build. |
| `licenses/` | The licences that ship with the game. |
| `example.c` | The smallest whole use: lists the cameras, opens one and prints the pose each frame. |

## Use it

1. Compile against `include`, and link `bin/windows-x86_64/headshot_engine.dll.lib`, or on Linux
   and macOS the engine library itself, with a run path (below). From C#,
   add `csharp/Native.cs` to the project (its class is `internal`, so it goes in the assembly
   that calls it) and declare the other header constants the game uses, from the header's numbers.
   From another language, load `headshot_engine` by name.
2. Ship `headshot_engine.dll` and `onnxruntime.dll` (or that system's two) beside the game's program, and the `models`
   folder, licence files included (without the `.mlpackage` folders on Windows and Linux). Give `headshot_config.models_dir` the folder's full
   path, in UTF-8: a relative one is taken from the working directory.
3. Make one session when the game starts. The nets load on the session's own thread, and no
   camera opens. Call `headshot_session_start` when the player turns head tracking on, and
   `headshot_session_stop` when they turn it off.
4. Once a frame, take the events (`headshot_session_next_event`) and the pose to draw now
   (`headshot_session_pose_at`), and put the pose on the view after the game's own camera code.
5. Bind `headshot_session_recenter` to an action in the game's input.

`example.c` does steps 1 to 4, printing the pose where a game would draw with it. From Visual
Studio's "x64 Native Tools Command Prompt", in this folder:

```bat
cl /I include example.c /link bin\windows-x86_64\headshot_engine.dll.lib
copy bin\windows-x86_64\*.dll .
.\example models
```

It prints the library's version, the cameras, the camera it opened, the head's pose for ten
seconds, and how many frames it read. `.\example models 0` lists the cameras and opens none.

On Linux:

```sh
cc -I include example.c bin/linux-x86_64/libheadshot_engine.so -Wl,-rpath,'$ORIGIN' -o example
cp bin/linux-x86_64/*.so .
./example models
```

The library is found by its name, `libheadshot_engine.so`, so the program needs the run path
`$ORIGIN` to find it beside itself. The Linux
libraries, built with the repository's pixi, need glibc 2.28 or later.

On macOS, where they need macOS 14 or later (ONNX Runtime's does):

```sh
cc -I include example.c bin/macos-arm64/libheadshot_engine.dylib -Wl,-rpath,@executable_path -o example
cp bin/macos-arm64/*.dylib .
./example models
```

macOS asks for the camera on behalf of the terminal the example was started from. A game is an app
bundle: its Info.plist needs `NSCameraUsageDescription`, a hardened one needs the
`com.apple.security.device.camera` entitlement, and both libraries are signed with it. The run path
is `@executable_path/../Frameworks` if they are in the bundle's `Frameworks`.

## The pose

`x`, `y` and `z` are sway, heave and surge in centimetres, and `yaw`, `pitch` and `roll` are
degrees, relative to the centre (an OpenTrack sender's own centre while one is followed), on OpenTrack's axes. They are one to one with
the head unless a response is set (below). The engine plugins put it on their own axes like this:

| The game's axes | Rotation | Position |
|---|---|---|
| Right-handed, Y up, looking down -Z (Godot) | Euler angles in YXZ order: X `pitch`, Y `-yaw`, Z `roll` | (`-x`, `y`, `z`) / 100, in metres |
| Left-handed, Y up, looking down +Z (Unity) | `Quaternion.Euler(-pitch, yaw, roll)` | (`-x`, `y`, `-z`) / 100, in metres |
| Left-handed, Z up, looking down +X (Unreal) | `FRotator(pitch, yaw, -roll)` | (`-z`, `-x`, `y`), in centimetres |

Apply it as an offset from where the view stood, set afresh each frame, never added to the last
frame's. While `headshot_session_pose_at` returns 0 there is no head to follow: ease the view
back to where it stood.

## The centre

The pose is relative to a centre. The session sets one by itself once the player keeps their head
still for a second and a half, and again when you call `headshot_session_recenter`.

`headshot_session_poll` gives `lock_on`, how near it is to the first one: 0 with no head or one
moving, rising while the head keeps still, and exactly 1 once there is a centre or an OpenTrack
sender is followed. While the state is started and `lock_on` is under 1, leave the view where it
stands (a pose from then is the camera's view of the head), and show the player a mark in the
middle of the screen with "Hold still and look at the dot", and `lock_on` as its progress. Name the
button that recenters too: pressing it locks on at once. `example.c` waits the same way.

To start later sessions
already centred, at `HEADSHOT_EVENT_CENTRE_TAKEN` and `HEADSHOT_EVENT_CENTRE_LEVELLED`, save the
string `headshot_session_kept` gives, under the open camera's id (`headshot_session_camera`) and
the field of view (as last set when the event is taken: setting the one already found keeps the centre,
and `HEADSHOT_EVENT_CENTRE_LEVELLED` then comes for it to be saved under the new value). At `HEADSHOT_EVENT_STARTED`, give that camera's saved centre back with
`headshot_session_set_centre`. One from another version or field of view is refused
(`HEADSHOT_EVENT_CENTRE_REFUSED`): drop it. `headshot_session_kept` returns the string's full
length, and cuts the string off if your buffer is too short. A cut string can't be used as a
centre: the Godot plugin reads into 4096 bytes and treats a length of 4096 or more as an error.

## What a game shows the player

- **A setting, off until the player turns it on.** No camera opens before `headshot_session_start`.
- **A camera choice.** Call `headshot_session_list_cameras`. At `HEADSHOT_EVENT_CAMERAS`,
  `headshot_session_camera_count` gives how many there are and `headshot_session_camera_at` each
  one's id and name (the event's own message says why when the listing failed). Pass the chosen
  id to `headshot_session_start`, or `NULL` for the system's choice: on Windows and Linux the real cameras
  are tried in the list's order, each given 3 s to give a picture, and the last is kept (a
  virtual one such as NDI's only when there is no real camera).
- **A status.** `headshot_session_poll` gives the state: loading, ready (off), starting, started or
  failed. Started with `tracking` 0 means the camera is open and sees no head. The messages of
  `HEADSHOT_EVENT_START_FAILED` and `HEADSHOT_EVENT_ENDED` say why the camera did not open or
  stopped, and `HEADSHOT_EVENT_FAILED`'s message says why the session itself ended. A start the
  game stops before it has begun is answered with `HEADSHOT_EVENT_START_FAILED` too: show it only
  while the player still has tracking on. `HEADSHOT_EVENT_ERROR` says what else could not be done,
  such as a port another program holds.

## Linux

The webcam opens through Video4Linux2. The player may need to be in the `video` group (the message says so), a Flatpak
needs `--device=all`, and a camera Linux gives only through libcamera or PipeWire, as some newer
laptops' are, is not seen.

## When no camera opens

`headshot_session_start` is answered with `HEADSHOT_EVENT_START_FAILED`. Tracking is still on after
that: the session goes on listening for OpenTrack until `headshot_session_stop`, and follows a sender
whenever one sends. Once such a sender goes quiet no camera is tried again until the next
`headshot_session_start`. The game can also push in frames from a camera it opened itself
(`headshot_session_push_frame`), once it has named that camera
(`headshot_session_set_pushed_camera`). The state stays ready while it does, so hold the view until
`lock_on` is 1 for as long as frames are pushed in, and stop asking for the pose once they stop.

## OpenTrack

While tracking is on, the session listens on UDP port 4242, on every network interface, for
OpenTrack's packets, so it works with any OpenTrack compatible tracker. From the first packet
it follows them in place of the webcam, which it closes; one second after the last it opens the
webcam again (`HEADSHOT_EVENT_SOURCE` each time). `headshot_session_set_opentrack_port` changes
the port, and 0 listens on none. `headshot_session_set_opentrack_local_only` with 1 listens on
127.0.0.1 alone, so only a sender on this machine sending to 127.0.0.1 is heard.

The sender's poses are used as it sends them. `headshot_session_set_opentrack_response` with 1 has
the response (below) shape them too. It is off by default, since OpenTrack has curves of its own and
the two would stack. The player recenters in the sender:
`headshot_session_recenter` does nothing while a sender is followed and gives
`HEADSHOT_EVENT_RECENTER_EXTERNAL`, with a message to show the player.

## Response curves

Poses are one to one with the head until a response is set.
`headshot_session_set_response_preset` sets the curves of all six axes: `"even"` (one to one),
`"cockpit"` or `"look-behind"`. `headshot_session_set_response` sets one axis: a sensitivity from
0.1 to 5, and a curve of up to 5 points each way. The response is the last thing done to a pose,
after the smoothing, and holds shaped yaw and roll to 180 degrees, pitch to 90 and a move to 100 m.

## Things to know

- One session at a time in a process: free one before making the next. Once one has been made,
  never unload the library.
- Nothing calls back and no call waits: loading, opening the camera and listing the cameras run
  on the session's thread, and the game polls.
- Every struct starts with `size`: set it to `sizeof` the struct before each call.
- The Windows libraries are built with the C runtime linked in, and load without the Visual C++
  runtime's DLLs.
- The engine plugins turn themselves off while an XR headset drives the view. The library doesn't
  know about headsets, so a game with a VR mode has to do that itself.
- By default the session measures the camera's tilt from its first frames and again at each recenter, with the net in
  `models/geocalib`, and levels the centre by it. `config.camera_tilt = HEADSHOT_CAMERA_TILT_OFF`
  turns that off.

## Licence

The library's code is under the Headshot Runtime Licence, free for anything but clones, ports and
remakes of other people's games made without their permission, with parts ported from opentrack
(ISC) and from GeoCalib (Apache-2.0): `licenses/LICENSE` and `licenses/THIRD-PARTY-NOTICES.md` say
which. The models in `models/headshot` are under another licence, the Headshot Model Licence
(`models/headshot/LICENSE`). In short, they are free, with a credit, in games, in free mods for
games, in tools and plugins for game developers, and in anything non-commercial, but not in
clones, ports or remakes of other people's games made without their permission. The credit is the
words "Head tracking by Headshot" and the address https://github.com/itsloopyo/headshot-runtime,
in the game's credits, about screen or notices. This is only a summary: the licence itself is what
counts.

`models/geocalib` is GeoCalib's camera tilt net, not a Headshot model, under CC BY 4.0
(copyright 2024 ETH Zurich): the `LICENSE` beside it goes with it. `licenses` also holds ONNX
Runtime's licence and those of the Rust crates compiled into the library. Ship them with the
game.
