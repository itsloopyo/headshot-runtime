// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The screen as a window (demo/offaxis.js): the eye from the pose, the projection through the
// picture, and what the eye can see.
//
//     node --test scripts/demo-offaxis.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CLOSEST, blocks, eyeFrom, project, sees, windowMatrix } from '../demo/offaxis.js';

const W = 0.3, H = 0.17, NEAR = 0.01, FAR = 10;
const near = (a, b, within = 1e-5) => Math.abs(a - b) < within;
const EYES = [[0, 0, 0.6], [0.15, -0.08, 0.5], [-0.2, 0.1, 0.9], [0.4, 0.3, 0.25]];

test('the eye sits straight out from the picture until the head moves', () => {
  assert.deepEqual(eyeFrom({ x: 0, y: 0, z: 0 }, 0.6), [-0, 0, 0.6]);
});

test("the head's sway comes the other way, heave and surge the same way, in metres", () => {
  const eye = eyeFrom({ x: 10, y: 5, z: -20 }, 0.6);
  assert.ok(near(eye[0], -0.1) && near(eye[1], 0.05) && near(eye[2], 0.4), `${eye}`);
});

test('the eye stops short of the glass however far the head comes in', () => {
  assert.equal(eyeFrom({ x: 0, y: 0, z: -80 }, 0.6)[2], CLOSEST);
});

test("the picture's corners on the glass land on the picture's corners from any eye", () => {
  for (const eye of EYES) {
    const m = windowMatrix(eye, W, H, NEAR, FAR);
    for (const [sx, sy] of [[-1, -1], [1, -1], [1, 1], [-1, 1], [0, 0], [0.5, -0.25]]) {
      const [x, y] = project(m, [sx * W, sy * H, 0]);
      assert.ok(near(x, sx) && near(y, sy), `eye ${eye}: (${sx}, ${sy}) landed at (${x}, ${y})`);
    }
  }
});

test('a point behind the glass follows the eye across the picture, less far, and one in front goes the other way', () => {
  const at = (eye, p) => project(windowMatrix(eye, W, H, NEAR, FAR), p)[0] * W;
  const behind = at([0.1, 0, 0.6], [0, 0, -0.5]);
  assert.ok(behind > 0 && behind < 0.1, `${behind}`);
  assert.ok(at([0.1, 0, 0.6], [0, 0, 0.2]) < 0);
});

test('a point on the line from the eye through the picture lands where the line crosses the glass', () => {
  const eye = [0.12, -0.05, 0.55], m = windowMatrix(eye, W, H, NEAR, FAR), glass = [0.1, 0.07, 0];
  const behind = [0, 1, 2].map((k) => eye[k] + (glass[k] - eye[k]) * 2.7);
  const [x, y] = project(m, behind);
  assert.ok(near(x, glass[0] / W) && near(y, glass[1] / H), `(${x}, ${y})`);
});

test('depth runs from the near plane to the far one along the line of sight', () => {
  const eye = [0, 0, 0.6], m = windowMatrix(eye, W, H, NEAR, FAR);
  assert.ok(near(project(m, [0, 0, 0.6 - NEAR])[2], -1));
  assert.ok(near(project(m, [0, 0, 0.6 - FAR])[2], 1, 1e-4));
});

test('a box blocks a line through it, and not one that stops short of it or passes by', () => {
  const box = { min: [-0.1, -0.1, -0.6], max: [0.1, 0.1, -0.4] };
  assert.ok(blocks([0, 0, 0.6], [0, 0, -1], box.min, box.max));
  assert.ok(!blocks([0, 0, 0.6], [0, 0, -0.3], box.min, box.max));
  assert.ok(!blocks([0.2, 0, 0.6], [0.2, 0, -1], box.min, box.max));
  assert.ok(!blocks([0, 0.3, 0.6], [0, 0.3, -1], box.min, box.max));
});

test('the eye sees through the picture and not past its edges', () => {
  assert.ok(sees([0, 0, 0.6], [0, 0, -1], W, H, []));
  // (Off to the right, deep behind: past the picture's edge from straight in front, and in
  // view once the eye goes left.)
  assert.ok(!sees([0, 0, 0.6], [0.7, 0, -0.5], W, H, []));
  assert.ok(sees([-0.3, 0, 0.6], [0.7, 0, -0.5], W, H, []));
});

test('coming in close shows more of the room beyond the edges', () => {
  const p = [0.6, 0, -0.4];
  assert.ok(!sees([0, 0, 0.6], p, W, H, []));
  assert.ok(sees([0, 0, 0.25], p, W, H, []));
});

test('a point in front of the glass is seen where its line from the eye crosses the picture', () => {
  assert.ok(sees([0, 0, 0.6], [0.1, 0.05, 0.3], W, H, []));
  // (In front, but its line crosses the glass past the picture's edge, and on the glass past it.)
  assert.ok(!sees([0, 0, 0.6], [0.5, 0, 0.3], W, H, []));
  assert.ok(!sees([0, 0, 0.6], [5, 0, 0], W, H, []));
  assert.ok(!sees([0, 0, 0.6], [0, 0, 0.7], W, H, []));
});

test('a box in the way hides what is behind it', () => {
  const box = { min: [-0.05, -0.05, -0.3], max: [0.05, 0.05, -0.2] };
  assert.ok(!sees([0, 0, 0.6], [0, 0, -0.5], W, H, [box]));
  assert.ok(sees([0.3, 0, 0.6], [0, 0, -0.5], W, H, [box]));
});
