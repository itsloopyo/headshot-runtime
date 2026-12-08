// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The lock-on screen (src/lock-on.ts) in Node, against a tracker the test plays and the little of
// a page it needs, with a clock the test moves.
//
//     node --test scripts/lock-on.test.mjs

import assert from 'node:assert/strict';
import { beforeEach, test } from 'node:test';
import { lockOn } from '../dist/lock-on.js';

let now, frames;

class Element {
  children = [];
  classes = new Set();
  props = {};
  attributes = {};
  parent = null;
  textContent = '';
  popover = null;
  shown = false;
  constructor(name) {
    this.name = name;
  }
  classList = { add: (c) => this.classes.add(c) };
  style = { setProperty: (k, v) => (this.props[k] = v) };
  setAttribute(k, v) {
    this.attributes[k] = v;
  }
  append(...children) {
    for (const c of children) c.parent = this;
    this.children.push(...children);
  }
  attachShadow() {
    return (this.shadow = new Element('root'));
  }
  showPopover() {
    this.shown = true;
  }
  remove() {
    this.parent.children.splice(this.parent.children.indexOf(this), 1);
  }
}

globalThis.CSSStyleSheet = class {
  replaceSync() {}
};
globalThis.requestAnimationFrame = (f) => frames.push(f);
globalThis.cancelAnimationFrame = (id) => (frames[id - 1] = () => {});
Object.defineProperty(globalThis, 'performance', { value: { now: () => now } });

beforeEach(() => {
  now = 1000;
  frames = [];
  globalThis.document = { addEventListener() {}, removeEventListener() {}, body: new Element('body'), createElement: (n) => new Element(n), createElementNS: (_, n) => new Element(n) };
});

/** The page drawn every 50 ms for `ms`. */
function draw(ms) {
  for (const until = now + ms; now < until; ) {
    now += 50;
    for (const f of frames.splice(0)) f();
  }
}
const screen = (parent = document.body) => parent.children[0];
const words = (parent) => screen(parent).shadow.children[1].children.map((e) => e.textContent);
const tracker = (over) => ({ lockOn: 0, tracking: false, stopped: false, ...over });

test('says what to do, fills with the lock, and is gone once locked on', async () => {
  const t = tracker();
  const locked = lockOn(t);
  assert.equal(screen().shown, true, 'over a full-screen game');
  draw(50);
  assert.deepEqual(words(), ['Looking for you', 'Make sure the camera can see your face.']);
  Object.assign(t, { tracking: true, lockOn: 0.5 });
  draw(50);
  assert.deepEqual(words(), ['Look here and keep still', '']);
  assert.equal(screen().props['--near'], '0.500');
  t.lockOn = 1;
  draw(50);
  assert.deepEqual(words(), ['Locked on', '']);
  assert.ok(screen().classes.has('locked'));
  draw(650);
  assert.ok(screen(), 'still up');
  draw(100);
  assert.equal(screen(), undefined);
  assert.equal(await locked, true);
});

test('a centre already there shows nothing', async () => {
  assert.equal(await lockOn(tracker({ lockOn: 1 })), true);
  assert.equal(screen(), undefined);
});

test('a flicker of the head changes no words, and a head gone does', () => {
  const t = tracker({ tracking: true });
  lockOn(t);
  draw(100);
  t.tracking = false;
  draw(400);
  assert.equal(words()[0], 'Look here and keep still');
  draw(200);
  assert.equal(words()[0], 'Looking for you');
});

test('a head seen for 6 seconds with no lock is told the app\'s other way, in the app\'s words', () => {
  const t = tracker({ tracking: true });
  lockOn(t, { text: { still: 'Stillhalten', stillMore: 'Gleich', stuckMore: 'Oder F9' } });
  draw(5900);
  assert.deepEqual(words(), ['Stillhalten', 'Gleich']);
  draw(300);
  assert.deepEqual(words(), ['Stillhalten', 'Oder F9']);
});

test('a tracker that stops, before or during, gives false and takes the screen down', async () => {
  assert.equal(await lockOn(tracker({ stopped: true, lockOn: 1 })), false);
  const t = tracker();
  const locked = lockOn(t);
  draw(100);
  t.stopped = true;
  draw(50);
  assert.equal(screen(), undefined);
  assert.equal(await locked, false);
});

test('a signal takes the screen down at once, in the parent it was given', async () => {
  const stop = new AbortController(), parent = new Element('div');
  const locked = lockOn(tracker(), { parent, signal: stop.signal, accent: 'red' });
  assert.equal(screen(parent).shown, false);
  assert.equal(screen(parent).props['--accent'], 'red');
  draw(50);
  stop.abort();
  assert.equal(screen(parent), undefined);
  assert.equal(await locked, false);
  assert.equal(await lockOn(tracker(), { signal: stop.signal }), false);
  assert.equal(screen(), undefined);
});
