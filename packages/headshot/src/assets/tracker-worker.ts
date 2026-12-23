// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The frame loop, off the page's thread: this worker reads each camera frame's luma, runs the
// tracker over it and posts the pose back. Where the browser lets it, the camera's frames come
// straight here (a MediaStreamTrackProcessor's stream), so a page whose own thread is busy
// does not hold them up; otherwise the page posts each frame it takes from the video.
//
// The pose net runs in the pose workers on the CPU, asked over ports, or here on WebGPU; the
// landmark net runs here and the lane's nets in the lane worker, on ONNX Runtime.

import init, { HeadTracker, poseReadsPerFrame } from './headshot_wasm.js';
import { ort, sessionOptions } from './onnx.js';
import { type CameraTrack, CROP, CROP_FLOATS, describe, type FromTracker, type NetReply, type NetRequest, POSE_READ_FLOATS, type PoseRequest, type ToTracker, type Turn } from './protocol.js';
import { TiltWatch, type TiltTracker, type TiltWorker } from './tilt.js';
import type { Backend, CpuSimd, HeadPose, Smoothing, TrackerStatus } from '../types.js';

const post = (m: FromTracker) => (self as unknown as Worker).postMessage(m);
const model = (name: string) => new URL(`./models/headshot/${name}`, import.meta.url).href;

/** A worker's nets, asked over a port. */
class Asker<Request extends { id: number }> {
  private next = 0;
  private waiting = new Map<number, { resolve: (v: Float32Array) => void; reject: (e: Error) => void }>();
  /** The worker's first reply: its nets are loaded. */
  readonly ready: Promise<Extract<NetReply, { output: Float32Array }>>;

  constructor(private port: MessagePort) {
    let loaded!: (r: Extract<NetReply, { output: Float32Array }>) => void, failed!: (e: Error) => void;
    this.ready = new Promise((resolve, reject) => ((loaded = resolve), (failed = reject)));
    port.onmessage = (e: MessageEvent<NetReply>) => {
      const reply = e.data;
      if (reply.id === -1) return 'error' in reply ? failed(new Error(reply.error)) : loaded(reply);
      const w = this.waiting.get(reply.id)!;
      this.waiting.delete(reply.id);
      if ('error' in reply) w.reject(new Error(reply.error));
      else w.resolve(reply.output);
    };
  }

  ask(request: Omit<Request, 'id'>, input: Float32Array): Promise<Float32Array> {
    const id = this.next++;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.port.postMessage({ ...request, id }, [input.buffer]);
    });
  }
}

/**
 * Kept from frame to frame: the copy of a YUV frame, the luma worked out from an RGB frame or
 * a padded Y plane, and the canvas an RGB frame is drawn on. The tracker copies the luma into
 * its own memory as it is called, so both may be overwritten by the next frame.
 */
let frameCopy = new Uint8Array(0);
let lumaPlane = new Uint8Array(0);
let canvas: OffscreenCanvasRenderingContext2D | null = null;

function plane(width: number, height: number): Uint8Array {
  if (lumaPlane.length !== width * height) lumaPlane = new Uint8Array(width * height);
  return lumaPlane;
}

/** The camera frame's luma plane: read straight from a YUV frame, or worked out from RGB. */
async function luma(frame: VideoFrame): Promise<{ luma: Uint8Array; width: number; height: number }> {
  const rect = frame.visibleRect;
  if (!rect) throw new Error('the camera frame has no visible rectangle');
  const { width, height } = rect;
  if (frame.format === 'NV12' || frame.format === 'I420' || frame.format === 'I420A' || frame.format === 'I422' || frame.format === 'I444') {
    const size = frame.allocationSize({ rect });
    if (frameCopy.length < size) frameCopy = new Uint8Array(size);
    const [y] = await frame.copyTo(frameCopy, { rect });
    // (With no layout asked for, WebCodecs packs the planes, so the Y plane is already the tight first width x height bytes.)
    if (y.offset === 0 && y.stride === width) return { luma: frameCopy.subarray(0, width * height), width, height };
    const out = plane(width, height);
    for (let row = 0; row < height; row++) out.set(frameCopy.subarray(y.offset + row * y.stride, y.offset + row * y.stride + width), row * width);
    return { luma: out, width, height };
  }
  if (!canvas || canvas.canvas.width !== width || canvas.canvas.height !== height) {
    canvas = new OffscreenCanvas(width, height).getContext('2d', { willReadFrequently: true });
    if (!canvas) throw new Error('no 2D canvas in the tracker worker to read the camera frame through');
    // (Each frame replaces the last outright, rather than being laid over it where it has alpha.)
    canvas.globalCompositeOperation = 'copy';
  }
  const ctx = canvas;
  ctx.drawImage(frame, rect.x, rect.y, width, height, 0, 0, width, height);
  const rgba = ctx.getImageData(0, 0, width, height).data;
  const out = plane(width, height);
  // BT.601 luma, as a camera's Y plane carries it.
  for (let i = 0, j = 0; i < out.length; i++, j += 4) out[i] = (77 * rgba[j] + 150 * rgba[j + 1] + 29 * rgba[j + 2] + 128) >> 8;
  return { luma: out, width, height };
}

let turn: Turn = 0;
/** The turn changed since the last frame read: the tracker drops what it held in the old frame's coordinates. */
let turnChanged = false;
let turnedPlane = new Uint8Array(0);

/** The luma plane turned `turn` degrees clockwise, in a buffer of its own. */
function turned(grey: { luma: Uint8Array; width: number; height: number }): { luma: Uint8Array; width: number; height: number } {
  const { luma: src, width: w, height: h } = grey;
  if (turn === 0) return grey;
  if (turnedPlane.length !== w * h) turnedPlane = new Uint8Array(w * h);
  const out = turnedPlane;
  if (turn === 180) {
    for (let i = 0, j = w * h - 1; i < w * h; i++, j--) out[j] = src[i];
    return { luma: out, width: w, height: h };
  }
  // Turned a quarter, the frame is h wide and w high: (x, y) goes to (h - 1 - y, x) clockwise and to (y, w - 1 - x) the other way.
  for (let y = 0; y < h; y++) {
    const row = y * w;
    if (turn === 90) for (let x = 0; x < w; x++) out[x * h + (h - 1 - y)] = src[row + x];
    else for (let x = 0; x < w; x++) out[(w - 1 - x) * h + y] = src[row + x];
  }
  return { luma: out, width: h, height: w };
}

let tracker: HeadTracker | undefined;
/** The camera's frame rate, and whether the tracker is reading fewer frames than it gives. */
let cameraHz: number | null = null;
/** The camera's rate as the page counts it, which goes before the worker's own reckoning. */
let countedHz: number | null = null;
let behind = false;
/** The tracker reads up to this many frames a second (the core's INFERENCE_TARGET_HZ). */
const MOST_HZ = 60;
/** The tracker is behind under this share of the rate it can read the camera at, and has caught up over the second. */
const BEHIND_UNDER = 0.85;
const CAUGHT_UP_OVER = 0.95;

/** The camera's tilt, from the first frame read (the tracker is made by then). */
let tilt: TiltWatch | undefined;

const applySmoothing = (s: Smoothing) => tracker!.setSmoothing(s.filter, s.amount, s.headlockMoves, s.afterHeadlock, s.afterHeadlockFilter);

async function start(m: Extract<ToTracker, { type: 'init' }>) {
  const onCpu = m.backend !== 'webgpu';
  if (onCpu && m.pose.length === 0) throw new Error('the CPU path was given no pose workers');
  const lane = new Asker<NetRequest>(m.lane);
  const poses = onCpu ? m.pose.map((p) => new Asker<PoseRequest>(p)) : [];
  // A timed start whose GPU cannot make the pose net's session, or read with it, goes on with the CPU, and says why.
  let gpuRefused: string | null = null;
  const gpuSession = async () => {
    if (m.backend === 'wasm') return null;
    if (m.backend === 'webgpu') return ort.InferenceSession.create(model('pose-c5-batch.onnx'), sessionOptions('webgpu'));
    try {
      return await ort.InferenceSession.create(model('pose-c5-batch.onnx'), sessionOptions('webgpu'));
    } catch (e) {
      gpuRefused = describe(e);
      return null;
    }
  };
  const [, gpuPose, , ...posesReady] = await Promise.all([init({ module_or_path: new URL('./headshot_wasm_bg.wasm', import.meta.url) }), gpuSession(), lane.ready, ...poses.map((p) => p.ready)]);
  let pose = gpuPose;

  /**
   * The reads shared out among the pose workers, each taking the next read as it finishes the
   * last: a CPU's cores are not all as fast (Apple's and Intel's efficiency cores read at about
   * half the speed), so an even split waits on the slowest.
   */
  async function poseOnCpu(inputs: Float32Array, count: number): Promise<Float32Array> {
    const reads = new Float32Array(count * POSE_READ_FLOATS);
    let next = 0;
    const work = async (worker: Asker<PoseRequest>) => {
      for (let k = next++; k < count; k = next++) {
        const input = inputs.slice(k * CROP_FLOATS, (k + 1) * CROP_FLOATS);
        reads.set(await worker.ask({ inputs: input, count: 1 }, input), k * POSE_READ_FLOATS);
      }
    };
    await Promise.all(poses.slice(0, count).map(work));
    return reads;
  }

  async function poseOnGpu(inputs: Float32Array, count: number): Promise<Float32Array> {
    const out = await pose!.run({ input: new ort.Tensor('float32', inputs, [count, 1, CROP, CROP]) });
    const p = out.pos_size.data as Float32Array;
    const q = out.quat.data as Float32Array;
    const reads = new Float32Array(count * POSE_READ_FLOATS);
    for (let k = 0; k < count; k++) {
      reads.set(p.subarray(k * 3, k * 3 + 3), k * POSE_READ_FLOATS);
      reads.set(q.subarray(k * 4, k * 4 + 4), k * POSE_READ_FLOATS + 3);
    }
    return reads;
  }

  /**
   * The middle of three timed frames' reads, as many a frame as the tracker starts on, after one untimed that compiles
   * the GPU's shaders or warms the CPU's code; or the first, once one takes over `losesOver` ms and cannot win.
   */
  async function timed(read: (inputs: Float32Array, count: number) => Promise<Float32Array>, losesOver = Infinity): Promise<number> {
    const reads = poseReadsPerFrame(m.poseReads);
    const inputs = new Float32Array(reads * CROP_FLOATS);
    await read(inputs, reads);
    const ms: number[] = [];
    for (let i = 0; i < 3; i++) {
      const t0 = performance.now();
      await read(inputs, reads);
      ms.push(performance.now() - t0);
      if (ms[i] > losesOver) return ms[i];
    }
    return ms.sort((x, y) => x - y)[1];
  }

  let backend: Backend;
  let timings: { wasm: number; webgpu: number | null } | null = null;
  if (m.backend === 'timed') {
    const cpuMs = await timed(poseOnCpu);
    let gpuMs: number | null = null;
    if (pose) {
      try {
        gpuMs = await timed(poseOnGpu, 2 * cpuMs);
      } catch (e) {
        gpuRefused = describe(e);
      }
    }
    timings = { wasm: cpuMs, webgpu: gpuMs };
    backend = gpuMs !== null && gpuMs < cpuMs ? 'webgpu' : 'wasm';
    if (backend === 'wasm' && pose) {
      await pose.release();
      pose = null;
    }
  } else backend = m.backend;
  const simd: CpuSimd | null = backend === 'wasm' ? (posesReady[0].simd ?? 'plain') : null;
  const landmarks = await ort.InferenceSession.create(model('head-landmarks.onnx'), sessionOptions(backend));
  // One read of each net on a blank input before the tracker says it is ready: the first read
  // is the one that compiles the GPU's shaders, which would otherwise hold up the first frame.
  const blank = () => new ort.Tensor('float32', new Float32Array(CROP_FLOATS), [1, 1, CROP, CROP]);
  if (pose) await pose.run({ input: blank() });
  await landmarks.run({ input: blank() });

  const frameNets = {
    pose: backend === 'wasm' ? poseOnCpu : poseOnGpu,
    async landmarks(input: Float32Array): Promise<Float32Array> {
      return (await landmarks.run({ input: new ort.Tensor('float32', input, [1, 1, CROP, CROP]) })).visibility.data as Float32Array;
    },
  };
  const laneNets = {
    localizer: (input: Float32Array) => lane.ask({ net: 'localizer', input }, input),
    landmarks: (input: Float32Array) => lane.ask({ net: 'landmarks', input }, input),
  };
  tracker = new HeadTracker(frameNets, laneNets, m.fovDeg);
  if (m.smoothing) applySmoothing(m.smoothing);
  if (m.poseReads) tracker.setPoseReads(m.poseReads);
  tilt = new TiltWatch(
    tracker as unknown as TiltTracker,
    () => new Worker(new URL('./tilt-worker.js', import.meta.url), { type: 'module', name: 'headshot-tilt' }) as unknown as TiltWorker,
    (measured) => post({ type: 'camera-tilt', measured }),
    m.tiltOnCpu,
  );
  post({ type: 'ready', backend, simd, timings, gpuRefused });
}

/** The status with the camera's rate beside the tracker's, and whether the tracker is behind it. */
function withRate(status: Omit<TrackerStatus, 'camera_hz' | 'behind'> | null): TrackerStatus | null {
  if (!status) return null;
  const want = cameraHz === null ? null : Math.min(cameraHz, MOST_HZ);
  if (want === null || status.rate_hz === 0) behind = false;
  else if (status.rate_hz < BEHIND_UNDER * want) behind = true;
  else if (status.rate_hz > CAUGHT_UP_OVER * want) behind = false;
  return { ...status, camera_hz: cameraHz, behind };
}

async function readFrame(frame: VideoFrame, captureMs: number) {
  let grey;
  try {
    grey = turned(await luma(frame));
  } finally {
    frame.close();
  }
  if (turnChanged) {
    turnChanged = false;
    tracker!.restart();
  }
  tilt!.beforeFrame(turn, grey.width, grey.height);
  const said: { read: boolean; pose: HeadPose | null; centre: 'taken' | 'missed' | null; kept: string | null; lockOn: number; measureTilt: boolean } = await tracker!.process(grey.luma, grey.width, grey.height, captureMs);
  const { read, pose, centre, kept, lockOn } = said;
  tilt!.afterFrame(said.measureTilt, pose !== null, grey);
  // Sent back as a time since the epoch, for the page to put on its own clock.
  if (pose) pose.captureMs += performance.timeOrigin;
  post({ type: 'frame', read, pose, centre, kept, lockOn, tracking: tracker!.tracking, status: withRate(JSON.parse(tracker!.status())) });
}

/** MediaStreamTrackProcessor, in Chromium's and Safari's workers; not yet in TypeScript's types. */
declare const MediaStreamTrackProcessor: { new (init: { track: CameraTrack; maxBufferSize?: number }): { readable: ReadableStream<VideoFrame> } } | undefined;

/**
 * Reads the camera's frames as they come, one at a time: frames that come while one is being
 * read wait in the stream, which keeps only the newest.
 *
 * A frame's capture time is its timestamp (the camera's clock, in microseconds) put on this
 * worker's clock by the least delay yet seen between a timestamp and its frame coming here, so
 * the time a frame waited in the stream counts toward its latency. The camera's rate, where
 * the page does not count it, is from the closest two frames come in a row in each second.
 */
async function pump(frames: ReadableStream<VideoFrame> | CameraTrack) {
  let stream: ReadableStream<VideoFrame>;
  if (frames instanceof ReadableStream) stream = frames;
  else if (typeof MediaStreamTrackProcessor !== 'undefined') stream = new MediaStreamTrackProcessor({ track: frames, maxBufferSize: 1 }).readable;
  else {
    frames.stop();
    return post({ type: 'source-refused' });
  }
  const reader = stream.getReader();
  let offset = Infinity;
  let last: number | null = null;
  let closest = Infinity;
  let from = performance.now();
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return post({ type: 'ended' });
    const now = performance.now();
    const stamp = value.timestamp / 1000;
    // (A camera that restarts its clock jumps the delay; it is taken afresh.)
    if (now - stamp < offset || now - stamp - offset > 1000) offset = now - stamp;
    if (last !== null && stamp > last) closest = Math.min(closest, stamp - last);
    last = stamp;
    if (now - from >= 1000) {
      if (Number.isFinite(closest)) cameraHz = countedHz ?? 1000 / closest;
      closest = Infinity;
      from = now;
    }
    await readFrame(value, stamp + offset);
  }
}

self.onmessage = async (e: MessageEvent<ToTracker>) => {
  const m = e.data;
  try {
    switch (m.type) {
      case 'init':
        return await start(m);
      case 'source':
        return await pump(m.frames);
      case 'camera-rate':
        countedHz = cameraHz = m.hz;
        return;
      case 'frame':
        cameraHz = m.cameraHz;
        return await readFrame(m.frame, m.captureEpochMs - performance.timeOrigin);
      case 'turn':
        if (m.clockwise !== turn) turnChanged = true;
        turn = m.clockwise;
        return;
      case 'recenter':
        tracker!.recenter();
        return tilt!.recentered();
      case 'camera':
        return tracker!.cameraOpened(m.label);
      case 'centre':
        try {
          tracker!.setCentre(m.centre);
        } catch (err) {
          return post({ type: 'centre-refused', message: describe(err) });
        }
        return post({ type: 'centre-set' });
      case 'fov':
        return tracker!.setFov(m.fovDeg);
      case 'smoothing':
        return applySmoothing(m.smoothing);
      case 'pose-reads':
        return tracker!.setPoseReads(m.reads);
      case 'camera-tilt':
        return tilt!.configure(m.measure, m.byGravity);
      case 'gravity':
        return tilt!.gravity(m.x, m.y, m.z, m.screenAngle, turn);
    }
  } catch (err) {
    post({ type: 'error', message: describe(err) });
  }
};
