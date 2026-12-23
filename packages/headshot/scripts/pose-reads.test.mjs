// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The pose net's reads a frame in the browser's tracker (crates/headshot-wasm, as built into the
// package), run in Node with nets that play a face's part and count what they are asked for.
//
//     node --test scripts/pose-reads.test.mjs

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import init, { HeadTracker, poseReadsPerFrame } from '../dist/assets/headshot_wasm.js';
import { CROP_FLOATS, POSE_READ_FLOATS } from '../dist/assets/protocol.js';
import { DEFAULT_POSE_READS } from '../dist/checks.js';

await init({ module_or_path: readFileSync(new URL('../dist/assets/headshot_wasm_bg.wasm', import.meta.url)) });

const W = 640, H = 480;

/**
 * Nets that see a face filling the middle of every frame, turned 10 degrees; `asked` is given the count of each call
 * of the pose net. Of a frame's 19 reads the last nine are of mirrored crops, which the tracker turns back: they are
 * answered with the face turned the other way, as a mirror image is.
 */
function faceNets(asked = []) {
  return {
    pose: async (inputs, count) => {
      assert.equal(inputs.length, count * CROP_FLOATS, `${inputs.length} floats for ${count} reads`);
      asked.push(count);
      const reads = new Float32Array(count * POSE_READ_FLOATS);
      for (let k = 0; k < count; k++) reads.set([0, 0, 0.5, 0, count === 19 && k >= 10 ? -0.0871557 : 0.0871557, 0, 0.9961947], k * POSE_READ_FLOATS);
      return reads;
    },
    landmarks: async () => new Float32Array(68).fill(1),
    localizer: async () => new Float32Array([8, -0.3, -0.4, 0.3, 0.4]),
  };
}

/** `frames` camera frames through `tracker`, a thirtieth of a second apart on `clock`: what it said of each. */
async function track(tracker, clock, frames) {
  const said = [];
  for (let i = 0; i < frames; i++) {
    clock.frame++;
    clock.ms = (clock.frame * 1000) / 30;
    const luma = Uint8Array.from({ length: W * H }, (_, p) => (p * 7 + clock.frame * 13) % 251);
    said.push(await tracker.process(luma, W, H, clock.ms));
    // (A turn of the event loop, in which the lane's answer to this frame's job lands.)
    await new Promise(setImmediate);
  }
  return said;
}

test('a tracked frame takes four reads until the tracker is told, then as many as it is told, on the centre it had', async (t) => {
  // The tracker reads performance.now() as its clock: stepped here with the frames, the test waits on nothing.
  const clock = { frame: 0, ms: 0 };
  t.mock.method(performance, 'now', () => clock.ms);
  const asked = [];
  const tracker = new HeadTracker(faceNets(asked), faceNets(), undefined);
  /** Over `frames` frames: the calls of the pose net that read a tracked frame's windows, and what the tracker said. */
  const windows = async (frames) => {
    asked.length = 0;
    const said = await track(tracker, clock, frames);
    return { counts: asked.filter((count) => count > 1), said };
  };
  const untold = await windows(30);
  assert.ok(untold.counts.length > 0, 'the face was never tracked');
  assert.ok(untold.counts.every((count) => count === 4), `${untold.counts}`);
  tracker.recenter();
  const centred = await track(tracker, clock, 2);
  assert.deepEqual(centred.map((r) => r.centre), ['taken', null]);

  const since = [];
  for (const [name, reads] of [['all', 19], ['spread', 6], ['four', 4]]) {
    tracker.setPoseReads(name);
    const told = await windows(10);
    assert.ok(told.counts.length > 0 && told.counts.every((count) => count === reads), `${name}: ${told.counts}`);
    since.push(...told.said);
  }
  tracker.setPoseReads('all');
  assert.throws(() => tracker.setPoseReads('nineteen'), /no pose reads called "nineteen"/);
  const kept = await windows(10);
  assert.ok(kept.counts.length > 0 && kept.counts.every((count) => count === 19), `after a name refused: ${kept.counts}`);
  tracker.setPoseReads('one');
  asked.length = 0;
  since.push(...kept.said, ...(await track(tracker, clock, 10)));
  assert.ok(asked.length > 0 && asked.every((count) => count === 1), `one: ${asked}`);

  // (With the centre gone the face would read as turned its 10 degrees, and a new one would be told of.)
  const poses = since.map((r) => r.pose).filter(Boolean);
  assert.ok(poses.length > since.length / 2, `${poses.length} poses in ${since.length} frames`);
  assert.ok(poses.every((pose) => Math.abs(pose.yaw) < 0.01 && !pose.recentered), `${poses.map((pose) => pose.yaw)}`);
  assert.ok(since.every((r) => r.centre === null));
});

test('pose reads of a name the tracker does not know are refused', () => {
  const tracker = new HeadTracker(faceNets(), faceNets(), undefined);
  for (const name of ['nineteen', 'All', '']) {
    assert.throws(() => tracker.setPoseReads(name), /no pose reads called/, name);
    assert.throws(() => poseReadsPerFrame(name), /no pose reads called/, name);
  }
});

test("each name's reads a frame are counted as the tracker takes them, and the package's name for a tracker's own reads is the tracker's", () => {
  assert.deepEqual(['one', 'four', 'spread', 'all'].map((name) => poseReadsPerFrame(name)), [1, 4, 6, 19]);
  assert.equal(poseReadsPerFrame(undefined), poseReadsPerFrame(DEFAULT_POSE_READS));
});
