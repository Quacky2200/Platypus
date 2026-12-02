// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Grass and foliage (`Grass.create`, `Grass.scatter`): a meadow of rolling hills (`Terrain`) under
// grass that sways in gusts of wind, merged into a mesh per 16 m chunk and thinning out in the
// distance, with trees and bushes scattered where the ground isn't too steep. A ball rolls through
// it and the blades bend away (`setPusher`). 1 / 2 / 3: still, a breeze, a gale. The camera
// drifts across the field.

const WINDS = [
  { name: "Still", strength: 0.04, speed: 0.6, gusts: 0.1 },
  { name: "Breeze", strength: 0.18, speed: 1.2, gusts: 0.6 },
  { name: "Gale", strength: 0.45, speed: 2.2, gusts: 1 },
];
const hud = { wind: 1 };
let refresh = () => {};

class Meadow extends Component {
  private grass: Grass | null = null;
  private land: Terrain | null = null;
  private ball: GameObject | null = null;
  private time = 0;

  override onStart() {
    const cam = new GameObject("Main Camera");
    cam.addComponent(Camera, { fieldOfView: 60, clearFlags: "skybox", farClipPlane: 400 });
    const toSun = new Vector3(0.4, 0.5, -0.75);
    RenderSettings.skybox = { sunDirection: toSun };
    const sun = new GameObject("Sun", { rotation: Quaternion.lookRotation(toSun.scale(-1), Vector3.up) });
    sun.addComponent(Light, { type: "directional", intensity: 1.25, shadows: "soft" });

    const land = Terrain.create(160, 160, 96);
    land.setHeights((x, z) => Terrain.fractal(x / 70, z / 70, 4) * 14);
    // Grass all the way up: no snow, no sand, rock only where it is steep.
    land.setLevels(-10, 100, 38, 2);
    const height = (x: number, z: number) => land.heightAt(x, z);
    // Flat enough ground: the height a metre away barely changes.
    const gentle = (x: number, z: number, y: number) => Math.abs(height(x + 1, z) - y) + Math.abs(height(x, z + 1) - y) < 0.6;

    this.grass = Grass.create(120, 120, 5, height, gentle);
    this.land = land;
    this.setWind(1);
    // A ball rolling a circle through the grass, which bends away from it.
    this.ball = GameObject.createPrimitive("sphere", { scale: Vector3.one.scale(1.2) });
    this.ball.getComponent(MeshRenderer)!.material = new Material(Color.hex("#e63946"), Color.black, 0.5);
    this.ball.getComponent(SphereCollider)?.destroy();

    const bark = new Material(Color.hex("#5a4632"), Color.black, 0.1);
    const leaves = new Material(Color.hex("#3f6b2a"), Color.black, 0.15);
    Grass.scatter(28, 140, 140, 7, height, gentle, (x, y, z) => {
      const s = Random.range(0.8, 1.4);
      const trunk = GameObject.createPrimitive("cylinder", { position: new Vector3(x, y + 1.6 * s, z), scale: new Vector3(0.35 * s, 1.6 * s, 0.35 * s) });
      trunk.getComponent(MeshRenderer)!.material = bark;
      const crown = GameObject.createPrimitive("sphere", { position: new Vector3(x, y + 3.6 * s, z), scale: new Vector3(3 * s, 2.6 * s, 3 * s) });
      crown.getComponent(MeshRenderer)!.material = leaves;
    });
    Grass.scatter(60, 120, 120, 11, height, gentle, (x, y, z) => {
      const s = Random.range(0.5, 1.1);
      const bush = GameObject.createPrimitive("sphere", { position: new Vector3(x, y + 0.3 * s, z), scale: new Vector3(1.4 * s, 0.9 * s, 1.2 * s) });
      bush.getComponent(MeshRenderer)!.material = leaves;
    });
  }

  private setWind(i: number) {
    const w = WINDS[i];
    this.grass?.setWind(w.strength, w.speed, 30, w.gusts);
    hud.wind = i;
    refresh();
  }

  override onUpdate(dt: number) {
    if (input.getKeyDown("Digit1")) this.setWind(0);
    if (input.getKeyDown("Digit2")) this.setWind(1);
    if (input.getKeyDown("Digit3")) this.setWind(2);
    this.time += dt;
    const ball = this.ball;
    const land = this.land;
    if (ball && land) {
      const a = this.time * 0.4;
      const x = Math.sin(a) * 9;
      const z = 18 + Math.cos(a) * 6;
      const p = new Vector3(x, land.heightAt(x, z) + 0.6, z);
      ball.transform.position = p;
      this.grass?.setPusher(0, p, 1.4);
    }
    const t = this.time * 0.05;
    const cam = Camera.main!.transform;
    cam.position = new Vector3(Math.sin(t) * 30, 16, 40);
    cam.lookAt(new Vector3(Math.sin(t) * 10, 4, 0));
  }
}

register({ Meadow });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.7)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Meadow</text>
      <text style={{ color: "#f0c674", fontSize: 15 }}>{WINDS[hud.wind].name}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>1 still  ·  2 breeze  ·  3 gale</text>
    </box>
  );
}

createRoot().render(<Hud />);
