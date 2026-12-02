// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Terrain (`Terrain.create`): hills made of fractal noise, a valley flooded by the sea (`Water`),
// coloured by the engine's terrain shader with no splat map: sand by the water, grass, rock on the
// steep slopes, snow on the peaks. Rocks sit on the ground (`heightAt`); balls dropped on the hills
// roll down them (the terrain's `MeshCollider`). The camera circles; Space drops more balls.

const SEA_LEVEL = 2;
const hud = { balls: 0 };
let refresh = () => {};

class Island extends Component {
  private land: Terrain | null = null;
  private camAngle = 0;
  private balls: GameObject[] = [];

  override onStart() {
    const cam = new GameObject("Main Camera");
    cam.addComponent(Camera, { fieldOfView: 55, clearFlags: "skybox", farClipPlane: 600 });
    const toSun = new Vector3(0.5, 0.45, -0.6);
    RenderSettings.skybox = { sunDirection: toSun };
    const sun = new GameObject("Sun", { rotation: Quaternion.lookRotation(toSun.scale(-1), Vector3.up) });
    sun.addComponent(Light, { type: "directional", intensity: 1.2, shadows: "soft" });

    const land = Terrain.create(220, 220, 128);
    this.land = land;
    land.setHeights((x, z) => {
      // Hills that fall away towards the edges, so the land is an island.
      // The sea bed sinks away beyond the shore, so the land's edge is lost in deep water.
      const edge = Math.max(0, 1 - Math.sqrt(x * x + z * z) / 105);
      return (Terrain.fractal(x / 50 + 3, z / 50 - 1, 5) * 70 + 6) * Math.pow(edge, 1.3) - 16;
    });
    land.setLevels(SEA_LEVEL + 1, 20, 32, 2);

    const sea = Water.create(500, 160);
    sea.gameObject.transform.position = new Vector3(0, SEA_LEVEL, 0);
    sea.setWaves(0.25, 14, 0.8, 30);
    // Nearly opaque: deep water hides the sea bed's far edge.
    sea.setLook(0.95, 0.96, 0.4);
    sea.setFoam(new Color(0.9, 0.95, 0.95, 1), 0.15);

    // Rocks set on the ground where it is dry.
    for (let i = 0; i < 40; i++) {
      const x = Random.range(-80, 80);
      const z = Random.range(-80, 80);
      const y = land.heightAt(x, z);
      if (y < SEA_LEVEL + 0.5) continue;
      const s = Random.range(0.6, 2.2);
      const rock = GameObject.createPrimitive("sphere", {
        position: new Vector3(x, y + s * 0.2, z),
        scale: new Vector3(s, s * 0.7, s * 1.2),
        rotation: Quaternion.euler(Random.range(-20, 20), Random.range(0, 360), Random.range(-20, 20)),
      });
      rock.getComponent(MeshRenderer)!.material = new Material(Color.hex("#7a746c"), Color.black, 0.2);
    }
    this.dropBalls(8);
  }

  private dropBalls(count: number) {
    const land = this.land;
    if (!land) return;
    for (let i = 0; i < count; i++) {
      const x = Random.range(-40, 40);
      const z = Random.range(-40, 40);
      const ball = GameObject.createPrimitive("sphere", { position: new Vector3(x, land.heightAt(x, z) + 6, z), scale: Vector3.one.scale(1.2) });
      ball.getComponent(MeshRenderer)!.material = new Material(Color.hex("#e63946"), Color.black, 0.6);
      ball.addComponent(SphereCollider);
      ball.addComponent(Rigidbody, { mass: 2 });
      this.balls.push(ball);
    }
    hud.balls = this.balls.length;
    refresh();
  }

  override onUpdate(dt: number) {
    if (input.getKeyDown("Space")) this.dropBalls(6);
    this.camAngle += dt * 6;
    const a = (this.camAngle * Math.PI) / 180;
    const cam = Camera.main!.transform;
    cam.position = new Vector3(Math.sin(a) * 150, 70, Math.cos(a) * 150);
    cam.lookAt(new Vector3(0, 8, 0));
  }
}

register({ Island });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.7)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Terrain</text>
      <text style={{ color: "#f0c674", fontSize: 15 }}>{`${hud.balls} balls rolling`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>Space drop more</text>
    </box>
  );
}

createRoot().render(<Hud />);
