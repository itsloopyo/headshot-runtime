// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The table behind the screen for the RC racing (racing.js): its circuit, what stands on the
// table, the car and how it drives, and the laps. Nothing here touches the page, so Node can
// test it (scripts/demo-racing.test.mjs).
//
// The table is laid out on its own axes, in metres: x right, y up off the top, z towards the
// viewer. TABLE_MATRIX tips it up towards the screen and sets it back behind the glass, in the
// OPENING's units, as the window's room is.

import { apply, at } from './scene.js';
import { blocks, OPENING } from './offaxis.js';

export const TABLE = { halfWidth: 0.52, halfDepth: 0.34 };
// The top tips back by TILT from facing straight up, so the eye looks down onto it.
const TILT = (50 * Math.PI) / 180;
export const TABLE_MATRIX = at(0, 0.02, -0.7, 0, TILT);

const sub = (a, b) => [a[0] - b[0], a[1] - b[1]];
const len = (a) => Math.hypot(a[0], a[1]);

// The circuit's middle line through these points, a closed Catmull-Rom curve, sampled evenly.
// It starts on the straight along the front and runs to the right.
const CONTROL = [
  [-0.22, 0.2], [0.1, 0.21], [0.31, 0.18], [0.4, 0.08], [0.4, -0.06], [0.33, -0.17], [0.18, -0.18], [0.08, -0.1],
  [-0.04, -0.08], [-0.14, -0.17], [-0.28, -0.22], [-0.4, -0.12], [-0.4, 0.06], [-0.34, 0.17],
];
export const TRACK_WIDTH = 0.075;
export const SAMPLES = 400;

function catmullRom(p0, p1, p2, p3, t) {
  const t2 = t * t, t3 = t2 * t;
  return [0, 1].map((k) => 0.5 * (2 * p1[k] + (-p0[k] + p2[k]) * t + (2 * p0[k] - 5 * p1[k] + 4 * p2[k] - p3[k]) * t2 + (-p0[k] + 3 * p1[k] - 3 * p2[k] + p3[k]) * t3));
}

function buildTrack() {
  const dense = [], n = CONTROL.length, STEPS = 60;
  for (let i = 0; i < n; i++) {
    for (let s = 0; s < STEPS; s++) dense.push(catmullRom(CONTROL[(i + n - 1) % n], CONTROL[i], CONTROL[(i + 1) % n], CONTROL[(i + 2) % n], s / STEPS));
  }
  // Even steps along it.
  const along = [0];
  for (let i = 1; i <= dense.length; i++) along.push(along[i - 1] + len(sub(dense[i % dense.length], dense[i - 1])));
  const length = along[dense.length], points = [];
  for (let i = 0, j = 0; i < SAMPLES; i++) {
    const want = (i / SAMPLES) * length;
    while (along[j + 1] < want) j++;
    const a = dense[j], b = dense[(j + 1) % dense.length], f = (want - along[j]) / (along[j + 1] - along[j]);
    points.push([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]);
  }
  // Each sample's direction, the unit normal to its left (towards -z when heading +x), and how
  // sharply it bends there (turn per metre).
  return {
    length,
    points,
    ahead: points.map((p, i) => {
      const d = sub(points[(i + 1) % SAMPLES], points[(i + SAMPLES - 1) % SAMPLES]), l = len(d);
      return [d[0] / l, d[1] / l];
    }),
    bend: points.map((p, i) => {
      const a = sub(p, points[(i + SAMPLES - 2) % SAMPLES]), b = sub(points[(i + 2) % SAMPLES], p);
      return Math.abs(Math.atan2(a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1])) / (len(a) + len(b));
    }),
  };
}
export const TRACK = buildTrack();

// The nearest sample of the middle line to (x, z), and how far it is.
export function nearest(x, z) {
  let best = 0, bestD = Infinity;
  for (let i = 0; i < SAMPLES; i++) {
    const p = TRACK.points[i], d = Math.hypot(p[0] - x, p[1] - z);
    if (d < bestD) [best, bestD] = [i, d];
  }
  return { index: best, distance: bestD };
}

const rgb = (r, g, b) => [r / 255, g / 255, b / 255];
// What stands on the table: round things { x, z, radius, height }, and books { min, max } as
// boxes on the table's axes. The bridge is a book laid across the track on two stacks, and the
// car drives under it.
export const ROUND = [
  { name: 'flask', x: -0.2, z: 0.03, radius: 0.034, height: 0.2, colour: rgb(255, 176, 60) },
  { name: 'mug', x: 0.12, z: 0.06, radius: 0.04, height: 0.085, colour: rgb(240, 232, 255) },
  { name: 'pencil pot', x: 0.47, z: -0.2, radius: 0.032, height: 0.12, colour: rgb(80, 220, 255) },
  { name: 'plant', x: -0.47, z: 0.25, radius: 0.04, height: 0.06, colour: rgb(230, 70, 200) },
];
// The bridge stands where the track runs down the right-hand bend, about along z: two stacks of
// books either side and one laid across them.
const BRIDGE_AT = 132;
function bridge() {
  const [x, z] = TRACK.points[BRIDGE_AT], side = TRACK_WIDTH / 2 + 0.012, half = 0.04;
  const across = (from, to, y0, y1, colour, over = false) => ({ min: [x + from, y0, z - half], max: [x + to, y1, z + half], colour, over });
  return [
    across(-side - 0.04, -side, 0, 0.05, rgb(90, 60, 200)),
    across(side, side + 0.04, 0, 0.05, rgb(200, 60, 90)),
    across(-side - 0.045, side + 0.045, 0.05, 0.065, rgb(60, 170, 120), true),
  ];
}
export const BOOKS = [
  ...bridge(),
  { min: [0.12, 0, 0.27], max: [0.3, 0.035, 0.33], colour: rgb(120, 80, 220) },
  { min: [0.14, 0.035, 0.275], max: [0.28, 0.06, 0.325], colour: rgb(240, 200, 90) },
];

// The car: how long and wide it is, its wheelbase, and how it drives. Speeds in metres a second.
export const CAR = { length: 0.05, width: 0.028, radius: 0.016, wheelbase: 0.034 };
const TOP_ON = 0.6, TOP_OFF = 0.22, TOP_BACK = 0.18, ACCEL = 1.2, BRAKE = 2.4, COAST = 0.4, MAX_STEER = 0.55;

// The car on the grid, a little before the line, pointed along the track.
export function newCar() {
  const i = SAMPLES - 8, p = TRACK.points[i], d = TRACK.ahead[i];
  return { x: p[0], z: p[1], heading: Math.atan2(d[1], d[0]), speed: 0, steer: 0, index: i, onTrack: true, bump: 0 };
}

// One step of driving. `input.throttle` is -1 (brake, then reverse) to 1, `input.steer` -1
// (left) to 1 (right).
export function drive(car, input, dt) {
  const near = nearest(car.x, car.z);
  car.index = near.index;
  car.onTrack = near.distance <= TRACK_WIDTH / 2;
  const top = car.onTrack ? TOP_ON : TOP_OFF;
  if (input.throttle > 0) {
    if (car.speed < 0) car.speed = Math.min(0, car.speed + BRAKE * dt);
    else if (car.speed < top) car.speed = Math.min(top, car.speed + ACCEL * input.throttle * dt);
  } else if (input.throttle < 0) {
    if (car.speed > 0) car.speed = Math.max(0, car.speed - BRAKE * -input.throttle * dt);
    else car.speed = Math.max(-TOP_BACK, car.speed - ACCEL * 0.5 * -input.throttle * dt);
  } else car.speed -= Math.sign(car.speed) * Math.min(Math.abs(car.speed), COAST * dt);
  // (Off the track it slows to what the table lets it do.)
  if (car.speed > top) car.speed = Math.max(top, car.speed - (car.speed - top) * 4 * dt);
  // The wheels turn towards where they are steered, less far the faster it goes.
  car.steer += (input.steer - car.steer) * Math.min(1, dt * 8);
  const angle = (car.steer * MAX_STEER) / (1 + Math.abs(car.speed) * 1.2);
  car.heading += ((car.speed / CAR.wheelbase) * Math.tan(angle)) * dt;
  car.x += Math.cos(car.heading) * car.speed * dt;
  car.z += Math.sin(car.heading) * car.speed * dt;
  car.bump = Math.max(0, car.bump - dt * 3);
  collide(car);
}

// Keeps the car on the table and out of what stands on it; a knock costs most of its speed.
function collide(car) {
  const r = CAR.radius, knock = () => {
    car.speed *= -0.25;
    car.bump = 1;
  };
  const edgeX = TABLE.halfWidth - r, edgeZ = TABLE.halfDepth - r;
  if (Math.abs(car.x) > edgeX) {
    car.x = Math.sign(car.x) * edgeX;
    knock();
  }
  if (Math.abs(car.z) > edgeZ) {
    car.z = Math.sign(car.z) * edgeZ;
    knock();
  }
  for (const o of ROUND) {
    const dx = car.x - o.x, dz = car.z - o.z, d = Math.hypot(dx, dz), reach = o.radius + r;
    if (d < reach) {
      // (Dead on its middle, out to the left.)
      const [ux, uz] = d > 0 ? [dx / d, dz / d] : [-1, 0];
      car.x = o.x + ux * reach;
      car.z = o.z + uz * reach;
      knock();
    }
  }
  for (const b of BOOKS) {
    // (The car drives under a book laid across.)
    if (b.over) continue;
    const cx = Math.min(Math.max(car.x, b.min[0]), b.max[0]), cz = Math.min(Math.max(car.z, b.min[2]), b.max[2]);
    const dx = car.x - cx, dz = car.z - cz, d = Math.hypot(dx, dz);
    if (d < r) {
      if (d === 0) {
        // (Inside, out by the nearest side.)
        const out = [car.x - b.min[0], b.max[0] - car.x, car.z - b.min[2], b.max[2] - car.z], least = out.indexOf(Math.min(...out));
        if (least === 0) car.x = b.min[0] - r;
        else if (least === 1) car.x = b.max[0] + r;
        else if (least === 2) car.z = b.min[2] - r;
        else car.z = b.max[2] + r;
      } else {
        car.x = cx + (dx / d) * r;
        car.z = cz + (dz / d) * r;
      }
      knock();
    }
  }
}

// Steers the car round the middle line at a pace that takes each bend, for the show before the
// camera is on.
export function autopilot(car) {
  const ahead = TRACK.points[(car.index + 14) % SAMPLES];
  const want = Math.atan2(ahead[1] - car.z, ahead[0] - car.x);
  let off = want - car.heading;
  off = Math.atan2(Math.sin(off), Math.cos(off));
  let sharpest = 0;
  for (let k = 0; k < 30; k++) sharpest = Math.max(sharpest, TRACK.bend[(car.index + k) % SAMPLES]);
  // (The fastest it can go and still turn a third tighter than the sharpest bend coming.)
  let pace = TOP_ON * 0.85;
  while (pace > 0.05 && Math.tan(MAX_STEER / (1 + pace * 1.2)) / CAR.wheelbase < sharpest * 1.35) pace -= 0.01;
  return { steer: Math.max(-1, Math.min(1, off * 3)), throttle: car.speed < pace ? 1 : car.speed > pace + 0.05 ? -0.6 : 0 };
}

// The laps: the car must pass three checkpoints, a quarter, a half and three quarters of the way
// round, in order, before the line counts. The first time over the line starts the clock.
const CHECKS = [SAMPLES / 4, SAMPLES / 2, (3 * SAMPLES) / 4], WINDOW = SAMPLES / 8;
export function newRace() {
  return { next: CHECKS.length, laps: 0, started: false, lapStart: 0, last: null, best: null };
}

// After each step of driving. Gives the lap time when a lap is done, otherwise null.
export function race(state, car, time) {
  const i = car.index;
  if (state.next < CHECKS.length) {
    if (i >= CHECKS[state.next] && i < CHECKS[state.next] + WINDOW) state.next++;
    return null;
  }
  if (i >= WINDOW) return null;
  state.next = 0;
  let lap = null;
  if (state.started) {
    lap = time - state.lapStart;
    state.laps++;
    state.last = lap;
    if (state.best === null || lap < state.best) state.best = lap;
  }
  state.started = true;
  state.lapStart = time;
  return lap;
}

// A point on the table where the screen's axes put it.
export const onScreen = (point) => apply(TABLE_MATRIX, point);

// The eye on the table's axes: the inverse of TABLE_MATRIX, which only turns and moves.
function eyeOnTable(eye) {
  const m = TABLE_MATRIX, d = [eye[0] - m[12], eye[1] - m[13], eye[2] - m[14]];
  return [0, 1, 2].map((c) => m[c * 4] * d[0] + m[c * 4 + 1] * d[1] + m[c * 4 + 2] * d[2]);
}

// Whether an eye (screen axes) sees a point on the table: through the opening, and with
// nothing on the table in the way (the round things taken as boxes round them).
export function seesOnTable(eye, point) {
  const p = onScreen(point), s = eye[2] / (eye[2] - p[2]);
  if (Math.abs(eye[0] + (p[0] - eye[0]) * s) > OPENING.halfWidth || Math.abs(eye[1] + (p[1] - eye[1]) * s) > OPENING.halfHeight) return false;
  const from = eyeOnTable(eye);
  const boxes = [...BOOKS, ...ROUND.map((o) => ({ min: [o.x - o.radius, 0, o.z - o.radius], max: [o.x + o.radius, o.height, o.z + o.radius] }))];
  return !boxes.some((b) => blocks(from, point, b.min, b.max));
}
