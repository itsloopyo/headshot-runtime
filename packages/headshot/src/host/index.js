// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The native tracker (crates/headshot-native) for a desktop app to start beside itself, in
// Node: where its files are in this package, and the program started and spoken to.
//
// The files sit beside this one: `models`, and a folder for each system the package was built
// with a tracker for (`darwin-arm64`, as Node names it), holding the program and ONNX
// Runtime's library. Nothing else is needed on the player's machine.
//
// On macOS the folder may hold the Vision tracker as well (`headshot-vision`, vision/ in the
// repository: Apple's own face reading, which follows the head's turn well and its place only
// roughly). `tracker: 'vision'` starts it in place of the Headshot tracker where it is there,
// and the Headshot tracker where it is not. It speaks the same lines.

import { execFile, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const LIBRARY = { darwin: 'libonnxruntime.dylib', win32: 'onnxruntime.dll' }[process.platform] ?? 'libonnxruntime.so';
/** How long the program is given to end by itself, once told to, before it is killed. */
const END_MS = 2000;

/**
 * The native tracker's files for this machine, or null where the package holds none for it.
 * `dir` is this folder where the app has moved it; `tracker` 'vision' asks for the Vision
 * tracker where there is one (`files.tracker` says which was found).
 */
export function nativeTrackerFiles(dir = here, tracker = 'onnx') {
  // (In Electron a program cannot be run from inside the app's archive: it is run from where
  // the app unpacks it, beside the archive.)
  const unpacked = dir.replace(/([\\/])app\.asar(?=[\\/]|$)/, '$1app.asar.unpacked');
  for (const root of unpacked === dir ? [dir] : [unpacked, dir]) {
    const folder = join(root, `${process.platform}-${process.arch}`);
    const vision = join(folder, 'headshot-vision');
    if (tracker === 'vision' && process.platform === 'darwin' && existsSync(vision)) return { program: vision, tracker: 'vision' };
  }
  for (const root of unpacked === dir ? [dir] : [unpacked, dir]) {
    const folder = join(root, `${process.platform}-${process.arch}`);
    const files = {
      tracker: 'onnx',
      program: join(folder, process.platform === 'win32' ? 'headshot-tracker.exe' : 'headshot-tracker'),
      onnxruntime: join(folder, LIBRARY),
      models: join(root, 'models'),
    };
    if (existsSync(files.program) && existsSync(files.onnxruntime) && existsSync(files.models)) return files;
  }
  return null;
}

/**
 * Starts the native tracker; null where the package holds none for this machine. `onLine` is
 * called with each line it writes (JSON, for the page: see the package's `NativeHost`), and
 * `onExit` once when it has ended: with why, if it ended by itself, or null after `stop()`.
 * What it has to say to a person goes to this process's standard error.
 */
export function startNativeTracker({ dir, tracker, onLine, onExit }) {
  const files = nativeTrackerFiles(dir, tracker);
  if (!files) return null;
  const args = files.tracker === 'vision' ? [] : ['--onnxruntime', files.onnxruntime, '--models', files.models];
  const child = spawn(files.program, args, { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
  let stopping = false;
  let over = false;
  /** If this process ends first, the tracker is not left with the camera. */
  const withUs = () => child.kill();
  process.once('exit', withUs);
  const ended = (why) => {
    if (over) return;
    over = true;
    process.off('exit', withUs);
    onExit(stopping ? null : why);
  };
  let rest = '';
  child.stdout.setEncoding('utf8');
  child.stdout.on('data', (text) => {
    rest += text;
    for (let at; (at = rest.indexOf('\n')) >= 0; rest = rest.slice(at + 1)) if (!over) onLine(rest.slice(0, at));
  });
  child.stderr.setEncoding('utf8');
  child.stderr.on('data', (text) => process.stderr.write(text));
  // (Written to after it has ended: nothing to tell it.)
  child.stdin.on('error', () => {});
  child.on('error', (e) => ended(`the native tracker could not be started: ${e.message}`));
  // ("close", not "exit": it comes once everything the program wrote has been read, so its last line, which may say why it ended, is passed on first.)
  child.on('close', (code, signal) => ended(signal ? `the native tracker was ended by ${signal}` : `the native tracker ended${code ? ` with code ${code}` : ''}`));
  return {
    /** A line for the tracker. */
    send(line) {
      if (!over && !stopping && child.stdin.writable) child.stdin.write(`${line}\n`);
    },
    /** Ends it: its input is closed, at which it lets the camera go and stops, and it is killed if it has not. */
    stop() {
      if (stopping || over) return;
      stopping = true;
      child.stdin.end();
      const kill = setTimeout(() => child.kill('SIGKILL'), END_MS);
      child.once('exit', () => clearTimeout(kill));
    },
  };
}

/** The cameras the native tracker can open, the system's default first; null where the package holds no tracker for this machine. */
export function nativeCameras(dir, tracker) {
  const files = nativeTrackerFiles(dir, tracker);
  if (!files) return Promise.resolve(null);
  return new Promise((resolve, reject) => {
    execFile(files.program, ['cameras'], { timeout: 10_000, windowsHide: true }, (error, stdout, stderr) => {
      if (error) return reject(new Error(`headshot: the native tracker could not list the cameras: ${stderr.trim() || error.message}`));
      try {
        const cameras = JSON.parse(stdout);
        if (!Array.isArray(cameras)) throw new Error('not a list');
        resolve(cameras.map((c) => ({ id: String(c.id), label: String(c.label) })));
      } catch (e) {
        reject(new Error(`headshot: the native tracker's list of cameras could not be read: ${e.message}`));
      }
    });
  });
}
