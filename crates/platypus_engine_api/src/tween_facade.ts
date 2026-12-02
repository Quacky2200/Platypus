// facade-when: TweenSequence Tween.color
// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

/** Eases a colour from `from` to `to`, calling `onUpdate(color)` each frame (blended channel by
 * channel, alpha too): `Tween.color(mat.color, Color.red, 0.5, c => (mat.color = c))` fades a
 * material, a light or a UI tint. */
function __xt_Tween_color(from: Color, to: Color, seconds: number, onUpdate: (color: Color) => void, ease?: Ease): Tween {
  return Tween.value(0, 1, seconds, (t: number) => onUpdate(from.lerp(to, t)), ease);
}

/** Tweens one after another (DOTween's sequence): `new TweenSequence().append(Tween.move(a, p, 0.4))
 * .append(Tween.scale(a, big, 0.2)).join(Tween.rotate(a, q, 0.2)).interval(0.5).append(...)`.
 * Each appended tween starts when everything before it has finished (its own delay counted from
 * there), a joined one together with the last appended. It works by setting the tweens' delays, so
 * add a tween to it as soon as it is made. A tween looping for ever ends the sequence there. */
class TweenSequence {
  private tweens: Tween[] = [];
  private end = 0;
  private lastStart = 0;
  private timer: Tween | null = null;
  private done: (() => void) | null = null;

  /** Adds `tween` after everything so far. */
  append(tween: Tween): TweenSequence {
    const start = this.end + tween.delaySeconds;
    this.lastStart = start;
    return this.add(tween, start);
  }

  /** Adds `tween` alongside the last appended one, starting when it starts. */
  join(tween: Tween): TweenSequence {
    return this.add(tween, this.lastStart + tween.delaySeconds);
  }

  /** A gap of `seconds` before the next appended tween. */
  interval(seconds: number): TweenSequence {
    this.end += Math.max(0, seconds);
    this.retime();
    return this;
  }

  /** Calls `fn` when the whole sequence has played (not when killed). */
  onComplete(fn: () => void): TweenSequence {
    this.done = fn;
    this.retime();
    return this;
  }

  /** How long it takes, from now. */
  get duration(): number {
    return this.end;
  }

  pause(): void {
    for (const t of this.tweens) t.pause();
    this.timer?.pause();
  }

  play(): void {
    for (const t of this.tweens) t.play();
    this.timer?.play();
  }

  /** Stops every tween where it is; `onComplete` doesn't run. */
  kill(): void {
    for (const t of this.tweens) t.kill();
    this.timer?.kill();
    this.timer = null;
  }

  private add(tween: Tween, start: number): TweenSequence {
    tween.delay(start);
    this.tweens.push(tween);
    this.end = Math.max(this.end, start + tween.duration);
    this.retime();
    return this;
  }

  /** The completion callback rides a silent tween as long as the sequence. */
  private retime(): void {
    const done = this.done;
    if (!done) return;
    this.timer?.kill();
    if (!Number.isFinite(this.end)) {
      this.timer = null;
      return;
    }
    this.timer = Tween.value(0, 1, this.end, (_v: number) => {}).onComplete(() => done());
  }
}
