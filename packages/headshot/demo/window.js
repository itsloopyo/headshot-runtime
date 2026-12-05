// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The window: a room behind the screen, drawn from where the head really is, through the
// screen's own rectangle, as desktop VR draws it. Lean to see behind the column, raise your head
// to look over the wall, duck to see under the table, and come in close to make out the end of
// the hall. The room and its finds are window-world.js, the projection offaxis.js, and the page
// round it shell.js.

import { OPENING, windowMatrix } from './offaxis.js';
import { at, box, IDENTITY } from './scene.js';
import { stillScene, windowShell } from './shell.js';
import { BOXES, CLOSER, COLOURS, FIND_SIZE, FLOATERS, GLOW_SIZE, look, newFinds } from './window-world.js';

const shell = windowShell();
const { scene } = shell;
const countOut = document.getElementById('count');
const findsList = document.getElementById('finds');

const finds = newFinds();
window.headshotDemo.finds = finds;
const items = finds.map((f) => {
  const li = document.createElement('li');
  li.textContent = f.how;
  findsList.append(li);
  return li;
});
function showFinds() {
  const found = finds.filter((f) => f.found).length;
  countOut.textContent = `${found} of ${finds.length} found`;
  finds.forEach((f, i) => items[i].classList.toggle('found', f.found));
}
showFinds();

// The room's walls, the hall's and what stands in the room, as a shape each, and a cube for
// what moves.
const parts = { room: [], hall: [], prop: [] };
for (const b of BOXES) box(parts[b.part], b.min, b.max, b.colour);
// The wall the window is set in, round the opening out past any picture's edge.
const frame = [], { halfWidth: W, halfHeight: H } = OPENING, FAR_OUT = 50, FRAME_DEPTH = 0.004;
box(frame, [-FAR_OUT, H, -FRAME_DEPTH], [FAR_OUT, FAR_OUT, 0], COLOURS.frame);
box(frame, [-FAR_OUT, -FAR_OUT, -FRAME_DEPTH], [FAR_OUT, -H, 0], COLOURS.frame);
box(frame, [-FAR_OUT, -H, -FRAME_DEPTH], [-W, H, 0], COLOURS.frame);
box(frame, [W, -H, -FRAME_DEPTH], [FAR_OUT, H, 0], COLOURS.frame);
const roomMesh = scene.mesh(parts.room), hallMesh = scene.mesh(parts.hall), propsMesh = scene.mesh(parts.prop), frameMesh = scene.mesh(frame);
const cube = scene.mesh(box([], [-0.5, -0.5, -0.5], [0.5, 0.5, 0.5], [1, 1, 1]));

const FOG = [0.03, 0.012, 0.07], LIGHT = [-0.4, 0.8, 0.55], NEAR = 0.005, FAR = 20;
const GRID = 0.05, GRID_COLOUR = [0.25, 0.55, 0.75], HALL_GRID = [1, 0.55, 0.2];
// (A cube reaches √3 times its half width at its corners: the glow's reaches GLOW_SIZE.)
const GLOW_CUBE = (2 * GLOW_SIZE) / Math.sqrt(3);
const FIND_COLOUR = [1, 0.35, 0.85], FOUND_COLOUR = [1, 0.72, 0.25];

let time = 0, then = performance.now();
function frameNow(now) {
  requestAnimationFrame(frameNow);
  const dt = Math.min((now - then) / 1000, 0.1);
  then = now;
  if (!stillScene) time += dt;
  const { width, height } = scene.resize();
  if (!width || !height) return;

  // The room is drawn at the largest size that fits the picture, `scale` metres to its unit, and
  // the eye is put in the room's units to match.
  const glass = shell.glass(), scale = Math.min(glass.halfWidth / W, glass.halfHeight / H);
  const eye = shell.eyeNow(now, dt), restZ = shell.restDistance();
  const roomEye = eye.map((v) => v / scale);
  window.headshotDemo.eye = roomEye;
  if (shell.following === 'live' && shell.viewing) {
    for (const f of look(finds, roomEye, eye[2] <= restZ - CLOSER, time, dt)) {
      const found = finds.filter((g) => g.found).length;
      shell.say(found === finds.length ? 'All five found.' : `Found the light ${f.name}. ${found} of ${finds.length}.`, 3000);
      showFinds();
    }
  }

  const matrix = windowMatrix(roomEye, glass.halfWidth / scale, glass.halfHeight / scale, NEAR, FAR);
  scene.begin(matrix, roomEye, { fog: FOG, fogDensity: 0.2, light: LIGHT });
  scene.draw(frameMesh, IDENTITY);
  scene.draw(roomMesh, IDENTITY, { grid: GRID, gridColour: GRID_COLOUR });
  scene.draw(hallMesh, IDENTITY, { grid: GRID, gridColour: HALL_GRID, glow: 0.55 });
  // (What stands in the room is drawn dark, with lit lines in its own colour.)
  scene.draw(propsMesh, IDENTITY, { tint: [0.35, 0.35, 0.35], grid: GRID / 2, gridSelf: 2.4 });
  for (const [i, f] of FLOATERS.entries()) {
    const [x, y, z] = f.at, bob = 0.008 * Math.sin(time * 0.8 + i * 1.7);
    scene.draw(cube, at(x, y + bob, z, time * f.spin, time * f.spin * 0.6, 0.4, f.size), { tint: f.colour });
  }
  for (const [i, f] of finds.entries()) {
    // (With the scene held still, a light found does not swell.)
    const [x, y, z] = f.at, pulse = 0.75 + 0.25 * Math.sin(time * 3 + i), since = f.found && !stillScene ? time - f.foundAt : Infinity;
    // (A light just found swells for a moment.)
    const swell = 1 + Math.max(0, 1 - since / 0.6) * 1.5;
    const model = at(x, y, z, time * 1.3 + i, 0.6155, Math.PI / 4, FIND_SIZE * 2 * swell);
    scene.draw(cube, model, { tint: f.found ? FOUND_COLOUR : FIND_COLOUR.map((v) => v * pulse), glow: 1 });
    scene.draw(cube, at(x, y, z, time * 1.3 + i, 0.6155, Math.PI / 4, GLOW_CUBE * swell), { tint: (f.found ? FOUND_COLOUR : FIND_COLOUR).map((v) => v * 0.12 * pulse), glow: 1, add: true });
  }
}
requestAnimationFrame(frameNow);
