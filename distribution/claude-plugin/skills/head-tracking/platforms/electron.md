# Electron apps

Do `web.md` first: the page tracks through the same package, and everything there holds. This
guide adds the native tracker, `headshot-tracker`, a program the app runs beside itself. It
opens the camera and runs the nets on native ONNX Runtime, and the page gets the same API and
the same poses. The program, ONNX Runtime and the models are files in the app.

The package's README has an "In an Electron app" section: read it before you wire anything.

## Tell the user first

- The native tracker is in the package for the systems release.json's `web` entry lists under
  `platforms`. Of the systems the app ships for, name the ones it lists and the ones it does
  not: on those, and wherever the program does not start, the page tracks in the browser and
  logs why.
- On Windows the program needs the Visual C++ runtime (`VCRUNTIME140.dll`), which is not in the
  package. On a machine without it the program does not start.
- The main process's folder is about 53 MB with the Windows tracker and the models; each other
  system's tracker in it adds its own.

## Look

Beside what `web.md` asks:

- Electron's version. The main process's side is ES modules, which Electron's main process
  loads from version 28 on. On an older one, tell the user and stop.
- How the page is loaded: from a scheme the app serves, from localhost, or with `file://`.
- The main process's script, as it runs: whether it is an ES module or CommonJS (its extension,
  and `"type"` in the app's `package.json`), and whether it is bundled or compiled
  (electron-vite, webpack, esbuild, `tsc`), in which case the file that runs is in the build's
  output folder.
- The preload script, whether it is sandboxed, and whether the window has `contextIsolation`
  off.
- The packager: electron-builder's config (in `package.json` under `build`, or its own file), or
  another.
- Whether the app shows pages it did not write.
- Search the main process for `serveHeadTracker` and `electron-main.js`: the folder they load
  from is the installed one, wherever it is. `electron-main.js` beside a `models` folder is what
  shows it is Headshot's, and `version` in its `package.json` is the installed version. If that
  differs from the page's folder's, say so: both are brought to this release together.

## Put the package in place

From the same unpacked tarball as the page's folder:

- `package/dist/host` becomes a folder named `headshot-host` beside the main process's script
  as it runs, replaced whole at every upgrade together with the page's folder. An install found
  under another name keeps its name. It holds `index.js` and `electron-main.js`, `models/`, and
  a folder for each system the package has a tracker for (`win32-x64`, `darwin-arm64`) with the
  program, ONNX Runtime and their licences.
- Copy `package/package.json` into that folder as well, beside `index.js`. It puts the version
  on record, and its `"type": "module"` is what makes Node read the folder's `.js` files as the
  ES modules they are, whatever the app's own `package.json` says.
- If the main script is bundled or compiled, keep the folder beside the main script's source,
  and have the build copy it beside the built script, by the build's own way of copying files.
  Ask the user in step 3 how they want that done, and recommend the way their build already
  copies other files.
- Every running copy of the app must be closed.

## Wire it up

**Main process.** Once, where the app sets up its other IPC and before its first window loads
a page. In a main script that is an ES module:

```js
import { serveHeadTracker } from './headshot-host/electron-main.js';
serveHeadTracker({ ipcMain });
```

In a CommonJS one, `await` works only inside an async function:

```js
app.whenReady().then(async () => {
  const { serveHeadTracker } = await import('./headshot-host/electron-main.js');
  serveHeadTracker({ ipcMain });
  // ...then the app's own start: its windows are made after this line
});
```

Fit that to the app's own start-up code; do not add a second `whenReady`. The module finds the
tracker program and the models from its own file's place, so it has to load from the folder as
it sits on disk: a bundler or a compiler must leave this import as it is. After a build, check
that the built main script still imports `./headshot-host/electron-main.js`, and that the folder
is beside it.

**Preload.** Add the README's preload lines ("In an Electron app", "Wire it up") to the app's
preload script as they are: they expose `window.headTracker` with `open`, `send`, `close` and
`cameras` on the `headshot:` IPC channels. A sandboxed preload cannot `require` a file, so write
the lines out in either case. They use `contextBridge`: if the window has context isolation off,
or the app has no preload, tell the user and ask how they want the page to reach the tracker.

**Page.** Pass `native: window.headTracker` to `startHeadTracker` or `prepareHeadTracker`. Native
camera ids differ from the browser's, so list the cameras for the tracker you got:
`listCameras(window.headTracker)` when the tracker's `backend` is `'native'`, and
`listCameras()` otherwise. Keep a chosen camera id together with the backend it came from. With
no camera chosen, the native tracker opens the first real camera that gives a picture on
Windows, and the system's default elsewhere.

**Pages the app did not write.** A page that can reach the tracker can turn the camera on
without Electron's permission checks. If the app shows such pages, pass `allow` to
`serveHeadTracker` to decide which page may use it.

**Packaging.** The module starts the tracker program with Node's `spawn`, from a file on disk,
and looks for it and the models in `app.asar.unpacked`. With electron-builder, where `<folder>`
is the `headshot-host` folder's path in the app: make sure `files` takes in its `index.js`,
`electron-main.js`, `package.json` and `models`, and its `${platform}-${arch}` folder (only the
system being built); and add `<folder>/models/**` and `<folder>/*-*/**` to `asarUnpack`. With
another packager, do the same by its own settings and tell the user to check it.

**macOS.** The camera is asked for in the app's name, so its `Info.plist` needs
`NSCameraUsageDescription` (electron-builder: `mac.extendInfo`), a sentence saying the camera is
used for head tracking.

## Upgrades

Do `web.md`'s upgrade, and replace the main process's folder from the same tarball. The lines
that apply also name the Electron preload, the `headshot:` IPC channels, `serveHeadTracker` or
the native tracker. Compare the app's preload lines with the new README's and update them if
they differ: the app's copy never updates by itself.

## Report

Tell the user to run the app the way they usually do, and then the packaged app as well: the
native tracker is found differently there. In each, turn head tracking on and allow the camera
when the system asks. The tracker's `backend` says which one the page got (`'native'` for the
program), and the page's console says why when the native one did not start. What ships with
the app: the page's `headshot` folder and the main process's `headshot-host` folder, the
unpacked parts included.
