// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// World streaming: a 640 m square of country, 16 x 16 tiles of 40 m, streamed around the camera
// as it flies (`SceneStreaming`). Only the tiles near the camera are loaded; their scene files are
// read in the background and built when read, nearest first, a few at a time; the ones left
// behind are unloaded. Fog hides the edge of what is loaded.
//
// Two tile files fill the whole world (`addTile`: a tile is placed at its cell's corner), and each
// tile's `TileContent` builds its trees and rocks in `onStart` from where it finds itself, so no
// two tiles look the same. The ground and trunks are textured and some meadows have a cottage
// (a glTF model), so tiles load textures and models as they stream in.
//
// The camera passes its height and its forward to `updateView`, so the tiles ahead load first,
// and a memory budget (each tile costs 1) caps how many are loaded: B halves it, and the
// farthest tiles go at once. Keys: Space flies four times as fast (more loading), F toggles the
// fog, B the budget.

const TILE = 40;
const GRID = 16;

/** A small seeded random: the same tile always grows the same trees. */
function seeded(seed: number): () => number {
  let s = seed >>> 0 || 1;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

interface Palette {
  grass: Material;
  dry: Material;
  trunk: Material;
  leaves: Material;
  pine: Material;
  rock: Material;
}

let palette: Palette | null = null;

/** The materials every tile shares (made once). */
function materials(): Palette {
  if (!palette) {
    const ground = Texture.load("assets/textures/ground_128.png", { filterMode: "trilinear", anisoLevel: 8 });
    const grass = Material.create({ color: Color.hex("#9fc48a"), mainTexture: ground, smoothness: 0.1 });
    grass.mainTextureScale = new Vector2(8, 8);
    const dry = Material.create({ color: Color.hex("#d8d89a"), mainTexture: ground, smoothness: 0.1 });
    dry.mainTextureScale = new Vector2(8, 8);
    const bark = Texture.load("assets/textures/bark_128.png", { filterMode: "trilinear" });
    palette = {
      grass,
      dry,
      trunk: Material.create({ mainTexture: bark, smoothness: 0.2 }),
      leaves: new Material(Color.hex("#3f7a3a"), Color.black, 0.2),
      pine: new Material(Color.hex("#2f5e3c"), Color.black, 0.2),
      rock: new Material(Color.hex("#8a8a86"), Color.black, 0.3),
    };
  }
  return palette;
}

/** Fills a tile: ground, then trees (woods) or grass tufts and rocks (meadow). */
class TileContent extends Component {
  @property kind = "meadow";
  @property size = 40;

  override onStart() {
    const m = materials();
    const at = this.transform.position;
    const rand = seeded(Math.floor(at.x) * 73856093 + Math.floor(at.z) * 19349663);
    const half = this.size / 2;
    const ground = GameObject.createPrimitive("plane", { position: new Vector3(at.x + half, 0, at.z + half), scale: new Vector3(this.size / 10, 1, this.size / 10) });
    ground.getComponent(MeshRenderer)!.material = this.kind === "woods" ? m.grass : m.dry;
    ground.transform.setParent(this.transform, true);
    // A cottage on some meadows: a model each tile loads (the file is read once and shared).
    if (this.kind === "meadow" && rand() < 0.35) {
      const house = Model.load("assets/models/house.glb").instantiate({
        position: new Vector3(at.x + half, 1.5, at.z + half),
        rotation: Quaternion.euler(0, rand() * 360, 0),
        scale: Vector3.one.scale(3),
      });
      house.transform.setParent(this.transform, true);
    }
    const count = this.kind === "woods" ? 26 : 8;
    for (let i = 0; i < count; i++) {
      const x = at.x + 2 + rand() * (this.size - 4);
      const z = at.z + 2 + rand() * (this.size - 4);
      if (this.kind === "woods" || rand() < 0.5) this.tree(x, z, rand(), m);
      else this.rock(x, z, rand(), m);
    }
  }

  private tree(x: number, z: number, r: number, m: Palette) {
    const height = 3 + r * 4;
    const trunk = GameObject.createPrimitive("cylinder", { position: new Vector3(x, height / 4, z), scale: new Vector3(0.35, height / 4, 0.35) });
    trunk.getComponent(MeshRenderer)!.material = m.trunk;
    trunk.transform.setParent(this.transform, true);
    const pine = r > 0.5;
    const crown = GameObject.createPrimitive("sphere", {
      position: new Vector3(x, height * (pine ? 0.7 : 0.75), z),
      scale: pine ? new Vector3(1.8, height * 0.75, 1.8) : Vector3.one.scale(1.6 + r * 1.6),
    });
    crown.getComponent(MeshRenderer)!.material = pine ? m.pine : m.leaves;
    crown.transform.setParent(this.transform, true);
  }

  private rock(x: number, z: number, r: number, m: Palette) {
    const rock = GameObject.createPrimitive("sphere", {
      position: new Vector3(x, 0.2, z),
      rotation: Quaternion.euler(r * 40, r * 360, 0),
      scale: new Vector3(1 + r * 1.5, 0.6 + r * 0.6, 0.9 + r),
    });
    rock.getComponent(MeshRenderer)!.material = m.rock;
    rock.transform.setParent(this.transform, true);
  }
}

register({ TileContent }, { spawn: false });

const SKY = Color.hex("#a9c6dc");
const BUDGET = 40;
const hud = { fog: true };
let refresh = () => {};

class Flight extends Component {
  private camera: GameObject | null = null;
  private angle = 0;

  override onStart() {
    const cam = new GameObject("Main Camera");
    cam.addComponent(Camera, { fieldOfView: 60, backgroundColor: SKY, farClipPlane: 400 });
    this.camera = cam;
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-50, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.2, shadows: "soft" });
    QualitySettings.shadowDistance = 80;
    this.setFog(true);

    // Every cell of the grid gets a tile: woods in bands, meadow between.
    for (let col = 0; col < GRID; col++) {
      for (let row = 0; row < GRID; row++) {
        const woods = Math.sin(col * 0.9) + Math.cos(row * 0.7) > 0.3;
        SceneStreaming.addTile(woods ? "assets/tiles/woods.scene.json" : "assets/tiles/meadow.scene.json", col * TILE, row * TILE, TILE, TILE);
      }
    }
    SceneStreaming.loadDistance = 100;
    SceneStreaming.unloadDistance = 140;
    SceneStreaming.maxLoading = 3;
    SceneStreaming.memoryBudget = BUDGET;
  }

  private setFog(on: boolean) {
    hud.fog = on;
    RenderSettings.fog = on;
    RenderSettings.fogMode = "linear";
    RenderSettings.fogColor = SKY;
    RenderSettings.fogStartDistance = 50;
    RenderSettings.fogEndDistance = 110;
  }

  override onUpdate(dt: number) {
    const cam = this.camera;
    if (!cam) return;
    if (input.getKeyDown("KeyF")) this.setFog(!hud.fog);
    if (input.getKeyDown("KeyB")) SceneStreaming.memoryBudget = SceneStreaming.memoryBudget === BUDGET ? BUDGET / 2 : BUDGET;
    // A wide circle around the middle of the world, faster with Space.
    const speed = input.getKey("Space") ? 100 : 25;
    const radius = 220;
    this.angle += (speed * dt) / radius;
    const middle = (GRID * TILE) / 2;
    const p = new Vector3(middle + Math.cos(this.angle) * radius, 22, middle + Math.sin(this.angle) * radius);
    const ahead = new Vector3(middle + Math.cos(this.angle + 0.25) * radius, 4, middle + Math.sin(this.angle + 0.25) * radius);
    cam.transform.position = p;
    cam.transform.lookAt(ahead);
    const forward = cam.transform.forward;
    SceneStreaming.updateView(p.x, p.y, p.z, forward.x, forward.z);
    refresh();
  }
}

register({ Flight });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((t) => t + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(12,18,24,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>World streaming</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${SceneStreaming.loadedCount} of ${SceneStreaming.cellCount} tiles loaded  ·  ${SceneStreaming.loadingCount} loading`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${SceneManager.sceneCount} scenes  ·  load ${SceneStreaming.loadDistance} m, unload ${SceneStreaming.unloadDistance} m`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`budget ${SceneStreaming.memoryUsed} of ${SceneStreaming.memoryBudget} tiles`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>{`Space faster · F fog ${hud.fog ? "on" : "off"} · B budget`}</text>
    </box>
  );
}

createRoot().render(<Hud />);
