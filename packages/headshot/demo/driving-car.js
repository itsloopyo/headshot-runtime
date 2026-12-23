// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The inside of the driving demo's car, and as much of the outside as shows from the driver's
// seat. Metres on the car's axes: x right, y up from the road, forward -z.

import * as THREE from 'three';
import { RoundedBoxGeometry } from 'three/addons/geometries/RoundedBoxGeometry.js';
import { HANDHELD, drawn, loader, mergeStill, mesh } from './gfx.js';
import { ROAD } from './driving-world.js';

// The driver's eye with the head at its centre.
export const SEAT = new THREE.Vector3(-0.36, 1.18, 0.12);
const WHEEL = [-0.36, 0.875, -0.34];
// The layer of the windscreen, which is drawn after the world it is in front of.
export const GLASS = 1;
const TOP_SPEED = 200, TOP_REVS = 8;
// Where a dial's needle points at nothing and at full, from straight up and + anticlockwise.
const DIAL = [2.2, -2.2];

export async function createCar(renderer) {
  const car = new THREE.Group(), load = loader(renderer, 'driving');
  const leather = await load.surface('fabric_leather_01', 0.35);
  leather.color.set(0xe0a06c);
  leather.metalness = 0;
  const black = leather.clone();
  black.color.set(0x8e8a88);
  const plastic = new THREE.MeshStandardMaterial({ color: 0x17181a, roughness: 0.75 }), chrome = new THREE.MeshStandardMaterial({ color: 0xc9c7c2, metalness: 1, roughness: 0.22 });
  const cloth = new THREE.MeshStandardMaterial({ color: 0x8d877c, roughness: 1 }), wood = new THREE.MeshPhysicalMaterial({
    roughness: 0.4,
    clearcoat: 0.8,
    clearcoatRoughness: 0.1,
    map: drawn(512, 128, (c, w, h) => {
      c.fillStyle = '#54301a';
      c.fillRect(0, 0, w, h);
      for (let i = 0; i < 90; i++) {
        c.strokeStyle = i % 3 ? 'rgba(30,14,6,0.28)' : 'rgba(150,92,48,0.22)';
        c.lineWidth = 1 + (i % 4);
        c.beginPath();
        for (let x = 0; x <= w; x += 16) c.lineTo(x, (i / 90) * h * 1.1 + Math.sin(x / 70 + i * 0.07) * 7);
        c.stroke();
      }
    }),
  });
  const paint = new THREE.MeshPhysicalMaterial({ color: 0x7c1014, metalness: 0, roughness: 0.5, specularIntensity: 0.3, clearcoat: 0.22, clearcoatRoughness: 0.05 });

  const block = (x, y, z, w, h, d, material, r = 0.02, parent = car) => {
    const m = mesh(new RoundedBoxGeometry(w, h, d, 4, Math.min(r, w / 2.01, h / 2.01, d / 2.01)), material, parent);
    m.position.set(x, y, z);
    return m;
  };
  // A bar from `a` to `b`, `w` by `h` thick.
  const bar = (a, b, w, h, material, r = 0.015) => {
    const from = new THREE.Vector3(...a), to = new THREE.Vector3(...b), m = block(0, 0, 0, w, h, from.distanceTo(to), material, r);
    m.position.copy(from).lerp(to, 0.5);
    m.lookAt(to);
    return m;
  };
  // A side profile, [back, up] each, drawn out from x0 to x1.
  const slab = (points, x0, x1, material, bevel = 0.012) => {
    const shape = new THREE.Shape();
    shape.moveTo(...points[0]);
    shape.splineThru(points.slice(1).map((p) => new THREE.Vector2(...p)));
    const g = new THREE.ExtrudeGeometry(shape, { depth: x1 - x0 - bevel * 2, bevelSize: bevel, bevelThickness: bevel, bevelSegments: 3, curveSegments: 40, bevelOffset: -bevel });
    // (Drawn with back as x and the depth along z: turned so that back is z and the depth x.)
    g.applyMatrix4(new THREE.Matrix4().set(0, 0, 1, x0 + bevel, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1));
    // (That swaps the winding.)
    const p = g.attributes.position.array;
    for (let i = 0; i < p.length; i += 9) for (let k = 0; k < 3; k++) [p[i + k], p[i + 3 + k]] = [p[i + 3 + k], p[i + k]];
    g.computeVertexNormals();
    return mesh(g, material, car);
  };

  // The dashboard: a padded top, a strip of wood across it, the hood over the dials.
  slab([[-1.12, 0.9], [-0.95, 0.925], [-0.75, 0.925], [-0.64, 0.905], [-0.615, 0.87], [-0.64, 0.84], [-1.12, 0.8]], -0.74, 0.74, black);
  slab([[-1.1, 0.83], [-0.66, 0.845], [-0.6, 0.72], [-0.6, 0.6], [-0.7, 0.5], [-1.1, 0.45]], -0.74, 0.74, plastic);
  block(0.34, 0.8, -0.6, 0.68, 0.06, 0.03, wood, 0.008).rotation.x = -0.1;
  block(0.34, 0.767, -0.588, 0.69, 0.005, 0.012, chrome, 0.002);
  slab([[-0.86, 0.9], [-0.72, 0.982], [-0.56, 0.982], [-0.54, 0.974], [-0.62, 0.965], [-0.625, 0.82], [-0.8, 0.82]], -0.56, -0.16, black, 0.008);
  for (const x of [-0.565, -0.155]) block(x, 0.89, -0.585, 0.014, 0.16, 0.1, black, 0.006);
  // Round vents.
  for (const x of [-0.66, 0.19, 0.31, 0.66]) {
    const ring = mesh(new THREE.TorusGeometry(0.038, 0.005, 10, 32), chrome, car);
    ring.position.set(x, x > 0 ? 0.72 : 0.79, -0.585);
    mesh(new THREE.CircleGeometry(0.037, 28), plastic, ring).position.z = -0.002;
    for (const y of [-0.018, 0, 0.018]) block(0, y, 0.001, 0.068 - Math.abs(y), 0.004, 0.01, plastic, 0.001, ring).rotation.x = 0.5;
  }

  // The dials.
  const needles = [];
  function dial(x, radius, top, step, words, red) {
    const g = new THREE.Group();
    g.position.set(x, 0.878, -0.59);
    g.rotation.x = -0.24;
    car.add(g);
    const face = drawn(512, 512, (c, w) => {
      c.fillStyle = '#0c0d0f';
      c.fillRect(0, 0, w, w);
      c.translate(w / 2, w / 2);
      c.textAlign = 'center';
      c.textBaseline = 'middle';
      const marks = (top / step) * 5;
      for (let i = 0; i <= marks; i++) {
        const v = (i / marks) * top, a = DIAL[0] + (DIAL[1] - DIAL[0]) * (i / marks), big = i % 5 === 0, sx = -Math.sin(a), sy = -Math.cos(a);
        c.strokeStyle = c.fillStyle = v >= red ? '#ff4a2e' : '#f5ead2';
        c.lineWidth = big ? 8 : 3;
        c.beginPath();
        c.moveTo(sx * 236, sy * 236);
        c.lineTo(sx * (big ? 200 : 216), sy * (big ? 200 : 216));
        c.stroke();
        c.font = '600 44px system-ui, sans-serif';
        if (big) c.fillText(String(Math.round(v)), sx * 158, sy * 158);
      }
      c.fillStyle = '#b9ae98';
      c.font = '500 32px system-ui, sans-serif';
      c.fillText(words, 0, 96);
    });
    mesh(new THREE.CircleGeometry(radius, 48), new THREE.MeshBasicMaterial({ map: face, color: 0xd8d0c0 }), g, { cast: false, receive: false });
    mesh(new THREE.TorusGeometry(radius, 0.0035, 10, 48), chrome, g);
    const needle = new THREE.Group();
    needle.position.z = 0.004;
    mesh(new THREE.PlaneGeometry(0.0032, radius * 0.95).translate(0, radius * 0.36, 0), new THREE.MeshBasicMaterial({ color: 0xff5a26 }), needle, { cast: false, receive: false });
    mesh(new THREE.CylinderGeometry(0.008, 0.009, 0.006, 20).rotateX(Math.PI / 2), plastic, needle, { cast: false });
    g.add(needle);
    needles.push(needle);
    return (v) => (needle.rotation.z = DIAL[0] + (DIAL[1] - DIAL[0]) * Math.min(Math.max(v / top, 0), 1));
  }
  const speedometer = dial(-0.437, 0.062, TOP_SPEED, 40, 'km/h', 1e9), revCounter = dial(-0.283, 0.062, TOP_REVS, 1, 'x1000 rpm', 6.5);

  // A small map of the lap, with the car on it.
  const most = Math.max(...ROAD.points.map((p) => Math.max(Math.abs(p[0]), Math.abs(p[2])))) * 1.12, SCREEN = [0.17, 0.12];
  const onMap = (x, z) => [(x / most) * (SCREEN[1] / 2), (-z / most) * (SCREEN[1] / 2)];
  const map = drawn(680, 480, (c, w, h) => {
    c.fillStyle = '#10161a';
    c.fillRect(0, 0, w, h);
    const trace = (scale) => {
      c.beginPath();
      for (const p of ROAD.points) c.lineTo(w / 2 + (p[0] / most) * (h / 2) * scale, h / 2 + (p[2] / most) * (h / 2) * scale);
      c.closePath();
    };
    c.fillStyle = '#1c4250';
    trace(0.5);
    c.fill();
    c.lineWidth = 14;
    c.strokeStyle = '#d9d2c2';
    trace(1);
    c.stroke();
  });
  const console_ = new THREE.Group();
  console_.position.set(0, 0.79, -0.6);
  console_.rotation.x = -0.15;
  car.add(console_);
  block(0, 0, -0.012, SCREEN[0] + 0.02, SCREEN[1] + 0.02, 0.022, plastic, 0.008, console_);
  console_.position.set(0, 0.665, -0.575);
  mesh(new THREE.PlaneGeometry(...SCREEN), new THREE.MeshBasicMaterial({ map }), console_, { cast: false, receive: false });
  const here = mesh(new THREE.CircleGeometry(0.0038, 20), new THREE.MeshBasicMaterial({ color: 0xffa02e }), console_, { cast: false, receive: false });
  here.position.z = 0.001;

  // The steering wheel.
  const tilted = new THREE.Group(), wheel = new THREE.Group();
  tilted.position.set(...WHEEL);
  tilted.rotation.x = -0.36;
  tilted.add(wheel);
  car.add(tilted);
  mesh(new THREE.TorusGeometry(0.18, 0.0145, 18, 72), black, wheel);
  mesh(new THREE.TorusGeometry(0.0148, 0.0012, 8, 24).rotateY(Math.PI / 2).translate(0, 0.18, 0), leather, wheel);
  for (const a of [0, Math.PI, -Math.PI / 2]) {
    const spoke = mesh(new RoundedBoxGeometry(0.135, 0.026, 0.006, 2, 0.003), chrome, wheel);
    spoke.position.set(Math.cos(a) * 0.107, Math.sin(a) * 0.107, -0.014);
    spoke.rotation.z = a;
  }
  mesh(new THREE.CylinderGeometry(0.05, 0.056, 0.03, 36).rotateX(Math.PI / 2), black, wheel).position.z = -0.008;
  mesh(new THREE.TorusGeometry(0.03, 0.002, 8, 32), chrome, wheel).position.z = 0.008;
  mesh(new THREE.CylinderGeometry(0.028, 0.04, 0.3, 20).rotateX(Math.PI / 2), plastic, tilted).position.z = -0.17;
  for (const s of [-1, 1]) block(s * 0.1, 0.012, -0.06, 0.12, 0.013, 0.015, plastic, 0.005, tilted).rotation.z = s * 0.15;

  // Between the seats, the seats and the floor.
  slab([[-0.75, 0.55], [-0.5, 0.5], [-0.2, 0.45], [0.35, 0.47], [0.45, 0.4], [0.45, 0.15], [-0.75, 0.15]], -0.11, 0.11, black);
  mesh(new THREE.CylinderGeometry(0.006, 0.008, 0.14, 12), chrome, car).position.set(0, 0.52, -0.24);
  mesh(new THREE.SphereGeometry(0.024, 24, 16), wood, car).position.set(0, 0.6, -0.24);
  mesh(new THREE.ConeGeometry(0.055, 0.07, 24), black, car).position.set(0, 0.475, -0.24);
  block(0, 0.14, 0.2, 1.62, 0.04, 2.6, black);
  for (const x of [-0.36, 0.36]) {
    block(x, 0.42, 0.17, 0.5, 0.17, 0.52, leather, 0.06).rotation.x = 0.1;
    block(x, 0.75, 0.5, 0.48, 0.64, 0.13, leather, 0.06).rotation.x = 0.24;
    for (const s of [-1, 1]) block(x + s * 0.215, 0.72, 0.45, 0.085, 0.5, 0.16, leather, 0.04).rotation.x = 0.24;
    block(x, 1.14, 0.6, 0.26, 0.15, 0.09, leather, 0.04).rotation.x = 0.16;
  }
  block(0, 0.48, 1.15, 1.3, 0.2, 0.5, leather, 0.07);
  block(0, 0.78, 1.42, 1.3, 0.5, 0.15, leather, 0.07).rotation.x = 0.3;
  block(0, 0.98, 1.68, 1.4, 0.03, 0.4, black);

  // The doors, the pillars and the roof.
  for (const s of [-1, 1]) {
    block(s * 0.765, 0.51, 0.0, 0.07, 0.8, 2.1, black, 0.03);
    block(s * 0.748, 0.885, 0.0, 0.085, 0.05, 2.1, black, 0.022);
    block(s * 0.726, 0.8, 0.0, 0.012, 0.035, 1.2, wood, 0.005);
    block(s * 0.7, 0.66, 0.08, 0.075, 0.05, 0.42, leather, 0.02);
    block(s * 0.722, 0.8, -0.32, 0.014, 0.018, 0.1, chrome, 0.006);
    bar([s * 0.75, 0.88, -1.0], [s * 0.6, 1.405, -0.3], 0.055, 0.06, cloth);
    bar([s * 0.6, 1.4, -0.33], [s * 0.58, 1.42, 0.95], 0.06, 0.05, cloth);
    bar([s * 0.765, 0.88, 0.52], [s * 0.61, 1.41, 0.46], 0.11, 0.05, cloth);
    bar([s * 0.58, 1.42, 0.9], [s * 0.72, 0.95, 1.75], 0.09, 0.07, cloth);
    block(s * 0.77, 0.92, 1.1, 0.07, 0.1, 1.2, black, 0.03);
    // (The sun visors.)
    block(s * 0.32, 1.385, -0.22, 0.42, 0.014, 0.15, cloth, 0.006).rotation.x = -0.12;
  }
  block(0, 1.425, -0.31, 1.22, 0.04, 0.09, cloth, 0.018);
  block(0, 1.45, 0.3, 1.24, 0.035, 1.3, cloth, 0.015);
  block(0, 1.42, 0.93, 1.2, 0.04, 0.09, cloth, 0.018);

  // The bonnet, which falls away to the front and to the sides, and the wipers lying on the glass.
  const bonnet = new THREE.PlaneGeometry(1.64, 1.1, 40, 24).rotateX(-Math.PI / 2), p = bonnet.attributes.position;
  for (let i = 0; i < p.count; i++) {
    const x = p.getX(i) / 0.82, z = (0.55 - p.getZ(i)) / 1.1, bulge = Math.exp(-(((Math.abs(x) - 0.74) / 0.16) ** 2));
    p.setXYZ(i, x * (0.82 - 0.06 * z), 0.905 - 0.07 * z ** 2 - 0.16 * z ** 8 - 0.16 * Math.abs(x) ** 6 + 0.035 * bulge + 0.012 * Math.exp(-((x / 0.28) ** 4)), -1.1 - z * 1.1);
  }
  bonnet.computeVertexNormals();
  mesh(bonnet, paint, car);
  block(0, 0.865, -1.08, 1.6, 0.08, 0.14, plastic, 0.03);
  for (const x of [-0.5, 0.08]) bar([x, 0.925, -1.07], [x + 0.46, 0.93, -1.06], 0.008, 0.014, plastic, 0.003);
  const glass = new THREE.Mesh(new THREE.BufferGeometry(), new THREE.MeshStandardMaterial({ color: 0xffffff, transparent: true, opacity: 0.045, roughness: 0.05, metalness: 0, depthWrite: false, side: THREE.DoubleSide }));
  glass.geometry.setAttribute('position', new THREE.Float32BufferAttribute([-0.74, 0.9, -1.02, 0.74, 0.9, -1.02, 0.6, 1.41, -0.32, -0.6, 1.41, -0.32], 3));
  glass.geometry.setIndex([0, 1, 2, 0, 2, 3]);
  glass.geometry.computeVertexNormals();
  glass.layers.set(GLASS);
  car.add(glass);

  // The mirrors. Each shows what the eye would see in a real one: the world drawn from the eye's
  // own reflection, through the mirror's edges, so a lean shows round what is behind.
  // The glass sits back inside a rim that stands proud of it, so no edge of it shows past the shell.
  const rounded = (w, h, r, shape = new THREE.Shape()) => {
    shape.absarc(w / 2 - r, h / 2 - r, r, 0, Math.PI / 2);
    shape.absarc(r - w / 2, h / 2 - r, r, Math.PI / 2, Math.PI);
    shape.absarc(r - w / 2, r - h / 2, r, Math.PI, Math.PI * 1.5);
    shape.absarc(w / 2 - r, r - h / 2, r, Math.PI * 1.5, Math.PI * 2);
    shape.closePath();
    return shape;
  };
  // `shape` drawn out from z0 to z1, its edges rounded by `bevel`.
  const drawnOut = (shape, z0, z1, bevel, material, parent) => mesh(new THREE.ExtrudeGeometry(shape, { depth: z1 - z0 - bevel * 2, bevelSize: bevel, bevelThickness: bevel, bevelOffset: -bevel, bevelSegments: 5, curveSegments: 10 }).translate(0, 0, z0 + bevel), material, parent);
  function mirror(at, turn, tip, w, h, shell, pixels) {
    const g = new THREE.Group(), target = new THREE.WebGLRenderTarget(Math.round((pixels * w) / h), pixels, { type: THREE.HalfFloatType, samples: HANDHELD ? 0 : 4 });
    g.position.set(...at);
    g.rotation.set(tip, turn, 0, 'YXZ');
    car.add(g);
    const rim = rounded(w + 0.016, h + 0.016, 0.022);
    rim.holes.push(rounded(w - 0.004, h - 0.004, 0.012, new THREE.Path()));
    drawnOut(rim, -0.014, 0.006, 0.003, shell, g);
    drawnOut(rounded(w + 0.014, h + 0.014, 0.021), -0.044, -0.002, 0.012, shell, g);
    const pane = new THREE.ShapeGeometry(rounded(w, h, 0.014), 10), uv = pane.attributes.uv;
    // (A reflection is the other way round from the picture drawn from behind the mirror.)
    for (let i = 0; i < uv.count; i++) uv.setXY(i, 0.5 - uv.getX(i) / w, 0.5 + uv.getY(i) / h);
    mesh(pane, new THREE.MeshBasicMaterial({ map: target.texture, color: 0xdfe3e6 }), g, { cast: false, receive: false }).position.z = 0.0005;
    return { g, target, w, h, drawnAt: -1 };
  }
  const mirrors = [
    mirror([0.0, 1.325, -0.42], -0.29, 0.116, 0.235, 0.06, plastic, HANDHELD ? 96 : 160),
    mirror([-0.9, 0.97, -0.6], 0.29, -0.112, 0.17, 0.11, paint, HANDHELD ? 128 : 224),
    mirror([0.9, 0.97, -0.7], -0.462, -0.078, 0.17, 0.11, paint, HANDHELD ? 128 : 224),
  ];
  bar([0, 1.34, -0.44], [0, 1.4, -0.4], 0.014, 0.014, plastic, 0.005);
  bar([-0.78, 0.9, -0.64], [-0.88, 0.93, -0.64], 0.03, 0.03, paint, 0.01);
  bar([0.78, 0.9, -0.785], [0.9, 0.93, -0.765], 0.03, 0.03, paint, 0.01);

  mergeStill(car, [wheel, here, ...needles]);

  const back = new THREE.PerspectiveCamera(), eye = new THREE.Vector3(), seen = new THREE.Frustum(), clip = new THREE.Matrix4(), round = new THREE.Sphere(), about = new THREE.Matrix4().makeRotationY(Math.PI);
  back.matrixAutoUpdate = false;
  let reflections = 0;
  return {
    car,
    dispose() {
      for (const m of mirrors) m.target.dispose();
    },
    // Makes the shaders the mirrors draw `scene` with, which are not those of the view ahead.
    compile(scene) {
      renderer.setRenderTarget(mirrors[0].target);
      const made = renderer.compileAsync(scene, back);
      renderer.setRenderTarget(null);
      return made;
    },
    // `steer` is how far the wheel is turned, + to the right, in radians.
    show({ speed, revs, steer, x, z }) {
      speedometer(Math.abs(speed) * 3.6);
      revCounter(revs);
      wheel.rotation.z = -steer;
      [here.position.x, here.position.y] = onMap(x, z);
    },
    // Draws what one of the mirrors `camera` has in view, or nearly, shows of `scene` to an eye at
    // `from`, in the world: the one that has waited longest.
    reflect(scene, from, camera) {
      seen.setFromProjectionMatrix(clip.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse));
      const inView = mirrors.filter((m) => {
        m.g.updateWorldMatrix(true, false);
        round.center.setFromMatrixPosition(m.g.matrixWorld);
        round.radius = 0.4;
        return seen.intersectsSphere(round);
      });
      if (!inView.length) return;
      const next = inView.reduce((a, b) => (b.drawnAt < a.drawnAt ? b : a)), { g, target, w, h } = next;
      next.drawnAt = ++reflections;
      eye.copy(from);
      g.worldToLocal(eye);
      if (eye.z < 0.05) return;
      // (The reflected eye is at -eye.z on the mirror's axes and looks back out along its +z.)
      back.matrix.makeTranslation(eye.x, eye.y, -eye.z).multiply(about).premultiply(g.matrixWorld);
      back.matrixWorldNeedsUpdate = true;
      // (From the glass on, so nothing behind the mirror is in it.)
      back.projectionMatrix.makePerspective(eye.x - w / 2, eye.x + w / 2, h / 2 - eye.y, -h / 2 - eye.y, eye.z, 5000);
      back.projectionMatrixInverse.copy(back.projectionMatrix).invert();
      renderer.setRenderTarget(target);
      renderer.clear();
      renderer.render(scene, back);
      renderer.setRenderTarget(null);
    },
  };
}
