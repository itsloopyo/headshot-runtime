// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// What the demos share of three.js: the renderer, loading what is in assets/, and a few shapes.

import * as THREE from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { HDRLoader } from 'three/addons/loaders/HDRLoader.js';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import { Quality, shareOf, STEPS } from './quality.js';

// A phone or a tablet: less memory and a slower card, so smaller shadow maps and fewer pixels.
export const HANDHELD = matchMedia('(pointer: coarse)').matches;

export function createRenderer(canvas) {
  // (Asked for here first, as three.js's own error does not say what the page needs.)
  // (desynchronized: in Chrome on Windows a frame was on a 60 Hz screen 17 ms after it was begun, against 34 or 50 without.
  // Timed nowhere else, and Chrome says it may tear on ChromeOS, so it is asked for on Windows only.)
  const context = canvas.getContext('webgl2', { antialias: true, alpha: false, powerPreference: 'high-performance', desynchronized: /Windows/.test(navigator.userAgent) });
  if (!context) throw new Error('This demo draws with WebGL 2, and the browser gave it none');
  const renderer = new THREE.WebGLRenderer({ canvas, context, antialias: true });
  renderer.shadowMap.enabled = true;
  renderer.toneMapping = THREE.AgXToneMapping;

  // Each demo starts at the screen's own pixels, up to a limit, and a machine that cannot keep up draws less (quality.js).
  const LIMIT = HANDHELD ? 1.5 : 2, quality = (renderer.quality = new Quality());
  // The pictures laid on surfaces looked along, which `plain` has read less finely.
  const sharp = Math.min(8, renderer.capabilities.getMaxAnisotropy()), fine = new Set();
  const sharpness = () => (STEPS[quality.step].plain ? Math.min(2, sharp) : sharp);
  renderer.readFinely = (texture) => {
    texture.anisotropy = sharpness();
    fine.add(texture);
    texture.addEventListener('dispose', () => fine.delete(texture));
  };
  function stepped() {
    const anisotropic = context.getExtension('EXT_texture_filter_anisotropic'), to = sharpness();
    for (const texture of fine) {
      if (texture.anisotropy === to) continue;
      texture.anisotropy = to;
      // (Said to the graphics here, as three.js would send the whole picture again to change it.)
      const there = renderer.properties.get(texture).__webglTexture;
      if (!there) continue;
      renderer.state.bindTexture(context.TEXTURE_2D, there);
      context.texParameterf(context.TEXTURE_2D, anisotropic.TEXTURE_MAX_ANISOTROPY_EXT, to);
    }
  }
  renderer.begin = (step) => {
    quality.begin(step);
    stepped();
  };
  renderer.again = () => {
    quality.again();
    stepped();
  };
  // Whether the graphics card is still on the frame before the last. A browser may take frames faster than a slow card
  // draws them, and each one waiting puts the picture further behind the head. `sent` is said after each frame.
  const ahead = [];
  renderer.behind = () => {
    while (ahead.length && context.getSyncParameter(ahead[0], context.SYNC_STATUS) === context.SIGNALED) context.deleteSync(ahead.shift());
    return ahead.length > 1;
  };
  renderer.sent = () => {
    ahead.push(context.fenceSync(context.SYNC_GPU_COMMANDS_COMPLETE, 0));
    context.flush();
  };
  // Fits the picture to the canvas on the page. `gone` is how long the last frame took, or null for one not to go
  // by. False where there is nothing to draw on.
  const size = new THREE.Vector2();
  renderer.fit = (gone) => {
    if (gone !== null && quality.took(gone)) stepped();
    const w = canvas.clientWidth, h = canvas.clientHeight, full = Math.min(devicePixelRatio, LIMIT);
    if (!w || !h) return false;
    const ratio = full * shareOf(STEPS[quality.step].pixels, w * h * full * full);
    renderer.getSize(size);
    if (renderer.getPixelRatio() !== ratio) renderer.setPixelRatio(ratio);
    if (size.x !== w || size.y !== h) renderer.setSize(w, h, false);
    return true;
  };
  return renderer;
}

// Lets go of all a scene holds on the graphics card.
export function disposeScene(renderer, scene) {
  const gone = new Set();
  const drop = (thing) => {
    if (!thing || gone.has(thing)) return;
    gone.add(thing);
    thing.dispose();
  };
  scene.traverse((o) => {
    drop(o.geometry);
    if (o.isInstancedMesh) drop(o);
    if (o.isLight && o.shadow) drop(o.shadow);
    for (const m of [o.material, o.customDepthMaterial].flat()) {
      if (!m) continue;
      for (const v of [...Object.values(m), ...Object.values(m.uniforms ?? {}).map((u) => u.value), ...(m.userData.textures ?? [])]) if (v?.isTexture) drop(v);
      drop(m);
    }
  });
  if (scene.background?.isTexture) drop(scene.background);
  drop(scene.userData.light);
  renderer.renderLists.dispose();
}

// The loading of one demo: `folder` is its own under assets/.
export function loader(renderer, folder) {
  const base = new URL(`./assets/${folder}/`, import.meta.url).href;
  const textures = new THREE.TextureLoader().setPath(base), models = new GLTFLoader().setPath(base);

  async function texture(file, { colour = false, repeat = true } = {}) {
    // (A picture that does not load gives three.js an event, which says nothing.)
    const t = await textures.loadAsync(file).catch((cause) => {
      throw new Error(`${folder}/${file} did not load`, { cause });
    });
    if (colour) t.colorSpace = THREE.SRGBColorSpace;
    if (repeat) t.wrapS = t.wrapT = THREE.RepeatWrapping;
    renderer.readFinely(t);
    return t;
  }

  return {
    texture,

    // A surface photographed for Poly Haven: its colour, its bumps, and its shade, roughness and
    // metal, which come in one picture. `metres` is how far the picture goes across.
    async surface(name, metres = 1, more = {}) {
      const maps = await Promise.all([texture(`${name}_diff.webp`, { colour: true }), texture(`${name}_nor.webp`), texture(`${name}_arm.webp`)]);
      for (const t of maps) t.repeat.setScalar(1 / metres);
      const [map, normalMap, arm] = maps;
      return new THREE.MeshStandardMaterial({ map, normalMap, aoMap: arm, roughnessMap: arm, metalnessMap: arm, roughness: 1, metalness: 1, ...more });
    },

    // A model, moved so that it stands on the ground at its middle, with its `size`.
    async model(name) {
      const { scene } = await models.loadAsync(`${name}.glb`);
      const root = new THREE.Group(), bounds = new THREE.Box3().setFromObject(scene), middle = bounds.getCenter(new THREE.Vector3());
      scene.position.sub(new THREE.Vector3(middle.x, bounds.min.y, middle.z));
      root.add(scene);
      root.userData.size = bounds.getSize(new THREE.Vector3());
      root.traverse((o) => {
        if (!o.isMesh) return;
        o.castShadow = o.receiveShadow = true;
        // (Glass that bends what is behind it has three.js draw the whole scene a second time for it, every frame. It is
        // only see-through here.)
        if (o.material.transmission) o.material.transmission = 0;
      });
      return root;
    },

    // The sky: what is seen, which it gives, and its light. (What is seen is on a ball round the eye, as
    // three.js would make a cube of a background, which takes eight times the picture's memory.)
    async sky(scene) {
      const [seen, light] = await Promise.all([texture('sky.webp', { colour: true, repeat: false }), new HDRLoader().setPath(base).loadAsync('light.hdr')]);
      light.mapping = THREE.EquirectangularReflectionMapping;
      seen.generateMipmaps = false;
      seen.minFilter = THREE.LinearFilter;
      const pmrem = new THREE.PMREMGenerator(renderer);
      scene.userData.light = pmrem.fromEquirectangular(light);
      scene.environment = scene.userData.light.texture;
      const ball = mesh(new THREE.SphereGeometry(100, 64, 32).scale(1, 1, -1), new THREE.MeshBasicMaterial({ map: seen, side: THREE.DoubleSide, depthWrite: false, fog: false, toneMapped: false }), scene, { cast: false, receive: false });
      // (Drawn after all that is solid, as if it were as far off as can be, so that none of it is drawn and then covered.)
      ball.material.onBeforeCompile = (shader) => {
        shader.vertexShader = shader.vertexShader.replace('#include <project_vertex>', '#include <project_vertex>\ngl_Position.z = gl_Position.w;');
      };
      ball.renderOrder = 2;
      ball.frustumCulled = false;
      ball.onBeforeRender = (_renderer, _scene, camera) => ball.matrixWorld.copyPosition(camera.matrixWorld);
      light.dispose();
      pmrem.dispose();
      return ball;
    },
  };
}

// The direction of a point in a sky picture, `u` across and `v` down.
export function skyDirection(u, v) {
  const a = (u - 0.5) * 2 * Math.PI, up = (0.5 - v) * Math.PI;
  return new THREE.Vector3(Math.cos(a) * Math.cos(up), Math.sin(up), Math.sin(a) * Math.cos(up));
}

// A box from `min` to `max` whose pictures are laid on in metres, so that they are the same size
// on every face of every box.
export function metreBox(min, max) {
  const g = new THREE.BoxGeometry(max[0] - min[0], max[1] - min[1], max[2] - min[2]);
  g.translate((min[0] + max[0]) / 2, (min[1] + max[1]) / 2, (min[2] + max[2]) / 2);
  return metreUv(g);
}
export function metreUv(g) {
  const p = g.attributes.position, n = g.attributes.normal, uv = g.attributes.uv;
  for (let i = 0; i < p.count; i++) {
    const x = Math.abs(n.getX(i)), y = Math.abs(n.getY(i)), z = Math.abs(n.getZ(i));
    if (y > x && y > z) uv.setXY(i, p.getX(i), -p.getZ(i));
    else if (x > z) uv.setXY(i, -p.getZ(i) * Math.sign(n.getX(i)), p.getY(i));
    else uv.setXY(i, p.getX(i) * Math.sign(n.getZ(i)), p.getY(i));
  }
  return g;
}

export function mesh(geometry, material, parent, { cast = true, receive = true } = {}) {
  const m = new THREE.Mesh(geometry, material);
  m.castShadow = cast;
  m.receiveShadow = receive;
  parent?.add(m);
  return m;
}

// Puts the solid meshes under `root` that share a material into one mesh each, so that what never moves takes a draw
// call for each material and not for each thing. What is under `moving` is left alone, and so are instances and
// what is see-through, which is sorted by distance.
export function mergeStill(root, moving = []) {
  const groups = new Map(), toRoot = new THREE.Matrix4(), apart = new Set(moving);
  root.updateMatrixWorld(true);
  toRoot.copy(root.matrixWorld).invert();
  const visit = (o) => {
    if (apart.has(o)) return;
    o.children.forEach(visit);
    if (!o.isMesh || o.isInstancedMesh || Array.isArray(o.material) || o.material.transparent || !o.visible || o.renderOrder) return;
    const g = o.geometry, key = [o.material.uuid, o.castShadow, o.receiveShadow, !!g.index, ...Object.keys(g.attributes).sort()].join();
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(o);
  };
  visit(root);
  for (const meshes of groups.values()) {
    if (meshes.length < 2) continue;
    const pieces = meshes.map((o) => {
      const g = new THREE.BufferGeometry();
      // (Models keep their numbers packed as whole ones, which cannot be moved to another place.)
      for (const [name, from] of Object.entries(o.geometry.attributes)) {
        const to = new Float32Array(from.count * from.itemSize);
        for (let i = 0; i < from.count; i++) for (let k = 0; k < from.itemSize; k++) to[i * from.itemSize + k] = from.getComponent(i, k);
        g.setAttribute(name, new THREE.BufferAttribute(to, from.itemSize));
      }
      if (o.geometry.index) g.setIndex(o.geometry.index);
      return g.applyMatrix4(new THREE.Matrix4().multiplyMatrices(toRoot, o.matrixWorld));
    });
    const { material, castShadow: cast, receiveShadow: receive } = meshes[0];
    mesh(mergeGeometries(pieces), material, root, { cast, receive });
    for (const o of meshes) {
      // (What hangs from it and is not of this lot stays where it was.)
      for (const child of [...o.children]) if (!meshes.includes(child)) root.attach(child);
      o.removeFromParent();
    }
  }
}

// A picture drawn by `draw(context, width, height)`.
export function drawn(width, height, draw, { colour = true, repeat = false } = {}) {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  draw(canvas.getContext('2d'), width, height);
  const t = new THREE.CanvasTexture(canvas);
  if (colour) t.colorSpace = THREE.SRGBColorSpace;
  if (repeat) t.wrapS = t.wrapT = THREE.RepeatWrapping;
  t.anisotropy = 8;
  return t;
}

// Firs as flat pictures with see-through edges. (They are lit by the normals they are given from
// either side: three.js turns a normal round for the back of a face, which would light it from below.)
export function firMaterial(map, color) {
  const m = new THREE.MeshLambertMaterial({ map, color, alphaTest: 0.3, alphaToCoverage: true, side: THREE.DoubleSide });
  m.onBeforeCompile = (shader) => {
    shader.fragmentShader = shader.fragmentShader.replace('#include <normal_fragment_begin>', 'float faceDirection = 1.0; vec3 normal = normalize(vNormal); vec3 nonPerturbedNormal = normal;');
  };
  return m;
}

// A round glow that fades to nothing at its edge, white, to be tinted.
export const glowPicture = () =>
  drawn(128, 128, (c, w) => {
    const g = c.createRadialGradient(w / 2, w / 2, 0, w / 2, w / 2, w / 2);
    for (const [at, light] of [[0, 1], [0.12, 0.7], [0.3, 0.25], [0.6, 0.06], [1, 0]]) g.addColorStop(at, `rgba(255,255,255,${light})`);
    c.fillStyle = g;
    c.fillRect(0, 0, w, w);
  });

// The same numbers between 0 and 1 in the same order, from a seed.
export { seeded } from './random.js';
