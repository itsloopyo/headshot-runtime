// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Opening the browser's camera to camera-format.json's rule, and listing the cameras there are.

import type { Camera } from './types.js';
import type { NativeHost } from './native.js';
import rule from './camera-format.json' with { type: 'json' };

/** resizeMode is in the Media Capture spec and Chromium, not yet in TypeScript's DOM types. */
type Constraints = MediaTrackConstraints & { resizeMode?: ConstrainDOMString };

const size = (upToTarget: boolean): Constraints => ({
  width: { min: rule.webcamMinWidth, ideal: rule.targetWidth, ...(upToTarget ? { max: rule.targetWidth } : {}) },
  height: { min: rule.webcamMinHeight, ideal: rule.targetHeight, ...(upToTarget ? { max: rule.targetHeight } : {}) },
  // (The camera's own formats: a cropped picture would not have the field of view the tracker is told.)
  resizeMode: 'none',
});
const atLeast = (fps: number): Constraints => ({ frameRate: { min: fps, ideal: rule.maxFps } });
const OPEN: Constraints = { width: { ideal: rule.targetWidth }, height: { ideal: rule.targetHeight }, frameRate: { ideal: rule.maxFps }, resizeMode: 'none' };
/**
 * camera-format.json's rule (crates/headshot/src/camera.rs), as far as a browser takes it. A page
 * is not shown the camera's formats, only given the nearest to what it asks for, weighing rate and
 * size alike. So the camera is opened asking for the rule's size and rate, and then each of these
 * is asked of that same camera in turn until one is met. Insisting at the open could pick
 * another, faster camera instead. The target is held per side here, by area in the rule.
 */
const fast = rule.maxFps - rule.sameRateFps;
const target = `${rule.targetWidth}x${rule.targetHeight}`, least = `${rule.webcamMinWidth}x${rule.webcamMinHeight}`;
const LADDER: readonly { ask: Constraints; met: string }[] = [
  { ask: { ...size(true), ...atLeast(fast) }, met: `${fast} fps or more from ${least} to ${target}` },
  { ask: { ...size(false), ...atLeast(fast) }, met: `${fast} fps or more, over ${target}` },
  { ask: { ...size(true), ...atLeast(rule.minUsableFps) }, met: `${rule.minUsableFps} fps or more from ${least} to ${target}` },
  { ask: { ...size(false), ...atLeast(rule.minUsableFps) }, met: `${rule.minUsableFps} fps or more, over ${target}` },
  {
    ask: { width: { ideal: rule.targetWidth, max: rule.targetWidth }, height: { ideal: rule.targetHeight, max: rule.targetHeight }, frameRate: { ideal: rule.maxFps }, resizeMode: 'none' },
    met: `at most ${target}, at its fastest`,
  },
];

/**
 * The cameras the page can open. Empty until the page has been let use a camera: until then a
 * browser lists cameras without ids. Given the app's native tracker, the cameras that can
 * open, which are named whether or not the app has been let use one. A camera's id is not the
 * same in both, so list them for the tracker there is: prepare it first, and give `native` only
 * when its `backend` is "native" (one that did not come up leaves the page tracking in the browser).
 */
export async function listCameras(native?: NativeHost): Promise<Camera[]> {
  const listed = await native?.cameras();
  if (listed) return listed;
  const devices = await navigator.mediaDevices.enumerateDevices();
  return devices.filter((d) => d.kind === 'videoinput' && d.deviceId !== '').map((d) => ({ id: d.deviceId, label: d.label }));
}

/** How long an opened camera is given to show its first frame. A phone used as a webcam can take a few seconds. */
const FIRST_FRAME_MS = 10_000;

/** A camera opened and playing in a video of its own. */
export interface Opened {
  video: HTMLVideoElement;
  stream: MediaStream;
}

export async function openCamera(cameraId: string | undefined): Promise<Opened> {
  // (A browser gives navigator.mediaDevices only to a page it holds secure. Without this the page was told
  // "undefined is not an object (evaluating 'navigator.mediaDevices.getUserMedia')".)
  if (!navigator.mediaDevices) {
    const why = isSecureContext
      ? 'it has no navigator.mediaDevices'
      : location.protocol === 'http:'
        ? 'the page came over plain HTTP, and a browser opens a camera only for a page that came over HTTPS or from localhost'
        : 'the browser does not hold the page secure, as it does one that came over HTTPS or from localhost';
    throw new Error(`headshot: this browser gives the page no way to open a camera: ${why}`);
  }
  const constraints: Constraints = cameraId === undefined ? OPEN : { ...OPEN, deviceId: { exact: cameraId } };
  let stream: MediaStream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ video: constraints, audio: false });
  } catch (e) {
    const listed = cameraId === undefined ? undefined : (await listCameras()).find((c) => c.id === cameraId);
    const which = cameraId === undefined ? 'the default camera' : listed ? `the camera ${listed.label || cameraId}` : `camera ${cameraId}, which is not among the cameras there are now,`;
    // (An OverconstrainedError names what could not be met in .constraint, and may leave its message empty.)
    const constraint = e instanceof Error && 'constraint' in e && e.constraint ? ` (${String(e.constraint)})` : '';
    throw new Error(`headshot: ${which} did not start: ${e instanceof Error ? (e.message ? `${e.name}: ${e.message}` : e.name) : String(e)}${constraint}`);
  }
  const track = stream.getVideoTracks()[0];
  let met = -1;
  for (let i = 0; i < LADDER.length && met < 0; i++) {
    try {
      // (Refused, the track keeps the constraints it had.)
      await track.applyConstraints(LADDER[i].ask);
      met = i;
    } catch (e) {
      if (!(e instanceof Error && e.name === 'OverconstrainedError')) {
        stopStream(stream);
        throw e;
      }
    }
  }
  console.info(`headshot: the camera's nearest format to the rule is ${met < 0 ? 'the one it opened with' : LADDER[met].met}`);
  const video = document.createElement('video');
  video.muted = true;
  video.playsInline = true;
  video.srcObject = stream;
  // A camera the system has not let the app use opens all the same on macOS, with a live track
  // that never gives a frame, so play() never settles. It is given up on, and said why.
  let waited = 0;
  try {
    await Promise.race([
      video.play(),
      new Promise<never>((_, reject) => {
        waited = setTimeout(() => {
          const named = track.label ? `the camera ${track.label}` : 'the camera';
          reject(new Error(
            `headshot: ${named} opened but gave no picture in ${FIRST_FRAME_MS / 1000} s. On macOS this is what an app is given when it has not been let use the camera: ` +
              'allow it in System Settings > Privacy & Security > Camera. An app started from a terminal is asking for that terminal, and one whose bundle does not say why it wants the camera (NSCameraUsageDescription) is refused without being asked',
          ));
        }, FIRST_FRAME_MS);
      }),
    ]);
  } catch (e) {
    video.pause();
    video.srcObject = null;
    stopStream(stream);
    throw e;
  } finally {
    clearTimeout(waited);
  }
  const granted = track.getSettings();
  console.info(`headshot: the camera gave ${granted.width}x${granted.height} at ${granted.frameRate} fps`);
  return { video, stream };
}

export const stopStream = (stream: MediaStream) => stream.getTracks().forEach((t) => t.stop());
