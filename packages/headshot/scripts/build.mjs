// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Builds dist/: the page's API; dist/assets, everything the tracker loads at run time in the
// browser (its workers, the tracker's WebAssembly, ONNX Runtime's web build and the models);
// dist/ios, the tracker an iOS app built with Capacitor registers (src/ios, Apple's face tracking);
// and dist/host, a desktop app's end of the native tracker (src/host), with the native models
// and, for each system it has been built for (pixi run native, on that system), the tracker
// and ONNX Runtime's library, from build/native; and on macOS the Vision tracker (pixi run vision).
// And demo/vendor, the library the demos draw with.
//
//     node scripts/build.mjs <models dir> <batched models dir>
//
// src/assets/headshot_wasm.{js,d.ts} and headshot_wasm_bg.wasm are wasm-bindgen's output for
// the headshot-wasm crate, and headshot_posenet_{relaxed,simd}.wasm the headshot-posenet crate
// built with and without relaxed SIMD, written there first (pixi run wasm). The batched models
// dir holds tools/batch_models.py's and tools/pose_weights.py's output (pixi run web-models).

import { execFileSync } from 'node:child_process';
import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const [models, batched] = process.argv.slice(2);
if (!models || !batched) throw new Error('usage: node scripts/build.mjs <models dir> <batched models dir>');

const copy = (from, to) => {
  if (!existsSync(from)) throw new Error(`${from} is missing`);
  mkdirSync(dirname(to), { recursive: true });
  copyFileSync(from, to);
};

// dist is emptied, not removed: a server that bind-mounts dist (post-assets does) keeps the folder it
// mounted, and sees nothing at all once that folder is deleted and made again.
const dist = join(root, 'dist');
mkdirSync(dist, { recursive: true });
for (const f of readdirSync(dist)) rmSync(join(dist, f), { recursive: true, force: true });
const tsc = join(root, 'node_modules', 'typescript', 'bin', 'tsc');
for (const project of ['tsconfig.json', 'tsconfig.workers.json']) execFileSync(process.execPath, [tsc, '-p', join(root, project)], { stdio: 'inherit' });

const assets = join(root, 'dist', 'assets');
for (const f of ['headshot_wasm.js', 'headshot_wasm_bg.wasm', 'headshot_posenet_relaxed.wasm', 'headshot_posenet_simd.wasm']) copy(join(root, 'src', 'assets', f), join(assets, f));
const ort = join(root, 'node_modules', 'onnxruntime-web', 'dist');
for (const f of ['ort.webgpu.min.mjs', 'ort-wasm-simd-threaded.asyncify.wasm']) copy(join(ort, f), join(assets, 'ort', f));
// ONNX Runtime's loader makes a shared memory that may grow to 4 GB, one in the tracker worker
// and one in the lane worker. It is capped here at 512 MB, as Safari on an iPhone and an iPad ran
// out of memory starting the tracker; the tracker worker, the larger, used 82 MB in all in
// Chromium. The memory's maximum and the heap's limit (4294901760, 64 KB short of 4 GB, three
// times in the loader's growth code) change together, or growth past 488 MB would fail early.
const loader = readFileSync(join(ort, 'ort-wasm-simd-threaded.asyncify.mjs'), 'utf8');
const FOUR_GB = { 'new WebAssembly.Memory({initial:256,maximum:65536,shared:!0})': 1, 4294901760: 3 };
const CAPPED = { 'new WebAssembly.Memory({initial:256,maximum:65536,shared:!0})': 'new WebAssembly.Memory({initial:256,maximum:8192,shared:!0})', 4294901760: '536805376' };
let capped = loader;
for (const [from, times] of Object.entries(FOUR_GB)) {
  if (capped.split(from).length !== times + 1) throw new Error(`ONNX Runtime's loader no longer has ${from} ${times} times: look again at the cap on its memory`);
  capped = capped.replaceAll(from, CAPPED[from]);
}
writeFileSync(join(assets, 'ort', 'ort-wasm-simd-threaded.asyncify.mjs'), capped);
// The npm package carries no licence file; these are ONNX Runtime's at the v1.31.1 tag.
for (const f of ['LICENSE', 'ThirdPartyNotices.txt']) copy(join(root, 'licenses', 'onnxruntime-web', f), join(assets, 'ort', f));
// The licence files of the crates compiled into the WebAssembly, which tools/crate-licenses.sh gathers.
if (!existsSync(join(root, 'build', 'licenses', 'rust'))) throw new Error('build/licenses/rust is missing: run tools/crate-licenses.sh (pixi run wasm does)');
cpSync(join(root, 'build', 'licenses', 'rust'), join(assets, 'licenses', 'rust'), { recursive: true });
for (const f of ['LICENSE', 'THIRD-PARTY-NOTICES.md']) copy(join(root, '..', '..', f), join(root, 'dist', f));
copy(join(root, 'README.md'), join(root, 'dist', 'README.md'));
// Each folder of models goes with its own licence: the Headshot Model Licence in headshot, CC BY 4.0 in geocalib.
for (const f of ['head-localizer.onnx', 'head-landmarks.onnx', 'LICENSE']) copy(join(models, 'headshot', f), join(assets, 'models', 'headshot', f));
for (const f of ['pose-c5-batch.onnx', 'pose-c5-u7.bin']) copy(join(batched, f), join(assets, 'models', 'headshot', f));
for (const f of ['geocalib-pinhole-int8w.onnx', 'LICENSE']) copy(join(models, 'geocalib', f), join(assets, 'models', 'geocalib', f));
copy(join(root, 'src', 'ios', 'HeadshotARKitPlugin.swift'), join(root, 'dist', 'ios', 'HeadshotARKitPlugin.swift'));
// The plugin's centre and poses are the headshot-ffi crate's, so the plugin needs its library: HeadshotFFI.xcframework
// (made on a Mac: pixi run -e native native, or ios-xcframework), carried beside it with its crates' licences, so an
// app takes dist/ios whole (the Swift file in its sources, the xcframework linked) and builds nothing of its own.
const ffi = join(root, '..', '..', 'swift', 'HeadshotARKit');
const iosOut = join(root, 'dist', 'ios');
rmSync(join(iosOut, 'HeadshotFFI.xcframework'), { recursive: true, force: true });
rmSync(join(iosOut, 'licenses'), { recursive: true, force: true });
if (existsSync(join(ffi, 'HeadshotFFI.xcframework'))) {
  cpSync(join(ffi, 'HeadshotFFI.xcframework'), join(iosOut, 'HeadshotFFI.xcframework'), { recursive: true });
  if (existsSync(join(ffi, 'build', 'licenses', 'rust'))) cpSync(join(ffi, 'build', 'licenses', 'rust'), join(iosOut, 'licenses', 'rust'), { recursive: true });
} else console.log('no HeadshotFFI.xcframework for dist/ios: the Capacitor plugin cannot be linked without it (pixi run -e native native on a Mac makes it)');
// The demos draw with three.js, which goes beside them and not in dist, as the package has no use for it.
const three = join(root, 'node_modules', 'three'), vendor = join(root, 'demo', 'vendor', 'three');
for (const f of ['three.module.js', 'three.core.js']) copy(join(three, 'build', f), join(vendor, f));
copy(join(three, 'LICENSE'), join(vendor, 'LICENSE'));
for (const f of ['loaders/GLTFLoader.js', 'loaders/HDRLoader.js', 'utils/BufferGeometryUtils.js', 'utils/SkeletonUtils.js', 'geometries/RoundedBoxGeometry.js']) copy(join(three, 'examples', 'jsm', f), join(vendor, 'addons', f));
const host = join(root, 'dist', 'host');
for (const f of ['index.js', 'index.d.ts', 'electron-main.js', 'electron-main.d.ts', 'electron-preload.cjs', 'electron-preload.d.cts']) copy(join(root, 'src', 'host', f), join(host, f));
for (const f of ['pose-c5-int8conv.onnx', 'head-localizer.onnx', 'head-landmarks.onnx', 'LICENSE']) copy(join(models, 'headshot', f), join(host, 'models', 'headshot', f));
for (const f of ['geocalib-pinhole-int8w.onnx', 'LICENSE']) copy(join(models, 'geocalib', f), join(host, 'models', 'geocalib', f));
const native = join(root, 'build', 'native');
const systems = existsSync(native) ? readdirSync(native, { withFileTypes: true }).filter((d) => d.isDirectory() && readdirSync(join(native, d.name)).some((f) => f.startsWith('headshot-tracker') || f === 'headshot-vision')).map((d) => d.name) : [];
for (const system of systems) cpSync(join(native, system), join(host, system), { recursive: true });
console.log(`built ${join(root, 'dist')}, with ${systems.length ? `the native tracker for ${systems.join(', ')}` : 'no native tracker (pixi run native builds this machine\'s)'}`);
