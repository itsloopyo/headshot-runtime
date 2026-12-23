// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Aiming down the sights in the mods' default mode, sights locked: the head turns and leans
// the view as at the hip, and the part of a lean across the aim is handed to the body, so the
// gun and the round come with the eye and the sights stay lined up on it. These are ports of
// cameraunlock-core's AdsFade (ads/ads_fade.h), LeanHandover (ads/lean_handover.h) and zoom
// compensation (camera/zoom_compensation.h). Nothing here touches the page, so Node can test
// it (scripts/demo-ads.test.mjs).

// 1 at the hip and 0 with the sights up: 150 ms down, 250 ms back, smoothstepped, and a
// reversal starts from where the transition is rather than from the end of the leg.
export class AdsFade {
  static LOWER_MS = 150;
  static RAISE_MS = 250;

  #state = 'hip';
  #startMs = 0;
  #durationMs = AdsFade.LOWER_MS;
  #from = 1;
  #target = 1;

  update(aiming, nowMs) {
    const turnDown = aiming && (this.#state === 'hip' || this.#state === 'raising');
    const turnUp = !aiming && (this.#state === 'lowering' || this.#state === 'aiming');
    if (turnDown || turnUp) {
      const from = this.#current(nowMs), target = turnDown ? 0 : 1, distance = Math.abs(target - from);
      if (distance < 1e-6) {
        this.#state = turnDown ? 'aiming' : 'hip';
        return target;
      }
      this.#state = turnDown ? 'lowering' : 'raising';
      this.#from = from;
      this.#target = target;
      // (Scaled by the distance left, so an interrupted leg moves at the rate a whole one does.)
      this.#durationMs = Math.max((turnDown ? AdsFade.LOWER_MS : AdsFade.RAISE_MS) * distance, 1);
      this.#startMs = nowMs;
    }
    const scale = this.#current(nowMs);
    if ((this.#state === 'lowering' || this.#state === 'raising') && this.#elapsed(nowMs) >= this.#durationMs) {
      this.#state = this.#target === 0 ? 'aiming' : 'hip';
    }
    return scale;
  }

  #elapsed(nowMs) {
    return Math.max(nowMs - this.#startMs, 0);
  }

  #current(nowMs) {
    if (this.#state === 'hip') return 1;
    if (this.#state === 'aiming') return 0;
    const elapsed = this.#elapsed(nowMs);
    if (elapsed >= this.#durationMs) return this.#target;
    const t = elapsed / this.#durationMs;
    return this.#from + (this.#target - this.#from) * t * t * (3 - 2 * t);
  }
}

const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

// Splits a lean between the camera, which moves the view and nothing else, and the body,
// which carries the gun and where the round leaves from, as core's LeanHandover does in
// sights locked. There both its fades follow the sights, so here they are one, `sightsUp`
// (0 at the hip, 1 with the sights up). The part of the lean along the aim stays on the
// camera, so leaning in brings the sights closer, short of `forwardStop` metres with the
// sights up. The part across the aim is handed to the body as the sights come up. `lean` and
// `aimForward` (a unit vector along the aim) are in the same frame, and so are the two shares
// that come back, { camera, rig }, which sum to the lean except where the stop holds the eye.
export function splitLean(lean, aimForward, sightsUp, forwardStop) {
  const alongLength = dot(lean, aimForward);
  const lateral = lean.map((v, k) => v - aimForward[k] * alongLength);
  let kept = alongLength;
  if (kept > forwardStop) kept += (forwardStop - kept) * sightsUp;
  return {
    camera: lateral.map((v, k) => aimForward[k] * kept + v * (1 - sightsUp)),
    rig: lateral.map((v) => v * sightsUp),
  };
}

// An angle rescaled so it moves the picture as far as it did at the unzoomed field of view.
// `factor` is the tangent of half the field of view now over that of the unzoomed one.
export function scaleAngleForZoom(angle, factor) {
  if (Math.abs(angle) < Math.PI / 2) return Math.atan(Math.tan(angle) * factor);
  return Math.atan2(Math.sin(angle) * factor, Math.cos(angle));
}

// A lean with its part across `viewAxis` (a unit vector) scaled by `factor` and its part
// along it as it was: leaning in moves nothing across the picture.
export function scaleLeanForZoom(lean, viewAxis, factor) {
  const along = dot(lean, viewAxis);
  return lean.map((v, k) => viewAxis[k] * along + (v - viewAxis[k] * along) * factor);
}
