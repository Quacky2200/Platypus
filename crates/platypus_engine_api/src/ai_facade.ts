// facade-when: BehaviorTree Bt. BtNode BtStatus UtilityBrain UtilityAction Utility.
// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

/** What a behaviour tree node says when ticked: done, failed, or still at it. */
type BtStatus = "success" | "failure" | "running";

/** One node of a tree in its debug view (`BehaviorTree.debugLines`): how deep it is, its label
 * (or kind), its kind, and what it said in the tree's last tick ("idle": it didn't run). */
interface BtDebugLine {
  depth: number;
  name: string;
  kind: string;
  status: string;
}

/** Counts tree ticks, so a node knows whether it ran in its tree's latest one. */
let __btTicks = 0;

/** A behaviour tree node. Composites (`Bt.sequence`, `Bt.selector`, `Bt.parallel`) run children,
 * decorators (`Bt.invert`, `Bt.repeat`, `Bt.cooldown`) change one, leaves (`Bt.action`,
 * `Bt.condition`, `Bt.wait`) do the work. */
class BtNode {
  /** Its name in the debug view (`named`); its kind when empty. */
  label: string = "";
  /** What it said the last time it ran ("idle" before that). */
  lastStatus: string = "idle";
  /** The tree tick it last ran in. */
  lastTick: number = -1;
  /** Runs the node for a frame of `dt` seconds. */
  tick(dt: number): BtStatus {
    return "success";
  }
  /** Ticks it and remembers what it said, for the debug view: composites run their children with
   * this. */
  step(dt: number): BtStatus {
    const s = this.tick(dt);
    this.lastStatus = s;
    this.lastTick = __btTicks;
    return s;
  }
  /** Gives it a name in the debug view: `Bt.action(chase).named("chase")`. */
  named(label: string): BtNode {
    this.label = label;
    return this;
  }
  /** What kind of node it is ("sequence", "action", ..). */
  kind(): string {
    return "node";
  }
  /** The nodes under it. */
  childNodes(): BtNode[] {
    return [];
  }
  /** Forgets what it was in the middle of (a parent that moved on calls it). */
  reset(): void {}
  /** Whether it is a condition: sequences check theirs again every tick. */
  isCondition(): boolean {
    return false;
  }
}

/** A leaf that runs `fn(dt)` and says what it returns. */
class BtAction extends BtNode {
  private fn: (dt: number) => BtStatus;
  constructor(fn: (dt: number) => BtStatus) {
    super();
    this.fn = fn;
  }
  override tick(dt: number): BtStatus {
    return this.fn(dt);
  }
  override kind(): string {
    return "action";
  }
}

/** A leaf that succeeds when `fn()` is true, fails otherwise. */
class BtCondition extends BtNode {
  private fn: () => boolean;
  constructor(fn: () => boolean) {
    super();
    this.fn = fn;
  }
  override tick(dt: number): BtStatus {
    return this.fn() ? "success" : "failure";
  }
  override isCondition(): boolean {
    return true;
  }
  override kind(): string {
    return "condition";
  }
}

/** A leaf that is running for `seconds`, then succeeds. */
class BtWait extends BtNode {
  private seconds: number;
  private left: number;
  constructor(seconds: number) {
    super();
    this.seconds = seconds;
    this.left = seconds;
  }
  override tick(dt: number): BtStatus {
    this.left -= dt;
    if (this.left > 0) return "running";
    this.left = this.seconds;
    return "success";
  }
  override reset(): void {
    this.left = this.seconds;
  }
  override kind(): string {
    return "wait";
  }
}

/** Runs its children in order while they succeed: fails at the first that fails, runs while one
 * is running (and goes on from it next tick), succeeds when all have. The conditions before the
 * running child are checked again every tick, so `[condition(seesPlayer), action(chase)]` stops
 * chasing as soon as the player is out of sight (actions that already succeeded don't run again). */
class BtSequence extends BtNode {
  private children: BtNode[];
  private at = 0;
  constructor(children: BtNode[]) {
    super();
    this.children = children;
  }
  override tick(dt: number): BtStatus {
    for (let i = 0; i < this.at; i++) {
      const c = this.children[i];
      if (c.isCondition() && c.step(dt) === "failure") {
        this.reset();
        return "failure";
      }
    }
    while (this.at < this.children.length) {
      const s = this.children[this.at].step(dt);
      if (s === "running") return "running";
      if (s === "failure") {
        this.reset();
        return "failure";
      }
      this.at++;
    }
    this.reset();
    return "success";
  }
  override reset(): void {
    for (let i = 0; i < this.children.length; i++) this.children[i].reset();
    this.at = 0;
  }
  override kind(): string {
    return "sequence";
  }
  override childNodes(): BtNode[] {
    return this.children;
  }
}

/** Tries its children in order until one doesn't fail: succeeds at the first that succeeds, runs
 * while one is running, fails when all have. Each tick starts from the first again, so a child
 * further up takes over as soon as it can (a guard that becomes true interrupts what runs below). */
class BtSelector extends BtNode {
  private children: BtNode[];
  private running = -1;
  constructor(children: BtNode[]) {
    super();
    this.children = children;
  }
  override tick(dt: number): BtStatus {
    for (let i = 0; i < this.children.length; i++) {
      const s = this.children[i].step(dt);
      if (s === "failure") continue;
      // A higher child took over: the one that was running is interrupted.
      if (this.running >= 0 && this.running !== i) this.children[this.running].reset();
      this.running = s === "running" ? i : -1;
      return s;
    }
    if (this.running >= 0) this.children[this.running].reset();
    this.running = -1;
    return "failure";
  }
  override reset(): void {
    for (let i = 0; i < this.children.length; i++) this.children[i].reset();
    this.running = -1;
  }
  override kind(): string {
    return "selector";
  }
  override childNodes(): BtNode[] {
    return this.children;
  }
}

/** Ticks all its children each tick: succeeds when `need` of them have succeeded ("all" or
 * "one"), fails when that can no longer happen, runs otherwise. */
class BtParallel extends BtNode {
  private children: BtNode[];
  private needAll: boolean;
  constructor(children: BtNode[], need: string) {
    super();
    this.children = children;
    this.needAll = need !== "one";
  }
  override tick(dt: number): BtStatus {
    let ok = 0;
    let failed = 0;
    for (let i = 0; i < this.children.length; i++) {
      const s = this.children[i].step(dt);
      if (s === "success") ok++;
      if (s === "failure") failed++;
    }
    const n = this.children.length;
    if (this.needAll ? ok === n : ok > 0) {
      this.reset();
      return "success";
    }
    if (this.needAll ? failed > 0 : failed === n) {
      this.reset();
      return "failure";
    }
    return "running";
  }
  override reset(): void {
    for (let i = 0; i < this.children.length; i++) this.children[i].reset();
  }
  override kind(): string {
    return "parallel";
  }
  override childNodes(): BtNode[] {
    return this.children;
  }
}

/** Turns its child's success into failure and back (running stays running). */
class BtInvert extends BtNode {
  private child: BtNode;
  constructor(child: BtNode) {
    super();
    this.child = child;
  }
  override tick(dt: number): BtStatus {
    const s = this.child.step(dt);
    return s === "success" ? "failure" : s === "failure" ? "success" : "running";
  }
  override reset(): void {
    this.child.reset();
  }
  override kind(): string {
    return "invert";
  }
  override childNodes(): BtNode[] {
    return [this.child];
  }
}

/** Runs its child `times` times (-1: for ever, so it keeps running), failing if the child fails. */
class BtRepeat extends BtNode {
  private child: BtNode;
  private times: number;
  private done = 0;
  constructor(times: number, child: BtNode) {
    super();
    this.child = child;
    this.times = times;
  }
  override tick(dt: number): BtStatus {
    const s = this.child.step(dt);
    if (s === "running") return "running";
    if (s === "failure") {
      this.done = 0;
      return "failure";
    }
    this.done++;
    if (this.times >= 0 && this.done >= this.times) {
      this.done = 0;
      return "success";
    }
    return "running";
  }
  override reset(): void {
    this.child.reset();
    this.done = 0;
  }
  override kind(): string {
    return "repeat";
  }
  override childNodes(): BtNode[] {
    return [this.child];
  }
}

/** Lets its child run at most once every `seconds` (game time): fails while cooling down. */
class BtCooldown extends BtNode {
  private child: BtNode;
  private seconds: number;
  private readyAt = 0;
  private clock = 0;
  constructor(seconds: number, child: BtNode) {
    super();
    this.child = child;
    this.seconds = seconds;
  }
  override tick(dt: number): BtStatus {
    this.clock += dt;
    if (this.clock < this.readyAt) return "failure";
    const s = this.child.step(dt);
    if (s !== "running") this.readyAt = this.clock + this.seconds;
    return s;
  }
  override reset(): void {
    this.child.reset();
  }
  override kind(): string {
    return "cooldown";
  }
  override childNodes(): BtNode[] {
    return [this.child];
  }
}

/** Behaviour tree builders: `Bt.selector([Bt.sequence([Bt.condition(seesPlayer), Bt.action(chase)]), Bt.action(patrol)])`. */
const Bt = {
  action: (fn: (dt: number) => BtStatus): BtNode => new BtAction(fn),
  condition: (fn: () => boolean): BtNode => new BtCondition(fn),
  wait: (seconds: number): BtNode => new BtWait(seconds),
  sequence: (children: BtNode[]): BtNode => new BtSequence(children),
  selector: (children: BtNode[]): BtNode => new BtSelector(children),
  parallel: (children: BtNode[], need: string): BtNode => new BtParallel(children, need),
  invert: (child: BtNode): BtNode => new BtInvert(child),
  repeat: (times: number, child: BtNode): BtNode => new BtRepeat(times, child),
  cooldown: (seconds: number, child: BtNode): BtNode => new BtCooldown(seconds, child),
};

/** A behaviour tree: `tick(dt)` it once a frame (from `onUpdate`); `status` is the last result.
 * `describe()` / `debugLines()` show the tree and what each node said in the last tick. */
class BehaviorTree {
  readonly root: BtNode;
  status: BtStatus = "running";
  private lastTick = -1;
  constructor(root: BtNode) {
    this.root = root;
  }
  tick(dt: number): BtStatus {
    __btTicks++;
    this.lastTick = __btTicks;
    this.status = this.root.step(dt);
    return this.status;
  }
  reset(): void {
    this.root.reset();
    this.status = "running";
  }
  /** Every node, depth first, with what it said in the last tick ("idle" if it didn't run then):
   * for a debug panel. */
  debugLines(): BtDebugLine[] {
    const out: BtDebugLine[] = [];
    this.collect(this.root, 0, out);
    return out;
  }
  /** The tree as text, a node a line indented by depth: `selector: running`, `  action "chase": idle`. */
  describe(): string {
    const lines = this.debugLines();
    const text: string[] = [];
    for (let i = 0; i < lines.length; i++) {
      const l = lines[i];
      let indent = "";
      for (let d = 0; d < l.depth; d++) indent += "  ";
      const name = l.name === l.kind ? l.kind : `${l.kind} "${l.name}"`;
      text.push(`${indent}${name}: ${l.status}`);
    }
    return text.join("\n");
  }
  private collect(node: BtNode, depth: number, out: BtDebugLine[]): void {
    const kind = node.kind();
    out.push({
      depth: depth,
      name: node.label === "" ? kind : node.label,
      kind: kind,
      status: node.lastTick === this.lastTick ? node.lastStatus : "idle",
    });
    const kids = node.childNodes();
    for (let i = 0; i < kids.length; i++) this.collect(kids[i], depth + 1, out);
  }
}

/** One thing a utility brain could do: how much it wants to now (`score`, usually 0 to 1) and
 * what doing it is (`run(dt)`, each frame it is chosen; `enter` / `exit` when it starts and stops). */
class UtilityAction {
  readonly name: string;
  score: () => number;
  run: (dt: number) => void;
  enter: () => void = () => {};
  exit: () => void = () => {};
  constructor(name: string, score: () => number, run: (dt: number) => void) {
    this.name = name;
    this.score = score;
    this.run = run;
  }
}

/** Picks, each tick, the action that scores highest and runs it. The one already running gets
 * `stickiness` added to its score, so two close scores don't flip back and forth every frame. */
class UtilityBrain {
  readonly actions: UtilityAction[];
  stickiness = 0.1;
  current: UtilityAction | null = null;
  constructor(actions: UtilityAction[]) {
    this.actions = actions;
  }
  tick(dt: number): UtilityAction | null {
    let best: UtilityAction | null = null;
    let bestScore = -Infinity;
    for (let i = 0; i < this.actions.length; i++) {
      const a = this.actions[i];
      const s = a.score() + (a === this.current ? this.stickiness : 0);
      if (s > bestScore) {
        best = a;
        bestScore = s;
      }
    }
    if (best !== this.current) {
      if (this.current) this.current.exit();
      if (best) best.enter();
      this.current = best;
    }
    if (best) best.run(dt);
    return best;
  }
}

/** `x` from `min`..`max` onto 0..1, clamped. */
function utilityShare(x: number, min: number, max: number): number {
  const v = (x - min) / (max - min);
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

/** Response curves for utility scores: each maps `x` from `min`..`max` onto 0..1. */
const Utility = {
  /** Straight up from 0 at `min` to 1 at `max`. */
  linear: (x: number, min: number, max: number): number => utilityShare(x, min, max),
  /** Rising slowly, then fast (`power` 2: a square). */
  power: (x: number, min: number, max: number, power: number): number => Math.pow(utilityShare(x, min, max), power),
  /** An S: low, a steep middle at half way, high. */
  logistic: (x: number, min: number, max: number): number => 1 / (1 + Math.exp(-10 * (utilityShare(x, min, max) - 0.5))),
  /** 1 at `min` down to 0 at `max`. */
  inverse: (x: number, min: number, max: number): number => 1 - utilityShare(x, min, max),
};
