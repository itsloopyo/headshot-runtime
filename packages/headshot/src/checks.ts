// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

import type { HoldSmoothing, PoseReads, Smoothing } from './types.js';

/** An error's message, for a message of the package's own. */
export const describe = (e: unknown) => (e instanceof Error ? e.message : String(e));

const FILTERS: readonly Smoothing['filter'][] = ['off', 'accela', 'one-euro', 'steady', 'headlock'];
const AFTER_HEADLOCK_FILTERS: readonly NonNullable<Smoothing['afterHeadlockFilter']>[] = ['one-euro', 'accela'];

/** Whether the browser says it is a phone or tablet: an Android, iPhone or iPad user agent, or userAgentData.mobile. */
export function handheld(): boolean {
  const ua = navigator.userAgent;
  const uaData = (navigator as Navigator & { userAgentData?: { mobile: boolean } }).userAgentData;
  // (iPadOS asks for desktop pages, so it says Macintosh: a Mac has no touch screen.)
  return uaData?.mobile === true || /Android|iPhone|iPad|iPod/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1);
}

export function checkFov(fovDeg: number): void {
  if (!(Number.isFinite(fovDeg) && fovDeg > 0 && fovDeg < 180)) throw new RangeError(`headshot: a field of view of ${fovDeg} degrees: it is between 0 and 180`);
}

const POSE_READS: readonly PoseReads[] = ['one', 'four', 'spread', 'all'];
/** The reads a tracker takes unless told (the core's PoseReads::default()). */
export const DEFAULT_POSE_READS: PoseReads = 'four';

export function checkPoseReads(reads: PoseReads): void {
  if (!POSE_READS.includes(reads)) throw new RangeError(`headshot: no pose reads called ${JSON.stringify(reads)}: it is one of ${POSE_READS.map((r) => JSON.stringify(r)).join(', ')}`);
}

/** `s`, by the names it has now. A field by its old name stands over the same one by its new: an app from before the
 *  names changed spreads its own over DEFAULT_SMOOTHING. */
export function namedSmoothing(s: Smoothing | HoldSmoothing): Smoothing {
  const { filter, holdMoves, afterHold, afterHoldFilter, ...rest } = s as Omit<Smoothing, 'filter'> & Omit<Partial<HoldSmoothing>, 'filter'> & { filter: Smoothing['filter'] | 'hold' };
  return {
    ...rest,
    filter: filter === 'hold' ? 'headlock' : filter,
    ...(holdMoves !== undefined && { headlockMoves: holdMoves }),
    ...(afterHold !== undefined && { afterHeadlock: afterHold }),
    ...(afterHoldFilter !== undefined && { afterHeadlockFilter: afterHoldFilter }),
  };
}

/** The name an app shows its user for each smoothing filter. */
export const SMOOTHING_LABELS: Readonly<Record<Smoothing['filter'], string>> = Object.freeze({ headlock: 'Headlock', 'one-euro': 'One Euro', accela: 'Accela', steady: 'Steady', off: 'Off' });

export function checkSmoothing(s: Smoothing): void {
  if (!FILTERS.includes(s.filter)) throw new RangeError(`headshot: no smoothing filter called ${JSON.stringify(s.filter)}: it is one of ${FILTERS.join(', ')}`);
  if (s.afterHeadlockFilter !== undefined && !AFTER_HEADLOCK_FILTERS.includes(s.afterHeadlockFilter)) throw new RangeError(`headshot: no filter after Headlock called ${JSON.stringify(s.afterHeadlockFilter)}: it is one of ${AFTER_HEADLOCK_FILTERS.join(', ')}`);
  for (const [name, v] of [['amount', s.amount], ['headlockMoves', s.headlockMoves], ['afterHeadlock', s.afterHeadlock]] as const) {
    if (!(Number.isFinite(v) && v >= 0 && v <= 1)) throw new RangeError(`headshot: smoothing ${name} of ${v}: it is from 0 to 1`);
  }
}

/** The start was given a centre the tracker cannot read: one of another version, or taken at another field of view. */
export class CentreRefusedError extends Error {
  override name = 'CentreRefusedError';
}
