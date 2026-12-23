// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// A yard to walk round and shoot in, where the mouse aims the gun and the head looks: the view
// turns and leans with the head while the gun stays where the mouse put it, and a reticle marks
// where the round will land. With the sights up the head goes on looking, and a lean takes the gun
// with the eye. Play starts with a short tutorial (tutorial.js), and before anything is played the
// gun follows and shoots a target by itself while the view moves on its own, to show the two apart.
// Once the camera is on the gun points ahead and holds still, so only the head moves the view. The yard and its rules are world.js, the sights ads.js, the drawing
// shooter-view.js, and this is the controls, the gun and the head on top of the aim.

import { AdsFade, scaleAngleForZoom, scaleLeanForZoom, splitLean } from './ads.js';
import { EYE_RELIEF, GUN_DROP, GUN_SIDE, MUZZLE, SIGHTS_DROP } from './gun.js';
import { createView } from './shooter-view.js';
import { aimGun, barrelFrom, gunOn, lessonText, startLesson, updateLesson } from './tutorial.js';
import { castRay, eyeOf, floorAt, knockDown, movePlayer, moveTargets, newPlayer, newTargets, TARGET_HEIGHT } from './world.js';

const DEG = Math.PI / 180;
const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const $ = (id) => document.getElementById(id);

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

export async function create(stage) {
  const { canvas, stillScene } = stage;
  const view = await createView(stage.renderer);
  const reticle = $('reticle'), stick = $('stick'), speed = $('speed'), roundsOut = $('rounds'), hitsOut = $('hits');
  const fireButton = $('fire'), sightsButton = $('sights');
  // (Every listener goes with this demo.)
  const gone = new AbortController(), on = (what, event, then) => what.addEventListener(event, then, { signal: gone.signal });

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
  function freshGun() {
    Object.assign(weapon, { rounds: MAGAZINE, wait: 0, reloading: 0, kick: 0, recoil: 0, flash: 0 });
    tracers.length = marks.length = 0;
  }

  // The tutorial runs while `lesson` is set. Until the camera is on the gun shoots by itself (unless
  // the system asks for reduced motion).
  let lesson = null, lessonDone = false, attract = true;
  function beginLesson() {
    freshGun();
    lesson = game.lesson = startLesson(player, aim, stage.centred);
    useTargets(lesson.targets);
  }
  function endLesson() {
    lesson = game.lesson = null;
    stage.lesson('');
    useTargets(newTargets());
  }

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
  function letGo() {
    keys.clear();
    firing = sightsHeld = false;
    aiming.clear();
    liftStick();
  }

  // How far the aim turns for one count of the mouse, and for a finger's drag across one pixel,
  // at the menu's middle speed.
  const MOUSE_TURN = 0.045 * DEG, FINGER_TURN = 0.25 * DEG, AIM_LIMIT = 85 * DEG;
  function turnAim(x, y, each) {
    const turn = each * speed.valueAsNumber;
    aim.yaw -= x * turn;
    aim.pitch = clamp(aim.pitch - y * turn, -AIM_LIMIT, AIM_LIMIT);
  }
  on(document, 'mousemove', (e) => {
    if (stage.playing && stage.mouseTaken()) turnAim(e.movementX, e.movementY, MOUSE_TURN);
  });
  // (Only while the mouse is taken: a finger's tap is given to the page as a mouse's too.)
  on(canvas, 'mousedown', (e) => {
    if (!stage.playing || !stage.mouseTaken()) return;
    if (e.button === 0) firing = true;
    if (e.button === 2) sightsHeld = !sightsHeld;
  });
  on(window, 'mouseup', (e) => {
    if (stage.mouseTaken() && e.button === 0) firing = false;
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
  on(canvas, 'pointerdown', (e) => {
    if (!stage.playing || stage.mouseTaken()) return;
    if (walking.finger !== null || e.clientX > canvas.clientWidth / 2) return aimWith(e);
    walking.finger = e.pointerId;
    walking.fromX = e.clientX;
    walking.fromY = e.clientY;
    canvas.setPointerCapture(e.pointerId);
    stick.style.transform = `translate(${e.clientX}px, ${e.clientY}px)`;
    stick.firstElementChild.style.transform = '';
    stick.hidden = false;
  });
  on(canvas, 'pointermove', (e) => {
    if (e.pointerId !== walking.finger) return aimMoved(e);
    const x = (e.clientX - walking.fromX) / STICK, y = (e.clientY - walking.fromY) / STICK, reach = Math.max(1, Math.hypot(x, y));
    walking.right = x / reach;
    walking.forward = -y / reach;
    stick.firstElementChild.style.transform = `translate(${walking.right * STICK}px, ${-walking.forward * STICK}px)`;
  });
  on(fireButton, 'pointerdown', (e) => {
    firing = true;
    aimWith(e);
  });
  on(fireButton, 'pointermove', aimMoved);
  for (const lifted of ['pointerup', 'pointercancel']) {
    on(canvas, lifted, (e) => {
      if (e.pointerId === walking.finger) liftStick();
      else aiming.delete(e.pointerId);
    });
    on(fireButton, lifted, (e) => {
      firing = false;
      aiming.delete(e.pointerId);
    });
  }
  on($('jump'), 'pointerdown', () => (player.jumpWanted = 0.12));
  on(sightsButton, 'pointerdown', () => (sightsHeld = !sightsHeld));

  // Keys by where they sit, so the four under the left hand walk on any layout.
  const GAME_KEYS = new Set(['KeyW', 'KeyA', 'KeyS', 'KeyD', 'Space', 'ShiftLeft', 'ShiftRight', 'KeyC', 'KeyR']);
  on(window, 'keydown', (e) => {
    if (!stage.playing || e.ctrlKey || e.metaKey || e.altKey || !GAME_KEYS.has(e.code)) return;
    e.preventDefault();
    keys.add(e.code);
    if (e.repeat) return;
    if (e.code === 'Space') player.jumpWanted = 0.12;
    if (e.code === 'KeyR') reload();
  });
  on(window, 'keyup', (e) => keys.delete(e.code));
  on(window, 'blur', () => {
    keys.clear();
    firing = sightsHeld = false;
  });

  // Sound, made here from noise and tones.
  let noise = null;
  // Plays `source` through `heard` from `after` from now, fading to nothing over `lasts`.
  function fading(audio, source, heard, lasts, level, after) {
    const from = audio.currentTime + after, gain = audio.createGain();
    gain.gain.setValueAtTime(level, from);
    gain.gain.exponentialRampToValueAtTime(0.001, from + lasts);
    heard.connect(gain).connect(audio.destination);
    source.start(from);
    source.stop(from + lasts);
    return from;
  }
  function tone(audio, pitch, falls, lasts, level, after = 0) {
    const source = audio.createOscillator();
    source.type = 'triangle';
    const from = fading(audio, source, source, lasts, level, after);
    source.frequency.setValueAtTime(pitch, from);
    source.frequency.exponentialRampToValueAtTime(falls, from + lasts);
  }
  function hiss(audio, bright, lasts, level, after = 0) {
    if (!noise) {
      noise = audio.createBuffer(1, audio.sampleRate, audio.sampleRate);
      const samples = noise.getChannelData(0);
      for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1;
    }
    const source = audio.createBufferSource(), filter = audio.createBiquadFilter();
    source.buffer = noise;
    filter.type = 'lowpass';
    filter.frequency.value = bright;
    fading(audio, source, source.connect(filter), lasts, level, after);
  }
  const SOUNDS = {
    // (A crack, a thump, and the yard's walls handing it back.)
    shot(a) {
      hiss(a, 6500, 0.07, 0.35);
      hiss(a, 1300, 0.28, 0.4);
      hiss(a, 500, 0.8, 0.12, 0.09);
      tone(a, 150, 38, 0.13, 0.5);
    },
    hit(a) {
      hiss(a, 2400, 0.05, 0.35, 0.03);
      tone(a, 420, 180, 0.1, 0.3, 0.03);
    },
    reload(a) {
      hiss(a, 3000, 0.04, 0.15, 0.1);
      hiss(a, 2600, 0.05, 0.2, RELOAD * 0.6);
      hiss(a, 4500, 0.05, 0.2, RELOAD - 0.15);
    },
  };
  function sound(name) {
    if (stage.sound) SOUNDS[name](stage.sound);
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

  // The round flies down the barrel's line, along the aim, and lands on the first thing in its
  // way, so whichever way the head leans the barrel points at where it lands. The gun is held
  // from the body's eye, which is the eye's place with the head straight, and with the sights up
  // the part of the lean across the aim, `rig`, as well.
  const rig = [0, 0, 0];
  function shot() {
    const gun = axes(aim.yaw, aim.pitch + weapon.kick, 0), body = eyeOf(player).map((v, k) => v + rig[k]);
    const from = body.map((v, k) => v + gun.right[k] * held.side + gun.up[k] * held.drop);
    const along = gun.back.map((v) => -v);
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
    view.ejected(from, gun, floorAt(player.x, player.z, player.y));
    if (hit.target) {
      knockDown(hit.target, time);
      game.hits++;
      struckUntil = now + 160;
      sound('hit');
    } else if (hit.normal) {
      marks.push({ at: lands, normal: hit.normal, age: 0, lasts: 8 });
      if (marks.length > 40) marks.shift();
      view.struck(lands, hit.normal);
    }
    weapon.kick += 0.55 * DEG;
    weapon.recoil = weapon.flash = 1;
    sound('shot');
  }

  // Before the camera is on the gun follows the far target that slides along the north wall and
  // fires a burst at it now and then, when nothing stands in the way, whatever the view is doing.
  function attractTrigger() {
    const t = targets[0], eye = eyeOf(player), centre = [t.x, t.y + TARGET_HEIGHT, t.z];
    Object.assign(aim, aimGun(eye, centre, held.side, held.drop));
    const from = barrelFrom(eye, aim, held.side, held.drop), to = centre.map((v, k) => v - from[k]), far = Math.hypot(...to);
    return time % 2.5 < 0.25 && castRay(from, to.map((v) => v / far), [t], RANGE).target === t;
  }

  const input = { forward: 0, right: 0, yaw: 0, sprint: false, crouch: false };
  let stride = 0;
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

    const showing = attract && !stillScene && stage.following === 'idle';
    if (attract && !showing) {
      const left = Math.exp(-dt * 5);
      aim.yaw *= left;
      aim.pitch *= left;
    }
    const trigger = attract ? showing && attractTrigger() : firing;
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

  // Leaning is one to one as far as keeps the eye inside the player's own width, so that it
  // cannot pass through a wall the player stands against.
  const LEAN = 0.2;

  return {
    scene: view.scene,
    game,
    takesMouse: true,
    dispose() {
      gone.abort();
      liftStick();
      reticle.hidden = true;
      view.dispose();
    },
    doing: () => (lesson ? `tutorial ${lesson.step}` : 'play'),
    buttons: () => ({
      play: lesson ? 'Carry on' : lessonDone ? 'Play' : 'Start the tutorial',
      second: lesson || !lessonDone ? 'Skip the tutorial' : 'Tutorial again',
    }),
    cameraStopped() {
      if (lesson) endLesson();
    },
    onPlay(playing, second) {
      letGo();
      if (!playing) return;
      if (attract) {
        attract = false;
        freshGun();
        game.hits = game.shots = 0;
        useTargets(newTargets());
        Object.assign(aim, { yaw: 0, pitch: 0 });
      }
      if (!second) {
        if (!lesson && !lessonDone) beginLesson();
      } else if (lesson || !lessonDone) {
        lessonDone = true;
        if (lesson) endLesson();
      } else beginLesson();
    },

    // Before anything is started the view sways by itself, to show what a head would do.
    idle: (t) => ({
      x: 5 * Math.sin(t * 0.27),
      y: 1.5 * Math.sin(t * 0.4),
      z: 4 * Math.sin(t * 0.21),
      yaw: 11 * Math.sin(t * 0.45) + 4 * Math.sin(t * 1.1),
      pitch: 4 * Math.sin(t * 0.31),
      roll: 2.5 * Math.sin(t * 0.5 + 1),
    }),
    hold(head) {
      const reach = Math.hypot(head.x, head.z);
      if (reach > LEAN) {
        head.x *= LEAN / reach;
        head.z *= LEAN / reach;
      }
      head.y = clamp(head.y, -0.3, 0.3);
    },

    frame(now, dt, head) {
      // (The gun comes down to be reloaded.)
      const up = 1 - sights.update(sightsHeld && weapon.reloading <= 0, now);
      game.sights = up;
      sightsButton.classList.toggle('on', sightsHeld);
      held.side = GUN_SIDE * (1 - up);
      held.drop = GUN_DROP + (SIGHTS_DROP - GUN_DROP) * up;
      advance(now, dt);
      showCounts();

      // The picture is 104 degrees from corner to corner at the hip.
      const width = canvas.clientWidth, height = canvas.clientHeight, zoom = 1 / (1 + (ZOOM - 1) * up);
      const diagonal = (Math.tan(52 * DEG) * zoom) / Math.hypot(width, height);
      // The head's turn goes on top of the aim as cameraunlock-core's games compose it: yaw about
      // the world's up, the two pitches added and held short of straight up and down, and roll
      // about the line of sight.
      const eye = axes(aim.yaw + scaleAngleForZoom(head.yaw, zoom), clamp(aim.pitch + weapon.kick + scaleAngleForZoom(head.pitch, zoom), -Math.PI / 2, Math.PI / 2), head.roll);
      // The lean is in the frame of the body, which turns with the aim, and is split along the
      // round's line.
      const cos = Math.cos(aim.yaw), sin = Math.sin(aim.yaw);
      const lean = scaleLeanForZoom([cos * head.x + sin * head.z, head.y, -sin * head.x + cos * head.z], eye.back, zoom);
      const share = splitLean(lean, axes(aim.yaw, aim.pitch + weapon.kick, 0).back.map((v) => -v), up, EYE_RELIEF);
      rig.splice(0, 3, ...share.rig);
      const { body, from, gun, hit, lands } = shot();
      eye.at = body.map((v, k) => v + share.camera[k]);
      eye.tanX = width * diagonal;
      eye.tanY = height * diagonal;

      // The reticle goes where the round will land, as this eye sees that point: the line from
      // the eye the picture is drawn from to the point, on the axes the picture is drawn with.
      // The eye has leaned away from where the round starts, so the place on the screen depends
      // on how far off the point is, and a turn of the head carries it across the screen.
      const to = lands.map((v, k) => v - eye.at[k]), depth = -dot(to, eye.back);
      const x = dot(to, eye.right) / depth / eye.tanX, y = dot(to, eye.up) / depth / eye.tanY;
      // The sights take its place as they come up.
      reticle.hidden = !(depth > 0.1 && Math.abs(x) <= 1 && Math.abs(y) <= 1) || up === 1;
      reticle.style.opacity = 1 - up;
      reticle.style.transform = `translate(${((x + 1) / 2) * width}px, ${((1 - y) / 2) * height}px)`;
      reticle.classList.toggle('struck', now < struckUntil);
      game.reticle = reticle.hidden ? null : { x, y, on: hit.target ? 'target' : hit.normal ? 'box' : 'sky' };

      // (The gun's line for the tutorial leaves out the kick, which a burst would carry off the target.)
      const steadyGun = axes(aim.yaw, aim.pitch, 0).back.map((v) => -v);
      if (lesson && stage.playing) {
        const look = eye.back.map((v) => -v);
        if (updateLesson(lesson, { centred: stage.centred, eye: eye.at, look, from, gun: steadyGun }, player, aim, dt)) {
          useTargets(lesson.targets);
          firing = false;
          if (lesson.step === 'free') {
            const words = lessonText(lesson, stage.byFinger, false);
            lessonDone = true;
            endLesson();
            stage.say(words, 6000);
          }
        }
      }
      if (lesson) {
        const away = (lesson.step === 'left' || lesson.step === 'right') && !gunOn(lesson, from, steadyGun);
        stage.lesson(stage.following === 'lost' ? "The camera can't see your head." : lessonText(lesson, stage.byFinger, away));
      }

      // The gun kicks up and back with each round, dips out of the way while it is reloaded, and
      // rocks with the walk. (Held to the eye it rocks less.)
      const done = 1 - weapon.reloading / RELOAD, lowered = weapon.reloading > 0 ? Math.min(1, done / 0.2, (1 - done) / 0.2) : 0;
      const dip = lowered * lowered * (3 - 2 * lowered), pace = (stillScene ? 0 : Math.min(Math.hypot(player.vx, player.vz) / 4.5, 1.5)) * (1 - 0.8 * up);
      view.draw({
        eye,
        targets,
        marks,
        tracers,
        time,
        dt,
        flash: weapon.flash,
        held: {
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
        // A faint beam shows where the gun points through the tutorial and until the first play.
        laser: lesson || attract ? { from: from.map((v, k) => v + gun.back[k] * MUZZLE), to: lands } : null,
      });
    },
  };
}
