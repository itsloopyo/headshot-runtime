// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The tutorial: a few steps that show the head looking while the gun stays put, then free play.
// The player stands still with the gun already on a target and turns their head to a light on
// each side, then fires without having moved the gun. Then they stand behind a wall, lean to see
// round it, and find that the round only clears the wall with the sights up. Nothing here
// touches the page, so Node can test it (scripts/demo-tutorial.test.mjs).

import { GUN_DROP, GUN_SIDE, SIGHTS_DROP } from './render.js';
import { castRay, eyeOf, TARGET_HEIGHT, target } from './world.js';

const DEG = Math.PI / 180;

// Where the player stands for the first steps, and the target down the lane in front of them,
// with nothing between.
export const LANE_SPOT = { x: -2.5, z: 16 };
export const LANE_TARGET = [-2.5, 0, 4];
// The lights, this far either side of the lane. A head turned much further than this can no
// longer see the screen, and the view turns one to one with the head.
export const LIGHT_ANGLE = 18 * DEG;
const LIGHT_DISTANCE = 12;
// Behind the west end of the violet wall (x 2 to 8, z 2 to 3), 14 cm inside its edge: a lean of
// 8 cm to the left shows the hidden target. With the sights up the zoom scales a lean by two
// thirds, so the round clears the wall from a lean of about 12 cm.
export const CORNER_SPOT = { x: 2.14, z: 3.5 };
export const HIDDEN_TARGET = [0.5, 0, -9];

// How close the view must come to a light to have looked at it, how close the gun must stay to
// the target to count as on it, and how long each must hold.
// (The disc is about 1.9 degrees across its radius from the lane spot.)
const LOOKED = 7 * DEG, ON_TARGET = 1.5 * DEG, HOLD = 0.3;

export const STEPS = ['centre', 'left', 'right', 'fire', 'peek', 'sights', 'free'];

const sub = (a, b) => a.map((v, k) => v - b[k]);
const unit = (a) => {
  const n = Math.hypot(...a);
  return a.map((v) => v / n);
};
const angle = (a, b) => Math.acos(Math.min(1, Math.max(-1, a[0] * b[0] + a[1] * b[1] + a[2] * b[2])));
const centreOf = (t) => [t.x, t.y + TARGET_HEIGHT, t.z];

// The aim that points from `from` at `to`, as the demo's aim holds it.
export function aimAt(from, to) {
  const d = sub(to, from);
  return { yaw: Math.atan2(-d[0], -d[2]), pitch: Math.atan2(d[1], Math.hypot(d[0], d[2])) };
}

// Where the barrel's line starts for a gun held `side` right of `eye` and `drop` above it, on
// the axes of `aim` (the round flies from here along the aim).
export function barrelFrom(eye, aim, side, drop) {
  const cy = Math.cos(aim.yaw), sy = Math.sin(aim.yaw), cp = Math.cos(aim.pitch), sp = Math.sin(aim.pitch);
  const right = [cy, 0, -sy], up = [sy * sp, cp, cy * sp];
  return eye.map((v, k) => v + right[k] * side + up[k] * drop);
}

// The aim that puts the barrel of a gun held so on `to`. (Where the barrel starts turns with
// the aim, so it is found by going round a few times; each time takes it far closer.)
export function aimGun(eye, to, side, drop) {
  let aim = aimAt(eye, to);
  for (let i = 0; i < 4; i++) aim = aimAt(barrelFrom(eye, aim, side, drop), to);
  return aim;
}

// Where the light on `side` (-1 left, 1 right) is, at eye height from the lane spot.
export function lightAt(side, player) {
  const eye = eyeOf(player);
  return [eye[0] + Math.sin(LIGHT_ANGLE) * LIGHT_DISTANCE * side, eye[1], eye[2] - Math.cos(LIGHT_ANGLE) * LIGHT_DISTANCE];
}

// A new tutorial, from the step that waits for the centre (or the one after, if the head is
// already centred). It moves the player and the aim and gives the targets to play with.
export function startLesson(player, aim, centred) {
  const lesson = { step: centred ? 'left' : 'centre', at: '', held: 0, hitAt: 0, targets: [], lights: [] };
  enter(lesson, player, aim);
  return lesson;
}

function place(player, spot) {
  Object.assign(player, { x: spot.x, y: 0, z: spot.z, vx: 0, vy: 0, vz: 0, grounded: true, crouch: 0, jumpWanted: 0, stepped: 0 });
}

function enter(lesson, player, aim) {
  lesson.held = 0;
  const step = lesson.step;
  if (step === 'centre' || step === 'left' || step === 'right' || step === 'fire') {
    if (lesson.at !== 'lane') {
      lesson.at = 'lane';
      place(player, LANE_SPOT);
      lesson.targets = [target(...LANE_TARGET, 0)];
      Object.assign(aim, aimGun(eyeOf(player), centreOf(lesson.targets[0]), GUN_SIDE, GUN_DROP));
    }
    lesson.lights = step === 'left' ? [lightAt(-1, player)] : step === 'right' ? [lightAt(1, player)] : [];
  } else if (step === 'peek') {
    lesson.at = 'corner';
    place(player, CORNER_SPOT);
    const eye = eyeOf(player), [x, , z] = HIDDEN_TARGET;
    const t = target(...HIDDEN_TARGET, Math.atan2(eye[0] - x, eye[2] - z));
    lesson.targets = [t];
    lesson.lights = [];
    // (Aimed through the sights, which this step is about. From the hip the barrel's line is
    // further right, into the wall.)
    Object.assign(aim, aimGun(eye, centreOf(t), 0, SIGHTS_DROP));
  }
  // A step that wants a hit wants one from after it began.
  lesson.hitAt = lesson.targets[0].hitAt;
}

// Whether the gun points at the lesson's target from where the round leaves (barrelFrom).
export function gunOn(lesson, from, gun) {
  return angle(gun, unit(sub(centreOf(lesson.targets[0]), from))) < ON_TARGET;
}

// Whether an eye at `eye` can see the middle of the lesson's target.
export function seen(lesson, eye) {
  const t = lesson.targets[0], to = sub(centreOf(t), eye);
  return castRay(eye, unit(to), [t], Math.hypot(...to) + 1).target === t;
}

// Moves the lesson on by `dt` seconds. `facts` is what the page knows this frame: `centred`,
// the eye the picture is drawn from (`eye`) and the unit vector it looks along (`look`), where
// the round leaves from (`from`) and the gun's unit vector (`gun`). Returns true when the
// step changed.
export function updateLesson(lesson, facts, player, aim, dt) {
  const step = lesson.step;
  let done = false;
  if (step === 'centre') done = facts.centred;
  else if (step === 'left' || step === 'right') {
    const looked = angle(facts.look, unit(sub(lesson.lights[0], facts.eye))) < LOOKED;
    lesson.held = looked && gunOn(lesson, facts.from, facts.gun) ? lesson.held + dt : 0;
    done = lesson.held >= HOLD;
  } else if (step === 'fire' || step === 'sights') done = lesson.targets[0].hitAt !== lesson.hitAt;
  else if (step === 'peek') {
    lesson.held = seen(lesson, facts.eye) ? lesson.held + dt : 0;
    done = lesson.held >= HOLD;
    // (Struck already, from the sights, the step after is done too.)
    if (lesson.targets[0].hitAt !== lesson.hitAt) {
      lesson.step = 'free';
      return true;
    }
  }
  if (!done) return false;
  lesson.step = STEPS[STEPS.indexOf(step) + 1];
  enter(lesson, player, aim);
  return true;
}

// What the lesson says to do now. `touch` is play by finger, `gunAway` whether the gun has
// left the target in a step that wants it kept there.
export function lessonText(lesson, touch, gunAway) {
  switch (lesson.step) {
    case 'left':
    case 'right':
      if (gunAway) return touch ? 'Drag the crosshair back onto the target first.' : 'Put the crosshair back on the target with the mouse first.';
      return lesson.step === 'left'
        ? `Turn your head to look at the light on the left. ${touch ? 'Leave the aim alone' : "Don't touch the mouse"}: the gun stays on the target.`
        : 'Now look at the light on the right.';
    case 'fire':
      return `${touch ? 'Fire!' : 'Click to fire!'} The gun is still on the target.`;
    case 'peek':
      return 'Lean left to look round the wall.';
    case 'sights':
      return touch
        ? 'At the hip the gun is still behind the wall. Press Sights, lean out and fire: the gun comes with you.'
        : 'At the hip the gun is still behind the wall. Press the right button, lean out and fire: the gun comes with you.';
    case 'free':
      return touch ? 'That was the tutorial. Walk with your left thumb and knock the targets down.' : 'That was the tutorial. Walk with W A S D and knock the targets down.';
  }
  return '';
}
