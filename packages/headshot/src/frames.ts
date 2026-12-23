// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

import type { ToTracker, Turn } from './assets/protocol.js';
import { describe } from './checks.js';

/** MediaStreamTrackProcessor: Chromium's, on the page's thread; not yet in TypeScript's types. */
declare const MediaStreamTrackProcessor: { new (init: { track: MediaStreamTrack; maxBufferSize?: number }): { readable: ReadableStream<VideoFrame> } } | undefined;

/**
 * How a running browser tracker's camera frames reach its tracker worker: straight from a copy
 * of the camera's track where the browser can hand one to a worker, and otherwise taken from
 * the video on the page's thread as it shows each.
 */
export class CameraFrames {
  /** Where the frames are taken (see HeadTracker.frames). */
  where: 'worker' | 'page' = 'page';
  /** The tracker's own copy of the camera track, when its frames go straight to the worker. */
  private ownTrack: MediaStreamTrack | undefined;
  /** While the frames go to the worker, a once-a-second check on the camera. */
  private watch = 0;
  private callback = 0;
  /** A frame sent from the page is being read; frames that come meanwhile are let go. */
  private busy = false;
  private readonly source: MediaProvider | null;
  private readonly camera: MediaStreamTrack | undefined;
  // The video's frame rate as it is shown, for the tracker to weigh its own against: the rate
  // the camera gives, which in a dim room can be half the rate it was set to.
  private shownHz: number | null = null;
  private countFrom: { at: number; presented: number } | undefined;

  /** `fail` ends the tracker; `stopped` says whether it has ended. */
  constructor(
    private readonly video: HTMLVideoElement,
    private readonly send: (m: ToTracker, transfer?: Transferable[]) => void,
    private readonly fail: (e: Error) => void,
    private readonly stopped: () => boolean,
  ) {
    this.source = video.srcObject;
    this.camera = this.source instanceof MediaStream ? this.source.getVideoTracks()[0] : undefined;
    // (iPadOS asks for desktop pages, so its Safari says Macintosh: a Mac has no touch screen.)
    const iPad = /iPad/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);
    const sensorWay = (iPad || /iPhone/.test(navigator.userAgent)) && this.camera?.getSettings().facingMode === 'user' && typeof VideoFrame !== 'undefined' && !('rotation' in VideoFrame.prototype) && screen.orientation !== undefined;
    this.uprightAt = sensorWay ? (iPad ? 180 : 270) : null;
    this.turnsWithScreen = iPad ? -1 : 1;
  }

  /** Starts sending frames, to the worker where the browser can and otherwise from the page. */
  start(): void {
    if (this.uprightAt !== null) {
      this.sendTurn();
      screen.orientation.addEventListener('change', this.sendTurn);
    }
    if (!this.toWorker()) this.onPage();
  }

  /**
   * Safari on an iPhone and an iPad hands the page its front camera's frames the sensor's way up
   * whichever way the device is held, and marks no turn on them (VideoFrame has no rotation
   * there), though the video on the page is shown upright. An iPhone held upright has the face
   * lying 90 degrees to the left, with the volume buttons on top it is upright (screen angle
   * 270), and with them underneath it is upside down. An iPad's face is upright in landscape with
   * its buttons on the bottom edge, which its Safari gives as screen angle 180, and its frames turn
   * the other way from an iPhone's as the screen's angle grows: turned the iPhone's way, both
   * portrait poses found no head. This is the screen angle at which the frames come upright, or
   * null where they are not turned. Other cameras have not been seen to do this.
   */
  private readonly uprightAt: 180 | 270 | null;
  /** 1 where the frames are turned clockwise as the screen's angle grows, -1 the other way. */
  private readonly turnsWithScreen: 1 | -1;

  private readonly sendTurn = () => this.send({ type: 'turn', clockwise: ((((screen.orientation.angle - this.uprightAt!) * this.turnsWithScreen + 360) % 360) as Turn) });

  /** The tracker read the frame the page sent last. */
  read(): void {
    this.busy = false;
  }

  /** The worker could not read the camera's track: the frames are taken on the page. */
  refused(): void {
    clearInterval(this.watch);
    this.onPage();
  }

  /** Stops taking frames. The tracker's copy of the track is let go by `release`. */
  halt(): void {
    if (this.uprightAt !== null) screen.orientation.removeEventListener('change', this.sendTurn);
    this.video.cancelVideoFrameCallback(this.callback);
    clearInterval(this.watch);
  }

  release(): void {
    this.ownTrack?.stop();
  }

  // A frame is timed at its capture where the browser says, otherwise at its callback, and sent
  // as a time since the epoch: the worker's performance.now() counts from its own start.
  private readonly onFrame: VideoFrameRequestCallback = (now, meta) => {
    if (this.stopped()) return;
    if (!this.countFrom) this.countFrom = { at: now, presented: meta.presentedFrames };
    else if (now - this.countFrom.at >= 1000) {
      this.shownHz = ((meta.presentedFrames - this.countFrom.presented) * 1000) / (now - this.countFrom.at);
      this.countFrom = { at: now, presented: meta.presentedFrames };
    }
    // One frame is read at a time; frames that come while one is read are let go.
    if (!this.busy) {
      this.busy = true;
      let frame: VideoFrame | undefined;
      try {
        frame = new VideoFrame(this.video);
        this.send({ type: 'frame', frame, captureEpochMs: performance.timeOrigin + (meta.captureTime ?? now), cameraHz: this.shownHz }, [frame]);
      } catch (e) {
        frame?.close();
        return this.fail(new Error(`headshot: a camera frame could not be sent to the tracker: ${describe(e)}`));
      }
    }
    this.callback = this.video.requestVideoFrameCallback(this.onFrame);
  };

  private onPage(): void {
    this.where = 'page';
    this.callback = this.video.requestVideoFrameCallback(this.onFrame);
  }

  /** Sends the camera's frames straight to the tracker worker where the browser can; false where not. */
  private toWorker(): boolean {
    const { camera, source, video } = this;
    if (!camera || camera.readyState !== 'live') return false;
    const own = camera.clone();
    try {
      // Chromium: the processor's stream, sent to the worker, is read there, off this thread.
      if (typeof MediaStreamTrackProcessor !== 'undefined') {
        const readable = new MediaStreamTrackProcessor({ track: own, maxBufferSize: 1 }).readable;
        this.send({ type: 'source', frames: readable }, [readable as unknown as Transferable]);
        this.ownTrack = own;
      } else {
        // Safari: the track itself goes to the worker, which has the processor (or says it has not).
        this.send({ type: 'source', frames: own }, [own as unknown as Transferable]);
      }
    } catch (e) {
      own.stop();
      // (This browser cannot hand the stream or the track to a worker: the frames are taken on the page.)
      if (e instanceof DOMException && e.name === 'DataCloneError') return false;
      throw new Error(`headshot: the camera's frames could not be sent to the tracker worker: ${describe(e)}`);
    }
    this.where = 'worker';
    // The tracker's copy goes on when the page lets its own camera go, so it is let go with it:
    // the video given another stream, or the camera's track stopped.
    let counted: { at: number; frames: number } | undefined;
    this.watch = window.setInterval(() => {
      if (video.srcObject !== source || camera.readyState === 'ended') return this.fail(new Error("headshot: the video's camera stopped or was changed; the tracker follows one camera from start to stop"));
      // Chromium counts the frames the camera gives (MediaStreamTrack.stats), which the worker cannot see it skip.
      const stats = (this.ownTrack as (MediaStreamTrack & { stats?: { totalFrames: number } }) | undefined)?.stats;
      if (!stats) return;
      const now = performance.now();
      if (counted) this.send({ type: 'camera-rate', hz: ((stats.totalFrames - counted.frames) * 1000) / (now - counted.at) });
      counted = { at: now, frames: stats.totalFrames };
    }, 1000);
    return true;
  }
}
