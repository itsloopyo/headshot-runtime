// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The camera's tilt, as the tracker worker watches it: which way up is found from the device's
// gravity where the page has it, and otherwise measured with the tilt net in a worker of its own
// (tilt-worker.ts) on the frames the tracker (crates/headshot-wasm) asks for, which also turns
// up with the frames and levels the centre. This holds only the worker's life and what the page
// is told.

import type { CameraTilt, CameraTiltReport } from '../types.js';
import { describe, type TiltReply, type TiltRequest } from './protocol.js';

/** The tracker's end of it: crates/headshot-wasm's HeadTracker. */
export interface TiltTracker {
  startCameraTilt(): void;
  measureCameraTiltAgain(): void;
  cameraTiltMeasured(read: CameraTilt, turnDeg: number): CameraTilt | null;
  cameraTiltFailed(): boolean;
  levelByGravity(x: number, y: number, z: number, screenAngleDeg: number): { rollDeg: number; pitchDeg: number } | null;
  clearCameraTilt(): void;
  setTurn(clockwiseDeg: number): void;
}

/** A tilt worker, as the tracker worker uses one. */
export interface TiltWorker {
  postMessage(m: TiltRequest, transfer: Transferable[]): void;
  terminate(): void;
  onmessage: ((e: { data: TiltReply }) => void) | null;
  onerror: ((e: { message?: string; preventDefault(): void }) => void) | null;
}

export interface Grey {
  luma: Uint8Array;
  width: number;
  height: number;
}

export class TiltWatch {
  /** How the page said the tilt is to be found: not at all until it says. */
  private by: 'net' | 'gravity' | null = null;
  /** The net's measuring starts at the next pose, so that loading it never holds the first pose up. */
  private due = false;
  private worker: TiltWorker | null = null;
  /** Counts each measuring started, so that an answer to an older one is let go. */
  private generation = 0;
  /** The turn the tracker has been told, and the one the last frame read was turned by. */
  private turn = 0;
  private frameTurn = 0;
  private shape: [number, number] | null = null;

  constructor(
    private readonly tracker: TiltTracker,
    private readonly spawn: () => TiltWorker,
    private readonly tell: (report: CameraTiltReport) => void,
    private readonly cpuOnly: boolean,
  ) {}

  /** The page's word on it, once a start: not at all, by the net, or by the device's gravity (which the page then sends). */
  configure(measure: boolean, byGravity: boolean): void {
    if (!measure) return;
    this.by = byGravity ? 'gravity' : 'net';
    if (byGravity) this.tell({ measuring: true });
    else this.due = true;
  }

  /** Before a frame is read, turned `turn` degrees clockwise and `width` x `height` as read. */
  beforeFrame(turn: number, width: number, height: number): void {
    const turned = turn !== this.frameTurn;
    this.frameTurn = turn;
    if (turn !== this.turn) {
      this.tracker.setTurn(turn);
      this.turn = turn;
    }
    const was = this.shape;
    this.shape = [width, height];
    // Frames that came the other way about with no turn of ours (a browser that turns them with the screen itself) are
    // turned by a quarter one way or the other: their up is not known until it is found again.
    if (!turned && was && width !== height && was[0] === height && was[1] === width && this.by) {
      if (this.by === 'gravity') {
        this.tracker.clearCameraTilt();
        this.tell({ measuring: true });
      } else if (!this.due) this.restart();
    }
  }

  /** After a frame is read: sends it to be measured if the tracker asks, and starts the measuring at the first pose. */
  afterFrame(measureTilt: boolean, posed: boolean, grey: Grey): void {
    if (measureTilt) this.send(grey);
    if (this.due && posed) {
      this.due = false;
      this.restart();
    }
  }

  /**
   * A recenter: the camera may have been moved, so the net measures it again, the centre levelled as it is until then.
   * (By gravity, the page reads it again and sends it.)
   */
  recentered(): void {
    if (this.by !== 'net' || this.due) return;
    this.tracker.measureCameraTiltAgain();
    this.tell({ measuring: true });
  }

  /** The device's gravity, held still, as the page read it, with the screen's angle then and the turn the page said for it. */
  gravity(x: number, y: number, z: number, screenAngleDeg: number, turn: number): void {
    if (this.by !== 'gravity') return;
    // (It is for frames turned so, which may not have been read yet.)
    if (turn !== this.turn) {
      this.tracker.setTurn(turn);
      this.turn = turn;
    }
    const levelled = this.tracker.levelByGravity(x, y, z, screenAngleDeg);
    if (levelled) this.tell({ ...levelled, source: 'gravity' });
  }

  private restart(): void {
    this.generation++;
    this.tracker.startCameraTilt();
    this.tell({ measuring: true });
  }

  private end(): void {
    this.worker?.terminate();
    this.worker = null;
  }

  private failed(why: string): void {
    const over = this.tracker.cameraTiltFailed();
    this.end();
    if (over) this.tell({ error: why });
  }

  private send(grey: Grey): void {
    try {
      if (!this.worker) this.worker = this.started();
      const luma = grey.luma.slice();
      this.worker.postMessage({ luma, width: grey.width, height: grey.height, turn: this.turn, generation: this.generation, cpuOnly: this.cpuOnly }, [luma.buffer]);
    } catch (e) {
      // (A page whose policy refuses the worker, or a browser with no workers in workers: tracking goes on.)
      this.failed(`the camera tilt worker could not be started: ${describe(e)}`);
    }
  }

  private started(): TiltWorker {
    const w = this.spawn();
    w.onmessage = ({ data }) => {
      // (An answer from a worker let go, or to a measuring started again since.)
      if (w !== this.worker || data.generation !== this.generation) return;
      if ('error' in data) return this.failed(data.error);
      const levelled = this.tracker.cameraTiltMeasured(data.tilt, data.turn);
      if (levelled) {
        this.end();
        this.tell({ ...levelled, ranOn: data.ranOn, ...(data.gpuRefused ? { gpuRefused: data.gpuRefused } : {}) });
      }
    };
    w.onerror = (e) => {
      // (Tracking goes on without the tilt: the error is told as the tilt's, not left to end the tracker.)
      e.preventDefault();
      if (w === this.worker) this.failed(`the camera tilt worker failed: ${e.message || 'its script did not load'}`);
    };
    return w;
  }
}
