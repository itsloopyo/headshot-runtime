// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The window's room (demo/window-world.js): each light is out of sight of a head held still,
// comes into sight with its own move, and is found once it has been seen for long enough.
// The room's units are metres on a 60 cm wide 16:9 picture. A smaller screen at the same
// distance puts the eye further back in them, and makes a centimetre of the head's more of
// them: about `ez / 0.6` for a viewer 60 cm away, which the moves here are scaled by. The eyes
// tried run from a 70 cm screen seen from 64 cm (0.55) to a 33 cm laptop screen from 60 (1.1).
//
//     node --test scripts/demo-window.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { OPENING } from '../demo/offaxis.js';
import { FIND_HOLD, FIND_SIZE, FINDS, GLOW_SIZE, look, newFinds, seen } from '../demo/window-world.js';

const RESTS = [0.55, 0.7, 0.9, 1.1];
const REST = [0, 0, 0.6];
const byName = (name) => FINDS.find((f) => f.name === name);
// The eye moved by (x, y, z) centimetres of the head's from a rest `ez` out.
const moved = ([x, y, z], ez = 0.6) => {
  const k = ez / 0.6;
  return [(x * k) / 100, (y * k) / 100, ez + (z * k) / 100];
};

// The middle of a light, the corners of its cube and the edge of its glow.
function lightPoints(find) {
  const points = [find.at];
  for (const reach of [FIND_SIZE * Math.sqrt(3), GLOW_SIZE]) {
    for (const d of [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1], [1, 1, 1], [1, 1, -1], [1, -1, 1], [1, -1, -1], [-1, 1, 1], [-1, 1, -1], [-1, -1, 1], [-1, -1, -1]]) {
      const n = Math.hypot(...d);
      points.push(find.at.map((v, k) => v + (d[k] / n) * reach));
    }
  }
  return points;
}
const anyOf = (eye, find) => lightPoints(find).some((p) => seen(eye, { at: p }));

test('the room fills a 60 cm 16:9 picture', () => {
  assert.equal(OPENING.halfWidth * 2, 0.6);
  assert.ok(Math.abs(OPENING.halfWidth / OPENING.halfHeight - 16 / 9) < 1e-9);
});

test('no part of a hidden light shows to a head that wobbles up to 1.5 cm from the centre', () => {
  for (const ez of RESTS) {
    for (const f of FINDS.filter((f) => !f.closer)) {
      for (const x of [-1.5, 0, 1.5]) for (const y of [-1.5, 0, 1.5]) for (const z of [-1.5, 0, 1.5]) {
        assert.ok(!anyOf(moved([x, y, z], ez), f), `${f.name} shows from (${x}, ${y}, ${z}) cm, rest ${ez}`);
      }
    }
  }
});

for (const [name, move] of [
  ['over the wall', [0, 9, 0]],
  ['under the table', [0, -10, 0]],
  ['behind the column', [-8, 0, 0]],
  ['behind the column', [8, 0, 0]],
  ['beside the doorway', [8, 0, 0]],
]) {
  test(`a move of (${move}) cm shows the light ${name} from every rest`, () => {
    for (const ez of RESTS) assert.ok(seen(moved(move, ez), byName(name)), `rest ${ez}`);
  });
}

test('each move shows its own light and not the others', () => {
  for (const ez of RESTS) {
    for (const [move, own] of [[[0, 9, 0], 'over the wall'], [[0, -10, 0], 'under the table'], [[8, 0, 0], 'beside the doorway'], [[-8, 0, 0], 'behind the column'], [[0, 0, -20], null]]) {
      for (const f of FINDS.filter((f) => !f.closer && f.name !== own && !(own === 'beside the doorway' && f.name === 'behind the column'))) {
        assert.ok(!seen(moved(move, ez), f), `${move} shows ${f.name}, rest ${ez}`);
      }
    }
  }
});

test('the end of the hall is in sight from the centre, and is found only by coming in close', () => {
  const finds = newFinds(), hall = finds.find((f) => f.closer);
  assert.ok(seen(REST, hall));
  for (let t = 0; t < 2; t += 0.05) look(finds, REST, false, t, 0.05);
  assert.ok(!hall.found);
  for (let t = 0; t < 1; t += 0.05) look(finds, moved([0, 0, -15]), true, t, 0.05);
  assert.ok(hall.found);
});

test('a light is found once seen for long enough without a break, and only once', () => {
  const finds = newFinds(), wall = finds.find((f) => f.name === 'over the wall'), up = moved([0, 9, 0]);
  const steps = Math.ceil(FIND_HOLD / 0.05);
  for (let i = 0; i < steps - 1; i++) look(finds, up, false, i * 0.05, 0.05);
  look(finds, REST, false, 1, 0.05);
  assert.equal(wall.seenFor, 0);
  let found = [];
  for (let i = 0; i < steps; i++) found = found.concat(look(finds, up, false, 2 + i * 0.05, 0.05));
  assert.deepEqual(found.map((f) => f.name), ['over the wall']);
  assert.ok(wall.found);
  assert.deepEqual(look(finds, up, false, 3, 0.05), []);
});
