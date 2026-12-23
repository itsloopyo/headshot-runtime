// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// A phone's or tablet's gravity, as the page reads it, for the tracker to level by in place of
// measuring the camera's tilt with the net. Only where the browser gives it: iOS asks the person
// first (DeviceMotionEvent.requestPermission, from a tap), and this never asks; an app that has
// asked gets it.

import { handheld } from './checks.js';

/** How long the page waits for a motion event before it takes the net instead. */
const FIRST_MS = 1000;
/** Gravity is the mean of this long's readings, which takes the hand's shake out. */
const MEAN_MS = 1000;
const LEAST_READINGS = 5;

/**
 * Reads gravity for the tracker. `decide` is called once: true when the device gives gravity (its
 * readings follow through `reading`, a second's mean at a time, until `settled`), false when it
 * does not and the net is to measure the tilt. `camera` is the camera being tracked: only a front
 * camera ("user") is levelled by gravity, as the mapping is for a camera facing the person.
 */
export class GravityReader {
  private sum = [0, 0, 0];
  private count = 0;
  private from = 0;
  private timer = 0;
  private decided = false;
  private byGravity = false;
  private listening = false;
  /** Gravity is being read anew and no reading of it has been sent yet. */
  private wanted = false;

  constructor(
    private readonly camera: MediaStreamTrack | undefined,
    private readonly decide: (byGravity: boolean) => void,
    private readonly reading: (x: number, y: number, z: number, screenAngle: number) => void,
  ) {}

  start(): void {
    const front = this.camera?.getSettings().facingMode === 'user';
    if (!front || !handheld() || typeof DeviceMotionEvent === 'undefined' || !screen.orientation) return this.settle(false);
    this.listen();
    this.timer = window.setTimeout(() => this.settle(false), FIRST_MS);
  }

  /** The tracker levelled by a reading: no more are needed until the screen turns, unless gravity has been asked for again since. */
  settled(): void {
    if (!this.wanted) this.unlisten();
  }

  /** The tracker let its level go (its frames turned a way it was not told), or a recenter (the device may have been moved): gravity is read again. */
  readAgain(): void {
    if (this.byGravity) this.listen();
  }

  stop(): void {
    clearTimeout(this.timer);
    this.unlisten();
    screen.orientation?.removeEventListener('change', this.turned);
  }

  private settle(byGravity: boolean): void {
    if (this.decided) return;
    this.decided = true;
    this.byGravity = byGravity;
    clearTimeout(this.timer);
    if (!byGravity) this.unlisten();
    else screen.orientation.addEventListener('change', this.turned);
    this.decide(byGravity);
  }

  private listen(): void {
    this.wanted = true;
    this.count = 0;
    this.sum = [0, 0, 0];
    if (this.listening) return;
    this.listening = true;
    window.addEventListener('devicemotion', this.motion);
  }

  private unlisten(): void {
    if (!this.listening) return;
    this.listening = false;
    window.removeEventListener('devicemotion', this.motion);
  }

  /** The screen turned: gravity is read again for it. */
  private readonly turned = () => this.listen();

  private readonly motion = (e: DeviceMotionEvent) => {
    const g = e.accelerationIncludingGravity;
    if (g?.x == null || g.y == null || g.z == null) return;
    if (!this.decided) this.settle(true);
    const now = performance.now();
    if (this.count === 0) this.from = now;
    this.sum[0] += g.x;
    this.sum[1] += g.y;
    this.sum[2] += g.z;
    this.count++;
    if (now - this.from >= MEAN_MS && this.count >= LEAST_READINGS) {
      const [x, y, z] = this.sum.map((v) => v / this.count);
      this.count = 0;
      this.sum = [0, 0, 0];
      this.wanted = false;
      this.reading(x, y, z, screen.orientation.angle);
    }
  };
}
