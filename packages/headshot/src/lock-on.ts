// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

import type { HeadTracker } from './index.js';
import WORDS from './lock-on-words.json' with { type: 'json' };

/** The lock-on screen's words. Those not given, or given empty, are the package's own in the player's language
 *  (`language`), but for `stillMore` and `stuckMore`, which are empty unless given. */
export interface LockOnText {
  /** While no head is seen. */
  looking: string;
  lookingMore: string;
  /** While a head is seen and the tracker waits for it to keep still. */
  still: string;
  /** Under `still` at first; empty unless given. */
  stillMore: string;
  /** In place of `stillMore` once a head has been seen for 6 seconds with no lock: where an app says which key or button
   *  calls `recenter()`. Empty unless given, as the package binds none. */
  stuckMore: string;
  locked: string;
}

export interface LockOnOptions {
  /** The element the screen covers, over what is in it; the whole window (a full-screen game too) unless given. It needs a
   *  CSS position other than static. */
  parent?: HTMLElement;
  text?: Partial<LockOnText>;
  /** The language of the package's own words, as a tag such as "de" or "pt-BR", for a game with a language setting of
   *  its own. Unset, the browser's languages in order, then English. The package has words for en, de, es, fr, it, ja,
   *  ko, nl, pl, pt (Brazilian), ru, tr, uk, zh-Hans and zh-Hant. */
  language?: string;
  /** Any CSS colour: the mark, and the brackets once locked. Unset, the page's `--headshot-accent`, else orange. */
  accent?: string;
  /** Any CSS colour: the words and the brackets. Unset, the page's `--headshot-ink`, else off-white. */
  ink?: string;
  /** Any CSS colour, translucent for the game to show through: what covers the game until locked on. Unset, the page's
   *  `--headshot-backdrop`, else black at 60%. */
  backdrop?: string;
  /** A CSS font family for the words. Unset, the page's `--headshot-font`, else the system's. */
  font?: string;
  /** Takes the screen down, with the tracker left as it is. */
  signal?: AbortSignal;
}

type Words = (typeof WORDS)['en'];

/** The package's words for the first of `tags` it has a language for, else English's. */
function wordsFor(tags: readonly string[]): Words {
  for (const tag of tags) {
    const [first, ...rest] = tag.replace(/_/g, '-').toLowerCase().split('-');
    if (first === 'zh') return WORDS[rest.some((p) => ['hant', 'tw', 'hk', 'mo'].includes(p)) ? 'zh-Hant' : 'zh-Hans'];
    if (Object.hasOwn(WORDS, first)) return (WORDS as Record<string, Words>)[first];
  }
  return WORDS.en;
}

/** How long `locked` shows. */
const LOCKED_MS = 700;
/** A head seen this long with no lock is told how to lock on by hand. */
const STUCK_MS = 6000;
/** A head lost for less than this is not told of, so a flicker does not change the words (or have them read out again). */
const LOST_MS = 500;

// (Important, as a page's own rules for what is in it would win over :host's otherwise. The custom properties are not, so
// a page's rules, or ones inherited from further up, can set them.)
const CSS = `
:host { 
  position: absolute !important;
  inset: 0 !important;
  z-index: 2147483647 !important;
  display: block !important;
  box-sizing: border-box !important;
  width: auto !important;
  height: auto !important;
  max-width: none !important;
  max-height: none !important;
  margin: 0 !important;
  padding: 0 !important;
  border: 0 !important;
  opacity: 1 !important;
  transform: none !important;
  overflow: hidden !important;
  container-type: size !important;
  pointer-events: none !important;
  background: var(--headshot-backdrop, rgb(0 0 0 / 0.6)) !important;
  color: var(--headshot-ink, #f2f0ea) !important;
  font: 17px/1.35 var(--headshot-font, system-ui, sans-serif) !important;
  letter-spacing: normal !important;
  text-transform: none !important;
  text-align: center !important;
  transition: background 0.5s !important;
 }
:host(.window) { position: fixed !important; }
:host(.locked) { background: transparent !important; }
svg { position: absolute; left: 50%; top: 50%; width: 220px; height: 220px; margin: -110px; overflow: visible; fill: none; stroke: currentColor; stroke-width: 5; stroke-linecap: round; stroke-linejoin: round; filter: drop-shadow(0 0 3px rgb(0 0 0 / 0.8)); }
circle { fill: var(--headshot-accent, #f0a63a); stroke: none; }
g { transform: scale(calc(1.4 - 0.8 * var(--near))); transition: transform 0.1s linear; }
:host(.locked) g { transform: scale(0.5); stroke: var(--headshot-accent, #f0a63a); transition: transform 0.15s ease-out; }
div { position: absolute; left: 16px; right: 16px; top: calc(50% + 104px); text-shadow: 0 1px 6px #000; }
strong { display: block; font-size: 30px; line-height: 1.2; }
span { display: block; margin-top: 6px; }
@container (max-height: 340px) {
  svg { width: 130px; height: 130px; margin: -65px; }
  div { top: calc(50% + 62px); }
  strong { font-size: 22px; }
  span { margin-top: 2px; font-size: 14px; }
}
@media (prefers-reduced-motion: reduce) { :host { transition: none !important; } g, :host(.locked) g { transition: none; } }
`;

const SVG = 'http://www.w3.org/2000/svg';

function make(name: string, attributes: Record<string, string>, ...children: Element[]): Element {
  const e = document.createElementNS(SVG, name);
  for (const [k, v] of Object.entries(attributes)) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

/**
 * Shows a screen that has the player look at a mark and keep still until the tracker has its first centre, with brackets
 * that close in as `tracker.lockOn` fills. Resolves to true once locked on and the screen is gone, and to false if the
 * tracker stopped or `signal` aborted first. It resolves to true at once, showing nothing, for a tracker that has a
 * centre already (one kept from an earlier session).
 *
 * Until it resolves the poses are not yet centred, so hold the game's view, and best the game, for it. The screen takes
 * no clicks or keys.
 */
export async function lockOn(tracker: HeadTracker, options: LockOnOptions = {}): Promise<boolean> {
  const { parent, signal } = options;
  const own = wordsFor(options.language ? [options.language] : navigator.languages);
  const given = options.text ?? {};
  const text: LockOnText = {
    looking: given.looking || own.looking,
    lookingMore: given.lookingMore || own.lookingMore,
    still: given.still || own.still,
    locked: given.locked || own.locked,
    stillMore: given.stillMore ?? '',
    stuckMore: given.stuckMore ?? '',
  };
  if (signal?.aborted || tracker.stopped) return false;
  if (tracker.lockOn === 1) return true;

  // (No style element or attribute, and no HTML text: a page's content security policy or trusted types refuse none of it.)
  const host = document.createElement('headshot-lock-on');
  const root = host.attachShadow({ mode: 'open' });
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(CSS);
  root.adoptedStyleSheets = [sheet];
  for (const [name, value] of [['accent', options.accent], ['ink', options.ink], ['backdrop', options.backdrop], ['font', options.font]]) {
    if (value !== undefined) host.style.setProperty(`--headshot-${name}`, value, 'important');
  }
  host.style.setProperty('--near', '0');
  const words = document.createElement('div'), title = document.createElement('strong'), more = document.createElement('span');
  words.setAttribute('role', 'status');
  words.append(title, more);
  root.append(
    make('svg', { viewBox: '-100 -100 200 200', 'aria-hidden': 'true' },
      make('circle', { r: '5' }),
      make('g', {}, make('path', { d: 'M-60 -36V-60H-36M36 -60H60V-36M60 36V60H36M-36 60H-60V36' }))),
    words,
  );
  if (!parent) {
    host.className = 'window';
    // (The top layer, where a browser has popovers: over a game's canvas that is full screen.)
    if ('popover' in host) host.popover = 'manual';
  }
  (parent ?? document.body).append(host);
  if (host.popover) host.showPopover();

  const say = (a: string, b: string) => {
    if (title.textContent !== a) title.textContent = a;
    if (more.textContent !== b) more.textContent = b;
  };

  return new Promise<boolean>((resolve) => {
    let seenAt = -Infinity, seenMs = 0, then = performance.now(), lockedAt: number | null = null, asked = 0;
    const end = (locked: boolean) => {
      cancelAnimationFrame(asked);
      signal?.removeEventListener('abort', abort);
      document.removeEventListener('fullscreenchange', raise);
      host.remove();
      resolve(locked);
    };
    const abort = () => end(false);
    // (What goes full screen goes over it: it is put on top again.)
    const raise = () => {
      if (!host.popover) return;
      host.hidePopover();
      host.showPopover();
    };
    const step = () => {
      // (Capped, as no frame comes while the tab is hidden.)
      const now = performance.now(), dt = Math.min(now - then, 100);
      then = now;
      if (tracker.stopped) return end(false);
      asked = requestAnimationFrame(step);
      if (lockedAt !== null) {
        if (now - lockedAt >= LOCKED_MS) end(true);
        return;
      }
      if (tracker.lockOn === 1) {
        lockedAt = now;
        host.classList.add('locked');
        return say(text.locked, '');
      }
      host.style.setProperty('--near', tracker.lockOn.toFixed(3));
      if (tracker.tracking) {
        seenAt = now;
        seenMs += dt;
      }
      if (now - seenAt >= LOST_MS) say(text.looking, text.lookingMore);
      else say(text.still, seenMs > STUCK_MS && text.stuckMore ? text.stuckMore : text.stillMore);
    };
    signal?.addEventListener('abort', abort);
    document.addEventListener('fullscreenchange', raise);
    // (The words come a frame after their element, for a screen reader to take them as a change.)
    asked = requestAnimationFrame(step);
  });
}
