// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The demo's yard (demo/world.js): the player against its boxes, the gun's ray, and the targets.
//
//     node --test scripts/demo-world.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { BOXES, EYE, HEIGHT, RADIUS, TARGET_BODY, TARGET_HEAD, TARGET_HEIGHT, castRay, eyeOf, floorAt, knockDown, movePlayer, moveTargets, newPlayer, newTargets } from '../demo/world.js';

const still = { forward: 0, right: 0, yaw: 0, sprint: false, crouch: false };
const FRAME = 1 / 60;

function walk(p, input, seconds, each) {
  for (let t = 0; t < seconds; t += FRAME) {
    movePlayer(p, { ...still, ...input }, FRAME);
    each?.(p);
  }
}

function at(x, y, z) {
  return { ...newPlayer(), x, y, z };
}

const inside = (x, y, z, b, margin = 0) => x > b.min[0] - margin && x < b.max[0] + margin && y > b.min[1] - margin && y < b.max[1] + margin && z > b.min[2] - margin && z < b.max[2] + margin;

test('the player starts on the ground, clear of every box', () => {
  const p = newPlayer();
  walk(p, {}, 0.5);
  assert.deepEqual([p.x, p.y, p.z, p.grounded], [0, 0, 16, true]);
});

test('a wall stops the player at its face', () => {
  // (Down a lane with nothing standing in it.)
  const p = at(-2, 0, 16);
  walk(p, { forward: 1, sprint: true }, 10);
  assert.ok(Math.abs(p.z - (-20 + RADIUS)) < 1e-9, `z ${p.z}`);
  assert.equal(p.x, -2);
  assert.equal(p.y, 0);
  // Along the wall the player slides.
  walk(p, { forward: 1, right: 1 }, 1);
  assert.ok(p.x > 0, `x ${p.x}`);
  assert.ok(Math.abs(p.z - (-20 + RADIUS)) < 1e-9, `z ${p.z}`);
});

test('the player turns with the aim: forward is down -z at yaw 0 and down -x a quarter turn to the left', () => {
  const p = newPlayer();
  walk(p, { forward: 1, yaw: Math.PI / 2 }, 1);
  assert.ok(p.x < -3 && Math.abs(p.z - 16) < 1e-9, `${p.x}, ${p.z}`);
  const q = newPlayer();
  walk(q, { right: 1 }, 1);
  assert.ok(q.x > 3 && Math.abs(q.z - 16) < 1e-9, `${q.x}, ${q.z}`);
});

test('two keys at once are no faster than one, and a stick pushed half way is half as fast', () => {
  const one = newPlayer(), two = newPlayer(), half = newPlayer();
  walk(one, { right: 1 }, 1);
  walk(two, { right: 1, forward: 1 }, 1);
  walk(half, { right: 0.5 }, 1);
  assert.ok(Math.abs(Math.hypot(two.x, two.z - 16) - one.x) < 1e-6);
  assert.ok(Math.abs(half.x - one.x / 2) < 0.05, `${half.x} against ${one.x}`);
});

test('the player walks up the steps onto the deck and back down without leaving the ground', () => {
  const p = at(5, 0, -14.5);
  walk(p, { right: 1 }, 2.5, (q) => assert.ok(q.grounded, `in the air at x ${q.x}`));
  assert.equal(p.y, 1.5);
  assert.ok(p.x > 10.5, `x ${p.x}`);
  walk(p, { right: -1 }, 2.5, (q) => assert.ok(q.grounded, `in the air at x ${q.x}`));
  assert.equal(p.y, 0);
  assert.ok(p.x < 6.5, `x ${p.x}`);
});

test('the eye rides a step smoothly: it never moves as far in a frame as the feet do', () => {
  const p = at(5, 0, -14.5);
  let last = eyeOf(p)[1], most = 0;
  walk(p, { right: 1 }, 2.5, (q) => {
    most = Math.max(most, Math.abs(eyeOf(q)[1] - last));
    last = eyeOf(q)[1];
  });
  assert.ok(most < 0.08, `the eye moved ${most} in a frame`);
  assert.ok(Math.abs(last - (1.5 + EYE)) < 0.01);
});

test('a crate a metre high is jumped onto, not walked onto', () => {
  const p = at(3, 0, 12.5);
  walk(p, { right: 1 }, 1);
  assert.ok(Math.abs(p.x - (5 - RADIUS)) < 1e-9 && p.y === 0, `${p.x}, ${p.y}`);
  p.jumpWanted = 0.12;
  walk(p, { right: 1 }, 0.5);
  walk(p, {}, 0.5);
  assert.equal(p.y, 1);
  assert.ok(p.grounded && p.x > 5 && p.x < 6.3, `x ${p.x}`);
});

test('a jump rises a little over a metre and comes back to the ground', () => {
  const p = newPlayer();
  let top = 0;
  p.jumpWanted = 0.12;
  walk(p, {}, 1, (q) => (top = Math.max(top, q.y)));
  assert.ok(top > 1.05 && top < 1.25, `rose ${top}`);
  assert.deepEqual([p.y, p.vy, p.grounded], [0, 0, true]);
});

test('walking off a crate is a fall, and it lands on the ground', () => {
  const p = at(5.5, 1, 12.5);
  let fell = false;
  walk(p, { right: 1 }, 1, (q) => (fell ||= !q.grounded));
  assert.ok(fell);
  assert.deepEqual([p.y, p.grounded], [0, true]);
});

test('however the player runs and jumps they stay in the yard, on something, and out of every box', () => {
  const p = newPlayer();
  let seed = 7;
  const random = () => ((seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) / 4294967296);
  let input = still;
  for (let i = 0; i < 60 * 240; i++) {
    if (i % 45 === 0) {
      input = { forward: Math.round(random() * 2) - 1, right: Math.round(random() * 2) - 1, yaw: random() * 2 * Math.PI, sprint: random() < 0.5, crouch: random() < 0.2 };
      if (random() < 0.6) p.jumpWanted = 0.12;
    }
    // (A frame as long as the page lets one be now and then.)
    movePlayer(p, input, i % 97 === 0 ? 0.1 : FRAME);
    assert.ok(Math.abs(p.x) <= 20 - RADIUS + 1e-9 && Math.abs(p.z) <= 20 - RADIUS + 1e-9 && p.y >= 0 && p.y < 5, `left the yard: ${p.x}, ${p.y}, ${p.z}`);
    for (const b of BOXES) {
      const sunk = Math.min(p.x + RADIUS - b.min[0], b.max[0] - (p.x - RADIUS), p.y + HEIGHT - b.min[1], b.max[1] - p.y, p.z + RADIUS - b.min[2], b.max[2] - (p.z - RADIUS));
      assert.ok(sunk < 1e-5, `${sunk} inside the box at ${b.min}: ${p.x}, ${p.y}, ${p.z}`);
    }
    if (p.grounded) assert.equal(p.y, floorAt(p.x, p.z, p.y));
  }
});

test('the ray lands on the ground, a wall and a crate, and names the face it struck', () => {
  const eye = eyeOf(newPlayer());
  const down = castRay(eye, [0, -1, 0], [], 300);
  assert.ok(Math.abs(down.distance - EYE) < 1e-9);
  assert.deepEqual(down.normal, [0, 1, 0]);
  const north = castRay(eye, [0, 0, -1], [], 300);
  assert.ok(Math.abs(north.distance - 36) < 1e-9);
  assert.deepEqual(north.normal, [0, 0, 1]);
  // The crate east of the start, from its west.
  const crate = castRay([0, 0.5, 12.5], [1, 0, 0], [], 300);
  assert.ok(Math.abs(crate.distance - 5) < 1e-9);
  assert.deepEqual(crate.normal, [-1, 0, 0]);
  const sky = castRay(eye, [0, 1, 0], [], 300);
  assert.deepEqual([sky.distance, sky.normal, sky.target], [300, null, null]);
});

test('the ray knocks a target down, passes it while it is down, and strikes it again once it is up', () => {
  const targets = newTargets(), t = targets[2];
  const from = [t.x, t.y + TARGET_HEIGHT, t.z + 6], along = [0, 0, -1];
  assert.equal(castRay(from, along, targets, 300).target, t);
  // The body is wider than the head, and beside the head there is nothing.
  const strikes = (dx, height) => castRay([t.x + dx, t.y + height, from[2]], along, [t], 300).target === t;
  assert.ok(strikes(TARGET_BODY.half - 0.01, TARGET_HEIGHT) && !strikes(TARGET_BODY.half + 0.01, TARGET_HEIGHT));
  const brow = (TARGET_HEAD.bottom + TARGET_HEAD.top) / 2;
  assert.ok(strikes(0, brow) && !strikes(TARGET_HEAD.half + 0.01, brow) && !strikes(0, TARGET_HEAD.top + 0.01));
  knockDown(t, 0);
  moveTargets(targets, 0.1, 0.1);
  assert.ok(t.fallen > 0);
  assert.notEqual(castRay(from, along, targets, 300).target, t);
  for (let time = 0.1; time < 5; time += FRAME) moveTargets(targets, time, FRAME);
  assert.equal(t.fallen, 0);
  assert.equal(castRay(from, along, targets, 300).target, t);
});

test('a target is struck from behind as well, and not through a wall', () => {
  const targets = newTargets(), hidden = targets[6];
  assert.equal(castRay([hidden.x + 5, hidden.y + TARGET_HEIGHT, hidden.z], [-1, 0, 0], targets, 300).target, hidden);
  // From the start, the wall it stands behind is in the way.
  const eye = eyeOf(newPlayer()), to = [hidden.x - eye[0], hidden.y + TARGET_HEIGHT - eye[1], hidden.z - eye[2]], far = Math.hypot(...to);
  const hit = castRay(eye, to.map((v) => v / far), targets, 300);
  assert.equal(hit.target, null);
  assert.ok(hit.distance < far);
});

test('every target stands on something and stays clear of the boxes wherever it slides', () => {
  const targets = newTargets();
  for (let time = 0; time < 20; time += 0.05) {
    moveTargets(targets, time, 0.05);
    for (const t of targets) {
      for (const b of BOXES) assert.ok(!inside(t.x, t.y + TARGET_HEIGHT, t.z, b, TARGET_BODY.half), `the target at ${t.home} is in the box at ${b.min}`);
      assert.ok(BOXES.some((b) => b.max[1] === t.y && t.x > b.min[0] && t.x < b.max[0] && t.z > b.min[2] && t.z < b.max[2]), `the target at ${t.home} stands on nothing`);
    }
  }
});
