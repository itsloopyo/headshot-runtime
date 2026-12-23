// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The messages between the page, the tracker worker, the lane worker and the pose workers.

import type { Backend, CameraTilt, CameraTiltReport, CpuSimd, HeadPose, PoseReads, Smoothing, TrackerStatus } from '../types.js';

/** The side of the crop the pose and landmark nets read (crates/headshot's preprocess::INPUT). */
export const CROP = 129;
export const CROP_FLOATS = CROP * CROP;
/** The localizer's letterboxed frame (crates/headshot's nets::LOC_W and LOC_H). */
export const LOC_W = 288;
export const LOC_H = 224;
/** One pose read: position and size, then the rotation as (x, y, z, w). */
export const POSE_READ_FLOATS = 7;

/** An error's message, for a reply or a status line. */
export const describe = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Page to lane worker, and to each pose worker: the port the tracker worker asks it over. */
export interface PortInit {
  port: MessagePort;
}

/** Tracker worker to lane worker. */
export interface NetRequest {
  id: number;
  net: 'localizer' | 'landmarks';
  input: Float32Array;
}

/** Tracker worker to a pose worker: `count` 129x129 inputs back to back. */
export interface PoseRequest {
  id: number;
  inputs: Float32Array;
  count: number;
}

/** Lane or pose worker to tracker worker. Id -1 says the nets are loaded, or why they could not
 *  be; a pose worker's says which SIMD it reads with. */
export type NetReply = { id: number; output: Float32Array; simd?: CpuSimd } | { id: number; error: string };

/** Tracker worker to tilt worker: a grey frame to measure the camera's tilt on, how far its frames were turned, and
 *  which measuring it is for. */
export interface TiltRequest {
  luma: Uint8Array;
  width: number;
  height: number;
  turn: number;
  generation: number;
  /** The app chose the CPU (backend "wasm"): the net stays off the GPU. */
  cpuOnly: boolean;
}

/** Tilt worker to tracker worker: the frame's measurement (crates/headshot-wasm's measureCameraTilt) with its request's
 *  turn and generation and where the net ran, or why there is none. */
export type TiltReply =
  | { tilt: CameraTilt; turn: number; generation: number; ranOn: 'webgpu' | 'cpu'; gpuRefused: string | null }
  | { error: string; generation: number };

/** A camera's MediaStreamTrack, sent to a worker: TypeScript's worker types have no MediaStreamTrack. */
export interface CameraTrack {
  stop(): void;
}

export type Turn = 0 | 90 | 180 | 270;

/** Page to tracker worker. */
export type ToTracker =
  /** `poseReads` undefined is the tracker's own. */
  | { type: 'init'; lane: MessagePort; pose: MessagePort[]; backend: 'wasm' | 'webgpu' | 'timed'; tiltOnCpu: boolean; fovDeg: number | undefined; smoothing: Smoothing | undefined; poseReads: PoseReads | undefined }
  /** The camera's frames, read in the worker from here on. */
  | { type: 'source'; frames: ReadableStream<VideoFrame> | CameraTrack }
  /** The frames a second the camera gave over the last second, where the page can count them. */
  | { type: 'camera-rate'; hz: number }
  /** A frame the page took from a video, and how many frames a second the video is showing. */
  | { type: 'frame'; frame: VideoFrame; captureEpochMs: number; cameraHz: number | null }
  /** How far clockwise to turn each camera frame before it is read, for a browser that hands the tracker frames the camera's way up. */
  | { type: 'turn'; clockwise: Turn }
  | { type: 'recenter' }
  /** The label of the camera the frames come from, by which a camera whose maker lists its field of view is known. */
  | { type: 'camera'; label: string }
  /** A centre kept from an earlier session, to go on from. */
  | { type: 'centre'; centre: string }
  | { type: 'fov'; fovDeg: number }
  | { type: 'smoothing'; smoothing: Smoothing }
  /** The pose net's reads a frame, from the next frame read. */
  | { type: 'pose-reads'; reads: PoseReads }
  /** Whether to find the camera's tilt, and how: by the net, or by the device's gravity, which follows as `gravity`. Once a start. */
  | { type: 'camera-tilt'; measure: boolean; byGravity: boolean }
  /** The device's acceleration including gravity, held still, m/s² on its own axes, and the screen's angle then. */
  | { type: 'gravity'; x: number; y: number; z: number; screenAngle: number };

/** Tracker worker to page. */
export type FromTracker =
  /** After a timed start, the milliseconds a frame's pose reads took on each path (null where the GPU could not run them) and why the GPU could not, if it could not. */
  | { type: 'ready'; backend: Backend; simd: CpuSimd | null; timings: { wasm: number; webgpu: number | null } | null; gpuRefused: string | null }
  /** The kept centre was read, and goes from the next frame. */
  | { type: 'centre-set' }
  /** The kept centre could not be read, and why. */
  | { type: 'centre-refused'; message: string }
  /** After each frame: whether the tracker read it (or let it go), the pose if it published one, a centre taken or missed at it, and the centre taken, to keep. */
  | { type: 'frame'; read: boolean; pose: HeadPose | null; centre: 'taken' | 'missed' | null; kept: string | null; lockOn: number; tracking: boolean; status: TrackerStatus | null }
  /** The camera's tilt was measured and the centre levelled by it, or it could not be measured, and why. */
  | { type: 'camera-tilt'; measured: CameraTiltReport }
  /** The camera's frames ended (the track stopped). */
  | { type: 'ended' }
  /** The worker was sent a camera track it cannot read (no MediaStreamTrackProcessor): the page is to send frames. */
  | { type: 'source-refused' }
  | { type: 'error'; message: string };
