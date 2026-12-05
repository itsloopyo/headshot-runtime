// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The RC racing's table (demo/racing-world.js): the circuit, what stands on the table, the car
// and how it drives, the laps, and what the eye sees of it all.
//
//     node --test scripts/demo-racing.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { OPENING } from '../demo/offaxis.js';
import { autopilot, BOOKS, CAR, drive, nearest, newCar, newRace, onScreen, race, ROUND, SAMPLES, seesOnTable, TABLE, TRACK, TRACK_WIDTH } from '../demo/racing-world.js';

const STEP = 1 / 120;
const RESTS = [0.55, 0.7, 0.9, 1.1];
const point = (i) => [TRACK.points[i][0], 0.005, TRACK.points[i][1]];

test('the circuit is closed, evenly sampled, and bends no tighter than the car can follow', () => {
  const steps = TRACK.points.map((p, i) => Math.hypot(...[0, 1].map((k) => TRACK.points[(i + 1) % SAMPLES][k] - p[k])));
  const each = TRACK.length / SAMPLES;
  for (const s of steps) assert.ok(Math.abs(s - each) < each * 0.05, `a step of ${s} against ${each}`);
  // (At its top speed the car turns no tighter than about 10 cm.)
  assert.ok(1 / Math.max(...TRACK.bend) > 0.1, `a bend of radius ${1 / Math.max(...TRACK.bend)} m`);
});

test('no part of the circuit runs close beside another part', () => {
  for (let i = 0; i < SAMPLES; i++) {
    for (let j = i + 60; j < SAMPLES - 60 + i; j++) {
      const a = TRACK.points[i], b = TRACK.points[j % SAMPLES];
      assert.ok(Math.hypot(a[0] - b[0], a[1] - b[1]) > TRACK_WIDTH + 0.1, `${i} and ${j % SAMPLES}`);
    }
  }
});

test('the circuit and its kerbs are on the table', () => {
  for (const [x, z] of TRACK.points) assert.ok(Math.abs(x) + TRACK_WIDTH < TABLE.halfWidth && Math.abs(z) + TRACK_WIDTH < TABLE.halfDepth);
});

test('what stands on the table stands off the track, all but the book laid across it', () => {
  for (const o of ROUND) assert.ok(nearest(o.x, o.z).distance > TRACK_WIDTH / 2 + o.radius + 0.01, o.name);
  for (const b of BOOKS.filter((b) => !b.over)) {
    for (const [x, z] of TRACK.points) {
      const dx = Math.max(b.min[0] - x, 0, x - b.max[0]), dz = Math.max(b.min[2] - z, 0, z - b.max[2]);
      assert.ok(Math.hypot(dx, dz) > TRACK_WIDTH / 2 + 0.005);
    }
  }
});

test('the whole circuit is in view through the screen from any rest', () => {
  for (const ez of RESTS) {
    for (let i = 0; i < SAMPLES; i++) {
      const p = onScreen(point(i)), s = ez / (ez - p[2]);
      assert.ok(Math.abs(p[0] * s) < OPENING.halfWidth && Math.abs(p[1] * s) < OPENING.halfHeight, `sample ${i} from ${ez}`);
    }
  }
});

test('the flask hides some of the circuit from a head held still, and rising shows it', () => {
  const rest = [0, 0, 0.6], hidden = [];
  for (let i = 0; i < SAMPLES; i++) if (!seesOnTable(rest, point(i))) hidden.push(i);
  const flask = ROUND.find((o) => o.name === 'flask');
  const behindFlask = hidden.filter((i) => Math.abs(TRACK.points[i][0] - flask.x) < 0.15);
  assert.ok(behindFlask.length >= 5, `${behindFlask.length} samples behind the flask`);
  for (const i of behindFlask) assert.ok(seesOnTable([0, 0.08, 0.6], point(i)), `sample ${i}`);
});

test('the bridge hides the car under it from above, and the car drives under it', () => {
  const across = BOOKS.find((b) => b.over), mid = [(across.min[0] + across.max[0]) / 2, 0.01, (across.min[2] + across.max[2]) / 2];
  assert.ok(!seesOnTable([0, 0, 0.6], mid));
  const car = newCar();
  for (const [k, v] of Object.entries({ x: mid[0], z: across.max[2] + 0.02, heading: -Math.PI / 2, speed: 0.3 })) car[k] = v;
  car.index = nearest(car.x, car.z).index;
  for (let t = 0; t < 0.4; t += STEP) drive(car, { throttle: 1, steer: 0 }, STEP);
  assert.ok(car.z < across.min[2], `stopped at z ${car.z}`);
  assert.equal(car.bump, 0);
});

test('full throttle on the track reaches its top speed, and off it the table holds it back', () => {
  const car = newCar();
  for (let t = 0; t < 0.6; t += STEP) drive(car, { throttle: 1, steer: 0 }, STEP);
  assert.ok(car.onTrack && car.speed > 0.55, `${car.speed}`);
  const off = newCar();
  Object.assign(off, { x: 0, z: 0.31, heading: 0, index: nearest(0, 0.31).index });
  for (let t = 0; t < 1; t += STEP) drive(off, { throttle: 1, steer: 0 }, STEP);
  assert.ok(!off.onTrack && off.speed <= 0.23, `${off.speed}`);
});

test('braking stops the car and then backs it up', () => {
  const car = newCar();
  car.speed = 0.5;
  let stoppedAt = null;
  for (let t = 0; t < 1; t += STEP) {
    drive(car, { throttle: -1, steer: 0 }, STEP);
    if (stoppedAt === null && car.speed <= 0) stoppedAt = t;
  }
  assert.ok(stoppedAt < 0.3, `${stoppedAt}`);
  assert.ok(car.speed < -0.1);
});

test('steering right turns the car to its right', () => {
  const car = newCar();
  Object.assign(car, { heading: 0, speed: 0.3 });
  for (let t = 0; t < 0.2; t += STEP) drive(car, { throttle: 0, steer: 1 }, STEP);
  // (Heading along +x with y up, the car's right is +z.)
  assert.ok(car.heading > 0.1 && car.z > newCar().z);
});

test('the car stays on the table and out of what stands on it', () => {
  const edge = newCar();
  Object.assign(edge, { x: 0, z: 0.3, heading: Math.PI / 2, speed: 0.6 });
  for (let t = 0; t < 1; t += STEP) drive(edge, { throttle: 1, steer: 0 }, STEP);
  assert.ok(edge.z <= TABLE.halfDepth - CAR.radius + 1e-9);
  const flask = ROUND.find((o) => o.name === 'flask'), into = newCar();
  Object.assign(into, { x: flask.x - 0.12, z: flask.z, heading: 0, speed: 0.5 });
  into.index = nearest(into.x, into.z).index;
  for (let t = 0; t < 1; t += STEP) {
    drive(into, { throttle: 1, steer: 0 }, STEP);
    assert.ok(Math.hypot(into.x - flask.x, into.z - flask.z) >= flask.radius + CAR.radius - 1e-9);
  }
});

test('the autopilot laps without leaving the track, and each lap is counted and timed', () => {
  const car = newCar(), state = newRace(), laps = [];
  let off = 0, t = 0;
  for (; t < 30 && laps.length < 3; t += STEP) {
    drive(car, autopilot(car), STEP);
    if (!car.onTrack) off++;
    const lap = race(state, car, t);
    if (lap !== null) laps.push(lap);
  }
  assert.equal(off, 0);
  assert.equal(laps.length, 3);
  assert.equal(state.laps, 3);
  for (const lap of laps) assert.ok(lap > 3 && lap < 8, `a lap of ${lap} s`);
  assert.equal(state.best, Math.min(...laps));
});

test('the line does not count without the checkpoints in order, so turning back over it is no lap', () => {
  const state = newRace(), at = (index) => ({ index });
  race(state, at(SAMPLES - 1), 0);
  assert.equal(race(state, at(0), 1), null);
  assert.ok(state.started);
  // Back over the line and forward again.
  race(state, at(SAMPLES - 2), 2);
  assert.equal(race(state, at(1), 3), null);
  // A short cut past the half way mark only.
  race(state, at(SAMPLES / 2 + 1), 4);
  assert.equal(race(state, at(0), 5), null);
  assert.equal(state.laps, 0);
  // All the way round.
  for (const i of [SAMPLES / 4 + 1, SAMPLES / 2 + 1, (3 * SAMPLES) / 4 + 1]) race(state, at(i), 6);
  assert.equal(race(state, at(0), 9), 8);
  assert.equal(state.laps, 1);
});

test('the car knows where on the track it is after a cut across the infield', () => {
  const car = newCar(), [x, z] = TRACK.points[230];
  Object.assign(car, { x, z, index: 30, speed: 0 });
  drive(car, { throttle: 0, steer: 0 }, STEP);
  assert.equal(car.index, 230);
  assert.ok(car.onTrack);
});

test('a car dead on the middle of a round thing is put out beside it', () => {
  const flask = ROUND.find((o) => o.name === 'flask'), car = newCar();
  Object.assign(car, { x: flask.x, z: flask.z, speed: 0 });
  drive(car, { throttle: 0, steer: 0 }, STEP);
  assert.ok(Number.isFinite(car.x) && Number.isFinite(car.z));
  assert.ok(Math.hypot(car.x - flask.x, car.z - flask.z) >= flask.radius + CAR.radius - 1e-9);
});

test('ducking looks in under the bridge', () => {
  const across = BOOKS.find((b) => b.over), mid = [(across.min[0] + across.max[0]) / 2, 0.01, (across.min[2] + across.max[2]) / 2];
  assert.ok(seesOnTable([0, -0.1, 0.6], mid));
});
