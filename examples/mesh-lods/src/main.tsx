// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Mesh LODs: a field of dense, lumpy rocks reaching far into the distance, each rock mesh with
// generated levels of detail (`Mesh.generateLods`, TODO.md M11.f). Far rocks draw a coarser level
// by themselves, with no LODGroup or hand-made meshes. `-- --rocks N` sets how many (default
// 3000), `-- --lods N` the levels per mesh (default 4; 0 for none, to compare), `-- --detail N`
// the rings round each rock (default 80: about 25,000 triangles). `PLATYPUS_MESH_LODS=0` draws
// every mesh in full too. Keys: A / D turn, W / S fly forward and back.

function arg(name: string, fallback: number): number {
  const i = Application.args.indexOf(name);
  if (i < 0 || i + 1 >= Application.args.length) return fallback;
  const v = Number(Application.args[i + 1]);
  return Number.isFinite(v) && v >= 0 ? v : fallback;
}

const ROCKS = arg("--rocks", 3000);
const LODS = arg("--lods", 4);
const DETAIL = Math.max(8, Math.floor(arg("--detail", 80)));
const VARIANTS = 3;

const hud = { frameMs: 0, fps: 0, triangles: 0 };
let refresh = () => {};

// A unit sphere pushed in and out by a few waves: a rock of `rings` x 2 `rings` quads.
function rock(rings: number, seed: number): Mesh {
  const segments = rings * 2;
  const positions: number[] = [];
  const uv: number[] = [];
  const triangles: number[] = [];
  for (let r = 0; r <= rings; r++) {
    const v = r / rings;
    const phi = v * Math.PI;
    for (let s = 0; s <= segments; s++) {
      const u = s / segments;
      const theta = u * Math.PI * 2;
      const x = Math.sin(phi) * Math.cos(theta);
      const y = Math.cos(phi);
      const z = Math.sin(phi) * Math.sin(theta);
      const bump =
        1 +
        0.18 * Math.sin(3 * x + seed) * Math.cos(2 * z + seed * 0.7) +
        0.08 * Math.sin(7 * y + 9 * x + seed * 1.3) +
        0.03 * Math.sin(19 * z + 17 * y + seed * 2.1);
      positions.push(x * bump, y * bump * 0.7, z * bump);
      uv.push(u, v);
    }
  }
  const row = segments + 1;
  for (let r = 0; r < rings; r++) {
    for (let s = 0; s < segments; s++) {
      const a = r * row + s;
      triangles.push(a, a + row, a + 1, a + 1, a + row, a + row + 1);
    }
  }
  return Mesh.createFlat({ positions, uv, triangles });
}

class Field extends Component {
  private yaw = 0;
  private along = -12;
  private frames = 0;
  private frameTime = 0;

  override onStart() {
    const cam = new GameObject("Main Camera");
    cam.addComponent(Camera, { fieldOfView: 60, farClipPlane: 700, backgroundColor: Color.hex("#b9c8d6") });
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-40, 35, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.2, shadows: "hard" });
    const side = Math.ceil(Math.sqrt(ROCKS));
    const spacing = 7;
    const ground = new GameObject("Ground", { scale: Vector3.one.scale((side * spacing) / 8) });
    ground.addComponent(MeshRenderer, { mesh: "plane", material: new Material(Color.hex("#6f6a58"), Color.black, 0.05) });

    const meshes: Mesh[] = [];
    for (let i = 0; i < VARIANTS; i++) {
      const m = rock(DETAIL, i * 2.3 + 0.4);
      if (LODS > 0) m.generateLods(LODS);
      meshes.push(m);
    }
    hud.triangles = meshes[0]!.triangleCount;
    const tones = ["#8c857a", "#7d8088", "#9a8f7c", "#857868"];
    const materials = tones.map((t) => new Material(Color.hex(t), Color.black, 0.15));
    // Rocks on a jittered grid, each turned and sized its own way.
    for (let i = 0; i < ROCKS; i++) {
      const h = (i * 2654435761) % 4294967296;
      const jx = ((h % 1000) / 1000 - 0.5) * spacing * 0.6;
      const jz = ((Math.floor(h / 1000) % 1000) / 1000 - 0.5) * spacing * 0.6;
      const size = 0.8 + (Math.floor(h / 1000000) % 100) / 60;
      const x = ((i % side) - side / 2) * spacing + jx;
      const z = -Math.floor(i / side) * spacing + jz;
      const r = new GameObject("Rock", {
        position: new Vector3(x, size * 0.35, z),
        rotation: Quaternion.euler(0, (h % 360), 0),
        scale: Vector3.one.scale(size),
      });
      r.addComponent(MeshRenderer, { mesh: meshes[i % VARIANTS]!, material: materials[i % materials.length]! });
    }
    this.placeCamera();
  }

  private placeCamera() {
    const cam = Camera.main;
    if (!cam) return;
    const at = new Vector3(0, 6, -this.along);
    const a = (this.yaw * Math.PI) / 180;
    cam.transform.position = at;
    cam.transform.lookAt(new Vector3(at.x + Math.sin(a) * 60, 0, at.z - Math.cos(a) * 60));
  }

  override onUpdate(dt: number) {
    if (input.getKey("KeyA")) this.yaw -= 40 * dt;
    if (input.getKey("KeyD")) this.yaw += 40 * dt;
    if (input.getKey("KeyW")) this.along += 30 * dt;
    if (input.getKey("KeyS")) this.along -= 30 * dt;
    // A slow drift by itself, so a bench run sees rocks change level as they come closer.
    this.along += 3 * dt;
    this.placeCamera();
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

register({ Field });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((t) => t + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Mesh LODs</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${hud.frameMs.toFixed(2)} ms a frame  ·  ${hud.fps.toFixed(0)} fps`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${ROCKS} rocks  ·  ${hud.triangles} triangles each in full  ·  ${LODS > 0 ? `${LODS} generated levels` : "no levels"}`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>A / D turn · W / S fly</text>
    </box>
  );
}

createRoot().render(<Hud />);
