// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// A yard to walk round and shoot in, where the mouse aims the gun and the head looks: the
// view turns and leans with the head while the gun stays where the mouse put it, and a
// reticle marks where the round will land. With the sights up the head goes on looking, and
// a lean takes the gun with the eye. Starting the camera starts play, with a short tutorial
// (tutorial.js) first, and before anything is played the gun follows and shoots a target by
// itself while the view moves on its own or with the head, to show the two apart. The yard and its rules are
// world.js, the sights ads.js, the drawing render.js, and this is the page, the tracker, the
// controls and the gun.

import { CentreRefusedError, listCameras, startHeadTracker } from '../dist/index.js';
import { AdsFade, scaleAngleForZoom, scaleLeanForZoom, splitLean } from './ads.js';
import { createRenderer, EYE_RELIEF, GUN_DROP, GUN_SIDE, MUZZLE, SIGHTS_DROP } from './render.js';
import { cameraFov, cameraHandedOn, dropCentre, handCameraOn, keepCentre, keptCentre, poseReadsControl, remember, remembered, showLabs, smoothingControls } from './shared.js';
import { aimGun, barrelFrom, gunOn, lessonText, startLesson, updateLesson } from './tutorial.js';
import { castRay, eyeOf, knockDown, movePlayer, moveTargets, newPlayer, newTargets, TARGET_HEIGHT } from './world.js';

const DEG = Math.PI / 180;
const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
const params = new URLSearchParams(location.search);
const stillScene = matchMedia('(prefers-reduced-motion: reduce)').matches;

const canvas = document.getElementById('view');
const state = document.getElementById('state');
const poseOut = document.getElementById('pose');
const hint = document.getElementById('hint');
const note = document.getElementById('note');
const panel = document.getElementById('panel');
const errorOut = document.getElementById('error');
const lastRunOut = document.getElementById('last-run');
const startButton = document.getElementById('start');
const playButton = document.getElementById('play');
const lessonButton = document.getElementById('lesson');
const recenterButton = document.getElementById('recenter');
const stopButton = document.getElementById('stop');
const cameraPick = document.getElementById('camera-pick');
const cameraSelect = document.getElementById('camera');
const speed = document.getElementById('speed');
const soundOn = document.getElementById('sound');
const reticle = document.getElementById('reticle');
const touchControls = document.getElementById('touch');
const stick = document.getElementById('stick');
const roundsOut = document.getElementById('rounds');
const hitsOut = document.getElementById('hits');

// The menu's smoothing, kept in this browser so that a reload keeps what was chosen.
const smoothing = smoothingControls((s) => tracker?.setSmoothing(s));
const poseReads = poseReadsControl((reads) => tracker?.setPoseReads(reads));

let renderer;
try {
  renderer = createRenderer(canvas);
} catch (e) {
  errorOut.textContent = e.message;
  startButton.disabled = playButton.disabled = true;
  throw e;
}

const player = newPlayer();
let targets = newTargets();
// Where the gun points: the mouse turns this and nothing else does.
const aim = { yaw: 0, pitch: 0 };
const MAGAZINE = 30, RATE = 10, RELOAD = 1.5, RANGE = 300;
// `kick` is how far the last rounds have thrown the aim up, `recoil` and `flash` how much of
// the last round's jolt and light are left, 1 to 0.
const weapon = { rounds: MAGAZINE, wait: 0, reloading: 0, kick: 0, recoil: 0, flash: 0 };
const game = { player, aim, weapon, targets, hits: 0, shots: 0, lesson: null };
const tracers = [], marks = [];
function useTargets(list) {
  targets = game.targets = list;
}

// The tutorial runs while `lesson` is set. Until the first play the gun shoots by itself (unless
// the system asks for reduced motion).
let lesson = null, lessonDone = false, attract = true;

// For a script driving the page.
window.headshotDemo = { tracker: null, error: null, game };

let tracker = null;
let centred = false;
// The camera is let go while the demo is out of sight (its tab hidden, the window minimised, or the demo scrolled
// out of view in the page it is shown in), and Resume camera opens it again on the centre it had. The centre is
// kept for the visit (shared.js), so another demo opened from the menu starts on it too.
let paused = false;
let inView = true;
let hintUntil = 0;
const HOLD_STILL = 'Hold your head still for a moment to set the centre. Leaning starts then.';

// A message is said on the menu while that is up, as the menu covers the top of a low window,
// and along the top during play.
let playing = false;
let said = '';
// What the tutorial says shows along the top while nothing else is said there.
let lessonWords = '';
function showSaid() {
  const shown = said || lessonWords;
  if (hint.textContent !== shown) hint.textContent = shown;
  note.textContent = said;
  hint.hidden = !shown || !playing;
  hint.classList.toggle('lesson', !said && !!lessonWords);
  // (What is said is read out from the menu's line; the tutorial's words only from here.)
  hint.setAttribute('aria-hidden', String(!!said));
  note.hidden = !said;
}
function say(text, forMs) {
  said = text;
  hintUntil = forMs ? performance.now() + forMs : Infinity;
  showSaid();
}
function unsay() {
  said = '';
  showSaid();
}

// The menu is up whenever the game is not being played. It offers the camera until one is
// started, and then what to do with it.
function menu() {
  panel.hidden = playing;
  document.body.classList.toggle('playing', playing);
  showSaid();
  touchControls.hidden = !playing || document.pointerLockElement === canvas;
  startButton.hidden = !!tracker;
  startButton.textContent = paused ? 'Resume camera' : 'Start camera to begin';
  playButton.hidden = recenterButton.hidden = stopButton.hidden = lessonButton.hidden = !tracker;
  playButton.textContent = lesson ? 'Carry on' : lessonDone ? 'Play' : 'Start the tutorial';
  lessonButton.textContent = lesson || !lessonDone ? 'Skip the tutorial' : 'Tutorial again';
}

function beginLesson() {
  freshGun();
  lesson = game.lesson = startLesson(player, aim, centred);
  useTargets(lesson.targets);
}

function endLesson() {
  lesson = game.lesson = null;
  lessonWords = '';
  useTargets(newTargets());
}

// Browsers list cameras only once the page has been let use one, so the choice shows after the first start.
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
  trailEnded(message);
  tracker = null;
  if (!paused) dropCentre();
  // (Paused, the tutorial waits for the camera to come back.)
  if (lesson && !paused) endLesson();
  window.headshotDemo.tracker = null;
  unsay();
  poseOut.textContent = '';
  state.textContent = 'Not started.';
  errorOut.textContent = message;
  if (navigator.mediaDevices) showCameras();
  startButton.disabled = false;
  // An error is said on the menu, so the game gives way to it.
  if (message) leavePlay();
  menu();
  if (!playing) startButton.focus({ preventScroll: true });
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
  const box = s.head_box ? Math.round(s.head_box.bottom - s.head_box.top) : null;
  trail.seconds.push({
    t: Math.round((Date.now() - trail.from) / 1000),
    doing: lesson ? `tutorial ${lesson.step}` : playing ? 'play' : 'menu',
    tracking: s.tracking,
    hz: Math.round(s.rate_hz),
    poseMs: Math.round(s.pose_ms),
    frame: `${s.frame_width}x${s.frame_height}`,
    screen: screen.orientation?.angle ?? null,
    head: box,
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
  const how = lastRun.error ? 'stopped on an error' : 'ended by itself';
  const why = lastRun.error ? ` (${lastRun.error})` : '';
  const last = lastRun.seconds.at(-1);
  if (!last) return `The last run ${how} ${lastRun.backend ? 'before its first second was kept' : 'while the tracker was loading'}, ${Math.round((lastRun.at - lastRun.from) / 1000)} s after Start was pressed${why}.`;
  const at = lastRun.seconds.map((x) => `${x.t} s ${x.doing}, ${x.tracking ? 'tracking' : 'no head'}, ${x.hz} Hz, pose ${x.poseMs} ms, head ${x.head ?? '-'} px, ${x.frame}, screen ${x.screen ?? '?'} deg${x.tilt ? `, ${x.tilt}` : ''}`);
  return `The last run (${lastRun.backend}) ${how} about ${last.t + 1} s after Start was pressed${why}. Its last seconds:\n${at.join('\n')}`;
}

function failed(e) {
  console.error(e);
  window.headshotDemo.error = e.message;
  // (The browser was let use the camera but the system would not open it.)
  const unreadable = e.message.includes('NotReadableError');
  if (e instanceof CentreRefusedError) dropCentre();
  stopped(unreadable ? `${e.message}. Another program may have the camera open: close it and start again.` : e.message);
}

let statusAt = 0;
let tilt = '';
/** The camera's tilt as the status line shows it, once measured. */
const tiltSaid = (t) => ('measuring' in t ? 'levelling...' : 'error' in t ? 'camera tilt not measured' : `camera pitch ${t.pitchDeg.toFixed(1)}, roll ${t.rollDeg.toFixed(1)} deg${'source' in t ? ' (gravity)' : ''}`);
function onPose() {
  const now = performance.now();
  const s = tracker?.status;
  if (!s || now - statusAt < 250) return;
  statusAt = now;
  const where = tracker.backend === 'wasm' ? `wasm, ${tracker.simd} SIMD, ${tracker.cpuWorkers} workers` : tracker.backend;
  state.textContent = `${where} | ${s.tracking ? 'tracking' : 'no head in view'} | ${s.rate_hz.toFixed(0)} Hz, paced to ${s.pace_hz.toFixed(0)}, camera ${s.camera_hz === null ? '?' : s.camera_hz.toFixed(0)} | pose net ${s.pose_ms.toFixed(1)} ms | camera to pose ${s.latency_p50_ms.toFixed(0)} ms | frame ${s.frame_width}x${s.frame_height}, screen ${screen.orientation?.angle ?? '?'} deg${tilt}`;
}

startButton.onclick = async () => {
  startButton.disabled = true;
  // (Play starts once the camera is up, and sound can be woken only by the click itself. It is
  // heard only in play.)
  wakeSound();
  errorOut.textContent = '';
  window.headshotDemo.error = null;
  state.textContent = 'Loading the tracker and opening the camera...';
  const cameraId = cameraSelect.value, fovDeg = cameraFov();
  // (A centre is kept with its camera: another camera starts afresh.)
  const centre = keptCentre(cameraId, fovDeg);
  centred = centre !== undefined;
  unsay();
  tilt = '';
  trailBegun();
  let started;
  try {
    started = await startHeadTracker({
      backend: params.get('backend') ?? 'wasm',
      cameraId: cameraId || undefined,
      centre,
      fovDeg,
      smoothing: smoothing(),
      poseReads: poseReads(),
      onPose,
      onCentre: (c) => {
        keepCentre(c, cameraId, fovDeg);
        centred = true;
        if (hintUntil === Infinity) unsay();
      },
      onCameraTilt: (t) => (tilt = ` | ${tiltSaid(t)}`),
      onError: failed,
    });
  } catch (e) {
    failed(e);
    return;
  }
  // (The graphics went while it loaded, and the menu says so.)
  if (graphicsLost) return started.stop();
  tracker = started;
  trail.backend = tracker.backend;
  // (The menu could be changed while it loaded.)
  tracker.setSmoothing(smoothing());
  tracker.setPoseReads(poseReads());
  paused = false;
  window.headshotDemo.tracker = tracker;
  cameraPick.hidden = true;
  menu();
  if (!centred) say(HOLD_STILL);
  if (!shown()) return pause();
  playButton.focus({ preventScroll: true });
  startPlay(true);
};

const shown = () => !document.hidden && inView;
function pause() {
  tracker.stop();
  paused = true;
  stopped('');
  leavePlay();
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
  stopped('');
};

async function recenter() {
  const asked = tracker;
  if (!asked) return;
  let taken;
  try {
    taken = await asked.recenter();
  } catch (e) {
    // The tracker stopped before it answered, and the menu is up saying why.
    if (tracker !== asked) return;
    throw e;
  }
  if (tracker === asked) say(taken ? 'Centred.' : 'No head seen in time to centre on.', 1800);
}
recenterButton.onclick = recenter;

// Sound, made here from noise and tones. A browser lets a page start it only from a click,
// so the click that starts play wakes it.
let audio = null, noise = null;
function wakeSound() {
  if (!audio) {
    audio = new AudioContext();
    noise = audio.createBuffer(1, Math.ceil(audio.sampleRate * 0.3), audio.sampleRate);
    const samples = noise.getChannelData(0);
    for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1;
  }
  audio.resume();
}

// Plays `source` through `heard` from `after` from now, fading to nothing over `lasts`.
function fading(source, heard, lasts, level, after) {
  const from = audio.currentTime + after, gain = audio.createGain();
  gain.gain.setValueAtTime(level, from);
  gain.gain.exponentialRampToValueAtTime(0.001, from + lasts);
  heard.connect(gain).connect(audio.destination);
  source.start(from);
  source.stop(from + lasts);
  return from;
}

function tone(pitch, falls, lasts, level, after = 0) {
  const source = audio.createOscillator();
  source.type = 'triangle';
  const from = fading(source, source, lasts, level, after);
  source.frequency.setValueAtTime(pitch, from);
  source.frequency.exponentialRampToValueAtTime(falls, from + lasts);
}

function hiss(bright, lasts, level, after = 0) {
  const source = audio.createBufferSource(), filter = audio.createBiquadFilter();
  source.buffer = noise;
  filter.type = 'lowpass';
  filter.frequency.value = bright;
  fading(source, source.connect(filter), lasts, level, after);
}

const SOUNDS = {
  shot() {
    hiss(2600, 0.14, 0.3);
    tone(170, 50, 0.1, 0.3);
  },
  hit() {
    tone(1320, 1320, 0.22, 0.1, 0.04);
    tone(1980, 1980, 0.16, 0.05, 0.04);
  },
  reload() {
    hiss(3000, 0.04, 0.15, 0.1);
    hiss(4500, 0.05, 0.2, RELOAD - 0.2);
  },
};
function sound(name) {
  if (audio && soundOn.checked && playing) SOUNDS[name]();
}

// Play started with a mouse takes the mouse, so that it turns the aim however far it travels,
// and Esc gives it back. Started with a finger, or where a browser has no way to take the
// mouse, it puts thumb controls over the picture, and their Menu button ends it.
const canTakeMouse = 'requestPointerLock' in canvas;
let byFinger = false;
addEventListener('pointerdown', (e) => (byFinger = e.pointerType === 'touch'), true);
const keys = new Set();
let firing = false;
// The sights are up from one press of the right button, or of Sights, to the next: a toggle, so a
// trackpad can fire with the sights up.
let sightsHeld = false;
// The fingers turning the aim, each with where it last was, and the one walking, with where
// it went down and how far it has pushed, -1 to 1 each way.
const aiming = new Map();
const walking = { finger: null, fromX: 0, fromY: 0, right: 0, forward: 0 };

function liftStick() {
  walking.finger = null;
  walking.right = walking.forward = 0;
  stick.hidden = true;
}

// What starting play does to the game, run once play has started: a browser can refuse the mouse.
let onPlay = null;
function setPlaying(on) {
  playing = on;
  if (on && onPlay) {
    onPlay();
    onPlay = null;
  }
  keys.clear();
  firing = sightsHeld = false;
  aiming.clear();
  liftStick();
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

// (A browser refuses for a moment after Esc. Some say so by failing the request and some with
// an event. Play started by the camera coming up asks for the mouse long after the click, and
// a refusal then is no news: the menu's play button is there.)
let quietRefusal = false;
const mouseKept = () => {
  if (!quietRefusal) say('The browser kept the mouse this time. Try again.', 4000);
};
document.addEventListener('pointerlockerror', mouseKept);
function freshGun() {
  Object.assign(weapon, { rounds: MAGAZINE, wait: 0, reloading: 0, kick: 0, recoil: 0, flash: 0 });
  tracers.length = marks.length = 0;
}

// Starts play, and once it has started, ends the show, then does `then`. `quiet`: a refused
// mouse is not said.
function play(then, quiet = false) {
  wakeSound();
  onPlay = () => {
    if (attract) {
      attract = false;
      freshGun();
      game.hits = game.shots = 0;
      useTargets(newTargets());
      Object.assign(aim, { yaw: 0, pitch: 0 });
    }
    then?.();
  };
  if (byFinger || !canTakeMouse) setPlaying(true);
  else {
    quietRefusal = quiet;
    takeMouse().catch((e) => {
      console.error(e);
      mouseKept();
    });
  }
}

function leavePlay() {
  if (document.pointerLockElement === canvas) document.exitPointerLock();
  else if (playing) setPlaying(false);
}

// The tutorial starts on the first play with the camera on, and the menu's second button
// skips it or runs it again.
const startPlay = (quiet) =>
  play(() => {
    if (!lesson && !lessonDone) beginLesson();
  }, quiet);
playButton.onclick = () => startPlay();
lessonButton.onclick = () =>
  play(() => {
    if (lesson || !lessonDone) {
      lessonDone = true;
      if (lesson) endLesson();
    } else beginLesson();
  });
// (A click on the picture starts play for a mouse once the camera is on. A finger there is
// scrolling the page the demo is shown in, or has just let go of Menu, and starts nothing.)
canvas.addEventListener('click', () => {
  if (!playing && !byFinger && tracker && !graphicsLost) startPlay();
});
// (On the press, not the click: a browser makes no click of a tap while another finger is down.)
document.getElementById('menu').addEventListener('pointerdown', () => setPlaying(false));
document.addEventListener('pointerlockchange', () => setPlaying(document.pointerLockElement === canvas));
let graphicsLost = false;
canvas.addEventListener('webglcontextlost', () => {
  graphicsLost = true;
  tracker?.stop();
  paused = false;
  stopped('The browser took the graphics away from this page. Load it again to go on.');
  startButton.disabled = playButton.disabled = true;
});

// How far the aim turns for one count of the mouse, and for a finger's drag across one pixel,
// at the menu's middle speed.
const MOUSE_TURN = 0.045 * DEG, FINGER_TURN = 0.25 * DEG, AIM_LIMIT = 85 * DEG;
function turnAim(x, y, each) {
  const turn = each * speed.valueAsNumber;
  aim.yaw -= x * turn;
  aim.pitch = clamp(aim.pitch - y * turn, -AIM_LIMIT, AIM_LIMIT);
}
document.addEventListener('mousemove', (e) => {
  if (document.pointerLockElement === canvas) turnAim(e.movementX, e.movementY, MOUSE_TURN);
});
// (Only while the mouse is taken: a finger's tap is given to the page as a mouse's too.)
canvas.addEventListener('mousedown', (e) => {
  if (document.pointerLockElement !== canvas) return;
  if (e.button === 0) firing = true;
  if (e.button === 2) sightsHeld = !sightsHeld;
});
addEventListener('mouseup', (e) => {
  if (document.pointerLockElement !== canvas) return;
  if (e.button === 0) firing = false;
});

function aimWith(e) {
  aiming.set(e.pointerId, [e.clientX, e.clientY]);
  e.currentTarget.setPointerCapture(e.pointerId);
}
function aimMoved(e) {
  const last = aiming.get(e.pointerId);
  if (!last) return;
  turnAim(e.clientX - last[0], e.clientY - last[1], FINGER_TURN);
  last[0] = e.clientX;
  last[1] = e.clientY;
}
// While the mouse is not taken, the first finger down on the left half walks: the stick is
// wherever it went down. (A mouse or a pen pressed there does the same.)
const STICK = 46;
canvas.addEventListener('pointerdown', (e) => {
  if (!playing || document.pointerLockElement === canvas) return;
  if (walking.finger !== null || e.clientX > canvas.clientWidth / 2) return aimWith(e);
  walking.finger = e.pointerId;
  walking.fromX = e.clientX;
  walking.fromY = e.clientY;
  canvas.setPointerCapture(e.pointerId);
  stick.style.transform = `translate(${e.clientX}px, ${e.clientY}px)`;
  stick.firstElementChild.style.transform = '';
  stick.hidden = false;
});
canvas.addEventListener('pointermove', (e) => {
  if (e.pointerId !== walking.finger) return aimMoved(e);
  const x = (e.clientX - walking.fromX) / STICK, y = (e.clientY - walking.fromY) / STICK, reach = Math.max(1, Math.hypot(x, y));
  walking.right = x / reach;
  walking.forward = -y / reach;
  stick.firstElementChild.style.transform = `translate(${walking.right * STICK}px, ${-walking.forward * STICK}px)`;
});
const fireButton = document.getElementById('fire');
fireButton.addEventListener('pointerdown', (e) => {
  firing = true;
  aimWith(e);
});
fireButton.addEventListener('pointermove', aimMoved);
for (const lifted of ['pointerup', 'pointercancel']) {
  canvas.addEventListener(lifted, (e) => {
    if (e.pointerId === walking.finger) liftStick();
    else aiming.delete(e.pointerId);
  });
  fireButton.addEventListener(lifted, (e) => {
    firing = false;
    aiming.delete(e.pointerId);
  });
}
document.getElementById('jump').addEventListener('pointerdown', () => (player.jumpWanted = 0.12));
const sightsButton = document.getElementById('sights');
sightsButton.addEventListener('pointerdown', () => (sightsHeld = !sightsHeld));
canvas.addEventListener('contextmenu', (e) => e.preventDefault());

// Keys by where they sit, so the four under the left hand walk on any layout.
const GAME_KEYS = new Set(['KeyW', 'KeyA', 'KeyS', 'KeyD', 'Space', 'ShiftLeft', 'ShiftRight', 'KeyC', 'KeyR']);
addEventListener('keydown', (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  // (In the menu's slider and its camera list, Home is theirs.)
  if (e.code === 'Home' && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement)) {
    e.preventDefault();
    if (!e.repeat) recenter();
    return;
  }
  if (!playing || !GAME_KEYS.has(e.code)) return;
  e.preventDefault();
  keys.add(e.code);
  if (e.repeat) return;
  if (e.code === 'Space') player.jumpWanted = 0.12;
  if (e.code === 'KeyR') reload();
});
addEventListener('keyup', (e) => keys.delete(e.code));
addEventListener('blur', () => {
  keys.clear();
  firing = sightsHeld = false;
});

const AXES = ['x', 'y', 'z', 'yaw', 'pitch', 'roll'];
const want = { x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0 };
const gap = { ...want };
// What the head adds to the view: a turn on top of the aim, and a lean away from where the
// eye is with the head straight.
const view = { ...want };
let following = 'none';

// The pose is on OpenTrack's axes, which turn and move the other way in yaw and sway. The view
// turns one to one with the head. Leaning is one to one too, as far as keeps the eye inside
// the player's own width, so that it cannot pass through a wall the player stands against.
const LEAN = 0.2;
function face(pose) {
  want.x = -pose.x / 100;
  want.y = pose.y / 100;
  want.z = pose.z / 100;
  want.yaw = -pose.yaw * DEG;
  want.pitch = pose.pitch * DEG;
  want.roll = pose.roll * DEG;
}

// Before anything is started the view sways by itself, to show what a head would do.
function idlePose(t) {
  return {
    x: 5 * Math.sin(t * 0.27),
    y: 1.5 * Math.sin(t * 0.4),
    z: 4 * Math.sin(t * 0.21),
    yaw: 11 * Math.sin(t * 0.45) + 4 * Math.sin(t * 1.1),
    pitch: 4 * Math.sin(t * 0.31),
    roll: 2.5 * Math.sin(t * 0.5 + 1),
  };
}

let poseTextAt = 0;
function follow(now, dt) {
  const pose = tracker ? tracker.poseAt(now) : playing || stillScene ? null : idlePose(now / 1000);
  const next = !pose ? (tracker ? 'lost' : 'none') : tracker ? 'live' : 'idle';
  if (pose) face(pose);
  else {
    for (const k of AXES) want[k] = 0;
    poseOut.textContent = '';
  }
  // Across a break (the head found, lost or recentred) the view eases over; while the head is
  // followed it is drawn where the tracker says, with nothing added.
  if (next !== following || pose?.recentered) for (const k of AXES) gap[k] = view[k] - want[k];
  following = next;
  const fade = Math.exp(-dt * 5);
  for (const k of AXES) {
    gap[k] *= fade;
    view[k] = want[k] + gap[k];
  }
  // (Held on what is drawn, since a view easing over can be further out than the head is.)
  const reach = Math.hypot(view.x, view.z);
  if (reach > LEAN) {
    view.x *= LEAN / reach;
    view.z *= LEAN / reach;
  }
  view.y = clamp(view.y, -0.3, 0.3);
  if (tracker && pose && now - poseTextAt > 100) {
    poseTextAt = now;
    const f = (v) => v.toFixed(1).padStart(6);
    poseOut.textContent = `yaw ${f(pose.yaw)}  pitch ${f(pose.pitch)}  roll ${f(pose.roll)}  deg\nx   ${f(pose.x)}  y     ${f(pose.y)}  z    ${f(pose.z)}  cm`;
  }
  if (now > hintUntil) {
    if (tracker && !centred) say(HOLD_STILL);
    else if (said) unsay();
  }
}

// The unit axes of an eye turned by `yaw` about the world's up, then `pitch` about its own
// right, then `roll` about the line it looks down. It looks down -back.
function axes(yaw, pitch, roll) {
  const cy = Math.cos(yaw), sy = Math.sin(yaw), cp = Math.cos(pitch), sp = Math.sin(pitch), cr = Math.cos(roll), sr = Math.sin(roll);
  return {
    right: [cy * cr + sy * sp * sr, cp * sr, -sy * cr + cy * sp * sr],
    up: [-cy * sr + sy * sp * cr, cp * cr, sy * sr + cy * sp * cr],
    back: [sy * cp, -sp, cy * cp],
  };
}
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

// The round flies down the barrel's line, along the aim, and lands on the first thing in its
// way, so whichever way the head leans the barrel points at where it lands. The gun is held
// from the body's eye, which is the eye's place with the head straight, and with the sights up
// the part of the lean across the aim, `rig`, as well.
const rig = [0, 0, 0];
function shot() {
  const gun = axes(aim.yaw, aim.pitch + weapon.kick, 0), body = eyeOf(player).map((v, k) => v + rig[k]);
  const from = body.map((v, k) => v + gun.right[k] * held.side + gun.up[k] * held.drop);
  const along = [-gun.back[0], -gun.back[1], -gun.back[2]];
  const hit = castRay(from, along, targets, RANGE);
  return { body, from, gun, hit, lands: from.map((v, k) => v + along[k] * hit.distance) };
}

function reload() {
  if (weapon.reloading > 0 || weapon.rounds === MAGAZINE) return;
  weapon.reloading = RELOAD;
  sound('reload');
}

let time = 0, struckUntil = 0;
function fire(now) {
  const { from, gun, hit, lands } = shot();
  weapon.rounds--;
  weapon.wait = 1 / RATE;
  game.shots++;
  tracers.push({ from: from.map((v, k) => v + gun.back[k] * MUZZLE), to: lands, age: 0, lasts: 0.07 });
  if (hit.target) {
    knockDown(hit.target, time);
    game.hits++;
    struckUntil = now + 160;
    sound('hit');
  } else if (hit.normal) {
    marks.push({ at: lands, normal: hit.normal, age: 0, lasts: 8 });
    if (marks.length > 40) marks.shift();
  }
  weapon.kick += 0.55 * DEG;
  weapon.recoil = weapon.flash = 1;
  sound('shot');
}

const input = { forward: 0, right: 0, yaw: 0, sprint: false, crouch: false };
let stride = 0;
// Before the first play the gun follows the far target that slides along the north wall and
// fires a burst at it now and then, when nothing stands in the way, whatever the view is doing.
function attractTrigger() {
  const t = targets[0], eye = eyeOf(player), centre = [t.x, t.y + TARGET_HEIGHT, t.z];
  Object.assign(aim, aimGun(eye, centre, held.side, held.drop));
  const from = barrelFrom(eye, aim, held.side, held.drop), to = centre.map((v, k) => v - from[k]), far = Math.hypot(...to);
  return time % 2.5 < 0.25 && castRay(from, to.map((v) => v / far), [t], RANGE).target === t;
}

function advance(now, dt) {
  time += dt;
  // The tutorial keeps the player where it put them.
  const kept = lesson && lesson.step !== 'free';
  input.forward = kept ? 0 : keys.has('KeyW') - keys.has('KeyS') + walking.forward;
  input.right = kept ? 0 : keys.has('KeyD') - keys.has('KeyA') + walking.right;
  input.yaw = aim.yaw;
  input.sprint = keys.has('ShiftLeft') || keys.has('ShiftRight');
  input.crouch = !kept && keys.has('KeyC');
  if (kept) player.jumpWanted = 0;
  movePlayer(player, input, dt);
  if (player.grounded) stride += Math.hypot(player.vx, player.vz) * dt;
  moveTargets(targets, time, dt);

  const trigger = attract ? !stillScene && attractTrigger() : firing;
  weapon.wait -= dt;
  weapon.kick *= Math.exp(-dt * 9);
  weapon.recoil *= Math.exp(-dt * 18);
  weapon.flash = Math.max(0, weapon.flash - dt / 0.05);
  if (weapon.reloading > 0) {
    weapon.reloading -= dt;
    if (weapon.reloading <= 0) weapon.rounds = MAGAZINE;
  } else if (trigger && weapon.wait <= 0) {
    if (weapon.rounds > 0) fire(now);
    else reload();
  }
  for (const list of [tracers, marks]) {
    for (const each of list) each.age += dt;
    while (list.length && list[0].age >= list[0].lasts) list.shift();
  }
}

let roundsText = '', hitsText = '';
function showCounts() {
  const rounds = weapon.reloading > 0 ? 'reloading' : `${weapon.rounds} / ${MAGAZINE}`, hits = `${game.hits} hit${game.hits === 1 ? '' : 's'}`;
  if (rounds !== roundsText) roundsOut.textContent = roundsText = rounds;
  if (hits !== hitsText) hitsOut.textContent = hitsText = hits;
}

// Aiming down the sights is the mods' default mode, sights locked: the head turns the view
// as it does at the hip, and the part of a lean across the aim is handed from the view to the
// body as the sights come up, so the gun and the round come with the eye and the sights stay
// lined up on it. The view zooms in, and the head's turn and the lean across the view are
// scaled down to move the picture as far as they do at the hip.
const ZOOM = 1.5;
const sights = new AdsFade();
// Where the gun is held from the eye.
const held = { side: GUN_SIDE, drop: GUN_DROP };

let then = performance.now();
function frame(now) {
  requestAnimationFrame(frame);
  const dt = Math.min((now - then) / 1000, 0.1);
  then = now;
  // (The gun comes down to be reloaded.)
  const sightsWanted = sightsHeld && weapon.reloading <= 0;
  const up = 1 - sights.update(sightsWanted, now);
  game.sights = up;
  sightsButton.classList.toggle('on', sightsHeld);
  held.side = GUN_SIDE * (1 - up);
  held.drop = GUN_DROP + (SIGHTS_DROP - GUN_DROP) * up;
  advance(now, dt);
  follow(now, dt);
  showCounts();
  const { width, height } = renderer.resize();
  if (!width || !height) return;

  // The picture is 104 degrees from corner to corner at the hip.
  const zoom = 1 / (1 + (ZOOM - 1) * up);
  const diagonal = (Math.tan(52 * DEG) * zoom) / Math.hypot(width, height);
  // The head's turn goes on top of the aim as cameraunlock-core's games compose it: yaw about
  // the world's up, the two pitches added and held short of straight up and down, and roll
  // about the line of sight.
  const camera = axes(aim.yaw + scaleAngleForZoom(view.yaw, zoom), clamp(aim.pitch + weapon.kick + scaleAngleForZoom(view.pitch, zoom), -Math.PI / 2, Math.PI / 2), view.roll);
  // The lean is in the frame of the body, which turns with the aim, and is split along the
  // round's line.
  const cos = Math.cos(aim.yaw), sin = Math.sin(aim.yaw);
  const lean = scaleLeanForZoom([cos * view.x + sin * view.z, view.y, -sin * view.x + cos * view.z], camera.back, zoom);
  const share = splitLean(lean, axes(aim.yaw, aim.pitch + weapon.kick, 0).back.map((v) => -v), up, EYE_RELIEF);
  rig.splice(0, 3, ...share.rig);
  const { body, from, hit, lands } = shot();
  camera.eye = body.map((v, k) => v + share.camera[k]);
  camera.tanX = width * diagonal;
  camera.tanY = height * diagonal;

  // The reticle goes where the round will land, as this eye sees that point: the line from
  // the eye the picture is drawn from to the point, on the axes the picture is drawn with.
  // The eye has leaned away from where the round starts, so the place on the screen depends
  // on how far off the point is, and a turn of the head carries it across the screen.
  const to = lands.map((v, k) => v - camera.eye[k]), depth = -dot(to, camera.back);
  const x = dot(to, camera.right) / depth / camera.tanX, y = dot(to, camera.up) / depth / camera.tanY;
  // The sights take its place as they come up.
  reticle.hidden = !(depth > 0.1 && Math.abs(x) <= 1 && Math.abs(y) <= 1) || up === 1;
  reticle.style.opacity = 1 - up;
  reticle.style.transform = `translate(${((x + 1) / 2) * canvas.clientWidth}px, ${((1 - y) / 2) * canvas.clientHeight}px)`;
  reticle.classList.toggle('struck', now < struckUntil);
  game.reticle = reticle.hidden ? null : { x, y, on: hit.target ? 'target' : hit.normal ? 'box' : 'sky' };

  const gunAxes = axes(aim.yaw, aim.pitch + weapon.kick, 0);
  // (The gun's line for the tutorial leaves out the kick, which a burst would carry off the target.)
  const steadyGun = axes(aim.yaw, aim.pitch, 0).back.map((v) => -v);
  if (lesson && playing) {
    const look = camera.back.map((v) => -v);
    if (updateLesson(lesson, { centred, eye: camera.eye, look, from, gun: steadyGun }, player, aim, dt)) {
      useTargets(lesson.targets);
      firing = false;
      if (lesson.step === 'free') {
        const words = lessonText(lesson, byFinger, false);
        lessonDone = true;
        endLesson();
        say(words, 6000);
      }
    }
  }
  if (lesson) {
    const away = (lesson.step === 'left' || lesson.step === 'right') && !gunOn(lesson, from, steadyGun);
    const words = following === 'lost' ? "The camera can't see your head." : lessonText(lesson, byFinger, away);
    if (words !== lessonWords) {
      lessonWords = words;
      showSaid();
    }
  }

  // The gun kicks up and back with each round, dips out of the way while it is reloaded, and
  // rocks with the walk.
  const done = 1 - weapon.reloading / RELOAD, lowered = weapon.reloading > 0 ? Math.min(1, done / 0.2, (1 - done) / 0.2) : 0;
  // (Held to the eye it rocks less.)
  const dip = lowered * lowered * (3 - 2 * lowered), pace = (stillScene ? 0 : Math.min(Math.hypot(player.vx, player.vz) / 4.5, 1.5)) * (1 - 0.8 * up);
  renderer.draw({
    camera,
    targets,
    marks,
    tracers,
    time,
    flash: weapon.flash,
    gun: {
      eye: body,
      yaw: aim.yaw,
      pitch: aim.pitch + weapon.kick,
      side: held.side,
      drop: held.drop,
      tilt: weapon.recoil * 0.05 - dip * 0.7,
      slide: weapon.recoil * 0.03,
      sway: [Math.sin(stride * 3.4) * 0.006 * pace, -Math.abs(Math.cos(stride * 3.4)) * 0.006 * pace - dip * 0.1],
    },
    lights: lesson?.lights,
    // A faint beam shows where the gun points through the tutorial and the show before it.
    laser: lesson || attract ? { from: from.map((v, k) => v + gunAxes.back[k] * MUZZLE), to: lands } : null,
  });
}
menu();
function tellLastRun() {
  lastRunOut.textContent = toldLastRun();
  lastRunOut.hidden = !lastRunOut.textContent;
}
// (A browser with no locks has no other tab's run to tell apart: pages without a secure context have neither locks nor a camera.)
if (navigator.locks) navigator.locks.request(TRAIL, { ifAvailable: true }, (free) => free && tellLastRun());
else tellLastRun();
requestAnimationFrame(frame);
showLabs(false);
handCameraOn(() => (tracker ? cameraSelect.value : null));
// (A page served over plain http, other than from localhost, has no mediaDevices: Start then says why.)
if (navigator.mediaDevices) {
  navigator.mediaDevices.addEventListener('devicechange', showCameras);
  // A demo opened from another with the camera on starts it on the same camera. (Play then waits
  // for a click, as the browser gives the mouse only to one.)
  const handed = cameraHandedOn();
  showCameras().then((cameras) => {
    if (handed === null || tracker || startButton.disabled) return;
    cameraSelect.value = cameras.some((c) => c.id === handed) ? handed : '';
    startButton.onclick();
  });
}
