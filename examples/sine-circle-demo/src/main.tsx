// Sine Circle: a closed curve whose radius wobbles like a sine wave around a circle, ported
// from MiniGameEngine's SineDemo. The engine draws it with a LineRenderer2D (thick strokes drawn by Rust) and moves,
// sizes, rotates and recolours it with transitions (`tween.ts`). Keys 1-6 pick a formula (the
// original's four, then two new ones: Gielis's superformula and a Maurer rose)
// (left click cycles them), right click flips the background, Space pauses, F5 shows the
// centre point, F11 toggles fullscreen. The HUD is text only, as the original was. The music
// ("Oldskool" by Of Far Different Nature, CC0; see assets/CREDITS.md) loops and plays while
// it runs.
//
// The curve keeps time with the music (`Music`, a beat clock under the song): every transition
// lasts a whole number of beats and runs on the music's clock rather than the frame's, so its
// changes start and end on beats. Every fourth bar the curve slams into a new place on the
// downbeat, and two bars later its depth leaps to a new size on the bar and eases back.
//
// The original worked in form pixels (1008 x 729); the same numbers are kept here and
// converted to world units, so the curve looks the same at any window size.

import { Easings, lerpNumber, Tween } from "./tween.ts";

// ---- Geometry: form pixels, as in the original ----

const FORM_W = 1008;
const FORM_H = 729;
const CENTER = { x: FORM_W / 2, y: FORM_H / 2 };
/** The whole form height spans 10 world units (the camera's orthographic size is 5). */
const UNITS_PER_PX = 10 / FORM_H;

/** The pen, in form pixels (the original's was 1; a little more reads better on big screens). */
const PEN_WIDTH = 2;

/** Spline samples between each pair of the 361 points (about 1,100 segments in all). */
const SPLINE_STEPS = 3;

type SineType = "pi" | "normal" | "doubleSine" | "doubleCos" | "superformula" | "maurer";

/** The formulas, in the order left click cycles them; fast or slow transitions. The first four
 * are the original's; the superformula and the Maurer rose are new here. */
const SINE_TYPES: { type: SineType; fast: boolean }[] = [
  { type: "pi", fast: true },
  { type: "normal", fast: true },
  { type: "doubleSine", fast: false },
  { type: "doubleCos", fast: false },
  { type: "superformula", fast: true },
  { type: "maurer", fast: true },
];

const SINE_TYPE_ORDER: SineType[] = SINE_TYPES.map((t) => t.type);

/** Labels for the picker; the two double-wave curves are the original's, bugs and all. */
const SINE_NAMES: Record<SineType, string> = {
  pi: "Pi sine",
  normal: "Normal sine",
  doubleSine: "Double sine",
  doubleCos: "Double cos",
  superformula: "Superformula",
  maurer: "Maurer rose",
};

/**
 * Gielis's superformula (a = b = 1): r = (|cos(m angle / 4)|^n2 + |sin(m angle / 4)|^n3)^(-1 / n1).
 * `m` sets the petals, `n1` how pinched they are (small: spiky stars, big: rounded), `n2` and
 * `n3` the shape of each petal's two sides (under 2 they curve in, over 2 they bulge; unequal,
 * the petals lean). With n2 = n3 it repeats every 1/m of a turn, so any whole m closes; with
 * n2 != n3 only every 2/m, so m must be even.
 */
function superformula(angle: number, m: number, n1: number, n2: number, n3: number): number {
  const c = Math.abs(Math.cos((m * angle) / 4));
  const s = Math.abs(Math.sin((m * angle) / 4));
  return Math.pow(Math.pow(c, n2) + Math.pow(s, n3), -1 / n1);
}

/** Petal counts the superformula picks from, one at a time, on the beat. */
const SUPER_PETALS = [3, 4, 5, 6, 7, 8, 9, 10, 12];

/** Steps (degrees) the Maurer rose picks from: those sharing no factor with 360 (not even,
 * nor a multiple of 3 or 5), so its 360 steps visit 360 different points and weave a full web.
 * A step like 78 revisits only 60 points and draws a doubled outline instead. */
const ROSE_STEPS = Array.from({ length: 113 }, (_, i) => i + 7).filter((d) => d % 2 !== 0 && d % 3 !== 0 && d % 5 !== 0);

const hsl = (h: number, s: number, l: number): Color => {
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  const channel = (t: number) => {
    const u = ((t % 1) + 1) % 1;
    if (u < 1 / 6) return p + (q - p) * 6 * u;
    if (u < 1 / 2) return q;
    if (u < 2 / 3) return p + (q - p) * (2 / 3 - u) * 6;
    return p;
  };
  return new Color(channel(h + 1 / 3), channel(h), channel(h - 1 / 3), 1);
};

const lerpColor = (a: Color, b: Color, t: number) =>
  new Color(lerpNumber(a.r, b.r, t), lerpNumber(a.g, b.g, t), lerpNumber(a.b, b.b, t), 1);

const rand = (min: number, max: number) => min + Math.random() * (max - min);

/** VB's `CInt`: to the nearest whole number, halves to the even one. The original stores the
 * curve's frequency, depth and rotation as Integers and its points as whole pixels, so a whole
 * number of waves always fits round the circle and it closes without a kink. */
const cint = (x: number): number => {
  const r = Math.round(x);
  return Math.abs(x % 1) === 0.5 && r % 2 !== 0 ? r - 1 : r;
};

// ---- The beat ----

/** The song's tempo: measured from the file (an onset comb peaks at 119.75; 16 bars of 120 are
 * its first 32 s of 32.27), so the song loops over 16 bars and stays on the clock. Change it here
 * if the curve's changes ever drift off the beat. */
const BPM = 120;
const BEATS_PER_BAR = 4;
const SONG_BARS = 16;
const BEAT_SECONDS = 60 / BPM;

/** Transition lengths in beats (the original's seconds rounded to whole beats at 120 bpm; the
 * frequency at half its speed), for the fast formulas and the slow ones. */
const FAST_BEATS = { radius: 2, frequency: 4, depth: 4, position: 2, rotation: 6 };
const SLOW_BEATS = { radius: 20, frequency: 40, depth: 20, position: 8, rotation: 12 };
const COLOUR_BEATS = 10;

// ---- The curve ----

/**
 * Why the original's curves don't close: a curve closes smoothly only if every wave in its
 * radius comes back to where it started after one turn, that is if each wave runs a whole number
 * of times round the circle. The normal sine's `sin(frequency * angle)` does (the frequency is a
 * whole number). The pi sine's `cos(PI * rad)` runs PI (3.14..) times round, so at 360 degrees
 * it is part way through a wave: its radius ends about 0.37 x frequency away from where it began
 * and the curve shows a niggle there. The double sines take degrees as radians, so their
 * `sin((depth + 1) * degree)` runs (depth + 1) x 360 / 2PI times round, never a whole number.
 *
 * Bending the curve near 360 to meet 0 closes the gap but makes that one stretch look unlike the
 * rest (a taller lobe, a dent). Instead each wave's rate is changed as little as it can be so it
 * does run a whole number of times round: the pi sine's PI becomes 3 (three slightly wider
 * swells), a double sine's rates move by less than 0.009 radians a degree (under 0.5%, and far
less at bigger depths). Every lobe is then drawn by the same
 * rule and the curve ends exactly where it began, heading the same way, with nothing to spot.
 *
 * `fitTurns(rate, span)`: `rate` (per unit of the angle it multiplies) moved to the nearest
 * value at which `rate * span` is a whole number of turns (2PI each), `span` being one whole
 * circle in those units (2PI for radians, 360 for degrees).
 */
const fitTurns = (rate: number, span: number): number => (2 * Math.PI * Math.round((rate * span) / (2 * Math.PI))) / span;

/** A sine circle in form pixels: its radius wobbles by `depth` at `frequency` around `center`. */
class SineCircle {
  radius = FORM_H / 3;
  /** Whole numbers, as the original's Integers (set through `cint`). */
  frequency = 40;
  depth = 40;
  /** Whole degrees, 0 to 360. */
  rotation = 0;
  center = { x: CENTER.x, y: CENTER.y };
  type: SineType = "normal";
  maxDegrees = 360;
  color = Color.white;
  /** The superformula's petals (a whole number, changed on the beat) and its three shape knobs,
   * which morph continuously. */
  superPetals = 5;
  superN1 = 1;
  superN2 = 1;
  superN3 = 1;
  /** The Maurer rose's petal count n and step d (degrees), not rounded, so the web morphs
   * instead of jumping (see `maurerPoints`). */
  roseN = 4;
  roseStep = 31;

  // The original's drawing (its four `getPath(Degree)`s, ported as they were): each point is
  // worked out on its own, so nothing checks that the 360 degree point comes back to the 0 one,
  // and the curve shows a niggle there for every formula but the normal sine (see `fitTurns`).
  // Kept here so it isn't lost; `radiusAt` and `pointAt` replace it, with each wave's rate
  // fitted to the circle.
  //
  // private at(d: number): { x: number; y: number } {
  //   const rad = (d * Math.PI) / 180;
  //   const rot = (this.rotation * Math.PI) / 180;
  //   const R = this.radius;
  //   const f = this.frequency;
  //   const k = this.depth;
  //   let tr: number;
  //   switch (this.type) {
  //     case "normal": {
  //       const r = R + k * Math.sin(f * (rad + rot));
  //       return { x: cint(r * Math.cos(rad) + this.center.x), y: cint(r * Math.sin(rad) + this.center.y) };
  //     }
  //     case "pi":
  //       tr = R + f * Math.cos(Math.PI * rad) * Math.cos(Math.PI + k * rad);
  //       break;
  //     case "doubleSine":
  //       tr = R + f * Math.sin(k * d + d) * Math.sin(k * d - d);
  //       break;
  //     case "doubleCos":
  //       tr = R + f * Math.cos(k * d + d) * Math.sin(k * d - d);
  //       break;
  //   }
  //   return { x: cint(this.center.x + tr * Math.cos(rad + rot)), y: cint(this.center.y + tr * Math.sin(rad + rot)) };
  // }
  //
  // and in `points()`: for (let d = 0; d <= this.maxDegrees; d++) raw.push(this.at(d));

  /** The radius at one degree, in form pixels: the original's four formulas, each wave's rate
   * fitted to a whole number of turns (`fitTurns`) so the curve closes without a seam. */
  private radiusAt(d: number): number {
    const rad = (d * Math.PI) / 180;
    const rot = (this.rotation * Math.PI) / 180;
    const R = this.radius;
    const f = this.frequency;
    const k = this.depth;
    switch (this.type) {
      case "normal":
        // Already whole: `f` turns round the circle.
        return R + k * Math.sin(f * (rad + rot));
      case "pi": {
        // Was cos(PI * rad): PI turns. Now 3. The second wave, k turns, is already whole.
        const swell = fitTurns(Math.PI, 2 * Math.PI);
        return R + f * Math.cos(swell * rad) * Math.cos(Math.PI + k * rad);
      }
      case "doubleSine":
      case "doubleCos": {
        // Was sin(k * d + d) and sin(k * d - d): rates of k + 1 and k - 1 radians a degree.
        const up = fitTurns(k + 1, 360);
        const down = fitTurns(k - 1, 360);
        const first = this.type === "doubleSine" ? Math.sin(up * d) : Math.cos(up * d);
        return R + f * first * Math.sin(down * d);
      }
      case "superformula":
      case "maurer":
        // Worked out for the whole turn at once: `superRadii`, `maurerPoints`.
        return R;
    }
  }

  /** The point for one degree at radius `r`, in form pixels (y down, as the original's WinForms
   * space; the normal sine turns inside its wave, the others turn the whole curve). Not rounded
   * to whole pixels as the original's were: the window scales the curve up, so whole pixels
   * showed as small flat steps along the line. */
  private pointAt(d: number, r: number): { x: number; y: number } {
    const rad = (d * Math.PI) / 180;
    const angle = this.type === "normal" ? rad : rad + (this.rotation * Math.PI) / 180;
    return { x: this.center.x + r * Math.cos(angle), y: this.center.y + r * Math.sin(angle) };
  }

  /**
   * The closed curve in world units, built as the original did: a point every degree (0 to
   * 360), joined by a smooth closed curve. GDI+'s `DrawClosedCurve` is a cardinal spline at
   * tension 0.5, which is a Catmull-Rom spline; each segment is sampled `SPLINE_STEPS` times.
   */
  points(): { x: number; y: number }[] {
    if (this.type === "maurer") return this.maurerPoints();
    // A point a degree.
    const radii = this.type === "superformula" ? this.superRadii() : null;
    const raw: { x: number; y: number }[] = [];
    for (let d = 0; d <= this.maxDegrees; d++) raw.push(this.pointAt(d, radii ? radii[d]! : this.radiusAt(d)));
    const n = raw.length;
    const out: { x: number; y: number }[] = [];
    for (let i = 0; i < n; i++) {
      const p0 = raw[(i - 1 + n) % n]!;
      const p1 = raw[i]!;
      const p2 = raw[(i + 1) % n]!;
      const p3 = raw[(i + 2) % n]!;
      for (let k = 0; k < SPLINE_STEPS; k++) {
        const t = k / SPLINE_STEPS;
        const t2 = t * t;
        const t3 = t2 * t;
        const x = 0.5 * (2 * p1.x + (p2.x - p0.x) * t + (2 * p0.x - 5 * p1.x + 4 * p2.x - p3.x) * t2 + (3 * p1.x - p0.x - 3 * p2.x + p3.x) * t3);
        const y = 0.5 * (2 * p1.y + (p2.y - p0.y) * t + (2 * p0.y - 5 * p1.y + 4 * p2.y - p3.y) * t2 + (3 * p1.y - p0.y - 3 * p2.y + p3.y) * t3);
        out.push({ x: (x - CENTER.x) * UNITS_PER_PX, y: (CENTER.y - y) * UNITS_PER_PX });
      }
    }
    return out;
  }

  /**
   * The superformula's radius a degree (0 to 360): the shape scaled so its widest point is 1.2 x
   * the radius (its knobs can make some angles far bigger than others, so it is measured over
   * the whole turn), then a light ripple on top, the normal sine's (`frequency` waves of
   * `depth` / 12 pixels), whole waves, so it closes. Odd petal counts keep n3 = n2 (see `superformula`).
   */
  private superRadii(): number[] {
    const m = this.superPetals;
    const n3 = m % 2 === 0 ? this.superN3 : this.superN2;
    const shape: number[] = [];
    let widest = 0;
    for (let d = 0; d <= 360; d++) {
      const v = superformula((d * Math.PI) / 180, m, this.superN1, this.superN2, n3);
      shape.push(v);
      widest = Math.max(widest, v);
    }
    const scale = (this.radius * 1.2) / Math.max(widest, 1e-6);
    return shape.map((v, d) => v * scale + (this.depth / 12) * Math.sin((this.frequency * d * Math.PI) / 180));
  }

  /**
   * A Maurer rose, in world units: the rose r = sin(n * angle) visited every `d` degrees (0, d,
   * 2d, .. 360d) and joined by straight lines, which weave a web across its petals. It is drawn
   * as an open line (`draw`): at a whole step the 360th point lands exactly on the first, so it
   * closes; while the step drifts off a whole number it simply ends, rather than a closing
   * thread jumping back across the web. Between whole petal counts the two roses' radii are
   * blended at the same angles.
   */
  private maurerPoints(): { x: number; y: number }[] {
    const n0 = Math.floor(this.roseN);
    const tn = this.roseN - n0;
    const d = this.roseStep;
    const rot = (this.rotation * Math.PI) / 180;
    // Bigger than the other curves: its threads pack in tightly.
    const size = (this.radius + 60) * 1.6;
    const out: { x: number; y: number }[] = [];
    for (let k = 0; k <= 360; k++) {
      const angle = ((k * d) % 360) * (Math.PI / 180);
      const r = size * ((1 - tn) * Math.sin(n0 * angle) + tn * Math.sin((n0 + 1) * angle));
      const x = this.center.x + r * Math.cos(angle + rot);
      const y = this.center.y + r * Math.sin(angle + rot);
      out.push({ x: (x - CENTER.x) * UNITS_PER_PX, y: (CENTER.y - y) * UNITS_PER_PX });
    }
    return out;
  }
}

// ---- The demo ----

/** The scene: the camera, the curve and its transitions, the music and the pause state. */
class SineDemo extends Component {
  private camera!: Camera;
  private sine!: SineCircle;
  private showCentre = false;
  private curve!: LineRenderer2D;
  private centre!: LineRenderer2D;
  private music!: Music;
  private started = false;
  /** Seconds of song the transitions have played (kept to the music's beat clock). */
  private songTime = 0;
  private typeIndex = -1;
  private light = true;

  private radius!: Tween<number>;
  private frequency!: Tween<number>;
  private depth!: Tween<number>;
  private position!: Tween<{ x: number; y: number }>;
  private rotation!: Tween<number>;
  private colour!: Tween<Color>;
  /** The superformula's shape knobs (n1, n2, n3), wandering continuously. */
  private superN1!: Tween<number>;
  private superN2!: Tween<number>;
  private superN3!: Tween<number>;
  /** The Maurer rose's whole-degree step, picked on the beat, and a slow drift off it. */
  private roseBase = 31;
  private roseDrift!: Tween<number>;
  private blink = new Tween<number>({ start: 0, lerp: lerpNumber, pick: () => 1, duration: 0.1, loop: true, pingPong: true, enabled: true });

  private paused = true;
  private statsTimer = 0;

  override onAwake(): void {
    demo = this;
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 0, 10) });
    this.camera = cam.addComponent(Camera, { orthographic: true, orthographicSize: 5, backgroundColor: Color.white });

    this.sine = new SineCircle();
    this.curve = new GameObject("Sine Circle").addComponent(LineRenderer2D, { width: PEN_WIDTH * UNITS_PER_PX, loop: true });
    this.centre = new GameObject("Centre").addComponent(LineRenderer2D, {
      width: PEN_WIDTH * UNITS_PER_PX,
      color: Color.hex("#ff0000"),
      loop: true,
    });
    this.music = Music.create(BPM, BEATS_PER_BAR);
    this.music.addStem("song", "oldskool", "assets/oldskool.mp3", 1, SONG_BARS);
    this.music.onBeat((beat) => this.onBeat(beat));

    this.radius = new Tween<number>({
      start: 50,
      lerp: lerpNumber,
      pick: () => rand(20, FORM_H / 3),
      easing: Easings.easeIn,
      loop: true,
      pingPong: true,
      enabled: true,
    });
    this.frequency = new Tween<number>({ start: 24, lerp: lerpNumber, pick: () => rand(0, 85), easing: Easings.easeIn, loop: true, pingPong: true, enabled: true });
    this.depth = new Tween<number>({ start: 25, lerp: lerpNumber, pick: () => rand(0, 80), easing: Easings.easeIn, loop: true, pingPong: true, enabled: true });
    this.position = new Tween<{ x: number; y: number }>({
      start: { ...CENTER },
      lerp: (a, b, t) => ({ x: lerpNumber(a.x, b.x, t), y: lerpNumber(a.y, b.y, t) }),
      pick: () => ({ x: rand(FORM_W / 4, (FORM_W / 4) * 3), y: rand(FORM_H / 4, (FORM_H / 4) * 3) }),
      easing: Easings.easeIn,
      loop: true,
      enabled: true,
    });
    this.rotation = new Tween<number>({
      start: 0,
      lerp: lerpNumber,
      pick: () => rand(0, 360),
      easing: Easings.easeIn,
      loop: true,
      pingPong: true,
      halfDuration: true,
      enabled: true,
    });
    this.colour = new Tween<Color>({
      start: hsl(0, 1, 0.3),
      lerp: lerpColor,
      pick: () => hsl(Math.random(), 1, this.light ? 0.3 : 0.5),
      duration: COLOUR_BEATS * BEAT_SECONDS,
      easing: Easings.easeInOut,
      loop: true,
      pingPong: true,
      enabled: true,
    });
    // The superformula's knobs, each wandering to a new value every 8 beats. n1 stays low, where
    // the petals stand out (above 2 the shape is nearly a circle). n2 / n3 avoid 2, where
    // cos^2 + sin^2 = 1 makes a plain circle whatever n1 is: pinched petals from 0.3 to 1.4 or
    // bulging ones from 2.6 to 3.5 (they only pass through 2 on the way between).
    const knob = (start: number, pick: () => number) =>
      new Tween<number>({ start, lerp: lerpNumber, pick, duration: 8 * BEAT_SECONDS, easing: Easings.easeIn, loop: true, enabled: true });
    const side = () => (Math.random() < 0.6 ? rand(0.3, 1.4) : rand(2.6, 3.5));
    this.superN1 = knob(0.6, () => rand(0.3, 1.6));
    this.superN2 = knob(1, side);
    this.superN3 = knob(1.4, side);
    // The rose's step drifts no more than half a degree, over 16 beats: point k of the web moves
    // k times as far as the step does, so faster or wider would make the web flicker.
    this.roseDrift = new Tween<number>({ start: 0, lerp: lerpNumber, pick: () => rand(-0.5, 0.5), duration: 16 * BEAT_SECONDS, easing: Easings.easeInOut, loop: true, enabled: true });

    this.advanceType();
    this.setPaused(true);
    this.applyFrame();
    notify();
  }

  /** Left click: the next sine formula. */
  advanceType(): void {
    this.setType((this.typeIndex + 1) % SINE_TYPES.length);
  }

  /** Switches to one of the four formulas, with its transition speeds. */
  setType(index: number): void {
    this.typeIndex = index;
    const { type, fast } = SINE_TYPES[index]!;
    this.sine.type = type;
    const beats = fast ? FAST_BEATS : SLOW_BEATS;
    this.radius.duration = beats.radius * BEAT_SECONDS;
    this.frequency.duration = beats.frequency * BEAT_SECONDS;
    this.depth.duration = beats.depth * BEAT_SECONDS;
    this.position.duration = beats.position * BEAT_SECONDS;
    this.rotation.duration = beats.rotation * BEAT_SECONDS;
    notify();
  }

  /** Right click (and the menu): flips the background and the curve's colour range. */
  toggleBackground(): void {
    this.light = !this.light;
    this.camera.backgroundColor = this.light ? Color.white : Color.black;
    notify();
  }

  setPaused(on: boolean): void {
    this.paused = on;
    if (on) {
      this.music.pause();
    } else if (this.started) {
      this.music.resume();
    } else {
      // The first play starts the clock with the song.
      this.started = true;
      this.music.play("song", "now");
    }
    notify();
  }

  /** Song seconds until the music reaches `beat` (whole beats since it started). */
  private secondsTo(beat: number): number {
    return Math.max(0.05, beat * BEAT_SECONDS - this.songTime);
  }

  /** Each beat: on every second bar's downbeat the superformula and the rose take new whole
   * petal counts (and the rose a new step), a clean change on the beat; a beat before every
   * second bar, start the move that arrives on its downbeat. */
  private onBeat(beat: number): void {
    if (beat % (BEATS_PER_BAR * 2) === 0) {
      const s = this.sine;
      const others = SUPER_PETALS.filter((p) => p !== s.superPetals);
      s.superPetals = others[Math.floor(Math.random() * others.length)]!;
      s.roseN = 2 + Math.floor(Math.random() * 8);
      this.roseBase = ROSE_STEPS[Math.floor(Math.random() * ROSE_STEPS.length)]!;
    }
    if (beat % BEATS_PER_BAR !== BEATS_PER_BAR - 1) return;
    const downbeat = beat + 1;
    const bar = downbeat / BEATS_PER_BAR;
    if (bar % 4 === 0) {
      // The curve slams into a new place on the bar.
      this.position.kick({ x: rand(FORM_W / 4, (FORM_W / 4) * 3), y: rand(FORM_H / 4, (FORM_H / 4) * 3) }, this.secondsTo(downbeat));
    } else if (bar % 4 === 2) {
      // Its depth leaps to a new size on the bar, then eases back.
      this.depth.kick(this.depth.value < 45 ? rand(65, 90) : rand(0, 15), this.secondsTo(downbeat));
    }
  }

  /** How far the transitions move this frame: the frame's time pulled towards the music's clock
   * (which only moves as each audio block starts), so they keep to the beat without judder.
   * Nothing moves until the music's first beat. */
  private songStep(dt: number): number {
    const beat = this.music.beat;
    if (beat < 0) return 0;
    const behind = beat * BEAT_SECONDS - this.songTime;
    const step = Math.abs(behind) > 0.25 ? behind : dt + behind * 0.15;
    const moved = Math.max(0, step);
    this.songTime += moved;
    return moved;
  }

  togglePaused(): void {
    this.setPaused(!this.paused);
  }

  override onUpdate(dt: number): void {
    if (!this.paused) {
      const step = this.songStep(dt);
      for (const t of [this.radius, this.frequency, this.depth, this.position, this.rotation, this.colour, this.superN1, this.superN2, this.superN3, this.roseDrift]) t.update(step);
      this.applyFrame();
    }
    this.blink.update(dt);

    if (input.getKeyDown("Space")) this.togglePaused();
    if (input.getKeyDown("F5")) {
      this.showCentre = !this.showCentre;
      this.draw();
    }
    if (input.getKeyDown("F11")) Screen.fullScreen = !Screen.fullScreen;
    for (let i = 0; i < SINE_TYPES.length; i++) {
      if (input.getKeyDown(`Digit${i + 1}`)) this.setType(i);
    }
    if (input.getMouseButtonDown(0)) this.advanceType();
    if (input.getMouseButtonDown(1)) this.toggleBackground();

    this.statsTimer += dt;
    if (this.statsTimer >= 0.05) {
      this.statsTimer = 0;
      notify();
    }
  }

  private applyFrame(): void {
    const s = this.sine;
    s.radius = this.radius.value;
    // Rounded as the original's Integer properties are (`CInt`), the rotation clamped as its
    // GameObject's is.
    s.frequency = cint(this.frequency.value);
    s.depth = cint(this.depth.value);
    s.rotation = Math.min(360, Math.max(0, cint(this.rotation.value)));
    // The superformula's knobs and the rose's step (its petals change on the beat, `onBeat`).
    s.superN1 = this.superN1.value;
    s.superN2 = this.superN2.value;
    s.superN3 = this.superN3.value;
    s.roseStep = this.roseBase + this.roseDrift.value;
    s.center = { x: this.position.value.x, y: this.position.value.y };
    s.color = this.colour.value;
    this.draw();
  }

  /** Hands the curve (and the centre ring, F5) to their line renderers. */
  private draw(): void {
    // The rose is an open line that closes itself at a whole step (see `maurerPoints`).
    this.curve.loop = this.sine.type !== "maurer";
    this.curve.points = this.sine.points();
    this.curve.color = this.sine.color;
    const c = this.sine.center;
    const r = 6;
    this.centre.points = this.showCentre
      ? Array.from({ length: 24 }, (_, i) => ({
          x: (c.x + Math.cos((i / 24) * Math.PI * 2) * r - CENTER.x) * UNITS_PER_PX,
          y: (CENTER.y - c.y - Math.sin((i / 24) * Math.PI * 2) * r) * UNITS_PER_PX,
        }))
      : [];
  }

  /** What the HUD shows. */
  get stats(): { debug: string; extra: string; paused: boolean; textColor: string; blink: string; typeIndex: number } {
    const s = this.sine;
    const c = this.colour.value;
    const css = (x: Color) => `rgb(${Math.round(x.r * 255)}, ${Math.round(x.g * 255)}, ${Math.round(x.b * 255)})`;
    const blinkColour = lerpColor(Color.black, Color.white, this.blink.value);
    // The new formulas' own settings, beyond the original's frequency and depth (which the
    // superformula only uses for its ripple, and the rose not at all).
    let extra = "";
    if (s.type === "superformula") {
      const n3 = s.superPetals % 2 === 0 ? s.superN3 : s.superN2;
      extra = `Superformula [Petals:${s.superPetals}, n1:${s.superN1.toFixed(2)}, n2:${s.superN2.toFixed(2)}, n3:${n3.toFixed(2)}${s.superPetals % 2 === 0 ? "" : " (= n2: odd petals)"}, Ripple:${s.frequency} x ${(s.depth / 12).toFixed(1)}px]`;
    } else if (s.type === "maurer") {
      const drift = this.roseDrift.value;
      extra = `Maurer rose [Petals:${s.roseN}, Step:${s.roseStep.toFixed(2)}° (${this.roseBase} ${drift < 0 ? "-" : "+"} ${Math.abs(drift).toFixed(2)})]`;
    }
    return {
      debug: `Sine Generator [Position:${Math.round(s.center.x)},${Math.round(s.center.y)}, Rotation:${s.rotation.toFixed(2)}, Radius:${s.radius.toFixed(2)}, Frequency:${Math.round(s.frequency)}, Depth:${Math.round(s.depth)}, Type:${SINE_TYPES[this.typeIndex]?.type ?? "none"}]`,
      extra,
      paused: this.paused,
      textColor: css(c),
      blink: css(blinkColour),
      typeIndex: this.typeIndex,
    };
  }
}

// ---- HUD and menu (React) ----

let demo: SineDemo | null = null;
const listeners = new Set<() => void>();
function notify() {
  for (const f of listeners) f();
}

/** Re-renders the HUD whenever the demo says something changed. */
function useStats() {
  const read = () => demo?.stats ?? { debug: "", extra: "", paused: true, textColor: "#000", blink: "#000", typeIndex: -1 };
  const [view, setView] = useState(read);
  useEffect(() => {
    const update = () => setView(read());
    listeners.add(update);
    update();
    return () => {
      listeners.delete(update);
    };
  }, []);
  return view;
}

// Text only, as the original: its stats line, the keys, and a blinking [paused].
const HUD_KEYS = "1-6: sine type · Space: pause · F5: centre · F11: fullscreen";
const HUD_MOUSE = "Left-click: next sine circle · Right-click: switch background";

function Hud() {
  const s = useStats();
  return (
    <box style={{ width: "100%", height: "100%", padding: 14, flexDirection: "column", pointerEvents: "none" }}>
      <text style={{ color: s.textColor, fontSize: 12, fontFamily: "monospace" }}>{s.debug}</text>
      {s.extra !== "" ? <text style={{ color: s.textColor, fontSize: 12, fontFamily: "monospace" }}>{s.extra}</text> : null}
      <text style={{ color: "#808080", fontSize: 12, fontFamily: "monospace" }}>{`${SINE_TYPE_ORDER.map((t, i) => `${i + 1} ${SINE_NAMES[t]}${i === s.typeIndex ? "*" : ""}`).join(" · ")}`}</text>

      <box style={{ position: "absolute", left: 0, right: 0, bottom: 14, alignItems: "center", flexDirection: "column" }}>
        <text style={{ color: "#808080", fontSize: 13 }}>{`${HUD_MOUSE}`}</text>
        <text style={{ color: "#808080", fontSize: 13 }}>{HUD_KEYS}</text>
      </box>

      {s.paused ? (
        <box style={{ position: "absolute", left: 0, right: 0, top: 0, bottom: 0, alignItems: "center", justifyContent: "center" }}>
          <text style={{ color: s.blink, fontSize: 20 }}>[paused] Space to start</text>
        </box>
      ) : null}
    </box>
  );
}

register({ SineDemo });
createRoot().render(<Hud />);

