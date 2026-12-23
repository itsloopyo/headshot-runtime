// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// What the browser keeps: the menu's smoothing and reads a frame, the camera's field of view and
// other settings for every visit, and the centre for the rest of this one. A browser with no
// storage, or none for this page, keeps each for as long as the page lasts.

import { DEFAULT_POSE_READS, DEFAULT_SMOOTHING } from '../dist/index.js';

function read(store, key) {
  try {
    return JSON.parse(store().getItem(key) ?? 'null');
  } catch {
    return null;
  }
}
function write(store, key, value) {
  try {
    if (value === null) store().removeItem(key);
    else store().setItem(key, JSON.stringify(value));
  } catch {
    // (No storage in this browser: it lasts until the page goes.)
  }
}
const local = () => localStorage, session = () => sessionStorage;

// The smoothing controls in the menu (#filter, #amount, #headlock-moves, #after-filter, #after-headlock,
// .headlock-only rows and #smoothing-defaults), started from what this browser kept. `changed` is
// told each new choice. Gives what the controls are set to now.
const SMOOTHING_KEY = 'headshot-demo-smoothing';
export function smoothingControls(changed) {
  const filterPick = document.getElementById('filter');
  const amountRow = document.getElementById('amount-row');
  const amount = document.getElementById('amount');
  const headlockMoves = document.getElementById('headlock-moves');
  const afterFilterPick = document.getElementById('after-filter');
  const afterHeadlock = document.getElementById('after-headlock');
  const headlockOnly = document.querySelectorAll('#smoothing .headlock-only');
  const current = () => ({
    filter: filterPick.value,
    amount: amount.valueAsNumber / 100,
    headlockMoves: headlockMoves.valueAsNumber / 100,
    afterHeadlock: afterHeadlock.valueAsNumber / 100,
    afterHeadlockFilter: afterFilterPick.value,
  });
  function show(s) {
    filterPick.value = s.filter;
    afterFilterPick.value = s.afterHeadlockFilter;
    amount.value = String(Math.round(s.amount * 100));
    headlockMoves.value = String(Math.round(s.headlockMoves * 100));
    afterHeadlock.value = String(Math.round(s.afterHeadlock * 100));
    for (const slider of [amount, headlockMoves, afterHeadlock]) slider.nextElementSibling.textContent = slider.value;
    amountRow.hidden = filterPick.value === 'steady' || filterPick.value === 'off';
    for (const row of headlockOnly) row.hidden = filterPick.value !== 'headlock';
  }
  function chosen() {
    const s = current();
    show(s);
    write(local, SMOOTHING_KEY, s);
    changed(s);
  }
  show({ ...DEFAULT_SMOOTHING, ...read(local, SMOOTHING_KEY) });
  // (A kept filter this page no longer offers leaves its picker empty.)
  if (!filterPick.value || !afterFilterPick.value) show(DEFAULT_SMOOTHING);
  for (const input of [filterPick, amount, headlockMoves, afterFilterPick, afterHeadlock]) input.addEventListener('input', chosen);
  // (Defaults forgets what this browser kept rather than keeping today's defaults, so the page follows the package's
  // defaults when they change.)
  document.getElementById('smoothing-defaults').addEventListener('click', () => {
    show(DEFAULT_SMOOTHING);
    write(local, SMOOTHING_KEY, null);
    changed(current());
  });
  return current;
}

// The menu's reads a frame (#pose-reads): how many times a tracked frame reads the head with the
// pose net, as `setPoseReads` takes it, started from what this browser kept. `changed` is told
// each new choice. Gives the reads chosen now.
const POSE_READS_KEY = 'headshot-demo-pose-reads';
export function poseReadsControl(changed) {
  const pick = document.getElementById('pose-reads');
  const kept = read(local, POSE_READS_KEY);
  pick.value = kept === 'four' || kept === 'spread' || kept === 'all' ? kept : DEFAULT_POSE_READS;
  pick.addEventListener('change', () => {
    write(local, POSE_READS_KEY, pick.value);
    changed(pick.value);
  });
  return () => pick.value;
}

// The camera's diagonal field of view in degrees, as the tracker takes it: undefined, for the tracker
// to find it, until the menu sets one.
const FOV_KEY = 'headshot-demo-fov';
export const cameraFov = () => remembered(FOV_KEY, undefined);
export const keepCameraFov = (fovDeg) => remember(FOV_KEY, fovDeg ?? null);

// The centre the tracker last gave, with the camera and field of view it is for: only a start
// on both of those is given it, as the tracker refuses a centre from another field of view.
const CENTRE_KEY = 'headshot-demo-centre';
export function keptCentre(cameraId, fovDeg) {
  const kept = read(session, CENTRE_KEY);
  return kept && kept.camera === cameraId && kept.fov === fovDeg ? kept.centre : undefined;
}
export const keepCentre = (centre, cameraId, fovDeg) => write(session, CENTRE_KEY, { centre, camera: cameraId, fov: fovDeg });
export const dropCentre = () => write(session, CENTRE_KEY, null);

// A setting this browser keeps for every visit.
export const remembered = (key, fallback) => read(local, key) ?? fallback;
export const remember = (key, value) => write(local, key, value);

// Whether the tracker the page loaded (null once a start has taken it) can start on this field of view.
export const startableOn = (prepared, fovDeg) => prepared !== null && prepared.fovDeg === fovDeg && prepared.tracker.startable;

// What the menu says of the last run's trail, or '' where the run ended in the page's sight: an error
// was on the menu when it happened, so a refresh does not bring it back.
export function toldLastRun(run) {
  if (!run || run.ended) return '';
  const last = run.seconds.at(-1);
  if (!last) return `The last run ended unexpectedly ${run.backend ? 'before its first second was kept' : 'while the tracker was loading'}, ${Math.round((run.at - run.from) / 1000)} s after Start was pressed.`;
  const at = run.seconds.map((x) => `${x.t} s ${x.doing}, ${x.tracking ? 'tracking' : 'no head'}, ${x.hz} Hz, pose ${x.poseMs} ms, head ${x.head ?? '-'} px, ${x.frame}, screen ${x.screen ?? '?'} deg${x.tilt ? `, ${x.tilt}` : ''}`);
  return `The last run (${run.backend}) ended unexpectedly about ${last.t + 1} s after Start was pressed. Its last seconds:\n${at.join('\n')}`;
}
