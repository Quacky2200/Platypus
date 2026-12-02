// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Behaviour trees and utility brains (the engine's `ai_facade.ts`, compiled with the program):
// the Rust test (tests/engine_api/ai.rs) checks what these report.

/** A guard's tree: chase while it sees, search for a while after, patrol otherwise. Returns what
 * it did each tick as `sees` changes. */
export function selectorFallsThroughAndInterrupts(): string {
  let sees = false;
  let search = 0;
  const log: string[] = [];
  const tree = new BehaviorTree(
    Bt.selector([
      Bt.sequence([
        Bt.condition(() => sees),
        Bt.action((dt: number): BtStatus => {
          log.push("chase");
          search = 2;
          return "running";
        }),
      ]),
      Bt.sequence([
        Bt.condition(() => search > 0),
        Bt.action((dt: number): BtStatus => {
          log.push("search");
          search -= 1;
          return search > 0 ? "running" : "success";
        }),
      ]),
      Bt.action((dt: number): BtStatus => {
        log.push("patrol");
        return "running";
      }),
    ]),
  );
  const pattern = [false, true, true, false, false, false, true];
  for (let i = 0; i < pattern.length; i++) {
    sees = pattern[i];
    tree.tick(0.1);
  }
  return log.join(",");
}

/** A sequence goes on from a running child next tick; a failure resets it; `wait` runs for its time. */
export function sequenceResumesAndWaits(): string {
  const log: string[] = [];
  let open = false;
  const tree = new BehaviorTree(
    Bt.sequence([
      Bt.action((dt: number): BtStatus => {
        log.push("walk");
        return "success";
      }),
      Bt.wait(0.25),
      Bt.condition(() => open),
      Bt.action((dt: number): BtStatus => {
        log.push("enter");
        return "success";
      }),
    ]),
  );
  const out: string[] = [];
  for (let i = 0; i < 4; i++) out.push(tree.tick(0.1));
  open = true;
  for (let i = 0; i < 4; i++) out.push(tree.tick(0.1));
  return `${out.join(",")}|${log.join(",")}`;
}

/** Decorators: invert, repeat three times, a cooldown, and a parallel that needs all or one. */
export function decorators(): string {
  let n = 0;
  const count = Bt.action((dt: number): BtStatus => {
    n++;
    return "success";
  });
  const rep = new BehaviorTree(Bt.repeat(3, count));
  const r: string[] = [];
  for (let i = 0; i < 3; i++) r.push(rep.tick(0.1));
  const inv = new BehaviorTree(Bt.invert(Bt.condition(() => false))).tick(0.1);
  let shots = 0;
  const gun = new BehaviorTree(
    Bt.cooldown(
      0.5,
      Bt.action((dt: number): BtStatus => {
        shots++;
        return "success";
      }),
    ),
  );
  for (let i = 0; i < 10; i++) gun.tick(0.1);
  const one = new BehaviorTree(Bt.parallel([Bt.condition(() => true), Bt.wait(1)], "one")).tick(0.1);
  const all = new BehaviorTree(Bt.parallel([Bt.condition(() => true), Bt.wait(1)], "all")).tick(0.1);
  return `${r.join(",")}|${n}|${inv}|${shots}|${one}|${all}`;
}

/** A utility brain picks the best score, sticks with the current one over a near tie, and calls
 * enter / exit as it switches. */
export function utilityBrainPicksAndSticks(): string {
  let danger = 0;
  let hunger = 0.5;
  const log: string[] = [];
  const flee = new UtilityAction("flee", () => danger, (dt: number) => {});
  const eat = new UtilityAction("eat", () => hunger, (dt: number) => {});
  flee.enter = () => {
    log.push("+flee");
  };
  flee.exit = () => {
    log.push("-flee");
  };
  const brain = new UtilityBrain([flee, eat]);
  const picks: string[] = [];
  const step = () => {
    const a = brain.tick(0.1);
    picks.push(a ? a.name : "none");
  };
  step();
  danger = 0.9;
  step();
  // A near tie: flee keeps it (0.55 + 0.1 beats 0.6).
  danger = 0.55;
  hunger = 0.6;
  step();
  danger = 0.1;
  step();
  const curves = `${Utility.linear(5, 0, 10)}|${Utility.inverse(2.5, 0, 10)}|${Utility.power(0.5, 0, 1, 2)}|${Utility.logistic(0.5, 0, 1)}`;
  return `${picks.join(",")}|${log.join(",")}|${curves}`;
}

/** The debug view: each node with what it said in the tree's last tick, "idle" for the ones that
 * didn't run (chase while the player is unseen, patrol once chase takes over). */
export function debugViewShowsTheLastTick(): string {
  let sees = false;
  const tree = new BehaviorTree(
    Bt.selector([
      Bt.sequence([
        Bt.condition(() => sees).named("sees player"),
        Bt.action((dt: number): BtStatus => "running").named("chase"),
      ]).named("hunt"),
      Bt.action((dt: number): BtStatus => "running").named("patrol"),
    ]),
  );
  tree.tick(0.1);
  const first = tree.describe();
  sees = true;
  tree.tick(0.1);
  const lines = tree.debugLines();
  return `${first}|${tree.describe()}|${lines.length},${lines[2].depth},${lines[2].kind}`;
}
