// Sine Circle: a closed curve whose radius wobbles like a sine wave around a circle, ported
// from MiniGameEngine's SineDemo. The engine draws it with a LineRenderer2D (thick strokes drawn by Rust) and moves,
// sizes, rotates and recolours it with transitions (`tween.ts`). Keys 1-4 pick a sine formula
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

type SineType = "pi" | "normal" | "doubleSine" | "doubleCos";

/** The four formulas, in the order left click cycles them; fast or slow transitions. */
const SINE_TYPES: { type: SineType; fast: boolean }[] = [
  { type: "pi", fast: true },
  { type: "normal", fast: true },
  { type: "doubleSine", fast: false },
  { type: "doubleCos", fast: false },
];

const SINE_TYPE_ORDER: SineType[] = SINE_TYPES.map((t) => t.type);

/** Labels for the picker; the two double-wave curves are the original's, bugs and all. */
const SINE_NAMES: Record<SineType, string> = {
  pi: "Pi sine",
  normal: "Normal sine",
  doubleSine: "Double sine",
  doubleCos: "Double cos",
};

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

/** Degrees before 360 over which `closeSeam` bends the curve. */
const SEAM_DEGREES = 45;

/**
 * Bends the last `SEAM_DEGREES` of a curve's radii (one a degree, 0 to 360) so 360 meets 0.
 * Only the normal sine repeats every turn: the pi sine's `cos(PI * rad)` repeats every 2
 * radians, and the double ones take degrees as radians, so at 360 they end away from where they
 * started (the pi sine by about 0.37 x frequency) and the curve shows a niggle there. A cubic
 * correction, zero (and flat) where it starts, makes up the gap and the difference in slope at
 * 360. Where the slopes jump about (the double formulas, whose points are far apart), matching
 * them would only add a spike, so it then closes the gap alone, with a smooth step.
 */
function closeSeam(r: number[]): void {
  const last = r.length - 1; // the 360 degree radius
  const w = Math.min(SEAM_DEGREES, last - 1); // how many degrees the bend spreads over
  // How far the end misses the start: the niggle's size, in pixels of radius.
  const gap = r[0]! - r[last]!;
  // Which way the curve heads either side of the seam, in pixels a degree: leaving 0 and
  // arriving at 360. Equal slopes mean no corner once the gap is closed.
  const slopeStart = r[1]! - r[0]!;
  const slopeEnd = r[last]! - r[last - 1]!;
  // The slope the bend must add at its end, over the whole bend (it runs 0 to 1 as v).
  const s = (slopeStart - slopeEnd) * w;
  // The bend c(v) = a v^2 + b v^3: c(0) = 0 and c'(0) = 0, so it starts smoothly where the
  // curve is left alone, and c(1) = gap, c'(1) = s, so 360 lands on 0 heading the same way.
  let a = 3 * gap - s;
  let b = s - 2 * gap;
  // How far that bend strays on its way: a big slope difference makes it swing well past the
  // gap (the double formulas, whose degree-apart points jump about, not a real slope).
  let peak = 0;
  for (let i = 0; i <= w; i++) {
    const v = i / w;
    peak = Math.max(peak, Math.abs(a * v * v + b * v * v * v));
  }
  if (peak > 2 * Math.abs(gap) + 2) {
    // Then close the gap alone, with a smooth step (3v^2 - 2v^3), and let the spline round it.
    a = 3 * gap;
    b = -2 * gap;
  }
  // Add the bend to the last `w` degrees; at 360 (v = 1) the radius now equals the 0 one.
  for (let i = 1; i <= w; i++) {
    const v = i / w;
    r[last - w + i] = r[last - w + i]! + a * v * v + b * v * v * v;
  }
}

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

  // The original's drawing (its four `getPath(Degree)`s, ported as they were): each point is
  // worked out on its own, so nothing checks that the 360 degree point comes back to the 0 one,
  // and the curve shows a niggle there for every formula but the normal sine. Kept here so it
  // isn't lost; `radiusAt`, `pointAt` and `closeSeam` replace it, the radii worked out first so
  // the end can be bent to meet the start.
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

  /** The radius at one degree, in form pixels: the original's four formulas, unchanged. */
  private radiusAt(d: number): number {
    const rad = (d * Math.PI) / 180;
    const rot = (this.rotation * Math.PI) / 180;
    const R = this.radius;
    const f = this.frequency;
    const k = this.depth;
    switch (this.type) {
      case "normal":
        return R + k * Math.sin(f * (rad + rot));
      case "pi":
        return R + f * Math.cos(Math.PI * rad) * Math.cos(Math.PI + k * rad);
      case "doubleSine":
        return R + f * Math.sin(k * d + d) * Math.sin(k * d - d);
      case "doubleCos":
        return R + f * Math.cos(k * d + d) * Math.sin(k * d - d);
    }
  }

  /** The point for one degree at radius `r`, in whole form pixels (y down, as the original's
   * WinForms space; the normal sine turns inside its wave, the others turn the whole curve). */
  private pointAt(d: number, r: number): { x: number; y: number } {
    const rad = (d * Math.PI) / 180;
    const angle = this.type === "normal" ? rad : rad + (this.rotation * Math.PI) / 180;
    return { x: cint(this.center.x + r * Math.cos(angle)), y: cint(this.center.y + r * Math.sin(angle)) };
  }

  /**
   * The closed curve in world units, built as the original did: a point every degree (0 to
   * 360), joined by a smooth closed curve. GDI+'s `DrawClosedCurve` is a cardinal spline at
   * tension 0.5, which is a Catmull-Rom spline; each segment is sampled `SPLINE_STEPS` times.
   */
  points(): { x: number; y: number }[] {
    // Every radius first, so the seam can be checked: then the end bent to meet the start
    // (a whole turn only), then the points, rounded to whole pixels as the original's were.
    const radii: number[] = [];
    for (let d = 0; d <= this.maxDegrees; d++) radii.push(this.radiusAt(d));
    if (this.maxDegrees === 360) closeSeam(radii);
    const raw: { x: number; y: number }[] = [];
    for (let d = 0; d <= this.maxDegrees; d++) raw.push(this.pointAt(d, radii[d]!));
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

  /** Each beat: a beat before every second bar, start the move that arrives on its downbeat. */
  private onBeat(beat: number): void {    if (beat % BEATS_PER_BAR !== BEATS_PER_BAR - 1) return;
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
      for (const t of [this.radius, this.frequency, this.depth, this.position, this.rotation, this.colour]) t.update(step);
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
    s.center = { x: this.position.value.x, y: this.position.value.y };
    s.color = this.colour.value;
    this.draw();
  }

  /** Hands the curve (and the centre ring, F5) to their line renderers. */
  private draw(): void {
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
  get stats(): { debug: string; paused: boolean; textColor: string; blink: string; typeIndex: number } {
    const s = this.sine;
    const c = this.colour.value;
    const css = (x: Color) => `rgb(${Math.round(x.r * 255)}, ${Math.round(x.g * 255)}, ${Math.round(x.b * 255)})`;
    const blinkColour = lerpColor(Color.black, Color.white, this.blink.value);
    return {
      debug: `Sine Generator [Position:${Math.round(s.center.x)},${Math.round(s.center.y)}, Rotation:${s.rotation.toFixed(2)}, Radius:${s.radius.toFixed(2)}, Frequency:${Math.round(s.frequency)}, Depth:${Math.round(s.depth)}, Type:${SINE_TYPES[this.typeIndex]?.type ?? "none"}]`,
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
  const read = () => demo?.stats ?? { debug: "", paused: true, textColor: "#000", blink: "#000", typeIndex: -1 };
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
const HUD_KEYS = "1-4: sine type · Space: pause · F5: centre · F11: fullscreen";
const HUD_MOUSE = "Left-click: next sine circle · Right-click: switch background";

function Hud() {
  const s = useStats();
  return (
    <box style={{ width: "100%", height: "100%", padding: 14, flexDirection: "column", pointerEvents: "none" }}>
      <text style={{ color: s.textColor, fontSize: 12, fontFamily: "monospace" }}>{s.debug}</text>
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

