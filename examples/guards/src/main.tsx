// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Game AI: a guard run by a behaviour tree and a deer run by a utility brain, both watching you.
// The guard (`BehaviorTree`) chases while it can see you (`Perception.canSee`: its view cone,
// its range, and nothing in the way), searches where it last saw you for a few seconds, and
// otherwise walks its patrol; its colour says which. The deer (`UtilityBrain`) weighs fleeing
// (stronger the nearer you are), drinking (as it gets thirsty) and grazing, and does whichever
// scores highest. You walk a loop round the wall on your own; WASD takes over. The panel on the
// right is the tree's debug view (`debugLines`): green succeeded, red failed, yellow running, grey
// didn't run this frame.

const hud = { guard: "patrol", deer: "graze", seen: false, manual: false };
let refresh = () => {};
/** The guard's tree as its debug view shows it after each tick. */
let treeLines: BtDebugLine[] = [];
const STATUS_COLORS: Record<string, string> = { success: "#7fc97f", failure: "#e07a7a", running: "#f0c674", idle: "#5c6677" };

function flat(v: Vector3): Vector3 {
  return new Vector3(v.x, 0, v.z);
}

/** Moves `go` towards `goal` at `speed`, facing where it goes; whether it got there. */
function walk(go: GameObject, goal: Vector3, speed: number, dt: number): boolean {
  const at = go.transform.position;
  const to = flat(goal.sub(at));
  const d = to.magnitude;
  if (d < 0.1) return true;
  const step = Math.min(d, speed * dt);
  const next = at.add(to.normalized.scale(step));
  go.transform.position = next;
  go.transform.lookAt(next.add(to.normalized));
  return false;
}

function body(name: string, at: Vector3, color: Color, height: number): GameObject {
  const go = GameObject.createPrimitive("capsule", { position: at.add(new Vector3(0, height / 2, 0)), scale: new Vector3(0.6, height / 2, 0.6) });
  go.name = name;
  go.getComponent(MeshRenderer)!.material = new Material(color, Color.black, 0.4);
  return go;
}

class World extends Component {
  private player: GameObject | null = null;
  private guard: GameObject | null = null;
  private deer: GameObject | null = null;
  private tree: BehaviorTree | null = null;
  private brain: UtilityBrain | null = null;
  private patrol = [new Vector3(-6, 0, -6), new Vector3(6, 0, -6), new Vector3(6, 0, 2), new Vector3(-6, 0, 2)];
  private patrolAt = 0;
  private lastSeen = Vector3.zero;
  private searchLeft = 0;
  private loopTime = 0;
  private thirst = 0.2;
  private pond = new Vector3(7, 0, 6);

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 18, 12) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1b222d") });
    cam.transform.lookAt(new Vector3(0, 0, 0));
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-60, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const floor = GameObject.createPrimitive("cube", { position: new Vector3(0, -0.25, 0), scale: new Vector3(20, 0.5, 16) });
    floor.getComponent(MeshRenderer)!.material = new Material(Color.hex("#4a5a48"), Color.black, 0.1);
    // A wall to hide behind, and the deer's pond.
    const wall = GameObject.createPrimitive("cube", { position: new Vector3(0, 1, -1.5), scale: new Vector3(5, 2, 0.6) });
    wall.getComponent(MeshRenderer)!.material = new Material(Color.hex("#8d8577"), Color.black, 0.3);
    const pond = GameObject.createPrimitive("cylinder", { position: this.pond.add(new Vector3(0, 0.02, 0)), scale: new Vector3(3, 0.02, 3) });
    pond.getComponent(MeshRenderer)!.material = new Material(Color.hex("#3d6f9e"), Color.black, 0.9);
    // Only water to look at: its capsule collider would stand up out of the floor.
    pond.getComponent(CapsuleCollider)?.destroy();

    this.player = body("Player", new Vector3(0, 0, -5), Color.hex("#f2cc8f"), 1.6);
    this.guard = body("Guard", this.patrol[0], Color.hex("#4a6fa5"), 1.8);
    this.deer = body("Deer", new Vector3(5, 0, 5), Color.hex("#b07d4f"), 1.2);

    // The guard's mind: the first branch that doesn't fail wins, every tick.
    this.tree = new BehaviorTree(
      Bt.selector([
        Bt.sequence([
          Bt.condition(() => this.seesPlayer()).named("sees you"),
          Bt.action((dt) => this.chase(dt)).named("chase"),
        ]).named("hunt"),
        Bt.sequence([
          Bt.condition(() => this.searchLeft > 0).named("lost you lately"),
          Bt.action((dt) => this.search(dt)).named("search"),
        ]).named("look around"),
        Bt.action((dt) => this.walkPatrol(dt)).named("patrol"),
      ]),
    );

    // The deer's needs, scored 0 to 1.
    const flee = new UtilityAction("flee", () => Utility.inverse(this.distanceToPlayer(), 2, 7), (dt) => this.flee(dt));
    const drink = new UtilityAction("drink", () => Utility.power(this.thirst, 0.3, 1, 2), (dt) => this.drink(dt));
    const graze = new UtilityAction("graze", () => 0.25, (dt) => this.graze(dt));
    this.brain = new UtilityBrain([flee, drink, graze]);
  }

  private seesPlayer(): boolean {
    const g = this.guard;
    const p = this.player;
    const seen = g !== null && p !== null && Perception.canSee(g, p, 80, 11);
    hud.seen = seen;
    if (seen && p) {
      this.lastSeen = p.transform.position;
      this.searchLeft = 4;
    }
    return seen;
  }

  private chase(dt: number): BtStatus {
    hud.guard = "chase";
    // Slower than you: you can get away round the wall.
    if (this.guard && this.player) walk(this.guard, this.player.transform.position, 1.4, dt);
    return "running";
  }

  private search(dt: number): BtStatus {
    hud.guard = "search";
    this.searchLeft -= dt;
    if (this.guard) walk(this.guard, this.lastSeen, 2, dt);
    return this.searchLeft > 0 ? "running" : "success";
  }

  private walkPatrol(dt: number): BtStatus {
    hud.guard = "patrol";
    if (this.guard && walk(this.guard, this.patrol[this.patrolAt], 1.8, dt)) {
      this.patrolAt = (this.patrolAt + 1) % this.patrol.length;
    }
    return "running";
  }

  private distanceToPlayer(): number {
    if (!this.deer || !this.player) return 100;
    return flat(this.deer.transform.position.sub(this.player.transform.position)).magnitude;
  }

  private flee(dt: number) {
    hud.deer = "flee";
    const d = this.deer;
    const p = this.player;
    if (!d || !p) return;
    const away = flat(d.transform.position.sub(p.transform.position)).normalized;
    const goal = d.transform.position.add(away.scale(3));
    walk(d, new Vector3(Mathf.clamp(goal.x, -9, 9), 0, Mathf.clamp(goal.z, -7, 7)), 4, dt);
  }

  private drink(dt: number) {
    hud.deer = "drink";
    if (this.deer && walk(this.deer, this.pond.add(new Vector3(-2.6, 0, 0)), 1.5, dt)) this.thirst = Math.max(0, this.thirst - dt * 0.5);
  }

  private graze(dt: number) {
    hud.deer = "graze";
  }

  override onUpdate(dt: number) {
    const p = this.player;
    if (!p) return;
    let x = 0;
    let z = 0;
    if (input.getKey("KeyA")) x -= 1;
    if (input.getKey("KeyD")) x += 1;
    if (input.getKey("KeyW")) z -= 1;
    if (input.getKey("KeyS")) z += 1;
    if (x !== 0 || z !== 0) hud.manual = true;
    if (hud.manual) {
      if (x !== 0 || z !== 0) walk(p, p.transform.position.add(new Vector3(x, 0, z)), 3, dt);
    } else {
      // Round the wall: in the guard's sight on the far side, hidden behind it on the near.
      this.loopTime += dt;
      const a = this.loopTime * 0.45;
      walk(p, new Vector3(Math.cos(a) * 5, 0, -1.5 + Math.sin(a) * 3.2), 4, dt);
    }
    this.thirst = Math.min(1, this.thirst + dt * 0.1);
    this.tree?.tick(dt);
    this.brain?.tick(dt);
    if (this.tree) treeLines = this.tree.debugLines();
    const mr = this.guard?.getComponent(MeshRenderer);
    if (mr) mr.material.color = hud.guard === "chase" ? Color.hex("#d1495b") : hud.guard === "search" ? Color.hex("#edae49") : Color.hex("#4a6fa5");
    refresh();
  }
}

register({ World });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ width: "100%", height: "100%", pointerEvents: "none" }}>
      <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4 }}>
        <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Guards</text>
        <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`guard (behaviour tree): ${hud.guard}${hud.seen ? "  ·  sees you" : ""}`}</text>
        <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`deer (utility brain): ${hud.deer}`}</text>
        <text style={{ color: "#8f9bb0", fontSize: 12 }}>{hud.manual ? "WASD walk" : "walking on its own · WASD to take over"}</text>
      </box>
      {/* The guard's tree, each node coloured by what it said this frame (`debugLines`). */}
      <box style={{ position: "absolute", right: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 2 }}>
        <text style={{ color: "#ffffff", fontSize: 13, fontWeight: 700 }}>guard's tree</text>
        {treeLines.map((l, i) => (
          <text key={`${i}`} style={{ color: STATUS_COLORS[l.status] ?? "#c8d4e4", fontSize: 12, paddingLeft: l.depth * 14 }}>
            {l.name === l.kind ? l.kind : `${l.kind} · ${l.name}`}
          </text>
        ))}
      </box>
    </box>
  );
}

createRoot().render(<Hud />);
