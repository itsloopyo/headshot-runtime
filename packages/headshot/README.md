# @itsloopyo/headshot

Webcam head tracking for web pages, browser games, Electron apps and Capacitor iPhone and iPad
apps. Camera frames go in, and a head pose comes out: x, y and z in centimetres, yaw, pitch and
roll in degrees, on OpenTrack's axes. Everything runs in the app: nothing is downloaded from the
internet and the user installs nothing.

The repository is https://github.com/itsloopyo/headshot-runtime.

## Try it

You need Docker and [pixi](https://pixi.sh). In a checkout of the repository, run
`pixi run demo`, open http://127.0.0.1:8090/demo/hello.html and allow the camera. The page
is `packages/headshot/demo/hello.html`, the smallest whole use of the package:

```html
<button id="recenter">Recenter</button>
<pre id="out">Starting...</pre>
<script type="module">
  import { startHeadTracker } from '../dist/index.js';

  const out = document.getElementById('out');
  let centred = false;
  const tracker = await startHeadTracker({ onPose: () => {}, onCentre: () => (centred = true) });
  document.getElementById('recenter').onclick = () => tracker.recenter();
  // ...then each frame, tracker.poseAt() gives { yaw, pitch, roll, x, y, z, ... } or null.
</script>
```

Rotation shows straight away. Position stays at zero until there is a centre: the tracker
takes one the first time your head holds still, and Recenter takes a new one. A page has to
come from a web server, as here: opened straight from disk, the tracker's workers can't load.
`http://127.0.0.1:8090/demo/` is a fuller demo: a small first person shooter where your head
looks and the mouse aims, with the tracker's status.

## In a web page

### Build the package

With Docker and [pixi](https://pixi.sh) installed:

```sh
pixi run package
```

This writes `packages/headshot/dist`. `index.js` and its types are what your page imports.
`assets/` (about 80 MB) holds the tracker's workers, its WebAssembly, ONNX Runtime Web and the
models. Ship `dist` with your app as one folder. The tracker loads `assets/` from beside
`index.js`, from your own app's files: nothing is downloaded from the internet. If a bundler
moves `index.js` away from `assets/`, pass the folder's address as `assetsUrl`. It has to be on
the page's own origin.

The page does not need to be cross-origin isolated.

### Track a head

```js
import { startHeadTracker } from '@itsloopyo/headshot';

const tracker = await startHeadTracker({
  onPose: () => {},
  onError: (e) => console.error(e),
});
const DEG = Math.PI / 180;

// camera: a three.js camera. Yaw and sway turn and move the other way on three.js's axes.
function draw() {
  const pose = tracker.poseAt();
  if (pose) camera.rotation.set(pose.pitch * DEG, -pose.yaw * DEG, pose.roll * DEG, 'YXZ');
  requestAnimationFrame(draw);
}
requestAnimationFrame(draw);
```

`startHeadTracker` opens the camera and loads the nets at the same time, and resolves once
both are ready.

| Option | What it is |
|--------|------------|
| `onPose` | Called for each frame the tracker reads, with the pose, or `null` when that frame gave none. Required. |
| `onError` | Called once if the tracker fails, after it has stopped. Unset, the error is reported as uncaught. |
| `assetsUrl` | Where `dist/assets` is served from. Unset, the `assets` folder beside `index.js`. |
| `backend` | `'wasm'` (the CPU), `'webgpu'` or `'native'`. Unset or `'auto'`: the native tracker if `native` is given and it starts; otherwise, on a phone or tablet whose browser has WebGPU (unless `cpuWorkers` is given), whichever of `'webgpu'` and `'wasm'` is the faster when timed at the start, and `'wasm'` everywhere else. |
| `native` | The app's native tracker, in an Electron app. See [In an Electron app](#in-an-electron-app). |
| `cpuWorkers` | How many workers run the pose net on the CPU. Unset, the core count less two, from 1 to 4. |
| `fovDeg` | The camera's diagonal field of view in degrees. Unset, 56 (`DEFAULT_FOV_DEG`). |
| `smoothing` | See [Smoothing](#smoothing). |
| `poseReads` | How many times a tracked frame reads the head with the pose net: `'four'` (unset), `'spread'` (six), `'all'` (19) or `'one'`. With more than one, the first read gives the head's place and size and its rotation is the average of the others', so more reads average more of the pose net's noise out of the rotation and are more work for the pose net every frame. In the browser and in the native tracker; a tracker with no pose net (ARKit, Vision) takes no notice of it. |
| `video` | A playing `<video>` of the camera. Unset, the tracker opens a camera itself and closes it at `stop()`. |
| `cameraId` | Which camera to open, an id from `listCameras()`. Unset, the default camera. |
| `onCentre`, `centre` | See [The centre](#the-centre). |
| `cameraTilt`, `onCameraTilt` | See [The camera's tilt](#the-cameras-tilt). |

The tracker:

| Member | What it does |
|--------|--------------|
| `poseAt(nowMs?)` | The pose to draw now, or `null` while no head is tracked. Call it once per drawn frame: it fills in between camera frames so the view doesn't step at the camera's rate. |
| `recenter()` | Takes the next tracked frame as the centre. Resolves `true` once taken, `false` if no head was tracked within a quarter of a second. |
| `setFov(deg)` | Changes the field of view from the next frame. Drops the centre. |
| `setSmoothing(smoothing)` | Changes the filter. |
| `setPoseReads(reads)` | Changes how many times a frame the pose net reads the head, as the `poseReads` option, from the next frame read. The centre stays; the tracker can give no pose for a few frames while it measures how far apart the new reads are. A name it does not know throws a `RangeError`. On a tracker whose `poseNet` is `null` it does nothing more than check the name. |
| `stop()` | Stops tracking, and closes the camera if the tracker opened it. |
| `tracking` | Whether a head is being tracked. |
| `status` | Diagnostics: the crop, the localizer's box and score, `rate_hz` against `camera_hz`, `behind`, the pose net's time and capture-to-pose latency. |
| `backend` | `'wasm'`, `'webgpu'` or `'native'`. |
| `simd`, `cpuWorkers` | On the CPU, `'relaxed'` or `'plain'` SIMD (plain is about a fifth of the speed), and the worker count. |
| `poseNet` | The pose net in use: `'pose-c4'`. `null` for ARKit and Vision. |
| `poseReads` | The pose net's reads a frame, as started with or last set: `'one'`, `'four'`, `'spread'` or `'all'`. `null` for ARKit and Vision. |
| `frames` | Where camera frames are read: `'worker'`, `'page'` or `'native'`. |

`listCameras()` returns `{ id, label }` for each camera. It is empty until the page has camera
permission.

### The pose

On OpenTrack's axes, relative to the centre. No gain or response curve is applied: add your
own if you want one.

| Field | What it is |
|-------|------------|
| `x`, `y`, `z` | Sway, heave and surge, in centimetres. |
| `yaw`, `pitch`, `roll` | Degrees. |
| `qw`, `qx`, `qy`, `qz` | The same rotation as a quaternion. |
| `captureMs` | When the frame was captured, on `performance.now()`'s clock. |
| `recentered` | True on the first pose from a new centre. |

### Smoothing

```js
tracker.setSmoothing({ filter: 'hold', amount: 0.5, holdMoves: 0.5, afterHold: 0.5, afterHoldFilter: 'one-euro' });
```

Those are the defaults, exported as `DEFAULT_SMOOTHING`.

| Field | What it is |
|-------|------------|
| `filter` | `'steady'`, `'hold'`, `'accela'`, `'one-euro'` or `'off'`. |
| `amount` | For `hold`, `accela` and `one-euro`: 0 lightest to 1 heaviest. `steady` has no amount. |
| `holdMoves` | For `hold`: how firmly an axis the head isn't moving is held while another moves, 0 to 1. |
| `afterHold` | For `hold`: the amount of a second filter run after it, 0 for none. |
| `afterHoldFilter` | That filter: `'one-euro'` (the default) or `'accela'`. |

No filter runs twice. `off` is the pose as the tracker read it.

`steady` is a Kalman filter on each axis that judges from the picture in the head's box
whether the head is moving: still, it averages the net's frame-to-frame noise away; moving,
it followed a turn 7 to 10 ms behind the pose on the owner's recordings. It has no amount.

`hold` runs on `steady`'s output. It reads from the face whether the head is moving. It holds a
still head steady and follows a moving one without the lag a fixed filter adds to slow turns.

The filter after it smooths a moving head, and the pose trails the head by more the higher
`afterHold` is. The default is `one-euro` at 0.5, with `hold` at 0.5 and `holdMoves` at 0.5. On the owner's
recordings, with `hold` at 0.5 and `holdMoves` at 0.5, `accela` at 0.65 trailed a turn of 5 to
20 degrees a second by about 0.14 s and a faster one by about 0.09 s. `one-euro` at 0.75
trailed by as much and was smoother on a move, but a still head swayed under it by about a
tenth of a degree in yaw where under `accela` it swayed by a hundredth.

`accela` and `one-euro` run on the pose as read, not on `steady`'s output: they were tuned on
it.

### The centre

The pose is relative to a centre. The tracker takes one the first time the head holds still,
and again only when `recenter()` is called. Until there is one, the position stays at zero. To
start later sessions already centred, keep it:

```js
const tracker = await startHeadTracker({
  onPose: () => {},
  centre: localStorage.getItem('headshot-centre') ?? undefined,
  onCentre: (centre) => localStorage.setItem('headshot-centre', centre),
});
```

A centre is only valid for the same camera at the same field of view. One from another tracker
version or field of view makes the start reject with `CentreRefusedError`.

### The camera's tilt

The tracker finds which way is up and levels the centre by it, so a lean toward the screen reads
as forward however the head was pitched at the centre. A head's turns are read in its own frame at
the centre, so a turn reads as yaw however the camera (a laptop's lid leant back, a webcam looking
down from a monitor) is pitched, with the tilt known or not. The levelled centre is given to `onCentre` again. It is
kept as version 2, which versions of the tracker from before it refuse. `cameraTilt: false`
turns this off.

`onCameraTilt` is called with `{ measuring: true }` when the tilt starts being worked out (the
centre is not levelled meanwhile), then with what was found:

- from the frames: `rollDeg`, `pitchDeg` (positive when the camera looks up), `fovDeg` (the
  diagonal field of view it measured, which the tracker does not take up) and their spreads
  `rollSdDeg`, `pitchSdDeg` and `logFocalSd`. In the browser also `ranOn`, `"webgpu"` or
  `"cpu"`, and `gpuRefused` when there was a GPU and it was not used, with why.
- from a phone's or tablet's gravity: `rollDeg`, `pitchDeg` and `source: "gravity"`.
- `{ error }` if it could not be found. Tracking goes on unlevelled.

In a phone's or tablet's browser, with the front camera, the tracker levels by the device's
gravity (`devicemotion`) when the page gets motion events within a second of the start, and
reads it again when the screen turns. iOS sends them only once the page has asked with
`DeviceMotionEvent.requestPermission()` from a tap; the package never asks, so ask before the
start if you want it. The mapping from the device's axes to the camera's follows the W3C spec.

Otherwise the tilt net (`assets/models/geocalib`, 31 MB, under its own CC BY 4.0 licence beside
it) is fetched once the first pose is out, runs in a worker of its own on one frame a second
until it has three, and is then let go. It runs on the GPU where the browser has WebGPU and a
read there after the first takes under 3 s, unless the app chose `backend: 'wasm'`, and
otherwise on one CPU thread. On a desktop:

| | GPU (WebGPU) | CPU, one thread |
|---|---|---|
| a read | 1.5 s the first, about 0.1 s after | 6 to 8 s each |
| start to `onCameraTilt` | about 10 s | about 30 s |

On the CPU the worker uses up to 512 MB of WebAssembly memory, the package's cap; a Node run of
the net held about 800 MB in all. Tracking goes on meanwhile, sharing the CPU. When the frames
turn with the screen, the measured tilt is turned with them; frames that turn a way the tracker
is not told (the other way about, unsaid) are measured again. ARKit does not measure it.

### Loading ahead of time

Load the nets on a loading screen, with no camera open, so starting later only opens the
camera:

```js
import { prepareHeadTracker } from '@itsloopyo/headshot';

const prepared = await prepareHeadTracker();
// later:
const tracker = await prepared.start({ onPose: () => {} });
```

A prepared tracker starts once; `startable` says whether it still can. A camera that fails to
open leaves it startable. `dispose()` releases it unstarted.

### Busy pages

On a desktop the default backend runs the pose net on the CPU in workers, not on the GPU, so a
game holding the GPU doesn't starve it. Ask for `'webgpu'` there only on a page that leaves the
GPU idle. On a phone or tablet with WebGPU the tracker times a frame's pose reads on both at the
start and keeps the faster: an Android phone took over 200 ms on its GPU against 53 on its CPU,
and an iPhone whose CPU read slowly tracked well on its GPU. A phone or tablet is
what the browser says: an Android, iPhone or iPad user agent, or `userAgentData.mobile`. If the
GPU cannot load or run the pose net, the console says why and the CPU is used. The choice is
made once, at the start, on a blank frame's reads, as many as the tracker starts with (four
unless `poseReads` says otherwise), and a later `setPoseReads` does not make it again; the GPU's
first read, which compiles its shaders, is waited for however long it takes.
`status.behind` turns true when the tracker has read under 85% of the camera's frames for a
second, and false again above 95%.

### Demo

`pixi run demo` builds the package and serves `packages/headshot/demo` at
http://127.0.0.1:8090/demo/. It is a yard to walk round and shoot targets in, drawn with WebGL 2
and no libraries, where the look and the aim are two things: the mouse aims the gun, and your
head turns the view one to one on top of that and leans it as far as 20 cm. The gun stays where
the mouse put it while you look away, and a reticle marks where the round will land, so it
crosses the screen as your head turns. W A S D walk, Space jumps, Shift sprints, C crouches, the left button fires,
the right button raises the sights and the next press lowers them, R reloads, Home recenters and Esc brings back the menu.
Started with a finger, it plays with thumbs: one on the left of the picture walks, one on the
right aims, and Fire, Jump and Sights are buttons. The demo tracks on the CPU; `?backend=webgpu`
or `?backend=auto` in the address picks another backend.
The menu sets the smoothing as `setSmoothing` takes it, starting from `DEFAULT_SMOOTHING`. It
also sets the reads a frame, 4, 6 or 19, as `setPoseReads` takes them (`'four'`, `'spread'`,
`'all'`), and they change on the running tracker. The browser keeps both for the next visit.
The smoothing's Defaults button forgets the kept smoothing, so from then on the menu starts from
whatever `DEFAULT_SMOOTHING` is in the package it loads.

With the sights up it works as the head-tracking mods' default aim mode, sights locked. The view
zooms in 1.5 times, and the head's turn and the lean across the view are scaled down by the
same ratio so they move the picture as far as at the hip. The head still turns the view, and
the gun stays on the aim: with your head turned it sits off to one side, sights still lined up.
A lean sideways or up and down moves the gun and the round's start point with the eye, so the
sights stay lined up wherever you lean.
Leaning in brings the eye up to the sights, and stops short of the back of the gun.

`demo.js` is the page, the controls and the few lines that put the head's pose on top of the
aim and place the reticle. `ads.js` is the sights: JavaScript ports of cameraunlock-core's
`AdsFade`, its `LeanHandover` in sights locked, and its zoom compensation. `world.js` is the yard and its rules, and
`render.js` the drawing.

The window (`window.html`) and RC racing (`racing.html`) are labs, not yet shown to everyone:
open the demo as http://127.0.0.1:8090/demo/?labs, and a row of buttons at the top of the menu
switches between them and the yard for the rest of the visit. Opening either page by its own
address shows the row too. The window and RC racing draw the scene from where
your head is, through the screen's own rectangle, so the screen works as a window onto a scene
behind it: desktop VR with a webcam, as an off-axis projection (`offaxis.js`). How true it looks rests on three numbers in their menus: the screen's width, your
distance from it and the camera's field of view. The browser keeps them, and the yard uses the
same field of view. Full screen makes the window the whole screen. Before the camera starts, the
view drifts by itself.

- **The window** is a room behind the screen with five lights to find, each by one move: raise
  your head to look over a low wall, duck to see under a high table, lean to see behind a
  column, lean right to see along a hall through a doorway, and come in close to the screen to
  reach the light at the end of the hall, which is in sight from the start. `window-world.js` is the room.
- **RC racing** is a model circuit on a table behind the screen, seen from where you sit. The
  arrows or W A S D drive, R puts the car back on the track, and on a touch screen there are
  buttons. Your head looks: rise to see over the flask, and duck to look in under the bridge of
  books. The laps are timed, and the browser keeps the best. Until the first race the car drives
  itself. `racing-world.js` is the table, the car and the laps.

A demo opened from another's menu while the camera is on starts it again on the same camera and
centre. `shared.js` holds what the demos share: the smoothing and reads menus and what is
carried from one to the next. `shell.js` is the page around the window and RC racing, and
`scene.js` their drawing.

To put the demo on a website, serve `demo` and `dist` beside each other, as they are in
`packages/headshot`, over HTTPS: a browser lets a page open the camera only on HTTPS or on
localhost. A page on another site that shows the demo in an iframe has to give the iframe
`allow="camera"`, or the browser refuses it the camera.

The menu of each demo ends with the credit the Headshot Model Licence asks for wherever the
models are given out, "Head tracking by Headshot" and this repository's address, and links to
the code's licence, the models' licence and the third-party notices in `dist`. `hello.html`
carries the credit on its last line. Keep them when you put the demo on a site.

Each release puts the demo, as built for that release, on this repository's GitHub Pages site
(the `pages` job in `.github/workflows/release.yml`), at
https://itsloopyo.github.io/headshot-runtime/demo/. The site is `release/pages`, which
`tools/release_assets.py` writes: `demo` and `dist` without `dist/host` and `dist/ios`. The site
is public, models included. Pages has to be set to deploy from GitHub Actions, and the
`github-pages` environment has to allow the release tags (`v*`) to deploy. The `pages` job runs
after the release is published, so if it fails the release is out and only the job needs
re-running, within a day while its upload is kept.

## In an Electron app

The page can track in the browser as above, but the package also includes a native tracker,
`headshot-tracker`, which the app runs beside itself. It opens the camera and runs the nets on
native ONNX Runtime (Core ML on Apple silicon), on its own high-priority threads, and the page
gets the same API and the same poses. Nothing is installed on the user's machine: the program,
ONNX Runtime and the models are files in the package.

### Build it

Build on each system you ship for. It opens the camera on a Mac with Apple silicon and on
Windows (x64); built anywhere else it says so and stops, and the page tracks in the browser.
(`pixi run native` stops on an Intel Mac: Microsoft's ONNX Runtime package has no library for
it.) macOS needs Xcode's command line tools. Windows needs the C++ build tools of Visual Studio
2022 or 2026, git and CMake: there the first run builds ONNX Runtime from source, which takes an
hour or more.

```sh
pixi run native     # the tracker for this machine
pixi run package    # the package, with every native tracker built so far
```

This adds `dist/host`:

| Path | What it is |
|------|------------|
| `index.js` | The Node side: finds the tracker, starts it, lists cameras. |
| `electron-main.js` | `serveHeadTracker`, for the Electron main process. |
| `electron-preload.cjs` | The preload lines, for a non-sandboxed preload to `require`. |
| `models/` | The native models: `headshot/` and `geocalib/`, each with its own licence. |
| `darwin-arm64/` etc. | The program, ONNX Runtime and their licences, per system. |

### Wire it up

Main process:

```js
import { ipcMain } from 'electron';
import { serveHeadTracker } from '@itsloopyo/headshot/host/electron-main';

serveHeadTracker({ ipcMain });
```

Preload script (a sandboxed preload can't `require` a file, so the lines are written out):

```js
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('headTracker', {
  open: async (listener) => {
    // (A line with another tracker's number is one an earlier tracker wrote, still on its way: dropped.)
    let mine;
    ipcRenderer.removeAllListeners('headshot:line');
    ipcRenderer.on('headshot:line', (_event, number, line) => {
      if (number === mine) listener(line);
    });
    const number = await ipcRenderer.invoke('headshot:open');
    if (number === false) return false;
    mine = number;
    return true;
  },
  send: (line) => ipcRenderer.send('headshot:send', line),
  close: () => ipcRenderer.send('headshot:close'),
  cameras: () => ipcRenderer.invoke('headshot:cameras'),
});
```

Page:

```js
import { listCameras, prepareHeadTracker } from '@itsloopyo/headshot';

const prepared = await prepareHeadTracker({ native: window.headTracker });
// Native camera ids differ from the browser's: list them for the tracker you got.
const cameras = await listCameras(prepared.backend === 'native' ? window.headTracker : undefined);
const tracker = await prepared.start({ cameraId: cameras[0]?.id, onPose: () => {} });
```

If there is no native tracker for the machine, or it doesn't start, the page tracks in the
browser and logs why; `backend: 'native'` rejects instead.

Things to know:

- The tracker ends when its page stops it, reloads or closes, or the app quits.
- A page that can reach it can turn the camera on without Electron's permission checks. If your
  app shows pages it didn't write, pass `allow` to decide per request. A command it refuses ends
  that page's tracker with an error.
- With electron-builder, list the system folders and `models` under `asarUnpack`: a program
  can't run from inside an asar archive. If you move `dist/host`, pass its folder as `dir`.
- On macOS the camera is requested in your app's name, so `Info.plist` needs
  `NSCameraUsageDescription`.
- `HEADSHOT_COREML` in the app's environment picks where the nets run on a Mac: `ane` (the
  default), `gpu`, `all`, `cpu` or `off` (ONNX Runtime's CPU).
- `HEADSHOT_CAMERA_TILT=off` in the app's environment turns off measuring the camera's tilt
  ([The camera's tilt](#the-cameras-tilt)); so does `cameraTilt: false` at the start.
- On macOS, `pixi run vision` builds `headshot-vision`, which reads the head with Apple's Vision
  framework instead of the Headshot nets. Start it with `serveHeadTracker({ ..., tracker:
  'vision' })`. It measures the camera's tilt with the same `camera-tilt` line and
  `HEADSHOT_CAMERA_TILT`, and writes `camera-tilt-measuring` when it starts, on the Core ML nets `pixi run -e native native-coreml` writes into
  `darwin-arm64/geocalib`. Those take 16:9 and 4:3 frames on macOS 13 or later; for any other
  frame, Mac or system the `camera-tilt` line has an `error` and the centre is not levelled.

### Without Electron

`@itsloopyo/headshot/host` has `startNativeTracker` and `nativeCameras`; give the page a
`native` of four functions (`NativeHost` in the types).

Or run `headshot-tracker` yourself. It takes lines of JSON on stdin (`start`, `recenter`,
`fov`, `smoothing`, `pose-reads`, `centre`, `cameras`, `camera-tilt`, `stop`) and writes lines of JSON on stdout (`ready`,
`started`, `start-failed`, a `frame` for each camera frame the tracker reads and for one at
which a recenter was answered (a frame let go as too late while fresher ones come, or skipped
by the tracker's pace, has none), `centre-set`, `centre-refused`,
`cameras`, `ended`, `error`, `camera-tilt-measuring`, `camera-tilt`). `crates/headshot-native/src/main.rs` defines them.
`camera-tilt-measuring` comes when the camera opens and its tilt starts being measured, and
`camera-tilt` once it is measured, a few seconds after: `rollDeg`,
`pitchDeg` (positive when the camera looks up), `fovDeg` (the diagonal field of view it
measured, which the tracker does not take up: send `fov` to use it, though the centre goes with
it) and each one's spread, `rollSdDeg`, `pitchSdDeg`, `logFocalSd`. If it can't be measured the
line has only `error`, and tracking goes on with the centre unlevelled. A `ready` line with
`"cameraTilt":true` says the tilt will be measured; `{"type":"camera-tilt","measure":false}`
turns it off (and ends a measuring under way) until `{"type":"camera-tilt","measure":true}`,
which has it measured from the next `start`. A tracker whose `ready` line has no `cameraTilt`
predates the command and is sent none, so `cameraTilt: false` does not reach it.
`{"type":"pose-reads","reads":"all"}` sets how many times a frame the pose net reads the head,
from the next frame read: `"one"`, `"four"` (what it reads until told), `"spread"` or `"all"`. Any
other name is answered with an `error` line, as any line that is no command is. It exits when stdin closes. `headshot-tracker cameras` lists cameras;
`headshot-tracker bench` times the nets.


### Try the native tracker in a terminal

On a Mac with Apple silicon, or on Windows (x64), build the native tracker too, then start it
by hand:

```sh
pixi run native
pixi run package
(echo '{"type":"start"}'; cat) | packages/headshot/dist/host/darwin-arm64/headshot-tracker
```

On Windows the program is `packages/headshot/dist/host/win32-x64/headshot-tracker.exe`, run
from Git Bash. It prints a `ready` line, a `started` line naming the camera, then a `frame`
line for each camera frame with the `pose` in it (`null` while there is no head). Type
`{"type":"recenter"}` and Enter to recenter, and Ctrl+C to stop.

## On iPhone and iPad

The head comes from ARKit's face tracking, not the Headshot nets; this repository centres and
smooths it. The package's Capacitor plugin (`packages/headshot/src/ios/HeadshotARKitPlugin.swift`)
runs the ARSession and needs `HeadshotFFI.xcframework`, built on a Mac by `pixi run -e native
native`. Both land in `dist/ios`: add the Swift file to your app's sources, link the
xcframework and register the plugin. `swift/HeadshotARKit` is a Swift package over the same
library, and `crates/headshot-ffi/include/headshot.h` is its C API.

The head's turns are read about gravity, so a turn in front of a tipped device reads as yaw.
`HeadTracker` needs nothing for it: ARKit's world is levelled by gravity. The plugin gives the
hand-held centre gravity's up each frame from ARKit's view matrix; headphones' turn there is
levelled by the up when they were lined up with the face. An app that hands
`headshot_arkit_step` poses in the camera's own frame gives the device's up in that frame with
`headshot_arkit_set_camera_up`, from its gravity sensor.

ARKit's poses are smoothed as the Headshot tracker's are, Hold then the filter after it, with
still told from moving by the pose's own speed. An app that sets the smoothing takes its start from the
runtime: `headshot_default_smoothing(&s)` gives every setting, `headshot_arkit_set_all_smoothing`
sets them, and `headshot_arkit_filters_for(knob, vision, &filters)` gives Accela's and One Euro's
numbers at a knob, for an app that runs one of them alone (`vision` for Apple Vision's poses on a
device with no TrueDepth camera).


## Licence

The code is MIT (`LICENSE`). Parts of `smoothing.rs`, `tracker.rs`, `preprocess.rs` and
`quat.rs` in `crates/headshot` are ported from [opentrack](https://github.com/opentrack/opentrack)
and are also under its ISC licence; see `THIRD-PARTY-NOTICES.md`. The face points the Vision
tracker fits to (`crates/headshot-ffi/src/pnp.rs`) are taken from
[ICT-FaceKit](https://github.com/ICT-VGL/ICT-FaceKit)'s mesh, under its MIT licence.
`THIRD-PARTY-NOTICES.md` also lists what went into training the models.

The models are **not** MIT. They are under the Headshot Model Licence in
`models/headshot/LICENSE`. In short, they are free, with a credit, in:

- any game, however big or profitable
- free mods for games
- tools and plugins for game developers
- anything else non-commercial

Not allowed unless itsloopyo agrees in writing:

- standalone head trackers, free or paid
- using the models to train other tracking models
- business or government use outside games and game development
- charging for the models, or for a plugin or mod built on them

The credit is the words "Head tracking by Headshot" and this repository's address, in your
credits, about screen or notices, or in your documentation or download page if you have none of
those. The licence text goes with every copy of the models: `models/headshot/LICENSE` beside
them, or its text in your documentation or third-party notices.

The camera tilt net, `models/geocalib/geocalib-pinhole-int8w.onnx`, is not one of the Headshot
models. It is a changed copy of [GeoCalib](https://github.com/cvg/GeoCalib)'s weights by
Alexander Veicht, Paul-Edouard Sarlin, Philipp Lindenberger and Marc Pollefeys, under CC BY 4.0:
ship `models/geocalib/LICENSE` with it, which credits them. The Core ML programs made from it for
`headshot-vision` ship with the same file beside them. `crates/headshot/src/camera_tilt.rs`
reproduces parts of GeoCalib's Apache-2.0 code (see `THIRD-PARTY-NOTICES.md`).

`models/headshot/LICENSE` is the wording that counts; this is only a summary. Contact:
itsloopyo at outlook.com
