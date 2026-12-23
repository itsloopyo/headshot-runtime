// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The demo's sights (demo/ads.js): the fade, the lean split between the view and the body,
// and the zoom compensation.
//
//     node --test scripts/demo-ads.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { AdsFade, scaleAngleForZoom, scaleLeanForZoom, splitLean } from '../demo/ads.js';

const near = (a, b, what, within = 1e-9) => assert.ok(Math.abs(a - b) <= within, `${what}: ${a} against ${b}`);
const nearAll = (a, b, what, within = 1e-9) => a.forEach((v, k) => near(v, b[k], `${what}[${k}]`, within));
const FORWARD = [0, 0, -1];

test('the fade is 1 at the hip, down in 150 ms, back in 250 ms, and eased at both ends', () => {
  const fade = new AdsFade();
  near(fade.update(false, 0), 1, 'at the hip');
  near(fade.update(true, 1000), 1, 'as the sights start up');
  near(fade.update(true, 1075), 0.5, 'half way down');
  near(fade.update(true, 1150), 0, 'sights up');
  near(fade.update(true, 5000), 0, 'held up');
  near(fade.update(false, 6000), 0, 'as the sights start down');
  near(fade.update(false, 6125), 0.5, 'half way back');
  near(fade.update(false, 6250), 1, 'back at the hip');
});

test('the fade starts slowly: a tenth of the way in time it has moved about three hundredths', () => {
  const fade = new AdsFade();
  fade.update(true, 0);
  near(fade.update(true, 15), 1 - 0.028, 'a tenth of the way', 1e-6);
});

test('a reversal goes on from where the fade is, at the rate a whole leg moves', () => {
  const fade = new AdsFade();
  fade.update(true, 0);
  const at = fade.update(true, 75);
  near(at, 0.5, 'half way down');
  // Let go: the next frame is where the fade was, not a step back to either end.
  near(fade.update(false, 75), at, 'on the reversal');
  // Half the distance back takes half of 250 ms.
  near(fade.update(false, 200), 1, 'back at the hip');
});

test('a tap the next frame lets go of moves the fade a little and brings it back without a step', () => {
  const fade = new AdsFade();
  fade.update(true, 0);
  const tapped = fade.update(true, 16);
  const letGo = fade.update(false, 16);
  near(letGo, tapped, 'on letting go');
  assert.ok(1 - tapped < 0.04, `moved ${1 - tapped}`);
  let last = letGo;
  for (let t = 16; t <= 300; t += 16) {
    const now = fade.update(false, t);
    assert.ok(now >= last - 1e-12 && now - last <= 1 - tapped + 1e-12, `a step of ${now - last} at ${t} ms`);
    last = now;
  }
  near(last, 1, 'back at the hip');
});

test('at the hip the view carries the whole lean and the body none of it', () => {
  const lean = [0.15, -0.04, -0.18];
  const share = splitLean(lean, FORWARD, 0, 0.1);
  nearAll(share.camera, lean, 'the view');
  nearAll(share.rig, [0, 0, 0], 'the body');
});

test('with the sights up the body carries the lean across the aim and the view the lean along it', () => {
  const share = splitLean([0.15, -0.04, -0.06], FORWARD, 1, 0.1);
  nearAll(share.camera, [0, 0, -0.06], 'the view');
  nearAll(share.rig, [0.15, -0.04, 0], 'the body');
});

test('while the sights come up the two shares sum to the lean, so the eye stays where the head put it', () => {
  const lean = [0.12, 0.05, 0.08];
  for (let up = 0; up <= 1; up += 0.05) {
    const share = splitLean(lean, FORWARD, up, 0.1);
    nearAll(share.camera.map((v, k) => v + share.rig[k]), lean, `at ${up}`);
  }
});

test('with the sights up the eye stays on the line the round flies, however the aim points', () => {
  // Pitched up and turned, with a lean every way.
  const aim = [Math.sin(-0.7) * Math.cos(0.3), Math.sin(0.3), -Math.cos(-0.7) * Math.cos(0.3)];
  const share = splitLean([0.11, -0.07, -0.05], aim, 1, 0.1);
  // The eye is the body's place and the view's share on top: off the body's place only along the aim.
  const along = share.camera.reduce((sum, v, k) => sum + v * aim[k], 0);
  nearAll(share.camera, aim.map((v) => v * along), 'the view off the line');
});

test('leaning in with the sights up stops at the gun, eases in with the sights, and at the hip does not stop', () => {
  const lean = [0, 0, -0.18];
  nearAll(splitLean(lean, FORWARD, 0, 0.1).camera, lean, 'at the hip');
  nearAll(splitLean(lean, FORWARD, 0.5, 0.1).camera, [0, 0, -0.14], 'half way up');
  nearAll(splitLean(lean, FORWARD, 1, 0.1).camera, [0, 0, -0.1], 'with the sights up');
  nearAll(splitLean([0, 0, 0.18], FORWARD, 1, 0.1).camera, [0, 0, 0.18], 'leaning back');
});

test('the zoom leaves the head alone at the hip and scales it by the tangents through the sights', () => {
  near(scaleAngleForZoom(0.3, 1), 0.3, 'at the hip');
  near(Math.tan(scaleAngleForZoom(0.3, 1 / 1.5)), Math.tan(0.3) / 1.5, 'zoomed');
  // Past a quarter turn it stays on its own side.
  assert.ok(scaleAngleForZoom(2.5, 0.5) > Math.PI / 2);
  near(scaleAngleForZoom(Math.PI / 2, 0.5), Math.PI / 2, 'a quarter turn');
});

test('the zoom scales a lean across the view and leaves leaning in alone', () => {
  nearAll(scaleLeanForZoom([0.12, 0.06, -0.15], FORWARD, 1), [0.12, 0.06, -0.15], 'at the hip');
  nearAll(scaleLeanForZoom([0.12, 0.06, -0.15], FORWARD, 0.5), [0.06, 0.03, -0.15], 'zoomed');
});
