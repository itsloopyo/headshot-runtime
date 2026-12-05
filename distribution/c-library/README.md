# Headshot C library

Webcam head tracking inside a game on its own engine. `headshot_engine` is one shared library
with a C API: it opens the camera, reads the player's head and gives a pose to put on the game's
view. Anything that can call C can use it. The Godot, Unity and Unreal packages are built on it.

This package has libraries for Windows x86_64 only.

## What is here

| Path | What it is |
|---|---|
| `include/headshot_engine.h` | The API. Its opening comment gives the rules. |
| `bin/windows-x86_64/` | `headshot_engine.dll`, ONNX Runtime's `onnxruntime.dll`, which it loads from beside itself, and `headshot_engine.dll.lib`, the import library a C or C++ program links. |
| `csharp/Native.cs` | The API's functions and structs from C# (`DllImport`), in the namespace `Itsloopyo.Headshot`, with nothing of Unity in it. Of the header's constants it has only `AbiVersion`. |
| `models/` | The Headshot models in `headshot` and GeoCalib's camera tilt net in `geocalib`, each folder with its own licence. |
| `licenses/` | The licences that ship with the game. |
| `example.c` | The smallest whole use: lists the cameras, opens one and prints the pose each frame. |

## Use it

1. Compile against `include`, and link `bin/windows-x86_64/headshot_engine.dll.lib`. From C#,
   add `csharp/Native.cs` to the project (its class is `internal`, so it goes in the assembly
   that calls it) and declare the other header constants the game uses, from the header's numbers.
   From another language, load `headshot_engine` by name.
2. Ship `headshot_engine.dll` and `onnxruntime.dll` beside the game's program, and the `models`
   folder as it is, licence files included. Give `headshot_config.models_dir` the folder's full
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

## The pose

`x`, `y` and `z` are sway, heave and surge in centimetres, and `yaw`, `pitch` and `roll` are
degrees, relative to the centre, on OpenTrack's axes. Nothing is scaled: one to one with the
head. The engine plugins put it on their own axes like this:

| The game's axes | Rotation | Position |
|---|---|---|
| Right-handed, Y up, looking down -Z (Godot) | Euler angles in YXZ order: X `pitch`, Y `-yaw`, Z `roll` | (`-x`, `y`, `z`) / 100, in metres |
| Left-handed, Y up, looking down +Z (Unity) | `Quaternion.Euler(-pitch, yaw, roll)` | (`-x`, `y`, `-z`) / 100, in metres |
| Left-handed, Z up, looking down +X (Unreal) | `FRotator(pitch, yaw, -roll)` | (`-z`, `-x`, `y`), in centimetres |

Apply it as an offset from where the view stood, set afresh each frame, never added to the last
frame's. While `headshot_session_pose_at` returns 0 there is no head to follow: ease the view
back to where it stood.

## The centre

The pose is relative to a centre. The session takes one the first time the head holds still, and
again at `headshot_session_recenter`. To start later sessions already centred, keep it: at
`HEADSHOT_EVENT_CENTRE_TAKEN` and `HEADSHOT_EVENT_CENTRE_LEVELLED`, save the string
`headshot_session_kept` gives, under the open camera's id (`headshot_session_camera`) and the
field of view. At `HEADSHOT_EVENT_STARTED`, give that camera's kept centre back with
`headshot_session_set_centre`. One from another version or field of view is refused
(`HEADSHOT_EVENT_CENTRE_REFUSED`): drop it. `headshot_session_kept` returns the string's full
length and cuts it to a short buffer, and a cut string is no centre: the Godot plugin reads it
into 4096 bytes and takes a length at or past that as an error.

## What a game shows the player

- **A setting, off until the player turns it on.** No camera opens before `headshot_session_start`.
- **A camera choice.** Call `headshot_session_list_cameras`. At `HEADSHOT_EVENT_CAMERAS`,
  `headshot_session_camera_count` gives how many there are and `headshot_session_camera_at` each
  one's id and name (the event's own message says why when the listing failed). Pass the chosen
  id to `headshot_session_start`, or `NULL` for the system's choice: on Windows the real cameras
  are tried in the list's order, each given 3 s to give a picture, and the last is kept (a
  virtual one such as NDI's only when there is no real camera).
- **A status.** `headshot_session_poll` gives the state: loading, ready (off), starting, started
  or failed. Started with `tracking` 0 means the camera is open and sees no head. The messages
  of `HEADSHOT_EVENT_START_FAILED` and `HEADSHOT_EVENT_ENDED` say why the camera did not open or
  stopped, and `HEADSHOT_EVENT_FAILED`'s why the session itself ended. A start the game stops
  before it has begun is answered with `HEADSHOT_EVENT_START_FAILED` too: show it only while the
  player still has tracking on. `HEADSHOT_EVENT_ERROR` says what else could not be done, such as
  a port another program holds.

## OpenTrack

While tracking is on, the session listens on UDP port 4242, on every network interface, for
OpenTrack's packets, so it works with any OpenTrack compatible tracker. From the first packet
it follows them in place of the webcam, which it closes; one second after the last it opens the
webcam again (`HEADSHOT_EVENT_SOURCE` each time). `headshot_session_set_opentrack_port` changes
the port, and 0 listens on none. `headshot_session_set_opentrack_local_only` with 1 listens on
127.0.0.1 alone, so only a sender on this machine sending to 127.0.0.1 is heard.

## Things to know

- One session at a time in a process: free one before making the next. Once one has been made,
  never unload the library.
- Nothing calls back and no call waits: loading, opening the camera and listing the cameras run
  on the session's thread, and the game polls.
- Every struct starts with `size`: set it to `sizeof` the struct before each call.
- The libraries are built with the C runtime linked in, and load without the Visual C++
  runtime's DLLs.
- The engine plugins turn themselves off while an XR headset drives the view. The library knows
  nothing of headsets: a game with a VR mode does that itself.
- By default the session measures the camera's tilt from its first frames, with the net in
  `models/geocalib`, and levels the centre by it. `config.camera_tilt = HEADSHOT_CAMERA_TILT_OFF`
  turns that off.

## Licence

The library's code is MIT, with parts ported from opentrack (ISC) and from GeoCalib
(Apache-2.0): `licenses/LICENSE` and `licenses/THIRD-PARTY-NOTICES.md` say which. The models in
`models/headshot` are under another licence, the Headshot Model Licence
(`models/headshot/LICENSE`). In short, they are free, with a credit, in games, in free mods for
games, in tools and plugins for game developers, and in anything non-commercial. The credit is
the words "Head tracking by Headshot" and the address
https://github.com/itsloopyo/headshot-runtime, in the game's credits, about screen or notices.
The licence itself is the terms, not this summary.

`models/geocalib` is GeoCalib's camera tilt net, not a Headshot model, under CC BY 4.0
(copyright 2024 ETH Zurich): the `LICENSE` beside it goes with it. `licenses` also holds ONNX
Runtime's licence and those of the Rust crates compiled into the library. Ship them with the
game.
