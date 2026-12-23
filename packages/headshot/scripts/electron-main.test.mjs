// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// An Electron main process's end of the native tracker (src/host/electron-main.js), run in
// Node against the built package with Electron's parts played by the test and the program by
// a shell script that writes a line every 20 ms until its input closes.
//
//     node --test scripts/electron-main.test.mjs

import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { test } from 'node:test';
import { serveHeadTracker } from '../dist/host/electron-main.js';

const { headTrackerHost } = createRequire(import.meta.url)('../dist/host/electron-preload.cjs');

/** A package folder whose tracker is the script; `ended` is written when its input closes. */
function fakeDir() {
  const dir = mkdtempSync(join(tmpdir(), 'headshot-electron-'));
  const system = join(dir, `${process.platform}-${process.arch}`);
  mkdirSync(system);
  mkdirSync(join(dir, 'models'));
  writeFileSync(join(system, 'libonnxruntime.so'), '');
  const program = join(system, 'headshot-tracker');
  // (Each line it is sent it writes back as {"type":"heard","line":...}, so a test sees what reached it.)
  writeFileSync(program, `#!/bin/sh\n(while :; do echo '{"type":"tick"}'; sleep 0.02; done) &\nwhile IFS= read -r l; do printf '{"type":"heard","line":"%s"}\\n' "$l"; done\nkill $!\ntouch '${join(dir, 'ended')}'\n`);
  chmodSync(program, 0o755);
  return dir;
}

function fakeIpc() {
  const handlers = new Map();
  return { handlers, handle: (channel, f) => handlers.set(channel, f), on: (channel, f) => handlers.set(channel, f) };
}

/** A frame as Electron's WebFrameMain has it: a line sent to it once it is gone is dropped, with a warning. */
function fakeFrame(id) {
  return {
    frameTreeNodeId: id,
    lines: [],
    gone: false,
    detached: false,
    isDestroyed() {
      return this.gone;
    },
    send(_channel, _number, line) {
      if (!this.gone && !this.detached) this.lines.push(JSON.parse(line));
    },
  };
}

function fakeContents() {
  const contents = new EventEmitter();
  contents.isDestroyed = () => false;
  return contents;
}

const until = async (what, done) => {
  for (let i = 0; i < 200; i++) {
    if (done()) return;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  assert.fail(`waited 2 s for ${what}`);
};

/** Served for test `t`, every tracker ended when it ends, failed or not. */
async function opened(t, allow) {
  const dir = fakeDir();
  const ipc = fakeIpc();
  const served = serveHeadTracker({ ipcMain: ipc, dir, allow });
  t.after(() => served.close());
  const contents = fakeContents();
  const open = (frame) => ipc.handlers.get('headshot:open')({ sender: contents, senderFrame: frame });
  const send = (frame, line) => ipc.handlers.get('headshot:send')({ sender: contents, senderFrame: frame }, line);
  const close = (frame) => ipc.handlers.get('headshot:close')({ sender: contents, senderFrame: frame });
  return { contents, open, send, close, ended: () => existsSync(join(dir, 'ended')) };
}

test('a frame taken out of the page, or left behind by its parent loaded afresh, ends the tracker it started', async (c) => {
  for (const goes of [(frame) => (frame.gone = true), (frame) => (frame.detached = true)]) {
    const t = await opened(c);
    const frame = fakeFrame(7);
    assert.ok(await t.open(frame));
    await until('a line', () => frame.lines.length > 0);
    goes(frame);
    await until('the tracker to end', t.ended);
  }
});

test('a request from a frame already gone starts nothing', async (c) => {
  const t = await opened(c);
  assert.equal(await t.open(null), false);
});

test("a frame loaded afresh ends its tracker and is told, another frame's load does not", async (c) => {
  const t = await opened(c);
  const frame = fakeFrame(7);
  await t.open(frame);
  await until('a line', () => frame.lines.length > 0);
  t.contents.emit('did-start-navigation', { isSameDocument: false, isMainFrame: false, frame: { frameTreeNodeId: 8 } });
  t.contents.emit('did-start-navigation', { isSameDocument: true, isMainFrame: false, frame: { frameTreeNodeId: 7 } });
  const seen = frame.lines.length;
  await until('more lines', () => frame.lines.length > seen);
  assert.ok(!t.ended());
  t.contents.emit('did-start-navigation', { isSameDocument: false, isMainFrame: false, frame: { frameTreeNodeId: 7 } });
  assert.deepEqual(frame.lines.at(-1), { type: 'exited', message: 'the native tracker was ended as its page was left' });
  await until('the tracker to end', t.ended);
});

test('a tracker taken by another frame of the page is told, and one started again by its own frame is not', async (c) => {
  const t = await opened(c);
  const first = fakeFrame(7);
  await t.open(first);
  await t.open(first);
  assert.ok(!first.lines.some((line) => line.type === 'exited'));
  const second = fakeFrame(8);
  await t.open(second);
  assert.deepEqual(first.lines.at(-1), { type: 'exited', message: 'the native tracker was ended as another frame of the page started it' });
  await until('a line to the second frame', () => second.lines.length > 0);
});

test('a program that cannot be started is told to the page, through the preload, with why', async (c) => {
  const dir = fakeDir();
  chmodSync(join(dir, `${process.platform}-${process.arch}`, 'headshot-tracker'), 0o644);
  const ipc = fakeIpc();
  const served = serveHeadTracker({ ipcMain: ipc, dir });
  c.after(() => served.close());
  // Electron's parts: a request comes to the main process as a task of its own, the reply to an invoke is sent once
  // the handler's result is awaited, and it and the lines reach the page in the order they were sent.
  const deliver = (f) => setImmediate(f);
  let onLine = null;
  const frame = { frameTreeNodeId: 7, isDestroyed: () => false, detached: false, send: (_channel, number, line) => deliver(() => onLine?.({}, number, line)) };
  const event = { sender: fakeContents(), senderFrame: frame };
  const ipcRenderer = {
    removeAllListeners: () => (onLine = null),
    on: (_channel, f) => (onLine = f),
    invoke: (channel) => new Promise((resolve) => setImmediate(async () => deliver(resolve.bind(null, await ipc.handlers.get(channel)(event))))),
    send: () => {},
  };
  const got = [];
  assert.equal(await headTrackerHost(ipcRenderer).open((line) => got.push(JSON.parse(line))), true);
  await until('the page to be told', () => got.length > 0);
  assert.equal(got[0].type, 'exited');
  assert.match(got[0].message, /could not be started: spawn .* EACCES/);
});

test('only the frame that started the tracker commands it or ends it, and commands it only while the app allows it', async (c) => {
  let allowed = true;
  const t = await opened(c, () => allowed);
  const owner = fakeFrame(7);
  const other = fakeFrame(8);
  await t.open(owner);
  const heard = () => owner.lines.filter((line) => line.type === 'heard').map((line) => line.line);
  t.send(other, 'from-the-other-frame');
  t.close(other);
  t.send(owner, 'from-its-own-frame');
  await until('its own line to reach the tracker', () => heard().length > 0);
  assert.deepEqual(heard(), ['from-its-own-frame']);
  allowed = false;
  t.send(owner, 'once-refused');
  await until('the refusal to be told', () => owner.lines.some((line) => line.type === 'error'));
  assert.match(owner.lines.find((line) => line.type === 'error').message, /no longer lets this page command/);
  allowed = true;
  t.send(owner, 'allowed-again');
  await until('the next line to reach the tracker', () => heard().length > 1);
  assert.deepEqual(heard(), ['from-its-own-frame', 'allowed-again']);
  assert.ok(!t.ended());
  // (A page the app refuses since it started can still end its own tracker.)
  allowed = false;
  t.close(owner);
  await until('the tracker to end', t.ended);
});
