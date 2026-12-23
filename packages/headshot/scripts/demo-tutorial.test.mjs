// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The demo's tutorial (demo/tutorial.js): that its places work in the yard as the steps say, and
// that the steps follow each other on what the page reports.
//
//     node --test scripts/demo-tutorial.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { splitLean } from '../demo/ads.js';
import { GUN_DROP, GUN_SIDE, SIGHTS_DROP } from '../demo/gun.js';
import { barrelFrom, gunOn, LIGHT_ANGLE, lessonText, lightAt, seen, startLesson, STEPS, updateLesson } from '../demo/tutorial.js';
import { castRay, eyeOf, knockDown, newPlayer, TARGET_BODY, TARGET_HEAD, TARGET_HEIGHT } from '../demo/world.js';

const DEG = Math.PI / 180;
const FRAME = 1 / 60;
const forward = (yaw, pitch) => [-Math.sin(yaw) * Math.cos(pitch), Math.sin(pitch), -Math.cos(yaw) * Math.cos(pitch)];
const unit = (a) => a.map((v) => v / Math.hypot(...a));
const centreOf = (t) => [t.x, t.y + TARGET_HEIGHT, t.z];

function begin(centred = true) {
  const player = newPlayer(), aim = { yaw: 1, pitch: 0.3 };
  return { player, aim, lesson: startLesson(player, aim, centred) };
}

// The page's facts for a head turned by `turn` from the aim and leaned by `lean` metres
// along x, with the gun at the hip.
function facts({ player, aim }, { turn = 0, lean = 0, centred = true } = {}) {
  const eye = eyeOf(player);
  return {
    centred,
    eye: [eye[0] + lean, eye[1], eye[2]],
    look: forward(aim.yaw + turn, aim.pitch),
    from: barrelFrom(eye, aim, GUN_SIDE, GUN_DROP),
    gun: forward(aim.yaw, aim.pitch),
  };
}

function hold(s, seconds, each) {
  for (let t = 0; t < seconds; t += FRAME) if (updateLesson(s.lesson, facts(s, each), s.player, s.aim, FRAME)) return true;
  return false;
}

test('it waits for the centre, and starts on the left light when the head is already centred', () => {
  const s = begin(false);
  assert.equal(s.lesson.step, 'centre');
  assert.equal(hold(s, 1, { centred: false }), false);
  assert.equal(hold(s, FRAME, { centred: true }), true);
  assert.equal(s.lesson.step, 'left');
  assert.equal(begin().lesson.step, 'left');
});

test('the gun starts on the lane target, in clear view with nothing between', () => {
  const s = begin(), t = s.lesson.targets[0], eye = eyeOf(s.player), from = barrelFrom(eye, s.aim, GUN_SIDE, GUN_DROP);
  assert.ok(gunOn(s.lesson, from, forward(s.aim.yaw, s.aim.pitch)));
  const hit = castRay(from, forward(s.aim.yaw, s.aim.pitch), [t], 300);
  assert.equal(hit.target, t);
  const lands = from.map((v, k) => v + forward(s.aim.yaw, s.aim.pitch)[k] * hit.distance);
  assert.ok(Math.hypot(...lands.map((v, k) => v - centreOf(t)[k])) < 1e-6, 'the barrel points at the middle of the target');
  for (const dy of [TARGET_BODY.bottom - TARGET_HEIGHT, TARGET_HEAD.top - TARGET_HEIGHT]) {
    const to = [t.x - eye[0], t.y + TARGET_HEIGHT + dy - eye[1], t.z - eye[2]];
    assert.ok(castRay(eye, unit(to), [], 300).distance > Math.hypot(...to), `the target ${dy} m from its middle`);
  }
});

test('each light is the set angle either side of the lane, in clear view from the eye', () => {
  const s = begin(), eye = eyeOf(s.player);
  for (const side of [-1, 1]) {
    const to = lightAt(side, s.player).map((v, k) => v - eye[k]);
    assert.ok(Math.abs(Math.atan2(-to[0], -to[2]) + side * LIGHT_ANGLE) < 1e-9);
    assert.ok(castRay(eye, unit(to), [], 300).distance > Math.hypot(...to));
  }
});

test('a head turned to each light with the gun left alone takes the lesson to the fire step', () => {
  const s = begin();
  assert.equal(hold(s, 2, { turn: 5 * DEG }), false, 'a glance short of the light does not count');
  assert.equal(hold(s, 1, { turn: LIGHT_ANGLE }), true);
  assert.equal(s.lesson.step, 'right');
  assert.equal(hold(s, 1, { turn: -LIGHT_ANGLE }), true);
  assert.equal(s.lesson.step, 'fire');
});

test('the fire step wants a hit from after it began', () => {
  const s = begin();
  knockDown(s.lesson.targets[0], 1);
  hold(s, 1, { turn: LIGHT_ANGLE });
  hold(s, 1, { turn: -LIGHT_ANGLE });
  assert.equal(s.lesson.step, 'fire');
  assert.equal(hold(s, 1), false);
  knockDown(s.lesson.targets[0], 5);
  assert.equal(hold(s, FRAME), true);
  assert.equal(s.lesson.step, 'peek');
});

test('looking at a light does not count while the gun is off the target', () => {
  const s = begin();
  s.aim.yaw += 5 * DEG;
  assert.equal(hold(s, 2, { turn: LIGHT_ANGLE - 5 * DEG }), false);
  assert.match(lessonText(s.lesson, false, true), /back onto the target/);
});

function toCorner(s) {
  s.lesson.step = 'fire';
  knockDown(s.lesson.targets[0], 1);
  assert.equal(hold(s, FRAME), true);
  assert.equal(s.lesson.step, 'peek');
}

test('behind the container the target is hidden, and a lean of 10 cm to the left shows it', () => {
  const s = begin();
  toCorner(s);
  const eye = eyeOf(s.player);
  assert.equal(seen(s.lesson, eye), false);
  assert.equal(seen(s.lesson, [eye[0] - 0.05, eye[1], eye[2]]), false, 'nor a little way');
  assert.equal(seen(s.lesson, [eye[0] + 0.1, eye[1], eye[2]]), false, 'nor to the right');
  assert.equal(seen(s.lesson, [eye[0] - 0.1, eye[1], eye[2]]), true);
  assert.equal(hold(s, 1, { lean: -0.1 }), true);
  assert.equal(s.lesson.step, 'sights');
});

test('leaned out at the hip the round hits the container, and with the sights up it hits the target', () => {
  const s = begin();
  toCorner(s);
  const t = s.lesson.targets[0], eye = eyeOf(s.player), aimForward = forward(s.aim.yaw, s.aim.pitch);
  // (A head leaned 15 cm, which the sights' zoom scales by two thirds.)
  const shoot = (sightsUp, leaned) => {
    const { rig } = splitLean([leaned, 0, 0], aimForward, sightsUp, 0.4);
    const from = barrelFrom(eye.map((v, k) => v + rig[k]), s.aim, sightsUp ? 0 : GUN_SIDE, sightsUp ? SIGHTS_DROP : GUN_DROP);
    return castRay(from, aimForward, [t], 300);
  };
  for (const [sightsUp, leaned, what] of [[0, -0.1, 'leaned at the hip'], [1, 0, 'through the sights unleaned']]) {
    const hit = shoot(sightsUp, leaned);
    assert.equal(hit.target, null, what);
    assert.ok(hit.normal && hit.distance < 1.5, `${what}: the container in front, ${hit.distance} m away`);
  }
  assert.equal(shoot(1, -0.1).target, t);
});

test('a hit on the hidden target ends the lesson', () => {
  const s = begin();
  toCorner(s);
  hold(s, 1, { lean: -0.1 });
  knockDown(s.lesson.targets[0], 9);
  assert.equal(hold(s, FRAME), true);
  assert.equal(s.lesson.step, 'free');
});

test('a hit from the sights before the peek step is done skips the sights step', () => {
  const s = begin();
  toCorner(s);
  knockDown(s.lesson.targets[0], 9);
  assert.equal(hold(s, FRAME), true);
  assert.equal(s.lesson.step, 'free');
});

test('every step after the centre has words for a mouse and for a finger', () => {
  const s = begin();
  for (const step of STEPS.slice(1)) {
    s.lesson.step = step;
    for (const touch of [false, true]) assert.ok(lessonText(s.lesson, touch, false).length > 0, `${step}, touch ${touch}`);
  }
});
