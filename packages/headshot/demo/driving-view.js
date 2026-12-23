// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Draws the mountain the driving demo goes round (driving-world.js): the ground, the lake, the
// firs, the road and what stands beside it, in the last of the sun.

import * as THREE from 'three';
import { HANDHELD, drawn, firMaterial, loader, mesh, metreBox, seeded, skyDirection } from './gfx.js';
import { groundAt, LAKE, ROAD, ROAD_WIDTH, SAMPLES, SHELF, byRoad, sampleNear } from './driving-world.js';

// The sky's sun is about on the peaks, so the light comes from a little above it.
export const SUN = skyDirection(0.6382, 0.46).add(new THREE.Vector3(0, 0.2, 0)).normalize();
export const SUNLIGHT = 0xffd3a0;

// How far out from the road each ring of the ground is, + away from the lake. The rings are close
// together by the road.
const RINGS = (() => {
  const out = [0, 3, 4, SHELF, 6.2, 7.5, 9, 11, 13.5];
  for (let r = 17, step = 4; r < 3200; r += step, step *= 1.085) out.push(r);
  return [...out.slice(1).filter((r) => r < 400).map((r) => -r).reverse(), ...out];
})();

function groundMesh(maps) {
  const ACROSS = RINGS.length, ROUND = SAMPLES / 2, place = new Float32Array(ACROSS * ROUND * 3), verge = new Float32Array(ACROSS * ROUND), index = [];
  for (let i = 0, n = 0; i < ROUND; i++) {
    const [x, , z] = ROAD.points[i * 2], far = Math.hypot(x, z);
    for (let k = 0; k < ACROSS; k++, n++) {
      // (On the line out from the middle of the lake, so that no two lines cross. The innermost
      // rings close up short of the middle, under the water.)
      const out = Math.max(far + RINGS[k], 4 + k * 0.5) / far, px = x * out, pz = z * out, off = byRoad(px, pz, sampleNear(px, pz), 70).far;
      // (Sunk a little under the road, which is laid over it.)
      place.set([px, groundAt(px, pz) - (off < ROAD_WIDTH / 2 ? 0.08 : 0), pz], n * 3);
      verge[n] = off < SHELF + 1.2 ? 1 : 0;
      if (k < ACROSS - 1) {
        const a = n, b = n + 1, c = ((i + 1) % ROUND) * ACROSS + k, d = c + 1;
        index.push(a, b, c, b, d, c);
      }
    }
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute('position', new THREE.BufferAttribute(place, 3));
  g.setAttribute('verge', new THREE.BufferAttribute(verge, 1));
  g.setIndex(index);
  g.computeVertexNormals();

  // Grass where it is flat enough, rock where it is steep and snow on the heights. The rock is
  // laid on from three sides, as a picture laid from above would smear down a cliff.
  const m = new THREE.MeshStandardMaterial({ roughness: 0.95, metalness: 0 });
  m.userData.textures = Object.values(maps);
  m.onBeforeCompile = (shader) => {
    for (const [name, value] of Object.entries(maps)) shader.uniforms[name] = { value };
    shader.vertexShader = shader.vertexShader
      .replace('#include <common>', '#include <common>\nattribute float verge;\nvarying float vVerge;\nvarying vec3 vAt, vFace;')
      .replace('#include <begin_vertex>', '#include <begin_vertex>\nvVerge = verge;\nvAt = position;\nvFace = normal;');
    shader.fragmentShader = shader.fragmentShader
      .replace('#include <common>', `#include <common>
        uniform sampler2D grass, grassBumps, meadow, rock, rockBumps, snow;
        varying float vVerge;
        varying vec3 vAt, vFace;
        vec3 sides;
        // (A picture that adds nothing here is not read, as a small graphics card has no time for fifteen to a
        // pixel. What is read inside a branch is told how fast the ground goes by, as it cannot work that out.)
        vec3 goesX, goesY;
        vec3 onSides(sampler2D t, float size) {
          vec3 sum = vec3(0.0);
          if (sides.x > 0.01) sum += textureGrad(t, vAt.zy / size, goesX.zy / size, goesY.zy / size).rgb * sides.x;
          if (sides.y > 0.01) sum += textureGrad(t, vAt.xz / size, goesX.xz / size, goesY.xz / size).rgb * sides.y;
          if (sides.z > 0.01) sum += textureGrad(t, vAt.xy / size, goesX.xy / size, goesY.xy / size).rgb * sides.z;
          return sum;
        }
        float rocky, away;`)
      .replace('#include <map_fragment>', `
        vec3 face = normalize(vFace);
        sides = pow(abs(face), vec3(4.0));
        sides /= sides.x + sides.y + sides.z;
        goesX = dFdx(vAt);
        goesY = dFdy(vAt);
        away = length(vAt - cameraPosition);
        float steep = 1.0 - face.y;
        vec3 wide = texture2D(meadow, vAt.xz / 64.0).rgb, stone = vec3(0.35);
        // (Flatter than this, and lower, there is neither rock nor snow whatever the pictures hold.)
        if (steep > 0.1 || vAt.y > 90.0) stone = mix(onSides(rock, 9.0), onSides(rock, 70.0), 0.35 + 0.4 * smoothstep(60.0, 500.0, away));
        vec3 turf = mix(texture2D(grass, vAt.xz / 3.1).rgb, wide, 0.3 + 0.6 * smoothstep(15.0, 160.0, away)) * (0.75 + 1.1 * texture2D(meadow, vAt.zx / 310.0).g);
        turf = mix(vec3(dot(turf, vec3(0.33))), turf, 0.8) * vec3(1.0, 1.42, 0.62);
        stone = mix(vec3(dot(stone, vec3(0.33))), stone, 0.5) * 0.92;
        rocky = smoothstep(0.27, 0.4, steep + (stone.r - 0.35) * 0.25);
        rocky = max(rocky, smoothstep(210.0, 330.0, vAt.y + wide.g * 120.0) * 0.85);
        vec3 ground = mix(turf, stone, rocky);
        float white = smoothstep(250.0, 360.0, vAt.y + stone.r * 90.0) * smoothstep(0.68, 0.42, steep + (stone.r - 0.35) * 0.4);
        if (white > 0.0) ground = mix(ground, textureGrad(snow, vAt.xz / 12.0, goesX.xz / 12.0, goesY.xz / 12.0).rgb * vec3(0.95, 0.97, 1.0), white);
        float bare = smoothstep(0.35, 0.8, vVerge + (wide.g - 0.4) * 0.5);
        if (bare > 0.0) ground = mix(ground, textureGrad(rock, vAt.xz / 2.2, goesX.xz / 2.2, goesY.xz / 2.2).rgb * vec3(1.05, 0.98, 0.88), bare);
        ground *= mix(0.55, 1.0, smoothstep(0.0, 2.5, vAt.y));
        diffuseColor.rgb *= ground;
        rocky *= 1.0 - white;`)
      .replace('#include <normal_fragment_maps>', `
        vec3 bent = vec3(0.0);
        float bumpy = smoothstep(700.0, 40.0, away);
        if (bumpy > 0.0) {
          if (rocky > 0.0) {
            if (sides.x > 0.01) bent.zy += (textureGrad(rockBumps, vAt.zy / 9.0, goesX.zy / 9.0, goesY.zy / 9.0).xy * 2.0 - 1.0) * sides.x;
            if (sides.y > 0.01) bent.xz += (textureGrad(rockBumps, vAt.xz / 9.0, goesX.xz / 9.0, goesY.xz / 9.0).xy * 2.0 - 1.0) * sides.y;
            if (sides.z > 0.01) bent.xy += (textureGrad(rockBumps, vAt.xy / 9.0, goesX.xy / 9.0, goesY.xy / 9.0).xy * 2.0 - 1.0) * sides.z;
            bent *= 0.85 * rocky;
          }
          if (rocky < 1.0) bent.xz += (textureGrad(grassBumps, vAt.xz / 3.1, goesX.xz / 3.1, goesY.xz / 3.1).xy * 2.0 - 1.0) * 0.7 * (1.0 - rocky);
          bent *= bumpy;
        }
        normal = normalize((viewMatrix * vec4(normalize(face + bent), 0.0)).xyz);`);
  };
  const ground = mesh(g, m, null, { cast: false });
  // (After the firs and the road, so that what they hide of it is not shaded.)
  ground.renderOrder = 1;
  return ground;
}

// A strip along the road through `profile`, [off, up] pairs from left to right (or from the top
// down), with its pictures `across` and `along` metres to a turn.
function strip(profile, across, along, from = 0, count = SAMPLES) {
  const place = [], uv = [], index = [], N = profile.length;
  // (The length is made a whole number of turns, so that the picture meets itself at the line.)
  const turns = count === SAMPLES ? Math.round(ROAD.length / along) / SAMPLES : ROAD.step / along;
  for (let i = 0; i <= count; i++) {
    const s = (from + i) % SAMPLES, p = ROAD.points[s], [ax, az] = ROAD.ahead[s];
    let wide = 0;
    profile.forEach(([off, up], k) => {
      if (k) wide += Math.hypot(off - profile[k - 1][0], up - profile[k - 1][1]);
      place.push(p[0] - az * off, p[1] + up, p[2] + ax * off);
      uv.push(wide / across, i * turns);
    });
    if (i < count) {
      for (let k = 0; k < N - 1; k++) {
        const a = i * N + k;
        index.push(a, a + 1, a + N, a + 1, a + N + 1, a + N);
      }
    }
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute('position', new THREE.Float32BufferAttribute(place, 3));
  g.setAttribute('uv', new THREE.Float32BufferAttribute(uv, 2));
  g.setIndex(index);
  g.computeVertexNormals();
  return g;
}

export async function createMountain(renderer) {
  const scene = new THREE.Scene(), load = loader(renderer, 'driving');
  const raw = (name, part) => load.texture(`${name}_${part}.webp`, { colour: part === 'diff' });
  const [asphalt, trees, grass, grassBumps, meadow, rock, rockBumps, snow] = await Promise.all([
    load.surface('asphalt_02', 3.7),
    load.texture('trees.webp', { colour: true, repeat: false }),
    raw('leafy_grass', 'diff'),
    raw('leafy_grass', 'nor'),
    raw('aerial_grass_rock', 'diff'),
    raw('rock_face_03', 'diff'),
    raw('rock_face_03', 'nor'),
    raw('snow_02', 'diff'),
    load.sky(scene),
  ]);
  scene.environmentIntensity = 0.8;
  scene.fog = new THREE.FogExp2(0xb4bccb, 0.00036);
  const sun = new THREE.DirectionalLight(SUNLIGHT, 5);
  sun.castShadow = true;
  sun.shadow.mapSize.setScalar(HANDHELD ? 1024 : 2048);
  Object.assign(sun.shadow.camera, { left: -55, right: 55, top: 55, bottom: -55, near: 10, far: 420 });
  sun.shadow.autoUpdate = false;
  sun.shadow.normalBias = 0.12;
  sun.shadow.bias = -0.0005;
  scene.add(sun, sun.target);

  scene.add(groundMesh({ grass, grassBumps, meadow, rock, rockBumps, snow }));
  const random = seeded(23), between = (a, b) => a + (b - a) * random();

  // The lake, its ripples made of waves that each fit the picture a whole number of times.
  const R = 128, waves = Array.from({ length: 26 }, () => [Math.round(between(-9, 9)), Math.round(between(1, 9)), between(0, 7)]), ripples = new Uint8Array(R * R * 4);
  for (let i = 0; i < R * R; i++) {
    let dx = 0, dy = 0;
    for (const [a, b, c] of waves) {
      const s = Math.cos(((a * (i % R) + b * Math.floor(i / R)) / R) * 2 * Math.PI + c) / Math.hypot(a, b);
      dx += a * s;
      dy += b * s;
    }
    ripples.set([128 + dx * 9, 128 + dy * 9, 250, 255], i * 4);
  }
  const water = new THREE.DataTexture(ripples, R, R);
  water.wrapS = water.wrapT = THREE.RepeatWrapping;
  water.magFilter = THREE.LinearFilter;
  water.minFilter = THREE.LinearMipmapLinearFilter;
  water.generateMipmaps = true;
  water.repeat.setScalar(70);
  water.anisotropy = 8;
  water.needsUpdate = true;
  const lake = mesh(new THREE.CircleGeometry(420, 64).rotateX(-Math.PI / 2), new THREE.MeshStandardMaterial({ color: 0x12303a, roughness: 0.12, metalness: 0.1, normalMap: water, normalScale: new THREE.Vector2(0.35, 0.35) }), scene, { cast: false, receive: false });
  lake.position.y = LAKE;

  // The road and its lines.
  const W = ROAD_WIDTH / 2, flat = (a, b, up) => [[a, up], [b, up]];
  asphalt.map.repeat.setScalar(1);
  for (const t of [asphalt.normalMap, asphalt.roughnessMap]) t.repeat.setScalar(1);
  asphalt.color.setScalar(0.8);
  mesh(strip([[-W - 0.15, -0.06], [-W, 0.02], [0, 0.03], [W, 0.02], [W + 0.15, -0.06]], 3.7, 3.7), asphalt, scene, { cast: false });
  const worn = (dashes) =>
    drawn(32, 1024, (c, w, h) => {
      c.fillStyle = '#e9e4d6';
      c.fillRect(0, 0, w, h * dashes);
      c.globalCompositeOperation = 'destination-out';
      for (let i = 0; i < 700; i++) {
        c.fillStyle = `rgba(0,0,0,${between(0.1, 0.9)})`;
        c.fillRect(between(-2, w), between(0, h), between(1, 5), between(1, 10));
      }
    }, { repeat: true });
  const line = (map) => new THREE.MeshStandardMaterial({ map, transparent: true, depthWrite: false, roughness: 0.7, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2 });
  const solid = line(worn(1)), dashed = line(worn(0.4));
  mesh(strip(flat(-0.07, 0.07, 0.036), 0.14, 9), dashed, scene, { cast: false });
  for (const s of [-1, 1]) mesh(strip(flat(s * (W - 0.28) - 0.06, s * (W - 0.28) + 0.06, 0.03), 0.12, 9), solid, scene, { cast: false });
  const chequer = drawn(256, 64, (c, w, h) => {
    for (let i = 0; i < 16; i++) for (let j = 0; j < 4; j++) {
      c.fillStyle = (i + j) % 2 ? '#f0ece0' : '#191817';
      c.fillRect(i * 16, j * 16, 16, 16);
    }
  }, { repeat: true });
  mesh(strip(flat(-W + 0.4, W - 0.4, 0.04), ROAD_WIDTH - 0.8, ROAD.step), line(chequer), scene, { cast: false }).geometry.setDrawRange(0, 6);

  // The rail on the lake's side, and its posts.
  const steel = new THREE.MeshStandardMaterial({ color: 0xa8aaa8, metalness: 0.75, roughness: 0.45, side: THREE.DoubleSide }), RAIL = -(SHELF - 0.35);
  mesh(strip([[RAIL, 0.76], [RAIL + 0.05, 0.71], [RAIL + 0.05, 0.66], [RAIL - 0.02, 0.6], [RAIL + 0.05, 0.54], [RAIL + 0.05, 0.49], [RAIL, 0.44]], 1, 4), steel, scene);
  const o = new THREE.Object3D();
  function beside(geometry, material, samples, off, up = 0, facing = 0) {
    const m = new THREE.InstancedMesh(geometry, material, samples.length);
    samples.forEach((s, i) => {
      const p = ROAD.points[s], [ax, az] = ROAD.ahead[s], at = typeof off === 'function' ? off(s) : off;
      o.position.set(p[0] - az * at, p[1] + up, p[2] + ax * at);
      o.rotation.set(0, -Math.atan2(az, ax) - Math.PI / 2 + facing, 0);
      o.updateMatrix();
      m.setMatrixAt(i, o.matrix);
    });
    m.castShadow = m.receiveShadow = true;
    scene.add(m);
  }
  const every = (n, when = () => true) => Array.from({ length: Math.floor(SAMPLES / n) }, (_, i) => i * n).filter(when);
  beside(metreBox([-0.06, -0.6, -0.04], [0.06, 0.74, 0.04]), steel, every(2), RAIL - 0.1);
  // White posts with a red reflector on the other side, and chevrons round the outside of bends.
  const post = drawn(32, 128, (c, w, h) => {
    c.fillStyle = '#ecebe4';
    c.fillRect(0, 0, w, h);
    c.fillStyle = '#191919';
    c.fillRect(0, h * 0.12, w, h * 0.24);
    c.fillStyle = '#e8541e';
    c.fillRect(w * 0.3, h * 0.16, w * 0.4, h * 0.16);
  });
  beside(new THREE.BoxGeometry(0.12, 1.1, 0.07).translate(0, 0.5, 0), new THREE.MeshStandardMaterial({ map: post, roughness: 0.6 }), every(16), W + 1.1);
  const chevron = (way) =>
    new THREE.MeshStandardMaterial({
      roughness: 0.5,
      map: drawn(128, 128, (c, w) => {
        c.fillStyle = '#f2f0ea';
        c.fillRect(0, 0, w, w);
        c.fillStyle = '#c3201c';
        c.translate(w / 2, 0);
        c.scale(way, 1);
        c.beginPath();
        for (const [x, y] of [[-40, 8], [0, 8], [40, 64], [0, 120], [-40, 120], [0, 64]]) c.lineTo(x, y);
        c.fill();
      }),
    });
  for (const way of [-1, 1]) {
    // (The road bends left where `bend` is above 0.)
    const there = every(7, (s) => ROAD.bend[s] * -way > 1 / 62), off = way < 0 ? SHELF - 0.1 : RAIL - 0.35;
    beside(metreBox([-0.35, 0.95, -0.02], [0.35, 1.65, 0.02]).copy(new THREE.BoxGeometry(0.7, 0.7, 0.03).translate(0, 1.35, 0)), chevron(way), there, off, 0, way * -0.25);
    beside(metreBox([-0.03, -0.8, -0.07], [0.03, 1.6, -0.02]), steel, there, off, 0, way * -0.25);
  }
  // The gantry over the line.
  const banner = drawn(1024, 128, (c, w, h) => {
    c.fillStyle = '#16181a';
    c.fillRect(0, 0, w, h);
    c.fillStyle = '#f0a63a';
    c.fillRect(0, h - 12, w, 12);
    c.fillStyle = '#f4efe4';
    c.font = '700 84px system-ui, sans-serif';
    c.textAlign = 'center';
    c.fillText('HEADSHOT', w / 2, h * 0.72);
  });
  const dark = new THREE.MeshStandardMaterial({ color: 0x2b2d2f, metalness: 0.5, roughness: 0.5 });
  beside(new THREE.BoxGeometry(SHELF * 2 + 0.6, 1.15, 0.12), new THREE.MeshStandardMaterial({ map: banner, roughness: 0.8 }), [0], 0, 5.4);
  for (const s of [-1, 1]) beside(metreBox([-0.11, -1.5, -0.11], [0.11, 6, 0.11]), dark, [0], s * (SHELF + 0.2));

  // The firs, two pictures crossed, in sectors round the lake so that those out of view are not
  // drawn.
  const bark = firMaterial(trees, 0xc2ccb8);
  const SECTORS = 16, KINDS = 4, stands = Array.from({ length: SECTORS * KINDS }, () => []);
  for (let left = HANDHELD ? 5000 : 15000, tries = 0; left > 0 && tries < 200000; tries++) {
    const s = Math.floor(random() * SAMPLES), p = ROAD.points[s], far = Math.hypot(p[0], p[2]), off = (random() < 0.45 ? -1 : 1) * (SHELF + 3 + 520 * random() ** 2.2), out = (far + off) / far;
    if (far + off < 60) continue;
    const x = p[0] * out, z = p[2] * out, y = groundAt(x, z);
    if (y < 2.5 || y > between(170, 260) || byRoad(x, z, sampleNear(x, z), 70).far < SHELF + 2.5) continue;
    // (None on a cliff, and they stand in woods with meadows between.)
    if (Math.hypot(groundAt(x + 1.5, z) - y, groundAt(x, z + 1.5) - y) > 1.7) continue;
    const wood = Math.sin(x / 47 + 1.3 * Math.sin(z / 61)) + Math.sin(z / 39 + 1.1 * Math.sin(x / 53));
    if (wood < between(-0.9, 0.5)) continue;
    const kind = Math.floor(random() * KINDS), tall = kind < 2 ? between(9, 17) : between(4, 8);
    stands[Math.floor((Math.atan2(z, x) / (2 * Math.PI) + 0.5) * SECTORS) % SECTORS * KINDS + kind].push([x, y - 0.25, z, tall / 2]);
    left--;
  }
  const tone = new THREE.Color();
  for (let kind = 0; kind < KINDS; kind++) {
    const place = [], uv = [], normal = [], index = [];
    for (let k = 0; k < 2; k++) {
      for (const [x, y] of [[-0.5, 0], [0.5, 0], [0.5, 2], [-0.5, 2]]) {
        place.push(k ? 0 : x, y, k ? x : 0);
        uv.push((x + 0.5 + kind) / KINDS, y / 2);
        // (Lit as a cone is, not as the flat picture is.)
        normal.push(k ? 0 : x, 0.8, k ? x : 0);
      }
      index.push(...[0, 1, 2, 0, 2, 3].map((v) => v + k * 4));
    }
    const fir = new THREE.BufferGeometry();
    fir.setAttribute('position', new THREE.Float32BufferAttribute(place, 3));
    fir.setAttribute('normal', new THREE.Float32BufferAttribute(normal, 3));
    fir.setAttribute('uv', new THREE.Float32BufferAttribute(uv, 2));
    fir.setIndex(index);
    for (let s = 0; s < SECTORS; s++) {
      const list = stands[s * KINDS + kind];
      if (!list.length) continue;
      const m = new THREE.InstancedMesh(fir, bark, list.length);
      list.forEach(([x, y, z, size], i) => {
        o.position.set(x, y, z);
        o.rotation.set(0, between(0, 3), 0);
        o.scale.set(size * between(0.85, 1.15), size, size * between(0.85, 1.15));
        o.updateMatrix();
        m.setMatrixAt(i, o.matrix);
        m.setColorAt(i, tone.setHSL(between(0.1, 0.2), between(0, 0.25), between(0.6, 0.95)));
      });
      m.castShadow = true;
      scene.add(m);
    }
  }

  const texel = 110 / sun.shadow.mapSize.x, across = new THREE.Vector3(0, 1, 0).cross(SUN).normalize(), upward = SUN.clone().cross(across), middle = new THREE.Vector3(Infinity), wanted = new THREE.Vector3();
  return {
    scene,
    // Moves the shadows to be round `at`, looking along `ahead`, and the water on to `time`. (Nothing
    // that casts a shadow moves, so they are drawn again only once they are some way off the middle. They
    // move by whole texels, so that their edges do not crawl.)
    follow(at, ahead, time) {
      water.offset.set(time * 0.012, time * 0.02);
      const t = wanted.copy(at).addScaledVector(ahead, 38);
      if (t.distanceTo(middle) < 2) return;
      middle.copy(t);
      for (const axis of [across, upward]) t.addScaledVector(axis, -(t.dot(axis) % texel));
      sun.target.position.copy(t);
      sun.position.copy(t).addScaledVector(SUN, 220);
      sun.shadow.needsUpdate = true;
    },
  };
}
