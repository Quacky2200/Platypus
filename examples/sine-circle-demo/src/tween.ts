// Transitions, ported from MiniGameEngine's `Transition` classes: a value eases from one
// target to the next over a duration. `loop` starts a new pass when one ends, `pingPong`
// runs it back to the start (a whole cycle), and `pick` chooses each new target (the
// random transitions). `halfDuration` makes each leg take half the duration, so a
// ping-pong cycle takes one `duration`.

export type Easing = (t: number) => number;

/** The original's `CubicBezierLerp` (MiniGameEngine's Utils.vb): the curve through (0,0),
 * (x1,y1), (x2,y2), (1,1) taken at parameter `t` for both x and y, then blended by `t`. It
 * doesn't solve for x as CSS does, so its ease-in keeps moving the whole way (0.58 at half
 * time, where CSS's waits at 0.32 and then dashes). */
export function cubicBezier(x1: number, y1: number, x2: number, y2: number): Easing {
  const b = (p1: number, p2: number, t: number) => 3 * (1 - t) * (1 - t) * t * p1 + 3 * (1 - t) * t * t * p2 + t * t * t;
  return (t) => (1 - t) * b(x1, x2, t) + t * b(y1, y2, t);
}

/** The easings the original used (its W3C CSS control points, eased its way). */
export const Easings = {
  linear: (t: number) => t,
  easeIn: cubicBezier(0.42, 0, 1, 1),
  easeInOut: cubicBezier(1, 0.5, 0, 0),
};

export interface TweenOptions<T> {
  start: T;
  /** Seconds. */
  duration?: number;
  lerp: (a: T, b: T, t: number) => T;
  /** Picks the next target. Without it the target stays put. */
  pick?: () => T;
  easing?: Easing;
  loop?: boolean;
  pingPong?: boolean;
  halfDuration?: boolean;
  enabled?: boolean;
}

export class Tween<T> {
  value: T;
  duration: number;
  easing: Easing;
  loop: boolean;
  pingPong: boolean;
  halfDuration: boolean;
  enabled: boolean;
  pick: (() => T) | null;
  private a: T;
  private b: T;
  private t = 0;
  private forward = true;
  /** Seconds the current pass takes when `kick` set it (0: the usual). */
  private kickLength = 0;
  private readonly lerp: (a: T, b: T, t: number) => T;

  constructor(o: TweenOptions<T>) {
    this.a = o.start;
    this.b = o.pick ? o.pick() : o.start;
    this.value = o.start;
    this.lerp = o.lerp;
    this.duration = o.duration ?? 1;
    this.easing = o.easing ?? Easings.linear;
    this.loop = o.loop ?? false;
    this.pingPong = o.pingPong ?? false;
    this.halfDuration = o.halfDuration ?? false;
    this.enabled = o.enabled ?? false;
    this.pick = o.pick ?? null;
  }

  /** The value the current pass is heading to. */
  get target(): T {
    return this.b;
  }

  /** Heads for `to` from where it is now, arriving in `seconds` (on the beat), then carries on
   * as before: a ping-pong one eases back, a looping one picks its next target. */
  kick(to: T, seconds: number): void {
    this.a = this.value;
    this.b = to;
    this.t = 0;
    this.forward = true;
    this.kickLength = Math.max(seconds, 0.001);
  }

  update(dt: number): void {
    if (!this.enabled) return;
    const length = this.kickLength > 0 ? this.kickLength : this.duration * (this.halfDuration ? 0.5 : 1);
    this.t = Math.min(1, this.t + dt / Math.max(length, 0.001));
    const e = this.easing(this.forward ? this.t : 1 - this.t);
    this.value = this.lerp(this.a, this.b, e);
    if (this.t < 1) return;

    this.t = 0;
    this.kickLength = 0;
    if (this.pingPong) {
      this.forward = !this.forward;
      // A whole cycle is done once the value is back at the start: pick a new end.
      if (this.forward && this.pick) this.b = this.pick();
    } else if (this.loop) {
      this.a = this.b;
      if (this.pick) this.b = this.pick();
    } else {
      this.enabled = false;
    }
  }
}

/** Linear interpolation for numbers. */
export const lerpNumber = (a: number, b: number, t: number) => a + (b - a) * t;
