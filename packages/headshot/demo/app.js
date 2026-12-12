// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The page round the demos: the camera and the tracker, the menu, the head's pose on each frame,
// and the switch from one demo to another, which leaves the tracker running. A demo is a module
// (driving.js, shooter.js) whose `create(stage)` loads it and gives:
//
//     frame(now, dt, head)   moves it on and draws it
//     onPlay(on, second)     play has started, from the menu's second play button or not, or stopped
//     idle(t)                a pose to move by itself with until the camera is on
//     dispose()              lets go of what is its own (gfx.js lets go of its scene)
//
// and, where it has them, hold(head) to keep the head within its bounds, buttons() for the words
// on the menu's two play buttons, doing() for the trail, cameraStopped() for the camera stopped for
// good and not paused, and `takesMouse`.

import { CentreRefusedError, listCameras, lockOn, prepareHeadTracker } from '../dist/index.js';
import { createRenderer, disposeScene } from './gfx.js';
import { cameraFov, dropCentre, keepCameraFov, keepCentre, keptCentre, poseReadsControl, remember, remembered, smoothingControls } from './shared.js';

const DEG = Math.PI / 180;
const params = new URLSearchParams(location.search);
const stillScene = matchMedia('(prefers-reduced-motion: reduce)').matches;
const $ = (id) => document.getElementById(id);

const canvas = $('view'), stateOut = $('state'), poseOut = $('pose'), hint = $('hint'), note = $('note'), panel = $('panel');
const errorOut = $('error'), lastRunOut = $('last-run'), loadingOut = $('loading'), menuButton = $('menu');
const startButton = $('start'), playButton = $('play'), secondButton = $('second'), recenterButton = $('recenter'), stopButton = $('stop');
const cameraPick = $('camera-pick'), cameraSelect = $('camera'), fovInput = $('fov');

const smoothing = smoothingControls((s) => tracker?.setSmoothing(s));
const poseReads = poseReadsControl((reads) => tracker?.setPoseReads(reads));

// For a script driving the page. `pose` holds the view on a pose while no camera is on.
window.headshotDemo = { tracker: null, error: null, pose: null, name: null, game: null };

let renderer;
try {
  renderer = createRenderer(canvas);
} catch (e) {
  errorOut.textContent = e.message;
  startButton.textContent = 'Start camera to begin';
  throw e;
}

// `run` counts the starts, so a tracker given up on (stopped, or started again for a new field of
// view) is not heard from after.
let tracker = null, cameraId = '', fovNow = cameraFov(), run = 0;
let centred = false, graphicsLost = false;
// The page loads a tracker as it loads the first demo, and Start waits for both, so the camera
// comes on with everything behind it ready. `prepared` is that tracker until the first start takes
// it, with the field of view it was made for. `starting` is from a start to the tracker's stop.
let prepared = null, preparing = false, starting = false;
// The camera is let go while the demo is out of sight (its tab hidden, the window minimised, or
// the demo scrolled out of view in the page it is shown in), and Resume camera opens it again on
// the centre it had.
let paused = false, inView = true;
let demo = null, demoName = null, playing = false;

// The first centre is taken on a screen of its own: a mark in the middle to look at, with the view
// and the game held until the tracker has locked on. `lockAside` is whether the menu was opened over it.
let lockAside = false, lockScreen = null;
const locking = () => !!tracker && !centred && !lockAside;
const lockShown = () => !!tracker && !lockAside && (locking() || !!lockScreen);

// A message is said on the menu while that is up, as the menu covers the top of a low window, and
// along the top during play. What a demo says as it goes along (its lesson) shows along the top
// while nothing else is said there.
let said = '', saidUntil = 0, lessonWords = '';
function showSaid() {
  const shown = said || (locking() ? '' : lessonWords), menuUp = !playing && !lockShown();
  const noted = said || (tracker && !centred && menuUp ? 'Hold still and look at the middle of the screen to lock on.' : '');
  if (hint.textContent !== shown) hint.textContent = shown;
  if (note.textContent !== noted) note.textContent = noted;
  hint.hidden = !shown || menuUp;
  hint.classList.toggle('lesson', !said && !!shown);
  // (What is said is read out from the menu's line; the lesson's words only from here.)
  hint.setAttribute('aria-hidden', String(!!said));
  note.hidden = !noted;
}
function say(text, forMs) {
  said = text;
  saidUntil = forMs ? performance.now() + forMs : Infinity;
  showSaid();
}
const unsay = () => say('');
function lesson(words) {
  if (words === lessonWords) return;
  lessonWords = words;
  showSaid();
}

// The menu is up whenever nothing is being played. It offers the camera until one is started, and
// then what to do with it.
function menu() {
  const wasHidden = panel.hidden;
  panel.hidden = playing || lockShown();
  document.body.classList.toggle('playing', playing);
  document.body.classList.toggle('locking', locking());
  menuButton.hidden = !panel.hidden || mouseTaken();
  showSaid();
  startButton.hidden = !!tracker;
  // (A demo that did not load has no name, and the button tries it again.)
  const loading = preparing || (!demo && !!demoName);
  startButton.disabled = graphicsLost || starting || loading;
  startButton.textContent = loading ? 'Loading...' : !demo ? 'Try again' : paused ? 'Resume camera' : 'Start camera to begin';
  recenterButton.hidden = stopButton.hidden = !tracker;
  const words = demo?.buttons?.() ?? { play: 'Play' };
  playButton.hidden = !tracker || !demo;
  playButton.textContent = words.play;
  secondButton.hidden = !tracker || !words.second;
  secondButton.textContent = words.second ?? '';
  if (wasHidden && !panel.hidden && tracker) playButton.focus({ preventScroll: true });
}

// Browsers list cameras only once the page has been let use one, so the choice shows after the first start.
async function showCameras() {
  const cameras = await listCameras();
  const chosen = cameraSelect.value;
  cameraSelect.replaceChildren(cameraSelect.options[0]);
  cameras.forEach((c, i) => cameraSelect.add(new Option(c.label || `Camera ${i + 1}`, c.id)));
  cameraSelect.value = cameras.some((c) => c.id === chosen) ? chosen : '';
  cameraPick.hidden = !!tracker || cameras.length < 2;
}

function stopped(message) {
  trailEnded(message);
  tracker = null;
  starting = false;
  run++;
  window.headshotDemo.tracker = null;
  unsay();
  poseOut.textContent = '';
  stateOut.textContent = 'Not started.';
  errorOut.textContent = message;
  if (navigator.mediaDevices) showCameras();
  leavePlay();
  if (!paused) demo?.cameraStopped?.();
  menu();
  if (!playing) startButton.focus({ preventScroll: true });
}

function failed(e) {
  console.error(e);
  window.headshotDemo.error = e.message;
  // (The next start takes a fresh centre.)
  if (!paused || e instanceof CentreRefusedError) dropCentre();
  // (The browser was let use the camera but the system would not open it.)
  const unreadable = e.message.includes('NotReadableError');
  stopped(unreadable ? `${e.message}. Another app may be using the camera. Close it and try again.` : e.message);
}

// Safari on a phone reloads a page whose process it ended, and says nothing of why. What a run
// was doing each second is kept in this browser until it is stopped or the page is left, so a
// run that ended neither way, or ended on an error, is told on the menu once when the page comes
// back. A run holds a lock named for the trail while it goes on, which the browser lets go with
// the page's process, so a trail whose lock is held is another tab's run, and is left alone.
const TRAIL = 'headshot-demo-trail';
const SECONDS_KEPT = 8;
let trail = null, letTrailGo = null;
const keepTrail = () => remember(TRAIL, { ...trail, at: Date.now() });
function trailBegun() {
  trail = { from: Date.now(), backend: null, ended: false, seconds: [] };
  keepTrail();
  letTrailGo?.();
  // (A lock granted once its run has ended, or another has begun, is let go at once.)
  const mine = trail;
  navigator.locks?.request(TRAIL, () => new Promise((done) => (trail === mine && !mine.ended ? (letTrailGo = done) : done())));
}
function trailEnded(error) {
  if (!trail || trail.ended) return;
  trail.ended = true;
  if (error) trail.error = error;
  keepTrail();
  letTrailGo?.();
  letTrailGo = null;
}
function trailSecond() {
  const s = tracker?.status;
  if (!trail || trail.ended || !s) return;
  trail.seconds.push({
    t: Math.round((Date.now() - trail.from) / 1000),
    doing: `${demoName} ${!demo ? 'loading' : playing ? (demo.doing?.() ?? 'play') : 'menu'}`,
    tracking: s.tracking,
    hz: Math.round(s.rate_hz),
    poseMs: Math.round(s.pose_ms),
    frame: `${s.frame_width}x${s.frame_height}`,
    screen: screen.orientation?.angle ?? null,
    head: s.head_box ? Math.round(s.head_box.bottom - s.head_box.top) : null,
    tilt: tilt.replace(' | ', ''),
  });
  if (trail.seconds.length > SECONDS_KEPT) trail.seconds.shift();
  keepTrail();
}
setInterval(trailSecond, 1000);
addEventListener('pagehide', () => trailEnded());
const lastRun = remembered(TRAIL, null);
window.headshotDemo.lastRun = lastRun;
function toldLastRun() {
  if (!lastRun || (lastRun.ended && !lastRun.error)) return '';
  remember(TRAIL, null);
  const how = lastRun.error ? 'stopped on an error' : 'ended unexpectedly';
  const why = lastRun.error ? ` (${lastRun.error})` : '';
  const last = lastRun.seconds.at(-1);
  if (!last) return `The last run ${how} ${lastRun.backend ? 'before its first second was kept' : 'while the tracker was loading'}, ${Math.round((lastRun.at - lastRun.from) / 1000)} s after Start was pressed${why}.`;
  const at = lastRun.seconds.map((x) => `${x.t} s ${x.doing}, ${x.tracking ? 'tracking' : 'no head'}, ${x.hz} Hz, pose ${x.poseMs} ms, head ${x.head ?? '-'} px, ${x.frame}, screen ${x.screen ?? '?'} deg${x.tilt ? `, ${x.tilt}` : ''}`);
  return `The last run (${lastRun.backend}) ${how} about ${last.t + 1} s after Start was pressed${why}. Its last seconds:\n${at.join('\n')}`;
}
function tellLastRun() {
  lastRunOut.textContent = toldLastRun();
  lastRunOut.hidden = !lastRunOut.textContent;
}
// (A browser with no locks has no other tab's run to tell apart: pages without a secure context have neither locks nor a camera.)
if (navigator.locks) navigator.locks.request(TRAIL, { ifAvailable: true }, (free) => free && tellLastRun());
else tellLastRun();

let statusAt = 0, tilt = '';
/** The camera's tilt as the status line shows it, once measured. */
const tiltSaid = (t) => ('measuring' in t ? 'levelling...' : 'error' in t ? 'camera tilt not measured' : `camera pitch ${t.pitchDeg.toFixed(1)}, roll ${t.rollDeg.toFixed(1)} deg${'source' in t ? ' (gravity)' : ''}`);
function onPose() {
  const now = performance.now(), s = tracker?.status;
  if (!s || now - statusAt < 250) return;
  statusAt = now;
  const where = tracker.backend === 'wasm' ? `wasm, ${tracker.simd} SIMD, ${tracker.cpuWorkers} workers` : tracker.backend;
  stateOut.textContent = `${where} | ${s.tracking ? 'tracking' : 'no head in view'} | ${s.rate_hz.toFixed(0)} Hz, paced to ${s.pace_hz.toFixed(0)}, camera ${s.camera_hz === null ? '?' : s.camera_hz.toFixed(0)} | pose net ${s.pose_ms.toFixed(1)} ms | camera to pose ${s.latency_p50_ms.toFixed(0)} ms | frame ${s.frame_width}x${s.frame_height}, screen ${screen.orientation?.angle ?? '?'} deg${tilt}`;
}

const trackerOptions = (fovDeg) => ({ backend: params.get('backend') ?? 'wasm', fovDeg, smoothing: smoothing(), poseReads: poseReads() });
async function prepareFirst() {
  preparing = true;
  menu();
  const fovDeg = fovNow;
  try {
    prepared = { tracker: await prepareHeadTracker(trackerOptions(fovDeg)), fovDeg };
  } catch (e) {
    // (Start loads it again, and says so if it fails again.)
    console.error(e);
    window.headshotDemo.error = errorOut.textContent = e.message;
  }
  preparing = false;
  if (graphicsLost) dropPrepared();
  menu();
}
function dropPrepared() {
  prepared?.tracker.dispose();
  prepared = null;
}
// The tracker the page loaded, if it is there and made for this field of view, or a new one.
async function loadedTracker(fovDeg) {
  if (prepared?.fovDeg !== fovDeg || !prepared.tracker.startable) dropPrepared();
  const ready = prepared?.tracker;
  prepared = null;
  return ready ?? prepareHeadTracker(trackerOptions(fovDeg));
}

// `toPlay`: on into the demo once the camera is up, or left at the menu.
async function start(id, toPlay = true) {
  starting = startButton.disabled = true;
  errorOut.textContent = '';
  window.headshotDemo.error = null;
  stateOut.textContent = 'Loading the tracker and opening the camera...';
  // (A centre is kept with its camera and field of view: another starts afresh.)
  const mine = ++run, fovDeg = fovNow, centre = keptCentre(id, fovDeg);
  centred = centre !== undefined;
  lockAside = !toPlay;
  unsay();
  tilt = '';
  trailBegun();
  let loaded, started;
  try {
    loaded = await loadedTracker(fovDeg);
    // (Given up on while it loaded: the camera stays off.)
    if (mine !== run) return loaded.dispose();
    started = await loaded.start({
      cameraId: id || undefined,
      centre,
      onPose,
      onCentre: (c) => {
        if (mine !== run) return;
        keepCentre(c, id, fovDeg);
        if (centred) return;
        centred = true;
        menu();
      },
      onCameraTilt: (t) => {
        if (mine === run) tilt = ` | ${tiltSaid(t)}`;
      },
      onError: (e) => {
        if (mine === run) failed(e);
      },
    });
  } catch (e) {
    loaded?.dispose();
    if (mine === run) failed(e);
    return;
  }
  // (The graphics went while it loaded, or it was given up on.)
  if (graphicsLost || mine !== run) return started.stop();
  tracker = started;
  cameraId = id;
  trail.backend = tracker.backend;
  // (The menu could be changed while it loaded.)
  tracker.setSmoothing(smoothing());
  tracker.setPoseReads(poseReads());
  if (fovNow !== fovDeg) return restart(toPlay);
  paused = false;
  window.headshotDemo.tracker = tracker;
  cameraPick.hidden = true;
  menu();
  if (!shown()) return pause();
  playButton.focus({ preventScroll: true });
  renderer.freshScale();
  if (toPlay && demo) play({ quiet: true });
  else if (toPlay) playNext = true;
}
startButton.onclick = () => {
  if (!demo) return show(asked());
  // (Play starts once the camera is up, and sound can be woken only by the click itself.)
  wakeSound();
  start(cameraSelect.value);
};
function restart(toPlay = false) {
  const id = cameraId;
  tracker.stop();
  stopped('');
  start(id, toPlay);
}
// A new field of view starts the tracker again on it, with a fresh centre. (It is taken when the
// number is settled on, not at each step on the way.)
fovInput.value = fovNow ?? '';
fovInput.addEventListener('change', () => {
  if (!fovInput.checkValidity()) return;
  fovNow = fovInput.value === '' ? undefined : fovInput.valueAsNumber;
  keepCameraFov(fovNow);
  dropCentre();
  if (tracker) restart();
});

const shown = () => !document.hidden && inView;
function pause() {
  tracker.stop();
  paused = true;
  stopped('');
  stateOut.textContent = 'Paused.';
  say('The camera was paused while you were away.');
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
  const asked = tracker, first = !centred, onLock = locking();
  if (!asked) return;
  let taken;
  try {
    taken = await asked.recenter();
  } catch (e) {
    // The tracker stopped before it answered, and the menu is up saying why.
    if (tracker !== asked) return;
    throw e;
  }
  if (tracker === asked && !(taken && onLock)) say(taken ? (first ? 'Tracking.' : 'Recentered.') : "Can't see your head. Try again.", 1800);
}
recenterButton.onclick = recenter;

// Sound is made by the demos from noise and tones. A browser lets a page start it only from a
// click, so the click that starts the camera or play wakes it.
let audio = null;
function wakeSound() {
  audio ??= new AudioContext();
  audio.resume();
}

// Play started with a mouse in a demo that takes it keeps the mouse until Esc gives it back.
// Started with a finger, or where a browser has no way to take the mouse, there are controls over
// the picture instead, and the Menu button ends it.
const canTakeMouse = 'requestPointerLock' in canvas;
const mouseTaken = () => document.pointerLockElement === canvas;
let byFinger = matchMedia('(pointer: coarse)').matches;
addEventListener('pointerdown', (e) => {
  byFinger = e.pointerType !== 'mouse';
  showControls();
}, true);
const showControls = () => document.body.classList.toggle('by-finger', byFinger || !canTakeMouse);
showControls();

// Whether play was asked for from the second button, for when it starts: a browser can refuse the mouse.
let fromSecond = false;
function setPlaying(on) {
  if (on === playing) return;
  playing = on;
  lockAside = !on;
  demo?.onPlay(on, on && fromSecond);
  fromSecond = false;
  menu();
  if (!on) (tracker ? playButton : startButton).focus({ preventScroll: true });
}

async function takeMouse() {
  try {
    await canvas.requestPointerLock({ unadjustedMovement: true });
  } catch (e) {
    // (Not every system hands over the mouse's own movement: what it makes of it serves.)
    if (e.name !== 'NotSupportedError') throw e;
    await canvas.requestPointerLock();
  }
}

// (A browser refuses for a moment after Esc. Some say so by failing the request and some with an
// event. Play started by the camera coming up, or by a demo having loaded, asks for the mouse long
// after the click, and a refusal then is no news: the menu's play button is there.)
let quietRefusal = false;
const mouseKept = () => {
  if (!quietRefusal) say("The browser didn't hand over the mouse. Try again.", 4000);
};
document.addEventListener('pointerlockerror', mouseKept);
function play({ quiet = false, second = false } = {}) {
  wakeSound();
  fromSecond = second;
  if (!demo.takesMouse || byFinger || !canTakeMouse) return setPlaying(true);
  quietRefusal = quiet;
  takeMouse().catch((e) => {
    if (!quiet) console.error(e);
    mouseKept();
  });
}
function openMenu() {
  lockAside = true;
  playNext = false;
  leavePlay();
  menu();
}
function leavePlay() {
  if (mouseTaken()) document.exitPointerLock();
  setPlaying(false);
}
// (The mouse can be handed over after a demo that has no use for it was switched to.)
document.addEventListener('pointerlockchange', () => {
  if (!mouseTaken()) setPlaying(false);
  else if (demo?.takesMouse && tracker) setPlaying(true);
  else document.exitPointerLock();
  menu();
});

playButton.onclick = () => play();
secondButton.onclick = () => play({ second: true });
// (A click on the picture starts play for a mouse once the camera is on. A finger there is
// scrolling the page the demo is shown in, or has just let go of Menu, and starts nothing.)
canvas.addEventListener('click', () => {
  if (!playing && !byFinger && tracker && demo && !graphicsLost) play();
});
canvas.addEventListener('contextmenu', (e) => e.preventDefault());
// (A finger's on the press, not the click: a browser makes no click of a tap while another finger is down.)
menuButton.addEventListener('pointerdown', (e) => {
  if (e.pointerType !== 'mouse') openMenu();
});
menuButton.addEventListener('click', openMenu);

canvas.addEventListener('webglcontextlost', () => {
  graphicsLost = true;
  dropPrepared();
  tracker?.stop();
  paused = false;
  stopped("The browser stopped this page's graphics. Reload the page to carry on.");
  startButton.disabled = playButton.disabled = secondButton.disabled = true;
});

// The demos, and the switch between them. The address's hash names the one shown, so each has an
// address of its own and the browser's Back goes back to the last.
const DEMOS = {
  driving: () => import('./driving.js'),
  shooting: () => import('./shooter.js'),
};
const NAMES = Object.keys(DEMOS);
const links = document.querySelectorAll('nav.demos a');
const asked = () => (NAMES.includes(location.hash.slice(1)) ? location.hash.slice(1) : NAMES[0]);

const stage = {
  renderer,
  canvas,
  stillScene,
  say,
  lesson,
  // (Nothing is played until the tracker has locked on.)
  get playing() {
    return playing && centred;
  },
  get byFinger() {
    return byFinger;
  },
  get centred() {
    return centred;
  },
  get following() {
    return following;
  },
  mouseTaken,
  // The page's sound, or null while it is off or nothing is being played.
  get sound() {
    return audio && playing && $('sound').checked ? audio : null;
  },
};

// Each switch lets go of the last demo's scene before it loads the next, as a phone has no room
// for two. `switches` counts them, so a demo that finishes loading after another was picked goes.
// `playNext` is whether the one loading goes straight into play: it was switched to from play, or
// picked from the menu with the camera on.
let switches = 0, playNext = false, loads = Promise.resolve(), loadFailed = '';
async function show(name) {
  if (name === demoName) return;
  const mine = ++switches;
  if (playing) playNext = true;
  // (Locking on goes on while the next demo loads.)
  const aside = lockAside;
  leavePlay();
  lockAside = aside;
  lesson('');
  const last = demo;
  demo = null;
  demoName = window.headshotDemo.name = name;
  window.headshotDemo.game = null;
  if (last) {
    last.dispose();
    disposeScene(renderer, last.scene);
  }
  renderer.clear();
  document.body.dataset.demo = name;
  for (const link of links) {
    if (link.hash === `#${name}`) link.setAttribute('aria-current', 'page');
    else link.removeAttribute('aria-current');
  }
  loadingOut.hidden = false;
  menu();
  let made;
  try {
    // (After the last one asked for has loaded, and not at all if another has been picked since.)
    loads = loads.catch(() => {}).then(async () => (mine === switches ? (await DEMOS[name]()).create(stage) : null));
    made = await loads;
  } catch (e) {
    if (mine !== switches) return;
    console.error(e);
    window.headshotDemo.error = e.message;
    loadingOut.hidden = true;
    errorOut.textContent = loadFailed = `The demo did not load: ${e.message}`;
    demoName = null;
    if (lockShown()) openMenu();
    else menu();
    return;
  }
  if (!made) return;
  if (mine !== switches) {
    made.dispose();
    return disposeScene(renderer, made.scene);
  }
  demo = made;
  window.headshotDemo.game = made.game;
  loadingOut.hidden = true;
  if (errorOut.textContent === loadFailed) errorOut.textContent = '';
  renderer.freshScale();
  menu();
  if (tracker && playNext) play({ quiet: true });
  playNext = false;
}
for (const link of links) {
  link.addEventListener('click', (e) => {
    if (e.ctrlKey || e.metaKey || e.shiftKey) return;
    if (link.hash !== `#${demoName}`) playNext = !!tracker;
    // (The address does not change for a demo that did not load and is picked again.)
    if (link.hash === location.hash) show(asked());
  });
}
addEventListener('hashchange', () => show(asked()));

addEventListener('keydown', (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
  // (In the menu's sliders, numbers and lists, these keys are theirs.)
  if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
  if (e.code === 'Home') {
    e.preventDefault();
    recenter();
  } else if (locking() && /^(Arrow|Space)/.test(e.code) && !(e.target instanceof HTMLButtonElement)) {
    // (The game's keys scroll no page round it while the game is held.)
    e.preventDefault();
  } else if (e.code === 'Escape' && lockShown() && !mouseTaken()) {
    e.preventDefault();
    openMenu();
  } else if (e.code === 'Escape' && tracker && demo && !demo.takesMouse) {
    e.preventDefault();
    if (playing) leavePlay();
    else play();
  } else if (/^Digit[12]$/.test(e.code)) {
    location.hash = NAMES[e.code.at(-1) - 1];
  }
});

// What the head adds to the view: a turn, and a move from where it is with the head at its centre,
// in radians and metres on three.js's axes. The pose is on OpenTrack's axes, which turn and move
// the other way in yaw and sway.
const AXES = ['x', 'y', 'z', 'yaw', 'pitch', 'roll'];
const want = { x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0 };
const gap = { ...want }, head = { ...want };
let following = 'none', poseTextAt = 0;
function follow(now, dt) {
  const waiting = tracker && !centred;
  const pose = waiting ? null : tracker ? tracker.poseAt(now) : (window.headshotDemo.pose ?? (stillScene ? null : demo.idle(now / 1000)));
  const next = waiting ? 'locking' : !pose ? (tracker ? 'lost' : 'none') : tracker ? 'live' : 'idle';
  if (pose) {
    want.x = -pose.x / 100;
    want.y = pose.y / 100;
    want.z = pose.z / 100;
    want.yaw = -pose.yaw * DEG;
    want.pitch = pose.pitch * DEG;
    want.roll = pose.roll * DEG;
  } else {
    for (const k of AXES) want[k] = 0;
    poseOut.textContent = '';
  }
  // Across a break (the head found, lost or recentred) the view eases over; while the head is
  // followed it is drawn where the tracker says, with nothing added.
  if (next !== following || pose?.recentered) for (const k of AXES) gap[k] = head[k] - want[k];
  following = next;
  const fade = Math.exp(-dt * 5);
  for (const k of AXES) {
    gap[k] *= fade;
    head[k] = want[k] + gap[k];
  }
  // (Held on what is drawn, since a view easing over can be further out than the head is.)
  demo.hold?.(head);
  if (tracker && pose && now - poseTextAt > 100) {
    poseTextAt = now;
    const f = (v) => v.toFixed(1).padStart(6);
    poseOut.textContent = `yaw ${f(pose.yaw)}  pitch ${f(pose.pitch)}  roll ${f(pose.roll)}  deg\nx   ${f(pose.x)}  y     ${f(pose.y)}  z    ${f(pose.z)}  cm`;
  }
}

// Puts the package's lock-on screen up while there is a lock to make, and takes it down for the menu.
function showLock() {
  if (lockScreen && (lockAside || !tracker)) {
    lockScreen.abort();
    lockScreen = null;
  }
  if (lockScreen || !locking()) return;
  const mine = (lockScreen = new AbortController());
  lockOn(tracker, {
    parent: $('lock'),
    signal: mine.signal,
    text: {
      lookingMore: `Make sure the camera can see you.${byFinger ? '' : ' Press Esc for the menu.'}`,
      stuckMore: byFinger ? 'Or open the menu and tap Recenter.' : 'Or press Home to lock on now.',
    },
  }).then(() => {
    if (lockScreen !== mine) return;
    lockScreen = null;
    menu();
  });
}

let then = performance.now();
function frame(now) {
  requestAnimationFrame(frame);
  const gone = (now - then) / 1000, dt = Math.min(Math.max(gone, 0), 0.1);
  then = now;
  if (said && now > saidUntil) unsay();
  showLock();
  if (!demo || graphicsLost) return;
  follow(now, dt);
  if (renderer.fit(gone)) demo.frame(now, dt, head);
}

prepareFirst();
show(asked());
requestAnimationFrame(frame);
// (A page served over plain http, other than from localhost, has no mediaDevices: Start then says why.)
if (navigator.mediaDevices) {
  navigator.mediaDevices.addEventListener('devicechange', showCameras);
  showCameras();
}
