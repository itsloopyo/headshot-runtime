// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The camera's tilt in the browser's tracker (crates/headshot-wasm, as built into the package), as the tracker worker
// and the tilt worker drive it, run in Node with nets that play a face's part and a tilt net that plays a camera's.
//
//     node --test scripts/camera-tilt.test.mjs

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import init, { HeadTracker, measureCameraTilt } from '../dist/assets/headshot_wasm.js';
import { CROP_FLOATS, POSE_READ_FLOATS } from '../dist/assets/protocol.js';
import { TiltWatch } from '../dist/assets/tilt.js';
import { DEFAULT_FOV_DEG } from '../dist/index.js';

await init({ module_or_path: readFileSync(new URL('../dist/assets/headshot_wasm_bg.wasm', import.meta.url)) });

const W = 640, H = 480;

/** Nets that see a face filling the middle of every frame, turned 10 degrees. */
function faceNets() {
  return {
    pose: async (inputs, count) => {
      assert.equal(inputs.length, count * CROP_FLOATS);
      const reads = new Float32Array(count * POSE_READ_FLOATS);
      for (let k = 0; k < count; k++) reads.set([0, 0, 0.5, 0, count === 19 && k >= 10 ? -0.0871557 : 0.0871557, 0, 0.9961947], k * POSE_READ_FLOATS);
      return reads;
    },
    landmarks: async () => new Float32Array(68).fill(1),
    localizer: async () => new Float32Array([8, -0.3, -0.4, 0.3, 0.4]),
  };
}

/**
 * A tilt net that sees the room as a camera rolled `roll` and pitched `pitch` degrees (positive looking up) sees it,
 * at a focal length of `focal` of its input's pixels, every field confident: GeoCalib's perspective fields of that
 * camera, as the core's tests make them.
 */
function cameraNet(roll, pitch, focal) {
  const [r, p] = [(roll * Math.PI) / 180, (pitch * Math.PI) / 180];
  const g = [-Math.sin(r) * Math.cos(p), -Math.cos(r) * Math.cos(p), Math.sin(p)];
  return {
    asked: [],
    async tiltFields(input, width, height) {
      const n = width * height;
      this.asked.push([width, height]);
      assert.equal(input.length, 3 * n, 'three planes in');
      const out = new Float32Array(5 * n);
      for (let y = 0; y < height; y++) {
        for (let x = 0; x < width; x++) {
          const i = y * width + x;
          const [u, v] = [(x - width / 2) / focal, (y - height / 2) / focal];
          const [px, py] = [g[0] - g[2] * u, g[1] - g[2] * v];
          const pn = Math.hypot(px, py);
          out[i] = px / pn;
          out[n + i] = py / pn;
          out[2 * n + i] = 1;
          out[3 * n + i] = Math.asin((u * g[0] + v * g[1] + g[2]) / Math.hypot(u, v, 1));
          out[4 * n + i] = 1;
        }
      }
      return out;
    },
  };
}

/** One frame through `tracker`, a thirtieth of a second after the last on `clock`: what it said of it, and the frame. */
async function step(tracker, clock) {
  clock.frame++;
  clock.ms = (clock.frame * 1000) / 30;
  const luma = Uint8Array.from({ length: W * H }, (_, p) => (p * 7 + clock.frame * 13) % 251);
  const said = await tracker.process(luma, W, H, clock.ms);
  await new Promise(setImmediate);
  return { said, luma };
}

/** A tracker following the face, its centre taken, on a clock the test steps. */
async function centred(t) {
  const clock = { frame: 0, ms: 0 };
  t.mock.method(performance, 'now', () => clock.ms);
  const tracker = new HeadTracker(faceNets(), faceNets(), undefined);
  for (let i = 0; i < 30; i++) await step(tracker, clock);
  tracker.recenter();
  const { said } = await step(tracker, clock);
  assert.equal(said.centre, 'taken');
  return { tracker, clock };
}

const version = (kept) => JSON.parse(kept).version;

test('the tracker asks for a frame a second, one at a time, and levels the centre by three measurements taken together', async (t) => {
  const { tracker, clock } = await centred(t);
  for (let i = 0; i < 40; i++) assert.equal((await step(tracker, clock)).said.measureTilt, false, 'none asked for before startCameraTilt');
  tracker.startCameraTilt();
  const net = cameraNet(5, -20, 300);
  const answers = [];
  let asked = 0;
  for (let i = 0; answers.length < 3 && i < 300; i++) {
    const { said, luma } = await step(tracker, clock);
    if (!said.measureTilt) continue;
    asked++;
    // (Two frames go by while the measurement is out: none is asked for meanwhile.)
    for (let k = 0; k < 2; k++) assert.equal((await step(tracker, clock)).said.measureTilt, false, 'one out at a time');
    const read = await measureCameraTilt(net, luma, W, H);
    assert.ok(Math.abs(read.rollDeg - 5) < 0.1 && Math.abs(read.pitchDeg + 20) < 0.1, JSON.stringify(read));
    answers.push({ at: clock.ms, levelled: tracker.cameraTiltMeasured(read, 0) });
  }
  assert.equal(asked, 3);
  assert.deepEqual(net.asked, [[416, 320], [416, 320], [416, 320]], "the net's input is the core's, 416x320 for 640x480");
  assert.deepEqual(answers.slice(0, 2).map((a) => a.levelled), [null, null]);
  const levelled = answers[2].levelled;
  assert.deepEqual(Object.keys(levelled).sort(), ['fovDeg', 'logFocalSd', 'pitchDeg', 'pitchSdDeg', 'rollDeg', 'rollSdDeg']);
  assert.ok(Math.abs(levelled.rollDeg - 5) < 0.1 && Math.abs(levelled.pitchDeg + 20) < 0.1, JSON.stringify(levelled));
  // A focal length of 300 of the net's 416x320 is 450 of the 640x480 frame's pixels: a diagonal of 800 across 2 atan(400 / 450).
  assert.ok(Math.abs(levelled.fovDeg - (2 * Math.atan(400 / 450) * 180) / Math.PI) < 0.2, `${levelled.fovDeg}`);
  const kept = [];
  for (let i = 0; i < 30; i++) {
    const { said } = await step(tracker, clock);
    assert.equal(said.measureTilt, false, 'none once measured');
    if (said.kept) kept.push(said.kept);
  }
  assert.equal(kept.length, 1, 'the levelled centre is given out again, once');
  assert.equal(version(kept[0]), 4);
  // (The net is sure of this camera, so the tracker takes it up whole, but for a usual webcam's small share.)
  const fov = JSON.parse(tracker.status()).fov_deg;
  assert.ok(Math.abs(fov - levelled.fovDeg) < 2 && fov !== DEFAULT_FOV_DEG, `${fov} of ${levelled.fovDeg}`);
  assert.equal(JSON.parse(kept[0]).fov_deg, fov, 'the centre is moved to it');
  assert.throws(() => tracker.cameraTiltMeasured(levelled, 0), /no frame out/);
});

test('a tracker told its field of view keeps to it, and one that is not takes up the one its camera\'s maker lists', async (t) => {
  const clock = { frame: 0, ms: 0 };
  t.mock.method(performance, 'now', () => clock.ms);
  const fovOf = async (given, label) => {
    const tracker = new HeadTracker(faceNets(), faceNets(), given);
    tracker.cameraOpened(label);
    await step(tracker, clock);
    return JSON.parse(tracker.status()).fov_deg;
  };
  assert.equal(await fovOf(undefined, 'Logitech Webcam C930e (046d:0843)'), 90);
  assert.equal(await fovOf(undefined, 'Integrated Camera'), DEFAULT_FOV_DEG);
  assert.equal(await fovOf(61, 'Logitech Webcam C930e (046d:0843)'), 61);
});

test('measured again from the start, the centre is unlevelled meanwhile and given out levelled again after', async (t) => {
  const { tracker, clock } = await centred(t);
  const measure = async (net) => {
    tracker.startCameraTilt();
    for (let i = 0; i < 300; i++) {
      const { said, luma } = await step(tracker, clock);
      if (!said.measureTilt) continue;
      const levelled = tracker.cameraTiltMeasured(await measureCameraTilt(net, luma, W, H), 0);
      if (levelled) return levelled;
    }
    throw new Error('never levelled');
  };
  await measure(cameraNet(0, -25, 300));
  const kept = async () => {
    for (let i = 0; i < 5; i++) {
      const { said } = await step(tracker, clock);
      if (said.kept) return said.kept;
    }
    return null;
  };
  assert.equal(version(await kept()), 4);
  tracker.startCameraTilt();
  assert.equal(version(await kept()), 3, 'unlevelled while it is measured again');
  const again = await measure(cameraNet(-3, 10, 300));
  assert.ok(Math.abs(again.pitchDeg - 10) < 0.1, JSON.stringify(again));
  assert.equal(version(await kept()), 4);
});

test('measured again at a recenter, the centre stays levelled meanwhile, and reads from before a second recenter are let go', async (t) => {
  const { tracker, clock } = await centred(t);
  const measure = async (net, reads) => {
    let levelled = null;
    for (let n = 0, i = 0; n < reads && i < 300; i++) {
      const { said, luma } = await step(tracker, clock);
      if (!said.measureTilt) continue;
      levelled = tracker.cameraTiltMeasured(await measureCameraTilt(net, luma, W, H), 0);
      n++;
    }
    return levelled;
  };
  tracker.startCameraTilt();
  assert.ok(await measure(cameraNet(0, -25, 300), 3));
  await nextKept(tracker, clock);
  const fov = JSON.parse(tracker.status()).fov_deg;
  tracker.measureCameraTiltAgain();
  assert.equal(await nextKept(tracker, clock), null, 'the centre is left as it is');
  assert.equal(await measure(cameraNet(0, 5, 250), 2), null);
  for (let i = 0; i < 300 && !(await step(tracker, clock)).said.measureTilt; i++);
  tracker.measureCameraTiltAgain();
  assert.equal(tracker.cameraTiltFailed(), false, 'a frame from before the recenter that fails ends nothing');
  assert.equal(await measure(cameraNet(0, 15, 250), 2), null, 'the two from before do not count');
  const again = await measure(cameraNet(0, 15, 250), 1);
  assert.ok(Math.abs(again.pitchDeg - 15) < 0.1, JSON.stringify(again));
  assert.equal(version(await nextKept(tracker, clock)), 4);
  assert.equal(JSON.parse(tracker.status()).fov_deg, fov, 'the field of view found at the start stands');
});

test('a measuring that failed ends, and the centre stays as it is', async (t) => {
  const { tracker, clock } = await centred(t);
  tracker.startCameraTilt();
  let said;
  do said = (await step(tracker, clock)).said;
  while (!said.measureTilt);
  tracker.cameraTiltFailed();
  for (let i = 0; i < 90; i++) {
    const { said } = await step(tracker, clock);
    assert.equal(said.measureTilt, false);
    assert.equal(said.kept, null);
  }
  assert.throws(() => tracker.cameraTiltMeasured({ rollDeg: 0, pitchDeg: 0, fovDeg: 70, rollSdDeg: 1, pitchSdDeg: 1, logFocalSd: 0.1 }, 0), /no frame out/);
});

test('a measurement that is not one, and a frame that does not settle or is too long, are refused', async (t) => {
  const { tracker, clock } = await centred(t);
  tracker.startCameraTilt();
  let said;
  do said = (await step(tracker, clock)).said;
  while (!said.measureTilt);
  const good = { rollDeg: 1, pitchDeg: -10, fovDeg: 70, rollSdDeg: 1, pitchSdDeg: 1, logFocalSd: 0.1 };
  assert.throws(() => tracker.cameraTiltMeasured({ ...good, pitchDeg: undefined }, 0), /no finite pitchDeg/);
  assert.throws(() => tracker.cameraTiltMeasured({ ...good, logFocalSd: 0 }, 0), /spreads are not all over 0/);
  assert.equal(tracker.cameraTiltMeasured(good, 0), null, 'the frame out is still answered after a refusal');

  const blank = { tiltFields: async (_input, width, height) => new Float32Array(5 * width * height) };
  await assert.rejects(measureCameraTilt(blank, new Uint8Array(W * H), W, H), /did not settle|no camera's/);
  await assert.rejects(measureCameraTilt(cameraNet(0, 0, 300), new Uint8Array(4000 * 10), 4000, 10), /4000x10/);
  assert.throws(() => measureCameraTilt(cameraNet(0, 0, 300), new Uint8Array(10), W, H), /not 10/);
  const short = { tiltFields: async () => new Float32Array(7) };
  await assert.rejects(measureCameraTilt(short, new Uint8Array(W * H), W, H), /the camera tilt net.*answered 7 values/);
});

/** The next kept centre given out within a few frames, or null. */
async function nextKept(tracker, clock) {
  for (let i = 0; i < 5; i++) {
    const { said } = await step(tracker, clock);
    if (said.kept) return said.kept;
  }
  return null;
}

test('frames turned while a measurement is out: it is turned on with them, and a levelled centre stays levelled through a turn', async (t) => {
  const { tracker, clock } = await centred(t);
  tracker.startCameraTilt();
  const net = cameraNet(5, -20, 300);
  let levelled = null;
  let first = true;
  let held = false;
  for (let i = 0; !levelled && i < 300; i++) {
    const { said, luma } = await step(tracker, clock);
    if (!said.measureTilt) continue;
    const read = await measureCameraTilt(net, luma, W, H);
    if (first) {
      // (Its frame was taken before the frames turned a quarter clockwise, and is answered after.)
      first = false;
      tracker.setTurn(90);
      levelled = tracker.cameraTiltMeasured(read, 0);
    } else if (!held) {
      // (The second is held when the frames turn back and forth again.)
      held = true;
      levelled = tracker.cameraTiltMeasured({ ...read, rollDeg: read.rollDeg - 90 }, 90);
      tracker.setTurn(0);
      tracker.setTurn(90);
    } else levelled = tracker.cameraTiltMeasured({ ...read, rollDeg: read.rollDeg - 90 }, 90);
  }
  // A quarter turn clockwise takes a roll of 5 to -85.
  assert.ok(Math.abs(levelled.rollDeg + 85) < 0.2 && Math.abs(levelled.pitchDeg + 20) < 0.2, JSON.stringify(levelled));
  assert.equal(version(await nextKept(tracker, clock)), 4);
  tracker.setTurn(0);
  assert.equal(version(await nextKept(tracker, clock)), 4, 'given out again, still levelled, with no measuring');
  for (let i = 0; i < 40; i++) assert.equal((await step(tracker, clock)).said.measureTilt, false);
});

test("a device's gravity levels the centre in place of measuring, and a reading that is not gravity changes nothing", async (t) => {
  const { tracker, clock } = await centred(t);
  tracker.startCameraTilt();
  assert.equal(tracker.levelByGravity(0, 0, 0.3, 0), null);
  const back = (20 * Math.PI) / 180;
  const level = tracker.levelByGravity(0, 9.81 * Math.cos(back), 9.81 * Math.sin(back), 0);
  assert.ok(Math.abs(level.pitchDeg - 20) < 1e-6 && Math.abs(level.rollDeg) < 1e-6, JSON.stringify(level));
  assert.equal(version(await nextKept(tracker, clock)), 4);
  for (let i = 0; i < 40; i++) assert.equal((await step(tracker, clock)).said.measureTilt, false, 'the measuring ended');
  tracker.clearCameraTilt();
  assert.equal(version(await nextKept(tracker, clock)), 3);
  assert.throws(() => tracker.setTurn(undefined), /a turn of NaN/);
  assert.throws(() => tracker.cameraTiltMeasured({ rollDeg: 0, pitchDeg: 0, fovDeg: 70, rollSdDeg: 1, pitchSdDeg: 1, logFocalSd: 0.1 }), /a turn of NaN|no frame out/);
});

/** A tracker worker's tilt, on a tracker and worker that write down what they are told. */
function watch({ levelAt = 1, spawnFails = false, cpuOnly = false, failureEnds = true } = {}) {
  const calls = [];
  const told = [];
  const workers = [];
  let answers = 0;
  const tracker = {
    startCameraTilt: () => calls.push(['start']),
    measureCameraTiltAgain: () => calls.push(['again']),
    cameraTiltMeasured: (read, turn) => (calls.push(['measured', read.rollDeg, turn]), ++answers >= levelAt ? { ...read } : null),
    cameraTiltFailed: () => (calls.push(['failed']), failureEnds),
    levelByGravity: (x, y, z, angle) => (calls.push(['gravity', x, y, z, angle]), y < 1 ? null : { rollDeg: 0, pitchDeg: 10 }),
    clearCameraTilt: () => calls.push(['clear']),
    setTurn: (turn) => calls.push(['turn', turn]),
  };
  const spawn = () => {
    if (spawnFails) throw new Error('refused by the policy');
    const w = { posted: [], ended: false, onmessage: null, onerror: null, postMessage: (m) => w.posted.push(m), terminate: () => (w.ended = true) };
    workers.push(w);
    return w;
  };
  return { tilt: new TiltWatch(tracker, spawn, (r) => told.push(r), cpuOnly), calls, told, workers };
}

const grey = (width = 4, height = 3) => ({ luma: new Uint8Array(width * height), width, height });
const READ = { rollDeg: 3, pitchDeg: -10, fovDeg: 70, rollSdDeg: 1, pitchSdDeg: 1, logFocalSd: 0.1 };
const answer = (w, over = {}) => w.onmessage({ data: { tilt: READ, turn: 0, generation: 1, ranOn: 'cpu', gpuRefused: null, ...over } });

test('the tilt worker starts at the first frame asked for, after the first pose, and ends once the tilt is measured', () => {
  const { tilt, calls, told, workers } = watch({ levelAt: 2 });
  tilt.configure(true, false);
  tilt.beforeFrame(0, 4, 3);
  tilt.afterFrame(false, false, grey());
  assert.deepEqual(calls, [], 'nothing until a pose');
  tilt.afterFrame(false, true, grey());
  assert.deepEqual(calls, [['start']]);
  assert.deepEqual(told, [{ measuring: true }]);
  assert.equal(workers.length, 0, 'no worker until a frame is asked for');
  tilt.afterFrame(true, true, grey());
  tilt.afterFrame(true, true, grey());
  assert.equal(workers.length, 1, 'one worker for every frame');
  assert.deepEqual(workers[0].posted.map((m) => [m.turn, m.generation, m.width, m.cpuOnly]), [[0, 1, 4, false], [0, 1, 4, false]]);
  answer(workers[0]);
  assert.equal(told.length, 1);
  answer(workers[0], { ranOn: 'webgpu', gpuRefused: null });
  assert.equal(workers[0].ended, true);
  assert.deepEqual(told.at(-1), { ...READ, ranOn: 'webgpu' });
  tilt.afterFrame(true, true, grey());
  assert.equal(workers.length, 2, 'a frame asked for again starts a worker again');
});

test('a quarter turn the page did not say starts the measuring again, and an answer from before it is let go', () => {
  const { tilt, calls, told, workers } = watch();
  tilt.configure(true, false);
  tilt.beforeFrame(0, 4, 3);
  tilt.afterFrame(false, true, grey());
  tilt.afterFrame(true, true, grey());
  tilt.beforeFrame(0, 3, 4);
  assert.deepEqual(calls, [['start'], ['start']]);
  assert.deepEqual(told, [{ measuring: true }, { measuring: true }]);
  answer(workers[0], { generation: 1 });
  assert.deepEqual(calls.filter(([c]) => c === 'measured'), [], 'the late answer is let go');
  tilt.afterFrame(true, true, grey(3, 4));
  assert.equal(workers[0].posted.at(-1).generation, 2);
  answer(workers[0], { generation: 2 });
  assert.equal(told.at(-1).rollDeg, 3);
});

test('a recenter has the net measure again, with the worker there is while it measures and a new one after', () => {
  const { tilt, calls, told, workers } = watch();
  tilt.configure(true, false);
  tilt.recentered();
  assert.deepEqual([calls, told], [[], []], 'the first measuring is still to come');
  tilt.afterFrame(false, true, grey());
  tilt.afterFrame(true, true, grey());
  tilt.recentered();
  assert.deepEqual(calls, [['start'], ['again']]);
  assert.deepEqual(told, [{ measuring: true }, { measuring: true }]);
  answer(workers[0]);
  assert.deepEqual(calls.at(-1), ['measured', 3, 0], "the frame out is answered to the tracker, whose it is to let go");
  assert.equal(workers[0].ended, true);
  tilt.recentered();
  tilt.afterFrame(true, true, grey());
  assert.equal(workers.length, 2);
});

test('a frame from before a recenter that fails is not told, and the next frame asked for starts a worker again', () => {
  const { tilt, told, workers } = watch({ failureEnds: false });
  tilt.configure(true, false);
  tilt.afterFrame(false, true, grey());
  tilt.afterFrame(true, true, grey());
  tilt.recentered();
  workers[0].onmessage({ data: { error: 'the fit did not settle', generation: 1 } });
  assert.equal(workers[0].ended, true);
  assert.deepEqual(told.at(-1), { measuring: true });
  tilt.afterFrame(true, true, grey());
  answer(workers[1]);
  assert.equal(told.at(-1).rollDeg, 3);
});

test("a turn the page said is the tracker's to turn up by, and a frame's answer carries its turn", () => {
  const { tilt, calls, workers } = watch();
  tilt.configure(true, false);
  tilt.beforeFrame(0, 4, 3);
  tilt.afterFrame(false, true, grey());
  tilt.afterFrame(true, true, grey());
  tilt.beforeFrame(90, 3, 4);
  assert.deepEqual(calls, [['start'], ['turn', 90]], 'no measuring again');
  answer(workers[0], { turn: 0 });
  assert.deepEqual(calls.at(-1), ['measured', 3, 0]);
});

test('a measuring that fails, or a worker that fails or cannot start, is told to onCameraTilt and tracking goes on', () => {
  for (const how of ['reply', 'onerror', 'spawn']) {
    const { tilt, calls, told, workers } = watch({ spawnFails: how === 'spawn' });
    tilt.configure(true, false);
    tilt.afterFrame(false, true, grey());
    tilt.afterFrame(true, true, grey());
    let prevented = false;
    if (how === 'reply') workers[0].onmessage({ data: { error: 'no adapter', generation: 1 } });
    if (how === 'onerror') workers[0].onerror({ message: 'out of memory', preventDefault: () => (prevented = true) });
    assert.deepEqual(calls.at(-1), ['failed'], how);
    assert.match(told.at(-1).error, how === 'reply' ? /no adapter/ : how === 'onerror' ? /out of memory/ : /could not be started: refused/, how);
    if (how !== 'spawn') assert.equal(workers[0].ended, true);
    if (how === 'onerror') assert.equal(prevented, true, "the worker's error is not left to end the tracker");
    tilt.beforeFrame(0, 4, 3);
    tilt.afterFrame(false, true, grey());
  }
});

test("by the device's gravity: measuring is told at once, each reading goes to the tracker, and a quarter turn unsaid clears it", () => {
  const { tilt, calls, told, workers } = watch();
  tilt.configure(true, true);
  assert.deepEqual(told, [{ measuring: true }]);
  tilt.beforeFrame(0, 4, 3);
  tilt.afterFrame(false, true, grey());
  assert.deepEqual(calls, [], 'the net is not started');
  tilt.recentered();
  assert.deepEqual(calls, [], 'nor at a recenter');
  tilt.gravity(0, 0.5, 0, 0, 0);
  assert.equal(told.length, 1, 'a reading that is not gravity is not told');
  tilt.gravity(0, 9.8, 1.7, 90, 90);
  assert.deepEqual(calls.slice(-2), [['turn', 90], ['gravity', 0, 9.8, 1.7, 90]], 'brought to the turn it is for, before any frame of it');
  tilt.beforeFrame(90, 3, 4);
  assert.deepEqual(calls.at(-1), ['gravity', 0, 9.8, 1.7, 90], 'and not turned again by the frame');
  assert.deepEqual(told.at(-1), { rollDeg: 0, pitchDeg: 10, source: 'gravity' });
  tilt.beforeFrame(90, 4, 3);
  assert.deepEqual(calls.at(-1), ['clear']);
  assert.deepEqual(told.at(-1), { measuring: true });
  assert.equal(workers.length, 0);
});

test('an app that chose the CPU has the tilt net kept off the GPU', () => {
  const { tilt, workers } = watch({ cpuOnly: true });
  tilt.configure(true, false);
  tilt.afterFrame(false, true, grey());
  tilt.afterFrame(true, true, grey());
  assert.equal(workers[0].posted[0].cpuOnly, true);
});

test('with the tilt not to be found, nothing is started, told or levelled', () => {
  const { tilt, calls, told, workers } = watch();
  tilt.configure(false, false);
  tilt.beforeFrame(0, 4, 3);
  tilt.afterFrame(false, true, grey());
  tilt.beforeFrame(0, 3, 4);
  tilt.gravity(0, 9.8, 0, 0, 0);
  tilt.recentered();
  assert.deepEqual([calls, told, workers.length], [[], [], 0]);
});
