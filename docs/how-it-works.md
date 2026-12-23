# How it works

Three nets. The localizer finds the head in the frame. The pose net reads position, size and
rotation from a 129x129 crop of it, four times a frame (once narrow, and through three windows
whose rotations are averaged). The landmark net checks the crop holds a face.

A fourth net, [GeoCalib](https://github.com/cvg/GeoCalib)'s, reads which way is up and how
wide the view is at every pixel of a whole frame. `crates/headshot/src/camera_tilt.rs` fits the
camera's roll, pitch and focal length to that, as GeoCalib does, and the centre is levelled by
the result: leans are then measured level, not along the camera's axes. (The head's turns are
read in its own frame at the centre, which needs no tilt.)

The tracker owns no threads, clock or inference runtime: it reaches the nets through async
traits (`PoseNets`, `Landmarks`, `LocalizerNets`), so the same code runs natively and in the
browser.

| Path | What it is |
|------|------------|
| `crates/headshot` | The tracker. |
| `crates/headshot-ort` | Its nets on native ONNX Runtime. |
| `crates/headshot-native` | `headshot-tracker`, the native tracker program. |
| `crates/headshot-host` | The camera and threads around the tracker, which the program and the engine library share. A Rust app can use it directly: without its default `camera` feature it has no camera code, and the app pushes its own camera's frames in. |
| `crates/headshot-engine` | `headshot_engine`, the shared library with the C API. |
| `engines/godot`, `engines/unity`, `engines/unreal` | The game engine plugins. |
| `crates/headshot-wasm` | The tracker compiled to WebAssembly. |
| `crates/headshot-posenet` | The pose net in WebAssembly int8 SIMD, for the browser's CPU path. |
| `crates/headshot-jni`, `android/kotlin` | The Android library. |
| `crates/headshot-ffi`, `swift/HeadshotARKit` | The iOS C API and Swift package. |
| `packages/headshot` | The npm package. |
| `vision` | `headshot-vision`, the macOS Vision framework tracker. |
| `models/` | The Headshot models in `models/headshot` (Headshot Model Licence), and GeoCalib's in `models/geocalib` (CC BY 4.0), each folder with its own licence. |
