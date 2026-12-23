// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// How much the demos draw on a machine that cannot keep up (demo/quality.js).
//
//     node --test scripts/demo-quality.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { beginOn, Quality, shareOf, STEPS } from '../demo/quality.js';

const LAST = STEPS.length - 1;
// Runs `seconds` of frames that each take what `cost` says of the step they are drawn on, and gives the steps passed through.
function run(quality, seconds, cost) {
  const steps = [quality.step];
  for (let t = 0; t < seconds; ) {
    const each = cost(quality.step);
    t += each;
    if (quality.took(each)) steps.push(quality.step);
  }
  return steps;
}

test('a machine that keeps up is left alone', () => {
  assert.deepEqual(run(new Quality(), 60, () => 1 / 60), [0]);
});

test('what is hardly seen goes before any pixels do', () => {
  assert.equal(STEPS[0].pixels, 1);
  assert.deepEqual(STEPS[1], { plain: true, pixels: 1 });
  for (let i = 2; i < STEPS.length; i++) assert.ok(STEPS[i].pixels < STEPS[i - 1].pixels);
});

test('a machine a little too slow goes down until it keeps up, and stays there', () => {
  assert.deepEqual(run(new Quality(), 120, (step) => 0.03 * [1, 0.85, 0.7, 0.5, 0.4, 0.3, 0.2][step]), [0, 1, 2]);
});

test('a machine far too slow is on the last step within five seconds', () => {
  const quality = new Quality();
  run(quality, 5, (step) => 0.2 - step * 0.01);
  assert.equal(quality.step, LAST);
});

test('a machine whose every frame takes over half a second is not taken for a hidden tab', () => {
  const quality = new Quality();
  run(quality, 30, (step) => 2 - step * 0.2);
  assert.equal(quality.step, LAST);
});

test('a hitch now and again is not a slow machine', () => {
  const quality = new Quality();
  for (let i = 0; i < 40; i++) {
    quality.took(0.45);
    run(quality, 0.8, () => 1 / 60);
  }
  assert.equal(quality.step, 0);
});

test('a few hitches close together are not a slow machine', () => {
  const quality = new Quality();
  run(quality, 2, () => 1 / 60);
  for (let i = 0; i < 20; i++) {
    for (const hitch of [0.4, 0.4]) {
      quality.took(hitch);
      run(quality, 0.1, () => 1 / 60);
    }
    run(quality, 2, () => 1 / 60);
  }
  assert.equal(quality.step, 0);
});

test('the camera coming on part way down does not make that step the one to go back to', () => {
  const quality = new Quality();
  for (let i = 0; i < 1000 && quality.step < 3; i++) quality.took(1 / 30);
  assert.ok(quality.step >= 3);
  assert.equal(quality.settled, false);
  quality.again();
  assert.equal(quality.step, 0);
  assert.equal(run(quality, 60, () => 1 / 30).at(-1), 0);
  assert.equal(quality.settled, true);
});

test('the camera coming on keeps a step that was enough', () => {
  const quality = new Quality(), cost = (step) => (step < 2 ? 0.03 : 0.016);
  run(quality, 20, cost);
  assert.deepEqual([quality.step, quality.settled], [2, true]);
  quality.again();
  assert.deepEqual(run(quality, 20, cost), [2]);
});

test('tabs hidden now and again cost nothing', () => {
  const quality = new Quality();
  for (let i = 0; i < 50; i++) {
    quality.took(30);
    run(quality, 1, () => 1 / 60);
  }
  assert.equal(quality.step, 0);
});

test('where no step helps, it goes back to the one it began on and stays there', () => {
  const quality = new Quality(), steps = run(quality, 60, () => 1 / 30);
  assert.equal(steps.at(-1), 0);
  assert.equal(steps.filter((s) => s === LAST).length, 1);
  quality.begin(2);
  assert.equal(run(quality, 60, () => 1 / 30).at(-1), 2);
});

test('the first frames, while pictures go to the graphics card, are not counted', () => {
  const quality = new Quality();
  for (let i = 0; i < 30; i++) quality.took(0.033);
  assert.deepEqual(run(quality, 10, () => 1 / 60), [0]);
});

test('a visit begins one step better than the last one ended', () => {
  assert.equal(beginOn(undefined), 0);
  assert.equal(beginOn(0), 0);
  assert.equal(beginOn(4), 3);
  assert.equal(beginOn('4'), 0);
  assert.equal(beginOn(99), LAST);
});

test('the picture keeps a quarter of a million pixels below half size, and is never drawn larger than it is shown', () => {
  assert.equal(shareOf(1, 2e6), 1);
  assert.equal(shareOf(0.4, 2e6), 0.4);
  assert.ok(Math.abs(shareOf(0.4, 1366 * 768) ** 2 * 1366 * 768 - 250000) < 1);
  assert.equal(shareOf(0.4, 300 * 200), 0.5);
});
