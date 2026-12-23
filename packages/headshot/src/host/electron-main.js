// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// An Electron app's end of the native tracker: its main process starts the program for a page
// that asks, passes the tracker's lines to the page and the page's to the tracker, and ends
// it when the page is done with it or gone. The page's end is the `NativeHost` the app's
// preload script gives it (electron-preload.cjs, or the few lines in the README).

import { nativeCameras, startNativeTracker } from './index.js';

/** A line from a page is a command of a few fields (the longest a kept centre, of a few hundred characters): anything this long is not one. */
const MOST_LINE = 65_536;

/**
 * Serves the native tracker to the app's pages. `ipcMain` is Electron's; `allow`, given each
 * request's event, says whether that page may use the tracker (all may, unset; a command it
 * refuses is answered with an error, which ends that page's tracker); `dir` is this
 * folder, where the app has moved it; `tracker` 'vision' starts the Vision tracker in place of
 * the Headshot one where it is there (macOS: index.js). Returns `close`, which ends every
 * tracker started.
 *
 * A page can only start the tracker, send it the tracker's own commands and end it: it names
 * no files and no program. But a page that may use it can turn the camera on and read the
 * head's pose and the cameras' names without Electron's own permission checks being asked, so
 * an app that shows pages it did not write gives `allow`.
 */
export function serveHeadTracker({ ipcMain, allow = () => true, dir, tracker }) {
  /** The tracker each page has started, by its WebContents: the tracker, the frame that started it, and how to send that frame a line. */
  const trackers = new Map();
  const watched = new WeakSet();
  /** Each tracker started has a number, sent with its lines: a line still on its way to the page when the page
   *  starts another is then known for the old tracker's, and is not taken for the new one's. */
  let count = 0;
  const tell = (contents, its, line) => {
    if (trackers.get(contents) === its) its.send(line);
  };
  /** Ends a page's tracker. Unless the page asked, it is told (a page may live on: a navigation begun is not always made). */
  const close = (contents, why) => {
    const its = trackers.get(contents);
    if (!its) return;
    if (why) tell(contents, its, JSON.stringify({ type: 'exited', message: why }));
    trackers.delete(contents);
    its.tracker.stop();
  };

  // Resolves to the tracker's number, or false where there is no native tracker for this machine (or the page may not use it).
  ipcMain.handle('headshot:open', (event) => {
    if (!allow(event)) return false;
    const contents = event.sender;
    // (To the frame that asked, which need not be the window's main one.)
    const frame = event.senderFrame;
    // (Gone already, by the time the request is handled: there is no one to start it for.)
    if (!frame) return false;
    const frameId = frame.frameTreeNodeId;
    // (Another frame's tracker is told it was ended: that frame did not ask.)
    close(contents, trackers.has(contents) && trackers.get(contents).frameId !== frameId ? 'the native tracker was ended as another frame of the page started it' : undefined);
    const number = ++count;
    const mine = {
      tracker: null,
      frameId,
      send: (line) => {
        // (A frame taken out of the page, or one inside it whose parent was loaded afresh, gets no navigation
        // event of its own, and Electron only warns of a line sent to it: its tracker goes with it here.)
        if (frame.isDestroyed() || frame.detached) return close(contents);
        frame.send('headshot:line', number, line);
      },
    };
    mine.tracker = startNativeTracker({
      dir,
      tracker,
      onLine: (line) => tell(contents, mine, line),
      onExit: (why) => {
        if (trackers.get(contents) !== mine) return;
        trackers.delete(contents);
        // (After the reply to the open: a program that could not be started ends before the page has its tracker's
        // number, and the preload drops a line that comes before it.)
        if (why !== null) {
          setImmediate(() => {
            if (!frame.isDestroyed() && !frame.detached) frame.send('headshot:line', number, JSON.stringify({ type: 'exited', message: why }));
          });
        }
      },
    });
    if (!mine.tracker) return false;
    trackers.set(contents, mine);
    if (!watched.has(contents)) {
      watched.add(contents);
      contents.on('destroyed', () => close(contents));
      contents.on('render-process-gone', () => close(contents));
      // (A page loaded afresh never ends the tracker the page before it started, nor a frame loaded afresh the one it started.)
      contents.on('did-start-navigation', (details) => {
        if (details.isSameDocument) return;
        const its = trackers.get(contents);
        if (its && (details.isMainFrame || details.frame?.frameTreeNodeId === its.frameId)) close(contents, 'the native tracker was ended as its page was left');
      });
    }
    return number;
  });
  /** The tracker `event`'s frame started: another frame of the page neither commands it nor ends it. */
  const theirs = (event) => {
    const its = trackers.get(event.sender);
    return its && its.frameId === event.senderFrame?.frameTreeNodeId ? its : undefined;
  };
  ipcMain.on('headshot:send', (event, line) => {
    const its = theirs(event);
    if (!its) return;
    // (Said, not dropped: a recenter or a centre left unanswered would wait on the page for good.)
    if (!allow(event)) {
      return tell(event.sender, its, JSON.stringify({ type: 'error', message: 'the app no longer lets this page command the native tracker' }));
    }
    if (typeof line !== 'string' || line.length > MOST_LINE || /[\r\n]/.test(line)) {
      return tell(event.sender, its, JSON.stringify({ type: 'error', message: 'the page sent the native tracker something that is not a line of a command' }));
    }
    its.tracker.send(line);
  });
  // (Not asked of `allow`: an end takes nothing from the app, and a page refused since it started must still be able to let the camera go.)
  ipcMain.on('headshot:close', (event) => {
    if (theirs(event)) close(event.sender);
  });
  ipcMain.handle('headshot:cameras', (event) => (allow(event) ? nativeCameras(dir, tracker) : null));

  return {
    close() {
      for (const contents of [...trackers.keys()]) close(contents, 'the native tracker was ended by the app');
    },
  };
}
