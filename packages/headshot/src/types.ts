// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

/**
 * A head pose, relative to the centre. Position is in centimetres on OpenTrack's axes: x
 * sway, y heave, z surge. Rotation is in degrees, and as a quaternion. It is the head's own
 * movement, one to one, with no gain: a view that turns by `yaw` degrees turns as far as the
 * head did.
 */
export interface HeadPose {
  x: number;
  y: number;
  z: number;
  yaw: number;
  pitch: number;
  roll: number;
  qw: number;
  qx: number;
  qy: number;
  qz: number;
  /** On performance.now()'s clock: the camera frame's capture time where the browser reports it, otherwise when the frame was handed to the page. */
  captureMs: number;
  /** The first pose from a new centre: one taken at this frame, or one kept from an earlier session and given to start. */
  recentered: boolean;
}

/**
 * Where the tracker runs. In the browser: "wasm", the CPU, in pose workers of their own on
 * WebAssembly's int8 dot product, or "webgpu", the GPU, on ONNX Runtime's WebGPU build. On the
 * GPU the tracker's reads queue behind whatever else the page draws, so a page that keeps the
 * GPU busy (a game) starves it; on the CPU it has threads of its own. Or "native": a program
 * beside a desktop app, on native ONNX Runtime, which the page's work does not slow at all.
 */
export type Backend = 'webgpu' | 'wasm' | 'native';

/** The pose net the package reads the head with. */
export type PoseNet = 'pose-c5';

/**
 * How many times a tracked frame reads the head with the pose net: "four" (a narrow crop, for the head's place and
 * size, and three windows, whose rotations are averaged; what a tracker takes unless told), "spread" (five windows: six
 * reads), "all" (19: nine windows, each cut and mirrored) or "one" (the narrow crop alone, which also gives up the
 * check that turns away a crop whose windows disagree). More windows average more of the pose net's noise out of the
 * rotation, and are more work for the pose net every frame.
 */
export type PoseReads = 'one' | 'four' | 'spread' | 'all';

/** How the CPU path reads: "relaxed", WebAssembly's int8 dot product (relaxed SIMD), or
 *  "plain" SIMD where the browser has no relaxed SIMD, about a fifth of the speed. */
export type CpuSimd = 'relaxed' | 'plain';

export interface Smoothing {
  /** No filter runs twice. "steady" averages a still head's noise out, judging motion from the picture; "headlock"
   *  runs on steady's output and holds a still head still; "accela" and "one-euro" run on the pose
   *  as read, as they were tuned; "off" is the pose as read. The ARKit tracker refuses "steady": it gives no picture. */
  filter: 'off' | 'accela' | 'one-euro' | 'steady' | 'headlock';
  /** For "headlock", "accela" and "one-euro": 0 lightest to 1 heaviest. "steady" has no amount. */
  amount: number;
  /** For "headlock": how firmly an axis the head is not moving is held while it moves another, 0 to 1. */
  headlockMoves: number;
  /** For "headlock": the amount of the filter run on what Headlock gives, 0 to 1, 0 for none.
   *  Headlock follows a moving head as the camera reads it, noise and all; this smooths that. */
  afterHeadlock: number;
  /** For "headlock": the filter run after it, "accela" (unset) or "one-euro". */
  afterHeadlockFilter?: 'one-euro' | 'accela';
}

/** A {@link Smoothing} by the names it had when Headlock was called Hold.
 *  @deprecated Use Smoothing. */
export interface HoldSmoothing {
  filter: 'off' | 'accela' | 'one-euro' | 'steady' | 'hold';
  amount: number;
  holdMoves: number;
  afterHold: number;
  afterHoldFilter?: 'one-euro' | 'accela';
}

/** A box in camera frame pixels. */
export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** The tracker's state after a frame. */
export interface TrackerStatus {
  tracking: boolean;
  frame_width: number;
  frame_height: number;
  /** The camera's diagonal field of view the tracker reads depth at, in degrees. ARKit's status has none. */
  fov_deg?: number;
  /** The crop the next frame is read through. */
  roi: Box | null;
  /** The localizer's last box and its score. */
  localizer: Box | null;
  localizer_score: number;
  /** The head's centre as the pose net read it, frame pixels. */
  head: [number, number] | null;
  /** The head's box as the pose net read it: a square about the head's centre, as tall as the head, frame pixels. ARKit's status has none. */
  head_box?: Box | null;
  /** The head's rotation as the pose net read it, in its own frame (x right, y down, z forward), as w, x, y, z, before the camera's ray is added. ARKit's status has none. */
  head_rotation?: [number, number, number, number] | null;
  /** Frames read in the last second, and the rate the tracker paces itself to. */
  rate_hz: number;
  pace_hz: number;
  /** The camera's frame rate, as the camera gives it or as the video is shown; null when not known. */
  camera_hz: number | null;
  /**
   * Whether the tracker is reading fewer frames than the camera gives: its rate has been under
   * 85% of the camera's, and stays so until it is back over 95%. A page that sees this can
   * give it room, by drawing less or on fewer threads.
   */
  behind: boolean;
  pose_ms: number;
  localizer_ms: number;
  /** The native tracker's: frames let go as older than its stale age when the camera gave them, poses let go as
   *  older than it once read (the tracker held up), both only while fresher ones were coming (with none fresh, late
   *  ones are used: late_frames stays 0 while camera_age_ms is high), and how old the camera's last frame was when it
   *  came, in ms. */
  late_frames?: number;
  late_poses?: number;
  camera_age_ms?: number;
  /** The native tracker's: the longest a line waited to be written to the app since the last status, in ms (an app
   *  slow to read the tracker's lines holds it up). */
  write_most_ms?: number;
  latency_p50_ms: number;
  latency_p95_ms: number;
}

/**
 * The camera's tilt against gravity and its field of view, measured from a few of its first frames. The centre is
 * levelled by it, so a lean toward the screen reads as forward. (A head's turns are read in its own frame at the
 * centre, so a turn reads as yaw however the camera is pitched, with the tilt known or not.) The spreads are relative,
 * for comparing one measurement with another, not calibrated errors.
 */
export interface CameraTilt {
  rollDeg: number;
  /** Positive when the camera looks up. */
  pitchDeg: number;
  /**
   * The diagonal field of view measured, alone. A tracker given no `fovDeg` takes up a mean of it and a usual webcam's,
   * by how sure the measurement is (the status's `fov_deg`), unless the camera's maker lists one.
   */
  fovDeg: number;
  rollSdDeg: number;
  pitchSdDeg: number;
  logFocalSd: number;
  /** In the browser: where the tilt net ran, "webgpu" or "cpu" (one thread). */
  ranOn?: 'webgpu' | 'cpu';
  /** In the browser: why the GPU did not run it, where an adapter was there but it ran on the CPU. */
  gpuRefused?: string;
}

/** The camera's tilt from a phone's or tablet's own gravity sensor, in place of measuring it from the frames. */
export interface DeviceTilt {
  rollDeg: number;
  /** Positive when the camera looks up. */
  pitchDeg: number;
  source: 'gravity';
}

/** The tilt is being worked out (a camera just started, a recenter, or its frames turned an unknown way). Meanwhile the centre stays levelled as it was after a recenter, and is not levelled otherwise. */
export interface CameraTiltMeasuring {
  measuring: true;
}

/** Why the camera's tilt was not measured: tracking goes on with the centre as it was. */
export interface CameraTiltFailed {
  error: string;
}

/** What `onCameraTilt` is told. */
export type CameraTiltReport = CameraTilt | DeviceTilt | CameraTiltMeasuring | CameraTiltFailed;

export interface Camera {
  id: string;
  /** The camera's name. Browsers give names only once the page has been let use a camera. */
  label: string;
}
