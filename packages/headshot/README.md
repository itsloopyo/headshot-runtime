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
  import { lockOn, startHeadTracker } from '../dist/index.js';

  const out = document.getElementById('out');
  const tracker = await startHeadTracker({ onPose: () => {} });
  document.getElementById('recenter').onclick = () => tracker.recenter();
  await lockOn(tracker, { text: { stuckMore: 'Or click Recenter to lock on now.' } });
  // ...then each frame, tracker.poseAt() gives { yaw, pitch, roll, x, y, z, ... } or null.
</script>
```

Look at the mark in the middle and keep still for a moment, and the tracker locks on. Press
Recenter to set a new centre. A page has to come from a web server, as here: opened straight from disk, the tracker's workers can't load.
`http://127.0.0.1:8090/demo/` is a fuller demo: a first person shooter and a mountain drive,
with the tracker's status.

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
import { lockOn, startHeadTracker } from '@itsloopyo/headshot';

const tracker = await startHeadTracker({
  onPose: () => {},
  onError: (e) => console.error(e),
});
await lockOn(tracker); // "Hold still and look at the dot", until the tracker has the player's centre
const DEG = Math.PI / 180;

// camera: a three.js camera. Yaw and sway turn and move the other way on three.js's axes.
function draw() {
  const pose = tracker.poseAt();
  if (pose) camera.rotation.set(pose.pitch * DEG, -pose.yaw * DEG, pose.roll * DEG, 'YXZ');
  requestAnimationFrame(draw);
}
requestAnimationFrame(draw);
```

In Chrome on Windows, give a WebGL canvas the `desynchronized: true` context option. On a 60 Hz
screen a frame of the demo reached the screen 17 ms after it was begun with it, and 34 or 50 ms
after without it. It was timed nowhere else. Look for flicker or tearing once it is on, and leave it
out if you see any. three.js does not take the option, so make the context yourself and pass it in:

```js
const context = canvas.getContext('webgl2', { alpha: false, antialias: true, desynchronized: /Windows/.test(navigator.userAgent) });
const renderer = new THREE.WebGLRenderer({ canvas, context, antialias: true });
```

`startHeadTracker` opens the camera and loads the nets at the same time, and resolves once
both are ready.

| Option | What it is |
|--------|------------|
| `onPose` | Called for each frame the tracker reads, with the pose, or `null` when that frame gave none. Required. |
| `onError` | Called once if the tracker fails, after it has stopped. Unset, the error is reported as uncaught. |
| `assetsUrl` | Where `dist/assets` is served from. Unset, the `assets` folder beside `index.js`. |
| `backend` | `'wasm'` (the CPU), `'webgpu'` or `'native'`. Unset or `'auto'`: the native tracker if `native` is given and it starts, otherwise `'wasm'`. The exception is a phone or tablet whose browser has WebGPU: unless `cpuWorkers` is given, the tracker times `'webgpu'` and `'wasm'` at the start and keeps the faster. |
| `native` | The app's native tracker, in an Electron app. See [In an Electron app](#in-an-electron-app). |
| `cpuWorkers` | How many workers run the pose net on the CPU. Unset, the core count less two, from 1 to 4. |
| `fovDeg` | The camera's diagonal field of view in degrees. Unset, the tracker finds it: the one the camera's maker lists, for the cameras it knows, or else one measured with the camera's tilt a few seconds after the start. Until then it is 72 (`DEFAULT_FOV_DEG`), and it stays 72 where the tilt isn't measured: with `cameraTilt: false`, and on a phone or tablet whose own gravity gives the tilt. |
| `smoothing` | See [Smoothing](#smoothing). |
| `poseReads` | How many times the pose net reads the head in each tracked frame: `'four'` (the default), `'spread'` (six), `'all'` (19) or `'one'`. With more than one, the first read gives the head's position and size, and the rotation is the average of the others. More reads mean less noise in the rotation and more work every frame. It works in the browser and in the native tracker; a tracker with no pose net (ARKit, Vision) ignores it. |
| `video` | A playing `<video>` of the camera. Unset, the tracker opens a camera itself and closes it at `stop()`. |
| `cameraId` | Which camera to open, an id from `listCameras()`. Unset, the default camera. |
| `onCentre`, `centre` | See [The centre](#the-centre). |
| `cameraTilt`, `onCameraTilt` | See [The camera's tilt](#the-cameras-tilt). |

The tracker:

| Member | What it does |
|--------|--------------|
| `poseAt(nowMs?)` | The pose to draw now, or `null` while no head is tracked. Call it once per drawn frame: it fills in between camera frames so the view doesn't step at the camera's rate. |
| `recenter()` | Takes the next tracked frame as the centre. Resolves `true` once taken, `false` if no head was tracked within a quarter of a second. |
| `setFov(deg)` | Changes the field of view from the next frame. Drops the centre, unless that is the field of view already in use (`status.fov_deg`). |
| `setSmoothing(smoothing)` | Changes the filter. |
| `setPoseReads(reads)` | Changes the `poseReads` option from the next frame read. The centre stays, but there may be no pose for a few frames while the tracker measures how far apart the new reads are. An unknown name throws a `RangeError`. If `poseNet` is `null`, it only checks the name. |
| `stop()` | Stops tracking, and closes the camera if the tracker opened it. |
| `tracking` | Whether a head is being tracked. |
| `lockOn` | How near the tracker is to its first centre, 0 to 1. See [Locking on](#locking-on). |
| `stopped` | Whether the tracker has stopped, by `stop()` or by failing. |
| `status` | Diagnostics: the crop, the localizer's box and score, `rate_hz` against `camera_hz`, `behind`, the pose net's time and capture-to-pose latency. |
| `backend` | `'wasm'`, `'webgpu'` or `'native'`. |
| `simd`, `cpuWorkers` | On the CPU, `'relaxed'` or `'plain'` SIMD (plain is about a fifth of the speed), and the worker count. |
| `poseNet` | The pose net in use: `'pose-c5'`. `null` for ARKit and Vision. |
| `poseReads` | The current `poseReads` setting: `'one'`, `'four'`, `'spread'` or `'all'`. `null` for ARKit and Vision. |
| `frames` | Where camera frames are read: `'worker'`, `'page'` or `'native'`. |

`listCameras()` returns `{ id, label }` for each camera. It is empty until the page has camera
permission.

### The pose

On OpenTrack's axes, relative to the centre. No gain or response curve is applied: add your
own if you want one. A Rust, Swift or Kotlin app can take the runtime's
[response curves](../../docs/rust.md#response-curves) for it; this package does not carry them.

| Field | What it is |
|-------|------------|
| `x`, `y`, `z` | Sway, heave and surge, in centimetres. |
| `yaw`, `pitch`, `roll` | Degrees. |
| `qw`, `qx`, `qy`, `qz` | The same rotation as a quaternion. |
| `captureMs` | When the frame was captured, on `performance.now()`'s clock. |
| `recentered` | True on the first pose from a new centre. |

### Smoothing

```js
tracker.setSmoothing({ filter: 'headlock', amount: 0.5, headlockMoves: 0.25, afterHeadlock: 0.35, afterHeadlockFilter: 'accela' });
```

Those are the defaults, exported as `DEFAULT_SMOOTHING`.

| Field | What it is |
|-------|------------|
| `filter` | `'steady'`, `'headlock'`, `'accela'`, `'one-euro'` or `'off'`. |
| `amount` | For `headlock`, `accela` and `one-euro`: 0 lightest to 1 heaviest. `steady` has no amount. |
| `headlockMoves` | For `headlock`: how firmly the axes that aren't moving are held while another one moves, 0 to 1. |
| `afterHeadlock` | For `headlock`: the amount of a second filter run after it, 0 for none. |
| `afterHeadlockFilter` | That filter: `'accela'` (the default) or `'one-euro'`. |

Each filter runs at most once. `off` gives the pose as the tracker read it.

`steady` is a Kalman filter on each axis. It looks at the picture inside the head's box to tell
whether the head is moving. While the head is still, it averages out the net's frame-to-frame
noise. While the head turned, it ran 7 to 10 ms behind the pose on my recordings. It has no amount.

`headlock` runs on `steady`'s output. It watches the face to tell whether the head is moving. It keeps
a still head steady and follows a moving one without the lag a fixed filter adds to slow turns.

The filter after it smooths a moving head. The higher `afterHeadlock` is, the further the pose lags
behind the head. The default is `accela` at 0.35, with `headlock` at 0.5 and `headlockMoves` at 0.25. On my
recordings, with `headlock` at 0.5 and `headlockMoves` at 0.5, `accela` at 0.65 trailed a turn of 5 to 20
degrees a second by about 0.14 s and a faster one by about 0.09 s. `one-euro` at 0.75 trailed by as
much and was smoother on a move, but with the head still, yaw swayed by about a tenth of a degree,
against a hundredth with `accela`.

Chosen as the `filter`, `accela` and `one-euro` run on the pose as the tracker read it, not on
`steady`'s output, because that is what they were tuned on.

### Locking on

A new tracker doesn't know where straight ahead is until the player looks at the screen and keeps
still for a second and a half. `lockOn(tracker)` asks them to: it covers the window with a mark to
look at, and brackets that close in on it while they keep still.

```js
const locked = await lockOn(tracker, { text: { stuckMore: 'Or press Home to lock on now.' } });
```

It resolves `true` once the tracker has locked on, at once and with nothing shown if there is
already a centre (a saved one, say), and `false` if the tracker stopped or `signal` was aborted
first. It takes no clicks and no keys, so the game's own menus and keys still work under it. Pause
the game while you wait for it if the player could lose something meanwhile, and give them a way
out (a menu that aborts `signal` or stops the tracker) in case the camera never sees them.

| Option | What it is |
|--------|------------|
| `text` | The words, each replaceable: `looking`, `lookingMore`, `still`, `stillMore`, `stuckMore` and `locked`. `stuckMore` shows after 6 seconds of a head seen and no lock: say which key calls `recenter()`, which locks on at once. Those not given are the package's own, in English, German, Spanish, French, Italian, Japanese, Korean, Dutch, Polish, Brazilian Portuguese, Russian, Turkish, Ukrainian and Chinese (simplified and traditional). |
| `language` | The language of the package's own words, as a tag such as `de` or `pt-BR`. Unset, the browser's languages in order, then English. Set it if the game has a language setting of its own. |
| `accent` | The colour of the mark, and of the brackets once locked on: any CSS colour. Orange unless given. |
| `ink` | The colour of the words and the brackets: any CSS colour. Off-white unless given. |
| `backdrop` | What covers the game until it locks on: any CSS colour, translucent for the game to show through. Black at 60% unless given. |
| `font` | A CSS font family for the words. The system's unless given. |
| `parent` | The element to cover, which needs a CSS position other than static. Unset, the whole window, over a full-screen game too. |
| `signal` | An `AbortSignal` that takes the screen down and leaves the tracker running. |

The four looks can also come from the page's CSS, as the custom properties `--headshot-accent`,
`--headshot-ink`, `--headshot-backdrop` and `--headshot-font`, set on the screen's element
(`headshot-lock-on`) or anywhere above it, `:root` included. An option given wins over the page.

To draw your own, read `tracker.lockOn` each frame: 0 with no head or a moving one, rising while
the head keeps still, and exactly 1 once there is a centre. Leave the view alone until then: a pose
from before it is the camera's view of the head, with the position at zero.

### The centre

The pose is relative to a centre. The tracker sets one by itself once you keep your head still for
a moment, and after that only when you call `recenter()`. Position stays at zero until there is a
centre. To start later sessions already centred, save it:

```js
const tracker = await startHeadTracker({
  onPose: () => {},
  centre: localStorage.getItem('headshot-centre') ?? undefined,
  onCentre: (centre) => localStorage.setItem('headshot-centre', centre),
});
```

A centre is only valid for the same camera, and for the same `fovDeg` if you give one. If you pass one
from another tracker version or another `fovDeg`, the start rejects with `CentreRefusedError`.

### The camera's tilt

The tracker works out which way is up and levels the centre, so leaning toward the screen reads as
forward even if your head was tipped up or down when the centre was set. Turning your head reads as
yaw even if the camera is pitched (a laptop lid leant back, a webcam looking down from a monitor),
whether or not the tilt is known. `onCentre` is called again with the levelled centre. It is saved
as version 4, where one that is not levelled is version 3. `cameraTilt: false` turns
levelling off, and with it measuring the field of view.

The tilt is found when tracking starts and again at each `recenter()`, in case the camera was moved.
After a recenter the centre stays levelled by the last tilt until the new one is known. The field of
view is taken from the first measurement only.

`onCameraTilt` is called with `{ measuring: true }` when the tracker starts measuring the tilt (but
not at a recenter on a device levelled by its gravity), then with the result:

- from the frames: `rollDeg`, `pitchDeg` (positive when the camera looks up), `fovDeg` (the
  diagonal field of view it measured) and their spreads
  `rollSdDeg`, `pitchSdDeg` and `logFocalSd`. In the browser also `ranOn`, `"webgpu"` or `"cpu"`,
  and, if there was a GPU and it was not used, `gpuRefused` with the reason.
- from a phone's or tablet's gravity: `rollDeg`, `pitchDeg` and `source: "gravity"`.
- `{ error }` if it could not be found. Tracking goes on with the centre as it was.

In a phone's or tablet's browser, with the front camera, the tracker levels by the device's
gravity (`devicemotion`) when the page gets motion events within a second of the start, and
reads it again when the screen turns and at each `recenter()`. iOS sends them only once the page has asked with
`DeviceMotionEvent.requestPermission()` from a tap; the package never asks, so ask before the
start if you want it. The mapping from the device's axes to the camera's follows the W3C spec.

Otherwise the tilt net (`assets/models/geocalib`, 31 MB, under its own CC BY 4.0 licence beside it)
is fetched after the first pose. It runs in its own worker on one frame a second until it has read
three, and is then unloaded. It runs on the GPU if the browser has WebGPU and a read there after
the first takes under 3 s, unless the app chose `backend: 'wasm'`. Otherwise it runs on one CPU
thread. On a desktop:

| | GPU (WebGPU) | CPU, one thread |
|---|---|---|
| a read | 1.5 s the first, about 0.1 s after | 6 to 8 s each |
| start to `onCameraTilt` | about 10 s | about 30 s |

On the CPU the worker uses up to 512 MB of WebAssembly memory, the package's cap; a Node run of the
net held about 800 MB in all. Tracking goes on meanwhile, sharing the CPU. When the tracker turns
the frames with the screen, it turns the measured tilt too. If the browser turns them itself, the
tilt is measured again. ARKit does not measure it.

### Loading ahead of time

Load the nets on a loading screen, with no camera open, so starting later only opens the
camera:

```js
import { prepareHeadTracker } from '@itsloopyo/headshot';

const prepared = await prepareHeadTracker();
// later:
const tracker = await prepared.start({ onPose: () => {} });
```

A prepared tracker starts once; `startable` says whether it still can. A camera that fails to open
leaves it startable. `dispose()` releases one you haven't started.

### Busy pages

On a desktop the default backend runs the pose net on the CPU in workers, not on the GPU, so a game
holding the GPU doesn't starve it. Ask for `'webgpu'` there only on a page that leaves the GPU
idle. On a phone or tablet with WebGPU the tracker times a frame's pose reads on both at the start
and keeps the faster: an Android phone took over 200 ms on its GPU against 53 on its CPU, and an
iPhone whose CPU read slowly tracked well on its GPU. The tracker knows a phone or tablet by what
the browser reports: an Android, iPhone or iPad user agent, or `userAgentData.mobile`. If the GPU
cannot load or run the pose net, the console says why and the CPU is used. The choice is made once,
at the start, by timing a blank frame with as many reads as the tracker starts with (four unless
`poseReads` says otherwise). Calling `setPoseReads` later does not repeat it. The GPU's first read
compiles its shaders, and the tracker waits for it however long it takes. `status.behind` turns
true when the tracker has read under 85% of the camera's frames for a second, and false again above
95%.

### Demo

`pixi run demo` builds the package and serves `packages/headshot/demo` at
http://127.0.0.1:8090/demo/. It is one page with two demos, drawn with three.js on WebGL 2. The
links at the top of the menu, or the keys 1 and 2, switch between them while the camera stays
on, and each has an address of its own: `#driving` and `#shooting`. The page opens on driving.
Home recenters and Esc brings back the menu in both.

**Shooting** is a walled yard where you walk round and shoot targets. Looking and aiming are
separate: the mouse aims the gun, and your head turns the view one to one on top of that and leans
it by up to 20 cm. The gun stays where the mouse put it while you look away, and a reticle marks
where the round will land, so it crosses the screen as your head turns. W A S D walk, Space jumps,
Shift sprints, C crouches, the left button fires, the right button raises the sights and the next
press lowers them, and R reloads. Start it by touch and you play with your thumbs: one on the left
of the picture walks, one on the right aims, and Fire, Jump and Sights are buttons.

The demos track on the CPU; `?backend=webgpu` or `?backend=auto` in the address, before the `#`,
picks another backend.
The menu sets the smoothing as `setSmoothing` takes it, starting from `DEFAULT_SMOOTHING`. It
also sets the reads a frame, 4, 6 or 19, as `setPoseReads` takes them (`'four'`, `'spread'`,
`'all'`), and they change on the running tracker. The browser keeps both for the next visit.
The smoothing's Defaults button forgets the kept smoothing, so from then on the menu starts from
whatever `DEFAULT_SMOOTHING` is in the package it loads.

With the sights up it works like sights locked, the head-tracking mods' default aim mode. The view
zooms in 1.5 times, and the head's turn and the lean across the view are scaled down by the same
ratio so they move the picture as far as at the hip. The head still turns the view, and the gun
stays on the aim: with your head turned it sits off to one side, sights still lined up. A lean
sideways or up and down moves the gun and the round's start point with the eye, so the sights stay
lined up wherever you lean. Leaning in brings the eye up to the sights, and stops short of the back
of the gun.

**Driving** is a lap of a lake from the driver's seat. The arrows or W A S D drive, R
puts the car back on the road, and on a touch screen there are buttons. Your head turns the view
to look into a bend or at the dials, and leans it to see round the pillar. The three mirrors are
drawn from where your eye is, so a lean shows more of the road behind. The laps are timed, and the
browser keeps the best. Until the first drive the car drives itself.

Before the camera starts, each demo's view moves by itself, unless the system asks for reduced
motion. The page loads the tracker along with the demo, and the button that starts the camera waits
for both.

`app.js` is the page around the demos: the camera, the menu, the head's pose on each frame and the
switch from one demo to another. `shooter.js` and `driving.js` are the demos. Each
has its rules in a file that Node can test (`world.js`, `driving-world.js`)
and its drawing in others. `ads.js` is the shooter's sights: JavaScript ports of
cameraunlock-core's `AdsFade`, its `LeanHandover` in sights locked, and its zoom compensation.
`gfx.js` is what the demos share of three.js, which the build copies into `demo/vendor`, and
`shared.js` the smoothing and reads menus and what the browser keeps. The pictures and models in
`demo/assets` are from Poly Haven, under CC0.

To put the demo on a website, serve `demo` and `dist` beside each other, as they are in
`packages/headshot`, over HTTPS: a browser lets a page open the camera only on HTTPS or on
localhost. A page on another site that shows the demo in an iframe has to give the iframe
`allow="camera"`, or the browser refuses it the camera.

The menu ends with the credit the Headshot Model Licence asks for wherever the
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
  framework instead of the Headshot nets. Start it with `serveHeadTracker({ ..., tracker: 'vision'
  })`. It measures the camera's tilt too, with the same `HEADSHOT_CAMERA_TILT` setting and the same
  `camera-tilt-measuring` and `camera-tilt` lines. For that it uses the Core ML nets that `pixi run
  -e native native-coreml` writes into `darwin-arm64/geocalib`. Those take 16:9 and 4:3 frames on
  macOS 13 or later; for any other frame, Mac or system the `camera-tilt` line has an `error` and
  the centre is not levelled.

### Without Electron

`@itsloopyo/headshot/host` has `startNativeTracker` and `nativeCameras`; give the page a
`native` of four functions (`NativeHost` in the types).

Or run `headshot-tracker` yourself. It takes lines of JSON on stdin (`start`, `recenter`, `fov`,
`smoothing`, `pose-reads`, `centre`, `cameras`, `camera-tilt`, `stop`) and writes lines of JSON on
stdout (`ready`, `started`, `start-failed`, a `frame` for each camera frame the tracker reads or
answers a recenter on (any other frame, dropped as too late because fresher ones are coming or
skipped to keep the tracker's pace, gets none), `centre-set`, `centre-refused`, `cameras`, `ended`,
`error`, `camera-tilt-measuring`, `camera-tilt`). `crates/headshot-native/src/main.rs` defines
them. `camera-tilt-measuring` comes when the camera opens, or at a `recenter`, and its tilt starts being
measured, and `camera-tilt` once it is measured, a few seconds after: `rollDeg`, `pitchDeg` (positive when the
camera looks up), `fovDeg` (the diagonal field of view it measured) and each one's spread, `rollSdDeg`,
`pitchSdDeg`, `logFocalSd`. If it can't be measured the line has only `error`, and tracking goes on
with the centre as it was. A `ready` line with `"cameraTilt":true` says the tilt will be measured;
`{"type":"camera-tilt","measure":false}` turns it off (and stops a measurement already running)
until `{"type":"camera-tilt","measure":true}`, which turns it back on from the next `start` or `recenter`. A
tracker whose `ready` line has no `cameraTilt` is older than this command. The package doesn't send
it one, so `cameraTilt: false` has no effect there. `{"type":"pose-reads","reads":"all"}` sets how
many times a frame the pose net reads the head, from the next frame read: `"one"`, `"four"` (the
default), `"spread"` or `"all"`. Any other name gets an `error` line back, and so does any line
that isn't a command. It exits when stdin closes. `headshot-tracker cameras` lists cameras;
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

Turns are measured around gravity's vertical, so turning your head in front of a tilted device
still reads as yaw. `HeadTracker` needs no setup for this, because ARKit's world is already
levelled by gravity. The plugin takes the up direction from ARKit's view matrix each frame and
gives it to the hand-held centre. Headphone turns there are levelled by the up direction from when
the headphones were lined up with the face. An app that gives `headshot_arkit_step` poses in the
camera's own frame passes the device's up in that frame to `headshot_arkit_set_camera_up`, from its
gravity sensor.

ARKit's poses are smoothed like the Headshot tracker's, with Headlock and then the filter after it, but
here the pose's own speed tells whether the head is moving. An app that sets the smoothing starts
from the runtime's defaults: `headshot_default_smoothing(&s)` gives every setting,
`headshot_arkit_set_all_smoothing` sets them, and `headshot_arkit_filters_for(knob, vision,
&filters)` gives Accela's and One Euro's numbers at a knob, for an app that runs one of them alone
(`vision` for Apple Vision's poses on a device with no TrueDepth camera).


## Licence

The code is under the Headshot Runtime Licence (`LICENSE`): free for anything but clones, ports
and remakes of other people's games made without their permission. Parts of `smoothing.rs`,
`tracker.rs`, `preprocess.rs` and `quat.rs` in `crates/headshot` are ported from
[opentrack](https://github.com/opentrack/opentrack) and are also under its ISC licence; see
`THIRD-PARTY-NOTICES.md`. The face points the Vision tracker fits to
(`crates/headshot-ffi/src/pnp.rs`) are taken from
[ICT-FaceKit](https://github.com/ICT-VGL/ICT-FaceKit)'s mesh, under its MIT licence.
`THIRD-PARTY-NOTICES.md` also lists what went into training the models.

The models have stricter terms, the Headshot Model Licence in
`models/headshot/LICENSE`. In short, they are free, with a credit, in:

- any game, however big or profitable, that is not a copycat of someone else's
- free mods for games
- tools and plugins for game developers
- anything else non-commercial

Not allowed unless itsloopyo agrees in writing:

- clones, ports and remakes of other people's games, free or paid, made without their permission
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
