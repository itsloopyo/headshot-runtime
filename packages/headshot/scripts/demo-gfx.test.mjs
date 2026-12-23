// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// What keeps the demos' scenes cheap to draw (demo/gfx.js), with three.js itself.
//
//     node --test scripts/demo-gfx.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import * as THREE from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';

globalThis.matchMedia = () => ({ matches: false });
const { loader, mergeStill, mesh } = await import('../demo/gfx.js');

const meshes = (root) => {
  const all = [];
  root.traverse((o) => o.isMesh && all.push(o));
  return all;
};
const box = (root) => {
  root.updateMatrixWorld(true);
  return new THREE.Box3().setFromObject(root, true);
};
const near = (a, b) => assert.ok(a.min.distanceTo(b.min) < 1e-5 && a.max.distanceTo(b.max) < 1e-5, JSON.stringify([a, b]));

test('what stands still is one mesh for each material, where it was', () => {
  const root = new THREE.Group(), steel = new THREE.MeshStandardMaterial(), wood = new THREE.MeshStandardMaterial();
  root.position.set(5, 1, -2);
  root.rotation.y = 0.7;
  for (let i = 0; i < 3; i++) {
    const group = new THREE.Group();
    group.position.set(i, 0, 0);
    group.rotation.x = i;
    group.scale.set(1, 2, 1);
    root.add(group);
    const m = mesh(new THREE.BoxGeometry(1, 0.1, 0.4), steel, group);
    // (One hung from another, of another material.)
    mesh(new THREE.BoxGeometry(0.2, 0.2, 0.2), wood, m).position.set(0, 3, 0);
  }
  const before = box(root);
  mergeStill(root);
  assert.equal(meshes(root).length, 2);
  near(box(root), before);
});

test('what moves, what is see-through, and what casts shadows otherwise stay apart', () => {
  const root = new THREE.Group(), steel = new THREE.MeshStandardMaterial(), glass = new THREE.MeshStandardMaterial({ transparent: true });
  const wheel = new THREE.Group();
  root.add(wheel);
  mesh(new THREE.BoxGeometry(), steel, wheel);
  for (let i = 0; i < 2; i++) {
    mesh(new THREE.BoxGeometry(), steel, root);
    mesh(new THREE.BoxGeometry(), glass, root);
  }
  mesh(new THREE.BoxGeometry(), steel, root, { cast: false });
  mergeStill(root, [wheel]);
  assert.equal(wheel.children.length, 1);
  assert.equal(meshes(root).length, 5);
});

test("a model's packed numbers come out at their own size", () => {
  const root = new THREE.Group(), steel = new THREE.MeshStandardMaterial();
  for (const x of [0, 10]) {
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.BufferAttribute(new Int16Array([-32767, 0, 0, 32767, 0, 0, 0, 32767, 0]), 3, true));
    mesh(g, steel, root).position.x = x;
  }
  mergeStill(root);
  near(box(root), new THREE.Box3(new THREE.Vector3(-1, 0, 0), new THREE.Vector3(11, 1, 0)));
});

// (It had the whole yard drawn twice a frame, for the covers of the lamps.)
test('no model brings glass that has the scene drawn a second time', async (t) => {
  const scene = new THREE.Group();
  mesh(new THREE.BoxGeometry(), new THREE.MeshPhysicalMaterial({ transmission: 1, transparent: true }), scene);
  t.mock.method(GLTFLoader.prototype, 'loadAsync', async () => ({ scene }));
  const lamp = await loader({}, 'shooter').model('lamp');
  assert.deepEqual(meshes(lamp).map((m) => m.material.transmission), [0]);
});
