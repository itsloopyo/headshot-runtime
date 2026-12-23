// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The yard the demo is played in and what moves in it: boxes, a player who walks, jumps and
// climbs steps, the gun's ray, and targets. The axes are three.js's: x right, y up, forward
// down -z. Lengths are metres and times seconds. Nothing here touches the page, so Node can
// test it (scripts/demo-world.test.mjs).

// A solid box, and what it is drawn as (shooter-view.js).
function box(x0, y0, z0, x1, y1, z1, kind) {
  return { min: [x0, y0, z0], max: [x1, y1, z1], kind };
}

const GROUND = 600, WALL = 4;
const steps = [];
for (let i = 0; i < 6; i++) steps.push(box(7 + i * 0.5, 0, -16, 10, (i + 1) * 0.25, -13, 'dock'));

// Every box stands on the ground or on another box, so none has a way under it.
export const BOXES = [
  box(-GROUND, -1, -GROUND, GROUND, 0, GROUND, 'ground'),
  box(-21, 0, -21, 21, WALL, -20, 'wall'),
  box(-21, 0, 20, 21, WALL, 21, 'wall'),
  box(-21, 0, -20, -20, WALL, 20, 'wall'),
  box(20, 0, -20, 21, WALL, 20, 'wall'),
  // A loading dock in the north-east corner, the steps up its west side, and a crate on it.
  box(10, 0, -18, 18, 1.5, -10, 'dock'),
  ...steps,
  box(15, 1.5, -17, 16, 2.5, -16, 'crate'),
  // A shipping container to look round and sandbags to look over.
  box(2, 0, 0.56, 8.06, 2.59, 3, 'container-green'),
  box(-8, 0, 6, -3, 1, 7, 'sandbags'),
  // Two more containers against the west and north walls.
  box(-20, 0, -11.1, -17.56, 2.59, -5.04, 'container-red'),
  box(-14.5, 0, -20, -8.44, 2.59, -17.56, 'container-blue'),
  box(-6, 0, -10, -5, WALL, -9, 'pillar'),
  box(4, 0, -10, 5, WALL, -9, 'pillar'),
  // Crates: a jump takes the player onto a metre, and from there onto two.
  box(-17, 0, -16, -15, 2, -14, 'crate'),
  box(-15, 0, -15, -14, 1, -14, 'crate'),
  box(-13, 0, -2, -12, 1, 0, 'crate'),
  box(-13, 1, -2, -12, 2, -1, 'crate'),
  box(-1, 0, -4, 1, 1, -3, 'sandbags'),
  box(12, 0, 8, 14, 2, 10, 'crate'),
  box(11, 0, 9, 12, 1, 10, 'crate'),
  box(-14, 0, 12, -13, 1, 13, 'crate'),
  box(5, 0, 12, 6, 1, 13, 'crate'),
  // Oil drums, and a stack of tyres.
  box(8.2, 0, 1.2, 8.8, 0.9, 1.8, 'drum-red'),
  box(8.3, 0, 2, 8.9, 0.9, 2.6, 'drum-blue'),
  box(-4.9, 0, -9.9, -4.3, 0.9, -9.3, 'drum-blue'),
  box(19.2, 0, -8.6, 19.8, 0.9, -8, 'drum-red'),
  box(18.9, 0, -7.9, 19.5, 0.9, -7.3, 'drum-blue'),
  box(-7.2, 0, 13.4, -6.6, 0.64, 14, 'tyres'),
  box(16.4, 0, 14.2, 17, 0.64, 14.8, 'tyres'),
];

export const RADIUS = 0.3, HEIGHT = 1.75, EYE = 1.62;
const CROUCH_EYE = 0.9, STEP = 0.3, GRAVITY = 18, JUMP = 6.5;
const WALK = 4.5, SPRINT = 7, CROUCH_WALK = 2.2, GROUND_ACCEL = 60, AIR_ACCEL = 14;
// (Two numbers that should be equal can come out a rounding apart: without this a player
// pushed back to a wall's face would count as inside the wall.)
const EPS = 1e-6;

export function newPlayer() {
  return { x: 0, y: 0, z: 16, vx: 0, vy: 0, vz: 0, grounded: true, crouch: 0, jumpWanted: 0, stepped: 0 };
}

// The box the player overlaps with their feet at this point, if any.
function blocked(x, y, z) {
  for (const b of BOXES) {
    if (x + RADIUS > b.min[0] + EPS && x - RADIUS < b.max[0] - EPS && y + HEIGHT > b.min[1] + EPS && y < b.max[1] - EPS && z + RADIUS > b.min[2] + EPS && z - RADIUS < b.max[2] - EPS) return b;
  }
  return null;
}

// The highest top under the player's feet that is no higher than `limit`.
export function floorAt(x, z, limit) {
  let top = -Infinity;
  for (const b of BOXES) {
    if (b.max[1] > top && b.max[1] <= limit + EPS && x + RADIUS > b.min[0] + EPS && x - RADIUS < b.max[0] - EPS && z + RADIUS > b.min[2] + EPS && z - RADIUS < b.max[2] - EPS) top = b.max[1];
  }
  return top;
}

// Moves the player along x (axis 0) or z (axis 2), up a step if one is in the way and to the
// face of anything taller.
function slide(p, axis, by) {
  if (by === 0) return;
  let x = p.x + (axis === 0 ? by : 0), z = p.z + (axis === 2 ? by : 0);
  if (!blocked(x, p.y, z)) {
    p.x = x;
    p.z = z;
    return;
  }
  if (p.grounded) {
    const top = floorAt(x, z, p.y + STEP);
    if (top > p.y && !blocked(x, top, z)) {
      p.stepped += p.y - top;
      p.x = x;
      p.y = top;
      p.z = z;
      return;
    }
  }
  for (let b = blocked(x, p.y, z); b; b = blocked(x, p.y, z)) {
    if (axis === 0) x = by > 0 ? b.min[0] - RADIUS : b.max[0] + RADIUS;
    else z = by > 0 ? b.min[2] - RADIUS : b.max[2] + RADIUS;
  }
  p.x = x;
  p.z = z;
  if (axis === 0) p.vx = 0;
  else p.vz = 0;
}

function fall(p, dt) {
  // Down a step without leaving the ground.
  if (p.grounded) {
    const top = floorAt(p.x, p.z, p.y);
    if (p.y - top <= STEP) {
      p.stepped += p.y - top;
      p.y = top;
      return;
    }
    p.grounded = false;
  }
  p.vy -= GRAVITY * dt;
  const rising = p.vy > 0;
  let y = p.y + p.vy * dt;
  for (let b = blocked(p.x, y, p.z); b; b = blocked(p.x, y, p.z)) {
    y = rising ? b.min[1] - HEIGHT : b.max[1];
    p.vy = 0;
    p.grounded = !rising;
  }
  p.y = y;
}

function advance(p, input, dt) {
  if (p.jumpWanted > 0) {
    p.jumpWanted -= dt;
    if (p.grounded) {
      p.vy = JUMP;
      p.grounded = false;
      p.jumpWanted = 0;
    }
  }
  const moving = input.forward !== 0 || input.right !== 0;
  // In the air the player keeps their speed until they steer.
  if (p.grounded || moving) {
    const speed = input.crouch ? CROUCH_WALK : input.sprint && input.forward > 0 ? SPRINT : WALK;
    // (A thumb stick pushed part way walks slower. Two keys at once are no faster than one.)
    const push = Math.hypot(input.forward, input.right), scale = moving ? (speed * Math.min(push, 1)) / push : 0;
    const sin = Math.sin(input.yaw), cos = Math.cos(input.yaw);
    const wantX = (-sin * input.forward + cos * input.right) * scale, wantZ = (-cos * input.forward - sin * input.right) * scale;
    const gapX = wantX - p.vx, gapZ = wantZ - p.vz, gap = Math.hypot(gapX, gapZ);
    const change = (p.grounded ? GROUND_ACCEL : AIR_ACCEL) * dt;
    if (gap <= change) {
      p.vx = wantX;
      p.vz = wantZ;
    } else {
      p.vx += (gapX / gap) * change;
      p.vz += (gapZ / gap) * change;
    }
  }
  slide(p, 0, p.vx * dt);
  slide(p, 2, p.vz * dt);
  fall(p, dt);
  const crouch = input.crouch ? 1 : 0;
  p.crouch += (crouch - p.crouch) * (1 - Math.exp(-dt * 12));
  // A step moves the feet at once and the eye over a moment.
  p.stepped *= Math.exp(-dt * 14);
}

// Moves the player for `dt`. `input` is { forward, right } each -1 to 1, the `yaw` the player
// faces, and `sprint` and `crouch`. A jump is asked for by setting p.jumpWanted to how long
// the wish lasts, so one pressed just before landing still happens.
export function movePlayer(p, input, dt) {
  const parts = Math.ceil(dt * 120);
  for (let i = 0; i < parts; i++) advance(p, input, dt / parts);
}

// Where the player's eye is with the head held straight: the camera leans from here, and the
// gun's ray starts here.
export function eyeOf(p) {
  return [p.x, p.y + EYE + (CROUCH_EYE - EYE) * p.crouch + p.stepped, p.z];
}

// A target is the shape of a man from the thighs up, cut from board: a body and a head, each a
// rectangle { half its width, bottom, top } from the ground the target stands on. TARGET_HEIGHT is
// the middle of the chest.
export const TARGET_HEIGHT = 1.2;
export const TARGET_BODY = { half: 0.24, bottom: 0.55, top: 1.46 }, TARGET_HEAD = { half: 0.11, bottom: 1.46, top: 1.76 };
const TARGET_DOWN = 3, TARGET_FALLS = 0.18, TARGET_RISES = 0.5;

// `yaw` turns a target's face, which looks down +z at yaw 0. A `slide`
// carries it to and fro along x or z.
export function target(x, y, z, yaw, slide) {
  return { home: [x, y, z], x, y, z, yaw, slide, down: 0, fallen: 0, hitAt: -Infinity };
}

export function newTargets() {
  return [
    target(0, 0, -18.5, 0, { axis: 0, reach: 6, rate: 0.7 }),
    target(-9, 0, -15, 0.3),
    target(2, 0, -13, 0),
    target(13, 1.5, -13, -0.42),
    target(-16, 2, -15, 0.48),
    target(-18, 0, 3, Math.PI / 2, { axis: 2, reach: 5, rate: 0.9 }),
    target(6.5, 0, -0.5, Math.PI),
    target(16, 0, 2, -Math.PI / 2, { axis: 2, reach: 3, rate: 1.1 }),
    target(13, 2, 9, -1.08),
    target(-10, 0, 10, 1.03),
    target(-5.5, 0, 0, 0),
  ];
}

export function moveTargets(targets, time, dt) {
  for (const t of targets) {
    if (t.slide) {
      const along = Math.sin(time * t.slide.rate) * t.slide.reach;
      if (t.slide.axis === 0) t.x = t.home[0] + along;
      else t.z = t.home[2] + along;
    }
    if (t.down > 0) {
      t.down -= dt;
      t.fallen = Math.min(1, t.fallen + dt / TARGET_FALLS);
    } else t.fallen = Math.max(0, t.fallen - dt / TARGET_RISES);
  }
}

export function knockDown(t, time) {
  t.down = TARGET_DOWN;
  t.hitAt = time;
}

// What a ray from `origin` along the unit `dir` meets first within `far`: { distance }, with
// the `target` it struck, or the `normal` of the box face it struck, or neither if it met
// nothing. A target that is down or getting up lets the ray by.
export function castRay(origin, dir, targets, far) {
  const hit = { distance: far, normal: null, target: null };
  for (const b of BOXES) {
    let enter = 0, leave = hit.distance, axis = -1;
    for (let k = 0; k < 3 && enter <= leave; k++) {
      if (dir[k] === 0) {
        if (origin[k] <= b.min[k] || origin[k] >= b.max[k]) leave = -1;
        continue;
      }
      const a = (b.min[k] - origin[k]) / dir[k], c = (b.max[k] - origin[k]) / dir[k];
      const near = Math.min(a, c);
      if (near > enter) {
        enter = near;
        axis = k;
      }
      leave = Math.min(leave, Math.max(a, c));
    }
    // (With no axis entered the ray starts inside the box, which an eye never does.)
    if (axis < 0 || enter > leave) continue;
    hit.distance = enter;
    hit.normal = [0, 0, 0];
    hit.normal[axis] = dir[axis] > 0 ? -1 : 1;
  }
  for (const t of targets) {
    if (t.fallen > 0 || t.down > 0) continue;
    const nx = Math.sin(t.yaw), nz = Math.cos(t.yaw);
    const facing = dir[0] * nx + dir[2] * nz;
    if (facing === 0) continue;
    const distance = ((t.x - origin[0]) * nx + (t.z - origin[2]) * nz) / facing;
    if (distance <= 0 || distance >= hit.distance) continue;
    const across = Math.abs((origin[0] + dir[0] * distance - t.x) * nz - (origin[2] + dir[2] * distance - t.z) * nx), up = origin[1] + dir[1] * distance - t.y;
    if (![TARGET_BODY, TARGET_HEAD].some((part) => across <= part.half && up >= part.bottom && up <= part.top)) continue;
    hit.distance = distance;
    hit.normal = null;
    hit.target = t;
  }
  return hit;
}
