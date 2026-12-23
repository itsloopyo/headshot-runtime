# From C

`crates/headshot-engine` is the tracker as one shared library (`headshot_engine.dll`,
`libheadshot_engine.so`, `libheadshot_engine.dylib`) with a C API,
`crates/headshot-engine/include/headshot_engine.h`. It opens the camera itself, or takes frames
you push in, and never calls back: you poll it once a frame. The engine plugins are built on it,
and anything that can call C can use it the same way (C#'s `DllImport`, Python's `ctypes`).

```sh
pixi run -e native cargo build --release --locked -p headshot-engine
```

`pixi run -e native c-library` builds it as a package for the machine it runs on, in
`target/c-library/headshot`: the library with ONNX Runtime's, the header, `Native.cs`, the
models and the licences. It builds on Windows x64, Linux x64 and macOS arm64, where the Core ML nets are among
the models. Each release carries the three systems' libraries in one package, with the README and
`example.c` in `distribution/c-library`.

The library opens a webcam on Windows, macOS and 64-bit Linux (through Video4Linux2).
When none opens, a start is answered with `HEADSHOT_EVENT_START_FAILED`, and the
session goes on listening for an OpenTrack sender, and follows one that comes, until
`headshot_session_stop`.

Ship it with ONNX Runtime's library beside it (`pixi run -e native native-onnxruntime` puts it
in `packages/headshot/build/native/<platform>`, built from source on Windows), and a models
folder holding `headshot/` and `geocalib/`: in `headshot` the three models from
`models/headshot` it reads (`head-localizer.onnx`, `head-landmarks.onnx` and
`pose-c5-int8conv.onnx`) with that folder's `LICENSE`, and `models/geocalib` as it is, licence
included.

```c
#include "headshot_engine.h"

headshot_config config = { sizeof config };
config.models_dir = "models";       // onnxruntime_path NULL: the one beside headshot_engine
headshot_session *session;
if (headshot_session_new(&config, &session) != HEADSHOT_OK) {
    char why[512];
    headshot_engine_last_error(why, sizeof why);
}
headshot_session_start(session, NULL);  // the default camera, once the nets have loaded

// Once a frame:
headshot_event event = { sizeof event };
char message[512];
while (headshot_session_next_event(session, &event, message, sizeof message) == 1) {
    // HEADSHOT_EVENT_STARTED, _START_FAILED, _CENTRE_TAKEN, _FAILED, ...
}
headshot_poll poll = { sizeof poll };
headshot_session_poll(session, &poll);
// While poll.lock_on is under 1 there is no centre yet: show "Hold still and look at the dot", and leave the view alone.
headshot_pose pose = { sizeof pose };
if (poll.lock_on == 1 && headshot_session_pose_at(session, headshot_engine_now_ns(), &pose) == 1) {
    // pose.x, pose.y, pose.z in centimetres; pose.yaw, pose.pitch, pose.roll in degrees
}

headshot_session_recenter(session);  // when the player asks
headshot_session_free(session);      // and never unload the library after
```

The header's opening comment gives the rules: one session per process, every struct starts
with its `size`, strings are UTF-8. By default the session measures the camera's tilt and
levels the centre by it, as [the native tracker does](../packages/headshot/README.md#the-cameras-tilt). It needs `models/geocalib`
copied into `models_dir` as it is, licence included. `HEADSHOT_EVENT_CENTRE_LEVELLED` says when to
keep the centre again, and `config.camera_tilt = HEADSHOT_CAMERA_TILT_OFF` turns it off.
`engines/unity/com.itsloopyo.headshot/Runtime/Native.cs` is the whole API from C#.

## On iPhone and iPad

`pixi run -e native ios-engine-lib`, on an Apple silicon Mac with Xcode, puts everything an app
needs in `target/ios-engine/headshot`, and each release carries it as `headshot-ios-<version>.zip`.
The API is the same, for iOS 17 and later.
[The package's README](../distribution/ios/README.md) says how an app uses it.
