// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The shooter's gun, a short rifle with a red dot sight held in two gloved hands, built of simple
// shapes. Metres, in the frame of the aim, with the barrel's line as the origin and the eye's
// distance from it as z (gun.js).

import * as THREE from 'three';
import { RoundedBoxGeometry } from 'three/addons/geometries/RoundedBoxGeometry.js';
import { drawn, mergeStill, mesh, seeded } from './gfx.js';
import { GUN_BACK, MUZZLE, SIGHTS_DROP } from './gun.js';

const SIGHT_Z = -0.47, SIGHT_Y = -SIGHTS_DROP;
// Half the width and height of the sight's glass.
const GLASS = [0.0165, 0.0135];

export function createGun() {
  const gun = new THREE.Group();
  // Fine wear, so that no face is the same shine all over.
  const random = seeded(5);
  const wear = drawn(256, 256, (c, w) => {
    c.fillStyle = '#b4b4b4';
    c.fillRect(0, 0, w, w);
    for (let i = 0; i < 5000; i++) {
      const v = 120 + random() * 135;
      c.fillStyle = `rgba(${v},${v},${v},0.3)`;
      c.fillRect(random() * w, random() * w, 1 + random() * 2, 1 + random() * 2);
    }
  }, { colour: false, repeat: true });
  wear.repeat.setScalar(6);
  const metal = new THREE.MeshStandardMaterial({ color: 0x24262a, metalness: 0.75, roughness: 0.62, roughnessMap: wear });
  const steel = new THREE.MeshStandardMaterial({ color: 0x3a3c3f, metalness: 0.95, roughness: 0.45, roughnessMap: wear });
  const tan = new THREE.MeshStandardMaterial({ color: 0x7d6847, metalness: 0, roughness: 0.95, roughnessMap: wear, bumpMap: wear, bumpScale: 0.25 });
  const black = new THREE.MeshStandardMaterial({ color: 0x121314, metalness: 0, roughness: 0.9, roughnessMap: wear });
  const glove = new THREE.MeshStandardMaterial({ color: 0x2b2a26, roughness: 1, bumpMap: wear, bumpScale: 1 });
  const pad = new THREE.MeshStandardMaterial({ color: 0x47433a, roughness: 0.9 });
  const sleeve = new THREE.MeshStandardMaterial({ color: 0x4b5138, roughness: 1, bumpMap: wear, bumpScale: 2 });

  // A flat outline seen from the gun's left, [forward, up] each, `width` across.
  const plate = (points, width, material, bevel = 0.003) => {
    const shape = new THREE.Shape(points.map(([f, u]) => new THREE.Vector2(f, u)));
    const g = new THREE.ExtrudeGeometry(shape, { depth: width - bevel * 2, bevelSize: bevel, bevelThickness: bevel, bevelSegments: 2, bevelOffset: -bevel });
    g.translate(0, 0, -(width - bevel * 2) / 2).rotateY(Math.PI / 2);
    return mesh(g, material, gun);
  };
  const block = (x, y, z, w, h, d, material, r = 0.002) => {
    const m = mesh(new RoundedBoxGeometry(w, h, d, 2, Math.min(r, w / 2.01, h / 2.01, d / 2.01)), material, gun);
    m.position.set(x, y, z);
    return m;
  };
  const rod = (z0, z1, r0, r1, material, y = 0) => {
    const m = mesh(new THREE.CylinderGeometry(r1, r0, z0 - z1, 24), material, gun);
    m.rotation.x = -Math.PI / 2;
    m.position.set(0, y, (z0 + z1) / 2);
    return m;
  };

  // The receivers, the magazine well, the grip and the trigger.
  plate([[0.36, 0.028], [0.555, 0.028], [0.555, -0.014], [0.36, -0.014]], 0.037, metal, 0.004);
  plate([[0.365, -0.012], [0.365, -0.036], [0.4, -0.046], [0.475, -0.046], [0.478, -0.07], [0.54, -0.07], [0.548, -0.03], [0.55, -0.012]], 0.033, metal);
  plate([[0.372, -0.04], [0.408, -0.044], [0.4, -0.075], [0.388, -0.135], [0.35, -0.135], [0.356, -0.09], [0.36, -0.06]], 0.03, tan, 0.007);
  plate([[0.41, -0.046], [0.41, -0.07], [0.472, -0.07], [0.472, -0.066], [0.415, -0.066], [0.415, -0.046]], 0.01, metal, 0.001);
  plate([[0.436, -0.044], [0.442, -0.044], [0.446, -0.062], [0.441, -0.063]], 0.006, steel, 0.001);
  // The magazine, which curves forward.
  plate([[0.482, -0.055], [0.536, -0.055], [0.542, -0.11], [0.556, -0.17], [0.503, -0.184], [0.49, -0.12]], 0.024, tan);
  for (let i = 0; i < 4; i++) block(0, -0.1 - i * 0.019, -0.516 - i * 0.004, 0.0262, 0.005, 0.034, tan, 0.001).rotation.x = 0.2;
  // The port the cases leave by, the handle behind it and the pins.
  block(0.0183, 0.008, -0.475, 0.002, 0.017, 0.052, steel, 0.0005);
  block(0.0195, 0.006, -0.418, 0.008, 0.014, 0.02, metal, 0.003);
  block(0, 0.029, -0.366, 0.034, 0.006, 0.012, metal, 0.002);
  for (const z of [-0.385, -0.45, -0.53]) {
    const pin = mesh(new THREE.CylinderGeometry(0.0035, 0.0035, 0.036, 10), steel, gun);
    pin.rotation.z = Math.PI / 2;
    pin.position.set(0, -0.022, z);
  }

  // The rail along the top, and the handguard with its slots.
  for (let z = -0.365; z > -0.75; z -= 0.01) block(0, 0.0345, z, 0.021, 0.006, 0.0055, metal, 0.0008);
  block(0, 0.03, -0.557, 0.015, 0.007, 0.39, metal, 0.001);
  plate([[0.558, 0.028], [0.756, 0.028], [0.756, -0.024], [0.558, -0.024]], 0.044, tan, 0.011);
  for (const side of [-1, 1]) for (let i = 0; i < 5; i++) block(side * 0.0213, 0.002, -0.585 - i * 0.034, 0.0025, 0.011, 0.023, black, 0.001);
  // The barrel and what is on its end.
  rod(-0.75, MUZZLE + 0.05, 0.0085, 0.008, steel);
  rod(MUZZLE + 0.055, MUZZLE, 0.0115, 0.0115, metal);
  for (let i = 0; i < 3; i++) rod(MUZZLE + 0.04 - i * 0.013, MUZZLE + 0.034 - i * 0.013, 0.0119, 0.0119, black);
  // The tube and the stock.
  // (The stock falls away towards the eye, so that its end is under the picture with the sights up.)
  rod(-0.316, -0.37, 0.0145, 0.0145, metal, -0.002);
  // (It ends inside the pad, as two faces in one plane flicker through each other.)
  plate([[-GUN_BACK + 0.008, -0.026], [0.31, 0.014], [0.322, 0.008], [0.322, -0.022], [0.28, -0.044], [0.222, -0.118], [-GUN_BACK + 0.008, -0.118]], 0.034, tan, 0.006);
  block(0, -0.0715, GUN_BACK - 0.006, 0.037, 0.097, 0.012, black, 0.004);

  // The sight: a hood round a pane of glass on a block on the rail.
  block(0, 0.044, SIGHT_Z, 0.026, 0.014, 0.046, black, 0.002);
  block(0.016, 0.044, SIGHT_Z, 0.006, 0.011, 0.016, metal, 0.002);
  const [gw, gh] = GLASS, T = 0.0028;
  block(0, SIGHT_Y + gh + T / 2, SIGHT_Z, gw * 2 + T * 2, T, 0.03, black, 0.001);
  block(0, SIGHT_Y - gh - T / 2, SIGHT_Z, gw * 2 + T * 2, T, 0.03, black, 0.001);
  for (const side of [-1, 1]) block(side * (gw + T / 2), SIGHT_Y, SIGHT_Z, T, gh * 2 + T, 0.03, black, 0.001);
  const pane = mesh(new THREE.PlaneGeometry(gw * 2, gh * 2), new THREE.MeshStandardMaterial({ color: 0x9fd0ff, transparent: true, opacity: 0.07, roughness: 0.05, metalness: 0.2, depthWrite: false }), gun);
  pane.position.set(0, SIGHT_Y, SIGHT_Z - 0.012);

  // The hands are balls and tapered rods: a palm, fingers, a thumb, a wrist and a sleeve.
  const limb = (from, to, r0, r1, material) => {
    const a = new THREE.Vector3(...from), b = new THREE.Vector3(...to), m = mesh(new THREE.CylinderGeometry(r1, r0, a.distanceTo(b), 14), material, gun);
    m.position.copy(a).lerp(b, 0.5);
    m.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), b.sub(a).normalize());
  };
  const ball = (at, r, material, squash = [1, 1, 1]) => {
    const m = mesh(new THREE.SphereGeometry(r, 16, 12), material, gun);
    m.position.set(...at);
    m.scale.set(...squash);
  };
  const finger = (points, r) =>
    points.forEach((p, i) => {
      ball(p, r, glove);
      if (i) limb(points[i - 1], p, r, r * 0.97, glove);
    });
  // The right hand on the grip.
  ball([0.014, -0.083, -0.366], 0.03, glove, [0.72, 1.35, 0.95]);
  for (let i = 0; i < 3; i++) {
    const y = -0.072 - i * 0.02, z = -0.392 + i * 0.005;
    finger([[0.026, y, z + 0.012], [0.025, y - 0.002, z - 0.022], [0.002, y - 0.003, z - 0.032], [-0.019, y - 0.003, z - 0.016]], 0.0098 - i * 0.0004);
    ball([0.0285, y, z - 0.004], 0.0085, pad, [0.7, 0.9, 1.3]);
  }
  finger([[0.025, -0.05, -0.385], [0.023, -0.052, -0.42], [0.013, -0.055, -0.44]], 0.0092);
  finger([[0.006, -0.045, -0.352], [-0.018, -0.042, -0.368], [-0.023, -0.046, -0.398]], 0.0102);
  limb([0.022, -0.1, -0.345], [0.04, -0.135, -0.3], 0.026, 0.031, glove);
  limb([0.036, -0.128, -0.31], [0.16, -0.4, -0.04], 0.037, 0.06, sleeve);
  // The left hand under the handguard.
  ball([-0.006, -0.045, -0.66], 0.03, glove, [1.05, 0.62, 1.45]);
  for (let i = 0; i < 4; i++) {
    const z = -0.628 - i * 0.0205;
    finger([[0.008, -0.044, z], [0.03, -0.03, z - 0.002], [0.034, -0.006, z - 0.003], [0.027, 0.012, z - 0.002]], 0.0098 - Math.abs(i - 1) * 0.0004);
  }
  finger([[-0.026, -0.04, -0.64], [-0.034, -0.012, -0.665], [-0.03, 0.01, -0.69]], 0.0108);
  ball([-0.036, -0.016, -0.662], 0.008, pad, [0.6, 1.2, 1.2]);
  limb([-0.015, -0.055, -0.63], [-0.045, -0.095, -0.585], 0.026, 0.031, glove);
  limb([-0.04, -0.088, -0.595], [-0.24, -0.4, -0.22], 0.037, 0.062, sleeve);

  mergeStill(gun);

  // The dot hangs on the glass where the line from the eye along the aim meets it, as a real red
  // dot's does, so it marks where the round goes from wherever in the glass it is seen.
  const round = drawn(64, 64, (c, w) => {
    const g = c.createRadialGradient(w / 2, w / 2, 0, w / 2, w / 2, w / 2);
    g.addColorStop(0, '#fff');
    g.addColorStop(0.5, '#fff');
    g.addColorStop(1, 'rgba(255,255,255,0)');
    c.fillStyle = g;
    c.fillRect(0, 0, w, w);
  });
  const dot = mesh(new THREE.PlaneGeometry(0.0017, 0.0017), new THREE.MeshBasicMaterial({ color: 0xff2a1c, map: round, transparent: true, depthTest: false, toneMapped: false }), gun);
  dot.renderOrder = 2;
  const eye = new THREE.Vector3(), along = new THREE.Vector3(), inverse = new THREE.Matrix4();
  // `from` is the eye and `line` the aim's unit vector, in the world.
  gun.userData.placeDot = (from, line) => {
    inverse.copy(gun.matrixWorld).invert();
    eye.copy(from).applyMatrix4(inverse);
    along.copy(line).transformDirection(inverse);
    const z = SIGHT_Z - 0.0125, far = (z - eye.z) / along.z, x = eye.x + along.x * far, y = eye.y + along.y * far;
    dot.visible = far > 0 && Math.abs(x) < gw && Math.abs(y - SIGHT_Y) < gh;
    dot.position.set(x, y, z);
  };
  return gun;
}
