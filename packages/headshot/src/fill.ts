// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

import type { HeadPose } from './types.js';

const AXES = ['x', 'y', 'z', 'yaw', 'pitch', 'roll'] as const;
/** AXES from here on are angles, which wrap. */
const FIRST_ANGLE = 3;
type Axes = Record<(typeof AXES)[number], number>;
/** How far past its capture a pose is carried on at the head's speed. crates/headshot/src/fill.rs says how this and
 *  the numbers below were chosen. */
const PREDICT_MS = 90;
/** An axis that slowed by this much between two poses (degrees or centimetres a second) is not
 *  carried on at all, and one that slowed less is in proportion, or a quick stop is drawn past and swung back. */
const BRAKE_PER_S = 40;
/** The time constant over which an axis that slowed is carried on again. */
const RELEASE_MS = 300;
/** The time constant the speed a pose is carried on at is averaged over. */
const SPEED_MS = 40;
/** Two poses further apart than this say nothing of the head's speed (a dropped run of frames). */
const SPEED_GAP_MS = 250;
/** How quickly the view eases toward the pose carried on (per second), as a critically damped spring: its speed
 *  changes gradually, and not at once with every pose. */
const EASE_PER_S = 30;
/** A frame drawn this long after the last is drawn where the head is, not eased toward it. */
const EASE_GAP_MS = 250;

const wrap = (deg: number) => deg - 360 * Math.round(deg / 360);

/** Sets `p`'s quaternion from its angles as the core's from_euler_yxz (crates/headshot/src/quat.rs) does, so the
 *  two agree. */
function setQuaternion(p: HeadPose): void {
  const hy = (p.yaw * Math.PI) / 360, hx = (p.pitch * Math.PI) / 360, hz = (-p.roll * Math.PI) / 360;
  const cy = Math.cos(hy), sy = Math.sin(hy), cx = Math.cos(hx), sx = Math.sin(hx), cz = Math.cos(hz), sz = Math.sin(hz);
  const w = cy * cx * cz + sy * sx * sz, x = cy * sx * cz + sy * cx * sz, y = sy * cx * cz - cy * sx * sz, z = cy * cx * sz - sy * sx * cz;
  const n = Math.hypot(w, x, y, z);
  p.qw = w / n;
  p.qx = x / n;
  p.qy = y / n;
  p.qz = z / n;
}

/** The poses drawn between camera frames: see HeadTracker.poseAt. */
export class FrameFill {
  private latest: HeadPose | null = null;
  /** Whether the last camera frame read gave a pose. */
  private following = false;
  /** Per millisecond, from the latest two poses; zero when they say nothing of it. */
  private speed: Axes = { x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0 };
  /** The speed averaged over SPEED_MS, which is what a pose is carried on at. */
  private steadied: Axes = { x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0 };
  /** How much of its speed each axis is carried on at, 0 to 1. */
  private carry: Axes = { x: 1, y: 1, z: 1, yaw: 1, pitch: 1, roll: 1 };
  /** Where the latest pose is carried on to, worked out in at() (kept, as at() runs every drawn frame). */
  private target: Axes = { x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0 };
  private shown: HeadPose | null = null;
  /** The speed the view is moving at, per millisecond. */
  private shownSpeed: Axes = { x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0 };
  private shownAt = -Infinity;
  /** A new centre came, and is yet to be drawn. */
  private centredAfresh = false;
  /** Poses still to come that are drawn as they are, without a speed or easing (see restart). */
  private unsettled = 0;

  take(pose: HeadPose | null): void {
    const before = this.latest;
    const dt = pose && before ? pose.captureMs - before.captureMs : 0;
    const settled = this.unsettled === 0;
    if (pose && !settled) {
      this.unsettled--;
      this.shown = null;
    }
    const known = settled && pose && before && this.following && !pose.recentered && dt > 0 && dt <= SPEED_GAP_MS;
    const released = 1 - Math.exp(-dt / RELEASE_MS);
    const averaged = 1 - Math.exp(-dt / SPEED_MS);
    for (let i = 0; i < AXES.length; i++) {
      const a = AXES[i];
      if (!known) {
        this.speed[a] = 0;
        this.steadied[a] = 0;
        this.carry[a] = 1;
        continue;
      }
      const speedBefore = this.speed[a];
      this.speed[a] = (i >= FIRST_ANGLE ? wrap(pose[a] - before[a]) : pose[a] - before[a]) / dt;
      const slowedPerS = (Math.abs(speedBefore) - Math.abs(this.speed[a])) * 1000;
      const braked = Math.min(Math.max(1 - slowedPerS / BRAKE_PER_S, 0), 1);
      this.carry[a] = Math.min(braked, this.carry[a] + (1 - this.carry[a]) * released);
      this.steadied[a] += (this.speed[a] - this.steadied[a]) * averaged;
    }
    this.following = pose !== null;
    if (!pose) {
      this.stand();
      return;
    }
    // A new centre is a jump in every pose to come: drawn at once, not eased across.
    if (pose.recentered) {
      this.shown = null;
      this.centredAfresh = true;
    }
    this.latest = pose;
  }

  /** Poses on a new scale (a new field of view) from the next frame on. The frame being read
   *  when it is asked may still come on the old one, so two poses are drawn as they come. */
  restart(): void {
    this.unsettled = 2;
  }

  at(nowMs: number): HeadPose | null {
    const p = this.latest;
    if (!p || !this.following) {
      // (Kept, so a head found again is eased to from where the view was, not jumped to.)
      if (this.shown && nowMs > this.shownAt) this.shownAt = nowMs;
      return null;
    }
    const gap = nowMs - this.shownAt;
    if (this.shown && gap <= 0) return this.draw(false);
    const ahead = Math.min(Math.max(nowMs - p.captureMs, 0), PREDICT_MS);
    const target = this.target;
    for (const a of AXES) target[a] = p[a] + this.steadied[a] * this.carry[a] * ahead;
    const shown = gap <= EASE_GAP_MS ? this.shown : null;
    const s = { ...(this.shown ?? p), captureMs: p.captureMs };
    const rate = EASE_PER_S / 1000;
    const left = Math.exp(-rate * gap);
    for (let i = 0; i < AXES.length; i++) {
      const a = AXES[i];
      s[a] = target[a];
      if (shown) {
        const off = i >= FIRST_ANGLE ? wrap(shown[a] - target[a]) : shown[a] - target[a];
        const pull = this.shownSpeed[a] + rate * off;
        s[a] += (off + pull * gap) * left;
        this.shownSpeed[a] = (this.shownSpeed[a] - rate * pull * gap) * left;
      } else this.shownSpeed[a] = 0;
      if (i >= FIRST_ANGLE) s[a] = wrap(s[a]);
    }
    this.shown = s;
    this.shownAt = nowMs;
    return this.draw(true);
  }

  private draw(fresh: boolean): HeadPose {
    const recentered = fresh && this.centredAfresh;
    if (fresh) this.centredAfresh = false;
    const drawn = { ...this.shown!, recentered };
    setQuaternion(drawn);
    return drawn;
  }

  stop(): void {
    this.latest = null;
    this.following = false;
    this.stand();
  }

  /** The view stands still while no head is followed, so it sets off again from rest. */
  private stand(): void {
    for (const a of AXES) this.shownSpeed[a] = 0;
  }
}
