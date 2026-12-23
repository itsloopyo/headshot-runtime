// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

/** Older than this when it comes to the page, a pose is let go while fresher ones are coming: the head it shows is gone,
 *  and the view holds the last fresh pose. (A pose comes some 30 to 120 ms after its frame was taken; one held up
 *  for longer anywhere on the way, by a camera that hands frames over late or a tracker or page held up, would set the
 *  view where the head was.) But when none has been fresh for as long (the machine held up, a camera late for a
 *  while), each is used however old: a view that follows the head late is better than one that stops. */
export const STALE_MS = 300;

/** Whether a pose `ageMs` old is let go, the last fresh one having come at `freshAt` (ms, on the clock `now` is on;
 *  -Infinity before any): only when it is older than STALE_MS and a fresh one came within STALE_MS. */
export function letGo(ageMs: number, now: number, freshAt: number): boolean {
  return ageMs > STALE_MS && now - freshAt < STALE_MS;
}

/** How fresh the poses are as they come: how old the last was, and how many were let go as older than STALE_MS. */
export interface Freshness {
  /** Milliseconds from the frame's capture to the pose's coming to the page; null before the first. */
  ageMs: number | null;
  /** Poses let go at the page as older than STALE_MS while fresher ones were coming (see letGo). */
  stale: number;
}
