// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The canvas the demos draw on (demo/gfx.js).
//
//     node --test scripts/demo-canvas.test.mjs

import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { test } from 'node:test';

// The page's import map, in short: createRenderer is given no context here, so it stops before it uses three.js.
registerHooks({
  resolve: (name, context, next) => (name.startsWith('three') ? { url: 'data:text/javascript,export const GLTFLoader = 0, HDRLoader = 0, mergeGeometries = 0;', shortCircuit: true } : next(name, context)),
});

globalThis.matchMedia = () => ({ matches: false });
const { createRenderer } = await import('../demo/gfx.js');

function askedOn(userAgent) {
  Object.defineProperty(globalThis, 'navigator', { value: { userAgent }, configurable: true });
  let asked;
  assert.throws(() => createRenderer({ getContext: (kind, options) => ((asked = options), null) }), /WebGL 2/);
  return asked;
}

test('the canvas is asked for with low latency on Windows, and nowhere else', () => {
  assert.equal(askedOn('Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/150.0.0.0').desynchronized, true);
  assert.equal(askedOn('Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) Chrome/150.0.0.0').desynchronized, false);
});
