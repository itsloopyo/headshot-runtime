// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The screen as a window. The picture is drawn from where the eye really is in front of the
// screen, through the screen's own rectangle (an off-axis projection), so a point on the glass
// stays where it is wherever the head goes, a point behind the glass follows the head part of
// the way, and one in front of it goes the other way. Distances are in metres on the screen's
// axes: the origin at the middle of the picture, x right, y up, z out of the screen towards the
// viewer. Nothing here touches the page, so Node can test it (scripts/demo-offaxis.test.mjs).

// The opening the window demos lay their scenes out behind, in their own units: 0.6 across at
// 16:9. Each page scales it to the largest that fits its picture.
export const OPENING = { halfWidth: 0.3, halfHeight: 0.16875 };

// The nearest the eye is let come to the glass, so the picture never divides by nothing.
export const CLOSEST = 0.05;

// Where the eye is, from a pose on OpenTrack's axes (centimetres, relative to the centre), for
// a head that was `distance` metres straight out from the middle of the picture when it was
// centred. Sway and heave come the other way and the same way as the screen's x and y, and
// surge back from the screen is +z on both.
export function eyeFrom(pose, distance) {
  return [-pose.x / 100, pose.y / 100, Math.max(distance + pose.z / 100, CLOSEST)];
}

// The projection times the view, a column after a column as WebGL takes it, for an eye at
// `eye` looking through a picture `halfWidth` by `halfHeight` metres from its middle: the near
// plane's edges are the picture's edges as seen from the eye, pulled in to `near`.
export function windowMatrix(eye, halfWidth, halfHeight, near, far) {
  const [ex, ey, ez] = eye, k = near / ez;
  const l = (-halfWidth - ex) * k, r = (halfWidth - ex) * k, b = (-halfHeight - ey) * k, t = (halfHeight - ey) * k;
  const out = new Float32Array(16);
  out[0] = (2 * near) / (r - l);
  out[5] = (2 * near) / (t - b);
  out[8] = (r + l) / (r - l);
  out[9] = (t + b) / (t - b);
  out[10] = (far + near) / (near - far);
  out[11] = -1;
  out[14] = (2 * far * near) / (near - far);
  // (The view moves the world by -eye; folded into the last column.)
  for (let row = 0; row < 4; row++) out[12 + row] -= out[row] * ex + out[4 + row] * ey + out[8 + row] * ez;
  return out;
}

// Where `point` lands in the picture, -1 to 1 across and up, with its depth, -1 near to 1 far.
export function project(matrix, point) {
  const [x, y, z] = point, clip = [0, 0, 0, 0];
  for (let row = 0; row < 4; row++) clip[row] = matrix[row] * x + matrix[4 + row] * y + matrix[8 + row] * z + matrix[12 + row];
  return [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
}

// Whether the line from `from` to `to` passes through the box from `min` to `max`, short of
// `to`'s end (a slab test).
export function blocks(from, to, min, max) {
  let enter = 0, leave = 1;
  for (let k = 0; k < 3; k++) {
    const d = to[k] - from[k];
    if (Math.abs(d) < 1e-12) {
      if (from[k] < min[k] || from[k] > max[k]) return false;
      continue;
    }
    let a = (min[k] - from[k]) / d, b = (max[k] - from[k]) / d;
    if (a > b) [a, b] = [b, a];
    enter = Math.max(enter, a);
    leave = Math.min(leave, b);
    if (enter > leave) return false;
  }
  return leave > 0 && enter < 1;
}

// Whether an eye at `eye` sees `point` through a picture `halfWidth` by `halfHeight` metres
// with none of `boxes` ({ min, max }) in the way. A point in front of the glass is seen where
// the line from the eye through it would cross the glass inside the picture.
export function sees(eye, point, halfWidth, halfHeight, boxes) {
  if (point[2] >= eye[2]) return false;
  // Where the line from the eye through the point crosses the glass.
  const s = eye[2] / (eye[2] - point[2]);
  const x = eye[0] + (point[0] - eye[0]) * s, y = eye[1] + (point[1] - eye[1]) * s;
  if (Math.abs(x) > halfWidth || Math.abs(y) > halfHeight) return false;
  return !boxes.some((b) => blocks(eye, point, b.min, b.max));
}
