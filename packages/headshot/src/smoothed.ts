// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The tracker's smoothing in the page, for a native tracker that sends its poses as it reads them:
// ARKit's on iOS (src/arkit.ts), which has none of the Headshot tracker's own. The poses go
// through the same filters the page's tracker and the native one run (Hold, then One Euro or
// Accela: headshot-wasm's PoseFilter), with still told from moving by the pose's own speed, since
// ARKit gives no picture to tell it by.

import type { NativeHost } from './native.js';
import type { HeadPose } from './types.js';
import type { PoseFilter } from './assets/headshot_wasm.js';

type Smoothing = { filter: string; amount: number; holdMoves: number; afterHold: number; afterHoldFilter?: string };

/** `host`, with its poses smoothed in the page. */
export function smoothedHost(host: NativeHost): NativeHost {
  let filter: PoseFilter | null = null;
  let loading: Promise<PoseFilter> | null = null;
  /** The smoothing asked for last, for a filter made after it was asked. */
  let asked: Smoothing | null = null;
  /** As asked. (Until a smoothing is asked for, the filter's own default: the core's output::WEBCAM_SMOOTHING, as
   *  DEFAULT_SMOOTHING is; a host keeps none of its own.) */
  const set = (f: PoseFilter, s: Smoothing) => f.setSmoothing(s.filter, s.amount, s.holdMoves, s.afterHold, s.afterHoldFilter);
  /** Counts the opens, so that the lines of a tracker opened before are not passed to the next's listener. */
  let opened = 0;

  const load = (): Promise<PoseFilter> => {
    loading ??= (async () => {
      const wasm = await import('./assets/headshot_wasm.js');
      await wasm.default({ module_or_path: new URL('./assets/headshot_wasm_bg.wasm', import.meta.url) });
      filter = new wasm.PoseFilter();
      if (asked) set(filter, asked);
      return filter;
    })();
    loading.catch(() => (loading = null));
    return loading;
  };

  const smooth = (f: PoseFilter, line: string): string => {
    let m: { type?: string; read?: boolean; pose?: HeadPose | null; centre?: string | null };
    try {
      m = JSON.parse(line);
    } catch {
      // (Not JSON: passed on, for src/native.ts to say the tracker wrote a line that is not.)
      return line;
    }
    if (m.type !== 'frame' || !m.read) return line;
    // (A new centre: the smoothing starts again from it, as the page's tracker's does.)
    if (m.centre === 'taken' || m.pose?.recentered) f.reset();
    if (!m.pose) return line;
    const p = m.pose;
    const [x, y, z, yaw, pitch, roll, qx, qy, qz, qw] = f.filter(p.x, p.y, p.z, p.yaw, p.pitch, p.roll, p.captureMs);
    Object.assign(p, { x, y, z, yaw, pitch, roll, qx, qy, qz, qw });
    return JSON.stringify(m);
  };

  return {
    async open(listener) {
      const mine = ++opened;
      const f = await load();
      f.reset();
      return host.open((line) => {
        if (mine === opened) listener(smooth(f, line));
      });
    },
    send(line) {
      // (Kept, for the smoothing done here; and passed on all the same, for the tracker to answer.)
      if (line.includes('"smoothing"')) {
        let m: ({ type?: string } & Smoothing) | undefined;
        try {
          m = JSON.parse(line);
        } catch {
          // (Not JSON: the tracker says so.)
        }
        if (m?.type === 'smoothing') {
          const s = { filter: m.filter, amount: m.amount, holdMoves: m.holdMoves, afterHold: m.afterHold, afterHoldFilter: m.afterHoldFilter };
          // (A smoothing the filter refuses is thrown to the caller, and not kept for a filter made later.)
          if (filter) set(filter, s);
          asked = s;
        }
      }
      host.send(line);
    },
    close() {
      opened++;
      host.close();
    },
    cameras: () => host.cameras(),
  };
}
