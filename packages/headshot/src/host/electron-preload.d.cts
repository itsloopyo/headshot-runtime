// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

/** The parts of Electron's `ipcRenderer` this uses. */
interface IpcRenderer {
  on(channel: string, listener: (event: any, ...args: any[]) => void): unknown;
  removeAllListeners(channel: string): unknown;
  invoke(channel: string, ...args: any[]): Promise<any>;
  send(channel: string, ...args: any[]): void;
}

/** The package's `NativeHost`, over Electron's `ipcRenderer`, to the main process's `serveHeadTracker`. */
export declare function headTrackerHost(ipcRenderer: IpcRenderer): import('../index.js', { with: { 'resolution-mode': 'import' } }).NativeHost;
