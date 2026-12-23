// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Draws the shooter's yard (world.js): a walled compound under an afternoon sun, with what stands
// in it, the targets, and what a round does when it lands.

import * as THREE from 'three';
import { RoundedBoxGeometry } from 'three/addons/geometries/RoundedBoxGeometry.js';
import { HANDHELD, disposeScene, drawn, firMaterial, glowPicture, loader, mergeStill, mesh, metreBox, metreUv, seeded, skyDirection } from './gfx.js';
import { MUZZLE, NEAR } from './gun.js';
import { createGun } from './shooter-gun.js';
import { BOXES, TARGET_BODY, TARGET_HEAD, TARGET_HEIGHT } from './world.js';

// The point the gun turns about as it kicks and as it is lowered to reload.
const GRIP = [0, -0.09, -0.37];
// The sky is turned to put the sun behind the start, over the left shoulder.
const SKY_TURN = -1.45, SUN = skyDirection(0.5952, 0.2334).applyAxisAngle(new THREE.Vector3(0, 1, 0), SKY_TURN);
const CONTAINERS = { 'container-green': 0x6a7c54, 'container-red': 0xa14a35, 'container-blue': 0x3f6488 };

export async function createView(renderer) {
  const load = loader(renderer, 'shooter'), scene = new THREE.Scene(), hands = new THREE.Scene();
  const [ground, concrete, steel, plywood, hessian, trees, drumRed, drumBlue, tyre, ammo, can, lamp, chest, sky] = await Promise.all([
    load.surface('gravel_concrete_03', 3),
    load.surface('concrete_wall_008', 3),
    load.surface('container_side', 2),
    load.surface('plywood', 1.4),
    load.surface('hessian_230', 0.35),
    load.texture('../driving/trees.webp', { colour: true, repeat: false }),
    ...['Barrel_01', 'barrel_03', 'old_tyre', 'ammo_box', 'metal_jerrycan_green', 'industrial_wall_lamp', 'old_military_crate'].map((n) => load.model(n)),
    load.sky(scene),
  ]);
  sky.rotation.y = scene.environmentRotation.y = hands.environmentRotation.y = SKY_TURN;
  scene.environmentIntensity = 0.75;
  scene.fog = new THREE.Fog(0xb9c4cf, 60, 420);
  hands.environment = scene.environment;
  hands.environmentIntensity = 0.9;

  const sun = new THREE.DirectionalLight(0xfff1dc, 4.2), handSun = new THREE.DirectionalLight(0xfff1dc, 3.4);
  sun.position.copy(SUN).multiplyScalar(80);
  handSun.position.copy(SUN);
  sun.castShadow = true;
  sun.shadow.mapSize.setScalar(HANDHELD ? 1536 : 4096);
  Object.assign(sun.shadow.camera, { left: -32, right: 32, top: 32, bottom: -32, near: 20, far: 140 });
  sun.shadow.normalBias = 0.03;
  sun.shadow.bias = -0.0002;
  const flashLight = new THREE.PointLight(0xffb45e, 0, 14, 1.6), handFlash = new THREE.PointLight(0xffb45e, 0, 2, 2);
  scene.add(sun, flashLight);
  hands.add(handSun, handFlash);

  const random = seeded(11), between = (a, b) => a + (b - a) * random();
  const overlay = (map, more) => new THREE.MeshStandardMaterial({ map, transparent: true, depthWrite: false, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2, roughness: 0.9, ...more });

  // The ground, with large soft patches of wear over it, so that it does not seem to repeat, and
  // tyre tracks.
  // (After what stands on it, so that what is hidden of it is not shaded.)
  mesh(metreUv(new THREE.PlaneGeometry(240, 240).rotateX(-Math.PI / 2)), ground, scene, { cast: false }).renderOrder = 1;
  const flat = (w, d, material, y, x = 0, z = 0) => {
    const m = mesh(new THREE.PlaneGeometry(w, d), material, scene, { cast: false });
    m.rotation.x = -Math.PI / 2;
    m.position.set(x, y, z);
    return m;
  };
  const patches = drawn(1024, 1024, (c, w) => {
    for (let i = 0; i < 260; i++) {
      const x = between(0, w), y = between(0, w), r = between(15, 130), dark = random() < 0.7;
      const g = c.createRadialGradient(x, y, 0, x, y, r), tone = dark ? '38,33,28' : '205,196,176';
      g.addColorStop(0, `rgba(${tone},${between(0.06, dark ? 0.24 : 0.14)})`);
      g.addColorStop(1, `rgba(${tone},0)`);
      c.fillStyle = g;
      c.fillRect(x - r, y - r, r * 2, r * 2);
    }
    c.lineWidth = 7;
    for (let i = 0; i < 7; i++) {
      c.strokeStyle = `rgba(20,18,16,${between(0.08, 0.2)})`;
      const x = between(150, 870), bend = between(-260, 260);
      for (const off of [0, 42]) {
        c.beginPath();
        c.moveTo(x + off, -20);
        c.quadraticCurveTo(x + off + bend, w / 2, x + off - bend / 2, w + 20);
        c.stroke();
      }
    }
  });
  flat(40, 40, overlay(patches), 0.002);
  // Painted lanes from the start up the yard, worn.
  const paint = drawn(64, 1024, (c, w, h) => {
    c.fillStyle = '#e8e2cf';
    c.fillRect(8, 0, w - 16, h);
    c.globalCompositeOperation = 'destination-out';
    for (let i = 0; i < 900; i++) {
      c.fillStyle = `rgba(0,0,0,${between(0.2, 1)})`;
      c.fillRect(between(0, w), between(0, h), between(1, 7), between(1, 9));
    }
  });
  const painted = overlay(paint, { opacity: 0.75 });
  for (const x of [-4.5, -0.5]) flat(0.12, 12, painted, 0.004, x, 11.5);
  flat(0.12, 4, painted, 0.004, -2.5, 17.4).rotation.z = Math.PI / 2;

  const hazard = drawn(256, 64, (c, w, h) => {
    c.fillStyle = '#d9a21c';
    c.fillRect(0, 0, w, h);
    c.fillStyle = '#1d1c1a';
    for (let x = -64; x < w; x += 64) {
      c.beginPath();
      for (const [dx, y] of [[0, h], [32, h], [96, 0], [64, 0]]) c.lineTo(x + dx, y);
      c.fill();
    }
    for (let i = 0; i < 300; i++) {
      c.fillStyle = `rgba(120,112,98,${between(0.1, 0.7)})`;
      c.fillRect(between(0, w), between(0, h), between(1, 8), between(1, 4));
    }
  }, { repeat: true });
  const stripes = (times) => {
    const map = hazard.clone();
    map.repeat.set(times, 1);
    return new THREE.MeshStandardMaterial({ map, roughness: 0.75 });
  };
  // Dirt that has run down a wall and splashed up it.
  const grime = overlay(drawn(1024, 256, (c, w, h) => {
    const up = c.createLinearGradient(0, h, 0, h * 0.72);
    up.addColorStop(0, 'rgba(52,43,32,0.75)');
    up.addColorStop(1, 'rgba(52,43,32,0)');
    c.fillStyle = up;
    c.fillRect(0, 0, w, h);
    for (let i = 0; i < 160; i++) {
      const long = between(20, 170), run = c.createLinearGradient(0, 0, 0, long);
      run.addColorStop(0, `rgba(40,36,30,${between(0.1, 0.4)})`);
      run.addColorStop(1, 'rgba(40,36,30,0)');
      c.fillStyle = run;
      c.fillRect(between(0, w), 0, between(1, 9), long);
    }
  }));
  const coil = drawn(512, 128, (c, w, h) => {
    c.strokeStyle = '#8b8d8c';
    c.lineWidth = 3;
    for (let x = -64; x < w + 64; x += 32) {
      c.beginPath();
      c.ellipse(x, h / 2, 46, h / 2 - 5, 0.15, 0, 2 * Math.PI);
      c.stroke();
      for (let a = 0; a < 6.2; a += 0.5) {
        const bx = x + Math.cos(a) * 46, by = h / 2 + Math.sin(a) * (h / 2 - 5);
        c.beginPath();
        c.moveTo(bx - 5, by - 4);
        c.lineTo(bx + 5, by + 4);
        c.stroke();
      }
    }
  }, { repeat: true });
  coil.repeat.set(16, 1);
  const wire = new THREE.MeshStandardMaterial({ map: coil, alphaTest: 0.4, side: THREE.DoubleSide, metalness: 0.6, roughness: 0.5 });

  // The wall round the yard: panels between posts, a coping, wire, and lamps.
  for (let side = 0; side < 4; side++) {
    const wall = new THREE.Group();
    wall.rotation.y = (side * Math.PI) / 2;
    scene.add(wall);
    mesh(metreBox([-21, 0, -20.4], [21, 4, -20]), concrete, wall);
    mesh(metreBox([-21, 3.86, -20.5], [21, 4.02, -19.93]), concrete, wall);
    for (let x = -20; x <= 20; x += 4) mesh(metreBox([x - 0.17, 0, -20], [x + 0.17, 3.88, -19.9]), concrete, wall);
    mesh(new THREE.PlaneGeometry(40, 3.8), grime, wall, { cast: false }).position.set(0, 1.92, -19.985);
    for (const tip of [-0.5, 0.5]) {
      const w = mesh(new THREE.PlaneGeometry(41, 0.62), wire, wall, { receive: false });
      w.position.set(0, 4.28, -20.2);
      w.rotation.x = tip;
    }
    for (const x of [-10, 6]) {
      const l = lamp.clone();
      l.position.set(x, 2.9, -19.9);
      wall.add(l);
    }
  }

  // A shipping container, its long way along x and its doors at the +x end.
  const skins = new Map(), rods = new THREE.MeshStandardMaterial({ color: 0x9a9a94, roughness: 0.45, metalness: 0.8 });
  function paints(colour) {
    if (!skins.has(colour)) {
      const skin = steel.clone();
      skin.color.set(colour);
      skin.metalness = 0.3;
      skin.normalScale.setScalar(1.4);
      skins.set(colour, { skin, frame: new THREE.MeshStandardMaterial({ color: new THREE.Color(colour).multiplyScalar(0.85), roughness: 0.6, metalness: 0.2 }) });
    }
    return skins.get(colour);
  }
  function container(b, colour) {
    const w = b.max[0] - b.min[0], d = b.max[2] - b.min[2], h = b.max[1], x = Math.max(w, d) / 2, z = Math.min(w, d) / 2, g = new THREE.Group();
    g.position.set((b.min[0] + b.max[0]) / 2, 0, (b.min[2] + b.max[2]) / 2);
    if (d > w) g.rotation.y = -Math.PI / 2;
    scene.add(g);
    const { skin, frame } = paints(colour);
    const box = (min, max, m) => mesh(metreBox(min, max), m, g);
    // A bar of the frame, `t` thick, inwards from the face at `s` times `reach`.
    const from = (s, reach, t) => (s > 0 ? [reach - t, reach] : [-reach, t - reach]);
    box([-x + 0.04, 0.12, -z + 0.04], [x - 0.04, h - 0.03, z - 0.04], skin);
    for (const sx of [-1, 1]) {
      for (const sz of [-1, 1]) {
        const [x0, x1] = from(sx, x, 0.14), [z0, z1] = from(sz, z, 0.14);
        box([x0, 0, z0], [x1, h, z1], frame);
      }
      for (const [y0, y1] of [[0.02, 0.17], [h - 0.11, h - 0.002]]) {
        const [x0, x1] = from(sx, x - 0.003, 0.09), [z0, z1] = from(sx, z - 0.003, 0.09);
        box([x0, y0, -z + 0.1], [x1, y1, z - 0.1], frame);
        box([-x + 0.1, y0, z0], [x - 0.1, y1, z1], frame);
      }
    }
    for (const at of [-0.8, -0.3, 0.3, 0.8]) {
      mesh(new THREE.CylinderGeometry(0.018, 0.018, h - 0.2, 8), rods, g).position.set(x - 0.01, h / 2, at);
      box([x - 0.03, 1.02, at - 0.13], [x + 0.01, 1.07, at + 0.05], rods);
    }
    const number = `HDST ${Math.floor(between(100, 999))} ${Math.floor(between(100, 999))}`;
    const stencil = overlay(drawn(512, 128, (c, w2, h2) => {
      c.fillStyle = 'rgba(236,232,220,0.85)';
      c.font = 'bold 56px ui-monospace, Consolas, monospace';
      c.textAlign = 'center';
      c.fillText(number, w2 / 2, h2 * 0.65);
    }), { polygonOffsetFactor: -4 });
    for (const s of [-1, 1]) {
      const m = mesh(new THREE.PlaneGeometry(1.7, 0.42), stencil, g, { cast: false });
      m.position.set(s * (x - 1.2), h - 0.45, s * (z - 0.036));
      if (s < 0) m.rotation.y = Math.PI;
    }
  }

  function stand(model, b) {
    const m = model.clone(), s = model.userData.size;
    m.scale.set((b.max[0] - b.min[0]) / s.x, (b.max[1] - b.min[1]) / s.y, (b.max[2] - b.min[2]) / s.z);
    m.position.set((b.min[0] + b.max[0]) / 2, b.min[1], (b.min[2] + b.max[2]) / 2);
    m.rotation.y = between(0, 6);
    scene.add(m);
  }

  // Crates are a metre each way, and sandbags are laid like bricks, two deep, six courses to the
  // metre.
  const crates = [], bags = [];
  for (const b of BOXES) {
    const [x0, y0, z0] = b.min, [x1, y1, z1] = b.max, x = (x0 + x1) / 2, z = (z0 + z1) / 2;
    if (CONTAINERS[b.kind]) container(b, CONTAINERS[b.kind]);
    else if (b.kind === 'drum-red') stand(drumRed, b);
    else if (b.kind === 'drum-blue') stand(drumBlue, b);
    else if (b.kind === 'crate') {
      for (let i = x0; i < x1; i++) for (let j = y0; j < y1; j++) for (let k = z0; k < z1; k++) crates.push([i + 0.5, j + 0.5, k + 0.5]);
    } else if (b.kind === 'dock') {
      mesh(metreBox(b.min, b.max), concrete, scene);
      const edge = mesh(new THREE.PlaneGeometry(z1 - z0, 0.08), stripes((z1 - z0) * 2), scene, { cast: false });
      edge.position.set(x0 - 0.004, y1 - 0.045, z);
      edge.rotation.y = -Math.PI / 2;
      if (x1 === 18) mesh(new THREE.PlaneGeometry(x1 - x0, 0.12), stripes((x1 - x0) * 2), scene, { cast: false }).position.set(x, y1 - 0.065, z1 + 0.004);
    } else if (b.kind === 'pillar') {
      mesh(metreBox(b.min, b.max), concrete, scene);
      mesh(new THREE.CylinderGeometry(0.711, 0.711, 0.5, 4, 1, true).rotateY(Math.PI / 4), stripes(8), scene, { cast: false }).position.set(x, 0.9, z);
    } else if (b.kind === 'sandbags') {
      for (let c = 0; c < 6; c++) {
        for (let row = 0; row < 2; row++) {
          for (let i = x0 + (c % 2 ? 0 : 0.25); i <= x1 + 0.01; i += 0.5) {
            const half = i < x0 + 0.1 || i > x1 - 0.1;
            bags.push([Math.min(Math.max(i, x0 + 0.13), x1 - 0.13), y0 + (c + 0.5) / 6, z0 + 0.26 + row * 0.48, half ? 0.54 : 1]);
          }
        }
      }
    } else if (b.kind === 'tyres') {
      for (let i = 0; i < 4; i++) {
        const t = tyre.clone();
        t.rotation.x = -Math.PI / 2;
        t.position.set(x + between(-0.02, 0.02), i * 0.16 + 0.08, z + 0.3);
        scene.add(t);
      }
    }
  }
  function instances(geometry, material, places, set) {
    const m = new THREE.InstancedMesh(geometry, material, places.length), o = new THREE.Object3D(), tone = new THREE.Color();
    places.forEach((p, i) => {
      o.rotation.set(0, 0, 0);
      o.scale.setScalar(1);
      set(o, p);
      o.updateMatrix();
      m.setMatrixAt(i, o.matrix);
      m.setColorAt(i, tone.setScalar(between(0.78, 1.05)));
    });
    m.castShadow = m.receiveShadow = true;
    scene.add(m);
    return m;
  }
  const boards = plywood.clone(), battens = plywood.clone();
  boards.color.set(0xfff0d8);
  battens.color.set(0xe0c8a4);
  instances(metreBox([-0.475, -0.475, -0.475], [0.475, 0.475, 0.475]), boards, crates, (o, [x, y, z]) => {
    o.position.set(x, y, z);
    o.rotation.y = (Math.floor(between(0, 4)) * Math.PI) / 2;
  });
  // Twelve battens along each crate's edges, and one across each side.
  const strips = [];
  for (const [x, y, z] of crates) {
    for (const a of [-0.45, 0.45]) {
      for (const c of [-0.45, 0.45]) strips.push([x, y + a, z + c, 0, 0, 1], [x + a, y, z + c, 0, Math.PI / 2, 0.998], [x + a, y + c, z, Math.PI / 2, 0, 0.996]);
      strips.push([x, y, z + a * 1.04, 0, Math.PI / 4, 1.15, 0.5], [x + a * 1.04, y, z, Math.PI / 2, Math.PI / 4, 1.15, 0.5]);
    }
  }
  instances(metreBox([-0.5, -0.05, -0.05], [0.5, 0.05, 0.05]), battens, strips, (o, [x, y, z, yaw, roll, long, thin = 1]) => {
    o.position.set(x, y, z);
    o.rotation.set(0, yaw, roll, 'YXZ');
    o.scale.set(long, 1, thin);
  });
  hessian.color.set(0xffefd0);
  instances(metreUv(new RoundedBoxGeometry(0.5, 0.2, 0.5, 2, 0.085)), hessian, bags, (o, [x, y, z, long]) => {
    o.position.set(x, y, z + between(-0.015, 0.015));
    o.rotation.set(between(-0.04, 0.04), between(-0.07, 0.07), between(-0.03, 0.03));
    o.scale.x = long;
  });

  // Small things left about, out of the way of feet.
  for (const [model, x, y, z, turn] of [[ammo, 11.5, 1, 9.4, 0.4], [ammo, -13.6, 1, 12.4, 1.4], [ammo, -4.2, 1, 6.45, 0.2], [ammo, 0.6, 1, -3.5, 1.2], [can, 9.2, 0, 2.3, 0.3], [can, 9.3, 0, 1.6, 1.1], [can, -19.3, 0, -4.5, 0.6], [can, 10.6, 1.5, -11, 0.8], [chest, 13.4, 1.5, -16.8, 0.1], [chest, -10.8, 0, 19.2, 0.05], [ammo, -9.6, 0, 19.1, 0.9]]) {
    const m = model.clone();
    m.position.set(x, y, z);
    m.rotation.y = turn;
    scene.add(m);
  }

  // What shows over the wall: sheds, masts with floodlights, a water tower and firs.
  const shed = steel.clone(), roof = new THREE.MeshStandardMaterial({ color: 0x6d5247, roughness: 0.8 });
  shed.color.set(0x9aa3a6);
  shed.metalness = 0.2;
  for (const [x, z, w, d, h] of [[-14, -42, 34, 18, 8.5], [24, -46, 24, 20, 11], [-48, 4, 18, 30, 9], [50, -8, 20, 36, 8]]) {
    mesh(metreBox([x - w / 2, 0, z - d / 2], [x + w / 2, h, z + d / 2]), shed, scene, { cast: false });
    const gable = new THREE.Shape([new THREE.Vector2(-w / 2 - 0.6, 0), new THREE.Vector2(w / 2 + 0.6, 0), new THREE.Vector2(0, w * 0.13)]);
    mesh(new THREE.ExtrudeGeometry(gable, { depth: d + 1, bevelEnabled: false }).translate(x, h, z - d / 2 - 0.5), roof, scene, { cast: false });
  }
  const mast = new THREE.MeshStandardMaterial({ color: 0x6f7473, metalness: 0.5, roughness: 0.5 }), lens = new THREE.MeshStandardMaterial({ color: 0xe8eef2, roughness: 0.2, metalness: 0.1 });
  for (const sx of [-1, 1]) {
    for (const sz of [-1, 1]) {
      const m = new THREE.Group();
      m.position.set(sx * 21.6, 0, sz * 21.6);
      m.rotation.y = Math.atan2(-sx, -sz);
      scene.add(m);
      mesh(new THREE.CylinderGeometry(0.09, 0.15, 10, 10), mast, m).position.y = 5;
      mesh(metreBox([-1.1, 9.5, -0.05], [1.1, 9.62, 0.05]), mast, m);
      for (const x of [-0.8, 0, 0.8]) {
        const head = mesh(new RoundedBoxGeometry(0.6, 0.45, 0.2, 2, 0.04), mast, m);
        head.position.set(x, 9.95, 0.12);
        head.rotation.x = 0.5;
        mesh(new THREE.PlaneGeometry(0.5, 0.36), lens, head, { cast: false }).position.z = 0.105;
      }
    }
  }
  const tower = [6, 0, -62];
  mesh(new THREE.CylinderGeometry(3.4, 3.4, 5, 28).translate(0, 18, 0), shed, scene, { cast: false }).position.set(...tower);
  mesh(new THREE.ConeGeometry(3.7, 1.8, 28).translate(0, 21.4, 0), roof, scene, { cast: false }).position.set(...tower);
  for (let i = 0; i < 4; i++) mesh(new THREE.CylinderGeometry(0.16, 0.2, 16, 8).translate(Math.cos(i * 1.571 + 0.78) * 2.8, 8, Math.sin(i * 1.571 + 0.78) * 2.8), mast, scene, { cast: false }).position.set(...tower);
  const firs = firMaterial(trees, 0x8f9a86);
  for (let kind = 0; kind < 2; kind++) {
    const g = new THREE.PlaneGeometry(1, 2).translate(0, 1, 0), { uv, normal } = g.attributes, places = [];
    for (let i = 0; i < 4; i++) {
      uv.setX(i, (uv.getX(i) + kind) / 4);
      // (Lit from above however they face.)
      normal.setXYZ(i, 0, 1, 0);
    }
    for (let i = 0; i < 70; i++) places.push([between(0, 2 * Math.PI), between(62, 100), between(7, 11)]);
    const m = instances(g, firs, places, (o, [a, r, s]) => {
      o.position.set(Math.cos(a) * r, -0.2, Math.sin(a) * r);
      o.rotation.y = -Math.PI / 2 - a;
      o.scale.setScalar(s);
    });
    m.castShadow = m.receiveShadow = false;
  }
  mergeStill(scene);

  // The targets: a soldier printed on board the shape the round is tested against, on a steel
  // stand.
  const body = TARGET_BODY, head = TARGET_HEAD, R = 0.07, outline = new THREE.Shape();
  outline.moveTo(-body.half, body.bottom);
  outline.lineTo(body.half, body.bottom);
  outline.lineTo(body.half, body.top - R);
  outline.quadraticCurveTo(body.half, body.top, body.half - R, body.top);
  outline.lineTo(head.half, head.bottom);
  outline.lineTo(head.half, head.top - R);
  outline.quadraticCurveTo(head.half, head.top, 0, head.top);
  outline.quadraticCurveTo(-head.half, head.top, -head.half, head.top - R);
  outline.lineTo(-head.half, head.bottom);
  outline.lineTo(R - body.half, body.top);
  outline.quadraticCurveTo(-body.half, body.top, -body.half, body.top - R);
  const board = new THREE.ExtrudeGeometry(outline, { depth: 0.016, bevelEnabled: false, curveSegments: 8 }).translate(0, 0, -0.008);
  const PW = body.half * 2, PH = head.top - body.bottom, place = board.attributes.position;
  for (let i = 0; i < place.count; i++) board.attributes.uv.setXY(i, place.getX(i) / PW + 0.5, (place.getY(i) - body.bottom) / PH);
  const figure = drawn(512, Math.round((512 * PH) / PW), (c, w, h) => {
    const X = (x) => (x / PW + 0.5) * w, Y = (y) => h - ((y - body.bottom) / PH) * h, k = w / PW;
    const fill = (style, points) => {
      c.fillStyle = style;
      c.beginPath();
      for (const [x, y] of points) c.lineTo(X(x), Y(y));
      c.fill();
    };
    const oval = (style, x, y, rx, ry) => {
      c.fillStyle = style;
      c.beginPath();
      c.ellipse(X(x), Y(y), rx * k, ry * k, 0, 0, 7);
      c.fill();
    };
    c.fillStyle = '#5a604a';
    c.fillRect(0, 0, w, h);
    // Cloth, with a camouflage of blots.
    for (let i = 0; i < 90; i++) oval(['#464c38', '#6c6f54', '#7c755c', '#3d4132'][i % 4], between(-0.25, 0.25), between(0.5, 1.5), between(0.015, 0.05), between(0.01, 0.03));
    // A vest with pouches, and a belt.
    fill('#2c2e28', [[-0.17, 0.82], [0.17, 0.82], [0.18, 1.3], [0.1, 1.43], [-0.1, 1.43], [-0.18, 1.3]]);
    fill('#383a32', [[-0.15, 1.12], [0.15, 1.12], [0.14, 1.3], [-0.14, 1.3]]);
    for (const x of [-0.11, 0, 0.11]) {
      fill('#44463b', [[x - 0.048, 0.86], [x + 0.048, 0.86], [x + 0.048, 1.06], [x - 0.048, 1.06]]);
      fill('#50523f', [[x - 0.05, 1.01], [x + 0.05, 1.01], [x + 0.05, 1.07], [x - 0.05, 1.07]]);
    }
    fill('#1f201c', [[-0.24, 0.73], [0.24, 0.73], [0.24, 0.79], [-0.24, 0.79]]);
    // A balaclava, a helmet and goggles.
    fill('#2b2c29', [[-0.11, 1.44], [0.11, 1.44], [0.11, 1.66], [-0.11, 1.66]]);
    fill('#59604a', [[-0.12, 1.64], [0.12, 1.64], [0.12, 1.8], [-0.12, 1.8]]);
    fill('#3b3f32', [[-0.12, 1.63], [0.12, 1.63], [0.12, 1.65], [-0.12, 1.65]]);
    oval('#14181a', 0, 1.595, 0.08, 0.03);
    oval('#7695a0', -0.025, 1.603, 0.032, 0.008);
    // Rings on the chest, and old holes patched with tape.
    c.strokeStyle = 'rgba(240,236,222,0.8)';
    c.lineWidth = 5;
    for (const r of [0.055, 0.12]) {
      c.beginPath();
      c.arc(X(0), Y(TARGET_HEIGHT), r * k, 0, 7);
      c.stroke();
    }
    for (let i = 0; i < 16; i++) oval(i % 3 ? '#b59a6c' : '#15130f', between(-0.2, 0.2), between(0.6, 1.4), 0.006, 0.006);
  });
  const printed = new THREE.MeshStandardMaterial({ map: figure, roughness: 0.85 }), edge = new THREE.MeshStandardMaterial({ color: 0xb08e5e, roughness: 0.9 }), rust = new THREE.MeshStandardMaterial({ color: 0x55504a, metalness: 0.6, roughness: 0.6 });
  const figures = [];
  function newFigure() {
    const base = new THREE.Group(), tips = new THREE.Group(), face = printed.clone();
    mesh(board, [face, edge], tips);
    for (const x of [-0.13, 0.13]) mesh(metreBox([x - 0.016, 0.04, -0.035], [x + 0.016, 1, -0.01]), rust, tips);
    mesh(metreBox([-0.3, 0, -0.07], [0.3, 0.05, 0.03]), rust, base);
    for (const x of [-0.27, 0.27]) mesh(metreBox([x - 0.025, 0, -0.3], [x + 0.025, 0.03, 0.3]), rust, base);
    mergeStill(tips);
    mergeStill(base);
    base.add(tips);
    scene.add(base);
    return { base, tips, face };
  }

  // The tutorial's lamp.
  const glow = glowPicture();
  const shine = (colour) => new THREE.SpriteMaterial({ map: glow, color: colour, blending: THREE.AdditiveBlending, depthWrite: false, toneMapped: false, fog: false });
  const lampBall = mesh(new THREE.SphereGeometry(0.16, 24, 16), new THREE.MeshBasicMaterial({ color: 0xffd9a0, toneMapped: false }), scene, { cast: false, receive: false });
  const lampGlow = new THREE.Sprite(shine(0xff8a1e));
  lampBall.add(lampGlow);

  // Holes, dust, cases and tracers.
  const holeMap = drawn(64, 64, (c, w) => {
    const g = c.createRadialGradient(w / 2, w / 2, 0, w / 2, w / 2, w / 2);
    for (const [at, tone] of [[0, 'rgba(8,7,6,1)'], [0.2, 'rgba(12,10,9,1)'], [0.27, 'rgba(150,142,128,0.95)'], [0.45, 'rgba(120,112,100,0.6)'], [1, 'rgba(90,84,76,0)']]) g.addColorStop(at, tone);
    c.fillStyle = g;
    c.fillRect(0, 0, w, w);
  });
  const hole = new THREE.PlaneGeometry(0.11, 0.11);
  const holes = Array.from({ length: 40 }, () => mesh(hole, overlay(holeMap, { polygonOffsetFactor: -6, polygonOffsetUnits: -6 }), scene, { cast: false }));
  const puffs = Array.from({ length: 14 }, () => {
    const s = new THREE.Sprite(new THREE.SpriteMaterial({ map: glow, color: 0xb5a890, transparent: true, depthWrite: false }));
    scene.add(s);
    return { s, age: 9 };
  });
  const CASES = 30, brass = new THREE.InstancedMesh(new THREE.CylinderGeometry(0.0055, 0.0055, 0.042, 8), new THREE.MeshStandardMaterial({ color: 0xd4a244, metalness: 0.9, roughness: 0.3 }), CASES);
  brass.castShadow = true;
  brass.frustumCulled = false;
  scene.add(brass);
  const cases = Array.from({ length: CASES }, () => ({ at: new THREE.Vector3(0, -9, 0), v: new THREE.Vector3(), turn: new THREE.Euler(), spin: 0, floor: 0 }));
  let nextPuff = 0, nextCase = 0;
  const beamShape = new THREE.CylinderGeometry(1, 1, 1, 6, 1, true);
  const beam = (colour) => mesh(beamShape, new THREE.MeshBasicMaterial({ color: colour, transparent: true, blending: THREE.AdditiveBlending, depthWrite: false, toneMapped: false, fog: false }), scene, { cast: false, receive: false });
  const tracerBeams = Array.from({ length: 4 }, () => beam(0xffc46b)), laserBeam = beam(0xff2a1c), UP = new THREE.Vector3(0, 1, 0), span = new THREE.Vector3();
  function layBeam(m, from, to, width, strength) {
    span.set(to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    const long = span.length();
    m.position.set((from[0] + to[0]) / 2, (from[1] + to[1]) / 2, (from[2] + to[2]) / 2);
    m.scale.set(width, long, width);
    m.quaternion.setFromUnitVectors(UP, span.divideScalar(long));
    m.material.opacity = strength;
  }

  // The gun is drawn over the yard whatever stands near, as a gun held against a wall would
  // otherwise poke through it.
  const gunAim = new THREE.Group(), gunTurn = new THREE.Group(), gun = createGun();
  gunAim.rotation.order = 'YXZ';
  gun.position.set(-GRIP[0], -GRIP[1], -GRIP[2]);
  gunTurn.add(gun);
  gunAim.add(gunTurn);
  hands.add(gunAim);
  const flashes = [[0.34, 0xff8a30], [0.15, 0xfff0c8]].map(([size, colour]) => {
    const s = new THREE.Sprite(shine(colour));
    s.position.set(0, 0, MUZZLE - 0.03);
    gun.add(s);
    return { s, size };
  });

  const camera = new THREE.PerspectiveCamera(), right = new THREE.Vector3(), up = new THREE.Vector3(), back = new THREE.Vector3(), along = new THREE.Vector3(), o = new THREE.Object3D();
  camera.matrixAutoUpdate = false;

  // (The shaders are made before the first picture, off the page's thread where the browser can, as made during it they
  // hold the page still for seconds.)
  figures.push(newFigure());
  await Promise.all([renderer.compileAsync(scene, camera), renderer.compileAsync(hands, camera)]);

  return {
    scene,
    dispose() {
      disposeScene(renderer, hands);
    },

    // A round has landed at `at` on a face with this `normal`.
    struck(at, normal) {
      const p = puffs[nextPuff++ % puffs.length];
      p.age = 0;
      p.s.position.set(...at.map((v, k) => v + normal[k] * 0.08));
    },
    // A case leaves the gun held at `from`, on the gun's unit axes, over ground at height `floor`.
    ejected(from, axes, floor) {
      const c = cases[nextCase++ % CASES];
      c.at.set(...from.map((v, k) => v + axes.right[k] * 0.03 - axes.back[k] * 0.47 + axes.up[k] * 0.01));
      c.v.set(...axes.right.map((v, k) => v * between(1.6, 2.4) + axes.up[k] * between(1, 1.7) + axes.back[k] * between(0, 0.6)));
      c.spin = between(15, 30);
      c.floor = floor + 0.006;
    },

    // `eye` is the eye the picture is drawn from: its place `at`, its unit axes `right`, `up` and
    // `back`, and the tangents `tanX` and `tanY` of half its field of view. `held` is { eye, yaw,
    // pitch } of the aim, with where the gun is held from the eye, `side` and `drop`, `tilt` up
    // about the grip, `slide` back and `sway` [x, y]. `flash` is how bright the muzzle is, 0 to
    // 1. `lights` are where to put the tutorial's lamp, and `laser`, if given, is a faint beam
    // { from, to }.
    draw({ eye, targets, marks, tracers, held, flash, time, dt, lights = [], laser = null }) {
      while (figures.length < targets.length) figures.push(newFigure());
      figures.forEach((f, i) => {
        const t = targets[i];
        f.base.visible = !!t;
        if (!t) return;
        f.base.position.set(t.x, t.y, t.z);
        f.base.rotation.y = t.yaw;
        f.tips.rotation.x = -t.fallen * 1.52;
        f.face.emissive.setScalar(Math.max(0, 1 - (time - t.hitAt) / 0.15) * 0.6);
      });
      lampBall.visible = lights.length > 0;
      if (lampBall.visible) {
        lampBall.position.set(...lights[0]);
        lampGlow.scale.setScalar(1.8 + 0.6 * Math.sin(time * 6));
      }

      holes.forEach((m, i) => {
        const mark = marks[i];
        m.visible = !!mark;
        if (!mark) return;
        m.position.set(...mark.at.map((v, k) => v + mark.normal[k] * 0.003));
        m.lookAt(...m.position.toArray().map((v, k) => v + mark.normal[k]));
        m.material.opacity = Math.min(1, (mark.lasts - mark.age) * 1.5);
      });
      for (const p of puffs) {
        p.age += dt;
        p.s.visible = p.age < 0.55;
        p.s.scale.setScalar(0.16 + p.age * 1.1);
        p.s.position.y += dt * 0.25;
        p.s.material.opacity = 0.55 * (1 - p.age / 0.55);
      }
      cases.forEach((c, i) => {
        if (c.v.lengthSq() > 0) {
          c.v.y -= 9.8 * dt;
          c.at.addScaledVector(c.v, dt);
          c.turn.x += c.spin * dt;
          c.turn.z += c.spin * 0.7 * dt;
          if (c.at.y < c.floor && c.v.y < 0) {
            c.at.y = c.floor;
            c.v.set(c.v.x * 0.35, -c.v.y * 0.3, c.v.z * 0.35);
            c.spin *= 0.5;
            if (c.v.lengthSq() < 0.05) {
              c.v.setScalar(0);
              c.turn.set(0, c.turn.x, Math.PI / 2, 'YXZ');
            }
          }
        }
        o.position.copy(c.at);
        o.rotation.copy(c.turn);
        o.updateMatrix();
        brass.setMatrixAt(i, o.matrix);
      });
      brass.instanceMatrix.needsUpdate = true;
      tracerBeams.forEach((m, i) => {
        const t = tracers[i];
        m.visible = !!t;
        if (t) layBeam(m, t.from, t.to, 0.008, 0.8 * (1 - t.age / t.lasts));
      });
      laserBeam.visible = !!laser;
      if (laser) layBeam(laserBeam, laser.from, laser.to, 0.004, 0.5);

      gunAim.position.set(...held.eye);
      gunAim.rotation.set(held.pitch, held.yaw, 0);
      gunTurn.position.set(held.side + GRIP[0] + held.sway[0], held.drop + GRIP[1] + held.sway[1], GRIP[2] + held.slide);
      gunTurn.rotation.x = held.tilt;
      hands.updateMatrixWorld();
      along.set(0, 0, -1).transformDirection(gunAim.matrixWorld);
      camera.position.set(...eye.at);
      gun.userData.placeDot(camera.position, along);
      for (const f of flashes) {
        f.s.visible = flash > 0;
        f.s.scale.setScalar(f.size * (0.6 + 0.4 * flash));
      }
      flashLight.position.set(0, 0, MUZZLE - 0.1).applyMatrix4(gun.matrixWorld);
      handFlash.position.copy(flashLight.position);
      flashLight.intensity = flash * 22;
      handFlash.intensity = flash * 0.7;

      camera.matrix.makeBasis(right.set(...eye.right), up.set(...eye.up), back.set(...eye.back)).setPosition(camera.position);
      camera.matrixWorldNeedsUpdate = true;
      camera.projectionMatrix.makePerspective(-eye.tanX * NEAR, eye.tanX * NEAR, eye.tanY * NEAR, -eye.tanY * NEAR, NEAR, 600);
      camera.projectionMatrixInverse.copy(camera.projectionMatrix).invert();
      renderer.toneMappingExposure = 0.9;
      renderer.autoClear = false;
      renderer.clear();
      renderer.render(scene, camera);
      renderer.clearDepth();
      renderer.render(hands, camera);
      renderer.autoClear = true;
    },
  };
}
