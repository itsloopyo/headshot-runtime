// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// In an iOS or iPadOS app built with Capacitor, the tracker is Apple's own face tracking: the
// app's HeadshotARKit plugin (src/ios/HeadshotARKitPlugin.swift, dist/ios in the package)
// speaks the native tracker's lines, and this is the page's end of it, a NativeHost to give
// startHeadTracker as `native`. In a web view the browser's own tracker cannot run (WebKit on
// iOS will not give ONNX Runtime's WebAssembly the memory it asks for), and ARKit reads the
// face on the Neural Engine at the camera's rate, whatever the page draws. Its poses are smoothed
// in the page as the page's tracker smooths its own (src/smoothed.ts).

import { describe } from './checks.js';
import type { NativeHost } from './native.js';
import { smoothedHost } from './smoothed.js';
import type { Camera } from './types.js';

/** The plugin as Capacitor gives it to the page. */
interface ArkitPlugin {
  open(): Promise<{ available: boolean }>;
  send(o: { line: string }): Promise<void>;
  close(): Promise<void>;
  cameras(): Promise<{ cameras: Camera[] | null }>;
  addListener(event: 'line', listener: (e: { line: string }) => void): Promise<{ remove(): Promise<void> }>;
}

declare global {
  interface Window {
    Capacitor?: { isNativePlatform?(): boolean; getPlatform?(): string; Plugins?: Record<string, unknown> };
  }
}

/**
 * The app's ARKit tracker, as a NativeHost to give startHeadTracker (or prepareHeadTracker)
 * as `native`; undefined where the page is not in an iOS app that has registered the plugin.
 */
export function arkitHost(): NativeHost | undefined {
  const cap = typeof window === 'undefined' ? undefined : window.Capacitor;
  if (!cap?.isNativePlatform?.() || cap.getPlatform?.() !== 'ios') return undefined;
  const plugin = cap.Plugins?.HeadshotARKit as ArkitPlugin | undefined;
  if (!plugin) return undefined;
  let host = hosts.get(plugin);
  if (!host) hosts.set(plugin, (host = hostFor(plugin)));
  return host;
}

/** The one host each plugin has: there is one tracker behind it, and a host is what src/native.ts keeps one tracker running on.
 *  (A host made for each call would leave the first tracker listening to the second's lines, and its close would turn the
 *  second's camera off.) */
const hosts = new WeakMap<ArkitPlugin, NativeHost>();

function hostFor(plugin: ArkitPlugin): NativeHost {
  let listening: Promise<{ remove(): Promise<void> }> | null = null;
  /** Counts the opens: an open overtaken by another, or by a close, while it waited does nothing more (above all it
   *  does not take down the newer one's listener). */
  let opened = 0;
  /** The listener of the open now, for a failure of the host's own to reach as the tracker's error line. */
  let listeningTo: ((line: string) => void) | null = null;
  const unlisten = () => {
    const was = listening;
    listening = null;
    void was?.then((l) => l.remove()).catch((e: unknown) => console.error("headshot: the ARKit tracker's listener could not be removed:", e));
  };
  // (Its poses are smoothed in the page, always: src/smoothed.ts.)
  const host = smoothedHost(
    {
      async open(listener) {
        const mine = ++opened;
        unlisten();
        const mineListener = (line: string) => {
          if (mine === opened) listener(line);
        };
        listeningTo = mineListener;
        const mineListening = plugin.addListener('line', (e) => mineListener(e.line));
        listening = mineListening;
        await mineListening;
        if (mine !== opened) return false;
        const { available } = await plugin.open();
        if (!available && mine === opened) unlisten();
        return available && mine === opened;
      },
      send(line) {
        // (A line not sent fails what waits on its answer at once, with why, rather than when that wait gives up.)
        const to = listeningTo;
        void plugin.send({ line }).catch((e: unknown) => {
          const message = `a line could not be sent to the ARKit tracker: ${describe(e)}`;
          if (to && to === listeningTo) to(JSON.stringify({ type: 'error', message }));
          else console.error(`headshot: ${message}`);
        });
      },
      close() {
        opened++;
        listeningTo = null;
        unlisten();
        void plugin.close().catch((e: unknown) => console.error('headshot: the ARKit tracker could not be closed, so its camera may still be on:', e));
      },
      async cameras() {
        return (await plugin.cameras()).cameras;
      },
    },
  );
  return Object.assign(host, { fixedFov: true as const });
}
