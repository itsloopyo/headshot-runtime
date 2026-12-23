// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// One of the CPU path's pose workers: the pose net run by crates/headshot-posenet on
// WebAssembly's int8 dot product (relaxed SIMD), or where the browser has no relaxed SIMD on
// plain SIMD at about a fifth of the speed. A frame's pose reads are shared out among the
// pose workers, each a thread of its own, so they need no SharedArrayBuffer and no
// cross-origin isolation. The tracker worker asks over the port the page hands in.

import type { CpuSimd } from '../types.js';
import { CROP_FLOATS, describe, type NetReply, POSE_READ_FLOATS, type PoseRequest, type PortInit } from './protocol.js';

interface Exports {
  memory: WebAssembly.Memory;
  hs_alloc(len: number): number;
  hs_load(ptr: number, len: number): number;
  hs_error(): number;
  hs_input(count: number): number;
  hs_run(count: number): number;
}

async function load(): Promise<{ net: Exports; simd: CpuSimd }> {
  const fetchBytes = async (name: string) => {
    const r = await fetch(new URL(name, import.meta.url));
    if (!r.ok) throw new Error(`${name}: ${r.status} ${r.statusText}`);
    return new Uint8Array(await r.arrayBuffer());
  };
  const [relaxed, weights] = await Promise.all([fetchBytes('./headshot_posenet_relaxed.wasm'), fetchBytes('./models/headshot/pose-c5-u7.bin')]);
  // (A browser without relaxed SIMD refuses the whole module, so the other is built without it.)
  const simd: CpuSimd = WebAssembly.validate(relaxed) ? 'relaxed' : 'plain';
  const bytes = simd === 'relaxed' ? relaxed : await fetchBytes('./headshot_posenet_simd.wasm');
  const net = (await WebAssembly.instantiate(bytes, {})).instance.exports as unknown as Exports;
  const p = net.hs_alloc(weights.length);
  new Uint8Array(net.memory.buffer, p, weights.length).set(weights);
  const failed = net.hs_load(p, weights.length);
  if (failed) throw new Error(new TextDecoder().decode(new Uint8Array(net.memory.buffer, net.hs_error(), failed)));
  // One read before the first frame's, which would otherwise pay for the engine compiling the
  // module's hot code and for the buffers' first growth.
  net.hs_input(1);
  net.hs_run(1);
  return { net, simd };
}

self.onmessage = async (e: MessageEvent<PortInit>) => {
  const port = e.data.port;
  let net: Exports, simd: CpuSimd;
  try {
    ({ net, simd } = await load());
  } catch (err) {
    port.postMessage({ id: -1, error: `the pose net did not load: ${describe(err)}` } satisfies NetReply);
    return;
  }
  /** Why the module stopped, once it has: after a trap its state is not to be trusted again. */
  let trapped: string | null = null;
  port.onmessage = (m: MessageEvent<PoseRequest>) => {
    const { id, inputs, count } = m.data;
    try {
      if (trapped) throw new Error(trapped);
      if (inputs.length !== count * CROP_FLOATS) throw new Error(`${inputs.length} floats for ${count} inputs`);
      // (Memory may grow at the first run of a larger batch, so each view is made after the call it follows.)
      new Float32Array(net.memory.buffer, net.hs_input(count), count * CROP_FLOATS).set(inputs);
      const at = net.hs_run(count);
      const output = new Float32Array(net.memory.buffer, at, count * POSE_READ_FLOATS).slice();
      port.postMessage({ id, output } satisfies NetReply, [output.buffer]);
    } catch (err) {
      if (err instanceof WebAssembly.RuntimeError) trapped = `it stopped on an internal error (${err.message})`;
      port.postMessage({ id, error: `the pose net: ${describe(err)}` } satisfies NetReply);
    }
  };
  port.postMessage({ id: -1, output: new Float32Array(0), simd } satisfies NetReply);
};
