# Web pages and browser games

The web side of each step in SKILL.md, for a page or a game that runs in a browser, whatever it
draws with: three.js, Babylon.js, PlayCanvas, its own WebGL or WebGPU code. In release.json the
package is `web`: the npm package `@itsloopyo/headshot` as a `.tgz`. The tracker runs in the
page, on the player's webcam.

An Electron app does this guide and then `electron.md`. A Capacitor iPhone or iPad app does this
guide and then `ios.md`.

The package's README comes with it (`headshot/README.md` once it is in place, below) and
documents the options and members. Read its "In a web page" section before you wire anything.

## Tell the user first

- `index.js` loads a JSON file with an import attribute (`with { type: 'json' }`), which browsers
  from before that feature cannot load. Chrome has it from version 123.
- The page has to come over HTTPS or from localhost: on a page the browser does not treat as
  secure, the package cannot open a camera, and says so. Opened straight from disk, the tracker's
  workers cannot load. If the game is shown in an iframe on another site (a games portal), that
  iframe needs `allow="camera"`.
- The tracker's files are about 80 MB of workers, WebAssembly and models, the largest about
  30 MB, which the page serves from its own origin. The package's own test server sends `.js` and
  `.mjs` as `text/javascript`, `.json` as `application/json` and `.wasm` as `application/wasm`:
  the game's server and host should do the same, and take files that large. Check `.mjs` in
  particular: sent as a type that is not JavaScript, the workers fail with "its script did not load".
- The tracker starts module workers from its `assets` folder and compiles WebAssembly. A page
  with a Content-Security-Policy has to allow both: that needs checking.
- The package does not listen for OpenTrack, and has no XR support.

## Look

- The project is the folder with `package.json`, or for a page with no build, the folder its
  files are served from.
- The folder the app serves as it is: Vite's `public/`, another bundler's static folder, or
  the site's own folder when there is no build. Headshot's files go there, in `headshot/`.
- The bundler, if any, from `package.json`'s scripts and dependencies, its base path, and
  whether the code is TypeScript.
- Search the code for `startHeadTracker`, `prepareHeadTracker` and `headshot/index.js`. The
  folder they load from is the installed one, wherever it is: `index.js` beside `assets/`, with
  a `package.json` named `@itsloopyo/headshot`, is what shows a folder is Headshot's, and that
  file's `version` is the installed version. Wiring that is already there is kept.
- If `package.json` lists `@itsloopyo/headshot` as a dependency instead, the project takes the
  package through its package manager. Ask in step 3: move to
  the served folder as this guide does (recommended), or leave their set-up alone and stop.
- The view: what the page draws from (a three.js camera, another library's, the game's own view
  matrix) and the code that turns and moves it each frame. If the app draws no 3D view, ask the
  user what the head should move. If the head steers the player and not the view, SKILL.md's
  "When the head steers" takes the place of "The view" below, with the same axes.
- release.json's `platforms` for this package say nothing about browsers. They name the systems
  it has a native tracker for, which only an Electron app uses, and `ios` when it has the
  Capacitor plugin's library.

## Put the package in place

The download is a `.tgz` in npm's layout. Check its SHA-256, then unpack it in the temporary
folder with `tar -xzf <file> -C <folder>`: it holds `package/`, with `package.json` and `dist/`.
Windows has `tar` too; in Git Bash write both paths as `/c/...`, since its `tar` takes `C:` for
another machine's name.

`<static folder>/headshot/` becomes `package/dist`, without its `host/` and `ios/` folders,
with `package/package.json` copied in beside `index.js` so that the version is on record.
Replace that folder whole. The app's dev server must be stopped.

The tracker loads its workers, its WebAssembly and the models from `assets/` beside `index.js`,
so keep the folder as it is.

Ask the user in step 3 whether the folder is committed with the project: it is about 80 MB, and
every upgrade replaces it. Committing it is the simple way, and recommended unless their
repository keeps large files out. Left out of the repository, a clone and a CI build do not
have it, and putting it there before a build is theirs to set up: this skill does not write
that.

The licences are in the folder: `LICENSE` (the code's, the Headshot Runtime Licence), `THIRD-PARTY-NOTICES.md`,
`assets/models/headshot/LICENSE` (the models' licence), `assets/models/geocalib/LICENSE`
(GeoCalib's), `assets/ort/` (ONNX Runtime Web's) and `assets/licenses/rust`. They are served
with the page as they are; the credit still goes where SKILL.md says.

## Wire it up

**Loading it.** Import `headshot/index.js` at run time by its address, so that a bundler leaves
the folder alone. Do it when the player first turns tracking on, or on the loading screen that
prepares it, and catch a failure: a browser that cannot load it then leaves the game running,
with the reason as the status.

```js
const headshot = await import(/* @vite-ignore */ `${import.meta.env.BASE_URL}headshot/index.js`);
```

That is Vite's form with an absolute base. With a relative base (`./`), use
`new URL('headshot/index.js', document.baseURI).href` as the address. With webpack the comment
is `/* webpackIgnore: true */`, and the address is the app's base path followed by
`headshot/index.js`. With no bundler, the `document.baseURI` form does it: a relative
`import()` is read from the importing script's own address, not the page's. After a
build, check that the built page still asks for `headshot/index.js` by that address and that the
folder is in the build's output. An import that fails with a message about the type `text/html`
means the address is wrong: the server answered with a page of its own.

In TypeScript, give the module its type from the folder's own declarations:
`as typeof import('<path to the static folder>/headshot/index.js')`. If the type checker does
not find them there, say so and ask. Never write the package's types out by hand: a copy goes
stale at the next upgrade and nothing says so.

**The view.** Each drawn frame, call `tracker.poseAt()` once (it is `null` while no head is
tracked) and put the pose on the view after the app's own camera code has run. The pose is an
offset from where the game put the view, in the view's own space, set afresh each frame and
never added to the last frame's. The safest shape is the one the engine plugins use: a pivot
between whatever the game turns and the camera, which only the head moves.

- If the game's code or a controls class writes the camera's own position and rotation, have it
  write to a rig object in the camera's place, with the pivot under the rig and the camera under
  the pivot. Add the rig to the scene, so that its transform is updated with the scene's.
- If something must hold the camera itself (an orbit control that reads the camera back each
  frame), then each frame, after it has run: save the camera's position and rotation, apply the
  head, draw, and put the saved values back, so the head's offset is never read into the next
  frame.

On Windows, ask for a WebGL canvas's context with `desynchronized: true`. In Chrome there
with a 60 Hz screen a frame of the demo reached the screen 17 ms after it was begun with it, and 34
or 50 ms after without. three.js does not take the option: make the context with
`canvas.getContext('webgl2', { ...its other options, desynchronized: true })` and pass it to
`WebGLRenderer` as `context`, beside `canvas`. three.js then takes `alpha` from the context, and a
context's is true unless set, so set `alpha: false` unless the page shows through the canvas. Look
for tearing or flicker afterwards, and leave the option out if there is any. It was timed nowhere
else.

The pose is on OpenTrack's axes, relative to the centre, one to one with the head: `x`, `y`,
`z` in centimetres, positive to the player's left, up, and back from the screen; `yaw`, `pitch`,
`roll` in degrees, positive turning right, looking up, and tilting the top of the head to its
left. On the view's axes:

| The view's axes | Rotation | Position |
|---|---|---|
| Right-handed, Y up, looking down -Z: three.js, and what is built on it | X `pitch`, Y `-yaw`, Z `roll` | (`-x`, `y`, `z`) / 100, in metres |
| Left-handed, Y up, looking down +Z | X `-pitch`, Y `yaw`, Z `roll` | (`-x`, `y`, `-z`) / 100, in metres |

In both rows the rotation is Euler angles with the roll applied first, then the pitch, then the
yaw: three.js's `'YXZ'` order.

In three.js that is, with `DEG = Math.PI / 180` and a scene in metres:

```js
const pose = tracker.poseAt();
if (pose) {
  pivot.rotation.set(pose.pitch * DEG, -pose.yaw * DEG, pose.roll * DEG, 'YXZ');
  pivot.position.set(-pose.x / 100, pose.y / 100, pose.z / 100);
} else {
  // no head: ease the pivot back to no rotation and no offset
}
```

For any other library, find its handedness, its up axis and the way its camera looks in its own
documentation, take the row that matches, and tell the user which you took. SKILL.md's three
checks in step 7 show a wrong axis at once.

**The setting.** The setting starts the tracker and stops it:

```js
tracker = await headshot.startHeadTracker({
  onPose: () => {},
  onError: (e) => showStatus(e.message),
  cameraId: chosenCameraId || undefined,
  centre: chosenCameraId ? keptCentre(chosenCameraId) : undefined,
  onCentre: (centre) => { if (chosenCameraId) keepCentre(chosenCameraId, centre); },
});
// off:
tracker.stop();
```

`startHeadTracker` asks the browser for the camera, so call it only when the player turns
tracking on. It rejects if the camera cannot be opened or the tracker cannot load: show the
error's message as the status. `onError` is called once if the tracker fails later. To load the
nets ahead with no camera open, on a loading screen, `prepareHeadTracker()` then
`prepared.start({...})` does the same in two steps.

**Locking on.** Once the start has resolved, `await headshot.lockOn(tracker, { text: { stuckMore:
'Or press Home to lock on now.' } })`, naming the key that recenters. It covers the window with a
mark to look at until the player has kept still for a second and a half, or shows nothing if there
is a centre already. Move the view only once it has resolved `true`; `false` means the tracker
stopped first. It takes no input, so pause the game while it is up if the game has to wait. The words are in
the browser's language unless the game passes its own `language` or `text`, and `accent`, `ink`, `backdrop` and `font` set its look (or the
page's CSS, as `--headshot-accent` and the like).

**The centre.** The centre is where the player's head was when it locked on. `onCentre` gives it as a string, more than once (it comes again once the camera's tilt has
been measured). Keep the last one per camera id in the app's storage (`localStorage` in a page) and
pass it back as `centre` next time, only for a camera the player chose by its id: with Automatic
the page is not told which camera opened, so keep none. One from another version or field of view
makes the start reject with `CentreRefusedError` (exported by the package): drop the kept centre
and start again without it. A prepared tracker whose `start` rejects with it is finished: prepare a
new one.

**The camera.** `listCameras()` gives `{ id, label }` for each camera. It is empty until the
page has camera permission, so fill the Camera choice again after tracking has started once.
Pass the chosen `id` as `cameraId`, and leave it unset for Automatic, the browser's default
camera.

**Recenter.** Bind `tracker.recenter()` to a key in the app's own input code, and to a pad
button if the app reads a pad. It returns a promise that rejects if the tracker stops first:
call it only while tracking is on, and catch the rejection.

**The status.** The package has no status message of its own. Show the message of a rejected
start or of `onError`, and "No face" while the tracker runs and `tracker.tracking` is false.

**The credit.** Pages often have an about page or a footer: put the credit there if the game
has no credits.

## Upgrades

The lines that apply name the npm package, `@itsloopyo/headshot`, its options or members, or the
browser tracker. Replace `<static folder>/headshot/` whole, then make the changes. A kept centre
the new version cannot read is refused with `CentreRefusedError`, which the wiring above already
handles.

## Report

If the project has a type check or a build script, run it and fix what you broke. Tell the user
to start the app the way they usually do, turn head tracking on, and allow the camera when the
browser asks. What ships with the game: the `headshot` folder, served from the page's own
origin over HTTPS.
