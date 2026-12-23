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

## Response curves

`headshot::response` shapes how far one axis of the pose goes for how far the head went, so that
small moves near the centre stay as they are and the view speeds up, or slows down, toward the
edges. It can differ each way. The tracker's poses come out with no gain and no curve applied;
this module is the curve to add, and the gain stays the app's own (or is a `Response`'s, below):

```rust
use headshot::response::{Curve, Kind, Side};

let mut yaw = Curve::default(); // the identity: respond(v) gives v back, bit for bit
yaw = yaw.look_preset(Kind::Rotation, Side::Pos, 90.0, gain); // 30 degrees of head looks 90 in game
let sent = yaw.respond(pose.yaw) * gain;
```

A `Curve` is one axis: `linked`, and up to five points each way (`pos`, `neg`), each an input
size `x` and the output `y` it becomes at a gain of 1. The curve is a monotone cubic through
(0, 0) and the points with slope 1 at the centre, and a straight line past the last point. A
side with no points is even (output = input), and while `linked` both directions use `pos`.
`respond` clamps nothing and applies no gain.

The module also holds the rules a curve editor needs, so that every app edits a curve the same
way. These take a curve and give the new one: `move_point`, `set_reach` and `set_look` (the two
sliders), `set_linked`, `make_even`, `look_preset`, and `measure_both` and `measure_each` (a
measured range of head movement). `add_point` and `remove_point` give the new curve with the
index of the point to select, or `None` where they refuse. `handles` and `handle` give what to
show for a side, an even one included, and `sample` the points a graph draws. `Kind::limits`
gives the numbers they hold a rotation or a position axis to. The values a user sees are in output
units, `gain * y`, so the rules that take one take the gain as well.

A curve is checked once, where it is read from storage: `Curve::from_stored`,
`Points::from_stored` for one side, or serde (`{"linked": true, "pos": [{"x": 30, "y": 90}],
"neg": []}`), each of which says what is wrong with a curve it refuses. The rules themselves
take a valid curve and give one.

`Preset` is the curves of all six axes at once (`Axis`: yaw, pitch, roll, x, y, z), so that
every app offers the same ones. It sets no gain. `Preset::ALL` lists them in display order,
`id()` is a name that never changes (for storage and localisation keys), `curve(axis)` and
`curves()` give the curves, and `Preset::matching(&curves)` says which preset six curves are,
if any. It compares the points each direction uses, exactly, so a side kept while linked does
not count, and a curve that is not linked with both sides the same is the linked one.

| Preset | id | What it sets |
|---|---|---|
| `Even` | `even` | Every axis the identity. The default, and what a reset gives. |
| `Cockpit` | `cockpit` | Yaw (28, 100), pitch (22, 60); roll, x, y and z even. |
| `LookBehind` | `look-behind` | Yaw (30, 180), pitch (22, 60); roll, x, y and z even. |

The numbers are what people report using; the doc comments of `Cockpit` and `LookBehind` quote
their sources.

`Response` is what an app does to a whole pose: for each axis an `AxisResponse`, a curve and a
sensitivity (the gain, in `SENSITIVITY_RANGE`). `apply` takes a `Pose` and `apply_packet` the six
values of an OpenTrack packet, so a pose that came from another tracker is shaped like one of the
runtime's own. An axis with nothing set gives its value back bit for bit. On any other,
yaw and roll are held to 180 degrees, pitch to 90 and a move to 100 m. An app that listens for
other trackers should shape their poses only when the player asks: OpenTrack has curves of its own,
and the two would stack. headshot-engine has the same as
`headshot_session_set_response`, `headshot_session_set_response_preset` and
`headshot_session_set_opentrack_response`.

From Swift or C the same functions are `headshot_response_*` in `headshot.h` (the `HeadshotFFI`
module), over a plain `HeadshotResponseCurve` struct. From Kotlin they are `HeadshotResponse`
in `android/kotlin`.
