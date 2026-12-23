// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The mountain drive (demo/driving-world.js): the road, the car on it and the laps.
//
//     node --test scripts/demo-driving.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { autopilot, byRoad, CAR, drive, EDGE, groundAt, newCar, newRace, placeCar, race, ROAD, ROAD_WIDTH, SAMPLES } from '../demo/driving-world.js';

const STEP = 1 / 120;
function run(car, input, seconds, each) {
  for (let t = 0; t < seconds; t += STEP) {
    drive(car, typeof input === 'function' ? input(car) : input, STEP);
    each?.(car, t);
  }
}

test('the road meets itself, with the same step between its points all the way', () => {
  for (let i = 0; i < SAMPLES; i++) {
    const a = ROAD.points[i], b = ROAD.points[(i + 1) % SAMPLES], d = Math.hypot(b[0] - a[0], b[2] - a[2]);
    assert.ok(Math.abs(d - ROAD.step) < 0.02, `${d} after ${i}`);
    assert.ok(Math.abs(ROAD.bend[i]) < 1 / 25, `too tight at ${i}`);
    assert.ok(Math.abs(ROAD.climb[i]) < 0.15, `too steep at ${i}`);
  }
});

test('the ground under the road is level with it, rises on one side and falls on the other', () => {
  for (let i = 0; i < SAMPLES; i += 50) {
    const [x, y, z] = ROAD.points[i], [ax, az] = ROAD.ahead[i], at = (off) => groundAt(x - az * off, z + ax * off);
    for (const off of [-ROAD_WIDTH / 2, 0, ROAD_WIDTH / 2]) assert.ok(Math.abs(at(off) - y) < 0.05, `${at(off)} for ${y} at ${i}`);
    assert.ok(at(20) > y + 2 && at(-40) < y, `at ${i}`);
  }
});

test('the car pulls away, brakes to a stop, and then backs up', () => {
  const car = newCar();
  run(car, { throttle: 1, steer: 0 }, 2);
  assert.ok(car.speed > 8 && car.speed < CAR.top, `${car.speed}`);
  let stopped = false;
  run(car, { throttle: -1, steer: 0 }, 3, (c) => (stopped ||= c.speed === 0));
  assert.ok(stopped);
  assert.ok(car.speed < 0 && car.speed > -9, `${car.speed}`);
});

test('left alone the car stands still, on the steepest part of the road as well', () => {
  const steepest = ROAD.climb.reduce((best, c, i) => (Math.abs(c) > Math.abs(ROAD.climb[best]) ? i : best), 0);
  for (const at of [4, steepest]) {
    const car = newCar(at), { x, z } = car;
    run(car, { throttle: 0, steer: 0 }, 5);
    assert.ok(Math.hypot(car.x - x, car.z - z) < 0.01, `rolled ${Math.hypot(car.x - x, car.z - z)} at ${at}`);
  }
});

test('steering right goes to the right', () => {
  const car = newCar(), [ax, az] = [Math.cos(car.heading), Math.sin(car.heading)], { x, z } = car;
  run(car, { throttle: 0.5, steer: 1 }, 1.2);
  assert.ok((car.z - z) * ax - (car.x - x) * az > 0.1);
});

test('however it is driven the car stays between the rail and the bank', () => {
  let seed = 3, input = null;
  const random = () => ((seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) / 4294967296);
  const car = newCar();
  run(car, () => input ?? { throttle: 1, steer: 0 }, 240, (c, t) => {
    if (Math.floor(t * 2) !== Math.floor((t + STEP) * 2)) input = { throttle: random() < 0.8 ? 1 : -1, steer: Math.round(random() * 2) - 1 };
    assert.ok(Math.abs(c.off) < EDGE + 0.05, `${c.off} off the middle at ${t} s`);
    assert.ok(Number.isFinite(c.speed) && Math.abs(c.speed) <= CAR.top + 5, `${c.speed}`);
  });
});

test('the autopilot goes round on its own side without touching anything, and the lap counts once', () => {
  const car = newCar(SAMPLES - 12), state = newRace(), laps = [];
  let time = 0;
  run(car, autopilot, 150, (c) => {
    time += STEP;
    const lap = race(state, c, time);
    if (lap !== null) laps.push(lap);
    assert.equal(c.scrape, 0);
    assert.ok(c.off > 0, `over the line at ${c.index}`);
  });
  assert.equal(laps.length, 1);
  assert.ok(laps[0] > 90 && laps[0] < 150, `${laps[0]}`);
});

test('back and forth over the line is no lap', () => {
  const car = newCar(), state = newRace();
  for (let i = 0; i < 6; i++) {
    for (const at of [SAMPLES - 3, 3]) {
      placeCar(car, at);
      assert.equal(race(state, car, i), null);
    }
  }
  assert.equal(state.laps, 0);
});

test('the wrong way round and back is no lap', () => {
  const car = newCar(SAMPLES - 5), state = newRace();
  const go = (from, to) => {
    for (let i = from; i !== to; i += Math.sign(to - from)) {
      car.index = ((i % SAMPLES) + SAMPLES) % SAMPLES;
      assert.equal(race(state, car, i), null);
    }
  };
  go(-5, 5);
  go(5, -900);
  go(-900, 20);
  assert.ok(state.started);
  assert.equal(state.laps, 0);
});

test('a place by the road is told by its side: + away from the lake', () => {
  const [x, , z] = ROAD.points[100], far = Math.hypot(x, z);
  assert.ok(byRoad(x * (1 + 3 / far), z * (1 + 3 / far), 100).off > 2);
  assert.ok(byRoad(x * (1 - 3 / far), z * (1 - 3 / far), 100).off < -2);
});
