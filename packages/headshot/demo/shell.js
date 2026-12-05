// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The page around a window demo (window.js, racing.js): the camera and the tracker, the menu,
// the screen's size and how far away the viewer sits, and where the eye is each frame. The
// demo draws, and is told when it is being looked at.

import { listCameras, startHeadTracker } from '../dist/index.js';
import { CLOSEST, eyeFrom } from './offaxis.js';
import { createScene } from './scene.js';
import { cameraFov, cameraHandedOn, dropCentre, handCameraOn, keepCameraFov, keepCentre, keptCentre, poseReadsControl, remember, remembered, showLabs, smoothingControls } from './shared.js';

const params = new URLSearchParams(location.search);
export const stillScene = matchMedia('(prefers-reduced-motion: reduce)').matches;
const HOLD_STILL = 'Sit facing the middle of the screen and hold your head still for a moment to set the centre.';

// How far the screen is across, and how far the viewer sits from it, kept for every visit. A
// browser does not say how big its screen is: the first guess takes a CSS pixel at 1/96 inch.
const SCREEN_KEY = 'headshot-demo-screen-cm', DISTANCE_KEY = 'headshot-demo-distance-cm';
// The screen's width in CSS pixels, from side to side as it is held. (Safari on an iPhone or iPad
// gives the upright width however it is turned.)
const screenAcross = () => (innerWidth > innerHeight ? Math.max(screen.width, screen.height) : Math.min(screen.width, screen.height));
const guessedScreenCm = () => Math.round((screenAcross() * 2.54) / 96);

// `onView(on)` is told when the menu gives way to the demo and when it comes back.
export function windowShell({ onView = () => {} } = {}) {
  const $ = (id) => document.getElementById(id);
  const canvas = $('view'), state = $('state'), hint = $('hint'), note = $('note'), panel = $('panel'), errorOut = $('error');
  const startButton = $('start'), goButton = $('go'), recenterButton = $('recenter'), stopButton = $('stop'), fullButton = $('fullscreen'), menuButton = $('menu');
  const cameraPick = $('camera-pick'), cameraSelect = $('camera');
  const screenInput = $('screen-cm'), distanceInput = $('distance-cm'), fovInput = $('fov');

  let scene;
  try {
    scene = createScene(canvas);
  } catch (e) {
    errorOut.textContent = e.message;
    startButton.disabled = true;
    throw e;
  }
  window.headshotDemo = { tracker: null, error: null, pose: null, eye: null };

  // `run` counts the starts, so a tracker given up on (stopped, or started again for a new field
  // of view) is not heard from after.
  let tracker = null, cameraId = '', fovNow = cameraFov(), run = 0, centred = false, paused = false, inView = true, viewing = false, graphicsLost = false;
  let said = '', saidUntil = 0;

  function showSaid() {
    hint.textContent = said;
    note.textContent = said;
    hint.hidden = !said || !viewing;
    note.hidden = !said;
  }
  function say(text, forMs) {
    said = text;
    saidUntil = forMs ? performance.now() + forMs : Infinity;
    showSaid();
  }
  const unsay = () => say('', 0);

  function menu() {
    panel.hidden = viewing;
    menuButton.hidden = !viewing;
    startButton.hidden = !!tracker;
    startButton.textContent = paused ? 'Resume camera' : 'Start camera to begin';
    goButton.hidden = recenterButton.hidden = stopButton.hidden = !tracker;
    showSaid();
  }
  function view(on) {
    if (on === viewing) return;
    viewing = on;
    menu();
    onView(on);
    if (!on) (tracker ? goButton : startButton).focus({ preventScroll: true });
  }

  // The screen's size and the viewer's distance, and the camera's field of view.
  screenInput.value = String(remembered(SCREEN_KEY, guessedScreenCm()));
  distanceInput.value = String(remembered(DISTANCE_KEY, 60));
  fovInput.value = String(fovNow);
  for (const [input, key] of [[screenInput, SCREEN_KEY], [distanceInput, DISTANCE_KEY]]) {
    input.addEventListener('change', () => {
      if (input.checkValidity()) remember(key, input.valueAsNumber);
    });
  }
  // A new field of view starts the tracker again on it, with a fresh centre, so that no centre
  // taken on the old one is kept as the new one's. (It is taken when the number is settled on,
  // not at each step on the way.)
  fovInput.addEventListener('change', () => {
    if (!fovInput.checkValidity()) return;
    fovNow = fovInput.valueAsNumber;
    keepCameraFov(fovNow);
    dropCentre();
    if (tracker) restart();
  });
  const number = (input, lo, hi) => (input.checkValidity() ? input.valueAsNumber : Math.min(Math.max(input.valueAsNumber || lo, lo), hi));

  // How far the eye is from the glass with the head at its centre, in metres.
  const restDistance = () => number(distanceInput, 20, 300) / 100;

  // The picture's size on the glass, in metres from its middle.
  function glass() {
    const cmPerPixel = number(screenInput, 10, 300) / screenAcross();
    return { halfWidth: (canvas.clientWidth * cmPerPixel) / 200, halfHeight: (canvas.clientHeight * cmPerPixel) / 200 };
  }

  const smoothing = smoothingControls((s) => tracker?.setSmoothing(s));
  const poseReads = poseReadsControl((reads) => tracker?.setPoseReads(reads));

  async function showCameras() {
    const cameras = await listCameras();
    const chosen = cameraSelect.value;
    cameraSelect.replaceChildren(cameraSelect.options[0]);
    cameras.forEach((c, i) => cameraSelect.add(new Option(c.label || `Camera ${i + 1}`, c.id)));
    cameraSelect.value = cameras.some((c) => c.id === chosen) ? chosen : '';
    cameraPick.hidden = !!tracker || cameras.length < 2;
    return cameras;
  }

  function stopped(message) {
    tracker = null;
    run++;
    window.headshotDemo.tracker = null;
    unsay();
    state.textContent = 'Not started.';
    errorOut.textContent = message;
    if (navigator.mediaDevices) showCameras();
    startButton.disabled = false;
    if (message) view(false);
    menu();
  }

  function failed(e) {
    console.error(e);
    window.headshotDemo.error = e.message;
    // (As in the yard, the next start takes a fresh centre.)
    dropCentre();
    const unreadable = e.message.includes('NotReadableError');
    stopped(unreadable ? `${e.message}. Another program may have the camera open: close it and start again.` : e.message);
  }

  let statusAt = 0;
  let tilt = '';
  const tiltSaid = (t) => ('measuring' in t ? 'levelling...' : 'error' in t ? 'camera tilt not measured' : `camera pitch ${t.pitchDeg.toFixed(1)}, roll ${t.rollDeg.toFixed(1)} deg${'source' in t ? ' (gravity)' : ''}`);
  function onPose() {
    const now = performance.now(), s = tracker?.status;
    if (!s || now - statusAt < 250) return;
    statusAt = now;
    const where = tracker.backend === 'wasm' ? `wasm, ${tracker.simd} SIMD, ${tracker.cpuWorkers} workers` : tracker.backend;
    state.textContent = `${where} | ${s.tracking ? 'tracking' : 'no head in view'} | ${s.rate_hz.toFixed(0)} Hz | camera to pose ${s.latency_p50_ms.toFixed(0)} ms${tilt}`;
  }

  // `toView`: on to the demo once it is up, or left at the menu.
  async function start(id, toView = true) {
    startButton.disabled = true;
    errorOut.textContent = '';
    window.headshotDemo.error = null;
    state.textContent = 'Loading the tracker and opening the camera...';
    const mine = ++run, fovAsked = fovNow, centre = keptCentre(id, fovAsked);
    centred = centre !== undefined;
    unsay();
    tilt = '';
    let started;
    try {
      started = await startHeadTracker({
        backend: params.get('backend') ?? 'wasm',
        cameraId: id || undefined,
        centre,
        fovDeg: fovAsked,
        smoothing: smoothing(),
        poseReads: poseReads(),
        onPose,
        onCentre: (c) => {
          if (mine !== run) return;
          keepCentre(c, id, fovAsked);
          centred = true;
          if (saidUntil === Infinity) unsay();
        },
        onCameraTilt: (t) => {
          if (mine === run) tilt = ` | ${tiltSaid(t)}`;
        },
        onError: (e) => {
          if (mine === run) failed(e);
        },
      });
    } catch (e) {
      if (mine === run) failed(e);
      return;
    }
    // (The graphics went while it loaded, or it was given up on.)
    if (graphicsLost || mine !== run) return started.stop();
    tracker = started;
    cameraId = id;
    // (The menu could be changed while it loaded.)
    tracker.setSmoothing(smoothing());
    tracker.setPoseReads(poseReads());
    if (fovNow !== fovAsked) return restart(toView);
    paused = false;
    window.headshotDemo.tracker = tracker;
    cameraPick.hidden = true;
    menu();
    if (!centred) say(HOLD_STILL);
    if (!shown()) return pause();
    if (toView) view(true);
  }
  startButton.onclick = () => start(cameraSelect.value);
  // `toView` as for start; without it the demo stays shown or not as it is.
  function restart(toView = viewing) {
    const id = cameraId;
    tracker.stop();
    stopped('');
    start(id, toView);
  }
  showLabs(true);
  handCameraOn(() => (tracker ? cameraId : null));

  const shown = () => !document.hidden && inView;
  // The camera is let go while the demo is out of sight, and Resume camera opens it again.
  function pause() {
    tracker.stop();
    paused = true;
    stopped('');
    view(false);
    state.textContent = 'Paused.';
    say('The camera was turned off while the demo was out of sight. Resume camera turns it back on.');
  }
  const pauseIfUnseen = () => {
    if (tracker && !shown()) pause();
  };
  document.addEventListener('visibilitychange', pauseIfUnseen);
  new IntersectionObserver((entries) => {
    inView = entries[entries.length - 1].isIntersecting;
    pauseIfUnseen();
  }).observe(canvas);

  stopButton.onclick = () => {
    tracker.stop();
    paused = false;
    dropCentre();
    stopped('');
  };

  async function recenter() {
    const asked = tracker;
    if (!asked) return;
    let taken;
    try {
      taken = await asked.recenter();
    } catch (e) {
      // The tracker stopped before it answered, and the menu says why.
      if (tracker !== asked) return;
      throw e;
    }
    if (tracker === asked) say(taken ? 'Centred.' : 'No head seen in time to centre on.', 1800);
  }
  recenterButton.onclick = recenter;
  goButton.onclick = () => view(true);
  menuButton.onclick = () => view(false);
  fullButton.hidden = !document.fullscreenEnabled;
  fullButton.onclick = () => (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen());
  document.addEventListener('fullscreenchange', () => (fullButton.textContent = document.fullscreenElement ? 'Leave full screen' : 'Full screen'));

  addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement;
    if (e.code === 'Home' && !typing) {
      e.preventDefault();
      if (!e.repeat) recenter();
    } else if (e.code === 'Escape' && tracker) {
      e.preventDefault();
      view(!viewing);
    }
  });

  canvas.addEventListener('webglcontextlost', () => {
    graphicsLost = true;
    tracker?.stop();
    paused = false;
    stopped('The browser took the graphics away from this page. Load it again to go on.');
    startButton.disabled = goButton.disabled = true;
  });

  // Before the camera is on, the eye drifts about by itself, to show what a head would do. A
  // script may hold it still instead with headshotDemo.pose.
  const idlePose = (t) => ({ x: 9 * Math.sin(t * 0.37), y: 4 * Math.sin(t * 0.53 + 1), z: 8 * Math.sin(t * 0.23) });

  // Across a break (the head found, lost or recentred) the eye eases over; while the head is
  // followed it is where the tracker says, with nothing added.
  const AXES = [0, 1, 2], gap = [0, 0, 0], eye = [0, 0, 0.6];
  let following = 'none';
  function eyeNow(now, dt) {
    const pose = tracker ? tracker.poseAt(now) : (window.headshotDemo.pose ?? (stillScene ? null : idlePose(now / 1000)));
    const next = !pose ? (tracker ? 'lost' : 'none') : tracker ? 'live' : 'idle';
    const want = eyeFrom(pose ?? { x: 0, y: 0, z: 0 }, restDistance());
    if (next !== following || pose?.recentered) for (const k of AXES) gap[k] = eye[k] - want[k];
    following = next;
    const fade = Math.exp(-dt * 5);
    for (const k of AXES) {
      gap[k] *= fade;
      eye[k] = want[k] + gap[k];
    }
    eye[2] = Math.max(eye[2], CLOSEST);
    if (now > saidUntil) {
      if (tracker && !centred) say(HOLD_STILL);
      else if (said) unsay();
    }
    return eye;
  }

  menu();
  // (A page served over plain http, other than from localhost, has no mediaDevices: Start then says why.)
  if (navigator.mediaDevices) {
    navigator.mediaDevices.addEventListener('devicechange', showCameras);
    // A demo opened from another with the camera on starts it on the same camera.
    const handed = cameraHandedOn();
    showCameras().then((cameras) => {
      if (handed === null || tracker || startButton.disabled) return;
      cameraSelect.value = cameras.some((c) => c.id === handed) ? handed : '';
      start(cameraSelect.value);
    });
  }

  return {
    scene,
    canvas,
    glass,
    restDistance,
    eyeNow,
    say,
    get viewing() {
      return viewing;
    },
    get following() {
      return following;
    },
  };
}
