// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// How much a demo draws on a machine that cannot keep up: which of STEPS it is on, worked out from how long
// its frames take. It only ever goes down, so that the picture does not pump, except to the step it began on
// where none below helped (a phone that saves its battery gives 30 frames a second however little there is to draw).

// `plain` gives up what is hardly seen, the sharpness of surfaces looked along and how often the mirrors are
// drawn, and comes before any of the picture's pixels go. `pixels` is the share of them left, each way.
export const STEPS = [
  { plain: false, pixels: 1 },
  { plain: true, pixels: 1 },
  { plain: true, pixels: 0.85 },
  { plain: true, pixels: 0.7 },
  { plain: true, pixels: 0.6 },
  { plain: true, pixels: 0.5 },
  { plain: true, pixels: 0.4 },
];
const LAST = STEPS.length - 1;
// Seconds a frame may take.
const SLOWEST = 1 / 45;
// The frames timed before each step, and left out at the start, while pictures go to the graphics card. A slow
// machine gives them too seldom to wait for, so a second does as well.
const WINDOW = 45, SETTLING = 30, LONGEST = 1, FEWEST = 3;

export class Quality {
  step = 0;
  #first = 0;
  #atFirst = 0;
  #done = false;
  #enough = false;
  #settling = true;
  #times = [];
  #spent = 0;
  #away = false;

  // Whether the step it is on is known to be the one to stay on.
  get settled() {
    return this.#enough || this.#done;
  }

  // Starts timing afresh as the camera comes on: on this step if it was enough, and if it was still on its way down, on
  // the one it began on, as none may have helped.
  again() {
    this.begin(this.#enough ? this.step : this.#first);
  }

  // Starts timing on `step`: a demo has loaded.
  begin(step) {
    this.step = this.#first = step;
    this.#atFirst = 0;
    this.#done = this.#enough = this.#away = false;
    this.#settling = true;
    this.#times = [];
    this.#spent = 0;
  }

  // Takes the seconds the last frame took. True where that changed the step.
  took(seconds) {
    // (One gap this long is a tab that was hidden. Another straight after it is a machine this slow.)
    const gap = seconds >= 0.5, hidden = gap && !this.#away;
    this.#away = gap;
    if (hidden || this.#done) return false;
    this.#times.push(seconds);
    this.#spent += seconds;
    const enough = this.#settling ? SETTLING : WINDOW;
    if (this.#times.length < enough && !(this.#spent >= LONGEST && this.#times.length >= FEWEST)) return false;
    // (Without the slowest tenth, or three of a short window: a hitch while something loads is not how long a frame takes.)
    const many = this.#times.length, hitches = many < 10 ? 0 : Math.max(3, Math.floor(many / 10));
    const counted = this.#times.sort((a, b) => a - b).slice(0, many - hitches), each = counted.reduce((a, b) => a + b, 0) / counted.length, settling = this.#settling;
    this.#times = [];
    this.#spent = 0;
    this.#settling = false;
    if (settling) return false;
    if (!this.#atFirst) this.#atFirst = each;
    this.#enough = each <= SLOWEST;
    if (this.#enough) return false;
    if (this.step === LAST) {
      this.#done = true;
      this.#enough = each <= this.#atFirst * 0.9;
      if (this.#enough || this.#first === LAST) return false;
      this.step = this.#first;
      return true;
    }
    // (Further at once the slower it is.)
    this.step = Math.min(LAST, this.step + (each > SLOWEST * 3 ? 3 : each > SLOWEST * 1.6 ? 2 : 1));
    return true;
  }
}

// The step to begin on where the last visit ended on `kept`: one better, in case that visit was on a busy machine.
export const beginOn = (kept) => (Number.isInteger(kept) ? Math.min(Math.max(kept - 1, 0), LAST) : 0);

// The share of a picture of `area` pixels to draw each way, for a step's `pixels`. Below half, it goes no
// further than leaves a quarter of a million of them.
export const shareOf = (pixels, area) => Math.min(1, Math.max(pixels, Math.min(0.5, Math.sqrt(250000 / area))));
