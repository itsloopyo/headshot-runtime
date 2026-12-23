// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// A mountain road from the driver's seat: the keys drive and the head looks, into a bend, at the
// mirrors or round a pillar. Until the first drive the car goes round by itself. The road and the
// driving are driving-world.js, the mountain driving-view.js and the car driving-car.js.

import * as THREE from 'three';
import { createCar, GLASS, SEAT } from './driving-car.js';
import { createMountain, SUN, SUNLIGHT } from './driving-view.js';
import { autopilot, drive, newCar, newRace, placeCar, race, ROAD, SAMPLES } from './driving-world.js';
import { disposeScene, HANDHELD } from './gfx.js';
import { STEPS } from './quality.js';
import { remember, remembered } from './shared.js';

const BEST_KEY = 'headshot-demo-driving-best';
// `DOWN` tips the view towards the dials with the head straight.
const DEG = Math.PI / 180, NEAR = 0.03, DOWN = 3 * DEG;
const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
const $ = (id) => document.getElementById(id);
const clock = (s) => `${Math.floor(s / 60)}:${(s % 60).toFixed(2).padStart(5, '0')}`;
// The car waits this many samples short of the line.
const GRID = SAMPLES - 12;

export async function create(stage) {
  const { renderer, canvas, stillScene } = stage;
  const [mountain, inside] = await Promise.all([createMountain(renderer), createCar(renderer)]);
  const lapOut = $('lap'), timesOut = $('times');
  const gone = new AbortController(), on = (what, event, then) => what.addEventListener(event, then, { signal: gone.signal });

  // The car is drawn over the world in a scene of its own, with the sun's shadows in it fine
  // enough for a cabin.
  const cabin = new THREE.Scene(), sun = new THREE.DirectionalLight(SUNLIGHT, 4.5);
  cabin.environment = mountain.scene.environment;
  cabin.environmentIntensity = 0.9;
  sun.castShadow = true;
  sun.shadow.mapSize.setScalar(HANDHELD ? 1024 : 2048);
  Object.assign(sun.shadow.camera, { left: -1.9, right: 1.9, top: 1.9, bottom: -1.9, near: 1, far: 10 });
  sun.shadow.normalBias = 0.006;
  sun.shadow.bias = -0.0006;
  sun.shadow.radius = 2;
  sun.shadow.autoUpdate = false;
  // (It lights the glass too.)
  sun.layers.enable(GLASS);
  const { car: body } = inside;
  body.rotation.order = 'YXZ';
  cabin.add(body, sun, sun.target);

  const car = newCar(stillScene ? GRID : 60), state = newRace();
  const game = { car, race: state, driving: false };
  let best = remembered(BEST_KEY, null), time = 0;

  let shownText = '';
  function showTimes() {
    const lap = !game.driving ? 'Autopilot' : state.started ? `Lap ${state.laps + 1}  ${clock(time - state.lapStart)}` : 'Lap starts at the line';
    const times = [game.driving && state.last !== null ? `last ${clock(state.last)}` : '', best !== null ? `best ${clock(best)}` : ''].filter(Boolean).join('  ');
    if (lap + times === shownText) return;
    shownText = lap + times;
    lapOut.textContent = lap;
    timesOut.textContent = times;
    timesOut.hidden = !times;
  }

  // The keys by where they sit, and the arrows; and the buttons for a finger.
  const held = new Set(), buttons = [['steer-left', 'left'], ['steer-right', 'right'], ['brake', 'brake'], ['gas', 'gas']].map(([id, what]) => [$(id), what]);
  const KEYS = { KeyW: 'gas', ArrowUp: 'gas', KeyS: 'brake', ArrowDown: 'brake', KeyA: 'left', ArrowLeft: 'left', KeyD: 'right', ArrowRight: 'right' };
  function letGo() {
    held.clear();
    for (const [button] of buttons) button.classList.remove('held');
  }
  on(window, 'keydown', (e) => {
    if (!stage.playing || e.ctrlKey || e.metaKey || e.altKey) return;
    if (KEYS[e.code]) {
      e.preventDefault();
      held.add(KEYS[e.code]);
    } else if (e.code === 'KeyR' && !e.repeat) placeCar(car, car.index);
  });
  on(window, 'keyup', (e) => held.delete(KEYS[e.code]));
  on(window, 'blur', letGo);
  for (const [button, what] of buttons) {
    on(button, 'pointerdown', (e) => {
      button.setPointerCapture(e.pointerId);
      held.add(what);
      button.classList.add('held');
    });
    for (const lifted of ['pointerup', 'pointercancel']) {
      on(button, lifted, () => {
        held.delete(what);
        button.classList.remove('held');
      });
    }
  }

  // The revs, through five gears.
  const GEARS = [11, 19, 28, 39, 56];
  let gear = 0, revs = 0.9;
  function turnEngine(dt, throttle) {
    const fast = Math.abs(car.speed);
    if (gear < GEARS.length - 1 && fast > GEARS[gear] * 0.93) gear++;
    else if (gear > 0 && fast < GEARS[gear - 1] * 0.72) gear--;
    const want = Math.max(0.9 + (fast < 2 ? throttle * 1.6 : 0), (fast / GEARS[gear]) * 6.6);
    revs += (want - revs) * Math.min(1, dt * 9);
  }

  // The engine, the wind and the rail, which sound all the time and are turned up and down.
  let sounds = null;
  function makeSounds(audio) {
    const out = audio.createGain(), engine = audio.createGain(), muffle = audio.createBiquadFilter(), tones = [0.5, 1, 1.5].map((times) => {
      const t = audio.createOscillator();
      t.type = 'sawtooth';
      t.connect(engine);
      t.start();
      return { t, times };
    });
    muffle.type = 'lowpass';
    engine.connect(muffle).connect(out).connect(audio.destination);
    out.gain.value = 0;
    const noise = audio.createBuffer(1, audio.sampleRate * 2, audio.sampleRate), samples = noise.getChannelData(0);
    for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1;
    const hiss = (type, pitch) => {
      const source = audio.createBufferSource(), filter = audio.createBiquadFilter(), level = audio.createGain();
      source.buffer = noise;
      source.loop = true;
      filter.type = type;
      filter.frequency.value = pitch;
      level.gain.value = 0;
      source.connect(filter).connect(level).connect(out);
      source.start();
      return { source, level };
    };
    return { audio, out, engine, muffle, tones, wind: hiss('lowpass', 480), scrape: hiss('bandpass', 2300) };
  }
  function hear(throttle) {
    if (!sounds && stage.sound) sounds = makeSounds(stage.sound);
    if (!sounds) return;
    const now = sounds.audio.currentTime, to = (param, v) => param.setTargetAtTime(v, now, 0.04);
    to(sounds.out.gain, stage.sound ? 1 : 0);
    for (const { t, times } of sounds.tones) to(t.frequency, revs * 33 * times);
    to(sounds.engine.gain, 0.022 + 0.03 * throttle);
    to(sounds.muffle.frequency, 180 + revs * 90 + throttle * 450);
    to(sounds.wind.level.gain, Math.min(0.22, (car.speed / 50) ** 2 * 0.3));
    to(sounds.scrape.level.gain, car.scrape * 0.25);
  }

  const camera = new THREE.PerspectiveCamera(), ahead = new THREE.Vector3(), turn = new THREE.Euler(0, 0, 0, 'YXZ'), local = new THREE.Matrix4(), eye = new THREE.Vector3();
  camera.matrixAutoUpdate = false;
  // (The shaders are made before the first picture, off the page's thread where the browser can, as made during it they
  // hold the page still for seconds.)
  // (The mirrors' first, as three.js waits only for the last shader asked for of each material.)
  await inside.compile(mountain.scene);
  await Promise.all([renderer.compileAsync(mountain.scene, camera), renderer.compileAsync(cabin, camera)]);
  let frames = 0, pitch = 0, roll = 0, lookInto = 0, bumps = 0;

  return {
    scene: mountain.scene,
    game,
    dispose() {
      gone.abort();
      letGo();
      if (sounds) {
        for (const { t } of sounds.tones) t.stop();
        for (const s of [sounds.wind, sounds.scrape]) s.source.stop();
        sounds.out.disconnect();
      }
      inside.dispose();
      disposeScene(renderer, cabin);
    },
    buttons: () => ({ play: game.driving ? 'Carry on' : 'Drive' }),
    onPlay(playing) {
      letGo();
      // (Here as well as in hear(): a hidden page draws no frames.)
      if (!playing) sounds?.out.gain.setTargetAtTime(0, sounds.audio.currentTime, 0.04);
      if (!playing || game.driving) return;
      game.driving = true;
      placeCar(car, GRID);
      Object.assign(state, newRace());
      time = 0;
    },

    // Until the camera is on the view looks into the bends, as a driver does.
    idle: (t) => ({ x: lookInto * -0.25, y: 0, z: 0, yaw: -lookInto + 3 * Math.sin(t * 0.5), pitch: 1.5 * Math.sin(t * 0.3), roll: 0 }),
    hold(head) {
      head.x = clamp(head.x, -0.26, 0.5);
      head.y = clamp(head.y, -0.3, 0.14);
      head.z = clamp(head.z, -0.4, 0.22);
    },

    frame(now, dt, head) {
      // (The race stops while the menu is up. Before it, the car drives itself, unless the system
      // asks for reduced motion.)
      const moving = game.driving ? stage.playing : !stillScene, STEP = 1 / 120;
      let input = { throttle: 0, steer: 0 };
      // (Steps of a 120th of a second, so the car drives the same at any frame rate.)
      for (let left = moving ? dt : 0; left > 1e-9; left -= STEP) {
        const step = Math.min(STEP, left);
        input = game.driving ? { throttle: held.has('gas') - held.has('brake'), steer: held.has('right') - held.has('left') } : autopilot(car);
        drive(car, input, step);
        time += step;
        const lap = race(state, car, time);
        if (lap !== null && game.driving && (best === null || lap < best)) {
          if (best !== null) stage.say(`New best lap: ${clock(lap)}`, 2500);
          best = lap;
          remember(BEST_KEY, best);
        }
      }
      showTimes();
      const throttle = Math.max(0, input.throttle * Math.sign(car.speed || input.throttle));
      turnEngine(dt, throttle);
      hear(throttle);

      // The body follows the road, leans out of a bend and dips under the brakes.
      const ease = Math.min(1, dt * 7), [ax, az] = ROAD.ahead[car.index];
      ahead.set(Math.cos(car.heading), 0, Math.sin(car.heading));
      const slope = ROAD.climb[car.index] * (ahead.x * ax + ahead.z * az);
      pitch += (Math.atan(slope) + (moving ? clamp(car.push, -11, 7) * 0.0022 : 0) - pitch) * ease;
      roll += (car.turn * car.speed * 0.0035 - roll) * ease;
      bumps += moving ? car.speed * dt : 0;
      const shake = stillScene ? 0 : Math.min(1, Math.abs(car.speed) / 25) * 0.0022 * (Math.sin(bumps * 1.9) + Math.sin(bumps * 3.7 + 1)) + car.scrape * 0.006 * Math.sin(bumps * 23);
      let bend = 0;
      for (let k = 6; k < 26; k++) bend += ROAD.bend[(car.index + k) % SAMPLES] / 20;
      lookInto += (clamp(bend * 900, -24, 24) - lookInto) * Math.min(1, dt * 1.6);
      body.position.set(car.x, car.y + 0.03 + shake, car.z);
      body.rotation.set(pitch, -car.heading - Math.PI / 2, roll);
      body.updateMatrixWorld();
      inside.show({ speed: car.speed, revs, steer: car.steer * 1.9, x: car.x, z: car.z });
      mountain.follow(body.position, ahead, now / 1000);
      sun.target.position.set(0, 0.9, 0).applyMatrix4(body.matrixWorld);
      sun.position.copy(sun.target.position).addScaledVector(SUN, 5);

      local.makeRotationFromEuler(turn.set(head.pitch - DOWN, head.yaw, head.roll)).setPosition(SEAT.x + head.x, SEAT.y + head.y, SEAT.z + head.z);
      camera.matrix.multiplyMatrices(body.matrixWorld, local);
      camera.matrixWorldNeedsUpdate = true;
      eye.setFromMatrixPosition(camera.matrix);
      const diagonal = Math.tan(48 * DEG) / Math.hypot(canvas.clientWidth, canvas.clientHeight);
      // `front` and `rear` are the share of the depth it draws in. (Put in the projection and not asked of the
      // graphics, where it would squeeze the shadow maps as well.)
      const project = (near, far, front = 0, rear = 1) => {
        const x = canvas.clientWidth * diagonal * near, y = canvas.clientHeight * diagonal * near;
        const e = camera.projectionMatrix.makePerspective(-x, x, y, -y, near, far).elements;
        for (let k = 2; k < 16; k += 4) e[k] = e[k] * (rear - front) + e[k + 1] * (front + rear - 1);
        camera.projectionMatrixInverse.copy(camera.projectionMatrix).invert();
      };

      renderer.toneMappingExposure = 1.45;
      renderer.autoClear = false;
      // (One mirror a frame, in turn, and every other frame on a phone or a machine that cannot keep up.)
      const everyOther = HANDHELD || STEPS[renderer.quality.step].plain;
      project(NEAR, 10);
      camera.updateMatrixWorld();
      if (!everyOther || frames % 2 === 0) inside.reflect(mountain.scene, eye, camera);
      frames++;
      // The cabin is drawn first, in the near tenth of the depth, so that none of the world behind it is
      // shaded, and the glass last, over the world.
      renderer.clear();
      project(NEAR, 10, 0, 0.1);
      sun.shadow.needsUpdate = true;
      renderer.render(cabin, camera);
      project(0.5, 5000, 0.1, 1);
      renderer.render(mountain.scene, camera);
      project(NEAR, 10, 0, 0.1);
      camera.layers.set(GLASS);
      renderer.render(cabin, camera);
      camera.layers.set(0);
      renderer.autoClear = true;
    },
  };
}
