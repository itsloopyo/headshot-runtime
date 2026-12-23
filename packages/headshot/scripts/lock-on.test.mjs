// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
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
  style = { setProperty: (k, v, priority) => (this.props[k] = priority ? `${v} !${priority}` : v) };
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
  Object.defineProperty(globalThis, 'navigator', { value: { languages: ['en-GB'] }, configurable: true });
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
  assert.deepEqual(words(), ['Looking for your face', 'Make sure the camera can see you.']);
  Object.assign(t, { tracking: true, lockOn: 0.5 });
  draw(50);
  assert.deepEqual(words(), ['Hold still and look at the dot', '']);
  assert.equal(screen().props['--near'], '0.500');
  t.lockOn = 1;
  draw(50);
  assert.deepEqual(words(), ['Tracking', '']);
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
  assert.equal(words()[0], 'Hold still and look at the dot');
  draw(200);
  assert.equal(words()[0], 'Looking for your face');
});

test('a head seen for 6 seconds with no lock is told the app\'s other way, in the app\'s words', () => {
  const t = tracker({ tracking: true });
  lockOn(t, { text: { still: 'Stillhalten', stillMore: 'Gleich', stuckMore: 'Oder F9' } });
  draw(5900);
  assert.deepEqual(words(), ['Stillhalten', 'Gleich']);
  draw(300);
  assert.deepEqual(words(), ['Stillhalten', 'Oder F9']);
});

test('the colours and font given are set on the screen over the page\'s own, and those not given are left to the page', () => {
  lockOn(tracker(), { ink: 'white', backdrop: 'rgb(0 0 40 / 0.7)', font: 'Georgia, serif' });
  assert.deepEqual(screen().props, { '--headshot-ink': 'white !important', '--headshot-backdrop': 'rgb(0 0 40 / 0.7) !important', '--headshot-font': 'Georgia, serif !important', '--near': '0' });
});

test('the words are in the browser\'s first language the package has, else English', () => {
  navigator.languages = ['xx-YY', 'fr-CA', 'de'];
  lockOn(tracker());
  draw(50);
  assert.deepEqual(words(), ['Recherche de votre visage', 'Vérifiez que la caméra peut vous voir.']);
});

test('a language given wins over the browser\'s, Chinese is told apart by its script or region, and words given win over all', () => {
  for (const [language, want] of [['de-AT', 'Dein Gesicht wird gesucht'], ['pt_BR', 'Procurando seu rosto'], ['zh-TW', '正在尋找你的臉'], ['zh-Hant-HK', '正在尋找你的臉'], ['zh-CN', '正在寻找你的脸'], ['zh', '正在寻找你的脸'], ['xx', 'Looking for your face']]) {
    document.body.children = [];
    lockOn(tracker(), { language });
    draw(50);
    assert.equal(words()[0], want, language);
  }
  document.body.children = [];
  lockOn(tracker(), { language: 'de', text: { looking: 'Wo bist du?', lookingMore: '' } });
  draw(50);
  assert.deepEqual(words(), ['Wo bist du?', 'Achte darauf, dass die Kamera dich sehen kann.'], 'and an empty one is the package\'s');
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
  assert.equal(screen(parent).props['--headshot-accent'], 'red !important');
  draw(50);
  stop.abort();
  assert.equal(screen(parent), undefined);
  assert.equal(await locked, false);
  assert.equal(await lockOn(tracker(), { signal: stop.signal }), false);
  assert.equal(screen(), undefined);
});
