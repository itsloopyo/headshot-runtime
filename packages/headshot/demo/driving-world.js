// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The mountain the driving demo goes round and the car on it: a road cut into the slope above a
// lake, the ground on either side of it, the car's driving and the laps. The axes are three.js's
// (y up), lengths are metres and times seconds. The lake is in the middle, and the lap goes round
// it with the lake on the left. Nothing here touches the page, so Node can test it
// (scripts/demo-driving.test.mjs).

const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
const smooth = (lo, hi, v) => {
  const t = clamp((v - lo) / (hi - lo), 0, 1);
  return t * t * (3 - 2 * t);
};

// Smooth noise from 0 to 1 over the plane.
function hash(i, j) {
  let h = Math.imul(i, 374761393) + Math.imul(j, 668265263);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}
export function noise(x, z) {
  const i = Math.floor(x), j = Math.floor(z), u = x - i, v = z - j, s = u * u * (3 - 2 * u), t = v * v * (3 - 2 * v);
  return (hash(i, j) * (1 - s) + hash(i + 1, j) * s) * (1 - t) + (hash(i, j + 1) * (1 - s) + hash(i + 1, j + 1) * s) * t;
}
// Ridges: noise folded over so that it comes to an edge, in octaves, 0 to 1.
function ridges(x, z, octaves) {
  let sum = 0, size = 1, total = 0, under = 1;
  for (let k = 0; k < octaves; k++) {
    const n = 1 - Math.abs(noise(x, z) * 2 - 1), r = n * n * under;
    sum += r * size;
    total += size;
    under = clamp(r * 1.6, 0, 1);
    size *= 0.5;
    [x, z] = [x * 1.74 + z * 1.1 + 7.3, z * 1.74 - x * 1.1 + 3.1];
  }
  return sum / total;
}

// The road's middle as a distance from the middle of the lake, and its height, by the angle round.
// (The lap goes with the angle falling, which is anticlockwise seen from above.)
const radius = (a) => 430 + 62 * Math.sin(3 * a + 0.6) + 34 * Math.sin(5 * a + 2.1) + 17 * Math.sin(9 * a + 0.4) + 8 * Math.sin(16 * a);
const height = (a) => 62 + 24 * Math.sin(a + 0.8) + 9 * Math.sin(2 * a + 2) + 3 * Math.sin(5 * a);
export const LAKE = 0;

export const SAMPLES = 1600, ROAD_WIDTH = 7.4;
// The road as points the same distance apart: where each is, the way on from it, how sharply it
// bends there (1 over the radius, + to the left) and the way it climbs.
export const ROAD = (() => {
  const fine = 20000, way = [[radius(0), height(0), 0]], along = [0];
  for (let i = 1; i <= fine; i++) {
    const a = (-i / fine) * 2 * Math.PI, p = [Math.cos(a) * radius(a), height(a), Math.sin(a) * radius(a)], q = way[i - 1];
    way.push(p);
    along.push(along[i - 1] + Math.hypot(p[0] - q[0], p[2] - q[2]));
  }
  const length = along[fine], step = length / SAMPLES, points = [];
  for (let i = 0, k = 0; i < SAMPLES; i++) {
    while (along[k + 1] < i * step) k++;
    const t = (i * step - along[k]) / (along[k + 1] - along[k]);
    points.push(way[k].map((v, n) => v + (way[k + 1][n] - v) * t));
  }
  const at = (i) => points[(i + SAMPLES) % SAMPLES];
  const ahead = points.map((_, i) => {
    const a = at(i - 1), b = at(i + 1), d = Math.hypot(b[0] - a[0], b[2] - a[2]);
    return [(b[0] - a[0]) / d, (b[2] - a[2]) / d];
  });
  const climb = points.map((_, i) => (at(i + 1)[1] - at(i - 1)[1]) / (2 * step));
  const bend = points.map((_, i) => {
    const [ax, az] = ahead[(i + SAMPLES - 2) % SAMPLES], [bx, bz] = ahead[(i + 2) % SAMPLES];
    return Math.asin(clamp(az * bx - ax * bz, -1, 1)) / (4 * step);
  });
  return { points, ahead, bend, climb, length, step };
})();

// Where (x, z) is by the road: the nearest sample `index`, how far past it `along`, and how far
// off the middle, `off`, + to the right (away from the lake). `hint` is a sample to look near,
// `reach` samples either way.
export function byRoad(x, z, hint, reach = 40) {
  let index = 0, least = Infinity;
  for (let k = -reach; k <= reach; k++) {
    const i = (hint + k + SAMPLES * 2) % SAMPLES, p = ROAD.points[i], d = (p[0] - x) ** 2 + (p[2] - z) ** 2;
    if (d < least) {
      least = d;
      index = i;
    }
  }
  const p = ROAD.points[index], [ax, az] = ROAD.ahead[index], dx = x - p[0], dz = z - p[2];
  return { index, along: dx * ax + dz * az, off: dz * ax - dx * az, far: Math.sqrt(least) };
}
// The sample at about the same angle round the lake as (x, z).
const ANGLES = (() => {
  const table = new Int32Array(720);
  for (let i = 0; i < SAMPLES; i++) {
    const [x, , z] = ROAD.points[i], from = Math.floor((Math.atan2(z, x) / Math.PI + 1) * 360) % 720;
    for (let k = 0; k < 3; k++) table[(from + k) % 720] = i;
  }
  return table;
})();
export const sampleNear = (x, z) => ANGLES[Math.floor((Math.atan2(z, x) / Math.PI + 1) * 360) % 720];

export const roadHeight = (place) => ROAD.points[place.index][1] + ROAD.climb[place.index] * place.along;

// The height of the ground. The road runs on a shelf; towards the lake the ground drops away to
// the shore, and on the other side it climbs to the peaks.
export const SHELF = ROAD_WIDTH / 2 + 1.6;
export function groundAt(x, z) {
  const place = byRoad(x, z, sampleNear(x, z), 70), past = Math.max(0, place.far - SHELF), uphill = place.off > 0;
  // (Away from the road its height comes from the angle round the lake, as the nearest point of
  // the road jumps across the inside of a bend.)
  const beside = ROAD.points[place.index][1] + ROAD.climb[place.index] * clamp(place.along, -ROAD.step, ROAD.step);
  const road = beside + (height(Math.atan2(z, x)) - beside) * smooth(4, 28, past);
  const rough = smooth(0, 30, past);
  if (uphill) {
    const bank = 1 - Math.exp(-past / 14), steep = 0.35 + 0.75 * noise(x / 90 + 9, z / 90);
    const mountain = ridges(x / 520 + 4, z / 520 + 11, 6);
    return road + bank * 9 * steep + Math.min(past, 700) * 0.28 * steep + smooth(30, 620, past) * (90 + 420 * mountain) + rough * (noise(x / 13, z / 13) - 0.5) * 5 + rough * (ridges(x / 60, z / 60, 3) - 0.3) * 14;
  }
  // (The drop ends in the lake at about 190 m from its middle.)
  const r = Math.hypot(x, z), shore = 185 + 45 * noise(x / 70 + 2, z / 70 + 5);
  const down = clamp(past / Math.max(past + r - shore, 1), 0, 1.4);
  const slope = 1 - down * (1.45 - 0.45 * Math.min(down, 1));
  return (road + 3) * slope - 3 + rough * (noise(x / 15, z / 15) - 0.5) * 5 * (1 - smooth(0.85, 1, down)) + rough * (ridges(x / 75, z / 75, 3) - 0.3) * 12 * (1 - smooth(0.6, 1, down));
}

// The car. It goes along its heading (0 down +x, rising towards +z), steers -1 (left) to 1, and
// its grip limits how fast it turns.
export const CAR = { wheelbase: 2.5, halfWidth: 0.9, top: 52 };
const GRIP = 10.5, POWER = 6.2, BRAKES = 11, LOCK = 0.5;
// How far off the middle the car's own middle can be before its side is on the rail or the bank.
export const EDGE = SHELF - 0.35 - CAR.halfWidth;

export function newCar(index = 4) {
  const car = { x: 0, y: 0, z: 0, heading: 0, speed: 0, steer: 0, index, off: 0, scrape: 0, turn: 0, push: 0 };
  placeCar(car, index);
  return car;
}
// Puts the car on its side of the road at a sample, pointed the right way, standing.
export function placeCar(car, index) {
  const p = ROAD.points[index], [ax, az] = ROAD.ahead[index], side = ROAD_WIDTH / 4;
  Object.assign(car, { x: p[0] - az * side, y: p[1], z: p[2] + ax * side, heading: Math.atan2(az, ax), speed: 0, steer: 0, index, off: side, scrape: 0, turn: 0, push: 0 });
}

// Moves the car on by `dt` seconds (a short step). `input` is { throttle, steer }, each -1 to 1.
export function drive(car, input, dt) {
  const fast = Math.abs(car.speed);
  // (The wheel turns slower and less far at speed, so that keys can hold a bend.)
  const rate = (input.steer === 0 ? 5 : 3.2) / (1 + fast / 45);
  car.steer += clamp(input.steer - car.steer, -rate * dt, rate * dt);

  const slope = ROAD.climb[car.index] * Math.sign(Math.cos(car.heading) * ROAD.ahead[car.index][0] + Math.sin(car.heading) * ROAD.ahead[car.index][1]);
  let push = -9.8 * slope * 0.6;
  const braking = input.throttle * car.speed < 0;
  if (braking) push += input.throttle * BRAKES;
  else if (input.throttle > 0) push += input.throttle * POWER * (1 - (car.speed / CAR.top) ** 2);
  else if (input.throttle < 0) push += input.throttle * 3 * (1 + car.speed / 8);
  const drag = (input.throttle === 0 ? 1.1 : 0.15) + fast * 0.012;
  const before = car.speed;
  car.speed += push * dt;
  // (Drag and brakes stop the car and never send it back the other way.)
  const slowed = Math.min(Math.abs(car.speed), drag * dt) * Math.sign(car.speed);
  car.speed -= slowed;
  if (braking && before * car.speed < 0) car.speed = 0;
  if (input.throttle === 0 && Math.abs(car.speed) < 0.3) car.speed = 0;
  car.push += ((car.speed - before) / dt - car.push) * Math.min(1, dt * 6);

  const wheels = (car.steer * LOCK) / (1 + (fast / 13) ** 1.7), want = (car.speed * Math.tan(wheels)) / CAR.wheelbase;
  const most = GRIP / Math.max(fast, 1);
  const turn = clamp(want, -most, most);
  // (Past its grip the tyres scrub speed off.)
  if (Math.abs(want) > most) car.speed -= Math.sign(car.speed) * Math.min(fast, 2.5 * dt);
  car.turn += (turn - car.turn) * Math.min(1, dt * 10);
  car.heading += turn * dt;
  car.x += Math.cos(car.heading) * car.speed * dt;
  car.z += Math.sin(car.heading) * car.speed * dt;

  let place = byRoad(car.x, car.z, car.index, 12);
  car.scrape = Math.max(0, car.scrape - dt * 3);
  if (Math.abs(place.off) > EDGE) {
    // Along the rail or the bank: the car is put back beside it, turned along it and slowed.
    const [ax, az] = ROAD.ahead[place.index], over = place.off - Math.sign(place.off) * EDGE;
    car.x += az * over;
    car.z -= ax * over;
    const along = Math.atan2(az, ax), gap = Math.atan2(Math.sin(car.heading - along), Math.cos(car.heading - along));
    const forward = Math.cos(gap) * car.speed >= 0, into = Math.sin(gap) * car.speed * Math.sign(place.off);
    if (into > 0) {
      const lie = Math.abs(gap) < Math.PI / 2 ? 0 : Math.PI * Math.sign(gap);
      car.heading -= (gap - lie) * Math.min(1, dt * 9);
      car.speed -= car.speed * Math.min(0.5, (into / Math.max(fast, 1)) * 0.35 + dt * 0.5);
      car.scrape = Math.min(1, Math.max(car.scrape, into / 6 + (forward ? 0.2 : 0.1)));
    }
    place = byRoad(car.x, car.z, place.index, 3);
  }
  car.index = place.index;
  car.off = place.off;
  car.y = roadHeight(place);
}

// Drives by itself on its side of the road: towards a point ahead, at a speed the bends allow.
export function autopilot(car) {
  const look = Math.round((7 + car.speed * 0.55) / ROAD.step), i = (car.index + look) % SAMPLES, p = ROAD.points[i], [ax, az] = ROAD.ahead[i], side = ROAD_WIDTH / 4;
  const to = Math.atan2(p[2] + ax * side - car.z, p[0] - az * side - car.x), gap = Math.atan2(Math.sin(to - car.heading), Math.cos(to - car.heading));
  let allowed = 27;
  for (let k = 0; k < 45; k++) allowed = Math.min(allowed, Math.sqrt(4.5 / Math.max(Math.abs(ROAD.bend[(car.index + k) % SAMPLES]), 1e-4) + 2 * 4 * k * ROAD.step));
  const wheels = Math.atan((2 * CAR.wheelbase * Math.sin(gap)) / (look * ROAD.step));
  return { throttle: clamp((allowed - car.speed) * 0.5, -1, 1), steer: clamp((wheels * (1 + (Math.abs(car.speed) / 13) ** 1.7)) / LOCK, -1, 1) };
}

// The laps. The clock starts as the car first crosses the line, at sample 0, the right way. A lap
// counts once the car has gone all the way round from there: `gone` is how far it has, in samples,
// less what it has gone back.
export const newRace = () => ({ started: false, gone: 0, last: null, laps: 0, lapStart: 0, index: null });
export function race(state, car, time) {
  const before = state.index ?? car.index, now = car.index, step = ((now - before + SAMPLES * 1.5) % SAMPLES) - SAMPLES / 2;
  state.index = now;
  state.gone += step;
  if (step <= 0 || now >= before) return null;
  const first = !state.started;
  if (!first && state.gone < SAMPLES * 0.95) return null;
  const lap = time - state.lapStart;
  state.started = true;
  state.lapStart = time;
  state.gone = now;
  if (first) return null;
  state.laps++;
  return (state.last = lap);
}
