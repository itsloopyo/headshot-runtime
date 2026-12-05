// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The room behind the window (window.js): its walls, what stands in it, and five lights to find,
// each by one way of moving the head: four hidden, and one in sight at the far end of the hall
// that counts only once the head has come in close. Nothing here touches the page, so Node
// can test it (scripts/demo-window.test.mjs).
//
// The room is laid out in OPENING's units, on the screen's axes (origin at the middle of the
// opening, z out towards the viewer), so it is the same room on any screen, and the picture
// round it is wall.

import { OPENING, sees } from './offaxis.js';

const FLOOR = -OPENING.halfHeight, CEILING = OPENING.halfHeight, BACK = -0.9;
const LEFT = -OPENING.halfWidth, RIGHT = OPENING.halfWidth;
// The doorway in the back wall, and the hall beyond it.
const DOOR = { min: -0.2, max: -0.06, top: FLOOR + 0.22 };
const HALL = { left: -0.58, right: 0.05, back: -3.2, top: FLOOR + 0.3 };
const THICK = 0.02;

const rgb = (r, g, b) => [r / 255, g / 255, b / 255];
export const COLOURS = {
  wall: rgb(34, 20, 66),
  hall: rgb(120, 52, 30),
  counter: rgb(255, 150, 60),
  column: rgb(230, 70, 200),
  table: rgb(90, 220, 255),
  cloth: rgb(235, 228, 255),
  frame: rgb(18, 10, 36),
};

// Everything that stands still and hides what is behind it: { min, max, colour, part }, where
// `part` is the room's walls, the hall's, or what stands in the room.
const slab = (min, max, colour, part = 'prop') => ({ min, max, colour, part });
export const BOXES = [
  // The room: floor, ceiling, the two sides and the back wall round the doorway.
  slab([LEFT, FLOOR - THICK, BACK], [RIGHT, FLOOR, 0], COLOURS.wall, 'room'),
  slab([LEFT, CEILING, BACK], [RIGHT, CEILING + THICK, 0], COLOURS.wall, 'room'),
  slab([LEFT - THICK, FLOOR, BACK], [LEFT, CEILING, 0], COLOURS.wall, 'room'),
  slab([RIGHT, FLOOR, BACK], [RIGHT + THICK, CEILING, 0], COLOURS.wall, 'room'),
  slab([LEFT, FLOOR, BACK - THICK], [DOOR.min, CEILING, BACK], COLOURS.wall, 'room'),
  slab([DOOR.max, FLOOR, BACK - THICK], [RIGHT, CEILING, BACK], COLOURS.wall, 'room'),
  slab([DOOR.min, DOOR.top, BACK - THICK], [DOOR.max, CEILING, BACK], COLOURS.wall, 'room'),
  // The hall beyond the doorway, lit warm.
  slab([HALL.left, FLOOR - THICK, HALL.back], [HALL.right, FLOOR, BACK - THICK], COLOURS.hall, 'hall'),
  slab([HALL.left, HALL.top, HALL.back], [HALL.right, HALL.top + THICK, BACK - THICK], COLOURS.hall, 'hall'),
  slab([HALL.left - THICK, FLOOR, HALL.back], [HALL.left, HALL.top, BACK - THICK], COLOURS.hall, 'hall'),
  slab([HALL.right, FLOOR, HALL.back], [HALL.right + THICK, HALL.top, BACK - THICK], COLOURS.hall, 'hall'),
  slab([HALL.left, FLOOR, HALL.back - THICK], [HALL.right, HALL.top, HALL.back], COLOURS.hall, 'hall'),
  // A low wall across the front on the left.
  slab([LEFT, FLOOR, -0.1], [-0.02, -0.057, -0.07], COLOURS.counter),
  // A column from floor to ceiling.
  slab([-0.04, FLOOR, -0.16], [0.02, CEILING, -0.11], COLOURS.column),
  // A high table on the right, its top a little under the eye, and its cloth hanging a hand's
  // width at the front and the sides.
  slab([0.05, -0.012, -0.76], [0.27, -0.004, -0.16], COLOURS.table),
  slab([0.05, -0.055, -0.161], [0.27, -0.012, -0.155], COLOURS.cloth),
  slab([0.044, -0.055, -0.76], [0.05, -0.012, -0.155], COLOURS.cloth),
  slab([0.27, -0.055, -0.76], [0.276, -0.012, -0.155], COLOURS.cloth),
  // Its legs.
  ...[[0.052, -0.158], [0.262, -0.158], [0.052, -0.752], [0.262, -0.752]].map(([x, z]) => slab([x, FLOOR, z - 0.006], [x + 0.012, -0.055, z + 0.006], COLOURS.table)),
];

// The lights to find, where each is, and what finds it. `closer` asks the head to have come in
// towards the screen as well.
export const FINDS = [
  { name: 'over the wall', at: [-0.17, -0.145, -0.6], how: 'Raise your head to look over the low wall.' },
  { name: 'under the table', at: [0.16, -0.029, -0.72], how: 'Duck to see under the table.' },
  { name: 'behind the column', at: [-0.018, 0.02, -0.75], how: 'Lean to see behind the column.' },
  { name: 'beside the doorway', at: [-0.46, -0.1, -2.5], how: 'Lean right to see along the hall beyond the doorway.' },
  { name: 'down the hall', at: [-0.31, -0.1, -3.0], how: 'Come in close to the screen to make out the end of the hall.', closer: true },
];
// Half the light's width, and how far its glow reaches from its middle.
export const FIND_SIZE = 0.009;
export const GLOW_SIZE = 0.024;

// The light must be seen this long, without a break, to be found.
export const FIND_HOLD = 0.35;
// How far in towards the screen, in metres, counts as come in close.
export const CLOSER = 0.12;

export function newFinds() {
  return FINDS.map((f) => ({ ...f, seenFor: 0, found: false, foundAt: 0 }));
}

// Whether the eye, in the room's units, sees the middle of `find`.
export function seen(eye, find) {
  return sees(eye, find.at, OPENING.halfWidth, OPENING.halfHeight, BOXES);
}

// Counts how long each light has been seen, and marks it found. `cameIn` is whether the head
// has come in close. Gives the lights found this step.
export function look(finds, eye, cameIn, time, dt) {
  const now = [];
  for (const f of finds) {
    if (f.found) continue;
    f.seenFor = seen(eye, f) && (!f.closer || cameIn) ? f.seenFor + dt : 0;
    if (f.seenFor >= FIND_HOLD) {
      f.found = true;
      f.foundAt = time;
      now.push(f);
    }
  }
  return now;
}

// Cubes that hang in the air and turn, two of them out in front of the glass. They hide
// nothing as far as the finding goes, and hang clear of every light's line.
export const FLOATERS = [
  { at: [-0.21, 0.09, -0.45], size: 0.05, spin: 0.4, colour: rgb(255, 80, 200) },
  { at: [0.17, 0.1, -0.3], size: 0.04, spin: -0.55, colour: rgb(80, 230, 255) },
  { at: [0.05, 0.11, 0.1], size: 0.03, spin: 0.7, colour: rgb(255, 190, 70) },
  { at: [-0.25, 0.04, 0.14], size: 0.022, spin: -0.8, colour: rgb(180, 120, 255) },
  { at: [0.27, 0.06, -0.7], size: 0.06, spin: 0.25, colour: rgb(255, 120, 90) },
];
