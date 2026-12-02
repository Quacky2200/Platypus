// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Decals (`Decal`): images projected onto whatever lies in a box. A corner of a room with a crate:
// a road arrow and a tag painted on, a mark across the floor that stops at the wall (a decal fades
// on surfaces turned away from it, `angleFade`), and paint sprayed where rays from the camera hit
// (`Physics.raycast`: each splat is a box turned to face the surface it landed on). Splats fade
// out as new ones come. A spot light shines through a stained-glass window's image (its
// `cookie`). Space sprays a burst, C clears them. The images are drawn in code
// (`Texture.create`): no files.

const hud = { splats: 0 };
let refresh = () => {};

/** A soft blob of paint: round, with a ragged edge and a few drops thrown off. */
function splatTexture(seed: number): Texture {
  const n = 64;
  const colors: Color[] = [];
  const rand = (i: number) => {
    const x = Math.sin(i * 12.9898 + seed * 78.233) * 43758.5453;
    return x - Math.floor(x);
  };
  const lobes = [0, 1, 2, 3, 4, 5, 6].map((i) => 0.75 + rand(i) * 0.35);
  const drops = [0, 1, 2, 3].map((i) => ({ x: rand(i + 10) * 2 - 1, y: rand(i + 20) * 2 - 1, r: 0.05 + rand(i + 30) * 0.07 }));
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      const u = (x + 0.5) / n * 2 - 1;
      const v = (y + 0.5) / n * 2 - 1;
      const angle = Math.atan2(v, u);
      const k = ((angle / (Math.PI * 2) + 1) % 1) * lobes.length;
      const i = Math.floor(k);
      const t = k - i;
      const edge = 0.62 * (lobes[i % lobes.length] * (1 - t) + lobes[(i + 1) % lobes.length] * t);
      let a = Math.min(1, Math.max(0, (edge - Math.sqrt(u * u + v * v)) * 12));
      for (const d of drops) {
        const dd = Math.sqrt((u - d.x) * (u - d.x) + (v - d.y) * (v - d.y));
        a = Math.max(a, Math.min(1, Math.max(0, (d.r - dd) * 40)));
      }
      colors.push(new Color(1, 1, 1, a));
    }
  }
  return Texture.create(n, n, colors);
}

/** A road arrow, white on clear, pointing up the image. */
function arrowTexture(): Texture {
  const n = 64;
  const colors: Color[] = [];
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      const u = (x + 0.5) / n - 0.5;
      const v = (y + 0.5) / n;
      const shaft = Math.abs(u) < 0.08 && v > 0.08 && v < 0.6;
      const head = v >= 0.55 && v < 0.92 && Math.abs(u) < (0.92 - v) * 0.85;
      colors.push(new Color(0.95, 0.95, 0.9, shaft || head ? 0.9 : 0));
    }
  }
  return Texture.create(n, n, colors);
}

/** Diagonal stripes, a hazard band. */
function stripesTexture(): Texture {
  const n = 64;
  const colors: Color[] = [];
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      const yellow = Math.floor((x + y) / 8) % 2 === 0;
      colors.push(yellow ? new Color(0.95, 0.75, 0.05, 1) : new Color(0.05, 0.05, 0.05, 1));
    }
  }
  return Texture.create(n, n, colors);
}

/** A stained-glass window: four coloured panes in a dark frame (a light's cookie). */
function windowTexture(): Texture {
  const n = 64;
  const panes = [new Color(0.95, 0.3, 0.25, 1), new Color(0.3, 0.55, 0.95, 1), new Color(0.95, 0.8, 0.3, 1), new Color(0.35, 0.85, 0.45, 1)];
  const colors: Color[] = [];
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      const frame = x < 4 || y < 4 || x >= n - 4 || y >= n - 4 || Math.abs(x - n / 2) < 2 || Math.abs(y - n / 2) < 2;
      colors.push(frame ? new Color(0, 0, 0, 1) : panes[(x < n / 2 ? 0 : 1) + (y < n / 2 ? 0 : 2)]);
    }
  }
  return Texture.create(n, n, colors);
}

const PAINT = [Color.hex("#e63946"), Color.hex("#2a9d8f"), Color.hex("#e9c46a"), Color.hex("#457b9d"), Color.hex("#f4a261"), Color.hex("#8338ec")];

class Room extends Component {
  private splatImages: Texture[] = [];
  private splats: { go: GameObject; decal: Decal; age: number }[] = [];
  private sprayTimer = 0;
  private seed = 1;

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(1.5, 3.4, 6.5) });
    cam.addComponent(Camera, { fieldOfView: 55, backgroundColor: Color.hex("#1d2230") });
    cam.transform.lookAt(new Vector3(-0.5, 0.6, -1));
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-55, 35, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.2, shadows: "soft" });

    const solid = (name: string, at: Vector3, size: Vector3, color: string) => {
      const go = GameObject.createPrimitive("cube", { position: at, scale: size });
      go.name = name;
      go.getComponent(MeshRenderer)!.material = new Material(Color.hex(color), Color.black, 0.15);
      // Primitives come without colliders: the spray's rays need them.
      go.addComponent(BoxCollider);
      return go;
    };
    solid("Floor", new Vector3(0, -0.25, 0), new Vector3(12, 0.5, 12), "#9a9a92");
    solid("Back wall", new Vector3(0, 2, -3.15), new Vector3(12, 4, 0.3), "#c9c2b4");
    solid("Left wall", new Vector3(-3.65, 2, 0), new Vector3(0.3, 4, 12), "#b8b1a3");
    solid("Crate", new Vector3(1.4, 0.5, -1.2), new Vector3(1, 1, 1), "#8a6a45");

    for (let i = 0; i < 4; i++) this.splatImages.push(splatTexture(i + 1));
    // A road arrow on the floor, pointing at the back wall (down, its top towards -z).
    this.place("Arrow", new Vector3(-1.2, 0, 1.2), Quaternion.euler(-90, 0, 0), new Vector3(1.2, 1.6, 0.4), arrowTexture(), Color.white);
    // A tag on the back wall: facing it, so projecting along -z.
    this.place("Tag", new Vector3(-0.6, 1.6, -3), Quaternion.identity, new Vector3(2.2, 2.2, 0.4), this.splatImages[0], PAINT[5]);
    // A hazard band across the floor up to the left wall: it stays on the floor.
    this.place("Band", new Vector3(-3, 0, -1.5), Quaternion.euler(-90, 0, 0), new Vector3(2, 0.6, 1), stripesTexture(), Color.white);
    // A light through a stained-glass window (its cookie) falling on the floor by the crate.
    const glass = new GameObject("Window light", { position: new Vector3(2.4, 3.6, 0.6), rotation: Quaternion.euler(-80, 10, 0) });
    glass.addComponent(Light, { type: "spot", spotAngle: 40, innerSpotAngle: 34, intensity: 16, range: 12, cookie: windowTexture() });
    this.spray(12);
  }

  private place(name: string, at: Vector3, rotation: Quaternion, size: Vector3, image: Texture, color: Color): Decal {
    const go = new GameObject(name, { position: at, rotation });
    return go.addComponent(Decal, { texture: image, color, size });
  }

  /** `count` splats where rays from the camera towards random spots in the room land. */
  private spray(count: number) {
    const origin = Camera.main!.transform.position;
    for (let i = 0; i < count; i++) {
      const target = new Vector3(Random.range(-3.4, 3), Random.range(0, 3.2), Random.range(-3, 2));
      const hit = Physics.raycast(origin, target.sub(origin).normalized, 30);
      if (hit === null) continue;
      const n = hit.normal;
      // Forward (-z) into the surface; any up that isn't along it; a random turn about it.
      const up = Math.abs(n.y) > 0.9 ? Vector3.forward : Vector3.up;
      const rotation = Quaternion.lookRotation(n.scale(-1), up).mul(Quaternion.euler(0, 0, Random.range(0, 360)));
      const size = Random.range(0.35, 0.9);
      const image = this.splatImages[this.seed++ % this.splatImages.length];
      const decal = this.place("Splat", hit.point, rotation, new Vector3(size, size, 0.3), image, PAINT[Math.floor(Random.range(0, PAINT.length)) % PAINT.length]);
      this.splats.push({ go: decal.gameObject, decal, age: 0 });
    }
  }

  override onUpdate(dt: number) {
    if (input.getKeyDown("Space")) this.spray(10);
    if (input.getKeyDown("KeyC")) {
      for (const s of this.splats) s.go.destroy();
      this.splats = [];
    }
    this.sprayTimer += dt;
    if (this.sprayTimer > 0.4) {
      this.sprayTimer = 0;
      this.spray(1);
    }
    // At most 40: the oldest fade out over half a second.
    const extra = this.splats.length - 40;
    for (let i = 0; i < this.splats.length; i++) {
      const s = this.splats[i];
      s.age += dt;
      if (i < extra) s.decal.opacity = Math.max(0, s.decal.opacity - dt * 2);
    }
    const gone = this.splats.filter((s) => s.decal.opacity <= 0);
    for (const s of gone) s.go.destroy();
    this.splats = this.splats.filter((s) => s.decal.opacity > 0);
    hud.splats = this.splats.length;
    refresh();
  }
}

register({ Room });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Decals</text>
      <text style={{ color: "#f0c674", fontSize: 15 }}>{`${hud.splats} splats`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>Space spray  ·  C clear</text>
    </box>
  );
}

createRoot().render(<Hud />);
