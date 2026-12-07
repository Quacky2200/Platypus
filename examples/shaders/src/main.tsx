// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Custom surface shaders (TODO.md M11.g): materials whose `shader` names a WGSL file of the game.
// Each file gives a `surface` (the material's own surface in, the one to light out), a `vertex`
// (where each vertex goes) and its `Properties`, any of them left out; the engine lights the
// result, with shadows, fog and reflections. Here: a dissolving statue whose shadow dissolves
// too, grass in the wind, a hologram, waves on a grid made by the script, and stripes in world
// space (a `.mat` material asset), and a toon sphere lit by its own `lighting` through a ramp
// texture (`setTexture`). Keys: Up / Down change the wind, Space pauses the camera.

const hud = { wind: 0.12, paused: false };
let refresh = () => {};

function material(color: string, shader: string): Material {
  const m = new Material(Color.hex(color), Color.black, 0.5);
  m.shader = shader;
  return m;
}

// A flat grid of `n` x `n` quads, `size` metres across, for the waves to lift.
function grid(n: number, size: number): Mesh {
  const positions: number[] = [];
  const uv: number[] = [];
  const triangles: number[] = [];
  for (let z = 0; z <= n; z++) {
    for (let x = 0; x <= n; x++) {
      positions.push((x / n - 0.5) * size, 0, (z / n - 0.5) * size);
      uv.push(x / n, z / n);
    }
  }
  for (let z = 0; z < n; z++) {
    for (let x = 0; x < n; x++) {
      const a = z * (n + 1) + x;
      triangles.push(a, a + n + 1, a + 1, a + 1, a + n + 1, a + n + 2);
    }
  }
  const normals: number[] = [];
  for (let i = 0; i < positions.length / 3; i++) normals.push(0, 1, 0);
  return Mesh.createFlat({ positions, normals, uv, triangles });
}

let windMaterial: Material | null = null;

class Showcase extends Component {
  private yaw = 0;

  override onStart() {
    const cam = new GameObject("Main Camera");
    cam.addComponent(Camera, { fieldOfView: 50, farClipPlane: 200, backgroundColor: Color.hex("#a9bccf") });
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-45, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.2, shadows: "soft" });
    const ground = new GameObject("Ground", { scale: Vector3.one.scale(3) });
    ground.addComponent(MeshRenderer, { mesh: "plane", material: new Material(Color.hex("#6d7360"), Color.black, 0.1) });

    // A statue dissolving in and out, a glowing rim along the cut; a cut-out, so its shadow has
    // the same holes.
    const dissolve = material("#c9b48a", "assets/shaders/dissolve.wgsl");
    dissolve.renderingMode = "cutout";
    dissolve.setColorProperty("edge", Color.hex("#ff8a2a"));
    dissolve.setFloat("speed", 0.6);
    dissolve.setFloat("scale", 3);
    const statue = new GameObject("Statue", { position: new Vector3(-4, 1.2, 0), scale: new Vector3(1.4, 2.4, 1.4) });
    statue.addComponent(MeshRenderer, { mesh: "capsule", material: dissolve });

    // A patch of grass blades bending in the wind (only a `vertex`: the colour is the material's).
    const wind = material("#5f9e3a", "assets/shaders/wind.wgsl");
    wind.setFloat("strength", hud.wind);
    wind.setFloat("speed", 2.2);
    windMaterial = wind;
    for (let i = 0; i < 400; i++) {
      const h = (i * 2654435761) % 4294967296;
      const x = -1.6 + (h % 1000) / 1000 * 3.2;
      const z = -1.6 + (Math.floor(h / 1000) % 1000) / 1000 * 3.2;
      const tall = 0.5 + (Math.floor(h / 1000000) % 100) / 200;
      const blade = new GameObject("Blade", {
        position: new Vector3(x, tall / 2, z + 4),
        rotation: Quaternion.euler(0, h % 180, 0),
        scale: new Vector3(0.04, tall, 0.04),
      });
      blade.addComponent(MeshRenderer, { mesh: "cube", material: wind });
    }

    // A hologram: a glowing silhouette and scan lines.
    const holo = material("#3fa9ff", "assets/shaders/hologram.wgsl");
    holo.setColorProperty("rim", Color.hex("#4fd7ff"));
    holo.setFloat("power", 2.5);
    const figure = new GameObject("Hologram", { position: new Vector3(0, 1, 0), scale: Vector3.one.scale(1.6) });
    figure.addComponent(MeshRenderer, { mesh: "sphere", material: holo });

    // Water: a grid lifted by waves, its normals following them.
    const waves = material("#1f5f7a", "assets/shaders/waves.wgsl");
    waves.setColorProperty("deep", Color.hex("#1d5a78"));
    waves.setFloat("height", 0.25);
    waves.setFloat("length", 3);
    waves.setFloat("speed", 1.5);
    const water = new GameObject("Water", { position: new Vector3(4.5, 0.3, 0) });
    water.addComponent(MeshRenderer, { mesh: grid(96, 5), material: waves });

    // Stripes in world space across a few boxes, from a material asset file (its shader and
    // values in `assets/materials/stripes.mat`; edit the file and the boxes change).
    const stripes = Material.load("assets/materials/stripes.mat");
    for (let i = 0; i < 3; i++) {
      const box = new GameObject("Striped box", {
        position: new Vector3(-1.5 + i * 1.5, 0.5, -4),
        rotation: Quaternion.euler(0, i * 25, 0),
      });
      box.addComponent(MeshRenderer, { mesh: "cube", material: stripes });
    }

    // Toon: its own `lighting` looks each light up in a ramp texture the material gives it.
    const ramp = Texture.create(4, 1, [Color.hex("#2a2f4a"), Color.hex("#5a6488"), Color.hex("#c2c8e0"), Color.white], { filterMode: "point", wrapMode: "clamp" });
    const toon = material("#ff9a5a", "assets/shaders/toon.wgsl");
    toon.setTexture("ramp", ramp);
    toon.setFloat("rim", 0.25);
    const fox = new GameObject("Toon", { position: new Vector3(0, 0.8, 4.5), scale: Vector3.one.scale(1.4) });
    fox.addComponent(MeshRenderer, { mesh: "sphere", material: toon });

    // A flag from a shader graph (`flag.shadergraph`, made of nodes: the editor's File > New
    // Shader Graph edits these): it waves along its length, shaded by drifting noise.
    const flag = material("#c8302a", "assets/shaders/flag.shadergraph");
    flag.setColorProperty("tint", Color.hex("#c8302a"));
    flag.setFloat("speed", 0.8);
    flag.doubleSided = true;
    const pole = new GameObject("Pole", { position: new Vector3(-4.5, 1.5, 4), scale: new Vector3(0.08, 1.5, 0.08) });
    pole.addComponent(MeshRenderer, { mesh: "cylinder", material: new Material(Color.hex("#8a8a8a"), Color.black, 0.5) });
    const cloth = new GameObject("Flag", { position: new Vector3(-3.5, 2.4, 4), rotation: Quaternion.euler(90, 0, 0), scale: new Vector3(0.2, 1, 0.12) });
    cloth.addComponent(MeshRenderer, { mesh: grid(24, 10), material: flag });
    this.placeCamera();
  }

  private placeCamera() {
    const cam = Camera.main;
    if (!cam) return;
    const a = (this.yaw * Math.PI) / 180;
    cam.transform.position = new Vector3(Math.sin(a) * 11, 5, Math.cos(a) * 11);
    cam.transform.lookAt(new Vector3(0, 0.8, 0));
  }

  override onUpdate(dt: number) {
    if (input.getKeyDown("Space")) hud.paused = !hud.paused;
    if (input.getKeyDown("ArrowUp")) this.setWind(hud.wind + 0.04);
    if (input.getKeyDown("ArrowDown")) this.setWind(Math.max(0, hud.wind - 0.04));
    if (!hud.paused) this.yaw += 8 * dt;
    this.placeCamera();
  }

  private setWind(w: number) {
    hud.wind = w;
    windMaterial?.setFloat("strength", w);
    refresh();
  }
}

register({ Showcase });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((t) => t + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Custom shaders</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>dissolve · wind · hologram · waves · stripes</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`wind ${hud.wind.toFixed(2)} m`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>Up / Down wind · Space pause</text>
    </box>
  );
}

createRoot().render(<Hud />);
