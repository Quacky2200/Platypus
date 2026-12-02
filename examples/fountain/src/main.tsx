// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// A fountain of balls, built from three gameplay helpers. The balls come from a `Pool` (the same
// few dozen objects used again: `Pool.get`, `Pool.release`), the waves are a coroutine (an `async`
// loop that `await`s `Time.wait`, so it slows and stops with `Time.timeScale`), and the HUD hears
// about each shot over the `EventBus` without the fountain knowing it exists. Keys: Space a big
// burst, P pauses time.

const hud = { shots: 0, waiting: 0, paused: false };
let refresh = () => {};

// The HUD's side: it only knows the event's name.
EventBus.on("ballFired", () => {
  hud.shots++;
});

class Fountain extends Component {
  private prefab: Prefab | null = null;
  private running = true;

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 5, 14) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1c2431") });
    cam.transform.lookAt(new Vector3(0, 3, 0));
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-50, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const floor = GameObject.createPrimitive("cube", { position: new Vector3(0, -0.25, 0), scale: new Vector3(24, 0.5, 24) });
    floor.getComponent(MeshRenderer)!.material = new Material(Color.hex("#3a4456"), Color.black, 0.2);
    const basin = GameObject.createPrimitive("cylinder", { position: new Vector3(0, 0.3, 0), scale: new Vector3(1.6, 0.3, 1.6) });
    basin.getComponent(MeshRenderer)!.material = new Material(Color.hex("#c9c3b6"), Color.black, 0.4);
    // Primitives come without colliders: the balls land on the floor and the basin (a box will do).
    floor.addComponent(BoxCollider);
    basin.addComponent(BoxCollider);

    // The ball the pool copies: made once, kept as a prefab, the original put away.
    const ball = GameObject.createPrimitive("sphere", { scale: Vector3.one.scale(0.3) });
    ball.getComponent(MeshRenderer)!.material = new Material(Color.hex("#5fa8d3"), Color.black, 0.7);
    ball.addComponent(SphereCollider);
    ball.addComponent(Rigidbody, { mass: 0.2 });
    this.prefab = Prefab.fromObject(ball);
    ball.destroy();
    Pool.prewarm(this.prefab, 40);
    this.waves();
  }

  /** The coroutine: a wave of eight every 0.6 s of game time, for as long as the fountain runs. */
  private async waves() {
    let wave = 0;
    while (this.running) {
      for (let i = 0; i < 8; i++) {
        this.fire((wave * 8 + i) * 0.7, 6);
        await Time.wait(0.05);
      }
      wave++;
      await Time.wait(0.6);
    }
  }

  /** One ball out of the pool, thrown up and out at `angle`; back in the pool 2.5 s later. */
  private async fire(angle: number, speed: number) {
    const prefab = this.prefab;
    if (!prefab) return;
    const b = Pool.get(prefab);

    b.transform.position = new Vector3(0, 0.8, 0);
    const body = b.getComponent(Rigidbody)!;
    body.velocity = new Vector3(Math.cos(angle) * 2.2, speed, Math.sin(angle) * 2.2);
    body.angularVelocity = Vector3.zero;
    EventBus.emit("ballFired");
    await Time.wait(2.5);
    Pool.release(b);
  }

  override onUpdate() {
    if (input.getKeyDown("Space")) {
      for (let i = 0; i < 24; i++) this.fire((i / 24) * Math.PI * 2, 8);
    }
    if (input.getKeyDown("KeyP")) {
      hud.paused = !hud.paused;
      Time.timeScale = hud.paused ? 0 : 1;
    }
    if (this.prefab) hud.waiting = Pool.freeCount(this.prefab);
    refresh();
  }

  override onDestroy() {
    this.running = false;
  }
}

register({ Fountain });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Fountain</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${hud.shots} shots (heard over the EventBus)`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${hud.waiting} balls waiting in the pool`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>{`Space burst  ·  P ${hud.paused ? "resume" : "pause"} time`}</text>
    </box>
  );
}

createRoot().render(<Hud />);
