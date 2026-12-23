// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

/** The Headshot tracker (on ONNX Runtime), or on macOS Apple's Vision framework. */
export type TrackerKind = 'onnx' | 'vision';

export type NativeTrackerFiles =
  | { tracker: 'onnx'; program: string; onnxruntime: string; models: string }
  | { tracker: 'vision'; program: string };

export interface NativeTracker {
  /** A line for the tracker. */
  send(line: string): void;
  /** Ends it: its input is closed, at which it lets the camera go and stops, and it is killed if it has not. */
  stop(): void;
}

/**
 * The native tracker's files for this machine, or null where the package holds none for it.
 * `dir` is this folder where the app has moved it; `tracker` 'vision' asks for the Vision
 * tracker where there is one, and gives the Headshot tracker's files where there is not.
 */
export function nativeTrackerFiles(dir?: string, tracker?: TrackerKind): NativeTrackerFiles | null;

/**
 * Starts the native tracker; null where the package holds none for this machine. `onLine` is
 * called with each line it writes (JSON, for the page: see the package's `NativeHost`), and
 * `onExit` once when it has ended: with why, if it ended by itself, or null after `stop()`.
 */
export function startNativeTracker(options: { dir?: string; tracker?: TrackerKind; onLine: (line: string) => void; onExit: (why: string | null) => void }): NativeTracker | null;

/** The cameras the native tracker can open, the system's default first; null where the package holds no tracker for this machine. */
export function nativeCameras(dir?: string, tracker?: TrackerKind): Promise<{ id: string; label: string }[] | null>;
