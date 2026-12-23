// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

import type { Freshness } from './fresh.js';
import type { FromTracker, PortInit, ToTracker } from './assets/protocol.js';
import type { Backend, CameraTiltReport, CpuSimd, HeadPose, HoldSmoothing, PoseNet, PoseReads, Smoothing, TrackerStatus } from './types.js';
import { type Opened, openCamera, stopStream } from './camera.js';
import { CentreRefusedError, checkFov, checkPoseReads, checkSmoothing, DEFAULT_POSE_READS, describe, handheld, namedSmoothing } from './checks.js';
import { PoseFeed } from './feed.js';
import { CameraFrames } from './frames.js';
import { GravityReader } from './gravity.js';
import { type NativeHost, NativeTakenOver, type PreparedNative, prepareNative } from './native.js';

export { STALE_MS } from './fresh.js';
export type { Freshness } from './fresh.js';
export type { Backend, Box, Camera, CameraTilt, CameraTiltFailed, CameraTiltMeasuring, CameraTiltReport, DeviceTilt, CpuSimd, HeadPose, HoldSmoothing, PoseNet, PoseReads, Smoothing, TrackerStatus } from './types.js';
export type { NativeHost } from './native.js';
export { arkitHost } from './arkit.js';
export { CentreRefusedError, DEFAULT_POSE_READS, SMOOTHING_LABELS } from './checks.js';
export { listCameras } from './camera.js';
export { lockOn } from './lock-on.js';
export type { LockOnOptions, LockOnText } from './lock-on.js';

export interface PrepareOptions {
  /**
   * Where this package's `dist/assets` folder is served from. Unset, the `assets` folder beside
   * this file, which is where it is when `dist` is served as built. Set it when a bundler has
   * moved this file away from `dist/assets`. It must be the page's own origin: the tracker runs
   * in module workers loaded from it.
   */
  assetsUrl?: string | URL;
  /**
   * Where the tracker runs. Unset (or "auto"): the native tracker where the app gives the page
   * one (`native`) and it comes up; otherwise, on a phone or tablet whose browser has WebGPU
   * (unless `cpuWorkers` is given), whichever of "webgpu" and "wasm" read a frame's pose reads
   * faster when both were timed at the start; and "wasm", the browser's CPU, on threads of its own,
   * everywhere else, so a page drawing on a desktop's GPU cannot hold the tracker up. "webgpu" reads on the GPU,
   * where its reads wait behind the page's own GPU work. "native" is the native tracker or a
   * rejection, with no falling back to the browser.
   */
  backend?: Backend | 'auto';
  /**
   * The app's native tracker, in a desktop app that has one (README, "In an Electron app"): a
   * program beside the app that opens the camera and reads the head off the page's threads
   * altogether. It is used unless `backend` says "wasm" or "webgpu", or a `video` is given to
   * follow.
   */
  native?: NativeHost;
  /**
   * For the CPU path: how many workers the pose net's reads are shared among, each a thread.
   * Unset, the cores less two, from 1 to 4. Each worker is idle between frames.
   */
  cpuWorkers?: number;
  /**
   * The camera's diagonal field of view in degrees. Unset, the tracker finds it: the one the camera's maker lists, for
   * the cameras it knows, or else the one it measures with the camera's tilt, a few seconds after the start. Until then,
   * and where it cannot be measured, DEFAULT_FOV_DEG.
   */
  fovDeg?: number;
  /** Unset, DEFAULT_SMOOTHING. */
  smoothing?: Smoothing | HoldSmoothing;
  /**
   * How many times a tracked frame reads the head with the pose net: "four" (unset), "spread" (six), "all" (19) or
   * "one". `setPoseReads` changes it on a running tracker. A tracker that reads with no pose net of this package's
   * (ARKit, Apple's Vision) has no such reads and takes no notice of it.
   */
  poseReads?: PoseReads;
}

/** The smoothing a tracker runs unless it is given one: "headlock" at an amount of 0.5, headlockMoves 0.25, with "accela"
 *  after it at an afterHeadlock of 0.35. */
export const DEFAULT_SMOOTHING: Readonly<Required<Smoothing>> = Object.freeze({ filter: 'headlock', amount: 0.5, headlockMoves: 0.25, afterHeadlock: 0.35, afterHeadlockFilter: 'accela' });

/** The camera's diagonal field of view in degrees a tracker takes when it is given none and has not found it: a usual webcam's. */
export const DEFAULT_FOV_DEG = 72;

export interface StartOptions {
  /** Called after each frame the tracker reads, with the pose, or null when it published none (no head tracked). Frames it lets go to keep its pace are not reported. */
  onPose: (pose: HeadPose | null) => void;
  /** Called once if the tracker fails, after it has stopped. Unset, the error is reported as uncaught. */
  onError?: (error: Error) => void;
  /**
   * Called with each centre taken, when the head first holds still or at a `recenter()`, as a
   * string to keep with the camera and give back as `centre` to a later session on it. Called again with the centre
   * levelled by the camera's tilt, and when `setFov` sets the field of view the tracker had found, which keeps the centre.
   */
  onCentre?: (centre: string) => void;
  /**
   * A centre `onCentre` gave in an earlier session, at the same `fovDeg` where that is given: this session
   * goes on from it rather than waiting for the head to hold still, and the first pose drawn
   * from it is `recentered`. The start rejects with a CentreRefusedError a centre the tracker
   * cannot read. A later `setFov` to another field of view drops it, as it drops any centre.
   */
  centre?: string;
  /** A playing video of the camera. Unset, a camera is opened (see `cameraId`), and closed by stop(). */
  video?: HTMLVideoElement;
  /** Which camera to open, as `listCameras()` gives it. Unset, the system's default camera. */
  cameraId?: string;
  /**
   * Whether the camera's tilt is found and the centre levelled by it (unset: it is). In a phone's or tablet's browser
   * that gives the page the device's gravity, from that; otherwise measured from the camera's first frames by a net
   * that loads in a worker of its own once the first pose is out. The native tracker measures it unless the app's
   * environment has HEADSHOT_CAMERA_TILT=off, and so does the Vision tracker. ARKit does not.
   */
  cameraTilt?: boolean;
  /**
   * Called with `{ measuring: true }` when the tilt starts being worked out (not at a recenter with gravity), then with what was found (`CameraTilt`
   * from the net, `DeviceTilt` from gravity) or `{ error }`. Again when it is worked out anew: at a `recenter()`, when
   * the frames turned a way not known, or when the screen turned with gravity. The levelled centre goes to `onCentre` with the next pose.
   */
  onCameraTilt?: (tilt: CameraTiltReport) => void;
}

export interface HeadTrackerOptions extends PrepareOptions, StartOptions {}

/** A tracker with its nets loaded and no camera yet: see `prepareHeadTracker`. */
export interface PreparedHeadTracker {
  /** Where the tracker runs. */
  readonly backend: Backend;
  /** On the browser's CPU path, the SIMD it reads with ("plain" is about a fifth of the speed); null on WebGPU and natively. */
  readonly simd: CpuSimd | null;
  /** On the browser's CPU path, the workers the pose net's reads are shared among; 0 on WebGPU and natively. */
  readonly cpuWorkers: number;
  /** The pose net the head is read with; null for a tracker that reads with no pose net of this package's (ARKit, Apple's Vision). */
  readonly poseNet: PoseNet | null;
  /** Whether `start` may be called: it has not been started or disposed, and its workers have not failed. */
  readonly startable: boolean;
  /**
   * Opens the camera (unless given a video) and starts tracking the head in it. A prepared
   * tracker starts once, and the HeadTracker's stop() then lets it go. A camera that fails to
   * open leaves it startable, to start again; any other failure ends it, and it rejects with
   * a CentreRefusedError when the tracker cannot read `centre`.
   */
  start(options: StartOptions): Promise<HeadTracker>;
  /** Lets an unstarted tracker go: its workers end, and it cannot be started. */
  dispose(): void;
}

export interface HeadTracker {
  /** Where the tracker runs. */
  readonly backend: Backend;
  /** As PreparedHeadTracker's. */
  readonly simd: CpuSimd | null;
  readonly cpuWorkers: number;
  readonly poseNet: PoseNet | null;
  /** The pose net's reads a frame, as started with or last set; null for a tracker whose `poseNet` is null. */
  readonly poseReads: PoseReads | null;
  /**
   * Where the camera's frames are taken: "worker", straight into the tracker's worker (a
   * camera stream in a browser with MediaStreamTrackProcessor), so a busy page thread does not
   * hold them up; "page", taken from the video on the page's thread as it shows each; or
   * "native", read from the camera by the native tracker, with no page in between.
   */
  readonly frames: 'worker' | 'page' | 'native';
  /** Whether the tracker is following a head, as of the last frame it took. */
  readonly tracking: boolean;
  /**
   * How near the tracker is to its first centre, for an app that draws its own lock-on screen in place of `lockOn()`'s: 0
   * with no head or one moving, up towards 1 while the head keeps still (1.5 seconds of it), and exactly 1 once there is
   * a centre, taken or kept from an earlier session. Poses before then are the camera's view of the head: hold the
   * game's view until it is 1. `setFov` to another field of view takes it back to 0, and so,
   * on an iPhone or iPad, can turning the device over with no face in view: call `lockOn()` again when it is under 1.
   */
  readonly lockOn: number;
  /** Stopped, by `stop()` or by a failure `onError` was told of. */
  readonly stopped: boolean;
  /** How old the poses are as they come, and how many were let go as too old (older than STALE_MS: not drawn). */
  readonly freshness: Freshness;
  /** The tracker's state after the last frame read; null before the first. */
  readonly status: TrackerStatus | null;
  /**
   * Makes the next tracked frame the centre, if one comes within a quarter of a second.
   * Resolves true when a centre is taken, false when none came in time; rejects if the
   * tracker stops first.
   */
  recenter(): Promise<boolean>;
  /** The camera's diagonal field of view in degrees, from the next frame on. The pose is then on a new scale, so the centre goes, unless it is the field of view already in use. */
  setFov(fovDeg: number): void;
  setSmoothing(smoothing: Smoothing | HoldSmoothing): void;
  /**
   * How many times a tracked frame reads the head with the pose net, from the next frame read. The centre stays. The
   * tracker forgets how far apart the old reads were, and can give no pose for a few frames while it measures the new
   * ones. A tracker whose `poseNet` is null has no such reads: there it checks the name and does nothing more.
   */
  setPoseReads(reads: PoseReads): void;
  /**
   * The pose to draw on a frame shown at `nowMs` (performance.now()'s clock, by default now),
   * or null while no head is followed: before the first pose, after a camera frame that gave
   * none, and once stopped. The tracker reads a pose a few to 60 times a second; this carries
   * the latest on at the head's speed to the moment drawn, up to 90 ms past its capture, less
   * on an axis that is slowing down, and eases the view toward that
   * at 30 per second, so a screen drawn faster than the camera does not show each camera frame
   * as a step. Call it once for each frame drawn; a second call for
   * the same moment gives the same pose. `recentered` is true on the first pose drawn from a
   * new centre only.
   */
  poseAt(nowMs?: number): HeadPose | null;
  stop(): void;
}

/** The most pose reads a frame can take (the core's tracker::POSE_READS_PER_FRAME), which a pose worker takes one at a time: more workers would sit idle. */
const MOST_CPU_WORKERS = 19;

function checkPrepare(options: PrepareOptions): void {
  if (options.fovDeg !== undefined) checkFov(options.fovDeg);
  if (options.smoothing) checkSmoothing(namedSmoothing(options.smoothing));
  if (options.poseReads !== undefined) checkPoseReads(options.poseReads);
  if (options.backend !== undefined && !['wasm', 'webgpu', 'native', 'auto'].includes(options.backend)) {
    throw new RangeError(`headshot: no backend called ${JSON.stringify(options.backend)}: it is "wasm", "webgpu", "native" or "auto"`);
  }
  if (options.backend === 'native' && !options.native) throw new RangeError('headshot: the backend "native" needs the app\'s `native`, to reach the tracker through');
  if (options.cpuWorkers !== undefined && !(Number.isInteger(options.cpuWorkers) && options.cpuWorkers >= 1 && options.cpuWorkers <= MOST_CPU_WORKERS)) {
    throw new RangeError(`headshot: ${options.cpuWorkers} CPU workers: it is a whole number from 1 to ${MOST_CPU_WORKERS}`);
  }
}

/**
 * Loads the tracker's workers and nets without a camera, so that `start` later has only the
 * camera to open. Rejects if they cannot be loaded.
 */
export async function prepareHeadTracker(options: PrepareOptions = {}): Promise<PreparedHeadTracker> {
  checkPrepare(options);
  return (await native(options)) ?? prepare(options);
}

/**
 * The app's native tracker, prepared, where the options have one and allow it; null to go on
 * in the browser, which is also where a native tracker that does not come up leaves the page
 * unless "native" was asked for by name.
 */
async function native(options: PrepareOptions): Promise<PreparedNative | null> {
  if (!options.native || options.backend === 'wasm' || options.backend === 'webgpu') return null;
  try {
    return await prepareNative(options.native, options);
  } catch (e) {
    // (Ended by another start on the same host: that one has the tracker, and this is not to open a second beside it.)
    if (options.backend === 'native' || e instanceof NativeTakenOver) throw e;
    console.warn(`${describe(e)}; the head is tracked in the browser instead`);
    return null;
  }
}

async function prepare(options: PrepareOptions): Promise<Prepared> {
  // (import.meta.url through a variable: webpack treats new URL('<literal>', import.meta.url) as a
  // file to bundle, and './assets/' is a folder.)
  const here = import.meta.url;
  const assets = new URL(options.assetsUrl ?? new URL('./assets/', here), location.href);
  if (!assets.pathname.endsWith('/')) assets.pathname += '/';
  // (Workers asked for are the CPU's, so they keep "auto" there.)
  const backend = options.backend === 'wasm' || options.backend === 'webgpu' ? options.backend : options.cpuWorkers !== undefined ? 'wasm' : await autoBackend();
  const cpuWorkers = backend === 'webgpu' ? 0 : (options.cpuWorkers ?? Math.min(4, Math.max(1, (navigator.hardwareConcurrency || 4) - 2)));
  /** The tracker worker first, then the lane worker and the pose workers. */
  const workers: Worker[] = [];
  /** A worker given one end of a channel; the other end is for the tracker worker. */
  const connect = (w: Worker): MessagePort => {
    workers.push(w);
    const channel = new MessageChannel();
    w.postMessage({ port: channel.port1 } satisfies PortInit, [channel.port1]);
    return channel.port2;
  };
  const ports: MessagePort[] = [];
  let lane: MessagePort;
  try {
    workers.push(new Worker(new URL('tracker-worker.js', assets), { type: 'module', name: 'headshot-tracker' }));
    lane = connect(new Worker(new URL('lane-worker.js', assets), { type: 'module', name: 'headshot-lane' }));
    for (let i = 0; i < cpuWorkers; i++) ports.push(connect(new Worker(new URL('pose-worker.js', assets), { type: 'module', name: `headshot-pose-${i}` })));
  } catch (e) {
    workers.forEach((w) => w.terminate());
    throw e;
  }
  const trackerWorker = workers[0];
  const ready = await new Promise<Extract<FromTracker, { type: 'ready' }>>((resolve, reject) => {
    const fail = (e: Error) => {
      workers.forEach((w) => w.terminate());
      reject(e);
    };
    trackerWorker.onmessage = (e: MessageEvent<FromTracker>) => {
      const m = e.data;
      if (m.type === 'ready') resolve(m);
      else fail(new Error(m.type === 'error' ? `headshot: ${m.message}` : `headshot: the tracker worker sent ${m.type} before it was ready`));
    };
    for (const w of workers) w.onerror = (e) => fail(workerFailed(workers, w, e));
    const init: ToTracker = { type: 'init', lane, pose: ports, backend, tiltOnCpu: options.backend === 'wasm', fovDeg: options.fovDeg, smoothing: options.smoothing && namedSmoothing(options.smoothing), poseReads: options.poseReads };
    trackerWorker.postMessage(init, [lane, ...ports]);
  });
  if (ready.gpuRefused) console.warn(`headshot: the GPU could not run the pose net, so the head is tracked on the CPU: ${ready.gpuRefused}`);
  if (ready.timings) {
    const gpu = ready.timings.webgpu === null ? 'could not run them' : `${ready.timings.webgpu.toFixed(0)} ms`;
    console.info(`headshot: a frame's pose reads took ${ready.timings.wasm.toFixed(0)} ms on the CPU and on the GPU ${gpu}, so the tracker runs on ${ready.backend === 'webgpu' ? 'the GPU' : 'the CPU'}`);
  }
  if (ready.backend === 'webgpu' && cpuWorkers > 0) {
    // (The GPU was the faster: the CPU's pose workers it was timed against are let go.)
    workers.splice(2).forEach((w) => w.terminate());
    return new Prepared(ready.backend, ready.simd, 0, options.poseReads ?? DEFAULT_POSE_READS, workers);
  }
  if (ready.simd === 'plain') console.warn('headshot: this browser has no WebAssembly relaxed SIMD, so the CPU path reads on plain SIMD, at about a fifth of the speed');
  return new Prepared(ready.backend, ready.simd, cpuWorkers, options.poseReads ?? DEFAULT_POSE_READS, workers);
}

/**
 * The browser backend "auto" picks: "timed" on a device whose browser says it is a phone or
 * tablet (an Android, iPhone or iPad user agent, or userAgentData.mobile) and has WebGPU, so the
 * tracker worker times both paths and keeps the faster, and otherwise the CPU. A phone's GPU is
 * no sure win: an Android phone took over 200 ms for a frame's pose reads on WebGPU against 53
 * on its CPU, where an iPhone's CPU (no relaxed SIMD in Safari) read slowly and its GPU tracked well.
 */
async function autoBackend(): Promise<'wasm' | 'timed'> {
  const gpu = (navigator as Navigator & { gpu?: { requestAdapter(): Promise<unknown> } }).gpu;
  if (!handheld() || !gpu) return 'wasm';
  return (await gpu.requestAdapter()) ? 'timed' : 'wasm';
}

/** Which of the tracker's workers `w` is, for a message. */
const workerName = (workers: Worker[], w: Worker) => (w === workers[0] ? 'tracker worker' : w === workers[1] ? 'lane worker' : 'pose worker');
/** The error a worker's failure ends the tracker with. */
const workerFailed = (workers: Worker[], w: Worker, e: Event) =>
  // (A module worker whose script did not load is given a plain Event, with no message.)
  new Error(`headshot: the ${workerName(workers, w)} failed: ${e instanceof ErrorEvent ? e.message : 'its script did not load; check that dist/assets is served beside index.js, or that assetsUrl points to it'}`);

/** Opens the camera (unless given a video) and starts tracking the head in it, loading the nets while the camera opens. */
export async function startHeadTracker(options: HeadTrackerOptions): Promise<HeadTracker> {
  // (Before the camera is asked for, so that a bad option never turns it on.)
  checkPrepare(options);
  if (options.video && options.backend === 'native') throw new RangeError('headshot: the native tracker opens the camera itself and cannot follow a video');
  const natively = options.video ? null : await native(options);
  if (natively) {
    try {
      return await natively.start(options);
    } catch (e) {
      natively.dispose();
      throw e;
    }
  }
  const preparing = prepare(options);
  const opening = options.video ? undefined : openCamera(options.cameraId);
  let prepared: Prepared, opened: Opened | undefined;
  try {
    [prepared, opened] = await Promise.all([preparing, opening]);
  } catch (e) {
    // (Whichever of the two came up is let go once it has.)
    preparing.then((p) => p.dispose(), () => {});
    opening?.then((o) => stopStream(o.stream), () => {});
    throw e;
  }
  try {
    prepared.claim();
  } catch (e) {
    if (opened) stopStream(opened.stream);
    throw e;
  }
  return prepared.run(options, options.video ?? opened!.video, opened?.stream);
}

class Prepared implements PreparedHeadTracker {
  readonly poseNet: PoseNet = 'pose-c5';
  private state: 'ready' | 'opening' | 'running' | 'disposed' = 'ready';
  /** Why it can no longer start, if a worker failed while it waited. */
  private broken: Error | null = null;
  /** While a start waits for its kept centre to be taken up: fails that start, for a dispose meanwhile. */
  private abandon: ((e: Error) => void) | null = null;

  private readonly trackerWorker: Worker;

  /** `workers`: the tracker worker first, then the lane worker and the pose workers. */
  constructor(
    readonly backend: Backend,
    readonly simd: CpuSimd | null,
    readonly cpuWorkers: number,
    private readonly poseReads: PoseReads,
    private readonly workers: Worker[],
  ) {
    const trackerWorker = (this.trackerWorker = workers[0]);
    const broke = (e: Error) => {
      this.broken ??= e;
      this.end();
    };
    trackerWorker.onmessage = (e: MessageEvent<FromTracker>) =>
      broke(new Error(e.data.type === 'error' ? `headshot: ${e.data.message}` : `headshot: the tracker worker sent ${e.data.type} before it was started`));
    for (const w of workers) w.onerror = (e) => broke(workerFailed(workers, w, e));
  }

  private end(): void {
    this.workers.forEach((w) => w.terminate());
  }

  get startable(): boolean {
    return this.state === 'ready' && !this.broken;
  }

  claim(): void {
    if (this.broken) throw this.broken;
    if (this.state !== 'ready') throw new Error(`headshot: a prepared tracker can start once, and this one is ${this.state === 'disposed' ? 'disposed' : 'started'}`);
    this.state = 'opening';
  }

  dispose(): void {
    this.state = 'disposed';
    this.abandon?.(new Error('headshot: the prepared tracker was disposed while its kept centre was taken up'));
    this.end();
  }

  async start(options: StartOptions): Promise<HeadTracker> {
    this.claim();
    if (options.video) return this.run(options, options.video, undefined);
    let opened;
    try {
      opened = await openCamera(options.cameraId);
    } catch (e) {
      if (this.state === 'opening') this.state = 'ready';
      throw e;
    }
    return this.run(options, opened.video, opened.stream);
  }

  /** Runs on `video`; `stream` is the camera opened for it, closed by stop(). */
  async run(options: StartOptions, video: HTMLVideoElement, stream: MediaStream | undefined): Promise<HeadTracker> {
    // (Its workers may have failed, or it been disposed, while the camera opened.)
    if (this.broken || this.state === 'disposed') {
      if (stream) stopStream(stream);
      throw this.broken ?? new Error('headshot: the prepared tracker was disposed while its camera opened');
    }
    this.state = 'running';
    const { trackerWorker, workers } = this;
    const send = (m: ToTracker, transfer: Transferable[] = []) => trackerWorker.postMessage(m, transfer);
    const feed = new PoseFeed(options);
    let poseReads = this.poseReads;
    const frames = new CameraFrames(video, send, (e) => fail(e), () => feed.stopped);
    const camera = video.srcObject instanceof MediaStream ? video.srcObject.getVideoTracks()[0] : undefined;
    if (camera) send({ type: 'camera', label: camera.label });
    const gravity = new GravityReader(
      camera,
      (byGravity) => send({ type: 'camera-tilt', measure: true, byGravity }),
      (x, y, z, screenAngle) => send({ type: 'gravity', x, y, z, screenAngle }),
    );

    const stop = () =>
      feed.stop(() => {
        gravity.stop();
        frames.halt();
        this.end();
        frames.release();
        if (stream) stopStream(stream);
      });

    const failRunning = (e: Error) => {
      stop();
      if (options.onError) options.onError(e);
      else reportError(e);
    };
    let fail = failRunning;

    for (const w of workers) w.onerror = (e) => fail(workerFailed(workers, w, e));
    // Until a kept centre is taken up, a failure rejects the start rather than going to onError.
    const begun = new Promise<void>((resolve, reject) => {
      fail = (e) => {
        stop();
        reject(e);
      };
      trackerWorker.onmessage = (e: MessageEvent<FromTracker>) => {
        const m = e.data;
        if (m.type === 'centre-set') {
          fail = failRunning;
          resolve();
        } else if (m.type === 'centre-refused') {
          fail(new CentreRefusedError(`headshot: ${m.message}`));
        } else if (m.type === 'frame') {
          frames.read();
          feed.frame(m, (pose) => {
            pose.captureMs -= performance.timeOrigin;
            return performance.now() - pose.captureMs;
          });
        } else if (m.type === 'ended') {
          fail(new Error('headshot: the camera stopped giving frames'));
        } else if (m.type === 'source-refused') {
          frames.refused();
        } else if (m.type === 'camera-tilt') {
          if ('source' in m.measured) gravity.settled();
          else if ('measuring' in m.measured) gravity.readAgain();
          feed.cameraTilt(m.measured);
        } else {
          fail(new Error(m.type === 'error' ? `headshot: ${m.message}` : `headshot: the tracker worker sent ${m.type} once started`));
        }
      };
      if (options.centre === undefined) {
        fail = failRunning;
        resolve();
      } else {
        send({ type: 'centre', centre: options.centre });
      }
    });
    this.abandon = (e) => fail(e);
    try {
      await begun;
    } finally {
      this.abandon = null;
    }
    try {
      frames.start();
      if (options.cameraTilt === false) send({ type: 'camera-tilt', measure: false, byGravity: false });
      else gravity.start();
    } catch (e) {
      stop();
      throw e;
    }

    return {
      backend: this.backend,
      simd: this.simd,
      cpuWorkers: this.cpuWorkers,
      poseNet: this.poseNet,
      get poseReads() {
        return poseReads;
      },
      get frames() {
        return frames.where;
      },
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
      recenter: () =>
        feed.recenter(() => {
          gravity.readAgain();
          send({ type: 'recenter' });
        }),
      setFov: (fovDeg) => {
        checkFov(fovDeg);
        send({ type: 'fov', fovDeg });
        feed.fovSet(fovDeg);
      },
      setSmoothing: (asked) => {
        const smoothing = namedSmoothing(asked);
        checkSmoothing(smoothing);
        send({ type: 'smoothing', smoothing });
      },
      setPoseReads: (reads) => {
        checkPoseReads(reads);
        if (feed.stopped) return;
        send({ type: 'pose-reads', reads });
        poseReads = reads;
      },
      poseAt: (nowMs = performance.now()) => feed.poseAt(nowMs),
      stop,
    };
  }
}
