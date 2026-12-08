// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Water (`Water.create`): a sea around a small island under an evening sun, its waves the engine's
// water shader (four Gerstner waves, foam on the crests, the sky in its reflections). Buoys and a
// crate ride the waves with `heightAt`, tilting with the slope. 1 / 2 / 3: calm, a breeze, a storm.

const SEAS = [
  { name: "Calm", height: 0.12, length: 7, speed: 0.8, choppiness: 0.3, foam: 0.2 },
  { name: "Breeze", height: 0.35, length: 9, speed: 1, choppiness: 0.6, foam: 0.7 },
  { name: "Storm", height: 1.1, length: 16, speed: 1.2, choppiness: 0.9, foam: 1 },
];
const hud = { sea: 1 };
let refresh = () => {};

class Sea extends Component {
  private water: Water | null = null;
  private floaters: GameObject[] = [];

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 6, 18) });
    cam.addComponent(Camera, { fieldOfView: 55, clearFlags: "skybox" });
    cam.transform.lookAt(new Vector3(0, 0, -4));
    // A low sun ahead and to the left: its glitter path runs across the sea towards the camera.
    const toSun = new Vector3(-0.45, 0.22, -0.86);
    RenderSettings.skybox = { sunDirection: toSun };
    const sun = new GameObject("Sun", { rotation: Quaternion.lookRotation(toSun.scale(-1), Vector3.up) });
    sun.addComponent(Light, { type: "directional", intensity: 1.3, color: new Color(1, 0.85, 0.7, 1), shadows: "soft" });

    // The island: sand and a rock, standing in the sea.
    const sand = GameObject.createPrimitive("sphere", { position: new Vector3(-6, -3.2, -10), scale: new Vector3(14, 8, 12) });
    sand.getComponent(MeshRenderer)!.material = new Material(Color.hex("#d8c08a"), Color.black, 0.1);
    const rock = GameObject.createPrimitive("cube", { position: new Vector3(-7, 1.6, -11), rotation: Quaternion.euler(8, 30, 12), scale: new Vector3(2.5, 3, 2) });
    rock.getComponent(MeshRenderer)!.material = new Material(Color.hex("#6b6660"), Color.black, 0.2);

    const water = Water.create(120, 180);
    this.water = water;
    // The sandy shelf around the island shows through the shallows; a camera that dives sees
    // green murk.
    water.setOptics(0.5, 1, 0.35);
    water.setUnderwaterFog(new Color(0.05, 0.22, 0.2, 1), 0.25, 30);
    this.setSea(1);

    const buoy = (x: number, z: number, color: string) => {
      const go = GameObject.createPrimitive("cylinder", { position: new Vector3(x, 0, z), scale: new Vector3(0.6, 0.5, 0.6) });
      go.getComponent(MeshRenderer)!.material = new Material(Color.hex(color), Color.black, 0.5);
      this.floaters.push(go);
    };
    buoy(3, 4, "#e63946");
    buoy(-2, 8, "#f4a261");
    buoy(6, -2, "#e63946");
    const crate = GameObject.createPrimitive("cube", { position: new Vector3(0, 0, 6), scale: new Vector3(1.2, 1.2, 1.2) });
    crate.getComponent(MeshRenderer)!.material = new Material(Color.hex("#8a6a45"), Color.black, 0.2);
    this.floaters.push(crate);
  }

  private setSea(i: number) {
    const s = SEAS[i];
    const water = this.water;
    if (!water) return;
    water.setWaves(s.height, s.length, s.speed, 25);
    water.setLook(0.95, 0.8, s.choppiness);
    water.setFoam(new Color(0.92, 0.96, 0.97, 1), s.foam);
    hud.sea = i;
    refresh();
  }

  override onUpdate() {
    if (input.getKeyDown("Digit1")) this.setSea(0);
    if (input.getKeyDown("Digit2")) this.setSea(1);
    if (input.getKeyDown("Digit3")) this.setSea(2);
    const water = this.water;
    if (!water) return;
    // Each floater sits on the surface, tilted to the slope found from heights either side.
    for (const f of this.floaters) {
      const p = f.transform.position;
      const e = 0.5;
      const y = water.heightAt(p.x, p.z);
      const dx = water.heightAt(p.x + e, p.z) - water.heightAt(p.x - e, p.z);
      const dz = water.heightAt(p.x, p.z + e) - water.heightAt(p.x, p.z - e);
      f.transform.position = new Vector3(p.x, y + 0.15, p.z);
      const tiltX = (Math.atan2(dz, 2 * e) * 180) / Math.PI;
      const tiltZ = (-Math.atan2(dx, 2 * e) * 180) / Math.PI;
      f.transform.rotation = Quaternion.euler(tiltX, 0, tiltZ);
    }
  }
}

register({ Sea });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.7)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Water</text>
      <text style={{ color: "#f0c674", fontSize: 15 }}>{SEAS[hud.sea].name}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>1 calm  ·  2 breeze  ·  3 storm</text>
    </box>
  );
}

createRoot().render(<Hud />);
