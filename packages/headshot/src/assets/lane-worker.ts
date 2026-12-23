// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The localizer lane's nets: the localizer and a landmark net on ONNX Runtime's CPU build, in
// a worker of their own so they run beside the frame loop's reads. The tracker worker asks
// over the port the page hands in.

import type * as Ort from 'onnxruntime-web';
import { ort, sessionOptions } from './onnx.js';
import { CROP, CROP_FLOATS, describe, LOC_H, LOC_W, type NetReply, type NetRequest, type PortInit } from './protocol.js';

const options = sessionOptions('wasm');

self.onmessage = async (e: MessageEvent<PortInit>) => {
  const port = e.data.port;
  let localizer: Ort.InferenceSession, landmarks: Ort.InferenceSession;
  try {
    [localizer, landmarks] = await Promise.all([
      ort.InferenceSession.create(new URL('./models/headshot/head-localizer.onnx', import.meta.url).href, options),
      ort.InferenceSession.create(new URL('./models/headshot/head-landmarks.onnx', import.meta.url).href, options),
    ]);
    // (A first read of each, as the frame loop's nets have, before the lane says it is ready.)
    await localizer.run({ x: new ort.Tensor('float32', new Float32Array(LOC_H * LOC_W), [1, 1, LOC_H, LOC_W]) });
    await landmarks.run({ input: new ort.Tensor('float32', new Float32Array(CROP_FLOATS), [1, 1, CROP, CROP]) });
  } catch (err) {
    port.postMessage({ id: -1, error: `the lane's nets did not load: ${describe(err)}` } satisfies NetReply);
    return;
  }
  port.onmessage = async (m: MessageEvent<NetRequest>) => {
    const { id, net, input } = m.data;
    try {
      const out =
        net === 'localizer'
          ? (await localizer.run({ x: new ort.Tensor('float32', input, [1, 1, LOC_H, LOC_W]) })).logit_box
          : (await landmarks.run({ input: new ort.Tensor('float32', input, [1, 1, CROP, CROP]) })).visibility;
      const output = out.data as Float32Array;
      port.postMessage({ id, output } satisfies NetReply, [output.buffer]);
    } catch (err) {
      port.postMessage({ id, error: `${net}: ${describe(err)}` } satisfies NetReply);
    }
  };
  port.postMessage({ id: -1, output: new Float32Array(0) } satisfies NetReply);
};
