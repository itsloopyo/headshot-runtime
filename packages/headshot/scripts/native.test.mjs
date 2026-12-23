// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The page's end of the native tracker (src/native.ts), run in Node against the built package
// with a host that plays the program's part.
//
//     node --test scripts/native.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CentreRefusedError } from '../dist/checks.js';
import { NativeTakenOver, prepareNative } from '../dist/native.js';
import { arkitHost } from '../dist/arkit.js';
import { DEFAULT_SMOOTHING, prepareHeadTracker } from '../dist/index.js';

/** A host whose program says what the test has it say. */
function fakeHost({ has = true } = {}) {
  const host = {
    sent: [],
    opens: 0,
    closes: 0,
    listener: null,
    open: async (listener) => {
      host.opens++;
      host.listener = listener;
      return has;
    },
    send: (line) => host.sent.push(JSON.parse(line)),
    close: () => host.closes++,
    cameras: async () => (has ? [{ id: 'a', label: 'A camera' }] : null),
    says: (m) => host.listener(JSON.stringify(m)),
  };
  return host;
}

const tick = () => new Promise((resolve) => setImmediate(resolve));
const pose = (captureMs, recentered = false) => ({ x: 1, y: 2, z: 3, yaw: 4, pitch: 5, roll: 6, qw: 1, qx: 0, qy: 0, qz: 0, captureMs, recentered });
const frame = (over = {}) => ({ type: 'frame', read: true, pose: null, centre: null, kept: null, lockOn: 0, tracking: false, status: null, sentMs: 0, ...over });

async function prepared(host, options = {}) {
  const preparing = prepareNative(host, options);
  await tick();
  host.says({ type: 'ready', version: '0.1.0' });
  return preparing;
}

async function started(host, options = {}) {
  const p = await prepared(host);
  const starting = p.start({ onPose: () => {}, ...options });
  await tick();
  host.says({ type: 'started', camera: { id: 'a', label: 'A camera' }, width: 1280, height: 720, fps: 30 });
  return starting;
}

test('prepares once the program is ready, and sends the options it was given', async () => {
  const host = fakeHost();
  const p = await prepared(host, { fovDeg: 70, smoothing: { filter: 'headlock', amount: 0.75, headlockMoves: 0, afterHeadlock: 0.5 } });
  assert.equal(p.backend, 'native');
  assert.equal(p.startable, true);
  assert.deepEqual(host.sent, [{ type: 'fov', fovDeg: 70 }, { type: 'smoothing', filter: 'headlock', amount: 0.75, headlockMoves: 0, afterHeadlock: 0.5 }]);
});

test('rejects where the host has no native tracker', async () => {
  await assert.rejects(prepareNative(fakeHost({ has: false }), {}), /no native tracker for this machine/);
});

test('rejects, and ends the program, when it fails before it is ready', async () => {
  const host = fakeHost();
  const preparing = prepareNative(host, {});
  await tick();
  host.says({ type: 'error', message: 'loading ONNX Runtime from nowhere' });
  await assert.rejects(preparing, /loading ONNX Runtime from nowhere/);
  assert.equal(host.closes, 1);
});

test('starts on the camera asked for, and puts a pose\'s capture on the page\'s clock', async () => {
  const host = fakeHost();
  const poses = [];
  const tracker = await started(host, { cameraId: 'a', onPose: (p) => poses.push(p) });
  assert.deepEqual(host.sent, [{ type: 'start', cameraId: 'a' }]);
  assert.equal(tracker.frames, 'native');
  // Written at 1000 on the program's clock, captured 40 before: so 40 before it came here.
  const before = performance.now();
  host.says(frame({ pose: pose(960, true), tracking: true, sentMs: 1000, status: { tracking: true } }));
  const after = performance.now();
  assert.equal(poses.length, 1);
  assert.ok(poses[0].captureMs >= before - 40 && poses[0].captureMs <= after - 40, `${poses[0].captureMs}`);
  assert.equal(tracker.tracking, true);
  assert.deepEqual(tracker.status, { tracking: true });
  const drawn = tracker.poseAt(performance.now());
  assert.equal(drawn.yaw, 4);
  assert.equal(drawn.recentered, true);
  // A frame the tracker let go is not a pose.
  host.says(frame({ read: false, sentMs: 1001 }));
  assert.equal(poses.length, 1);
});

test('a camera that does not open leaves the tracker to be started again', async () => {
  const host = fakeHost();
  const p = await prepared(host);
  const starting = p.start({ onPose: () => {} });
  await tick();
  host.says({ type: 'start-failed', message: 'this Mac has no camera' });
  await assert.rejects(starting, /headshot: this Mac has no camera/);
  assert.equal(p.startable, true);
  assert.equal(host.closes, 0);
});

const opened = { type: 'started', camera: { id: 'a', label: 'A camera' }, width: 640, height: 480, fps: 30 };

test('a kept centre the tracker cannot read rejects the start with a CentreRefusedError', async () => {
  const host = fakeHost();
  const p = await prepared(host);
  const starting = p.start({ onPose: () => {}, centre: 'old' });
  await tick();
  host.says(opened);
  await tick();
  assert.deepEqual(host.sent, [{ type: 'start', cameraId: null }, { type: 'centre', centre: 'old' }]);
  host.says({ type: 'centre-refused', message: 'a kept centre of version 0' });
  await assert.rejects(starting, CentreRefusedError);
  assert.equal(p.startable, false);
  assert.equal(host.closes, 1);
});

test('a kept centre is given once the camera is open, and the start waits for it to be taken up', async () => {
  const host = fakeHost();
  const p = await prepared(host);
  let done = false;
  const starting = p.start({ onPose: () => {}, centre: 'kept' }).then((t) => ((done = true), t));
  await tick();
  host.says(opened);
  await tick();
  assert.deepEqual(host.sent.at(-1), { type: 'centre', centre: 'kept' });
  assert.equal(done, false);
  host.says({ type: 'centre-set' });
  await starting;
});

test('a camera that stops while the kept centre is taken up rejects the start and ends the program', async () => {
  const host = fakeHost();
  const p = await prepared(host);
  const starting = p.start({ onPose: () => {}, centre: 'kept' });
  await tick();
  host.says(opened);
  await tick();
  host.says({ type: 'ended', message: 'the camera was unplugged' });
  await assert.rejects(starting, /headshot: the camera was unplugged/);
  assert.equal(p.startable, false);
  assert.equal(host.closes, 1);
});

test('a start whose camera did not open leaves no centre with the program for the next', async () => {
  const host = fakeHost();
  const p = await prepared(host);
  const first = p.start({ onPose: () => {}, centre: 'kept on another camera', cameraId: 'gone' });
  await tick();
  host.says({ type: 'start-failed', message: 'camera gone is not among the cameras there are now' });
  await assert.rejects(first);
  const second = p.start({ onPose: () => {} });
  await tick();
  host.says(opened);
  await second;
  assert.deepEqual(host.sent, [{ type: 'start', cameraId: 'gone' }, { type: 'start', cameraId: null }]);
});

test('disposed of while its camera opens, the start ends at once', async () => {
  const host = fakeHost();
  const p = await prepared(host);
  const starting = p.start({ onPose: () => {} });
  await tick();
  p.dispose();
  await assert.rejects(starting, /disposed while its camera opened/);
  assert.equal(host.closes, 1);
});

test('one taken over while it is still being prepared rejects at once, as taken over', async () => {
  const host = fakeHost();
  const first = prepareNative(host, {});
  const second = prepared(host);
  await assert.rejects(first, NativeTakenOver);
  assert.equal((await second).startable, true);
  // And one taken over while it waits for its nets.
  const third = prepareNative(host, {});
  await tick();
  const fourth = prepared(host);
  await assert.rejects(third, NativeTakenOver);
  await fourth;
  assert.equal(host.closes, 0, 'the host ends the one before when another is opened; no tracker here ended the one after it');
});

test('one taken over on a host whose open then says it has no tracker rejects as taken over all the same', async () => {
  // (As the ARKit host's open does: overtaken by another open, it resolves false.)
  const host = fakeHost();
  const open = host.open;
  host.open = async (listener) => {
    const mine = host.opens + 1;
    const has = await open(listener);
    await tick();
    return has && mine === host.opens;
  };
  const first = prepareNative(host, {});
  const second = prepareNative(host, {});
  await assert.rejects(first, NativeTakenOver);
  await tick();
  await tick();
  host.says({ type: 'ready', version: '0.1.0' });
  assert.equal((await second).startable, true);
});

test('a host that passes on "ready" before its open settles is not waited on again', async () => {
  const host = fakeHost();
  const open = host.open;
  host.open = async (listener) => {
    const has = await open(listener);
    host.says({ type: 'ready', version: '0.1.0' });
    return has;
  };
  assert.equal((await prepareNative(host, {})).startable, true);
});

test('poses held up and then given all at once keep the times between them', async () => {
  const host = fakeHost();
  const poses = [];
  const tracker = await started(host, { onPose: (p) => poses.push(p) });
  // One comes promptly: written at this moment on the program's clock, which began 5 s before the page's.
  const base = performance.now() + 5000;
  host.says(frame({ pose: pose(base - 30, true), sentMs: base }));
  // The page is then busy for a second and a half, and three written 33 ms apart come together.
  const busyUntil = performance.now() + 1500;
  while (performance.now() < busyUntil);
  for (const k of [0, 1, 2]) host.says(frame({ pose: pose(base + 1400 + 33 * k - 30), sentMs: base + 1400 + 33 * k }));
  const gaps = [poses[2].captureMs - poses[1].captureMs, poses[3].captureMs - poses[2].captureMs];
  for (const gap of gaps) assert.ok(Math.abs(gap - 33) < 0.001, `poses ${gap} ms apart, not 33`);
  assert.ok(Math.abs(poses[1].captureMs - poses[0].captureMs - 1400) < 0.001);
  tracker.stop();
});

test('the first pose from a new centre, let go as too old, leaves its mark on the next pose passed on', async () => {
  const host = fakeHost();
  const poses = [];
  const tracker = await started(host, { onPose: (p) => poses.push(p) });
  const base = performance.now() + 5000;
  // (A fresh one first: a late pose is let go only while fresh ones are coming, and with none fresh is used.)
  host.says(frame({ pose: pose(base - 63), sentMs: base - 33 }));
  host.says(frame({ pose: pose(base - 400, true), centre: 'taken', sentMs: base }));
  assert.equal(poses.length, 1, 'a pose 400 ms old just after a fresh one is not passed on');
  host.says(frame({ pose: pose(base + 3), sentMs: base + 33 }));
  host.says(frame({ pose: pose(base + 36), sentMs: base + 66 }));
  assert.deepEqual(poses.map((p) => p.recentered), [false, true, false]);
  tracker.stop();
});

test("a field of view set after a new centre's first pose was let go leaves no mark for the poses on the new scale", async () => {
  const host = fakeHost();
  const poses = [];
  const tracker = await started(host, { onPose: (p) => poses.push(p) });
  const base = performance.now() + 5000;
  host.says(frame({ pose: pose(base - 63), sentMs: base - 33 }));
  host.says(frame({ pose: pose(base - 400, true), centre: 'taken', sentMs: base }));
  tracker.setFov(70);
  host.says(frame({ pose: pose(base + 3), sentMs: base + 33 }));
  assert.deepEqual(poses.map((p) => p.recentered), [false, false]);
  tracker.stop();
});

test('a tracker with a field of view of its own keeps its centre through setFov', async () => {
  const host = { ...fakeHost(), fixedFov: true };
  const tracker = await started(host);
  host.says(frame({ lockOn: 1, centre: 'taken', kept: 'c' }));
  const sent = host.sent.length;
  tracker.setFov(70);
  host.says(frame({ lockOn: 1 }));
  assert.equal(tracker.lockOn, 1);
  assert.equal(host.sent.length, sent);
  tracker.stop();
});

test('a video cannot be followed natively', async () => {
  const p = await prepared(fakeHost());
  await assert.rejects(p.start({ onPose: () => {}, video: {} }), /cannot follow a video/);
});

test('recenter is answered by the frame that takes or misses the centre, and a centre taken is handed out to keep', async () => {
  const host = fakeHost();
  const kept = [];
  const tracker = await started(host, { onCentre: (c) => kept.push(c) });
  const taken = tracker.recenter();
  assert.deepEqual(host.sent.at(-1), { type: 'recenter' });
  host.says(frame({ pose: pose(0, true), centre: 'taken', kept: 'a centre', sentMs: 1 }));
  assert.equal(await taken, true);
  assert.deepEqual(kept, ['a centre']);
  const missed = tracker.recenter();
  host.says(frame({ read: false, centre: 'missed', sentMs: 2 }));
  assert.equal(await missed, false);
});

test('stopped from onCentre, the frame that took the centre gives no pose, and poseAt gives none after', async () => {
  const host = fakeHost();
  const poses = [];
  let tracker;
  tracker = await started(host, { onPose: (p) => poses.push(p), onCentre: () => tracker.stop() });
  host.says(frame({ pose: pose(0, true), centre: 'taken', kept: 'a centre', sentMs: 1 }));
  assert.deepEqual(poses, []);
  assert.equal(tracker.poseAt(), null);
  assert.equal(host.closes, 1);
});

test('the camera stopping, or the program ending, goes to onError once and ends the tracker', async () => {
  for (const last of [{ type: 'ended', message: 'the camera was unplugged' }, { type: 'exited', message: 'the native tracker ended with code 1' }, { type: 'error', message: 'running the pose net: no' }]) {
    const host = fakeHost();
    const errors = [];
    const tracker = await started(host, { onError: (e) => errors.push(e.message) });
    const centring = tracker.recenter();
    host.says(last);
    host.says(last);
    assert.deepEqual(errors, [`headshot: ${last.message}`]);
    assert.equal(host.closes, 1);
    assert.equal(tracker.poseAt(), null);
    await assert.rejects(centring, /stopped before the recenter was answered/);
    await assert.rejects(tracker.recenter(), /stopped tracker/);
  }
});

test('stop ends the program once, and nothing it says after is passed on', async () => {
  const host = fakeHost();
  const poses = [];
  const tracker = await started(host, { onPose: (p) => poses.push(p), onError: () => assert.fail('no error') });
  tracker.stop();
  tracker.stop();
  host.says(frame({ pose: pose(0), sentMs: 1 }));
  host.says({ type: 'exited', message: 'ended' });
  assert.equal(host.closes, 1);
  assert.deepEqual(poses, []);
  tracker.setFov(60);
  assert.deepEqual(host.sent.at(-1), { type: 'start', cameraId: null });
});

test('a tracker taken over by another on the same host does not end the other when it is stopped', async () => {
  const host = fakeHost();
  const errors = [];
  const first = await started(host, { onError: (e) => errors.push(e.message) });
  const second = await prepared(host);
  assert.equal(host.opens, 2);
  assert.match(errors[0], /ended by another being started/);
  first.stop();
  assert.equal(host.closes, 0, 'the program is the second tracker\'s now');
  second.dispose();
  assert.equal(host.closes, 1);
});

test('setFov and setSmoothing are checked before they are sent', async () => {
  const host = fakeHost();
  const tracker = await started(host);
  assert.throws(() => tracker.setFov(200), RangeError);
  assert.throws(() => tracker.setSmoothing({ filter: 'wobble', amount: 0.5, headlockMoves: 0, afterHeadlock: 0 }), RangeError);
  tracker.setFov(61);
  assert.throws(() => tracker.setSmoothing({ filter: 'headlock', amount: 0.5, headlockMoves: 0, afterHeadlock: 0.5, afterHeadlockFilter: 'wobble' }), RangeError);
  tracker.setSmoothing({ filter: 'one-euro', amount: 0.5, headlockMoves: 0, afterHeadlock: 0 });
  assert.deepEqual(host.sent.slice(-2), [{ type: 'fov', fovDeg: 61 }, { type: 'smoothing', filter: 'one-euro', amount: 0.5, headlockMoves: 0, afterHeadlock: 0 }]);
  tracker.setSmoothing({ filter: 'headlock', amount: 0.75, headlockMoves: 0, afterHeadlock: 0.75, afterHeadlockFilter: 'accela' });
  assert.deepEqual(host.sent.at(-1), { type: 'smoothing', filter: 'headlock', amount: 0.75, headlockMoves: 0, afterHeadlock: 0.75, afterHeadlockFilter: 'accela' });
  // (The names from when Headlock was called Hold, alone and over the defaults.)
  for (const over of [{}, DEFAULT_SMOOTHING]) {
    tracker.setSmoothing({ ...over, filter: 'hold', amount: 0.75, holdMoves: 0.1, afterHold: 0.6, afterHoldFilter: 'one-euro' });
    assert.deepEqual(host.sent.at(-1), { type: 'smoothing', filter: 'headlock', amount: 0.75, headlockMoves: 0.1, afterHeadlock: 0.6, afterHeadlockFilter: 'one-euro' });
  }
});

test('a line that is not JSON ends the tracker rather than being ignored', async () => {
  const host = fakeHost();
  const errors = [];
  await started(host, { onError: (e) => errors.push(e.message) });
  host.listener('garbage');
  assert.match(errors[0], /not JSON/);
});

test('with no fresh pose coming, a late one is passed on however late, rather than the view stopping', async () => {
  const host = fakeHost();
  const poses = [];
  const tracker = await started(host, { onPose: (p) => poses.push(p) });
  const base = performance.now() + 5000;
  host.says(frame({ pose: pose(base - 1600), sentMs: base }));
  host.says(frame({ pose: pose(base - 1567), sentMs: base + 33 }));
  assert.equal(poses.length, 2);
  assert.equal(tracker.freshness.stale, 0);
  tracker.stop();
});

test("an iOS app's ARKit host is one host however often it is asked for (one tracker runs on a host at a time)", async () => {
  const plugin = {
    open: async () => ({ available: true }),
    send: async () => {},
    close: async () => {},
    cameras: async () => ({ cameras: null }),
    addListener: async () => ({ remove: async () => {} }),
  };
  globalThis.window = { Capacitor: { isNativePlatform: () => true, getPlatform: () => 'ios', Plugins: { HeadshotARKit: plugin } } };
  try {
    const host = arkitHost();
    assert.ok(host);
    assert.equal(arkitHost(), host);
  } finally {
    delete globalThis.window;
  }
});

// A backend prepareHeadTracker refuses, and the pose net a prepared native tracker says it reads with.

/** A native host whose program says it is ready with `ready`. */
function readyHost(ready) {
  const host = {
    opens: 0,
    listener: null,
    open: async (listener) => {
      host.opens++;
      host.listener = listener;
      setImmediate(() => listener(JSON.stringify(ready)));
      return true;
    },
    send: () => {},
    close: () => {},
    cameras: async () => [{ id: 'a', label: 'A camera' }],
  };
  return host;
}

const NATIVE_READY = { type: 'ready', version: '0.1.0', poseNet: 'cpu', localizer: 'cpu', landmarkNet: 'cpu', laneLandmarkNet: 'cpu' };

test('refuses a backend it does not know', async () => {
  await assert.rejects(prepareHeadTracker({ backend: 'gpu' }), { name: 'RangeError', message: /no backend called "gpu"/ });
});

test("the headshot-native program's tracker says it reads with pose-c5", async () => {
  const prepared = await prepareHeadTracker({ native: readyHost(NATIVE_READY) });
  assert.equal(prepared.backend, 'native');
  assert.equal(prepared.poseNet, 'pose-c5');
  prepared.dispose();
});

test('a native host whose program names no pose net (ARKit, Vision) reads with none of the package\'s', async () => {
  const prepared = await prepareHeadTracker({ native: readyHost({ type: 'ready', version: 'arkit' }) });
  assert.equal(prepared.poseNet, null);
  prepared.dispose();
});

// The pose net's reads a frame (poseReads, setPoseReads), as the page's end of the native tracker sends them.

/** A tracker started on `host`, whose program said it was ready with `ready`. */
async function startedOn(host, ready, options = {}) {
  const preparing = prepareNative(host, options);
  await tick();
  host.says(ready);
  const starting = (await preparing).start({ onPose: () => {} });
  await tick();
  host.says(opened);
  return starting;
}

test('pose reads are sent to a program that reads with a pose net, once it is ready and at each change', async () => {
  const host = fakeHost();
  const tracker = await startedOn(host, NATIVE_READY, { poseReads: 'all' });
  assert.deepEqual(host.sent, [{ type: 'pose-reads', reads: 'all' }, { type: 'start', cameraId: null }]);
  assert.equal(tracker.poseReads, 'all');
  tracker.setPoseReads('spread');
  assert.deepEqual(host.sent.at(-1), { type: 'pose-reads', reads: 'spread' });
  assert.equal(tracker.poseReads, 'spread');
  tracker.stop();
  tracker.setPoseReads('four');
  assert.deepEqual(host.sent.at(-1), { type: 'pose-reads', reads: 'spread' });
  assert.equal(tracker.poseReads, 'spread');
});

test('a program not told its pose reads is sent none, and reads four a frame', async () => {
  const host = fakeHost();
  const tracker = await startedOn(host, NATIVE_READY);
  assert.deepEqual(host.sent, [{ type: 'start', cameraId: null }]);
  assert.equal(tracker.poseReads, 'four');
});

test('pose reads of a name the package does not know are refused before anything is started or sent', async () => {
  await assert.rejects(prepareHeadTracker({ poseReads: 'nineteen' }), { name: 'RangeError', message: /no pose reads called "nineteen": it is one of "one", "four", "spread", "all"/ });
  const unopened = readyHost(NATIVE_READY);
  await assert.rejects(prepareHeadTracker({ native: unopened, poseReads: 'nineteen' }), { name: 'RangeError', message: /no pose reads called "nineteen"/ });
  assert.equal(unopened.opens, 0);
  const host = fakeHost();
  const tracker = await startedOn(host, NATIVE_READY);
  assert.throws(() => tracker.setPoseReads('nineteen'), { name: 'RangeError', message: /no pose reads called "nineteen"/ });
  assert.deepEqual(host.sent, [{ type: 'start', cameraId: null }]);
  assert.equal(tracker.poseReads, 'four');
});

test('a tracker that reads with no pose net (ARKit, Vision) has no pose reads, and is sent none', async () => {
  const host = fakeHost();
  const tracker = await startedOn(host, { type: 'ready', version: 'arkit' }, { poseReads: 'all' });
  assert.equal(tracker.poseNet, null);
  assert.equal(tracker.poseReads, null);
  tracker.setPoseReads('spread');
  assert.deepEqual(host.sent, [{ type: 'start', cameraId: null }]);
  assert.equal(tracker.poseReads, null);
  assert.throws(() => tracker.setPoseReads('nineteen'), RangeError);
});

// The camera's tilt (cameraTilt, onCameraTilt), as the native tracker measures and reports it.

/** A tracker started with `options` on `host`, whose program said it was ready with `ready`. */
async function startedWith(host, ready, options) {
  const preparing = prepareNative(host, {});
  await tick();
  host.says(ready);
  const starting = (await preparing).start({ onPose: () => {}, ...options });
  await tick();
  host.says(opened);
  return starting;
}

const TILT = { rollDeg: 2.5, pitchDeg: -18.4, fovDeg: 71.2, rollSdDeg: 0.7, pitchSdDeg: 1.6, logFocalSd: 0.1 };

test("the program's measured tilt, and why it could not measure it, go to onCameraTilt without the line's type, and tracking goes on", async () => {
  const host = fakeHost();
  const heard = [];
  const poses = [];
  let failed = null;
  const tracker = await startedWith(host, { ...NATIVE_READY, cameraTilt: true }, { onPose: (p) => poses.push(p), onCameraTilt: (t) => heard.push(t), onError: (e) => (failed = e) });
  host.says({ type: 'camera-tilt', ...TILT });
  host.says({ type: 'camera-tilt', error: 'the fit did not settle' });
  assert.deepEqual(heard, [TILT, { error: 'the fit did not settle' }]);
  const at = performance.now();
  host.says(frame({ pose: pose(at), sentMs: at }));
  assert.equal(failed, null);
  assert.equal(poses.length, 1);
  tracker.stop();
});

test('a program that measures the tilt is told before each start whether to, as cameraTilt asks', async () => {
  for (const [cameraTilt, measure] of [[undefined, true], [true, true], [false, false]]) {
    const host = fakeHost();
    await startedWith(host, { ...NATIVE_READY, cameraTilt: true }, { cameraTilt });
    assert.deepEqual(host.sent, [{ type: 'camera-tilt', measure }, { type: 'start', cameraId: null }], `cameraTilt ${cameraTilt}`);
  }
});

test('a program that does not measure the tilt, or says nothing of it (ARKit, Vision, an older tracker), is sent no tilt command', async () => {
  for (const ready of [{ ...NATIVE_READY, cameraTilt: false }, NATIVE_READY, { type: 'ready', version: 'arkit' }]) {
    const host = fakeHost();
    await startedWith(host, ready, { cameraTilt: false });
    assert.deepEqual(host.sent, [{ type: 'start', cameraId: null }], JSON.stringify(ready));
  }
});

test('a tilt line that comes while the start waits on its kept centre is passed on once started, and none after stop', async () => {
  const host = fakeHost();
  const heard = [];
  const preparing = prepareNative(host, {});
  await tick();
  host.says({ ...NATIVE_READY, cameraTilt: true });
  const starting = (await preparing).start({ onPose: () => {}, onCameraTilt: (t) => heard.push(t), centre: 'kept' });
  await tick();
  host.says(opened);
  await tick();
  host.says({ type: 'camera-tilt-measuring' });
  host.says({ type: 'centre-set' });
  const tracker = await starting;
  assert.deepEqual(heard, [{ measuring: true }]);
  host.says({ type: 'camera-tilt', ...TILT });
  assert.deepEqual(heard, [{ measuring: true }, TILT]);
  tracker.stop();
  host.says({ type: 'camera-tilt', error: 'late' });
  assert.equal(heard.length, 2);
});

test('the field of view already in use set again keeps the centre, and lockOn with it', async () => {
  const host = fakeHost();
  const tracker = await started(host);
  const at = (fov_deg, over) => host.says(frame({ status: { fov_deg }, ...over }));
  at(60, { lockOn: 1, centre: 'taken', kept: 'c' });
  tracker.setFov(60);
  assert.deepEqual(host.sent.at(-1), { type: 'fov', fovDeg: 60 });
  assert.equal(tracker.lockOn, 1);
  at(60, { lockOn: 1 });
  assert.equal(tracker.lockOn, 1);

  tracker.setFov(70);
  tracker.setFov(60);
  assert.equal(tracker.lockOn, 0);
  at(60, { lockOn: 1 });
  assert.equal(tracker.lockOn, 0, 'asked for and taken back, the centre goes: this frame was read before');
  at(60, { lockOn: 0 });
  at(60, { lockOn: 1, centre: 'taken', kept: 'd' });
  tracker.setFov(70);
  at(60, { lockOn: 1 });
  assert.equal(tracker.lockOn, 0, 'a frame read before it was taken up');
  at(70, { lockOn: 1 });
  assert.equal(tracker.lockOn, 1, 'a centre the app gave for it');
  tracker.stop();
});

test('lockOn is the tracker\'s, 1 from the start with a kept centre, and back to 0 for a new field of view', async () => {
  const host = fakeHost();
  const tracker = await started(host);
  assert.deepEqual([tracker.lockOn, tracker.stopped], [0, false]);
  host.says(frame({ lockOn: 0.4 }));
  assert.equal(tracker.lockOn, 0.4);
  host.says(frame({ lockOn: 1, centre: 'taken', kept: 'c' }));
  assert.equal(tracker.lockOn, 1);
  tracker.setFov(70);
  assert.equal(tracker.lockOn, 0);
  // A frame read before the field of view was taken up still had the centre.
  host.says(frame({ lockOn: 1 }));
  assert.equal(tracker.lockOn, 0);
  host.says(frame({ lockOn: 0 }));
  host.says(frame({ lockOn: 1, centre: 'taken', kept: 'c' }));
  assert.equal(tracker.lockOn, 1);
  tracker.stop();
  assert.equal(tracker.stopped, true);

  const again = fakeHost();
  const p = await prepared(again);
  const starting = p.start({ onPose: () => {}, centre: 'kept' });
  await tick();
  again.says(opened);
  await tick();
  again.says({ type: 'centre-set' });
  assert.equal((await starting).lockOn, 1);
});
