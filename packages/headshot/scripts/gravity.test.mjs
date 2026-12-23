// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The page's gravity reader (src/gravity.ts, as built into the package), in Node with a stand-in window, screen and
// motion events.
//
//     node --test scripts/gravity.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';

const listeners = new Map();
globalThis.window = {
  addEventListener: (type, f) => listeners.set(type, f),
  removeEventListener: (type, f) => listeners.get(type) === f && listeners.delete(type),
  setTimeout: (f, ms) => setTimeout(f, ms),
};
globalThis.screen = { orientation: { angle: 0, addEventListener() {}, removeEventListener() {} } };
globalThis.DeviceMotionEvent = class {};
Object.defineProperty(globalThis, 'navigator', { value: { userAgent: 'Android', maxTouchPoints: 5 }, configurable: true });

const { GravityReader } = await import('../dist/gravity.js');

const camera = (facingMode) => ({ getSettings: () => ({ facingMode }) });

test('once the net measures the tilt, the tracker starting a measure again does not listen for motion', () => {
  listeners.clear();
  const decided = [];
  const g = new GravityReader(camera('environment'), (byGravity) => decided.push(byGravity), () => assert.fail('no reading is wanted'));
  g.start();
  assert.deepEqual(decided, [false]);
  g.readAgain();
  assert.equal(listeners.has('devicemotion'), false);
  g.stop();
});

/** Motion events for a little over the second a reading is the mean of. */
async function aReading() {
  for (let i = 0; i < 7; i++) {
    listeners.get('devicemotion')({ accelerationIncludingGravity: { x: 0, y: -9.8, z: 0 } });
    await new Promise((r) => setTimeout(r, 200));
  }
}

test('once gravity levels, the tracker starting a measure again reads gravity again', async () => {
  listeners.clear();
  const decided = [];
  const g = new GravityReader(camera('user'), (byGravity) => decided.push(byGravity), () => {});
  g.start();
  listeners.get('devicemotion')({ accelerationIncludingGravity: { x: 0, y: -9.8, z: 0 } });
  assert.deepEqual(decided, [true]);
  await aReading();
  g.settled();
  assert.equal(listeners.has('devicemotion'), false);
  g.readAgain();
  assert.equal(listeners.has('devicemotion'), true);
  g.settled();
  assert.equal(listeners.has('devicemotion'), true, 'the tracker levelled by a reading from before: one since is still wanted');
  await aReading();
  g.settled();
  assert.equal(listeners.has('devicemotion'), false);
  g.stop();
});
