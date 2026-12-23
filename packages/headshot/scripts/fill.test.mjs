// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The poses drawn between frames (src/fill.ts) on a fixed run of frames and draws, held to
// crates/headshot/tests/data/fill-cases.json, which the Rust port (crates/headshot/src/fill.rs)
// is held to as well. FILL_CASES_WRITE=1 writes the file from this run instead.
//
//     node --test scripts/fill.test.mjs

import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { test } from 'node:test';
import { FrameFill } from '../src/fill.ts';

const CASES = new URL('../../../crates/headshot/tests/data/fill-cases.json', import.meta.url);

/** The run: frames from a camera at about 30 Hz with draws at 120 Hz between them, and each thing that changes how
 *  a pose is drawn (a dropped run of frames, the head lost and found, a new centre, a new field of view, the angle
 *  passing 180 degrees, a quick stop, the tracker stopped and started). */
function run() {
  let seed = 7;
  const random = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
  const ops = [];
  let t = 1000;
  let frame = 0;
  const pose = (recentered = false) => {
    const s = frame / 30;
    // A head turning, then stopping short at frame 120, then turning past 180 degrees of yaw.
    const turning = frame < 120 ? 30 * Math.sin(s * 2) : frame < 160 ? 30 * Math.sin(4) : 170 + frame - 160;
    return {
      x: Math.round(2 * Math.sin(s) * 1000) / 1000,
      y: Math.round(1.5 * Math.cos(s * 1.3) * 1000) / 1000,
      z: Math.round((random() - 0.5) * 1000) / 1000,
      yaw: Math.round(turning * 1000) / 1000,
      pitch: Math.round((10 * Math.sin(s * 3) + (random() - 0.5)) * 1000) / 1000,
      roll: Math.round(5 * Math.cos(s) * 1000) / 1000,
      captureMs: t - 20,
      recentered,
    };
  };
  for (; frame < 220; frame++) {
    t += 33 + Math.floor(random() * 3);
    if (frame >= 60 && frame < 64) ops.push({ take: null });
    else if (frame === 90) ops.push({ restart: true }, { take: pose() });
    else if (frame === 100) ops.push({ take: pose(true) });
    else if (frame === 140) {
      // (A dropped run of frames: the next says nothing of the head's speed.)
      t += 400;
      ops.push({ take: pose() });
    } else if (frame === 180) ops.push({ stop: true }, { at: t }, { take: pose() });
    else ops.push({ take: pose() });
    // (Drawn again at the moment last drawn, after a frame came: the pose drawn then, with its capture.)
    if (frame % 25 === 0 && frame > 0) ops.push({ at: ops.findLast((op) => 'at' in op).at });
    for (let d = 0; d < 4; d++) ops.push({ at: t + d * 8 + (d === 3 ? 0 : 1) });
    // (Drawn again at the same moment: the same pose.)
    if (frame % 25 === 0) ops.push({ at: t + 24 });
  }
  const fill = new FrameFill();
  for (const op of ops) {
    if ('take' in op) fill.take(op.take && { ...op.take, qw: 1, qx: 0, qy: 0, qz: 0 });
    else if ('restart' in op) fill.restart();
    else if ('stop' in op) fill.stop();
    else op.want = fill.at(op.at);
  }
  return ops;
}

test('poses are drawn between frames as the fixture says', () => {
  const ops = run();
  if (process.env.FILL_CASES_WRITE) {
    writeFileSync(CASES, JSON.stringify({ ops }) + '\n');
    return;
  }
  // (Compared as written: JSON has no -0. Numbers within 1e-9, as the Rust port is held: Math.sin, cos and hypot
  // may differ in the last bit between engines and platforms, so a fixture written on one machine fails on another.)
  const near = (got, want, path) => {
    if (typeof want === 'number' && typeof got === 'number') {
      assert.ok(Math.abs(got - want) < 1e-9, `${path}: ${got}, the fixture's ${want}`);
    } else if (want && typeof want === 'object' && got && typeof got === 'object') {
      assert.equal(Array.isArray(got), Array.isArray(want), path);
      assert.deepEqual(Object.keys(got).sort(), Object.keys(want).sort(), path);
      for (const k of Object.keys(want)) near(got[k], want[k], `${path}.${k}`);
    } else assert.equal(got, want, path);
  };
  near(JSON.parse(JSON.stringify(ops)), JSON.parse(readFileSync(CASES, 'utf8')).ops, 'ops');
});
