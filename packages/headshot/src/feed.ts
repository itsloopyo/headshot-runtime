// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

import { FrameFill } from './fill.js';
import { letGo, STALE_MS, type Freshness } from './fresh.js';
import type { StartOptions } from './index.js';
import type { CameraTiltReport, HeadPose, TrackerStatus } from './types.js';

/** What a tracker, in a worker or a native program, says after each frame. */
export interface FrameReport {
  read: boolean;
  pose: HeadPose | null;
  centre: 'taken' | 'missed' | null;
  kept: string | null;
  /** How near the tracker is to its first centre: 1 once there is one. */
  lockOn: number;
  tracking: boolean;
  status: TrackerStatus | null;
}

/**
 * A running tracker's end on the page, wherever the head is read: what it last said, the poses
 * passed on (or let go as too old), the recenters waiting on an answer, and the poses drawn
 * between frames.
 */
export class PoseFeed {
  tracking = false;
  lockOn: number;
  /** The field of view asked for, until a report comes from after it was taken up. One that still has a centre at another was made before. NaN
   *  once another was asked for before it was: whichever is in use then, the centre goes. */
  private fovAsked: number | null = null;
  status: TrackerStatus | null = null;
  readonly freshness: Freshness = { ageMs: null, stale: 0 };
  private readonly fill = new FrameFill();
  /** The first pose from a new centre was let go as too old: the next passed on is marked in its place. */
  private recenteredLetGo = false;
  /** When the last pose fresher than STALE_MS came (performance.now()), -Infinity before any. */
  private freshAt = -Infinity;
  private ended = false;
  /** Recenters asked for and not yet answered. */
  private centring: { resolve: (taken: boolean) => void; reject: (e: Error) => void }[] = [];

  constructor(private readonly options: Pick<StartOptions, 'onPose' | 'onCentre' | 'onCameraTilt' | 'centre'>) {
    // (A tracker given a kept centre has taken it up by the time it is started.)
    this.lockOn = options.centre === undefined ? 0 : 1;
  }

  get stopped(): boolean {
    return this.ended;
  }

  /** A frame's report. `age` puts the pose's capture on the page's clock and gives its age, in milliseconds. */
  frame(m: FrameReport, age: (pose: HeadPose) => number): void {
    if (this.ended) return;
    this.tracking = m.tracking;
    this.status = m.status;
    if (m.lockOn < 1 || m.centre === 'taken' || m.status?.fov_deg === this.fovAsked) this.fovAsked = null;
    if (this.fovAsked === null) this.lockOn = m.lockOn;
    if (m.centre) {
      for (const c of this.centring) c.resolve(m.centre === 'taken');
      this.centring = [];
    }
    if (m.kept) this.options.onCentre?.(m.kept);
    // (onCentre may have stopped the tracker, which then gives no pose.)
    if (this.ended || !m.read) return;
    if (m.pose) this.freshness.ageMs = age(m.pose);
    // (Too old while fresher are coming: the head it shows is gone, and the view holds the last fresh pose. When
    // none is fresh, it is used however late: see letGo.)
    const at = performance.now();
    if (m.pose && this.freshness.ageMs! <= STALE_MS) this.freshAt = at;
    if (m.pose && letGo(this.freshness.ageMs!, at, this.freshAt)) {
      this.freshness.stale++;
      this.recenteredLetGo ||= m.pose.recentered;
    } else {
      if (m.pose && this.recenteredLetGo) {
        m.pose.recentered = true;
        this.recenteredLetGo = false;
      }
      this.fill.take(m.pose);
      this.options.onPose(m.pose);
    }
  }

  /** What the tracker says of the camera's tilt, passed on until the tracker is stopped. */
  cameraTilt(report: CameraTiltReport): void {
    if (!this.ended) this.options.onCameraTilt?.(report);
  }

  /** A recenter, which `ask` sends to the tracker: resolves to whether a centre was taken. */
  recenter(ask: () => void): Promise<boolean> {
    return new Promise<boolean>((resolve, reject) => {
      if (this.ended) return reject(new Error('headshot: recenter was asked of a stopped tracker'));
      this.centring.push({ resolve, reject });
      ask();
    });
  }

  /**
   * A field of view was asked for. At a new one the poses are on a new scale: the centre goes with it, so a pose from it
   * let go leaves nothing to mark. The tracker keeps the centre at the one already in use.
   */
  fovSet(fovDeg: number): void {
    if (this.fovAsked === null && this.status?.fov_deg === fovDeg) return;
    this.fill.restart();
    this.lockOn = 0;
    this.fovAsked = this.fovAsked === null || this.fovAsked === fovDeg ? fovDeg : NaN;
    this.recenteredLetGo = false;
  }

  poseAt(nowMs: number): HeadPose | null {
    return this.fill.at(nowMs);
  }

  /** Ends it, once: `release` lets the tracker's own resources go, then the recenters waiting are rejected. */
  stop(release: () => void): void {
    if (this.ended) return;
    this.ended = true;
    release();
    this.fill.stop();
    for (const c of this.centring) c.reject(new Error('headshot: the tracker stopped before the recenter was answered'));
    this.centring = [];
  }
}
