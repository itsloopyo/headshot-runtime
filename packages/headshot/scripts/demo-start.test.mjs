// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The demo page's start (demo/app.js), by the two choices it takes from demo/shared.js.
//
//     node --test scripts/demo-start.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { startableOn, toldLastRun } from '../demo/shared.js';

test('a start with no loaded tracker left and no field of view set asks for a new tracker', () => {
  assert.equal(startableOn(null, undefined), false);
  assert.equal(startableOn(null, 72), false);
});

test('the loaded tracker is started only on its own field of view, and once', () => {
  const loaded = (fovDeg, startable = true) => ({ fovDeg, tracker: { startable } });
  assert.equal(startableOn(loaded(undefined), undefined), true);
  assert.equal(startableOn(loaded(72), 72), true);
  assert.equal(startableOn(loaded(undefined), 72), false);
  assert.equal(startableOn(loaded(undefined, false), undefined), false);
});

const run = { from: 1000, at: 4000, backend: null, ended: false, seconds: [] };

test('a run that ended on an error is not told after a refresh', () => {
  assert.equal(toldLastRun({ ...run, ended: true, error: 'prepared is null' }), '');
  assert.equal(toldLastRun({ ...run, ended: true }), '');
  assert.equal(toldLastRun(null), '');
});

test('a run cut off with its page is told', () => {
  assert.equal(toldLastRun(run), 'The last run ended unexpectedly while the tracker was loading, 3 s after Start was pressed.');
  const second = { t: 2, doing: 'drive play', tracking: true, hz: 30, poseMs: 7, frame: '1280x720', screen: 0, head: 300, tilt: '' };
  assert.equal(
    toldLastRun({ ...run, backend: 'wasm', seconds: [second] }),
    'The last run (wasm) ended unexpectedly about 3 s after Start was pressed. Its last seconds:\n2 s drive play, tracking, 30 Hz, pose 7 ms, head 300 px, 1280x720, screen 0 deg',
  );
});
