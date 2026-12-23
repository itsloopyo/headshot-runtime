// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The camera tilt net (GeoCalib's, under its own licence in models/geocalib), in a worker the
// tracker worker starts once tracking is under way and ends once the tilt is measured, so its
// 31 MB of weights load late and are let go. The frame's preparation and the fit are
// crates/headshot's, in the tracker's WebAssembly (measureCameraTilt).
//
// It runs on the GPU (WebGPU) where the browser gives an adapter and the net runs there in under
// GPU_MOST_MS a read, unless the app chose the CPU (backend "wasm"); otherwise on ONNX Runtime's
// CPU build on one thread, where a read took 6 to
// 8 s on a desktop. On a desktop's GPU a read took 1.5 s the first time and about 0.1 s after.

import init, { measureCameraTilt } from './headshot_wasm.js';
import { ort, sessionOptions } from './onnx.js';
import { describe, type TiltReply, type TiltRequest } from './protocol.js';
import type { CameraTilt } from '../types.js';
import type * as Ort from 'onnxruntime-web';

const post = (m: TiltReply) => (self as unknown as Worker).postMessage(m);
const MODEL = new URL('./models/geocalib/geocalib-pinhole-int8w.onnx', import.meta.url).href;
/** A GPU read after the first (which compiles its shaders) slower than this goes to the CPU: half the fastest CPU read seen. */
const GPU_MOST_MS = 3000;

let net: { session: Ort.InferenceSession; on: 'webgpu' | 'cpu'; reads: number } | null = null;
/** Why the GPU is not used, where there was an adapter. */
let gpuRefused: string | null = null;

async function load(cpuOnly: boolean): Promise<void> {
  await init({ module_or_path: new URL('./headshot_wasm_bg.wasm', import.meta.url) });
  const gpu = (navigator as WorkerNavigator & { gpu?: { requestAdapter(): Promise<unknown> } }).gpu;
  if (!cpuOnly && gpu && (await gpu.requestAdapter())) {
    try {
      net = { session: await ort.InferenceSession.create(MODEL, sessionOptions('webgpu')), on: 'webgpu', reads: 0 };
      return;
    } catch (e) {
      gpuRefused = `the GPU could not load the tilt net: ${describe(e)}`;
    }
  }
  await onCpu();
}

async function onCpu(): Promise<void> {
  await net?.session.release();
  net = { session: await ort.InferenceSession.create(MODEL, sessionOptions('wasm')), on: 'cpu', reads: 0 };
}

/** The net's four outputs back to back, as measureCameraTilt takes them. `failed` is set when the net itself throws. */
function fields(session: Ort.InferenceSession, ran: { ms: number; failed: unknown }) {
  return {
    async tiltFields(input: Float32Array, width: number, height: number): Promise<Float32Array> {
      const t0 = performance.now();
      let out;
      try {
        out = await session.run({ image: new ort.Tensor('float32', input, [1, 3, height, width]) });
      } catch (e) {
        ran.failed = e;
        throw e;
      }
      ran.ms = performance.now() - t0;
      const n = width * height;
      const f = new Float32Array(5 * n);
      let at = 0;
      for (const [name, planes] of [['up_field', 2], ['up_confidence', 1], ['latitude_field', 1], ['latitude_confidence', 1]] as const) {
        const v = out[name].data as Float32Array;
        if (v.length !== planes * n) throw new Error(`the camera tilt net's ${name} holds ${v.length} values, not ${planes} planes of ${width}x${height}`);
        f.set(v, at);
        at += v.length;
      }
      return f;
    },
  };
}

async function measure({ luma, width, height }: TiltRequest): Promise<{ tilt: CameraTilt; on: 'webgpu' | 'cpu' }> {
  const ran = { ms: 0, failed: undefined as unknown };
  const on = net!.on;
  try {
    const tilt: CameraTilt = await measureCameraTilt(fields(net!.session, ran), luma, width, height);
    if (on === 'webgpu' && ++net!.reads >= 2 && ran.ms > GPU_MOST_MS) {
      gpuRefused = `a read took ${ran.ms.toFixed(0)} ms on the GPU, over ${GPU_MOST_MS}`;
      await onCpu();
    }
    return { tilt, on };
  } catch (e) {
    if (net!.on !== 'webgpu' || ran.failed === undefined) throw e;
    // (The GPU loaded the net and could not run it: the frame is read again on the CPU, and why is told with the tilt.)
    gpuRefused = `the GPU could not run the tilt net: ${describe(ran.failed)}`;
    await onCpu();
    return { tilt: await measureCameraTilt(fields(net!.session, ran), luma, width, height), on: 'cpu' };
  }
}

let loading: Promise<void> | null = null;

self.onmessage = async (e: MessageEvent<TiltRequest>) => {
  const { turn, generation } = e.data;
  try {
    await (loading ??= load(e.data.cpuOnly));
    const { tilt, on } = await measure(e.data);
    post({ tilt, turn, generation, ranOn: on, gpuRefused });
  } catch (err) {
    post({ error: describe(err), generation });
  }
};
