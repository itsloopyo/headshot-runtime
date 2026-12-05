// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// Draws the yard with WebGL 2 and no library: the sky, the boxes with a metre grid on them,
// the targets, the bullet marks and tracers, and the gun.

import { BOXES, TARGET_HEIGHT, TARGET_RADIUS } from './world.js';

const SKY_VERTEX = `#version 300 es
const vec2 CORNERS[3] = vec2[](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
out vec2 vNdc;
void main() {
  vNdc = CORNERS[gl_VertexID];
  gl_Position = vec4(vNdc, 1.0, 1.0);
}`;

// A sun on the northern horizon, whole above and cut into slats below, and stars.
const SKY_FRAGMENT = `#version 300 es
precision highp float;
in vec2 vNdc;
uniform mat3 uEye;
uniform vec2 uTan;
uniform vec3 uHorizon;
out vec4 oColour;
const vec3 ZENITH = vec3(0.027, 0.012, 0.071);
const vec3 SUN = vec3(0.0, 0.2588, -0.9659);
const float SUN_SIZE = 0.176;
float hash(vec3 p) {
  p = fract(p * 0.1031);
  p += dot(p, p.zyx + 31.32);
  return fract((p.x + p.y) * p.z);
}
void main() {
  vec3 d = normalize(uEye * vec3(vNdc * uTan, -1.0));
  float up = max(d.y, 0.0);
  vec3 colour = mix(uHorizon, ZENITH, 1.0 - exp(-up * 5.0));
  colour += vec3(0.55, 0.12, 0.42) * exp(-up * 9.0) * pow(max(dot(d.xz, normalize(SUN.xz)) / max(length(d.xz), 1e-4), 0.0), 6.0) * 0.5;
  vec3 cell = d * 300.0;
  float star = step(0.9985, hash(floor(cell))) * (1.0 - smoothstep(0.1, 0.4, length(fract(cell) - 0.5)));
  colour += vec3(0.75, 0.72, 0.95) * star * smoothstep(0.02, 0.25, d.y);
  float toward = dot(d, SUN);
  if (toward > 0.0) {
    vec3 across = normalize(cross(vec3(0.0, 1.0, 0.0), SUN));
    vec3 off = d / toward - SUN;
    vec2 p = vec2(dot(off, across), dot(off, cross(SUN, across))) / SUN_SIZE;
    float edge = fwidth(p.y) * 1.5;
    float disc = 1.0 - smoothstep(1.0 - edge, 1.0, length(p));
    float below = (0.14 - p.y) / 1.14;
    float slat = fract(below * 5.0);
    float gap = mix(0.3, 0.72, clamp(below, 0.0, 1.0));
    float shown = below < 0.0 ? 1.0 : smoothstep(gap - edge * 2.0, gap + edge * 2.0, slat) * (1.0 - smoothstep(1.0 - edge * 4.0, 1.0, slat));
    colour = mix(colour, mix(vec3(1.0, 0.22, 0.59), vec3(1.0, 0.89, 0.38), clamp(p.y * 0.5 + 0.5, 0.0, 1.0)), disc * shown);
  }
  oColour = vec4(colour, 1.0);
}`;

const VERTEX = `#version 300 es
layout(location = 0) in vec3 aPoint;
layout(location = 1) in vec3 aNormal;
layout(location = 2) in vec3 aColour;
uniform mat4 uView;
uniform mat4 uModel;
out vec3 vPoint;
out vec3 vNormal;
out vec3 vColour;
void main() {
  vec4 point = uModel * vec4(aPoint, 1.0);
  vPoint = point.xyz;
  vNormal = mat3(uModel) * aNormal;
  vColour = aColour;
  gl_Position = uView * point;
}`;

// uGrid 1 is a dark face with a lit line on each whole metre. uGlow 1 is the colour as it
// is, with no shading. uSpot is for a square of light, which carries where each corner is in
// place of a colour: 1 is a round glow that fades to its edge, 2 a strip that fades to its
// two sides.
const FRAGMENT = `#version 300 es
precision highp float;
in vec3 vPoint;
in vec3 vNormal;
in vec3 vColour;
uniform vec3 uEye;
uniform vec3 uTint;
uniform vec3 uHorizon;
uniform float uGrid;
uniform float uGlow;
uniform float uSpot;
out vec4 oColour;
void main() {
  if (uSpot > 0.0) {
    vec2 from = vColour.xy - 0.5;
    oColour = vec4(uTint * (uSpot > 1.5 ? 1.0 - abs(from.y) * 2.0 : pow(max(1.0 - length(from) * 2.0, 0.0), 1.5)), 1.0);
    return;
  }
  vec3 n = normalize(vNormal);
  float light = 0.62 + 0.3 * n.y + 0.14 * n.x - 0.08 * n.z;
  vec3 colour = vColour * uTint;
  vec3 lit = colour * light;
  if (uGrid > 0.0) {
    vec3 facing = abs(n);
    vec2 at = facing.y > 0.5 ? vPoint.xz : facing.x > 0.5 ? vPoint.zy : vPoint.xy;
    vec2 pixel = max(fwidth(at), 1e-6);
    vec2 line = (1.0 - clamp(abs(fract(at - 0.5) - 0.5) / (pixel * 1.4), 0.0, 1.0)) * (1.0 - smoothstep(0.2, 0.7, pixel));
    lit = (vec3(0.062, 0.03, 0.14) + colour * 0.07) * light + colour * max(line.x, line.y);
  }
  lit = mix(lit, colour, uGlow);
  oColour = vec4(mix(lit, uHorizon, 1.0 - exp(-distance(vPoint, uEye) * 0.006)), 1.0);
}`;

const HORIZON = [0.15, 0.06, 0.27];

// Faces as two triangles each, wound anticlockwise from outside: 9 numbers a corner (point,
// normal, colour).
function boxMesh(out, min, max, colour) {
  const c = colour.map((v) => v / 255);
  for (let axis = 0; axis < 3; axis++) {
    for (const side of [-1, 1]) {
      // The two axes across the face, in the order that winds it anticlockwise.
      const u = (axis + (side > 0 ? 1 : 2)) % 3, v = (axis + (side > 0 ? 2 : 1)) % 3;
      const corner = (s, t) => {
        const p = [0, 0, 0], n = [0, 0, 0];
        p[axis] = side > 0 ? max[axis] : min[axis];
        p[u] = s ? max[u] : min[u];
        p[v] = t ? max[v] : min[v];
        n[axis] = side;
        out.push(...p, ...n, ...c);
      };
      corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 0), corner(1, 1), corner(0, 1);
    }
  }
}

// A target's face: a ringed disc of radius 1, one thick, facing down the z axis.
function discMesh() {
  const out = [], SEGMENTS = 40;
  const rings = [[255, 70, 214], [240, 232, 255], [42, 26, 74], [240, 232, 255], [42, 26, 74]];
  const put = (r, a, z, n, colour) => out.push(Math.cos(a) * r, Math.sin(a) * r, z, ...n, ...colour.map((v) => v / 255));
  for (let i = 0; i < SEGMENTS; i++) {
    const a = (i / SEGMENTS) * 2 * Math.PI, b = ((i + 1) / SEGMENTS) * 2 * Math.PI;
    rings.forEach((colour, k) => {
      const inner = k / rings.length, outer = (k + 1) / rings.length;
      for (const z of [0.5, -0.5]) {
        const n = [0, 0, z * 2];
        // (The back is the front seen from behind, so its corners go round the other way.)
        const [from, to] = z > 0 ? [a, b] : [b, a];
        put(inner, from, z, n, colour), put(outer, from, z, n, colour), put(outer, to, z, n, colour);
        put(inner, from, z, n, colour), put(outer, to, z, n, colour), put(inner, to, z, n, colour);
      }
    });
    const rim = rings[rings.length - 1], na = [Math.cos(a), Math.sin(a), 0], nb = [Math.cos(b), Math.sin(b), 0];
    put(1, a, 0.5, na, rim), put(1, a, -0.5, na, rim), put(1, b, -0.5, nb, rim);
    put(1, a, 0.5, na, rim), put(1, b, -0.5, nb, rim), put(1, b, 0.5, nb, rim);
  }
  return out;
}

// 4x4 matrices as WebGL takes them, a column after a column.

// A move to (x, y, z) of a turn by `yaw` about y and then `pitch` about the turned x.
function turnAt(out, yaw, pitch, x, y, z) {
  const cy = Math.cos(yaw), sy = Math.sin(yaw), cp = Math.cos(pitch), sp = Math.sin(pitch);
  out.set([cy, 0, -sy, 0, sy * sp, cp, cy * sp, 0, sy * cp, -sp, cy * cp, 0, x, y, z, 1]);
  return out;
}

function multiply(out, a, b) {
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) out[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
  }
  return out;
}

// `parent`, then a box of the given size centred at (x, y, z) in it.
function place(out, parent, x, y, z, sx, sy, sz) {
  for (let r = 0; r < 4; r++) {
    out[r] = parent[r] * sx;
    out[4 + r] = parent[4 + r] * sy;
    out[8 + r] = parent[8 + r] * sz;
    out[12 + r] = parent[r] * x + parent[4 + r] * y + parent[8 + r] * z + parent[12 + r];
  }
  return out;
}

// The gun, in the frame of the aim with the origin where it is held, which is GUN_SIDE right
// of the eye and GUN_DROP below at the hip, and SIGHTS_DROP below with the sights up: where
// each box's centre is, its size, its colour and whether it glows. The rear sight is a notch
// and the front sight a post, and the tops of the three are level.
const STEEL = [0.2, 0.17, 0.32], DARK = [0.11, 0.09, 0.19], LIT = [0.22, 0.89, 1];
export const GUN_SIDE = 0.19, GUN_DROP = -0.17, SIGHTS_DROP = -0.051, MUZZLE = -0.93;
const GUN = [
  [0, -0.01, -0.49, 0.052, 0.085, 0.34, STEEL, 0],
  [0, -0.005, -0.74, 0.046, 0.058, 0.18, DARK, 0],
  [0, 0, -0.87, 0.024, 0.024, 0.12, STEEL, 0],
  [0, -0.02, -0.26, 0.04, 0.07, 0.14, DARK, 0],
  [0, -0.105, -0.38, 0.036, 0.11, 0.05, DARK, 0],
  [0, -0.115, -0.51, 0.03, 0.14, 0.06, STEEL, 0],
  [0.008, 0.04, -0.37, 0.006, 0.022, 0.016, DARK, 0],
  [-0.008, 0.04, -0.37, 0.006, 0.022, 0.016, DARK, 0],
  [0, 0.04, -0.81, 0.006, 0.022, 0.01, DARK, 0],
  [0.0275, 0.005, -0.57, 0.004, 0.007, 0.3, LIT, 1],
  [-0.0275, 0.005, -0.57, 0.004, 0.007, 0.3, LIT, 1],
];
// The point the gun turns about as it kicks and as it is lowered to reload.
const GRIP = [0, -0.1, -0.37];
const NEAR = 0.04, FAR = 1500;
// How far the eye may lean in towards the gun with the sights up: short of the gun's back end
// by the near plane, the most a round slides and tips the gun back, and half a centimetre.
export const EYE_RELIEF = -Math.max(...GUN.map((b) => b[2] + b[5] / 2)) - NEAR - 0.03 - 0.01;

export function createRenderer(canvas) {
  const gl = canvas.getContext('webgl2', { antialias: true, alpha: false });
  if (!gl) throw new Error('This demo draws with WebGL 2, and the browser gave it none');

  function program(vertex, fragment) {
    const made = gl.createProgram();
    for (const [type, source] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(`The demo's shader did not compile: ${gl.getShaderInfoLog(shader)}`);
      gl.attachShader(made, shader);
    }
    gl.linkProgram(made);
    if (!gl.getProgramParameter(made, gl.LINK_STATUS)) throw new Error(`The demo's shaders did not link: ${gl.getProgramInfoLog(made)}`);
    const uniforms = {};
    for (let i = 0; i < gl.getProgramParameter(made, gl.ACTIVE_UNIFORMS); i++) {
      const { name } = gl.getActiveUniform(made, i);
      uniforms[name] = gl.getUniformLocation(made, name);
    }
    return { made, uniforms };
  }

  function mesh(numbers) {
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(numbers), gl.STATIC_DRAW);
    for (let i = 0; i < 3; i++) {
      gl.enableVertexAttribArray(i);
      gl.vertexAttribPointer(i, 3, gl.FLOAT, false, 36, i * 12);
    }
    return { vao, count: numbers.length / 9 };
  }

  const sky = program(SKY_VERTEX, SKY_FRAGMENT), solid = program(VERTEX, FRAGMENT);
  const skyMesh = gl.createVertexArray();
  const yard = [], cubeNumbers = [], quadNumbers = [];
  for (const b of BOXES) boxMesh(yard, b.min, b.max, b.colour);
  boxMesh(cubeNumbers, [-0.5, -0.5, -0.5], [0.5, 0.5, 0.5], [255, 255, 255]);
  for (const [x, y] of [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]) quadNumbers.push(x, y, 0, 0, 0, 1, x + 0.5, y + 0.5, 0);
  const yardMesh = mesh(yard), cube = mesh(cubeNumbers), disc = mesh(discMesh()), quad = mesh(quadNumbers);

  const view = new Float32Array(16), model = new Float32Array(16), frame = new Float32Array(16), local = new Float32Array(16), turned = new Float32Array(16);
  const IDENTITY = new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
  let width = 0, height = 0;

  function draw(shape, matrix, tint, glow) {
    gl.uniformMatrix4fv(solid.uniforms.uModel, false, matrix);
    gl.uniform3fv(solid.uniforms.uTint, tint);
    gl.uniform1f(solid.uniforms.uGlow, glow);
    gl.bindVertexArray(shape.vao);
    gl.drawArrays(gl.TRIANGLES, 0, shape.count);
  }

  // A flat square of light, round (`spot` 1) or a strip (2): its centre, and the two edges it spans.
  function light(spot, cx, cy, cz, ax, ay, az, bx, by, bz, colour, strength) {
    model.set([ax, ay, az, 0, bx, by, bz, 0, 0, 0, 1, 0, cx, cy, cz, 1]);
    gl.uniform1f(solid.uniforms.uSpot, spot);
    draw(quad, model, [colour[0] * strength, colour[1] * strength, colour[2] * strength], 1);
  }

  return {
    // Fits the picture to the canvas on the page, and gives its size in pixels.
    resize() {
      const ratio = Math.min(devicePixelRatio, 2);
      const w = Math.round(canvas.clientWidth * ratio), h = Math.round(canvas.clientHeight * ratio);
      if (w !== width || h !== height) {
        width = canvas.width = w;
        height = canvas.height = h;
      }
      return { width, height };
    },

    // `camera` is the eye the picture is drawn from: its place `eye`, its unit axes `right`,
    // `up` and `back`, and the tangents `tanX` and `tanY` of half its field of view.
    // `gun` is { eye, yaw, pitch } of the aim, with where it is held from the eye, `side` and
    // `drop`, `tilt` up about the grip, `slide` back and `sway` [x, y]. `flash` is how bright
    // the muzzle is, 0 to 1. `lights` are points to draw a pulsing lamp at, and `laser`, if
    // given, is a faint beam { from, to }.
    draw({ camera, targets, marks, tracers, gun, flash, time, lights = [], laser = null }) {
      const { eye, right, up, back, tanX, tanY } = camera;
      gl.viewport(0, 0, width, height);
      gl.disable(gl.BLEND);
      gl.disable(gl.DEPTH_TEST);
      gl.depthMask(false);
      gl.useProgram(sky.made);
      gl.uniformMatrix3fv(sky.uniforms.uEye, false, [...right, ...up, ...back]);
      gl.uniform2f(sky.uniforms.uTan, tanX, tanY);
      gl.uniform3fv(sky.uniforms.uHorizon, HORIZON);
      gl.bindVertexArray(skyMesh);
      gl.drawArrays(gl.TRIANGLES, 0, 3);

      // The projection times the view, a row at a time.
      const dot = (a) => a[0] * eye[0] + a[1] * eye[1] + a[2] * eye[2];
      const depth = (FAR + NEAR) / (NEAR - FAR), shift = (2 * FAR * NEAR) / (NEAR - FAR);
      const rows = [
        [right[0] / tanX, right[1] / tanX, right[2] / tanX, -dot(right) / tanX],
        [up[0] / tanY, up[1] / tanY, up[2] / tanY, -dot(up) / tanY],
        [back[0] * depth, back[1] * depth, back[2] * depth, -dot(back) * depth + shift],
        [-back[0], -back[1], -back[2], dot(back)],
      ];
      for (let r = 0; r < 4; r++) for (let c = 0; c < 4; c++) view[c * 4 + r] = rows[r][c];

      gl.useProgram(solid.made);
      gl.uniformMatrix4fv(solid.uniforms.uView, false, view);
      gl.uniform3fv(solid.uniforms.uEye, eye);
      gl.uniform3fv(solid.uniforms.uHorizon, HORIZON);
      gl.uniform1f(solid.uniforms.uSpot, 0);
      gl.enable(gl.DEPTH_TEST);
      gl.enable(gl.CULL_FACE);
      gl.depthMask(true);
      gl.clear(gl.DEPTH_BUFFER_BIT);
      gl.uniform1f(solid.uniforms.uGrid, 1);
      draw(yardMesh, IDENTITY, [1, 1, 1], 0);
      gl.uniform1f(solid.uniforms.uGrid, 0);

      for (const t of targets) {
        turnAt(frame, t.yaw, (-t.fallen * Math.PI) / 2, t.x, t.y, t.z);
        const struck = Math.max(0, 1 - (time - t.hitAt) / 0.15);
        draw(cube, place(model, frame, 0, (TARGET_HEIGHT - TARGET_RADIUS) / 2, 0, 0.05, TARGET_HEIGHT - TARGET_RADIUS, 0.05), [0.35, 0.3, 0.55], 0);
        const shade = 1 - 0.55 * t.fallen + struck;
        draw(disc, place(model, frame, 0, TARGET_HEIGHT, 0, TARGET_RADIUS, TARGET_RADIUS, 0.04), [shade, shade, shade], 0.75);
      }
      const pulse = 0.75 + 0.25 * Math.sin(time * 6);
      for (const [x, y, z] of lights) draw(cube, place(model, IDENTITY, x, y, z, 0.45, 0.45, 0.45), [pulse, pulse * 0.69, pulse * 0.24], 1);

      // Light is added to the picture and hides nothing, so it leaves the depths alone.
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE);
      gl.depthMask(false);
      gl.disable(gl.CULL_FACE);
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(-2, -2);
      for (const m of marks) {
        // The two axes across the face the mark is on.
        const along = m.normal.findIndex((v) => v !== 0), a = [0, 0, 0], b = [0, 0, 0];
        a[(along + 1) % 3] = 0.22;
        b[(along + 2) % 3] = 0.22;
        const strength = 1 - m.age / m.lasts;
        light(1, m.at[0], m.at[1], m.at[2], a[0], a[1], a[2], b[0], b[1], b[2], [1, 0.55, 0.2], strength);
        light(1, m.at[0], m.at[1], m.at[2], a[0] * 0.35, a[1] * 0.35, a[2] * 0.35, b[0] * 0.35, b[1] * 0.35, b[2] * 0.35, [1, 0.95, 0.8], strength);
      }
      gl.disable(gl.POLYGON_OFFSET_FILL);
      // A strip from end to end, turned to face the eye.
      const beam = (from, to, width, colour, strength) => {
        const ax = to[0] - from[0], ay = to[1] - from[1], az = to[2] - from[2];
        const cx = (from[0] + to[0]) / 2, cy = (from[1] + to[1]) / 2, cz = (from[2] + to[2]) / 2;
        const ex = eye[0] - cx, ey = eye[1] - cy, ez = eye[2] - cz;
        const bx = ay * ez - az * ey, by = az * ex - ax * ez, bz = ax * ey - ay * ex;
        const wide = width / Math.hypot(bx, by, bz);
        light(2, cx, cy, cz, ax, ay, az, bx * wide, by * wide, bz * wide, colour, strength);
      };
      for (const t of tracers) beam(t.from, t.to, 0.035, [1, 0.8, 0.45], 1 - t.age / t.lasts);
      if (laser) beam(laser.from, laser.to, 0.018, [1, 0.27, 0.84], 0.8);
      for (const [x, y, z] of lights) {
        const size = 1.8 * pulse;
        light(1, x, y, z, right[0] * size, right[1] * size, right[2] * size, up[0] * size, up[1] * size, up[2] * size, [1, 0.69, 0.24], 0.6 * pulse);
      }

      // The gun is drawn over the yard whatever stands near, as a gun held against a wall
      // would otherwise poke through it.
      gl.disable(gl.BLEND);
      gl.enable(gl.CULL_FACE);
      gl.depthMask(true);
      gl.clear(gl.DEPTH_BUFFER_BIT);
      gl.uniform1f(solid.uniforms.uSpot, 0);
      turnAt(frame, gun.yaw, gun.pitch, gun.eye[0], gun.eye[1], gun.eye[2]);
      turnAt(local, 0, gun.tilt, gun.side + GRIP[0] + gun.sway[0], gun.drop + GRIP[1] + gun.sway[1], GRIP[2] + gun.slide);
      multiply(turned, frame, local);
      for (const [x, y, z, sx, sy, sz, colour, glow] of GUN) {
        draw(cube, place(model, turned, x - GRIP[0], y - GRIP[1], z - GRIP[2], sx, sy, sz), glow ? colour : [colour[0] + flash * 0.5, colour[1] + flash * 0.35, colour[2] + flash * 0.2], glow);
      }
      if (flash > 0) {
        gl.enable(gl.BLEND);
        gl.depthMask(false);
        gl.disable(gl.CULL_FACE);
        place(model, turned, -GRIP[0], -GRIP[1], MUZZLE - 0.03 - GRIP[2], 1, 1, 1);
        const x = model[12], y = model[13], z = model[14];
        for (const [size, colour] of [[0.34 * flash, [1, 0.5, 0.2]], [0.15 * flash, [1, 0.95, 0.75]]]) {
          light(1, x, y, z, right[0] * size, right[1] * size, right[2] * size, up[0] * size, up[1] * size, up[2] * size, colour, 1);
        }
      }
    },
  };
}
