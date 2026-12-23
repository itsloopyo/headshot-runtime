// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

/** The parts of Electron's `ipcMain` this uses. */
interface IpcMain {
  handle(channel: string, listener: (event: any, ...args: any[]) => unknown): void;
  on(channel: string, listener: (event: any, ...args: any[]) => void): unknown;
}

/**
 * Serves the native tracker to the app's pages. `ipcMain` is Electron's; `allow`, given each
 * request's event, says whether that page may use the tracker (all may, unset; a command it
 * refuses is answered with an error, which ends that page's tracker); `dir` is this
 * folder, where the app has moved it; `tracker` 'vision' starts the Vision tracker in place of
 * the Headshot one where it is there (macOS). Returns `close`, which ends every tracker started.
 */
export function serveHeadTracker(options: { ipcMain: IpcMain; allow?: (event: any) => boolean; dir?: string; tracker?: 'onnx' | 'vision' }): { close(): void };
