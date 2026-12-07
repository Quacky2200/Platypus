// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Draw calls: a city of tens of thousands of static blocks, a few thousand moving ones and
// sixteen materials, seen by an orbiting camera. It measures what the renderer costs per object
// (the per-frame copy into the renderer, culling, instance uploads, draws): the baseline for
// GPU-driven rendering (TODO.md M11.e). `-- --blocks N` sets the static count (default 40000),
// `-- --movers N` the moving ones (default 2000). Keys: A / D orbit, W / S zoom, Space pauses movers.

function arg(name: string, fallback: number): number {
  const i = Application.args.indexOf(name);
  if (i < 0 || i + 1 >= Application.args.length) return fallback;
  const v = Number(Application.args[i + 1]);
  return Number.isFinite(v) && v >= 0 ? v : fallback;
}

const BLOCKS = arg("--blocks", 40000);
const MOVERS = arg("--movers", 2000);
const MATERIALS = 16;

const hud = { frameMs: 0, fps: 0, paused: false, occlusion: arg("--occlusion", 0) > 0 };
let refresh = () => {};

class City extends Component {
  private yaw = 20;
  private distance = 140;
  private movers: GameObject[] = [];
  private homes: Vector3[] = [];
  private time = 0;
  private frames = 0;
  private frameTime = 0;
  private camera: Camera | null = null;

  override onStart() {
    const cam = new GameObject("Main Camera");
    this.camera = cam.addComponent(Camera, { fieldOfView: 55, farClipPlane: 600, backgroundColor: Color.hex("#9fb4c8") });
    this.camera.useOcclusionCulling = hud.occlusion;
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-50, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "hard" });
    const ground = new GameObject("Ground", { scale: Vector3.one.scale(40) });
    ground.addComponent(MeshRenderer, { mesh: "plane", material: new Material(Color.hex("#5a6470"), Color.black, 0.1) });

    const palette = [
      "#e6b8a2", "#e6d2a2", "#d8e6a2", "#b8e6a2", "#a2e6b8", "#a2e6d8", "#a2d2e6", "#a2b8e6",
      "#b8a2e6", "#d2a2e6", "#e6a2d8", "#e6a2b8", "#c9c9c9", "#9fb0c2", "#c2a98f", "#8fc2a0",
    ];
    const materials: Material[] = [];
    for (let i = 0; i < MATERIALS; i++) {
      materials.push(new Material(Color.hex(palette[i % palette.length]!), Color.black, 0.3));
    }
    // Blocks on a grid: a square city whose side fits the count.
    const side = Math.ceil(Math.sqrt(BLOCKS));
    const spacing = 2.2;
    for (let i = 0; i < BLOCKS; i++) {
      const x = (i % side) - side / 2;
      const z = Math.floor(i / side) - side / 2;
      const h = 1 + ((i * 7919) % 13) * 0.5;
      const block = GameObject.createPrimitive("cube", {
        position: new Vector3(x * spacing, h / 2, z * spacing),
        scale: new Vector3(1.6, h, 1.6),
      });
      block.getComponent(MeshRenderer)!.material = materials[i % MATERIALS]!;
      // Only for show: no collider (a primitive gets one, as in Unity), or physics would weigh
      // in on what this measures.
      block.getComponent(BoxCollider)?.destroy();
    }
    for (let i = 0; i < MOVERS; i++) {
      const a = (i / MOVERS) * Math.PI * 2;
      const r = 10 + (i % 50) * 1.7;
      const home = new Vector3(Math.cos(a) * r, 8 + (i % 7), Math.sin(a) * r);
      const m = GameObject.createPrimitive(i % 2 === 0 ? "sphere" : "cube", { position: home, scale: Vector3.one.scale(0.8) });
      m.getComponent(MeshRenderer)!.material = materials[(i * 3) % MATERIALS]!;
      m.getComponent(BoxCollider)?.destroy();
      m.getComponent(SphereCollider)?.destroy();
      this.movers.push(m);
      this.homes.push(home);
    }
    this.placeCamera();
  }

  private placeCamera() {
    const cam = Camera.main;
    if (!cam) return;
    const a = (this.yaw * Math.PI) / 180;
    cam.transform.position = new Vector3(Math.sin(a) * this.distance, this.distance * 0.45, Math.cos(a) * this.distance);
    cam.transform.lookAt(Vector3.zero);
  }

  override onUpdate(dt: number) {
    if (input.getKey("KeyA")) this.yaw -= 30 * dt;
    if (input.getKey("KeyD")) this.yaw += 30 * dt;
    if (input.getKey("KeyW")) this.distance = Math.max(20, this.distance - 60 * dt);
    if (input.getKey("KeyS")) this.distance = Math.min(400, this.distance + 60 * dt);
    if (input.getKeyDown("Space")) hud.paused = !hud.paused;
    if (input.getKeyDown("KeyO") && this.camera) {
      hud.occlusion = !hud.occlusion;
      this.camera.useOcclusionCulling = hud.occlusion;
    }
    // A slow orbit by itself, so a bench run sees the whole city turn.
    this.yaw += 4 * dt;
    this.placeCamera();
    if (!hud.paused) {
      this.time += dt;
      for (let i = 0; i < this.movers.length; i++) {
        const h = this.homes[i]!;
        this.movers[i]!.transform.position = new Vector3(h.x, h.y + Math.sin(this.time * 2 + i) * 2, h.z);
      }
    }
    this.frames++;
    this.frameTime += Time.unscaledDeltaTime;
    if (this.frameTime >= 0.5) {
      hud.frameMs = (this.frameTime / this.frames) * 1000;
      hud.fps = Application.fps;
      this.frames = 0;
      this.frameTime = 0;
      refresh();
    }
  }
}

register({ City });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((t) => t + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Draw calls</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${hud.frameMs.toFixed(2)} ms a frame  ·  ${hud.fps.toFixed(0)} fps`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${BLOCKS} static blocks  ·  ${MOVERS} movers${hud.paused ? " (paused)" : ""}  ·  ${MATERIALS} materials`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>{`A / D orbit · W / S zoom · Space pause movers · O occlusion culling ${hud.occlusion ? "on" : "off"}`}</text>
    </box>
  );
}

createRoot().render(<Hud />);
