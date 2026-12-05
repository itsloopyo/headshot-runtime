// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The drawing for the window demos (window.js, racing.js), with WebGL 2 and no library: shapes
// made of boxes and cylinders, lit from one side, with a glowing grid where asked for, and the
// matrices that place them.

// A shape is a list of corners, 9 numbers each: point, normal, colour (0 to 1).

// A box's faces as two triangles each, wound anticlockwise from outside.
export function box(out, min, max, colour) {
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
        out.push(...p, ...n, ...colour);
      };
      corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 0), corner(1, 1), corner(0, 1);
    }
  }
  return out;
}

// An upright cylinder standing on `base`, `radius` round at the bottom and `top` round at the
// top (0 makes a cone), with its top closed, and its bottom too if `bottom`.
export function cylinder(out, base, radius, height, colour, { top = radius, segments = 28, bottom = false } = {}) {
  const [x, y, z] = base, slope = (radius - top) / height;
  for (let i = 0; i < segments; i++) {
    const a = (i / segments) * 2 * Math.PI, b = ((i + 1) / segments) * 2 * Math.PI;
    const ca = Math.cos(a), sa = Math.sin(a), cb = Math.cos(b), sb = Math.sin(b);
    const na = [ca, slope, sa], nb = [cb, slope, sb];
    const norm = (n) => {
      const l = Math.hypot(...n);
      return n.map((v) => v / l);
    };
    const put = (c, s, r, h, n) => out.push(x + c * r, y + h, z + s * r, ...norm(n), ...colour);
    put(ca, sa, radius, 0, na), put(cb, sb, top, height, nb), put(cb, sb, radius, 0, nb);
    put(ca, sa, radius, 0, na), put(ca, sa, top, height, na), put(cb, sb, top, height, nb);
    if (top > 0) out.push(x, y + height, z, 0, 1, 0, ...colour), put(cb, sb, top, height, [0, 1, 0]), put(ca, sa, top, height, [0, 1, 0]);
    if (bottom) out.push(x, y, z, 0, -1, 0, ...colour), put(ca, sa, radius, 0, [0, -1, 0]), put(cb, sb, radius, 0, [0, -1, 0]);
  }
  return out;
}

// A flat four-cornered piece facing `normal`, its corners given anticlockwise as seen from that side.
export function quad(out, a, b, c, d, normal, colour) {
  for (const p of [a, b, c, a, c, d]) out.push(...p, ...normal, ...colour);
  return out;
}

// `shape` moved by `matrix` (a turn, a move and one scale for all three axes) onto the end of `out`.
export function placed(out, shape, matrix) {
  const m = matrix, scale = Math.hypot(m[0], m[1], m[2]);
  for (let i = 0; i < shape.length; i += 9) {
    const [x, y, z, nx, ny, nz] = shape.slice(i, i + 6);
    out.push(m[0] * x + m[4] * y + m[8] * z + m[12], m[1] * x + m[5] * y + m[9] * z + m[13], m[2] * x + m[6] * y + m[10] * z + m[14]);
    out.push((m[0] * nx + m[4] * ny + m[8] * nz) / scale, (m[1] * nx + m[5] * ny + m[9] * nz) / scale, (m[2] * nx + m[6] * ny + m[10] * nz) / scale);
    out.push(shape[i + 6], shape[i + 7], shape[i + 8]);
  }
  return out;
}

// 4x4 matrices as WebGL takes them, a column after a column.

// A turn by `yaw` about y, then `pitch` about the turned x, then `roll` about the turned z, at
// (x, y, z), scaled by `scale`.
export function at(x, y, z, yaw = 0, pitch = 0, roll = 0, scale = 1) {
  const cy = Math.cos(yaw), sy = Math.sin(yaw), cp = Math.cos(pitch), sp = Math.sin(pitch), cr = Math.cos(roll), sr = Math.sin(roll);
  const right = [cy * cr + sy * sp * sr, cp * sr, -sy * cr + cy * sp * sr];
  const up = [-cy * sr + sy * sp * cr, cp * cr, sy * sr + cy * sp * cr];
  const back = [sy * cp, -sp, cy * cp];
  return new Float32Array([...right.map((v) => v * scale), 0, ...up.map((v) => v * scale), 0, ...back.map((v) => v * scale), 0, x, y, z, 1]);
}

export function multiply(a, b) {
  const out = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) out[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
  }
  return out;
}

// Where `matrix` puts `point`.
export function apply(matrix, point) {
  const m = matrix, [x, y, z] = point;
  return [m[0] * x + m[4] * y + m[8] * z + m[12], m[1] * x + m[5] * y + m[9] * z + m[13], m[2] * x + m[6] * y + m[10] * z + m[14]];
}

export const IDENTITY = at(0, 0, 0);

const VERTEX = `#version 300 es
layout(location = 0) in vec3 aPoint;
layout(location = 1) in vec3 aNormal;
layout(location = 2) in vec3 aColour;
uniform mat4 uMatrix;
uniform mat4 uModel;
out vec3 vPoint;
out vec3 vLocal;
out vec3 vLocalNormal;
out vec3 vNormal;
out vec3 vColour;
void main() {
  vec4 point = uModel * vec4(aPoint, 1.0);
  vPoint = point.xyz;
  vLocal = aPoint;
  vLocalNormal = aNormal;
  vNormal = mat3(uModel) * aNormal;
  vColour = aColour;
  gl_Position = uMatrix * point;
}`;

// uGrid, when above 0, is the spacing of lit lines across the shape, laid on its own axes
// (before uModel), in uGridColour plus uGridSelf times the shape's own colour. uGlow 1 is the colour as it is, with no shading. The fog
// thickens with the distance from the eye.
const FRAGMENT = `#version 300 es
precision highp float;
in vec3 vPoint;
in vec3 vLocal;
in vec3 vLocalNormal;
in vec3 vNormal;
in vec3 vColour;
uniform vec3 uEye;
uniform vec3 uLight;
uniform vec3 uTint;
uniform vec3 uFog;
uniform float uFogDensity;
uniform float uGrid;
uniform vec3 uGridColour;
uniform float uGridSelf;
uniform float uGlow;
uniform float uAlpha;
out vec4 oColour;
void main() {
  vec3 n = normalize(vNormal);
  vec3 colour = vColour * uTint;
  vec3 toEye = normalize(uEye - vPoint);
  float light = 0.38 + 0.62 * max(dot(n, uLight), 0.0) + 0.12 * n.y;
  float shine = pow(max(dot(reflect(-uLight, n), toEye), 0.0), 24.0) * 0.25;
  vec3 lit = colour * light + shine;
  if (uGrid > 0.0) {
    vec3 facing = abs(vLocalNormal);
    vec2 at = facing.y > 0.5 ? vLocal.xz : facing.x > 0.5 ? vLocal.zy : vLocal.xy;
    at /= uGrid;
    vec2 pixel = max(fwidth(at), 1e-6);
    vec2 line = (1.0 - clamp(abs(fract(at - 0.5) - 0.5) / (pixel * 1.4), 0.0, 1.0)) * (1.0 - smoothstep(0.2, 0.7, pixel));
    lit += (uGridColour + colour * uGridSelf) * max(line.x, line.y);
  }
  lit = mix(lit, colour, uGlow);
  oColour = vec4(mix(lit, uFog, 1.0 - exp(-distance(vPoint, uEye) * uFogDensity)), uAlpha);
}`;

export function createScene(canvas) {
  const gl = canvas.getContext('webgl2', { antialias: true, alpha: false });
  if (!gl) throw new Error('This demo draws with WebGL 2, and the browser gave it none');

  const made = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(`The demo's shader did not compile: ${gl.getShaderInfoLog(shader)}`);
    gl.attachShader(made, shader);
  }
  gl.linkProgram(made);
  if (!gl.getProgramParameter(made, gl.LINK_STATUS)) throw new Error(`The demo's shaders did not link: ${gl.getProgramInfoLog(made)}`);
  const u = {};
  for (let i = 0; i < gl.getProgramParameter(made, gl.ACTIVE_UNIFORMS); i++) {
    const { name } = gl.getActiveUniform(made, i);
    u[name] = gl.getUniformLocation(made, name);
  }

  let width = 0, height = 0;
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

    // A shape on the graphics card. `old`, if given, is one it replaces, which is let go.
    mesh(numbers, old) {
      if (old) {
        gl.deleteBuffer(old.buffer);
        gl.deleteVertexArray(old.vao);
      }
      const vao = gl.createVertexArray(), buffer = gl.createBuffer();
      gl.bindVertexArray(vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(numbers), gl.STATIC_DRAW);
      for (let i = 0; i < 3; i++) {
        gl.enableVertexAttribArray(i);
        gl.vertexAttribPointer(i, 3, gl.FLOAT, false, 36, i * 12);
      }
      return { vao, buffer, count: numbers.length / 9 };
    },

    // Starts a picture seen through `matrix` (windowMatrix's) from `eye`, cleared to the fog's
    // colour, lit from the direction `light` points towards.
    begin(matrix, eye, { fog, fogDensity, light }) {
      gl.viewport(0, 0, width, height);
      gl.clearColor(fog[0], fog[1], fog[2], 1);
      gl.depthMask(true);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.enable(gl.DEPTH_TEST);
      gl.enable(gl.CULL_FACE);
      gl.disable(gl.BLEND);
      gl.useProgram(made);
      gl.uniformMatrix4fv(u.uMatrix, false, matrix);
      gl.uniform3fv(u.uEye, eye);
      const l = Math.hypot(...light);
      gl.uniform3f(u.uLight, light[0] / l, light[1] / l, light[2] / l);
      gl.uniform3fv(u.uFog, fog);
      gl.uniform1f(u.uFogDensity, fogDensity);
    },

    // `alpha` under 1 lays the shape over what is drawn, and `add` adds its light to it; neither
    // hides what is drawn after.
    draw(shape, model, { tint = [1, 1, 1], glow = 0, grid = 0, gridColour = [0, 0, 0], gridSelf = 0, alpha = 1, add = false } = {}) {
      const blend = add || alpha < 1;
      if (blend) {
        gl.enable(gl.BLEND);
        if (add) gl.blendFunc(gl.ONE, gl.ONE);
        else gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
        gl.depthMask(false);
      }
      gl.uniformMatrix4fv(u.uModel, false, model);
      gl.uniform3fv(u.uTint, tint);
      gl.uniform1f(u.uGlow, glow);
      gl.uniform1f(u.uGrid, grid);
      gl.uniform3fv(u.uGridColour, gridColour);
      gl.uniform1f(u.uGridSelf, gridSelf);
      gl.uniform1f(u.uAlpha, alpha);
      gl.bindVertexArray(shape.vao);
      gl.drawArrays(gl.TRIANGLES, 0, shape.count);
      if (blend) {
        gl.disable(gl.BLEND);
        gl.depthMask(true);
      }
    },
  };
}
