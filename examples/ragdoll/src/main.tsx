// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Ragdolls: a stick figure waves (its bones posed by script, as an animation would) until Space
// knocks it over: `Ragdoll.setActive` makes its bodies dynamic and it falls in a heap, its joints
// held within their limits. R stands it up again (`Ragdoll.restore`). `Ragdoll.build(hips)` made the
// bodies, colliders and joints from the skeleton: each bone with a child got a capsule reaching to
// it and a `CharacterJoint` to the bone above.

const hud = { limp: false, falls: 0 };
let refresh = () => {};

const bones = new Map<string, GameObject>();

/**
 * A bone from `from` to `to` (world), its local y pointing at `to` (as exported skeletons have
 * it), with a limb mesh along it; child bones are made at `to` under it.
 */
function bone(name: string, parent: GameObject | null, from: Vector3, to: Vector3, thickness: number, color: Color): GameObject {
  const dir = to.sub(from);
  const b = new GameObject(name, { position: from, rotation: Quaternion.fromToRotation(Vector3.up, dir) });
  if (parent) b.transform.setParent(parent.transform, true);
  const limb = GameObject.createPrimitive("capsule");
  limb.transform.setParent(b.transform, false);
  limb.transform.localPosition = new Vector3(0, dir.magnitude / 2, 0);
  limb.transform.localScale = new Vector3(thickness, dir.magnitude / 2, thickness);
  limb.getComponent(MeshRenderer)!.material = new Material(color, Color.black, 0.4);
  // The limb mesh is only for show: its own primitive collider would fight the ragdoll's.
  limb.getComponent(CapsuleCollider)?.destroy();
  bones.set(name, b);
  return b;
}

/** An end bone (a hand, a foot, the top of the head): it gets no body, its parent reaches it. */
function end(name: string, parent: GameObject, at: Vector3): GameObject {
  const e = new GameObject(name, { position: at });
  e.transform.setParent(parent.transform, true);
  return e;
}

class Figure extends Component {
  private hips: GameObject | null = null;
  private time = 0;

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 2.2, 6) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1f2633") });
    cam.transform.lookAt(new Vector3(0, 1, 0));
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-50, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const floor = new GameObject("Floor");
    const tiles = GameObject.createPrimitive("plane", { scale: Vector3.one.scale(2) });
    tiles.transform.setParent(floor.transform, false);
    tiles.getComponent(MeshRenderer)!.material = new Material(Color.hex("#46505f"), Color.black, 0.2);
    floor.addComponent(BoxCollider, { size: new Vector3(20, 0.2, 20), center: new Vector3(0, -0.1, 0) });

    const skin = Color.hex("#f2cc8f");
    const shirt = Color.hex("#3d5a80");
    const trousers = Color.hex("#293241");
    const hips = bone("Hips", null, new Vector3(0, 1.0, 0), new Vector3(0, 1.25, 0), 0.32, trousers);
    const spine = bone("Spine", hips, new Vector3(0, 1.25, 0), new Vector3(0, 1.55, 0), 0.34, shirt);
    const neck = bone("Neck", spine, new Vector3(0, 1.55, 0), new Vector3(0, 1.68, 0), 0.1, skin);
    const head = bone("Head", neck, new Vector3(0, 1.68, 0), new Vector3(0, 1.95, 0), 0.26, skin);
    end("Head top", head, new Vector3(0, 1.95, 0));
    for (const side of [-1, 1]) {
      const s = side < 0 ? "L" : "R";
      const shoulder = new Vector3(side * 0.22, 1.52, 0);
      const arm = bone(`UpperArm${s}`, spine, shoulder, new Vector3(side * 0.5, 1.3, 0), 0.1, shirt);
      const fore = bone(`ForeArm${s}`, arm, new Vector3(side * 0.5, 1.3, 0), new Vector3(side * 0.7, 1.08, 0), 0.09, skin);
      end(`Hand${s}`, fore, new Vector3(side * 0.72, 1.0, 0));
      const thigh = bone(`Thigh${s}`, hips, new Vector3(side * 0.12, 1.0, 0), new Vector3(side * 0.14, 0.55, 0), 0.14, trousers);
      const shin = bone(`Shin${s}`, thigh, new Vector3(side * 0.14, 0.55, 0), new Vector3(side * 0.14, 0.1, 0), 0.12, trousers);
      end(`Foot${s}`, shin, new Vector3(side * 0.14, 0.0, 0.08));
    }
    this.hips = hips;
    const made = Ragdoll.build(hips, { totalMass: 70, thickness: 0.18, swingLimit: 50, twistLimit: 25 });
    Debug.log(`ragdoll: ${made} bodies`);
  }

  override onUpdate(dt: number) {
    const hips = this.hips;
    if (!hips) return;
    if (input.getKeyDown("Space") && !hud.limp) {
      hud.limp = true;
      hud.falls++;
      Ragdoll.setActive(hips, true);
      // A shove at the chest as it goes.
      const spine = bones.get("Spine")?.getComponent(Rigidbody);
      if (spine) spine.addForce(new Vector3(0.5, 1, -3).scale(25), ForceMode.Impulse);
    }
    if (input.getKeyDown("KeyR") && hud.limp) {
      hud.limp = false;
      Ragdoll.restore(hips);
    }
    if (!hud.limp) {
      // The "animation": a wave of the right arm and a sway, while the ragdoll follows.
      this.time += dt;
      const t = this.time;
      const arm = bones.get("UpperArmR");
      const fore = bones.get("ForeArmR");
      // The arm raised up and out to the right (a turn about -z), the forearm waving from the elbow.
      if (arm) arm.transform.localRotation = Quaternion.euler(0, 0, -35 + Math.sin(t * 3) * 15);
      if (fore) fore.transform.localRotation = Quaternion.euler(0, 0, Math.sin(t * 6) * 30);
      const spine = bones.get("Spine");
      if (spine) spine.transform.localRotation = Quaternion.euler(0, Math.sin(t * 1.5) * 12, 0);
    }
    refresh();
  }
}

register({ Figure });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Ragdoll</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{hud.limp ? `limp (fall ${hud.falls})` : "animated: waving"}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>{hud.limp ? "R stand up" : "Space knock over"}</text>
    </box>
  );
}

createRoot().render(<Hud />);
