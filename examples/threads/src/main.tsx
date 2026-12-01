// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Threads: a stress scene for the engine's worker pool (`platypus_jobs`). Forty-eight piles of
// crates fall and tumble, each its own physics island, so rapier's parallel solver spreads them
// over the cores; thirty-two fountains keep about twenty thousand particles alive, so particle
// systems step and build their quads on the pool. Every eight seconds the crates are lifted back
// up and dropped again, so the solver never runs out of work.
//
// Run it with different pool sizes to see the difference (`PLATYPUS_JOBS=1` runs the work in turn):
//   platypus-app examples/threads --bench ...         (frame times, no window)
//   PLATYPUS_JOBS=1 platypus-app examples/threads
//
// Keys: A / D turn the camera, P pauses the drops.

const PILES_X = 8;
const PILES_Z = 6;
const PER_PILE = 30;
const FOUNTAINS = 32;
const DROP_EVERY = 8; // seconds
const CRATE = 0.45;

const hud = { bodies: 0, particles: 0, frameMs: 0, fps: 0, drops: 0, paused: false };
let refreshHud = () => {};

class Threads extends Component {
  private yaw = 30;
  private crates: GameObject[] = [];
  private homes: Vector3[] = [];
  private fountains: ParticleSystem[] = [];
  private sinceDrop = 0;
  private frames = 0;
  private frameTime = 0;

  override onStart() {
    const cam = new GameObject("Main Camera");
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1d2430") });
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-55, 35, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.2, shadows: "hard" });

    const floor = new GameObject("Floor");
    const mesh = new GameObject("Floor mesh", { parent: floor, scale: Vector3.one.scale(6) });
    mesh.addComponent(MeshRenderer, { mesh: "plane", material: new Material(Color.hex("#4a5566"), Color.black, 0.2) });
    floor.addComponent(BoxCollider, { size: new Vector3(60, 0.2, 60), center: new Vector3(0, -0.1, 0) });

    const shades = ["#d9a066", "#a8703c", "#c9c06a", "#7aa6c2"].map((c) => new Material(Color.hex(c), Color.black, 0.35));
    for (let pz = 0; pz < PILES_Z; pz++) {
      for (let px = 0; px < PILES_X; px++) {
        const cx = (px - (PILES_X - 1) / 2) * 3.2;
        const cz = (pz - (PILES_Z - 1) / 2) * 3.2;
        for (let i = 0; i < PER_PILE; i++) {
          // A loose column, a little off true so it topples.
          const home = new Vector3(cx + Math.sin(i * 1.7) * 0.12, 1 + i * (CRATE + 0.05), cz + Math.cos(i * 2.3) * 0.12);
          const c = GameObject.createPrimitive("cube", { position: home, scale: Vector3.one.scale(CRATE) });
          c.addComponent(BoxCollider);
          c.addComponent(Rigidbody, { mass: 1 });
          c.getComponent(MeshRenderer)!.material = shades[(px + pz + i) % shades.length]!;
          this.crates.push(c);
          this.homes.push(home);
        }
      }
    }
    hud.bodies = this.crates.length;

    for (let i = 0; i < FOUNTAINS; i++) {
      const a = (i / FOUNTAINS) * Math.PI * 2;
      const go = new GameObject("fountain", { position: new Vector3(Math.cos(a) * 16, 0, Math.sin(a) * 16) });
      const ps = go.addComponent(ParticleSystem, {
        loop: true,
        rateOverTime: 400,
        maxParticles: 900,
        startLifetime: [1.4, 2.2],
        startSpeed: [5, 8],
        startSize: [0.12, 0.25],
        randomSeed: 17 + i * 7919,
        startColor: Color.hex(i % 2 === 0 ? "#7fd4ff" : "#ffd27f"),
        shape: { type: "cone", radius: 0.2, angle: 14 },
        gravityModifier: 1,
        simulationSpace: "world",
        blendMode: "additive",
      });
      ps.addSizeKey(0, 1);
      ps.addSizeKey(1, 0.2);
      this.fountains.push(ps);
    }
    this.placeCamera();
  }

  private placeCamera() {
    const cam = Camera.main;
    if (!cam) return;
    const a = (this.yaw * Math.PI) / 180;
    cam.transform.position = new Vector3(Math.sin(a) * 30, 17, Math.cos(a) * 30);
    cam.transform.lookAt(new Vector3(0, 2, 0));
  }

  /** Lifts every crate back over its pile and lets it fall again. */
  private drop() {
    for (let i = 0; i < this.crates.length; i++) {
      const c = this.crates[i]!;
      c.transform.position = this.homes[i]!;
      c.transform.rotation = Quaternion.identity;
      const body = c.getComponent(Rigidbody)!;
      body.velocity = Vector3.zero;
      body.angularVelocity = Vector3.zero;
    }
    hud.drops++;
  }

  override onUpdate(dt: number) {
    if (input.getKey("KeyA")) this.yaw -= 40 * dt;
    if (input.getKey("KeyD")) this.yaw += 40 * dt;
    if (input.getKeyDown("KeyP")) hud.paused = !hud.paused;
    this.placeCamera();
    if (!hud.paused) {
      this.sinceDrop += dt;
      if (this.sinceDrop >= DROP_EVERY) {
        this.sinceDrop = 0;
        this.drop();
      }
    }
    // The HUD twice a second: frame time averaged over the frames since.
    this.frames++;
    this.frameTime += Time.unscaledDeltaTime;
    if (this.frameTime >= 0.5) {
      hud.frameMs = (this.frameTime / this.frames) * 1000;
      hud.fps = Application.fps;
      hud.particles = this.fountains.reduce((n, ps) => n + ps.particleCount, 0);
      this.frames = 0;
      this.frameTime = 0;
      refreshHud();
    }
  }
}

register({ Threads });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refreshHud = () => setTick((t) => t + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Threads</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${hud.frameMs.toFixed(2)} ms a frame  ·  ${hud.fps.toFixed(0)} fps`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${hud.bodies} bodies  ·  ${hud.particles} particles  ·  drop ${hud.drops}${hud.paused ? " (paused)" : ""}`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>A / D turn · P pause the drops · PLATYPUS_JOBS=n sets the pool</text>
    </box>
  );
}

createRoot().render(<Hud />);
