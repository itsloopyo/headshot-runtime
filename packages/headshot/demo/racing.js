// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// RC racing: a model car on a table behind the screen, drawn through the screen as through a
// window from where the head really is. The keys drive and the head looks, so the table stays
// put like a real one while you move to follow the car. The table and the driving are
// racing-world.js, the projection offaxis.js, and the page round it shell.js.

import { OPENING, windowMatrix } from './offaxis.js';
import { CAR, autopilot, BOOKS, drive, newCar, newRace, race, ROUND, SAMPLES, TABLE, TABLE_MATRIX, TRACK, TRACK_WIDTH } from './racing-world.js';
import { at, box, cylinder, IDENTITY, multiply, placed, quad } from './scene.js';
import { remember, remembered } from './shared.js';
import { stillScene, windowShell } from './shell.js';

const BEST_KEY = 'headshot-demo-racing-best';
const lapOut = document.getElementById('lap'), timesOut = document.getElementById('times'), pedals = document.getElementById('pedals');

// Until the first race the car drives itself.
let racing = false;
const shell = windowShell({
  onView(on) {
    if (on && !racing) {
      racing = true;
      Object.assign(car, newCar());
      Object.assign(state, newRace());
      time = 0;
    }
    held.clear();
    showPedals();
  },
});
const { scene } = shell;

const car = newCar(), state = newRace();
let best = remembered(BEST_KEY, null), time = 0;
window.headshotDemo.car = car;
window.headshotDemo.race = state;

const clock = (s) => `${Math.floor(s / 60)}:${(s % 60).toFixed(2).padStart(5, '0')}`;
let hudText = '';
function showTimes() {
  const lap = !racing ? 'Showing the way round' : state.started ? `Lap ${state.laps + 1}  ${clock(time - state.lapStart)}` : 'Cross the line to start the clock';
  const times = [racing && state.last !== null ? `last ${clock(state.last)}` : '', best !== null ? `best ${clock(best)}` : ''].filter(Boolean).join('  ');
  if (lap + times === hudText) return;
  hudText = lap + times;
  lapOut.textContent = lap;
  timesOut.textContent = times;
  timesOut.hidden = !times;
}

// The keys by where they sit, and the arrows; and the buttons for a finger.
const held = new Set();
const KEYS = { KeyW: 'gas', ArrowUp: 'gas', KeyS: 'brake', ArrowDown: 'brake', KeyA: 'left', ArrowLeft: 'left', KeyD: 'right', ArrowRight: 'right' };
addEventListener('keydown', (e) => {
  if (!shell.viewing || e.ctrlKey || e.metaKey || e.altKey) return;
  if (KEYS[e.code]) {
    e.preventDefault();
    held.add(KEYS[e.code]);
  } else if (e.code === 'KeyR' && !e.repeat) backOnTrack();
});
addEventListener('keyup', (e) => held.delete(KEYS[e.code]));
addEventListener('blur', () => held.clear());
let byFinger = matchMedia('(pointer: coarse)').matches;
addEventListener('pointerdown', (e) => (byFinger = e.pointerType === 'touch'), true);
function showPedals() {
  pedals.hidden = !shell.viewing || !byFinger;
}
addEventListener('pointerdown', showPedals);
for (const [id, what] of [['steer-left', 'left'], ['steer-right', 'right'], ['brake', 'brake'], ['gas', 'gas']]) {
  const button = document.getElementById(id);
  button.addEventListener('pointerdown', (e) => {
    button.setPointerCapture(e.pointerId);
    held.add(what);
    button.classList.add('held');
  });
  for (const lifted of ['pointerup', 'pointercancel']) {
    button.addEventListener(lifted, () => {
      held.delete(what);
      button.classList.remove('held');
    });
  }
}

// R puts the car back on the middle of the track where it is nearest, pointed the right way.
function backOnTrack() {
  const p = TRACK.points[car.index], d = TRACK.ahead[car.index];
  Object.assign(car, { x: p[0], z: p[1], heading: Math.atan2(d[1], d[0]), speed: 0, steer: 0 });
}

// The shapes, all on the table's axes but the wall behind it.
const rgb = (r, g, b) => [r / 255, g / 255, b / 255];
const UP = [0, 1, 0];
// A flat piece on the table at height `y`, wound to face up.
function flat(out, a, b, c, d, y, colour) {
  const [p, q, r, s] = [a, b, c, d].map(([x, z]) => [x, y, z]);
  const up = (q[2] - p[2]) * (r[0] - p[0]) - (q[0] - p[0]) * (r[2] - p[2]);
  return up > 0 ? quad(out, p, q, r, s, UP, colour) : quad(out, s, r, q, p, UP, colour);
}

const tableShape = box([], [-TABLE.halfWidth, -0.03, -TABLE.halfDepth], [TABLE.halfWidth, 0, TABLE.halfDepth], rgb(92, 52, 34));
const matShape = box([], [-0.47, 0, -0.3], [0.47, 0.001, 0.3], rgb(20, 62, 52));

const trackShape = [];
{
  const edge = (i, off) => {
    const p = TRACK.points[i % SAMPLES], d = TRACK.ahead[i % SAMPLES];
    return [p[0] - d[1] * off, p[1] + d[0] * off];
  };
  const half = TRACK_WIDTH / 2;
  for (let i = 0; i < SAMPLES; i++) {
    flat(trackShape, edge(i, -half), edge(i + 1, -half), edge(i + 1, half), edge(i, half), 0.0015, rgb(46, 42, 58));
    for (const side of [-1, 1]) {
      // White lines just inside each edge, and red and white kerbs outside it on the bends.
      flat(trackShape, edge(i, side * (half - 0.006)), edge(i + 1, side * (half - 0.006)), edge(i + 1, side * (half - 0.003)), edge(i, side * (half - 0.003)), 0.0018, rgb(220, 214, 235));
      if (TRACK.bend[i] > 3.5) flat(trackShape, edge(i, side * half), edge(i + 1, side * half), edge(i + 1, side * (half + 0.009)), edge(i, side * (half + 0.009)), 0.0016, Math.floor(i / 3) % 2 ? rgb(240, 236, 250) : rgb(230, 50, 80));
    }
  }
  // The start line, a chequer two squares deep.
  const ROW = 8, size = TRACK_WIDTH / ROW;
  for (let row = 0; row < 2; row++) {
    for (let k = 0; k < ROW; k++) {
      const p = TRACK.points[0], d = TRACK.ahead[0], n = [-d[1], d[0]];
      const corner = (u, v) => [p[0] + n[0] * (-TRACK_WIDTH / 2 + u * size) + d[0] * (v - 1) * size, p[1] + n[1] * (-TRACK_WIDTH / 2 + u * size) + d[1] * (v - 1) * size];
      flat(trackShape, corner(k, row), corner(k + 1, row), corner(k + 1, row + 1), corner(k, row + 1), 0.002, (k + row) % 2 ? rgb(245, 240, 255) : rgb(20, 16, 30));
    }
  }
}

const propsShape = [];
for (const b of BOOKS) box(propsShape, b.min, b.max, b.colour);
for (const o of ROUND) {
  if (o.name === 'plant') {
    cylinder(propsShape, [o.x, 0, o.z], o.radius, o.height, o.colour, { top: o.radius * 0.8 });
    cylinder(propsShape, [o.x, o.height, o.z], o.radius * 1.3, 0.11, rgb(70, 200, 120), { top: 0, segments: 9 });
  } else cylinder(propsShape, [o.x, 0, o.z], o.radius, o.height, o.colour);
  if (o.name === 'flask') cylinder(propsShape, [o.x, o.height, o.z], o.radius * 0.7, 0.02, rgb(60, 40, 90));
  if (o.name === 'mug') box(propsShape, [o.x + o.radius - 0.004, 0.02, o.z - 0.005], [o.x + o.radius + 0.022, 0.065, o.z + 0.005], o.colour);
  if (o.name === 'pencil pot') {
    for (const [k, colour] of [rgb(255, 210, 60), rgb(255, 90, 90), rgb(120, 230, 120)].entries()) {
      const a = (k / 3) * 2 * Math.PI;
      placed(propsShape, box([], [-0.0035, 0, -0.0035], [0.0035, 0.17, 0.0035], colour), at(o.x + Math.cos(a) * 0.012, 0, o.z + Math.sin(a) * 0.012, a, 0.12));
    }
  }
}
// Shadows under what stands on the table.
const shadowShape = [];
for (const o of ROUND) cylinder(shadowShape, [o.x + 0.012, 0.0021, o.z - 0.006], o.radius * 1.25, 0.0001, [0, 0, 0], { segments: 20 });
for (const b of BOOKS.filter((b) => !b.over)) flat(shadowShape, [b.min[0] + 0.008, b.min[2] - 0.004], [b.max[0] + 0.012, b.min[2] - 0.004], [b.max[0] + 0.012, b.max[2]], [b.min[0] + 0.008, b.max[2]], 0.0021, [0, 0, 0]);

// The car, pointing along +x, its wheels drawn on their own so the front ones steer.
const carShape = [];
const L = CAR.length / 2, Wd = CAR.width / 2;
box(carShape, [-L, 0.006, -Wd + 0.002], [L, 0.014, Wd - 0.002], rgb(255, 150, 40));
box(carShape, [L - 0.012, 0.006, -Wd], [L, 0.011, Wd], rgb(255, 150, 40));
box(carShape, [-0.012, 0.014, -0.009], [0.009, 0.022, 0.009], rgb(30, 24, 50));
box(carShape, [-L, 0.02, -Wd], [-L + 0.007, 0.023, Wd], rgb(240, 60, 160));
box(carShape, [-L + 0.002, 0.014, -0.002], [-L + 0.005, 0.02, 0.002], rgb(240, 60, 160));
const wheelShape = placed([], cylinder([], [0, -0.003, 0], 0.0065, 0.006, rgb(24, 20, 30), { bottom: true, segments: 14 }), at(0, 0, 0, 0, Math.PI / 2));
const carShadowShape = flat([], [-L - 0.004, -Wd - 0.003], [L + 0.004, -Wd - 0.003], [L + 0.004, Wd + 0.003], [-L - 0.004, Wd + 0.003], 0.0022, [0, 0, 0]);

// The wall behind the table, on the screen's axes, with the lit grid.
const wallShape = box([], [-4, -3, -2.2], [4, 3, -2.18], rgb(28, 16, 54));

const meshes = {};
for (const [name, shape] of Object.entries({ tableShape, matShape, trackShape, propsShape, shadowShape, carShape, wheelShape, carShadowShape, wallShape })) meshes[name] = scene.mesh(shape);

const FOG = [0.03, 0.012, 0.07], LIGHT = [0.35, 0.9, 0.45], NEAR = 0.005, FAR = 20;
const WHEELS = [[0.016, 0.0065, -0.0145, true], [0.016, 0.0065, 0.0145, true], [-0.016, 0.0065, -0.0145, false], [-0.016, 0.0065, 0.0145, false]];

let then = performance.now();
function frame(now) {
  requestAnimationFrame(frame);
  const dt = Math.min((now - then) / 1000, 0.1);
  then = now;

  // (Steps of a 120th of a second, so the car drives the same at any frame rate.)
  const STEP = 1 / 120;
  // (The race stops while the menu is up. Before it, the car drives itself, unless the system
  // asks for reduced motion.)
  const moving = racing ? shell.viewing : !stillScene;
  for (let left = moving ? dt : 0; left > 1e-9; left -= STEP) {
    const step = Math.min(STEP, left);
    drive(car, racing ? { throttle: held.has('gas') - held.has('brake'), steer: held.has('right') - held.has('left') } : autopilot(car), step);
    time += step;
    const lap = race(state, car, time);
    if (lap !== null && racing && (best === null || lap < best)) {
      if (best !== null) shell.say(`A new best lap: ${clock(lap)}.`, 2500);
      best = lap;
      remember(BEST_KEY, best);
    }
  }
  showTimes();

  const { width, height } = scene.resize();
  if (!width || !height) return;
  const glass = shell.glass(), scale = Math.min(glass.halfWidth / OPENING.halfWidth, glass.halfHeight / OPENING.halfHeight);
  const eye = shell.eyeNow(now, dt).map((v) => v / scale);
  window.headshotDemo.eye = eye;
  const matrix = windowMatrix(eye, glass.halfWidth / scale, glass.halfHeight / scale, NEAR, FAR);
  scene.begin(matrix, eye, { fog: FOG, fogDensity: 0.2, light: LIGHT });
  scene.draw(meshes.wallShape, IDENTITY, { grid: 0.25, gridColour: [0.2, 0.35, 0.6] });
  scene.draw(meshes.tableShape, TABLE_MATRIX);
  scene.draw(meshes.matShape, TABLE_MATRIX, { grid: 0.02, gridColour: [0.12, 0.3, 0.26] });
  scene.draw(meshes.trackShape, TABLE_MATRIX);
  scene.draw(meshes.propsShape, TABLE_MATRIX);
  const carAt = multiply(TABLE_MATRIX, at(car.x, 0, car.z, -car.heading));
  // (A knock rocks the car for a moment.)
  const body = multiply(carAt, at(0, 0, 0, 0, 0, car.bump * 0.15 * Math.sin(car.bump * 30)));
  scene.draw(meshes.carShape, body);
  const turned = (car.steer * 0.5) / (1 + Math.abs(car.speed) * 1.2);
  for (const [x, y, z, front] of WHEELS) scene.draw(meshes.wheelShape, multiply(body, at(x, y, z, front ? -turned : 0)));
  scene.draw(meshes.shadowShape, TABLE_MATRIX, { tint: [0, 0, 0], glow: 1, alpha: 0.35 });
  scene.draw(meshes.carShadowShape, carAt, { tint: [0, 0, 0], glow: 1, alpha: 0.45 });
}
showTimes();
requestAnimationFrame(frame);
