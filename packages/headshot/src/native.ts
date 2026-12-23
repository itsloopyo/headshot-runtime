// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The tracker as a program of its own beside a desktop app (crates/headshot-native), which the
// app starts and the page reaches through a NativeHost the app gives it. The program opens the
// camera and reads the head on native threads, so nothing the page draws or computes holds it
// up; the page is sent each pose, and draws between them as it does in the browser.

import { CentreRefusedError, checkFov, checkPoseReads, checkSmoothing, DEFAULT_POSE_READS, describe, namedSmoothing } from './checks.js';
import { type FrameReport, PoseFeed } from './feed.js';
import type { HeadTracker, PreparedHeadTracker, PrepareOptions, StartOptions } from './index.js';
import type { Camera, CameraTiltReport, PoseNet, PoseReads } from './types.js';

/**
 * How a page reaches the native tracker: given to the page by the app that hosts it. In
 * Electron, `serveHeadTracker` (this package's `host/electron-main.js`) is the app's end of it,
 * and the app's preload script hands the page this (README, "In an Electron app").
 */
export interface NativeHost {
  /** Its tracker has a field of view of its own (ARKit's): `setFov` changes nothing, and the centre stays. */
  fixedFov?: true;
  /**
   * Starts the native tracker, and calls `listener` with each line it writes. Resolves false
   * where the app has no native tracker for this machine. One runs at a time: opening again
   * ends the one before.
   */
  open(listener: (line: string) => void): Promise<boolean>;
  /** A line for the tracker. */
  send(line: string): void;
  /** Ends the tracker, which lets its camera go. */
  close(): void;
  /** The cameras the native tracker can open, in the order it tries them when none is named (on Windows, real cameras ahead of virtual ones such as NDI's); null where the app has no native tracker for this machine. */
  cameras(): Promise<Camera[] | null>;
}

/** What the native tracker writes, a line of JSON each; `exited` is the host's, when the program ends by itself. */
type FromNative =
  /** `smooths`: the Vision tracker's, true (its poses come smoothed, as every tracker's here do).
   *  `poseNet`: what reads the pose net, e.g. "core-ml-neuralengine" or "cpu"; `localizer`, `landmarkNet` and `laneLandmarkNet` the
   *  same of the localizer, the frame's landmark net (Core ML's only beside Core ML's pose net) and the lane's. */
  | { type: 'ready'; version: string; smooths?: boolean; poseNet?: string; localizer?: string; landmarkNet?: string; laneLandmarkNet?: string; cameraTilt?: boolean }
  | { type: 'started'; camera: Camera; width: number; height: number; fps: number }
  /** The camera did not open, and why. */
  | { type: 'start-failed'; message: string }
  | { type: 'centre-set' }
  | { type: 'centre-refused'; message: string }
  /** As the tracker worker's (assets/protocol.ts), with times on the program's own clock: `sentMs` is when it was written. */
  | ({ type: 'frame'; sentMs: number; sentWallMs?: number } & FrameReport)
  /** The camera stopped giving frames. */
  | { type: 'ended'; message: string }
  /** The camera's tilt measured and the centre levelled by it, or why it could not be. */
  | ({ type: 'camera-tilt' } & CameraTiltReport)
  /** The camera's tilt is being measured. */
  | { type: 'camera-tilt-measuring' }
  | { type: 'error'; message: string }
  | { type: 'exited'; message: string };

/** Another tracker was started on the same host, which ended this one's program. */
export class NativeTakenOver extends Error {}

/** How long the program is given to load its nets. They load in about a second, but on the first start after the
 *  program is built Core ML compiles them for the Neural Engine, which on a busy machine (a game painting its world as
 *  it starts) was measured at 20 to 30 s; and what is given up on is not the native tracker but a slower one in the
 *  page, for all the session. */
const READY_MS = 90_000;
/** How long the program is given to answer a short request (the kept centre). */
const ANSWER_MS = 20_000;
/** The span the least delay between the program's clock and the page's is kept over (see start). */
const OFFSET_SPAN_MS = 10_000;
/** How long a camera is given to open. A phone used as a webcam can take a few seconds, and the first time the player is asked whether the app may use the camera. */
const START_MS = 120_000;

/**
 * The tracker each host is running. A host runs one at a time, and opening another ends the
 * one before: so one that has been taken over must not end the host's tracker when it is
 * itself stopped or disposed.
 */
const running = new WeakMap<NativeHost, PreparedNative>();

/** Starts the native tracker and waits for its nets to load. Rejects where the host has none, or it does not come up. */
export async function prepareNative(host: NativeHost, options: PrepareOptions): Promise<PreparedNative> {
  const prepared = new PreparedNative(host);
  running.get(host)?.takenOver();
  running.set(host, prepared);
  let opened: boolean;
  try {
    opened = await host.open((line) => prepared.take(line));
  } catch (e) {
    prepared.dispose();
    throw new Error(`headshot: the native tracker could not be started: ${describe(e)}`);
  }
  if (!opened) {
    // (A host whose open was overtaken by another may say it has none: the other has the tracker.)
    if (prepared.failure instanceof NativeTakenOver) throw prepared.failure;
    prepared.dispose();
    throw new Error('headshot: the app has no native tracker for this machine');
  }
  // (Taken over, or failed, while the host started it.)
  if (prepared.failure) throw prepared.failure;
  // (A host may have passed on the program's "ready" before its open settled.)
  if (!prepared.ready) await prepared.reply(READY_MS, 'load its nets', (m) => (m.type === 'ready' ? true : undefined));
  try {
    if (options.fovDeg !== undefined) prepared.send({ type: 'fov', fovDeg: options.fovDeg });
    if (options.smoothing) prepared.send({ type: 'smoothing', ...namedSmoothing(options.smoothing) });
    if (options.poseReads !== undefined) prepared.setPoseReads(options.poseReads);
  } catch (e) {
    // (A host that throws, such as the ARKit host refusing a smoothing, would otherwise leave its tracker open.)
    prepared.dispose();
    throw e;
  }
  return prepared;
}

export class PreparedNative implements PreparedHeadTracker {
  readonly backend = 'native' as const;
  readonly simd = null;
  readonly cpuWorkers = 0;
  private state: 'ready' | 'opening' | 'running' | 'disposed' = 'ready';
  /** Why it can no longer start, if the program failed while it waited. */
  private broken: Error | null = null;
  /** Where the program's next message goes. */
  private on: (m: FromNative) => void;
  /** The program has said its nets are loaded. */
  ready = false;
  /** The headshot-native program, which says what reads its pose net, reads with pose-c5; ARKit and Vision read with no
   *  pose net of the package's. Known once the program is ready. */
  poseNet: PoseNet | null = null;
  /** The program measures the camera's tilt (its ready line's `cameraTilt`), and takes a `camera-tilt` command saying
   *  whether to; a program from before it says nothing of it, and is sent no such command. */
  private measuresTilt = false;
  /** Where the program's camera-tilt lines go once started; until then they are kept, as they may come while a start
   *  waits on its kept centre. */
  private tiltTo: ((report: CameraTiltReport) => void) | null = null;
  private tiltHeard: CameraTiltReport[] = [];
  /** The pose reads the program was last sent, if any. */
  private readsSent: PoseReads | null = null;
  /** Ends a wait for a reply, when the tracker is disposed of meanwhile. */
  private giveUp: ((e: Error) => void) | null = null;

  constructor(private readonly host: NativeHost) {
    this.on = this.waiting;
  }

  /** Between a reply and the start: nothing is expected, and a failure ends it. */
  private waiting = (m: FromNative): void => {
    if (m.type === 'ready') this.isReady(m);
    else if (m.type === 'error' || m.type === 'exited') this.breaks(new Error(`headshot: ${m.message}`));
  };

  private isReady(m: Extract<FromNative, { type: 'ready' }>): void {
    this.ready = true;
    this.poseNet = m.poseNet === undefined ? null : 'pose-c5';
    this.measuresTilt = m.cameraTilt === true;
  }

  /** The pose net's reads a frame: the program's own until it is sent others; null where it reads with no pose net. */
  get poseReads(): PoseReads | null {
    return this.poseNet === null ? null : (this.readsSent ?? DEFAULT_POSE_READS);
  }

  /** Sent to a program that reads with a pose net. One with none (ARKit, Vision) is sent nothing: it answers a
   *  command it does not know with an error, which would end the tracker. */
  setPoseReads(reads: PoseReads): void {
    if (this.poseNet === null) return;
    this.send({ type: 'pose-reads', reads });
    this.readsSent = reads;
  }

  /** Why it can no longer start, if it cannot. */
  get failure(): Error | null {
    return this.broken;
  }

  private breaks(e: Error): Error {
    this.broken ??= e;
    this.close();
    return e;
  }

  /** Ends the program, if it is still this tracker's. */
  private close(): void {
    if (running.get(this.host) !== this) return;
    running.delete(this.host);
    this.host.close();
  }

  /** Another tracker was opened on the host, which ended this one's program. */
  takenOver(): void {
    running.delete(this.host);
    const e = new NativeTakenOver('headshot: the native tracker was ended by another being started');
    this.broken ??= e;
    this.state = 'disposed';
    // (Whatever it was waiting for, or doing, ends with that.)
    if (this.giveUp) this.giveUp(e);
    else this.on({ type: 'exited', message: 'the native tracker was ended by another being started' });
  }

  take(line: string): void {
    let m: FromNative;
    try {
      m = JSON.parse(line);
    } catch {
      return void this.on({ type: 'error', message: `the native tracker wrote a line that is not JSON: ${line.slice(0, 200)}` });
    }
    if (m.type === 'camera-tilt' || m.type === 'camera-tilt-measuring') {
      const report: CameraTiltReport = m.type === 'camera-tilt-measuring' ? { measuring: true } : (({ type: _, ...r }) => r)(m);
      if (this.tiltTo) this.tiltTo(report);
      else this.tiltHeard.push(report);
      return;
    }
    this.on(m);
  }

  send(m: object): void {
    this.host.send(JSON.stringify(m));
  }

  /** The first message `accept` gives a value for. Rejects, and ends the tracker, if it fails first or says nothing in `ms`. */
  reply<T>(ms: number, doing: string, accept: (m: FromNative) => T | undefined): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const settle = (act: () => void) => {
        clearTimeout(late);
        this.on = this.waiting;
        this.giveUp = null;
        act();
      };
      this.giveUp = (e) => settle(() => reject(e));
      const late = setTimeout(() => settle(() => reject(this.breaks(new Error(`headshot: the native tracker did not ${doing} in ${ms / 1000} s`)))), ms);
      this.on = (m) => {
        if (m.type === 'error' || m.type === 'exited') return settle(() => reject(this.breaks(new Error(`headshot: ${m.message}`))));
        if (m.type === 'ready') this.isReady(m);
        let answer: T | undefined;
        try {
          answer = accept(m);
        } catch (e) {
          return settle(() => reject(e));
        }
        if (answer !== undefined) settle(() => resolve(answer));
      };
    });
  }

  get startable(): boolean {
    return this.state === 'ready' && !this.broken;
  }

  dispose(): void {
    this.state = 'disposed';
    this.close();
    // (A start still waiting on the camera, or the player's leave to use it, ends now.)
    this.giveUp?.(new Error('headshot: the prepared tracker was disposed while its camera opened'));
  }

  async start(options: StartOptions): Promise<HeadTracker> {
    if (this.broken) throw this.broken;
    if (this.state !== 'ready') throw new Error(`headshot: a prepared tracker can start once, and this one is ${this.state === 'disposed' ? 'disposed' : 'started'}`);
    if (options.video) throw new Error('headshot: the native tracker opens the camera itself and cannot follow a video: prepare the tracker with backend "wasm" for that');
    this.state = 'opening';
    /** Thrown for a camera that did not open, which leaves the tracker to be started again. */
    class CameraFailed extends Error {}
    this.tiltHeard = [];
    try {
      if (this.measuresTilt) this.send({ type: 'camera-tilt', measure: options.cameraTilt !== false });
      this.send({ type: 'start', cameraId: options.cameraId ?? null });
      const started = await this.reply(START_MS, 'open the camera', (m) => {
        if (m.type === 'start-failed') throw new CameraFailed(`headshot: ${m.message}`);
        return m.type === 'started' ? m : undefined;
      });
      console.info(`headshot: the camera ${started.camera.label} gave ${started.width}x${started.height} at ${started.fps} fps, to the native tracker`);
      // (Given once the camera is open, as in the browser: a start whose camera did not open leaves no centre behind for the next.)
      if (options.centre !== undefined) {
        this.send({ type: 'centre', centre: options.centre });
        await this.reply(ANSWER_MS, 'answer for the kept centre', (m) => {
          if (m.type === 'centre-refused') throw new CentreRefusedError(`headshot: ${m.message}`);
          if (m.type === 'ended') throw new Error(`headshot: ${m.message}`);
          return m.type === 'centre-set' ? true : undefined;
        });
      }
    } catch (e) {
      if (e instanceof CameraFailed && !this.broken && this.state === 'opening') {
        this.state = 'ready';
        throw new Error(e.message);
      }
      // (Disposed while the camera opened, a centre refused, or the program failed: it is ended.)
      this.state = 'disposed';
      this.close();
      throw e;
    }
    // (Disposed while the camera opened.)
    if ((this.state as string) === 'disposed') {
      this.close();
      throw new Error('headshot: the prepared tracker was disposed while its camera opened');
    }
    this.state = 'running';

    const feed = new PoseFeed(options);
    this.tiltTo = (report) => feed.cameraTilt(report);
    for (const report of this.tiltHeard.splice(0)) feed.cameraTilt(report);
    const poseReads = () => this.poseReads;
    // From the program's clock to performance.now()'s. Both count the same seconds, so the true
    // difference does not change, and is the least seen between a message's writing and its
    // coming here: a message held up (a page busy for a second, then given a dozen at once)
    // only ever looks later. The least is kept over the last two spans of OFFSET_SPAN_MS, not
    // for good, so that clocks that did part (a machine put to sleep) come back together.
    let offsets = [Infinity, Infinity];
    let spanFrom = performance.now();

    const stop = () =>
      feed.stop(() => {
        this.on = () => {};
        this.close();
      });
    const fail = (e: Error) => {
      stop();
      if (options.onError) options.onError(e);
      else reportError(e);
    };
    this.on = (m) => {
      if (m.type === 'frame') {
        const now = performance.now();
        if (now - spanFrom >= OFFSET_SPAN_MS) {
          offsets = [offsets[1], Infinity];
          spanFrom = now;
        }
        offsets[1] = Math.min(offsets[1], now - m.sentMs);
        const offset = Math.min(offsets[0], offsets[1]);
        feed.frame(m, (pose) => {
          // Its age: from capture to sending on the program's own clock, and from sending to now on the wall clock,
          // which this page shares with it, so a line held up on the way shows as late however long it is held.
          // (The offset above cannot: a hold-up that never lets up would look like the clocks' difference.)
          const age = m.sentWallMs ? m.sentMs - pose.captureMs + Math.max(0, Date.now() - m.sentWallMs) : now - (pose.captureMs + offset);
          pose.captureMs = now - age;
          return age;
        });
      } else if (m.type === 'ended' || m.type === 'error' || m.type === 'exited') {
        fail(new Error(`headshot: ${m.message}`));
      }
    };

    return {
      backend: this.backend,
      simd: this.simd,
      cpuWorkers: this.cpuWorkers,
      poseNet: this.poseNet,
      get poseReads() {
        return poseReads();
      },
      frames: 'native',
      get tracking() {
        return feed.tracking;
      },
      get lockOn() {
        return feed.lockOn;
      },
      get stopped() {
        return feed.stopped;
      },
      freshness: feed.freshness,
      get status() {
        return feed.status;
      },
      recenter: () => feed.recenter(() => this.send({ type: 'recenter' })),
      setFov: (fovDeg) => {
        checkFov(fovDeg);
        if (feed.stopped || this.host.fixedFov) return;
        this.send({ type: 'fov', fovDeg });
        feed.fovSet(fovDeg);
      },
      setSmoothing: (asked) => {
        const smoothing = namedSmoothing(asked);
        checkSmoothing(smoothing);
        if (!feed.stopped) this.send({ type: 'smoothing', ...smoothing });
      },
      setPoseReads: (reads) => {
        checkPoseReads(reads);
        if (!feed.stopped) this.setPoseReads(reads);
      },
      poseAt: (nowMs = performance.now()) => feed.poseAt(nowMs),
      stop,
    };
  }
}
