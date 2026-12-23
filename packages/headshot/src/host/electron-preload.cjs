// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The page's end of the native tracker in an Electron app, for the app's preload script to
// hand to the page:
//
//     const { contextBridge, ipcRenderer } = require('electron');
//     contextBridge.exposeInMainWorld('headTracker', require('…/host/electron-preload.cjs').headTrackerHost(ipcRenderer));
//
// and the page gives `window.headTracker` to startHeadTracker as `native`. A sandboxed preload
// script cannot require a file: it has these few lines in it instead.

/** The package's `NativeHost`, over Electron's `ipcRenderer`, to the main process's `serveHeadTracker`. */
exports.headTrackerHost = (ipcRenderer) => ({
  open: async (listener) => {
    // Each tracker's lines come with its number: until this one's is known, and for any other, a line is one an
    // earlier tracker wrote that was still on its way, and is dropped.
    let mine;
    ipcRenderer.removeAllListeners('headshot:line');
    ipcRenderer.on('headshot:line', (_event, number, line) => {
      if (number === mine) listener(line);
    });
    const number = await ipcRenderer.invoke('headshot:open');
    if (number === false) return false;
    mine = number;
    return true;
  },
  send: (line) => ipcRenderer.send('headshot:send', line),
  close: () => ipcRenderer.send('headshot:close'),
  cameras: () => ipcRenderer.invoke('headshot:cameras'),
});
