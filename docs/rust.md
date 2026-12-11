# In a native app (Rust)

`headshot` is the tracker; `headshot-ort` runs its nets on ONNX Runtime, loaded at run time from
a shared library your app ships (`onnxruntime.dll`, `libonnxruntime.so`, `libonnxruntime.dylib`).
You open the camera and pass the luma plane, one byte per pixel, with a capture time in
nanoseconds on the same clock as `now_ns`.

```rust
use headshot::output::Output;
use headshot::smoothing::Engine;
use headshot::tracker::{Frame, Lane, Tracker, DEFAULT_FOV_DEG};
use headshot_ort::{block_on, now_ns, Files, FrameNets, LaneNets};

let files = Files { onnxruntime: "onnxruntime.dll".into(), models: "models".into() };
let mut tracker = Tracker::new(FrameNets::load(&files)?, now_ns, DEFAULT_FOV_DEG);
let mut lane = Lane::new(LaneNets::load(&files)?, now_ns);
let mut output = Output::webcam_default();
// Steady runs inside the tracker, which reads the picture; Headlock also registers the face
// between frames. Set both again whenever the engine changes.
tracker.set_steadying(output.engine().steadies());
tracker.set_registering(output.engine() == Engine::Headlock);

for (luma, width, height, capture_ns) in frames {
    if !tracker.admit(&Frame { luma: &luma, width, height, capture_ns })? {
        continue; // a repeat, or a frame ahead of the tracker's pace
    }
    let job = tracker.take_lane_job();
    let tracked = block_on(tracker.track())?;
    if let Some(job) = job {
        tracker.lane_answer(block_on(lane.run(job)));
    }
    let signals = tracked.map(|_| tracker.signals());
    let (_centre, pose) = output.step(tracked.as_ref(), signals.as_ref(), now_ns());
    if let Some(pose) = pose {
        // pose.x, pose.y, pose.z in centimetres; pose.yaw, pose.pitch, pose.roll in degrees
    }
}
```

`output.calibration.press(now_ns())` recenters. The lane job (the localizer, which finds the
head in the whole frame) is run inline here for brevity; a real host runs it on another thread
and hands the answer back whenever it lands. `crates/headshot-native` is a complete host.
`poseAt`'s in-between filling is only in the npm package.

An app that sends the poses over OpenTrack UDP, or listens on its port (4242 by default), can
let another tracker sending there take precedence with `headshot::give_way::GiveWay`. Each look,
pass it when the camera started and when a sender other than the camera was last heard. It
says to stop the camera once another tracker has sent within the last second, and to start it
again after that tracker has been quiet for 10 seconds. It opens no socket: the app listens
and tells its own packets from another tracker's by their source address.

