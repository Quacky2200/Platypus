// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// A performance test for baked lighting and levels of detail: a long gallery lit by 248 lamps, with
// 549 statues in nine rows, flown through by a camera on a fixed path so frame times compare.
//
//   B  bake the lamps into light probes (every lamp then leaves the live light list), press again
//      to throw the bake away and light the hall live
//   L  statues' levels of detail on or off (off: every statue always at full detail)
//   C  pause or resume the camera's flight
//   R  restart the flight from its start
//
// `tools/bench/inputs/baked-hall.json` drives these keys for `platypus-app --bench`: the same 600
// frames of the flight with live or baked lights and statue LOD on or off.
//
// The first run is the "live" version: 248 point lights evaluated for every pixel. After B it is the
// "baked" version: the same light from one 3D texture read, plus bounced light the live lamps don't
// have. The HUD shows the smoothed frame rate, the live light count and what the camera drew.

/** Start with the bake already running (for screenshot runs and benchmarks; `B` still toggles it). */
const START_BAKED = false;
const LAMPS_X = 31; // along the hall
const LAMPS_Z = 8; // across it
/** Statues every this many metres along the hall, in this many rows (the LOD stress). */
const STATUE_STEP = 1;
const STATUE_ROWS = [-8, -6, -4, -2, 0, 2, 4, 6, 8];
const HALL = { x: 32, z: 13, height: 7 };

type Stats = {
  fps: number;
  ms: number;
  lights: number;
  baking: boolean;
  baked: boolean;
  progress: number;
  error: string;
  drawn: number;
  culled: number;
  lod: boolean;
  flying: boolean;
};

let pushStats: ((s: Stats) => void) | undefined;

function box(name: string, at: Vector3, size: Vector3, material: Material) {
  const go = new GameObject(name, { position: at, scale: size });
  go.addComponent(MeshRenderer, { mesh: "cube", material, contributeGi: true });
  return go;
}

class Hall extends Component {
  private groups: LODGroup[] = [];
  private lod = true;
  private flying = true;
  private clock = 0;
  private fpsSmooth = 60;
  private hudTimer = 0;
  private eye?: GameObject;

  override onStart() {
    RenderSettings.ambientLight = new Color(0.02, 0.022, 0.03, 1);
    RenderSettings.ambientMode = "color";

    const stone = Material.create({ color: new Color(0.32, 0.3, 0.28, 1), smoothness: 0.35 });
    const plaster = Material.create({ color: new Color(0.85, 0.8, 0.7, 1), smoothness: 0.1 });
    const marble = Material.create({ color: new Color(0.88, 0.88, 0.9, 1), smoothness: 0.45 });
    const brass = Material.create({ color: new Color(0.9, 0.7, 0.3, 1), emission: new Color(1, 0.8, 0.45, 1), unlit: true });
    const h = HALL.height;

    // The shell: floor, ceiling, long walls and end walls. They block and bounce light in the bake.
    box("Floor", new Vector3(0, -0.1, 0), new Vector3(HALL.x * 2, 0.2, HALL.z * 2), stone);
    box("Ceiling", new Vector3(0, h + 0.1, 0), new Vector3(HALL.x * 2, 0.2, HALL.z * 2), plaster);
    for (const side of [-1, 1]) {
      box("Wall", new Vector3(0, h / 2, side * (HALL.z + 0.1)), new Vector3(HALL.x * 2, h, 0.2), plaster);
      box("End wall", new Vector3(side * (HALL.x + 0.1), h / 2, 0), new Vector3(0.2, h, HALL.z * 2), plaster);
    }
    // A colonnade down both sides.
    for (let x = -28; x <= 28; x += 8) {
      for (const side of [-1, 1]) {
        const column = new GameObject("Column", { position: new Vector3(x, h / 2, side * 9.5), scale: new Vector3(0.9, h / 2, 0.9) });
        column.addComponent(MeshRenderer, { mesh: "cylinder", material: marble, contributeGi: true });
      }
    }

    // Lamps: a point light and a glowing bead each. Every light is marked as baked: until
    // `Lightmapping.bake()` finishes they are live like any other, then they leave the live list.
    for (let i = 0; i < LAMPS_X; i++) {
      for (let j = 0; j < LAMPS_Z; j++) {
        const x = -29 + (i * 58) / (LAMPS_X - 1);
        const z = -10 + (j * 20) / (LAMPS_Z - 1);
        const lamp = new GameObject("Lamp", { position: new Vector3(x, h - 0.7, z) });
        // Warm and cool lamps alternate so the baked colour bleed has something to show.
        const warm = (i + j) % 2 === 0;
        lamp.addComponent(Light, {
          type: "point",
          color: warm ? new Color(1, 0.78, 0.5, 1) : new Color(0.6, 0.78, 1, 1),
          intensity: 2.5,
          range: 5,
          bakeMode: "baked",
        });
        new GameObject("Bead", { position: new Vector3(x, h - 0.9, z), scale: Vector3.one.scale(0.25) }).addComponent(MeshRenderer, {
          mesh: "sphere",
          material: brass,
        });
      }
    }

    // Statues: a plinth, a body, a head and two arms up close; a plinth and a body further out;
    // nothing when tiny. The group measures itself (`autoSize`) and dithers between levels.
    for (let x = -30; x <= 30; x += STATUE_STEP) {
      for (const z of STATUE_ROWS) {
        const statue = new GameObject("Statue", { position: new Vector3(x, 0, z) });
        const part = (mesh: "cube" | "sphere" | "capsule" | "cylinder", at: Vector3, scale: Vector3) => {
          const go = new GameObject("Part", { position: at, scale, parent: statue });
          return go.addComponent(MeshRenderer, { mesh, material: marble });
        };
        const plinth = part("cube", new Vector3(0, 0.3, 0), new Vector3(0.9, 0.6, 0.9));
        const body = part("capsule", new Vector3(0, 1.4, 0), new Vector3(0.6, 0.8, 0.6));
        const head = part("sphere", new Vector3(0, 2.4, 0), Vector3.one.scale(0.5));
        const armL = part("capsule", new Vector3(-0.5, 1.5, 0), new Vector3(0.18, 0.5, 0.18));
        const armR = part("capsule", new Vector3(0.5, 1.5, 0), new Vector3(0.18, 0.5, 0.18));
        const far = part("capsule", new Vector3(0, 1.6, 0), new Vector3(0.6, 1.1, 0.6));
        // The far level's renderers start off the near ones: only one level draws at a time.
        const group = statue.addComponent(LODGroup, { autoSize: true, fadeTransitionWidth: 0.4 });
        group.setLODs([
          { screenRelativeTransitionHeight: 0.18, renderers: [plinth, body, head, armL, armR] },
          { screenRelativeTransitionHeight: 0.04, renderers: [plinth, far] },
        ]);
        this.groups.push(group);
      }
    }

    // The camera, flown by `onUpdate`.
    this.eye = new GameObject("Camera", { position: new Vector3(-26, 1.7, 0) });
    this.eye.addComponent(Camera, { fieldOfView: 70, clearFlags: "color", backgroundColor: new Color(0.01, 0.01, 0.015, 1) });

    // The bake covers the whole hall; `B` starts it.
    Lightmapping.setBounds(new Vector3(-31, 0.5, -12), new Vector3(31, 6.5, 12));
    Lightmapping.spacing = 1.5;
    Lightmapping.samples = 48;
    Lightmapping.bounces = 2;
    if (START_BAKED) Lightmapping.bake();
  }

  override onUpdate(dt: number) {
    if (input.getKeyDown("KeyB")) {
      if (Lightmapping.isBaked || Lightmapping.isBaking) Lightmapping.clear();
      else Lightmapping.bake();
    }
    // 1 / 2 set LOD on / off, 3 / 4 clear / start the bake: the benchmark sets each state outright.
    const lodKey = input.getKeyDown("KeyL") ? !this.lod : input.getKeyDown("Digit1") ? true : input.getKeyDown("Digit2") ? false : this.lod;
    if (lodKey !== this.lod) {
      this.lod = lodKey;
      for (const g of this.groups) g.forceLod(this.lod ? -1 : 0);
    }
    if (input.getKeyDown("Digit3")) Lightmapping.clear();
    if (input.getKeyDown("Digit4") && !Lightmapping.isBaked && !Lightmapping.isBaking) Lightmapping.bake();
    if (input.getKeyDown("KeyC")) this.flying = !this.flying;
    // Back to the start of the flight, so a benchmark's segments see the same frames.
    if (input.getKeyDown("KeyR")) this.clock = 0;

    if (this.flying) this.clock += dt;
    const eye = this.eye;
    if (eye) {
      // Up and down the hall, weaving between the rows, glancing from side to side.
      const t = this.clock * 0.13;
      const at = new Vector3(Math.sin(t) * 27, 1.7 + Math.sin(t * 3) * 0.15, Math.sin(t * 2.1) * 3);
      const heading = Math.cos(t) >= 0 ? 1 : -1;
      eye.transform.position = at;
      eye.transform.rotation = Quaternion.lookRotation(new Vector3(heading * 10, -0.15, Math.sin(t * 1.7) * 6));
    }

    this.fpsSmooth += (Application.fps - this.fpsSmooth) * Math.min(1, dt * 2);
    this.hudTimer += dt;
    if (this.hudTimer > 0.25 && pushStats) {
      this.hudTimer = 0;
      pushStats({
        fps: this.fpsSmooth,
        ms: 1000 / Math.max(this.fpsSmooth, 1),
        lights: Lightmapping.isBaked ? 0 : LAMPS_X * LAMPS_Z,
        baking: Lightmapping.isBaking,
        baked: Lightmapping.isBaked,
        progress: Lightmapping.progress,
        error: Lightmapping.error,
        drawn: RenderStats.meshes,
        culled: RenderStats.culledMeshes,
        lod: this.lod,
        flying: this.flying,
      });
    }
  }
}

register({ Hall });

function Line(props: { label: string; value: string; hot?: boolean }) {
  return (
    <box style={{ flexDirection: "row", justifyContent: "space-between", gap: 24 }}>
      <text style={{ color: "#a9b3c3", fontSize: 13 }}>{props.label}</text>
      <text style={{ color: props.hot ? "#ffd479" : "#f0f3f8", fontSize: 13 }}>{props.value}</text>
    </box>
  );
}

function Hud() {
  const [s, setS] = useState<Stats>({ fps: 0, ms: 0, lights: LAMPS_X * LAMPS_Z, baking: false, baked: false, progress: 0, error: "", drawn: 0, culled: 0, lod: true, flying: true });
  pushStats = setS;
  const mode = s.baking ? `baking ${(s.progress * 100).toFixed(0)}%` : s.baked ? "baked" : "live";
  return (
    <box style={{ width: "100%", height: "100%", padding: 18, pointerEvents: "none" }}>
      <box style={{ alignSelf: "flex-start", padding: 14, gap: 6, borderRadius: 10, backgroundColor: "rgba(12, 14, 20, 0.78)", flexDirection: "column", width: 300 }}>
        <text style={{ color: "#ffffff", fontSize: 16, fontWeight: 600 }}>Baked lighting hall</text>
        <Line label="Frame rate" value={`${s.fps.toFixed(0)} fps, ${s.ms.toFixed(2)} ms`} hot />
        <Line label="Lighting" value={mode} hot={s.baked} />
        <Line label="Live lights" value={`${s.lights}`} />
        <Line label="Statue LOD" value={s.lod ? "on" : "off (full detail)"} />
        <Line label="Meshes" value={`${s.drawn} drawn, ${s.culled} culled`} />
        {s.error !== "" && <text style={{ color: "#ff8a8a", fontSize: 12 }}>{s.error}</text>}
        <text style={{ color: "#6f7a8c", fontSize: 12, marginTop: 4 }}>
          B bake or clear · L LOD · C {s.flying ? "pause" : "resume"} flight
        </text>
      </box>
    </box>
  );
}

createRoot().render(<Hud />);
